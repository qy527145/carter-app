//! 跨平台共享的类型与约定。

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// 几何
// ---------------------------------------------------------------------------

/// 屏幕坐标。物理像素还是逻辑像素由 `Capabilities::coordinate_space` 声明；
/// 契约层只保证「驱动给的坐标」与「驱动吃的坐标」是同一个空间。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// 空矩形（应用没有窗口、或窗口被最小化到 0×0）。
    pub const fn empty() -> Self {
        Self::new(0, 0, 0, 0)
    }

    pub fn is_empty(&self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.y >= self.y && p.x < self.x + self.width && p.y < self.y + self.height
    }

    /// 夹到矩形里。坐标写歪了不该直接把整台机器点一遍。
    pub fn clamp(&self, p: Point) -> Point {
        if self.is_empty() {
            return Point {
                x: self.x,
                y: self.y,
            };
        }
        Point {
            x: p.x.clamp(self.x, self.x + self.width - 1),
            y: p.y.clamp(self.y, self.y + self.height - 1),
        }
    }
}

// ---------------------------------------------------------------------------
// 干扰等级
// ---------------------------------------------------------------------------

/// 一次操作对用户的打扰程度。数字越大越不打扰 —— 与 DSH 的
/// least-disruption ladder 一一对应。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Disruption {
    /// 真接管系统鼠标/键盘。用户正在打字时会被抢走。
    SystemInput = 1,
    /// 把应用提到前台（焦点变了）。
    Foreground = 2,
    /// 还原最小化的窗口。
    Restore = 3,
    /// 后台干活，不改焦点。**默认目标，做不到才往上退。**
    Background = 4,
}

impl Disruption {
    /// 越过「后台」这条线就要单独征求同意 —— 后台操作是用户感知不到的，
    /// 从 L4 退到 L3/L2/L1 每一步都会被看见。
    pub fn needs_escalation(self) -> bool {
        self < Disruption::Background
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Disruption::SystemInput => "system_input",
            Disruption::Foreground => "foreground",
            Disruption::Restore => "restore",
            Disruption::Background => "background",
        }
    }
}

// ---------------------------------------------------------------------------
// 动作目录
// ---------------------------------------------------------------------------

/// 驱动声明的一个动作。
///
/// 参数 schema 单独用 [`action_schema`] 取，而不是塞进来：schema 是给模型看的
/// 大块 JSON，动作表要在每轮组装工具时读，两者寿命不一样。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActionSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub disruption: Disruption,
    /// 这个动作必须点名一个应用（意味着要先过应用级授权）。
    pub app_scoped: bool,
}

