//! macOS 驱动。
//!
//! 对应 DSH 的 `cua-macos`（Swift + Accessibility / CoreGraphics / ScreenCaptureKit）。
//! 三条与 Windows 驱动一致、但在这里更容易踩到的规矩：
//!
//! * **应用 id 是 pid**。稳定身份是 bundle id（`app_identity`），授权按它记账。
//! * **坐标是窗口内的点**。截图与点击共用窗口左上角这个原点；Retina 的像素倍率
//!   只影响截图尺寸，会放在截图的 `scale` 字段里返回。
//! * **输入会外泄到焦点窗口**。默认走系统事件流，投给当前前台应用。指针动作在
//!   系统模式下会先把目标应用提上来，否则点击会落到挡在前面的窗口上；`mode:
//!   "background"` 才是「不抢焦点、也不保证生效」的那条路。
//!
//! 权限分两项：读树与模拟输入要「辅助功能」，截图要「屏幕录制」。两者都不在
//! 能力声明里 —— 能力是静态的，权限随时会变，见 [`crate::types::PermissionState`]。

mod ax;
mod capture;
mod cf;
mod input;

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use objc2_app_kit::{
    NSApplicationActivationOptions, NSApplicationActivationPolicy, NSRunningApplication,
    NSWorkspace,
};
use objc2_core_foundation::{CFDictionary, CFString, CGRect};
use objc2_core_graphics::{
    CGRectMakeWithDictionaryRepresentation, CGWindowListCopyWindowInfo, CGWindowListOption,
    kCGWindowBounds, kCGWindowLayer, kCGWindowName, kCGWindowNumber, kCGWindowOwnerName,
    kCGWindowOwnerPID,
};
use objc2_foundation::{NSString, NSURL};
use serde_json::{Value, json};

use crate::driver::CuaDriver;
use crate::geometry;
use crate::types::{
    ActionSpec, Capabilities, CuaError, CuaResult, ErrorCode, PermissionState, Platform, Point,
    Rect, action_schema,
};
use input::Target;

/// 这一版支持的动作。与 Windows 驱动保持同一张表 —— 上层按名字分发，
/// 平台差异藏在实现里，而不是让模型记两套动作名。
const METHODS: &[&str] = &[
    "list_apps",
    "get_state",
    "get_windows",
    "screenshot",
    "activate",
    "show",
    "click",
    "move_mouse",
    "drag",
    "scroll",
    "type_text",
    "press_key",
    "get_tree",
    "invoke",
    "set_value",
    "focus",
    "scroll_into_view",
    "release_inputs",
];

pub struct MacosDriver {
    caps: Capabilities,
    /// 每个应用上次 `get_tree` 用的遍历参数。序号是遍历下标，参数一变整体错位，
    /// `invoke` 必须按同一组参数重走 —— 理由与 Windows 驱动完全相同。
    traversal: Mutex<HashMap<String, (usize, u32)>>,
}

impl MacosDriver {
    pub fn new() -> Self {
        Self {
            caps: Capabilities {
                platform: Platform::Macos,
                methods: METHODS.iter().map(|s| (*s).to_string()).collect(),
                app_level_accessibility: true,
                // 实测结论：`CGEventPostToPid` 投递的鼠标事件在标准 AppKit 应用里
                // 不生效。Finder 侧栏行上跑了对照组——目标在前台（frontmost=true）
                // 和不在前台各点一次，`AXSelected` 都没翻转；同一坐标改用系统流立刻选中。
                // 事件确实进了队列（dispatched=true），只是应用不处理。
                // 所以这里不能再声称「后台指针可用」：能力位写成 true 等于让模型
                // 以为有条稳的路，而那条路是死的。
                background_pointer: false,
                // 键盘仍然默认走系统流 —— 往后台窗口发键在标准 AppKit 应用里
                // 基本不生效，硬说成后台只会让模型以为它打进去了。
                background_input: false,
                system_input: true,
                screenshots: true,
                coordinate_space: None,
                // 模型看到的按键写法要和 Mac 用户看到的一致。
                keystroke_notation: "⌘⇧S（meta=⌘, alt=⌥, ctrl=⌃, shift=⇧）".to_string(),
            },
            traversal: Mutex::new(HashMap::new()),
        }
    }

    fn traversal_for(&self, app: &str) -> (usize, u32) {
        self.traversal
            .lock()
            .ok()
            .and_then(|t| t.get(app).copied())
            .unwrap_or((ax::DEFAULT_MAX_ELEMENTS, ax::DEFAULT_MAX_DEPTH))
    }
}

impl Default for MacosDriver {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl CuaDriver for MacosDriver {
    fn capabilities(&self) -> Capabilities {
        self.caps.clone()
    }

    async fn app_identity(&self, app: &str) -> Option<String> {
        let pid = pid_from(app).ok()?;
        app_identity_for_pid(pid)
    }

    fn permissions(&self) -> Vec<PermissionState> {
        vec![ax::permission(), capture::permission()]
    }

