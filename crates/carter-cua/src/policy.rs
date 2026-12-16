//! 契约层门面：[`Cua`]。
//!
//! 驱动之上的四道关卡，顺序是固定的：
//!
//! 1. **动作在目录里吗 / 驱动支持吗** —— 不支持就 `UNSUPPORTED`，别往下走。
//! 2. **应用授权了吗** —— 默认拒绝。后台操作用户看不见，这一关不能省。
//! 3. **元素 id 属于最新快照吗** —— 否则 `ELEMENT_STALE`。
//! 4. **模型收得到图吗** —— 收不到就别把截图塞回去，直接
//!    `MODEL_DOES_NOT_SUPPORT_IMAGES`，让模型换"读无障碍树"的路。
//!
//! 驱动全程不知道"代际"和"授权"的存在 —— 它只做原生调用。这是本 crate 能
//! 跨平台复用的关键：越往下越薄。

use std::sync::{Arc, Mutex};

use serde_json::{Map, Value};

use async_trait::async_trait;

use crate::consent::{Grant, GrantStore};
use crate::driver::{ACTION_CATALOG, CuaDriver, find_action};
use crate::snapshot::{self, Snapshots};
use crate::types::{ActionSpec, Capabilities, CuaError, CuaResult, ErrorCode};

/// 截图准入。
#[derive(Debug, Clone, Copy)]
pub struct Admission {
    /// 当前模型路由能不能吃图片。false 时截图动作直接拒绝 —— 比把图丢了、
    /// 让模型拿着一句 `[image content omitted]` 猜强得多。
    pub model_supports_images: bool,
}

impl Admission {
    pub const fn image_capable() -> Self {
        Self {
            model_supports_images: true,
        }
    }

    pub const fn text_only() -> Self {
        Self {
            model_supports_images: false,
        }
    }
}

/// 用到时才问：第一次碰某个程序时，把「允许吗」交给宿主弹给用户。
///
/// 为什么要这一层：预先在设置里逐个勾选，用户根本不知道模型会碰哪个窗口。
/// 等到真要动手的那一刻再问，用户看得到上下文，也只答一次。
#[async_trait]
pub trait ConsentGate: Send + Sync + 'static {
    /// `identity` 是稳定身份（可执行文件路径 / bundle id），`name` 是给人看的名字。
    /// 返回 `true` = 允许。实现方不允许 panic。
    async fn ask(&self, identity: &str, name: &str) -> bool;
}

pub struct Cua {
    driver: Arc<dyn CuaDriver>,
    grants: Mutex<GrantStore>,
    snapshots: Mutex<Snapshots>,
    admission: Admission,
    /// 没有它就只能靠设置页预批；有它就在第一次用时问。
    gate: Option<Arc<dyn ConsentGate>>,
    /// 用户选了「不再询问，一律允许」。此时既不问、也不落盘 ——
    /// 免得关掉这个开关之后，授权表里躺着一堆他没手动点过的记录。
    auto_approve: bool,
}

impl Cua {
    pub fn new(driver: Arc<dyn CuaDriver>, grants: GrantStore, admission: Admission) -> Self {
        Self {
            driver,
            grants: Mutex::new(grants),
            snapshots: Mutex::new(Snapshots::new()),
            admission,
            gate: None,
            auto_approve: false,
        }
    }

    /// 挂上「用到时问」的通道。
    pub fn with_gate(mut self, gate: Arc<dyn ConsentGate>) -> Self {
        self.gate = Some(gate);
        self
    }

    /// 一律允许，不问也不落盘。
    pub fn with_auto_approve(mut self, yes: bool) -> Self {
        self.auto_approve = yes;
        self
    }

    pub fn capabilities(&self) -> Capabilities {
        self.driver.capabilities()
    }

    /// 平台级权限的状态（macOS 的辅助功能 / 屏幕录制）。只读，不弹窗。
    pub fn permissions(&self) -> Vec<crate::types::PermissionState> {
        self.driver.permissions()
    }

    /// 主动申请一项平台权限。设置页的「去授权」走这里。
    pub fn request_permission(&self, kind: &str) -> CuaResult<crate::types::PermissionState> {
        self.driver.request_permission(kind)
    }

    /// 当前驱动真正支持的动作。工具层只该把这批暴露给模型。
    pub fn actions(&self) -> Vec<ActionSpec> {
        let caps = self.driver.capabilities();
        ACTION_CATALOG
            .iter()
            .filter(|a| caps.supports(a.name))
            .copied()
            .collect()
    }

    pub fn is_allowed(&self, app: &str) -> bool {
        self.grants
            .lock()
            .map(|g| g.is_allowed(app))
            .unwrap_or(false)
    }

    pub fn grant(&self, app: &str, grant: crate::consent::Grant) -> CuaResult<()> {
        let mut grants = self
            .grants
            .lock()
            .map_err(|_| CuaError::new(ErrorCode::Internal, "授权表被毒化"))?;
        grants.set(app, grant)
    }

    pub fn revoke(&self, app: &str) -> CuaResult<()> {
        let mut grants = self
            .grants
            .lock()
            .map_err(|_| CuaError::new(ErrorCode::Internal, "授权表被毒化"))?;
        grants.revoke(app)
    }

