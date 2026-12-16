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

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::{Map, Value, json};

use async_trait::async_trait;

use crate::compact::{self, TreeState};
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

/// 一个元素在这棵树里的身份。序号会漂，role + 矩形不会。
#[derive(Clone, Debug)]
struct Shape {
    role: String,
    rect: [i32; 4],
}

impl Shape {
    fn of(element: &Value) -> Option<Self> {
        let role = element.get("role").and_then(Value::as_str)?.to_string();
        let rect = element.get("rect")?;
        let n = |key: &str| rect.get(key).and_then(Value::as_i64).map(|v| v as i32);
        Some(Self {
            role,
            rect: [n("x")?, n("y")?, n("width")?, n("height")?],
        })
    }

    fn to_json(&self) -> Value {
        json!({
            "role": self.role,
            "rect": {
                "x": self.rect[0],
                "y": self.rect[1],
                "width": self.rect[2],
                "height": self.rect[3],
            },
        })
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
    /// 每个应用上次读到的树。`show_diff` 拿它当基线，也靠它判断能不能沿用
    /// 上一代的元素 id。
    trees: Mutex<HashMap<String, TreeState>>,
    /// 每个应用上一次树里每个元素的身份（role + rect）。
    ///
    /// 序号只是遍历下标。两次遍历之间界面多一个少一个元素，整段下标就平移，
    /// 动作会静默落到隔壁控件上 —— 实测见过按「列表视图」结果是「前进」。
    /// 截断的树不参与差分（`trees` 会被移除），但身份表必须一直留着，
    /// 所以单独存一份，只放 role 和 rect，体积可以忽略。
    shapes: Mutex<HashMap<String, Vec<Option<Shape>>>>,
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
            trees: Mutex::new(HashMap::new()),
            shapes: Mutex::new(HashMap::new()),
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

    /// 丢掉所有快照代际与树缓存。应用关闭或用户要求重来时调。
    pub fn reset(&self) {
        if let Ok(mut s) = self.snapshots.lock() {
            s.clear();
        }
        if let Ok(mut t) = self.trees.lock() {
            t.clear();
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
            // 把这一代那个位置上元素的身份一起交给驱动。序号只是下标，驱动重走
            // 一遍时界面可能已经多了或少了元素；带着 role + rect，它才能发现
            // 对不上，并按身份把目标找回来，而不是照序号点下去。
            let expect = self.shapes.lock().ok().and_then(|s| {
                s.get(app)
                    .and_then(|list| list.get(id.index).cloned())
                    .flatten()
            });
            if let Some(expect) = expect
                && let Value::Object(m) = &mut args
            {
                m.insert("expect".into(), expect.to_json());
            }
        }

        // `get_tree` 的两个遍历参数在这里定死默认值：差分要靠参数完全一致才能
        // 沿用上一代的元素 id，而驱动自己的默认值未必和我们一致。
        // `show_diff` 是契约层的语义，不往驱动传。
        let show_diff = action == "get_tree"
            && args
                .get("show_diff")
                .and_then(Value::as_bool)
                .unwrap_or(false);
        let tree_params = if action == "get_tree" {
            let m = args.as_object_mut().expect("上面已归一为 object");
            m.remove("show_diff");
            let max_elements = m
                .get("max_elements")
                .and_then(Value::as_u64)
                .map(|v| v.clamp(1, 2000) as usize)
                .unwrap_or(compact::DEFAULT_MAX_ELEMENTS);
            let max_depth = m
                .get("max_depth")
                .and_then(Value::as_u64)
                .map(|v| v.clamp(1, 32) as u32)
                .unwrap_or(compact::DEFAULT_MAX_DEPTH);
            m.insert("max_elements".into(), Value::from(max_elements as u64));
            m.insert("max_depth".into(), Value::from(max_depth as u64));
            Some((max_elements, max_depth))
        } else {
            None
        };

        let mut out = self.driver.dispatch(action, args).await?;

        // 读树成功 → 压缩、限长、按需差分，再贴 id。
        if let Some((max_elements, max_depth)) = tree_params
            && let Some(app) = app.as_deref()
        {
            out = self.finish_tree(app, out, max_elements, max_depth, show_diff)?;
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

    /// 把驱动返回的树收尾：瘦身、限长、按需差分、贴 id，然后落盘当下一轮的基线。
    ///
    /// `show_diff` 只有在「遍历参数相同 + 每个位置的 role 没变」时才真的走差分。
    /// 这两种情况外一律回完整树并开新一代：宁可多花一次上下文，也不能让模型拿着
    /// 一个指向别处的 id 去点。
    fn finish_tree(
        &self,
        app: &str,
        mut out: Value,
        max_elements: usize,
        max_depth: u32,
        show_diff: bool,
    ) -> CuaResult<Value> {
        let driver_truncated = out
            .get("truncated")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let mut elements = out
            .get_mut("elements")
            .and_then(Value::as_array_mut)
            .map(std::mem::take)
            .unwrap_or_default();
        for el in &mut elements {
            compact::compact_element(el);
        }
        let omitted = compact::trim_to_budget(&mut elements, compact::MAX_TREE_BYTES);

        let prev = self
            .trees
            .lock()
            .map_err(|_| CuaError::new(ErrorCode::Internal, "树缓存被毒化"))?
            .get(app)
            .cloned();
        // 只有显式要差分时才可能沿用上一代。整树重读的语义没变：读一次全量，
        // 上一代 id 全部作废 —— 模型的「读全量 = 重新定位」的直觉不用改。
        //
        // 被字节预算截断的树不参与差分：尾部元素没进基线，下一次 diff 会把它们
        // 误报成新增、把丢掉的尾部误报成消失。
        //
        // 降级成全量时把原因一并说出去。`show_diff: true` 却拿到一整棵树，光看
        // `diff: false` 分不清是「没变化」还是「基线没法用」—— 实测模型会以为
        // 这轮没变化，直接漏掉它刚做的那次操作。最常见的原因是两次读的
        // `max_elements` 不同：默认值是 200，显式传过 600 之后不传就变回来了。
        let (reusable, skip) = if !show_diff {
            (None, None)
        } else if omitted > 0 {
            (
                None,
                Some("这一代的树被字节预算截断，截断的树不当基线".to_string()),
            )
        } else {
            match prev {
                Some(p) if p.can_diff(&elements, max_elements, max_depth) => (Some(p), None),
                Some(_) => (
                    None,
                    Some(format!(
                        "遍历参数和上一代不同（这一代 max_elements={max_elements}、max_depth={max_depth}，两次必须一致），或元素结构变了"
                    )),
                ),
                None => (None, Some("还没有基线，这一代从头读".to_string())),
            }
        };

        let generation = match &reusable {
            Some(p) => p.generation,
            None => self
                .snapshots
                .lock()
                .map_err(|_| CuaError::new(ErrorCode::Internal, "快照表被毒化"))?
                .begin(app),
        };
        stamp_ids(&mut elements, generation);

        // 身份表每一代都刷新，且**不受截断影响**：差分基线可以丢，身份不能丢。
        if let Ok(mut shapes) = self.shapes.lock() {
            shapes.insert(app.to_string(), elements.iter().map(Shape::of).collect());
        }

        let diff = if show_diff {
            reusable
                .as_ref()
                .map(|prev| compact::diff(&prev.elements, &elements))
        } else {
            None
        };

        // 落盘当下一轮的基线。被预算截断的树不存：尾部没进基线，下一次 diff
        // 会把它误报成新增/消失，不如干脆让下一轮重新开始。
        let mut trees = self
            .trees
            .lock()
            .map_err(|_| CuaError::new(ErrorCode::Internal, "树缓存被毒化"))?;
        if omitted == 0 {
            trees.insert(
                app.to_string(),
                TreeState {
                    generation,
                    max_elements,
                    max_depth,
                    elements: elements.clone(),
                },
            );
        } else {
            trees.remove(app);
        }
        drop(trees);

        let truncated = driver_truncated || omitted > 0;
        Ok(match diff {
            Some(d) => json!({
                "generation": generation,
                "diff": true,
                "unchanged": d.unchanged,
                "changed": d.changed,
                "added": d.added,
                "removed": d.removed,
                "elements": d.elements,
                "truncated": truncated,
                "omitted": omitted,
            }),
            None => {
                let mut out = json!({
                    "generation": generation,
                    "diff": false,
                    "elements": elements,
                    "truncated": truncated,
                    "omitted": omitted,
                });
                // 只在要过差分却没走成时才解释。没要差分时这是全量读取，不是降级。
                if let Some(reason) = skip {
                    out["diff_reason"] = Value::from(reason);
                }
                out
            }
        })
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

/// 给元素贴上 `<gen>:<index>` 形式的 id。
///
/// 驱动只返回 `{"elements":[{...}, {...}]}`，顺序即序号 —— 这样它完全不用关心
/// 代际，写起来是纯遍历。差分沿用上一代时 generation 不变，未变化的元素 id 因此
/// 继续有效。
fn stamp_ids(elements: &mut [Value], generation: u64) {
    for (i, el) in elements.iter_mut().enumerate() {
        if let Value::Object(m) = el {
            m.insert("id".into(), Value::from(snapshot::encode(generation, i)));
        }
    }
}