    fn request_permission(&self, kind: &str) -> CuaResult<PermissionState> {
        match kind {
            "accessibility" => {
                let _ = ax::request_trust();
                open_settings("Privacy_Accessibility");
                Ok(ax::permission())
            }
            "screen_recording" => {
                let _ = capture::request_screen_recording();
                open_settings("Privacy_ScreenCapture");
                Ok(capture::permission())
            }
            other => Err(CuaError::invalid_args(format!(
                "不认识的权限 `{other}`（只有 accessibility / screen_recording）"
            ))),
        }
    }

    async fn dispatch(&self, action: &str, args: Value) -> CuaResult<Value> {
        match action {
            "list_apps" => Ok(json!({ "apps": list_apps() })),
            "get_state" => Ok(json!({ "apps": list_apps(), "browsers": [] })),
            "get_windows" => {
                let pid = pid_from(app_arg(&args)?)?;
                let windows: Vec<Value> = windows_for_pid(pid)
                    .iter()
                    .map(|w| {
                        json!({
                            "id": w.id.to_string(),
                            "title": if w.title.is_empty() { w.owner.clone() } else { w.title.clone() },
                            "rect": {
                                "x": w.rect.x,
                                "y": w.rect.y,
                                "width": w.rect.width,
                                "height": w.rect.height,
                            },
                            "layer": w.layer,
                        })
                    })
                    .collect();
                Ok(json!({ "windows": windows }))
            }
            "screenshot" => {
                let pid = pid_from(app_arg(&args)?)?;
                let windows = windows_for_pid(pid);
                let window = match args.get("window").and_then(Value::as_str) {
                    Some(raw) => {
                        let id: u32 = raw.parse().map_err(|_| {
                            CuaError::invalid_args(format!("窗口 id 不是数字: {raw}"))
                        })?;
                        windows
                            .iter()
                            .find(|w| w.id == id)
                            .cloned()
                            .ok_or_else(|| {
                                CuaError::new(
                                    ErrorCode::WindowChanged,
                                    format!("窗口 {id} 已经关闭 —— 先 get_windows"),
                                )
                            })?
                    }
                    None => main_window(&windows)?,
                };
                let shot = capture::capture_window(window.id, window.rect)?;
                Ok(json!({
                    "image": shot.image,
                    "width": shot.width,
                    "height": shot.height,
                    "format": "png",
                    // 图像像素 / 窗口点。Retina 上一般是 2；被长边上限压过之后会更小。
                    "scale": shot.scale,
                    "target": {
                        "x": window.rect.x,
                        "y": window.rect.y,
                        "width": window.rect.width,
                        "height": window.rect.height,
                    },
                }))
            }
            "get_tree" => {
                let app = app_arg(&args)?.to_string();
                let pid = pid_from(&app)?;
                let max_elements = args
                    .get("max_elements")
                    .and_then(Value::as_u64)
                    .map(|v| v.clamp(1, 2000) as usize)
                    .unwrap_or(ax::DEFAULT_MAX_ELEMENTS);
                let max_depth = args
                    .get("max_depth")
                    .and_then(Value::as_u64)
                    .map(|v| v.clamp(1, 32) as u32)
                    .unwrap_or(ax::DEFAULT_MAX_DEPTH);
                if let Ok(mut t) = self.traversal.lock() {
                    t.insert(app.clone(), (max_elements, max_depth));
                }
                ax::tree(pid, max_elements, max_depth)
            }
            "invoke" => {
                let app = app_arg(&args)?.to_string();
                let pid = pid_from(&app)?;
                let index = element_index(&args)?;
                // 叫 `ax_action` 而不是 `action`：扁平工具表里 `action` 已经是
                // 「要做哪个动作」的分发字段，两层同名会让 AX 动作名永远传不进来
                // （实测 `invoke(action: "select")` 只会走到分发层被拒）。
                // 旧调用方仍在传 `action`，保留兜底。
                let action = args
                    .get("ax_action")
                    .and_then(Value::as_str)
                    .or_else(|| args.get("action").and_then(Value::as_str))
                    .unwrap_or("press");
                let (max_elements, max_depth) = self.traversal_for(&app);
                ax::invoke(
                    pid,
                    index,
                    action,
                    expect_arg(&args).as_ref(),
                    max_elements,
                    max_depth,
                )
            }
            "set_value" => {
                let app = app_arg(&args)?.to_string();
                let pid = pid_from(&app)?;
                let index = element_index(&args)?;
                let value = args
                    .get("value")
                    .and_then(Value::as_str)
                    .ok_or_else(|| CuaError::invalid_args("缺少 value"))?;
                let (max_elements, max_depth) = self.traversal_for(&app);
                ax::set_value(
                    pid,
                    index,
                    value,
                    expect_arg(&args).as_ref(),
                    max_elements,
                    max_depth,
                )
            }
            "focus" => {
                let app = app_arg(&args)?.to_string();
                let pid = pid_from(&app)?;
                let index = element_index(&args)?;
                let (max_elements, max_depth) = self.traversal_for(&app);
                let mut out = ax::focus(
                    pid,
                    index,
                    expect_arg(&args).as_ref(),
                    max_elements,
                    max_depth,
                )?;
                // `focus` 刻意不激活应用。但键盘输入只在前台应用里才落地，所以把
                // 这个事实一并交回去 —— 否则模型会把「focus 成功」读成「可以打字了」。
                if let Value::Object(m) = &mut out {
                    m.insert(
                        "frontmost".into(),
                        Value::Bool(frontmost_pid() == Some(pid)),
                    );
                }
                Ok(out)
            }
            "scroll_into_view" => {
                let app = app_arg(&args)?.to_string();
                let pid = pid_from(&app)?;
                let index = element_index(&args)?;
                let (max_elements, max_depth) = self.traversal_for(&app);
                ax::scroll_into_view(
                    pid,
                    index,
                    expect_arg(&args).as_ref(),
                    max_elements,
                    max_depth,
                )
            }
            "activate" => {
                let pid = pid_from(app_arg(&args)?)?;
                // 只回 `dispatched: true` 等于把「发出去」当成「已生效」。
                // 实测确实出现过：`activate` 返回成功，前台却还是别的应用。
                bring_to_front(pid)?;
                Ok(json!({ "dispatched": true, "frontmost": true }))
            }
            "show" => {
                let pid = pid_from(app_arg(&args)?)?;
                activate(pid)?;
                ax::unminimize(pid)?;
                Ok(json!({ "dispatched": true, "window": pid.to_string() }))
            }
            "click" => {
                let pid = pid_from(app_arg(&args)?)?;
                let target = target_arg(&args, pid, Target::DEFAULT)?;
                // 先提前台、再算坐标：激活可能挪动或重新排布窗口，先算就会用旧基准。
                if matches!(target, Target::System) {
                    bring_to_front(pid)?;
                }
                let (point, window) = aim(pid, &args)?;
                if matches!(target, Target::System) {
                    ensure_hit(pid, point)?;
                }
                let count = args
                    .get("count")
                    .and_then(Value::as_u64)
                    .unwrap_or(1)
                    .clamp(1, 3) as u32;
                let button = args.get("button").and_then(Value::as_str).unwrap_or("left");
                input::click(point, button, count, target, Some(window.id))?;
                Ok(json!({
                    "dispatched": true,
                    "x": point.x,
                    "y": point.y,
                    "mode": mode_name(target),
                    "frontmost": is_frontmost(pid),
                    // 坐标基准一起交回去：窗口原点 + 窗口内坐标 = 屏幕落点。
                    // 数字对不上时，一眼就能看出是窗口 rect 变了还是换算错了。
                    "window": {
                        "x": window.rect.x,
                        "y": window.rect.y,
                        "width": window.rect.width,
                        "height": window.rect.height,
                    },
                    "inside": { "x": point.x - window.rect.x, "y": point.y - window.rect.y },
                }))
            }
            "move_mouse" => {
                let pid = pid_from(app_arg(&args)?)?;
                let target = target_arg(&args, pid, Target::DEFAULT)?;
                let (point, window) = aim(pid, &args)?;
                input::move_mouse(point, target, Some(window.id))?;
                Ok(json!({
                    "dispatched": true,
                    "x": point.x,
                    "y": point.y,
                    "mode": mode_name(target),
                    "frontmost": is_frontmost(pid),
                    "window": {
                        "x": window.rect.x,
                        "y": window.rect.y,
                        "width": window.rect.width,
                        "height": window.rect.height,
                    },
                }))
            }
            "drag" => {
                let pid = pid_from(app_arg(&args)?)?;
                let target = target_arg(&args, pid, Target::DEFAULT)?;
                if matches!(target, Target::System) {
                    bring_to_front(pid)?;
                }
                let window = main_window(&windows_for_pid(pid))?;
                let rect = window.rect;
                let from = window_to_screen(
                    rect,
                    Point {
                        x: int_arg(&args, "from_x")?,
                        y: int_arg(&args, "from_y")?,
                    },
                );
                let to = window_to_screen(
                    rect,
                    Point {
                        x: int_arg(&args, "to_x")?,
                        y: int_arg(&args, "to_y")?,
                    },
                );
                if matches!(target, Target::System) {
                    // 两个端点都要确认：拖拽中途滑到别的窗口上一样会出事。
                    ensure_hit(pid, from)?;
                    ensure_hit(pid, to)?;
                }
                input::drag(from, to, target, Some(window.id))?;
                Ok(json!({
                    "dispatched": true,
                    "mode": mode_name(target),
                    "frontmost": is_frontmost(pid),
                    "from": { "x": from.x, "y": from.y },
                    "to": { "x": to.x, "y": to.y },
                    "window": {
                        "x": rect.x,
                        "y": rect.y,
                        "width": rect.width,
                        "height": rect.height,
                    },
                }))
            }
            "scroll" => {
                let pid = pid_from(app_arg(&args)?)?;
                let target = target_arg(&args, pid, Target::DEFAULT)?;
                if matches!(target, Target::System) {
                    bring_to_front(pid)?;
                }
                let (point, window) = aim(pid, &args)?;
                if matches!(target, Target::System) {
                    ensure_hit(pid, point)?;
                }
                input::scroll(point, int_arg(&args, "delta")?, target, Some(window.id))?;
                Ok(json!({
                    "dispatched": true,
                    "mode": mode_name(target),
                    "frontmost": is_frontmost(pid),
                    "x": point.x,
                    "y": point.y,
                    "window": {
                        "x": window.rect.x,
                        "y": window.rect.y,
                        "width": window.rect.width,
                        "height": window.rect.height,
                    },
                }))
            }
            "type_text" => {
                let pid = pid_from(app_arg(&args)?)?;
                let text = args
                    .get("text")
                    .and_then(Value::as_str)
                    .ok_or_else(|| CuaError::invalid_args("缺少 text"))?;
                // 键盘默认走系统流：往后台窗口发键在标准 AppKit 应用里不会生效。
                // 目标不在前台就把它提上来 —— 与指针动作同一条规矩：系统模式的意思是
                // 「这次允许抢焦点」，不是「拒绝服务」。真在后台写字用 set_value。
                let target = target_arg(&args, pid, Target::DEFAULT)?;
                if matches!(target, Target::System) {
                    bring_to_front(pid)?;
                }
                input::type_text(text, target)?;
                Ok(json!({
                    "dispatched": true,
                    "chars": text.chars().count(),
                    "mode": mode_name(target),
                    "frontmost": is_frontmost(pid),
                }))
            }
            "press_key" => {
                let pid = pid_from(app_arg(&args)?)?;
                let key = args
                    .get("key")
                    .and_then(Value::as_str)
                    .ok_or_else(|| CuaError::invalid_args("缺少 key"))?;
                let mods: Vec<&str> = args
                    .get("modifiers")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                let target = target_arg(&args, pid, Target::DEFAULT)?;
                if matches!(target, Target::System) {
                    bring_to_front(pid)?;
                }
                input::press_key(key, &mods, target)?;
                Ok(json!({ "dispatched": true, "mode": mode_name(target) }))
            }
            // 每个动作都是「按下 + 立刻释放」，跨调用没有保持住的键。
            "release_inputs" => Ok(json!({ "released": [] })),
            other => Err(CuaError::new(
                ErrorCode::Unsupported,
                format!("macOS 驱动没有实现 {other}"),
            )),
        }
    }
}

// ---------------------------------------------------------------------------
// 应用与窗口
// ---------------------------------------------------------------------------

/// 契约层随元素下标一起交过来的身份（role + rect）。
///
/// 序号是遍历下标，两次遍历之间界面增减一个元素，整段下标就平移 —— 动作会
/// 静默落到隔壁控件上（实测：按「列表视图」结果是「前进」）。有了身份，驱动
/// 才能在重走之后发现对不上，并把它找回来。
fn expect_arg(args: &Value) -> Option<ax::Expect> {
    let expect = args.get("expect")?;
    let role = expect.get("role")?.as_str()?.to_string();
    let rect = expect.get("rect")?;
    let n = |key: &str| rect.get(key).and_then(Value::as_i64).map(|v| v as i32);
    Some(ax::Expect {
        role,
        rect: Rect::new(n("x")?, n("y")?, n("width")?, n("height")?),
    })
}

/// 应用 id 是 pid 的十进制字符串。用数字而不是 bundle id 当 id，是因为同一个
/// 应用可以被启动多份（尤其是浏览器与 Electron 工具），只有 pid 分得开。
///
/// 名字和 bundle id 也认，大小写不敏感。模型手里最常见的标识就是 `list_apps`
/// 打出来的名字，只认 pid 等于逼它每轮回去抄一遍数字 —— 实测真的会因为写了
/// 名字而卡住一轮。匹配到多个时报错而不是挑一个：同名多开时点错实例，
/// 比报一条错难查得多。
fn pid_from(app: &str) -> CuaResult<i32> {
    if let Ok(pid) = app.parse::<i32>() {
        return Ok(pid);
    }
    let wanted = app.to_lowercase();
    let workspace = NSWorkspace::sharedWorkspace();
    let apps = workspace.runningApplications();
    let mut matched: Vec<(i32, String)> = Vec::new();
    for i in 0..apps.count() {
        let one = apps.objectAtIndex(i);
        if one.activationPolicy() != NSApplicationActivationPolicy::Regular || one.isTerminated() {
            continue;
        }
        let name = one
            .localizedName()
            .map(|s| s.to_string())
            .unwrap_or_default();
        let identity = app_identity_of(&one).unwrap_or_default();
        // 可执行文件名也要认：Finder 的 `localizedName` 是「访达」，模型却会
        // 老老实实写 `Finder`。可执行文件名恰好就是那个英文名。
        let stem = one
            .executableURL()
            .and_then(|url| url.path().map(|p| p.to_string()))
            .and_then(|path| path.rsplit('/').next().map(str::to_string))
            .unwrap_or_default();
        let hit_name = !name.is_empty() && name.to_lowercase() == wanted;
        let hit_identity = !identity.is_empty() && identity.to_lowercase() == wanted;
        let hit_stem = !stem.is_empty() && stem.to_lowercase() == wanted;
        if hit_name || hit_identity || hit_stem {
            matched.push((one.processIdentifier(), name));
        }
    }
    match matched.as_slice() {
        [(pid, _)] => Ok(*pid),
        [] => Err(CuaError::invalid_args(format!(
            "没有在运行的应用叫 `{app}` —— 先用 list_apps 看它的 id 和名字"
        ))),
        many => Err(CuaError::invalid_args(format!(
            "`{app}` 匹配到多个在运行的应用（{}）—— 用 pid 指定要操作哪一个",
            many.iter()
                .map(|(pid, name)| format!("{name}={pid}"))
                .collect::<Vec<_>>()
                .join("、")
        ))),
    }
}

fn list_apps() -> Vec<Value> {
    let windows = all_windows();
    let mut counts: HashMap<i32, usize> = HashMap::new();
    for window in &windows {
        *counts.entry(window.pid).or_default() += 1;
    }

    let workspace = NSWorkspace::sharedWorkspace();
    let apps = workspace.runningApplications();
    let mut out = Vec::new();
    for i in 0..apps.count() {
        let app = apps.objectAtIndex(i);
        // 后台代理（Accessory）与不显示 UI 的进程也会出现在 runningApplications 里，
        // 它们没有可操作的窗口。
        if app.activationPolicy() != NSApplicationActivationPolicy::Regular || app.isTerminated() {
            continue;
        }
        let pid = app.processIdentifier();
        let name = app
            .localizedName()
            .map(|s| s.to_string())
            .unwrap_or_default();
        let identity = app_identity_of(&app).unwrap_or_default();
        if name.is_empty() && identity.is_empty() {
            continue;
        }
        out.push(json!({
            "id": pid.to_string(),
            // 稳定身份：授权按 bundle id 记账，不按 pid
            "identity": identity,
            "name": name,
            "pid": pid,
            "active": app.isActive(),
            "windows": counts.get(&pid).copied().unwrap_or(0),
        }));
    }
    out.sort_by(|a, b| {
        a["name"]
            .as_str()
            .unwrap_or("")
            .to_lowercase()
            .cmp(&b["name"].as_str().unwrap_or("").to_lowercase())
    });
    out
}

fn app_identity_for_pid(pid: i32) -> Option<String> {
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
    app_identity_of(&app)
}

fn app_identity_of(app: &NSRunningApplication) -> Option<String> {
    app.bundleIdentifier()
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            app.executableURL()
                .and_then(|url| url.path().map(|p| p.to_string()))
        })
}