/// 动作参数的 JSON Schema。
///
/// 与 DSH 的 `getActionSchema(action)` 同义：schema 是运行时属性，不是编译期常量，
/// 模型可以在缺参数时自己问一次。
pub fn action_schema(action: &str) -> Option<serde_json::Value> {
    use serde_json::json;

    let app = json!({ "type": "string", "description": "应用 id，来自 list_apps；也接受它的名字或 bundle id（同名多开会要求改用 pid）" });
    let x = json!({ "type": "integer", "description": "窗口内绝对像素 X" });
    let y = json!({ "type": "integer", "description": "窗口内绝对像素 Y" });
    let mode = json!({
        "type": "string",
        "enum": ["background", "system"],
        "description": "system（默认）：接管真实鼠标键盘，会移动光标并把目标应用提到前台，但点击一定落在你指的位置；background：不移动光标、不切换前台应用，只把事件投递进目标进程 —— macOS 上对标准 AppKit 应用实测不生效，别把它当默认，只在 system 会打断用户且失败可接受时用"
    });

    Some(match action {
        "list_apps" => json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        "get_state" => json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        "get_windows" => json!({
            "type": "object",
            "properties": { "app": app },
            "required": ["app"],
            "additionalProperties": false
        }),
        "get_tree" => json!({
            "type": "object",
            "properties": {
                "app": app,
                "max_elements": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": 2000,
                    "description": "最多读多少个元素，默认 200。先小后大：缺控件再调大，别一上来读几百个"
                },
                "max_depth": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": 32,
                    "description": "最多遍历几层，默认 8"
                },
                "show_diff": {
                    "type": "boolean",
                    "description": "第二次起传 true：只返回变化/新增的元素；未变化的元素 id 继续有效"
                }
            },
            "required": ["app"],
            "additionalProperties": false
        }),
        "screenshot" => json!({
            "type": "object",
            "properties": { "app": app, "window": { "type": "string" } },
            "required": ["app"],
            "additionalProperties": false
        }),
        "activate" => json!({
            "type": "object", "properties": { "app": app }, "required": ["app"], "additionalProperties": false
        }),
        "show" => json!({
            "type": "object",
            "properties": { "app": app, "window": { "type": "string" } },
            "required": ["app"],
            "additionalProperties": false
        }),
        "click" => json!({
            "type": "object",
            "properties": {
                "app": app,
                "x": x,
                "y": y,
                "button": { "type": "string", "enum": ["left", "right", "middle"] },
                "count": { "type": "integer", "minimum": 1, "maximum": 3 },
                "relative": { "type": "boolean", "description": "true 时 x/y 取 0-999 的相对值" },
                "mode": mode
            },
            "required": ["app", "x", "y"],
            "additionalProperties": false
        }),
        "move_mouse" => json!({
            "type": "object",
            "properties": { "app": app, "x": x, "y": y, "relative": { "type": "boolean" }, "mode": mode },
            "required": ["app", "x", "y"],
            "additionalProperties": false
        }),
        "drag" => json!({
            "type": "object",
            "properties": {
                "app": app, "from_x": x, "from_y": y, "to_x": x, "to_y": y, "mode": mode
            },
            "required": ["app", "from_x", "from_y", "to_x", "to_y"],
            "additionalProperties": false
        }),
        "scroll" => json!({
            "type": "object",
            "properties": {
                "app": app,
                "x": x,
                "y": y,
                "delta": { "type": "integer", "description": "正数向下" },
                "mode": mode
            },
            "required": ["app", "x", "y", "delta"],
            "additionalProperties": false
        }),
        "type_text" => json!({
            "type": "object",
            "description": "接管真实键盘敲字。控件能写 AXValue 就用 set_value，别用这个",
            "properties": { "app": app, "text": { "type": "string" }, "mode": mode },
            "required": ["app", "text"],
            "additionalProperties": false
        }),
        "press_key" => json!({
            "type": "object",
            "properties": {
                "app": app,
                "key": { "type": "string", "description": "键名，如 Enter / Tab / A / F5" },
                "modifiers": { "type": "array", "items": { "type": "string", "enum": ["ctrl", "alt", "shift", "meta"] } },
                "mode": mode
            },
            "required": ["app", "key"],
            "additionalProperties": false
        }),
        "invoke" => json!({
            "type": "object",
            "properties": {
                "app": app,
                "element": { "type": "string", "description": "来自 get_tree 的元素 id" },
                "ax_action": {
                    "type": "string",
                    "enum": ["press", "confirm", "cancel", "show_menu", "increment", "decrement", "pick", "select", "deselect"],
                    "description": "要触发的无障碍动作，默认 press。select/deselect 写 AXSelected —— 列表行、大纲行、表格单元格大多只认这个，不实现 press"
                }
            },
            "required": ["app", "element"],
            "additionalProperties": false
        }),
        "focus" => json!({
            "type": "object",
            "properties": {
                "app": app,
                "element": { "type": "string", "description": "来自 get_tree 的元素 id" }
            },
            "required": ["app", "element"],
            "additionalProperties": false
        }),
        "scroll_into_view" => json!({
            "type": "object",
            "properties": {
                "app": app,
                "element": { "type": "string", "description": "来自 get_tree 的元素 id" }
            },
            "required": ["app", "element"],
            "additionalProperties": false
        }),
        "set_value" => json!({
            "type": "object",
            "description": "写元素的 AXValue，写字的默认方式：不抢焦点、不进用户的键盘",
            "properties": {
                "app": app,
                "element": { "type": "string" },
                "value": { "type": "string" }
            },
            "required": ["app", "element", "value"],
            "additionalProperties": false
        }),
        "release_inputs" => {
            json!({ "type": "object", "properties": {}, "additionalProperties": false })
        }
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// 权限
// ---------------------------------------------------------------------------

/// 平台级权限的状态。macOS 的 TCC（辅助功能 / 屏幕录制）是这一类；
/// Windows 上目前为空 —— UAC 与它不是一个形状，硬套只会让两边都别扭。
///
/// 和 [`Capabilities`] 的区别：能力是「驱动实现了什么」，权限是「用户让不让用」。
/// 前者编译期就固定，后者随时会变，而且**没有权限时能力其实还在**，只是调用会失败。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermissionState {
    /// 机器名，界面与动作都用它：`accessibility` / `screen_recording`。
    pub kind: String,
    /// 给人看的名字：`辅助功能` / `屏幕录制`。
    pub name: String,
    pub granted: bool,
    /// 没授予时去哪打开、为什么需要它。授予了也保留着一句话作为说明。
    pub hint: String,
}

