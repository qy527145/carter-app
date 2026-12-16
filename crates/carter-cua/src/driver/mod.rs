//! 平台驱动。
//!
//! 与 DSH 的 `ComputerUseRegistry` 对齐：**只有一个槽位**，第二次注册一律失败，
//! 哪怕名字相同。这不是洁癖 —— 两个驱动同时挂着会让同一个动作随机落到两个
//! 不同的执行路径上，排查起来是灾难。

pub mod null;

#[cfg(windows)]
pub mod windows;

#[cfg(target_os = "macos")]
pub mod macos;

pub use null::NullDriver;

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde_json::Value;

use crate::types::{ActionSpec, Capabilities, CuaError, CuaResult, Disruption, PermissionState};

/// 全部已知动作。驱动通过 [`Capabilities::methods`] 声明自己支持其中哪些。
///
/// `disruption` 只是**声明值**：驱动实际执行时可以更克制（例如 UIA 的
/// `invoke` 声明为后台，是因为它真的不碰指针）；反过来不行。
pub const ACTION_CATALOG: &[ActionSpec] = &[
    ActionSpec {
        name: "list_apps",
        description: "列出当前可操作的应用/顶层窗口。",
        disruption: Disruption::Background,
        app_scoped: false,
    },
    ActionSpec {
        name: "get_state",
        description: "一次拿到应用清单与基础状态。",
        disruption: Disruption::Background,
        app_scoped: false,
    },
    ActionSpec {
        name: "get_windows",
        description: "列出某个应用的窗口。",
        disruption: Disruption::Background,
        app_scoped: true,
    },
    ActionSpec {
        name: "get_tree",
        description: "读一次应用的无障碍树。第二次起带 show_diff: true，只返回变化。",
        disruption: Disruption::Background,
        app_scoped: true,
    },
    ActionSpec {
        name: "screenshot",
        description: "截一张图。模型必须能读图，否则报 MODEL_DOES_NOT_SUPPORT_IMAGES。",
        disruption: Disruption::Background,
        app_scoped: true,
    },
    ActionSpec {
        name: "activate",
        description: "把应用提到前台。会改变焦点。",
        disruption: Disruption::Foreground,
        app_scoped: true,
    },
    ActionSpec {
        name: "show",
        description: "在后台还原一个最小化的窗口。",
        disruption: Disruption::Restore,
        app_scoped: true,
    },
    ActionSpec {
        name: "click",
        description: "在窗口坐标上点击。默认接管真实鼠标并先把应用提到前台；mode=background 才不动光标。",
        disruption: Disruption::SystemInput,
        app_scoped: true,
    },
    ActionSpec {
        name: "move_mouse",
        description: "移动指针。",
        disruption: Disruption::SystemInput,
        app_scoped: true,
    },
    ActionSpec {
        name: "drag",
        description: "按住左键从一点拖到另一点。",
        disruption: Disruption::SystemInput,
        app_scoped: true,
    },
    ActionSpec {
        name: "scroll",
        description: "在指定位置滚动。",
        disruption: Disruption::SystemInput,
        app_scoped: true,
    },
    ActionSpec {
        name: "type_text",
        description: "输入一段字面文字。会接管真实键盘，只在控件不暴露可写的 AXValue 时用；能写 Value 就用 set_value。",
        disruption: Disruption::SystemInput,
        app_scoped: true,
    },
    ActionSpec {
        name: "press_key",
        description: "按一次键，可带修饰键。",
        disruption: Disruption::SystemInput,
        app_scoped: true,
    },
    ActionSpec {
        name: "invoke",
        description: "触发元素默认动作。**不移动指针。**",
        disruption: Disruption::Background,
        app_scoped: true,
    },
    ActionSpec {
        name: "set_value",
        description: "直接写元素的 Value，不模拟键盘。写字的默认方式：不抢焦点、不进用户的键盘。",
        disruption: Disruption::Background,
        app_scoped: true,
    },
    ActionSpec {
        name: "focus",
        description: "把输入焦点设到元素上。不激活应用、不动指针。",
        disruption: Disruption::Background,
        app_scoped: true,
    },
    ActionSpec {
        name: "scroll_into_view",
        description: "把元素滚进可见区域。不用指针滚动。",
        disruption: Disruption::Background,
        app_scoped: true,
    },
    ActionSpec {
        name: "release_inputs",
        description: "松开所有按住的键与鼠标按钮。出错或中断后必须调一次。",
        disruption: Disruption::Background,
        app_scoped: false,
    },
];

pub fn advertised_actions() -> &'static [ActionSpec] {
    ACTION_CATALOG
}