#[derive(Clone, Debug)]
struct WindowInfo {
    id: u32,
    pid: i32,
    title: String,
    owner: String,
    rect: Rect,
    layer: i32,
}

/// 当前屏幕上的普通窗口。
///
/// 没有「屏幕录制」权限时窗口**标题**读不到（系统遮掉），但 pid / 位置 / 尺寸
/// 仍然有 —— 列窗口与点击坐标因此照样能用，只有 `screenshot` 会明确报权限错误。
fn all_windows() -> Vec<WindowInfo> {
    let options =
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(list) = CGWindowListCopyWindowInfo(options, 0) else {
        return Vec::new();
    };

    let key = |key: &'static CFString| -> cf::Ptr { std::ptr::from_ref(key).cast() };
    let mut out = Vec::new();
    // 元素指针只在 `list` 活着时有效；这里整段遍历都持有它。
    let list_ptr: cf::Ptr = std::ptr::from_ref(&*list).cast();

    for dict in cf::array_items(list_ptr) {
        let pid =
            cf::number(cf::dict_get(dict, unsafe { key(kCGWindowOwnerPID) })).unwrap_or(0) as i32;
        let id =
            cf::number(cf::dict_get(dict, unsafe { key(kCGWindowNumber) })).unwrap_or(0) as u32;
        let layer =
            cf::number(cf::dict_get(dict, unsafe { key(kCGWindowLayer) })).unwrap_or(0) as i32;
        if pid == 0 || id == 0 {
            continue;
        }

        let bounds = cf::dict_get(dict, unsafe { key(kCGWindowBounds) });
        if bounds.is_null() {
            continue;
        }
        let mut frame = CGRect::default();
        let ok = unsafe {
            CGRectMakeWithDictionaryRepresentation(
                Some(&*(bounds as *const CFDictionary)),
                &mut frame,
            )
        };
        if !ok {
            continue;
        }
        let rect = Rect::new(
            frame.origin.x.round() as i32,
            frame.origin.y.round() as i32,
            frame.size.width.round() as i32,
            frame.size.height.round() as i32,
        );
        if rect.is_empty() {
            continue;
        }

        out.push(WindowInfo {
            id,
            pid,
            title: cf::string(cf::dict_get(dict, unsafe { key(kCGWindowName) }))
                .unwrap_or_default(),
            owner: cf::string(cf::dict_get(dict, unsafe { key(kCGWindowOwnerName) }))
                .unwrap_or_default(),
            rect,
            layer,
        });
    }
    out
}