    /// 丢掉所有快照代际。应用关闭或用户要求重来时调。
    pub fn reset(&self) {
        if let Ok(mut s) = self.snapshots.lock() {
            s.clear();
        }
    }

    /// 松开所有按住的键与按钮。中断、出错、或工具被取消之后必须调一次 ——
    /// 一次卡住的 Ctrl 会让用户接下来所有操作都变形。
    pub async fn release_inputs(&self) -> CuaResult<Value> {
        self.run("release_inputs", Value::Object(Map::new())).await
    }

    /// 执行一个动作。参数从模型来，一律当不可信输入。
    pub async fn run(&self, action: &str, args: Value) -> CuaResult<Value> {
        let spec = find_action(action)
            .ok_or_else(|| CuaError::unsupported(format!("未知动作: {action}")))?;

        let caps = self.driver.capabilities();
        if !caps.supports(action) {
            return Err(CuaError::new(
                ErrorCode::Unsupported,
                format!("当前驱动（{:?}）不支持 {action}", caps.platform),
            ));
        }

        let mut args = match args {
            Value::Object(m) => Value::Object(m),
            Value::Null => Value::Object(Map::new()),
            other => {
                return Err(CuaError::invalid_args(format!(
                    "参数必须是 JSON object，收到 {other}"
                )));
            }
        };

        let app = args.get("app").and_then(Value::as_str).map(str::to_owned);

        // 关卡 2：应用授权。
        //
        // 按**稳定身份**记账，不按窗口句柄：句柄会被系统回收再分配给别的窗口，
        // 用句柄当键的话，「允许」会在某个时刻悄悄指向另一个程序。
        if spec.app_scoped && !self.auto_approve {
            let Some(app) = app.as_deref() else {
                return Err(CuaError::invalid_args("缺少 app"));
            };
            let identity = self
                .driver
                .app_identity(app)
                .await
                .unwrap_or_else(|| app.to_string());
            let allowed = self
                .grants
                .lock()
                .map(|g| g.is_allowed(&identity))
                .unwrap_or(false);
            if !allowed {
                // 没人可问就还是拒绝 —— 后台会话不该被一个弹窗卡死。
                let Some(gate) = self.gate.clone() else {
                    return Err(CuaError::new(
                        ErrorCode::AppAccessDenied,
                        format!("{identity} 尚未授权（默认拒绝）"),
                    ));
                };
                if !gate.ask(&identity, &label(&identity)).await {
                    return Err(CuaError::new(
                        ErrorCode::AppAccessDenied,
                        format!("用户拒绝了 {identity}"),
                    ));
                }
                // 记住这次允许：同一个程序下次不再问。
                if let Ok(mut grants) = self.grants.lock() {
                    let _ = grants.set(&identity, Grant::Allow);
                }
            }
        }

        // 关卡 3：元素代际 → 换成序号交给驱动
        if let Some(raw) = args
            .get("element")
            .and_then(Value::as_str)
            .map(str::to_owned)
        {
            let id = snapshot::parse(&raw)
                .ok_or_else(|| CuaError::invalid_args(format!("元素 id 不合法: {raw}")))?;
            let Some(app) = app.as_deref() else {
                return Err(CuaError::invalid_args("带元素的操作必须给 app"));
            };
            self.snapshots
                .lock()
                .map_err(|_| CuaError::new(ErrorCode::Internal, "快照表被毒化"))?
                .ensure(app, id.generation)?;
            if let Value::Object(m) = &mut args {
                m.insert("element".into(), Value::from(id.index as u64));
            }
        }

        let mut out = self.driver.dispatch(action, args).await?;

        // 读树成功 → 开新一代，并把 id 贴上去
        if action == "get_tree"
            && let Some(app) = app.as_deref()
        {
            let generation = self
                .snapshots
                .lock()
                .map_err(|_| CuaError::new(ErrorCode::Internal, "快照表被毒化"))?
                .begin(app);
            stamp_element_ids(&mut out, generation);
        }

        // 关卡 4：截图准入
        if out.get("image").is_some() && !self.admission.model_supports_images {
            return Err(CuaError::new(
                ErrorCode::ModelDoesNotSupportImages,
                "当前模型路由收不到图片 —— 改用 get_tree + invoke，不要用 screenshot",
            ));
        }

        Ok(out)
    }
}

/// 从路径里取一个人看得懂的名字：`.../Code.exe` → `Code.exe`。
fn label(identity: &str) -> String {
    std::path::Path::new(identity)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(identity)
        .to_string()
}

/// 给驱动返回的元素贴上 `<gen>:<index>` 形式的 id。
///
/// 驱动只返回 `{"elements":[{...}, {...}]}`，顺序即序号 —— 这样它完全不用关心
/// 代际，写起来是纯遍历。
fn stamp_element_ids(out: &mut Value, generation: u64) {
    let Some(arr) = out.get_mut("elements").and_then(Value::as_array_mut) else {
        return;
    };
    for (i, el) in arr.iter_mut().enumerate() {
        if let Value::Object(m) = el {
            m.insert("id".into(), Value::from(snapshot::encode(generation, i)));
        }
    }
}