pub fn find_action(name: &str) -> Option<&'static ActionSpec> {
    ACTION_CATALOG.iter().find(|s| s.name == name)
}

/// 平台驱动的唯一接口。
///
/// 刻意**不**提供 `click(x, y)` 这类统一方法：动作名 + JSON 参数就够了。
/// 一旦把各平台的能力硬塞进一个 trait，每加一个平台就要改一次 trait，
/// 而真正跨平台复用的部分（权限、快照、坐标、干扰等级）全在上面的门面里。
#[async_trait]
pub trait CuaDriver: Send + Sync + 'static {
    fn capabilities(&self) -> Capabilities;

    /// 执行一个动作。参数已经过契约层的改写（元素 id 换成序号、坐标已归一）。
    /// 失败必须返回 [`CuaError`]，**不允许 panic**。
    async fn dispatch(&self, action: &str, args: Value) -> CuaResult<Value>;

    /// 一个窗口对应的**稳定身份**：Windows 上是可执行文件路径，macOS 上是
    /// bundle id。授权按它记账，**不按窗口句柄** —— 句柄会被系统回收再分配给
    /// 别的窗口，按句柄存下来的「允许」过一会儿就会指向另一个程序。
    ///
    /// 返回 `None` 时契约层退回用窗口 id 当身份（只有不支持这一点的驱动会这样）。
    async fn app_identity(&self, _app: &str) -> Option<String> {
        None
    }

    /// 平台级权限的当前状态。没有这类权限概念的平台（Windows、移动端）返回空表。
    ///
    /// 只**读**状态，不弹窗 —— 设置页每次刷新都会调它，弹窗必须留给
    /// [`request_permission`](Self::request_permission)。
    fn permissions(&self) -> Vec<PermissionState> {
        Vec::new()
    }

    /// 主动申请一项权限。可能弹系统对话框，也可能把用户送进系统设置。
    ///
    /// 返回申请**之后**的状态：有些系统（macOS 的屏幕录制）要求重启进程才生效，
    /// 所以返回 `granted: false` 是正常结果，不是失败。
    fn request_permission(&self, kind: &str) -> CuaResult<PermissionState> {
        Err(CuaError::unsupported(format!(
            "当前平台的驱动没有可申请的权限 `{kind}`"
        )))
    }
}

/// 单槽位注册表。
#[derive(Default)]
pub struct Registry {
    slot: Mutex<Option<(String, Arc<dyn CuaDriver>)>>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    /// 占槽。已占用则失败 —— 包括用同样的名字再占一次。
    pub fn install(
        &self,
        name: impl Into<String>,
        driver: Arc<dyn CuaDriver>,
    ) -> Result<(), String> {
        let mut slot = self
            .slot
            .lock()
            .map_err(|_| "registry poisoned".to_string())?;
        if let Some((existing, _)) = slot.as_ref() {
            return Err(format!(
                "computer use 已经有驱动 `{existing}`，不能再注册 `{}`",
                name.into()
            ));
        }
        *slot = Some((name.into(), driver));
        Ok(())
    }

    pub fn get(&self) -> Option<Arc<dyn CuaDriver>> {
        self.slot.lock().ok()?.as_ref().map(|(_, d)| Arc::clone(d))
    }

    pub fn name(&self) -> Option<String> {
        self.slot.lock().ok()?.as_ref().map(|(n, _)| n.clone())
    }

    pub fn clear(&self) {
        if let Ok(mut slot) = self.slot.lock() {
            *slot = None;
        }
    }
}

/// 当前平台有没有真正能用的驱动。
///
/// `NullDriver` 一个动作都没有 —— 工具层据此决定**不要**把 `cua` 挂进池子，
/// 免得模型在 macOS/Linux 上对着一个永远报错的工具反复试。
pub fn is_supported() -> bool {
    !platform_driver().capabilities().methods.is_empty()
}

/// 当前平台能用的驱动。桌面平台在各自模块里实现，其余一律降级为 [`NullDriver`]。
pub fn platform_driver() -> Arc<dyn CuaDriver> {
    #[cfg(windows)]
    {
        Arc::new(super::driver::windows::WindowsDriver::new())
    }
    #[cfg(target_os = "macos")]
    {
        Arc::new(super::driver::macos::MacosDriver::new())
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        Arc::new(crate::driver::null::NullDriver::for_current_platform())
    }
}

// 让 `CuaError` 在没被用到的 cfg 分支里也保持可见，避免 `unused` 警告
#[allow(dead_code)]
fn _assert_error_visible(e: CuaError) -> String {
    e.to_model_string()
}