fn windows_for_pid(pid: i32) -> Vec<WindowInfo> {
    let mut windows: Vec<WindowInfo> = all_windows().into_iter().filter(|w| w.pid == pid).collect();
    // 普通窗口（layer 0）排前面，同一层里大的排前面：`main_window` 直接取第一个
    // 就够了，模型看到的 `get_windows` 顺序也稳定。
    windows.sort_by_key(|w| {
        (
            w.layer != 0,
            -(i64::from(w.rect.width) * i64::from(w.rect.height)),
        )
    });
    windows
}

/// 主窗口：优先 layer 0 里最大的那个。菜单、浮层、工具提示都不该成为点击原点。
fn main_window(windows: &[WindowInfo]) -> CuaResult<WindowInfo> {
    windows
        .iter()
        .filter(|w| w.layer == 0 && !w.rect.is_empty())
        .max_by_key(|w| i64::from(w.rect.width) * i64::from(w.rect.height))
        .or_else(|| {
            windows
                .iter()
                .filter(|w| !w.rect.is_empty())
                .max_by_key(|w| i64::from(w.rect.width) * i64::from(w.rect.height))
        })
        .cloned()
        .ok_or_else(|| CuaError::new(ErrorCode::WindowChanged, "应用没有可见窗口"))
}

fn activate(pid: i32) -> CuaResult<()> {
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .ok_or_else(|| CuaError::new(ErrorCode::WindowChanged, format!("应用 {pid} 已经退出")))?;
    if app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows) {
        Ok(())
    } else {
        Err(CuaError::new(ErrorCode::Native, "系统拒绝了激活请求"))
    }
}