// ---------------------------------------------------------------------------
// 能力
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Windows,
    Macos,
    Linux,
    Android,
    Ios,
    Unsupported,
}

impl Platform {
    pub fn current() -> Self {
        #[cfg(target_os = "windows")]
        {
            Platform::Windows
        }
        #[cfg(target_os = "macos")]
        {
            Platform::Macos
        }
        #[cfg(target_os = "linux")]
        {
            Platform::Linux
        }
        #[cfg(target_os = "android")]
        {
            Platform::Android
        }
        #[cfg(target_os = "ios")]
        {
            Platform::Ios
        }
        #[cfg(not(any(
            target_os = "windows",
            target_os = "macos",
            target_os = "linux",
            target_os = "android",
            target_os = "ios"
        )))]
        {
            Platform::Unsupported
        }
    }
}

/// 驱动在安装时就固定下来的能力声明。**运行期不再变** —— 变的是权限状态，
/// 那是 [`policy`](crate::policy) 的事。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Capabilities {
    pub platform: Platform,
    /// 支持的动作名。模型只该看到这些。
    pub methods: Vec<String>,
    /// 能不能读到应用级无障碍树（否则只能靠截图 + 坐标）。
    pub app_level_accessibility: bool,
    /// 指针动作（`click` / `drag` / `scroll` / `move_mouse`）能不能在**不移动系统
    /// 光标、不改焦点的前提下**投递。true 时这几个动作默认走后台，`mode: "system"`
    /// 才真的接管鼠标。
    pub background_pointer: bool,
    /// 能不能在**不改焦点**的前提下点击/输入。false 时所有指针与键盘操作都是
    /// L1（系统输入），界面上要按这个提示用户。
    ///
    /// 与 [`Self::background_pointer`] 分开，是因为两者在 macOS 上真的不一样：
    /// 指针可以完全不惊动用户地投递，键盘在标准 AppKit 应用里却要求窗口是 key
    /// window —— 合成一个「键盘也能后台」的能力位只会让模型以为它打进去了。
    pub background_input: bool,
    /// 能不能请求真正的系统鼠标键盘。false 时 `use_system_input` 一律拒绝。
    pub system_input: bool,
    pub screenshots: bool,
    /// 驱动认的坐标空间。截图与点击都按这个尺寸归一。
    pub coordinate_space: Option<(u32, u32)>,
    /// 键盘范围的说明文本，例如 "⇧⌘S" 还是 "Ctrl+Shift+S"。
    pub keystroke_notation: String,
}

impl Capabilities {
    /// 什么都不会的驱动。移动端与未实现的平台用它 —— 报错信息要能指明缺什么。
    pub fn unsupported(platform: Platform, reason: &str) -> Self {
        Self {
            platform,
            methods: Vec::new(),
            app_level_accessibility: false,
            background_pointer: false,
            background_input: false,
            system_input: false,
            screenshots: false,
            coordinate_space: None,
            keystroke_notation: reason.to_string(),
        }
    }

    pub fn supports(&self, action: &str) -> bool {
        self.methods.iter().any(|m| m == action)
    }
}

// ---------------------------------------------------------------------------
// 错误
// ---------------------------------------------------------------------------