fn frontmost_pid() -> Option<i32> {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .map(|app| app.processIdentifier())
}

/// 发事件那一刻目标是不是前台应用。
///
/// `mode: "background"` 的投递没有回执：事件进了目标的队列，成没成只有目标自己知道。
/// 而 AppKit 应用对「非前台时收到的投递事件」处理得五花八门，所以「点下去没效果」
/// 到底是投递方式不灵还是当时它不在前台，事后查不出来 —— 只能记录发的那一刻的状态。
fn is_frontmost(pid: i32) -> bool {
    frontmost_pid() == Some(pid)
}

/// 系统模式的前置：把目标应用提到前台，并等到它真的成了前台应用。
///
/// 系统事件按屏幕坐标投递，落在光标下面那个窗口上 —— 目标被别的窗口挡住时，
/// 点击会打到挡在前面的那个窗口里。`activate` 是异步生效的（几十到几百毫秒），
/// 不等它落地就发事件，等于还是点在旧窗口上。
fn bring_to_front(pid: i32) -> CuaResult<()> {
    if frontmost_pid() == Some(pid) {
        return Ok(());
    }
    activate(pid)?;
    ensure_frontmost(pid)
}

/// 等到目标应用成为前台。超时即失败 —— 宁可让模型知道「焦点没切过去」，
/// 也不要让一段字打进用户正在写的文档里。
fn ensure_frontmost(pid: i32) -> CuaResult<()> {
    for _ in 0..15 {
        if frontmost_pid() == Some(pid) {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    Err(CuaError::new(
        ErrorCode::WindowChanged,
        format!(
            "目标应用（pid {pid}）没能成为前台应用 —— 事件会落到别的窗口。先 activate，或确认它还有可显示的窗口"
        ),
    ))
}

fn open_settings(anchor: &str) {
    let url = format!("x-apple.systempreferences:com.apple.preference.security?{anchor}");
    let string = NSString::from_str(&url);
    if let Some(url) = NSURL::URLWithString(&string) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

// ---------------------------------------------------------------------------
// 参数
// ---------------------------------------------------------------------------

fn app_arg(args: &Value) -> CuaResult<&str> {
    args.get("app")
        .and_then(Value::as_str)
        .ok_or_else(|| CuaError::invalid_args("缺少 app"))
}

/// 契约层已经把 `element` 从 `<代际>:<序号>` 改写成了序号。
fn element_index(args: &Value) -> CuaResult<usize> {
    args.get("element")
        .and_then(Value::as_u64)
        .map(|v| v as usize)
        .ok_or_else(|| CuaError::invalid_args("缺少元素序号"))
}

fn int_arg(args: &Value, name: &str) -> CuaResult<i32> {
    args.get(name)
        .and_then(Value::as_i64)
        .map(|v| v as i32)
        .ok_or_else(|| CuaError::invalid_args(format!("缺少整数参数 {name}")))
}

/// 窗口相对坐标 → 屏幕绝对坐标，并夹在窗口里。窗口本身一并带出来 ——
/// 调用方要拿它的 id 做后台投递的标记，拿它的 rect 做落点诊断。
fn aim(pid: i32, args: &Value) -> CuaResult<(Point, WindowInfo)> {
    let x = int_arg(args, "x")?;
    let y = int_arg(args, "y")?;
    let window = main_window(&windows_for_pid(pid))?;
    let rect = window.rect;
    let point = if args
        .get("relative")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        geometry::relative_to_window(x, y, rect.width, rect.height)
    } else {
        Point { x, y }
    };
    Ok((window_to_screen(rect, point), window))
}

/// 系统投递前确认：这个屏幕点上真正是目标应用。
///
/// 判据用无障碍点位命中（`AXUIElementCopyElementAtPosition`），**不用**窗口列表：
/// 实测 `CGWindowListCopyWindowInfo` 的顺序不是视觉堆叠顺序 —— 程序坞有一张覆盖
/// 全屏的 layer 20 窗口会排在真窗口前面，跨 Space 的窗口也会一并列出，按矩形判断
/// 会得出「落点上最上层是程序坞」这种结论。无障碍命中走的是系统真正的命中测试。
fn ensure_hit(pid: i32, point: Point) -> CuaResult<()> {
    // 没有辅助功能权限时连点击本身都发不出去，没必要在这里重复报同一个错。
    if !ax::trusted() {
        return Ok(());
    }
    let Some(owner) = ax::pid_at(point.x, point.y) else {
        // 点上没有任何元素（桌面空白处）：点下去是安全的，不拦。
        return Ok(());
    };
    if owner == pid {
        return Ok(());
    }
    Err(CuaError::new(
        ErrorCode::WindowChanged,
        format!(
            "落点 ({}, {}) 属于「{}」(pid {})，不是目标应用 —— 点下去会打在它上面。\
             把目标窗口露出来，或改用 mode: \"background\"",
            point.x,
            point.y,
            app_name(owner),
            owner
        ),
    ))
}

/// pid → 给人看的应用名。拿不到就退回 pid。
fn app_name(pid: i32) -> String {
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .and_then(|app| app.localizedName().map(|name| name.to_string()))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| format!("pid {pid}"))
}

/// 解析 `mode`。指针动作默认 `background`（光标不动、焦点不变），键盘动作默认
/// `system`（往后台窗口发键基本不生效，静默失败比要求激活更糟）。
fn target_arg(args: &Value, pid: i32, default: Target) -> CuaResult<Target> {
    // 只有**没传**才回落默认值。传了但不是两个合法字符串（`1`、`true`、`null`）
    // 一律报错 —— 静默当成默认值会让模型以为它换到了 system，实际什么都没变。
    match args.get("mode") {
        None => Ok(default),
        Some(Value::String(mode)) if mode == "background" => Ok(Target::Pid(pid)),
        Some(Value::String(mode)) if mode == "system" => Ok(Target::System),
        Some(other) => Err(CuaError::invalid_args(format!(
            "mode 只能是 `background` / `system`，收到 {other}"
        ))),
    }
}

fn mode_name(target: Target) -> &'static str {
    match target {
        Target::System => "system",
        Target::Pid(_) => "background",
    }
}

/// 窗口内坐标 → 屏幕坐标。
///
/// **夹取必须在窗口内空间做，不能先夹屏幕空间再平移。** 之前写成
/// `absolute(rect, rect.clamp(p))`，而 `Rect::clamp` 的边界是屏幕坐标：
/// 窗口原点在 (193, 137) 时，窗口内的 x=110 会被当成「比窗口左边还靠左」夹到
/// 193，再平移一次变成 386 —— 点就飘到行尾去了。窗口越靠右下，偏得越多。
fn window_to_screen(rect: Rect, local: Point) -> Point {
    let clamp = |v: i32, len: i32| if len <= 0 { 0 } else { v.clamp(0, len - 1) };
    Point {
        x: rect.x + clamp(local.x, rect.width),
        y: rect.y + clamp(local.y, rect.height),
    }
}

/// 给工具层用的动作表。与 `Capabilities::methods` 保持一致。
pub fn actions() -> Vec<ActionSpec> {
    METHODS
        .iter()
        .filter_map(|name| crate::driver::find_action(name))
        .filter(|spec| action_schema(spec.name).is_some())
        .copied()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_local_coordinates_survive_a_window_away_from_the_origin() {
        // 实测漏过来的形状：窗口原点 (193, 137)，行中心在窗口内 (110, 164)。
        // 旧写法把它夹到屏幕左边界再平移一次，落点变成 (386, 301) —— 行尾。
        let rect = Rect::new(193, 137, 920, 436);
        assert_eq!(
            window_to_screen(rect, Point { x: 110, y: 164 }),
            Point { x: 303, y: 301 }
        );
    }

    #[test]
    fn window_local_coordinates_are_clamped_inside_the_window() {
        let rect = Rect::new(193, 137, 920, 436);
        assert_eq!(
            window_to_screen(rect, Point { x: -50, y: -50 }),
            Point { x: 193, y: 137 }
        );
        assert_eq!(
            window_to_screen(rect, Point { x: 5000, y: 5000 }),
            Point { x: 1112, y: 572 }
        );
    }

    #[test]
    fn empty_window_does_not_produce_a_stray_click() {
        assert_eq!(
            window_to_screen(Rect::empty(), Point { x: 7, y: 7 }),
            Point { x: 0, y: 0 }
        );
    }

    fn window(id: u32, pid: i32, x: i32, y: i32, w: i32, h: i32, layer: i32) -> WindowInfo {
        WindowInfo {
            id,
            pid,
            title: String::new(),
            owner: "Test".into(),
            rect: Rect::new(x, y, w, h),
            layer,
        }
    }

    #[test]
    fn app_id_must_be_a_pid() {
        assert_eq!(pid_from("12345").unwrap(), 12345);
        assert_eq!(
            pid_from("com.apple.Safari").unwrap_err().code,
            ErrorCode::InvalidArgs
        );
        assert_eq!(pid_from("").unwrap_err().code, ErrorCode::InvalidArgs);
    }

    #[test]
    fn main_window_prefers_normal_layers_and_area() {
        let windows = vec![
            window(1, 7, 0, 0, 1200, 40, 25),   // 菜单栏浮层
            window(2, 7, 10, 10, 400, 300, 0),  // 小窗口
            window(3, 7, 20, 20, 1000, 700, 0), // 主窗口
        ];
        assert_eq!(main_window(&windows).unwrap().id, 3);
    }

    #[test]
    fn main_window_falls_back_when_only_panels_exist() {
        let windows = vec![window(9, 7, 0, 0, 300, 200, 3)];
        assert_eq!(main_window(&windows).unwrap().id, 9);
        assert_eq!(main_window(&[]).unwrap_err().code, ErrorCode::WindowChanged);
    }

    #[test]
    fn windows_are_ordered_by_layer_then_area() {
        let mut windows = [
            window(1, 7, 0, 0, 10, 10, 0),
            window(2, 7, 0, 0, 100, 100, 0),
            window(3, 7, 0, 0, 999, 999, 5),
        ];
        windows.sort_by_key(|w| {
            (
                w.layer != 0,
                -(i64::from(w.rect.width) * i64::from(w.rect.height)),
            )
        });
        assert_eq!(
            windows.iter().map(|w| w.id).collect::<Vec<_>>(),
            vec![2, 1, 3]
        );
    }

    #[test]
    fn action_table_matches_the_capabilities() {
        let driver = MacosDriver::new();
        let caps = driver.capabilities();
        for spec in actions() {
            assert!(
                caps.supports(spec.name),
                "动作 {} 在表里但没写进能力声明",
                spec.name
            );
        }
    }

    #[test]
    fn input_defaults_to_effective_delivery() {
        // 效果优先：没传 mode 时走系统投递，光标会动、前台会切，但点击一定落下。
        assert_eq!(Target::DEFAULT, Target::System);
        assert_eq!(
            target_arg(&json!({}), 42, Target::DEFAULT).unwrap(),
            Target::System
        );
        // 显式写的 mode 压过默认值，两个方向都要能翻。
        assert_eq!(
            target_arg(&json!({ "mode": "background" }), 42, Target::DEFAULT).unwrap(),
            Target::Pid(42)
        );
        assert_eq!(
            target_arg(&json!({ "mode": "system" }), 42, Target::Pid(42)).unwrap(),
            Target::System
        );
    }

    #[test]
    fn unknown_mode_is_rejected_instead_of_silently_falling_back() {
        let err = target_arg(&json!({ "mode": "steal" }), 42, Target::System).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidArgs);
        // 非字符串同样不接受：JSON 里 1 / true 都不该被当成「有 mode」。
        let err = target_arg(&json!({ "mode": 1 }), 42, Target::System).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidArgs);
    }

    #[test]
    fn mode_name_reports_what_actually_happened() {
        assert_eq!(mode_name(Target::System), "system");
        assert_eq!(mode_name(Target::Pid(7)), "background");
    }

    #[test]
    fn pointer_actions_accept_a_mode_argument_in_the_schema() {
        for action in ["click", "move_mouse", "drag", "scroll"] {
            let schema = action_schema(action).expect(action);
            let modes: Vec<&str> = schema["properties"]["mode"]["enum"]
                .as_array()
                .expect("指针动作要有 mode")
                .iter()
                .filter_map(Value::as_str)
                .collect();
            assert_eq!(modes, vec!["background", "system"], "{action}");
        }
        for action in ["type_text", "press_key"] {
            let schema = action_schema(action).expect(action);
            assert!(schema["properties"]["mode"].is_object(), "{action}");
        }
    }

    #[test]
    fn background_pointer_is_not_claimed_on_macos() {
        // 这条能力位决定模型会不会把 `mode: "background"` 当默认。Finder 上的
        // 对照实验（前台 / 非前台各一次）都没让 `AXSelected` 翻转，同一坐标改用
        // 系统流立刻选中 —— 后台指针在 AppKit 上不生效，别再把这个位写成 true。
        assert!(!MacosDriver::new().capabilities().background_pointer);
    }
}