/// 错误码。与 DSH 的 Error 类对齐 —— 名字是给模型看的，模型靠它决定下一步
/// （`WINDOW_CHANGED` 就重读树，`APP_ACCESS_DENIED` 就换路或问人）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    /// 用户没批准这个应用。
    AppAccessDenied,
    /// 系统级权限没开（macOS 的辅助功能 / 屏幕录制）。和应用级授权是两回事：
    /// 应用明明已授权，但系统根本不允许本进程碰别的程序。
    PermissionDenied,
    /// 平台不支持询问（没有 consent 界面），需要走 allow 模式。
    AppApprovalUnavailable,
    /// 原生调用超时。
    NativeTimeout,
    /// 当前模型路由收不到图片。
    ModelDoesNotSupportImages,
    /// 这一步必须先截图。
    ScreenshotRequired,
    /// 窗口在操作前变了。
    WindowChanged,
    /// 元素 id 属于旧快照。
    ElementStale,
    /// 当前平台不支持这个能力。
    Unsupported,
    /// 参数不对。
    InvalidArgs,
    /// 被取消。
    Cancelled,
    /// 其它原生失败。
    Native,
    /// 契约层自己的 bug 或内部状态坏了。
    Internal,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::AppAccessDenied => "APP_ACCESS_DENIED",
            ErrorCode::PermissionDenied => "PERMISSION_DENIED",
            ErrorCode::AppApprovalUnavailable => "APP_APPROVAL_UNAVAILABLE",
            ErrorCode::NativeTimeout => "NATIVE_TIMEOUT",
            ErrorCode::ModelDoesNotSupportImages => "MODEL_DOES_NOT_SUPPORT_IMAGES",
            ErrorCode::ScreenshotRequired => "SCREENSHOT_REQUIRED",
            ErrorCode::WindowChanged => "WINDOW_CHANGED",
            ErrorCode::ElementStale => "ELEMENT_STALE",
            ErrorCode::Unsupported => "UNSUPPORTED",
            ErrorCode::InvalidArgs => "INVALID_ARGS",
            ErrorCode::Cancelled => "ABORTED",
            ErrorCode::Native => "NATIVE_ERROR",
            ErrorCode::Internal => "INTERNAL",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CuaError {
    pub code: ErrorCode,
    pub message: String,
}

impl CuaError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn unsupported(what: impl std::fmt::Display) -> Self {
        Self::new(ErrorCode::Unsupported, format!("{what}"))
    }

    pub fn invalid_args(what: impl std::fmt::Display) -> Self {
        Self::new(ErrorCode::InvalidArgs, format!("{what}"))
    }

    /// 回灌给模型的字符串。**错误即数据**：带码，模型才分得清该重试还是该换路。
    pub fn to_model_string(&self) -> String {
        format!("{}: {}", self.code.as_str(), self.message)
    }
}

impl std::fmt::Display for CuaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for CuaError {}

pub type CuaResult<T> = std::result::Result<T, CuaError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_covers_every_declared_action() {
        // 动作表与 schema 表必须一一对应：漏一个，模型拿到的是空参数定义，
        // 它会开始瞎猜字段名。
        for spec in crate::driver::advertised_actions() {
            assert!(
                action_schema(spec.name).is_some(),
                "动作 {} 没有参数 schema",
                spec.name
            );
        }
        assert!(action_schema("no_such_action").is_none());
    }

    #[test]
    fn clamp_keeps_inside_window() {
        let r = Rect::new(100, 100, 50, 20);
        assert_eq!(r.clamp(Point { x: 0, y: 0 }), Point { x: 100, y: 100 });
        assert_eq!(r.clamp(Point { x: 999, y: 999 }), Point { x: 149, y: 119 });
        assert!(r.contains(Point { x: 149, y: 119 }));
        assert!(!r.contains(Point { x: 150, y: 119 }));
    }

    #[test]
    fn empty_rect_does_not_panic_on_clamp() {
        let r = Rect::empty();
        assert_eq!(r.clamp(Point { x: 5, y: 5 }), Point { x: 0, y: 0 });
        assert!(r.is_empty());
    }

    #[test]
    fn disruption_ladder_matches_dsh() {
        assert!(Disruption::SystemInput < Disruption::Foreground);
        assert!(Disruption::Foreground < Disruption::Restore);
        assert!(Disruption::Restore < Disruption::Background);
        assert!(!Disruption::Background.needs_escalation());
        assert!(Disruption::SystemInput.needs_escalation());
    }

    #[test]
    fn error_strings_are_namespaced() {
        let e = CuaError::new(ErrorCode::ElementStale, "element 3:7 is from snapshot 2");
        assert_eq!(
            e.to_model_string(),
            "ELEMENT_STALE: element 3:7 is from snapshot 2"
        );
    }
}
