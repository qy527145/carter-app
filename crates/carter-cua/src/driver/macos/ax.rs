//! 无障碍树（AXUIElement）：读树、`invoke`、`set_value`，以及「辅助功能」权限。
//!
//! ## 为什么属性名要自己声明
//!
//! ## 为什么属性名要自己构造
//!
//! `kAXChildrenAttribute` 这类在头文件里是 `#define ... CFSTR("AXChildren")` 宏，
//! 不是 HIServices 导出的数据符号 —— 按 `extern static` 声明会在链接期失败。
//! 这里按同样的字符串在运行期构造并缓存（见 [`key`]）。
//!
//! ## 为什么每次操作都重新遍历
//!
//! 和 Windows 的 UIA 驱动同一个理由：元素序号是 BFS 下标，界面在两次调用之间
//! 已经变了；缓存住 `AXUIElementRef` 只会更早拿到失效元素。契约层的「代际」
//! 保证树没换过，这里再按**同一组**遍历参数重走一遍，序号才对得上。
//!
//! ## 没有权限时
//!
//! 未授予「辅助功能」时 AX 调用会返回 `kAXErrorAPIDisabled` / `CannotComplete`。
//! 不把它翻译成一个清晰的错误，模型会以为「这个应用没有控件」而一直换路重试。
//! 所以这里统一翻成 `PERMISSION_DENIED`，并写明去哪打开。

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

use objc2_core_foundation::{CFBoolean, CFDictionary, CFRetained, CFString};
use serde_json::{Value, json};

use super::cf::{self, Owned, Ptr};
use crate::types::{CuaError, CuaResult, ErrorCode, PermissionState, Rect};

/// 一次遍历的最多元素数与最大深度。与 Windows 驱动保持同一组默认值：
/// 参数影响元素序号，两个平台的口径不一样的话，模型的经验就换不过去。
pub const DEFAULT_MAX_ELEMENTS: usize = 300;
pub const DEFAULT_MAX_DEPTH: u32 = 8;

const HINT: &str = "系统设置 → 隐私与安全性 → 辅助功能，勾选运行 carter 的程序（开发时通常是终端或 target/debug 下的可执行文件）";

pub type Element = Ptr;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXUIElementCreateApplication(pid: i32) -> Element;
    fn AXUIElementCreateSystemWide() -> Element;
    fn AXUIElementCopyElementAtPosition(
        application: Element,
        x: f32,
        y: f32,
        element: *mut Ptr,
    ) -> i32;
    fn AXUIElementGetPid(element: Element, pid: *mut i32) -> i32;
    fn AXUIElementCopyAttributeValue(element: Element, attribute: Ptr, value: *mut Ptr) -> i32;
    fn AXUIElementSetAttributeValue(element: Element, attribute: Ptr, value: Ptr) -> i32;
    fn AXUIElementPerformAction(element: Element, action: Ptr) -> i32;
    fn AXUIElementSetMessagingTimeout(element: Element, timeout: f32) -> i32;
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: Ptr) -> u8;
    fn AXValueGetValue(value: Ptr, the_type: u32, value_ptr: *mut c_void) -> u8;
}

/// 属性名 / 动作名的 CFString。
///
/// 头文件里它们是 `#define kAXChildrenAttribute CFSTR("AXChildren")` 这样的宏，
/// **不是**导出的数据符号 —— 按 `extern static` 声明会在链接期找不到。这里按同一批
/// 字符串在运行期构造，并缓存指针：常量数量固定，进程存活期间一直用，故意不释放。
fn key(name: &'static str) -> Ptr {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    static KEYS: OnceLock<Mutex<HashMap<&'static str, usize>>> = OnceLock::new();
    let cache = KEYS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut cache = match cache.lock() {
        Ok(cache) => cache,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Some(ptr) = cache.get(name) {
        return *ptr as Ptr;
    }
    let string = CFString::from_static_str(name);
    let ptr = std::ptr::from_ref(&*string).cast::<c_void>();
    std::mem::forget(string);
    cache.insert(name, ptr as usize);
    ptr
}

// AXValue 的类型枚举（AXValueConstants.h）。
const AX_VALUE_CG_POINT: u32 = 1;
const AX_VALUE_CG_SIZE: u32 = 2;

// AXError：只有要单独处理的几个，其余一律落到通用消息里。
const AX_ERROR_CANNOT_COMPLETE: i32 = -25204;
const AX_ERROR_INVALID_UI_ELEMENT: i32 = -25202;
const AX_ERROR_ATTRIBUTE_UNSUPPORTED: i32 = -25205;
const AX_ERROR_ACTION_UNSUPPORTED: i32 = -25206;
const AX_ERROR_NO_VALUE: i32 = -25212;
const AX_ERROR_API_DISABLED: i32 = -25211;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGSize {
    width: f64,
    height: f64,
}

// ---------------------------------------------------------------------------
// 权限
// ---------------------------------------------------------------------------

pub fn trusted() -> bool {
    unsafe { AXIsProcessTrusted() != 0 }
}

pub fn permission() -> PermissionState {
    PermissionState {
        kind: "accessibility".into(),
        name: "辅助功能".into(),
        granted: trusted(),
        hint: HINT.into(),
    }
}

/// 屏幕上某个点真正属于哪个应用。
///
/// 这是「这次点击会不会打到别人家里」唯一可靠的判据。`CGWindowListCopyWindowInfo`
/// 的顺序**不是**视觉堆叠顺序：程序坞有一张覆盖全屏的 layer 20 窗口，跨 Space 的
/// 窗口也会一并列出，按矩形判断会得出「落点上最上层是程序坞」这种离谱结论。
/// 无障碍点位命中走的是系统真正的命中测试，返回的就是事件会落到的那一层。
///
/// `None` 表示这个点上没有任何元素（桌面空白处），或者系统没能给出答案 ——
/// 两种情况都不该拦着点击。
pub fn pid_at(x: i32, y: i32) -> Option<i32> {
    if !trusted() {
        return None;
    }
    unsafe {
        let system = Owned::new(AXUIElementCreateSystemWide())?;
        let mut element: Ptr = std::ptr::null();
        let code =
            AXUIElementCopyElementAtPosition(system.as_ptr(), x as f32, y as f32, &mut element);
        if code != 0 || element.is_null() {
            return None;
        }
        let element = Owned::new(element)?;
        let mut pid: i32 = 0;
        if AXUIElementGetPid(element.as_ptr(), &mut pid) != 0 || pid <= 0 {
            return None;
        }
        Some(pid)
    }
}

/// 主动弹一次系统对话框。**只在进程内第一次需要时弹** —— 每次调用都弹会把
/// 用户逼疯，而 TCC 的对话框一旦被拒绝，再调也只是沉默。
pub fn request_trust() -> bool {
    let options = prompt_options();
    let granted = unsafe { AXIsProcessTrustedWithOptions(std::ptr::from_ref(&*options).cast()) };
    granted != 0
}

fn prompt_options() -> CFRetained<CFDictionary<CFString, CFBoolean>> {
    // 键的名字就是它的内容，不必再链接一次 kAXTrustedCheckOptionPrompt 符号。
    let key = CFString::from_static_str("AXTrustedCheckOptionPrompt");
    let value = CFBoolean::new(true);
    let keys = [&*key];
    let values = [value];
    // from_slices 返回 +1；调用方持有到 AX 调用结束，Drop 时释放一次。
    CFDictionary::<CFString, CFBoolean>::from_slices(&keys, &values)
}

fn prompt_once() {
    static PROMPTED: AtomicBool = AtomicBool::new(false);
    if !PROMPTED.swap(true, Ordering::SeqCst) {
        let _ = request_trust();
    }
}

fn ensure_trusted() -> CuaResult<()> {
    if trusted() {
        return Ok(());
    }
    prompt_once();
    Err(CuaError::new(
        ErrorCode::PermissionDenied,
        format!("需要「辅助功能」权限：{HINT}"),
    ))
}

// ---------------------------------------------------------------------------
// 基本读取
// ---------------------------------------------------------------------------

fn attr(element: Element, name: Ptr) -> Option<Owned> {
    if element.is_null() {
        return None;
    }
    let mut out: Ptr = std::ptr::null();
    let code = unsafe { AXUIElementCopyAttributeValue(element, name, &mut out) };
    if code == 0 { Owned::new(out) } else { None }
}

fn attr_string(element: Element, name: Ptr) -> Option<String> {
    attr(element, name).and_then(|v| cf::string(v.as_ptr()))
}

fn attr_bool(element: Element, name: Ptr) -> Option<bool> {
    attr(element, name).and_then(|v| cf::boolean(v.as_ptr()))
}

fn attr_array(element: Element, name: Ptr) -> Vec<Owned> {
    let Some(value) = attr(element, name) else {
        return Vec::new();
    };
    cf::array_items(value.as_ptr())
        .into_iter()
        // 先把每个元素 retain 住，再让 value 释放 —— 顺序反了就是悬垂指针。
        .filter_map(|child| unsafe { Owned::retain(child) })
        .collect()
}

fn attr_point(element: Element) -> Option<CGPoint> {
    let value = attr(element, key("AXPosition"))?;
    let mut point = CGPoint::default();
    let ok = unsafe {
        AXValueGetValue(
            value.as_ptr(),
            AX_VALUE_CG_POINT,
            (&raw mut point).cast::<c_void>(),
        )
    };
    (ok != 0).then_some(point)
}

fn attr_size(element: Element) -> Option<CGSize> {
    let value = attr(element, key("AXSize"))?;
    let mut size = CGSize::default();
    let ok = unsafe {
        AXValueGetValue(
            value.as_ptr(),
            AX_VALUE_CG_SIZE,
            (&raw mut size).cast::<c_void>(),
        )
    };
    (ok != 0).then_some(size)
}

fn rect_of(element: Element) -> Rect {
    match (attr_point(element), attr_size(element)) {
        (Some(p), Some(s)) => Rect::new(
            p.x.round() as i32,
            p.y.round() as i32,
            s.width.round() as i32,
            s.height.round() as i32,
        ),
        _ => Rect::empty(),
    }
}

/// 值得读 `AXValue` 的角色。别的控件读一次只是白白多一次跨进程调用。
fn value_bearing(role: &str) -> bool {
    matches!(
        role,
        "AXTextField"
            | "AXTextArea"
            | "AXComboBox"
            | "AXCheckBox"
            | "AXRadioButton"
            | "AXSlider"
            | "AXStaticText"
            | "AXPopUpButton"
            | "AXSearchField"
            | "AXIncrementor"
            | "AXProgressIndicator"
    )
}

/// `AXTextField` → `text_field`。两个平台的 `role` 用同一种口径，
/// 模型在 Windows 上学会的判断换台机器还能用。
fn role_name(role: &str) -> String {
    let raw = role.strip_prefix("AX").unwrap_or(role);
    let mut out = String::with_capacity(raw.len() + 4);
    for (i, c) in raw.chars().enumerate() {
        if c.is_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    if out.is_empty() {
        "unknown".into()
    } else {
        out
    }
}

fn describe(element: Element, index: usize) -> Value {
    let role_raw = attr_string(element, key("AXRole")).unwrap_or_default();
    let role = role_name(&role_raw);
    let subrole = attr_string(element, key("AXSubrole")).unwrap_or_default();
    let title = attr_string(element, key("AXTitle")).unwrap_or_default();
    let description = attr_string(element, key("AXDescription")).unwrap_or_default();
    let identifier = attr_string(element, key("AXIdentifier")).unwrap_or_default();
    let enabled = attr_bool(element, key("AXEnabled")).unwrap_or(true);
    let focused = attr_bool(element, key("AXFocused")).unwrap_or(false);
    // 选中态是「这次点击到底有没有生效」最直接的证据：列表点选、勾选框、
    // 分段控件都靠它。少了这一项，验证动作是否生效只能靠截图比对。
    let selected = attr_bool(element, key("AXSelected")).unwrap_or(false);
    let value = if value_bearing(&role_raw) {
        attr(element, key("AXValue")).and_then(|v| cf::value_string(v.as_ptr()))
    } else {
        None
    };
    let rect = rect_of(element);
    let name = if !title.is_empty() {
        title
    } else if !description.is_empty() {
        description
    } else {
        String::new()
    };

    json!({
        "index": index,
        "role": role,
        "subrole": role_name(&subrole),
        "name": name,
        "identifier": identifier,
        "enabled": enabled,
        "focused": focused,
        "selected": selected,
        "value": value,
        "rect": {
            "x": rect.x,
            "y": rect.y,
            "width": rect.width,
            "height": rect.height,
        },
    })
}

// ---------------------------------------------------------------------------
// 遍历
// ---------------------------------------------------------------------------

fn app_element(pid: i32) -> CuaResult<Owned> {
    let element = unsafe { AXUIElementCreateApplication(pid) };
    let Some(app) = Owned::new(element) else {
        return Err(CuaError::new(
            ErrorCode::WindowChanged,
            format!("应用 {pid} 不存在或已经退出"),
        ));
    };
    // 默认的跨进程等待可以长达几十秒 —— 一个卡死的应用不能把整轮对话拖住。
    // 超时会让该应用的属性读取统一失败，返回的也是能看懂的错误。
    unsafe { AXUIElementSetMessagingTimeout(app.as_ptr(), 1.5) };
    Ok(app)
}

fn walk(root: Owned, max_elements: usize, max_depth: u32) -> Vec<Owned> {
    let mut out: Vec<Owned> = Vec::with_capacity(max_elements.min(128));
    let mut frontier: VecDeque<(Owned, u32)> = VecDeque::new();
    frontier.push_back((root, 0));

    while let Some((element, depth)) = frontier.pop_front() {
        if out.len() >= max_elements {
            break;
        }
        // AX 的消息超时是**逐元素**的：根节点设了不会往下继承。每个元素都设一次，
        // 否则一个卡死的内层控件仍然能把整轮调用挂住几十秒。
        unsafe { AXUIElementSetMessagingTimeout(element.as_ptr(), 1.5) };

        let children = if depth < max_depth {
            if depth == 0 {
                // 从窗口开始，而不是从应用的 `AXChildren` 开始：后者第一个通常是
                // 菜单栏，几百个菜单项会把元素预算吃光，真正的内容反而进不来。
                // 功能键（⌘ 快捷键）仍然可以走 `press_key`。
                let windows = attr_array(element.as_ptr(), key("AXWindows"));
                if windows.is_empty() {
                    attr_array(element.as_ptr(), key("AXChildren"))
                } else {
                    windows
                }
            } else {
                attr_array(element.as_ptr(), key("AXChildren"))
            }
        } else {
            Vec::new()
        };
        out.push(element);
        for child in children {
            if out.len() + frontier.len() >= max_elements {
                break;
            }
            frontier.push_back((child, depth + 1));
        }
    }
    out
}

/// 契约层交过来的元素身份：这一代那个下标上本该是什么控件。
#[derive(Clone, Debug)]
pub struct Expect {
    pub role: String,
    pub rect: Rect,
}

fn matches(element: Element, expect: &Expect) -> bool {
    let role = attr_string(element, key("AXRole")).unwrap_or_default();
    role_name(&role) == expect.role && rect_of(element) == expect.rect
}

/// 按下标取元素，并对一下身份。
///
/// 返回的第二个值表示「序号漂了，是按身份找回来的」。序号只是遍历下标：两次
/// 遍历之间目标窗口多或少一个零散元素（进度条、正在消失的提示），后面整段就
/// 平移。实测按「列表视图」落到了「前进」，两次偏移一次 1、一次 2。
///
/// 所以这里不迷信下标：对得上就用；对不上就按 role + rect 在整个新遍历里找回
/// 那个控件；仍然找不到才报错。**绝不在一个对不上的元素上执行动作** —— 静默
/// 打到隔壁控件，比点偏坐标危险得多。
fn element_at(
    pid: i32,
    index: usize,
    expect: Option<&Expect>,
    max_elements: usize,
    max_depth: u32,
) -> CuaResult<(Owned, bool)> {
    let app = app_element(pid)?;
    let elements = walk(app, max_elements, max_depth);
    let direct_ok = match expect {
        None => index < elements.len(),
        Some(want) => elements
            .get(index)
            .is_some_and(|element| matches(element.as_ptr(), want)),
    };
    if direct_ok {
        return elements
            .into_iter()
            .nth(index)
            .map(|e| (e, false))
            .ok_or_else(|| {
                CuaError::new(
                    ErrorCode::ElementStale,
                    format!("序号 {index} 超出本次遍历范围 —— 重新 get_tree"),
                )
            });
    }
    if let Some(want) = expect {
        for element in elements {
            if matches(element.as_ptr(), want) {
                return Ok((element, true));
            }
        }
        return Err(CuaError::new(
            ErrorCode::ElementStale,
            format!(
                "序号 {index} 上已经不是原来那个元素，按 role={} rect={:?} 也没找回目标 —— 界面变化太大，重新 get_tree",
                want.role, want.rect
            ),
        ));
    }
    Err(CuaError::new(
        ErrorCode::ElementStale,
        format!("序号 {index} 超出本次遍历范围 —— 重新 get_tree"),
    ))
}

/// 读一整个应用的无障碍树。
pub fn tree(pid: i32, max_elements: usize, max_depth: u32) -> CuaResult<Value> {
    ensure_trusted()?;
    let app = app_element(pid)?;
    let elements = walk(app, max_elements, max_depth);
    let mut out = Vec::with_capacity(elements.len());
    for (i, element) in elements.iter().enumerate() {
        out.push(describe(element.as_ptr(), i));
    }
    Ok(json!({
        "elements": out,
        "truncated": elements.len() >= max_elements,
    }))
}

/// 元素支持的 AX 动作名白名单。
///
/// 模型只传短名，真正的 `AX<Something>` 字符串在这里定死 —— 让模型自由拼一个
/// 动作名只是给了它一条把错误拼写变成「元素不支持」的路。
fn ax_action(name: &str) -> Option<&'static str> {
    Some(match name {
        "" | "press" => "AXPress",
        "confirm" => "AXConfirm",
        "cancel" => "AXCancel",
        "show_menu" => "AXShowMenu",
        "increment" => "AXIncrement",
        "decrement" => "AXDecrement",
        "pick" => "AXPick",
        _ => return None,
    })
}

/// 元素操作分两类：能 `AXUIElementPerformAction` 的，和只能写属性的。
enum AxStep {
    Perform(&'static str),
    /// 写 `AXSelected`。
    ///
    /// 选中**不是**动作。Finder 的大纲行（`AXOutline` / `subrole=outline_row`）
    /// 明确不实现 `AXPress`，但 `AXSelected` 是可写的 —— 这是这类控件唯一的
    /// 选中入口。把它当成「又一个动作名」会得到一条「元素不支持」的假报错。
    Selected(bool),
}

fn ax_step(name: &str) -> Option<AxStep> {
    Some(match name {
        "select" => AxStep::Selected(true),
        "deselect" => AxStep::Selected(false),
        other => AxStep::Perform(ax_action(other)?),
    })
}

/// 触发元素上的一个动作（默认 `AXPress`）。**不移动指针、不改变焦点。**
pub fn invoke(
    pid: i32,
    index: usize,
    action: &str,
    expect: Option<&Expect>,
    max_elements: usize,
    max_depth: u32,
) -> CuaResult<Value> {
    ensure_trusted()?;
    // 先解析动作再走树：动作名拼错时不该先白遍历一遍。
    let step = ax_step(action)
        .ok_or_else(|| CuaError::invalid_args(format!("不认识的元素动作 `{action}`")))?;
    let (element, relocated) = element_at(pid, index, expect, max_elements, max_depth)?;
    match step {
        AxStep::Selected(flag) => set_selected(pid, &element, index, flag, max_elements, max_depth),
        AxStep::Perform(named) => {
            let code = unsafe { AXUIElementPerformAction(element.as_ptr(), key(named)) };
            match code {
                0 => Ok(json!({
                    "dispatched": true,
                    "action": named,
                    "relocated": relocated,
                    "element": brief(element.as_ptr()),
                })),
                AX_ERROR_ACTION_UNSUPPORTED => Err(CuaError::new(
                    ErrorCode::Native,
                    format!(
                        "元素 {index} 不支持 {named}（可能不是按钮，或该动作不适用于它）—— 改用 click，或换一个元素"
                    ),
                )),
                other => Err(ax_error(other, named)),
            }
        }
    }
}

/// 写一个布尔属性，返回 AX 错误码。
fn write_bool(element: Element, name: Ptr, flag: bool) -> i32 {
    let value = CFBoolean::new(flag);
    let raw = std::ptr::from_ref(value).cast::<c_void>();
    unsafe { AXUIElementSetAttributeValue(element, name, raw) }
}

fn read_selected(element: Element) -> Option<bool> {
    attr_bool(element, key("AXSelected"))
}

/// 元素身份。动作回执里带上它，回答的是「我到底按了什么」。
///
/// 序号是遍历出来的下标，模型看到的树又是压缩、截断过的 —— 两边一旦错位，
/// 动作会稳稳落在隔壁元素上，而回执只写 `dispatched: true`，谁也看不出来。
/// 实测撞见过一次：按的是「分栏视图」，界面切成了「图标视图」。
fn brief(element: Element) -> Value {
    let rect = rect_of(element);
    let title = attr_string(element, key("AXTitle"))
        .filter(|s| !s.is_empty())
        .or_else(|| attr_string(element, key("AXDescription")))
        .unwrap_or_default();
    json!({
        "role": attr_string(element, key("AXRole")).unwrap_or_default(),
        "subrole": attr_string(element, key("AXSubrole")).unwrap_or_default(),
        "title": title,
        "rect": { "x": rect.x, "y": rect.y, "width": rect.width, "height": rect.height },
    })
}

/// 重新遍历一遍，按 role + 矩形找回同一个元素，读它**现在**的选中状态。
///
/// 不能拿刚写过的那个 `AXUIElementRef` 读回来：写入可能让目标应用重建视图
/// （Finder 的侧栏就是一例），旧引用当场失效，读什么都返回 `None` —— 看起来像
/// 「写不进去」，其实界面已经被那一下改过了。实测就栽在这里：读回 `None`，
/// 分不清是没生效还是元素没了。
fn recheck(pid: i32, role: &str, rect: Rect, max_elements: usize, max_depth: u32) -> Option<bool> {
    let app = app_element(pid).ok()?;
    for element in walk(app, max_elements, max_depth) {
        let at = element.as_ptr();
        if !role.is_empty() && attr_string(at, key("AXRole")).as_deref() != Some(role) {
            continue;
        }
        if rect_of(at) == rect {
            return read_selected(at);
        }
    }
    None
}

/// 选中/取消选中。
///
/// 不能只写元素自己的 `AXSelected` 就报成功 —— **实测过**：Finder 的大纲行
/// 写 `AXSelected` 返回 0（成功），读回来还是 `false`。所以这里三枪连打，每一枪
/// 都重新遍历、按 role + 矩形找回那个元素再读，最后仍然没变就报错，
/// 绝不回一个假的 `selected: true`。
///
/// 三枪的顺序按代价排：
/// 1. 元素自己的 `AXSelected`；
/// 2. 它下面 cell 的 `AXSelected`（有些表格把状态挂在 cell 上）；
/// 3. 往上找能接受 `AXSelectedRows` 的容器 —— 大纲和表格的选中权威在容器上。
fn set_selected(
    pid: i32,
    element: &Owned,
    index: usize,
    flag: bool,
    max_elements: usize,
    max_depth: u32,
) -> CuaResult<Value> {
    let at = element.as_ptr();
    let role = attr_string(at, key("AXRole")).unwrap_or_default();
    let rect = rect_of(at);
    // 每一枪打完都这样验收：重新遍历找回来读一次，不信旧引用。
    let verify = |via: &str| -> Option<Value> {
        (recheck(pid, &role, rect, max_elements, max_depth) == Some(flag)).then(
            || json!({ "dispatched": true, "selected": flag, "via": via, "element": brief(at) }),
        )
    };

    let _ = write_bool(at, key("AXSelected"), flag);
    if let Some(done) = verify("AXSelected") {
        return Ok(done);
    }

    for cell in attr_array(at, key("AXChildren")) {
        let _ = write_bool(cell.as_ptr(), key("AXSelected"), flag);
        if let Some(done) = verify("cell") {
            return Ok(done);
        }
    }

    let rows: Vec<cf::Ptr> = if flag { vec![at] } else { Vec::new() };
    let Some(rows) = cf::array_of(&rows) else {
        return Err(CuaError::new(
            ErrorCode::Internal,
            "建不出 AXSelectedRows 数组",
        ));
    };
    let mut parent = attr_array(at, key("AXParent")).into_iter().next();
    for _ in 0..6 {
        let Some(node) = parent else { break };
        let code = unsafe {
            AXUIElementSetAttributeValue(node.as_ptr(), key("AXSelectedRows"), rows.as_ptr())
        };
        if code == 0
            && let Some(done) = verify("AXSelectedRows")
        {
            return Ok(done);
        }
        parent = attr_array(node.as_ptr(), key("AXParent"))
            .into_iter()
            .next();
    }

    // 写完之后那个位置还有没有同一个元素，本身就是结论：没了说明这次写入改变了
    // 界面（视图被重建、甚至被导航走了）；还在但状态没变，才是真的写不进去。
    Err(CuaError::new(
        ErrorCode::Native,
        match recheck(pid, &role, rect, max_elements, max_depth) {
            Some(now) => format!(
                "元素 {index}（{} @ {:?}）的选中状态写不进去：试过 AXSelected、子 cell、上溯 6 层的 AXSelectedRows，重新遍历后仍是 selected={now} —— 改用 click",
                if role.is_empty() {
                    "未知 role"
                } else {
                    &role
                },
                rect
            ),
            None => format!(
                "元素 {index}（{} @ {:?}）在这一下写入之后不见了 —— 界面被改变了（视图重建或被导航走）。先 get_tree 看现在是什么状态，不要重复这一下",
                if role.is_empty() {
                    "未知 role"
                } else {
                    &role
                },
                rect
            ),
        },
    ))
}

/// 把输入焦点设到元素上。
///
/// 这一步**不激活应用、不靠近窗口、不移动指针** —— 只是告诉目标应用「下次键盘
/// 输入给这个控件」。它通常和 `set_value` 二选一：能写 `AXValue` 就不必先要焦点。
pub fn focus(
    pid: i32,
    index: usize,
    expect: Option<&Expect>,
    max_elements: usize,
    max_depth: u32,
) -> CuaResult<Value> {
    ensure_trusted()?;
    let (element, relocated) = element_at(pid, index, expect, max_elements, max_depth)?;
    let yes = CFBoolean::new(true);
    let value = std::ptr::from_ref(yes).cast::<c_void>();
    let code = unsafe { AXUIElementSetAttributeValue(element.as_ptr(), key("AXFocused"), value) };
    match code {
        0 => Ok(json!({ "dispatched": true, "focused": index, "relocated": relocated })),
        AX_ERROR_ATTRIBUTE_UNSUPPORTED => Err(CuaError::new(
            ErrorCode::Native,
            format!("元素 {index} 不接受焦点（可能不是可聚焦控件）—— 改用 click"),
        )),
        other => Err(ax_error(other, "AXFocused")),
    }
}

/// 把元素滚进可见区域（`AXScrollToVisible`）。元素在列表下方时的无指针做法。
pub fn scroll_into_view(
    pid: i32,
    index: usize,
    expect: Option<&Expect>,
    max_elements: usize,
    max_depth: u32,
) -> CuaResult<Value> {
    ensure_trusted()?;
    let (element, relocated) = element_at(pid, index, expect, max_elements, max_depth)?;
    let code = unsafe { AXUIElementPerformAction(element.as_ptr(), key("AXScrollToVisible")) };
    match code {
        0 => Ok(json!({ "dispatched": true, "relocated": relocated })),
        AX_ERROR_ACTION_UNSUPPORTED => Err(CuaError::new(
            ErrorCode::Native,
            format!("元素 {index} 不支持滚动到可见 —— 改用 scroll"),
        )),
        other => Err(ax_error(other, "AXScrollToVisible")),
    }
}

/// 直接写 `AXValue`。比模拟键盘可靠：不依赖焦点，也不会把输入法搅进来。
pub fn set_value(
    pid: i32,
    index: usize,
    value: &str,
    expect: Option<&Expect>,
    max_elements: usize,
    max_depth: u32,
) -> CuaResult<Value> {
    ensure_trusted()?;
    let (element, relocated) = element_at(pid, index, expect, max_elements, max_depth)?;
    let cf_value = CFString::from_str(value);
    let code = unsafe {
        AXUIElementSetAttributeValue(
            element.as_ptr(),
            key("AXValue"),
            std::ptr::from_ref(&*cf_value).cast::<c_void>(),
        )
    };
    match code {
        0 => Ok(json!({ "dispatched": true, "relocated": relocated })),
        AX_ERROR_ATTRIBUTE_UNSUPPORTED => Err(CuaError::new(
            ErrorCode::Native,
            format!("元素 {index} 不支持写 Value（可能不是输入框）—— 改用 type_text"),
        )),
        other => Err(ax_error(other, "AXSetValue")),
    }
}

/// 把所有最小化的窗口还原。`show` 动作在 macOS 上就是这个。
pub fn unminimize(pid: i32) -> CuaResult<()> {
    ensure_trusted()?;
    let app = app_element(pid)?;
    let false_value = CFBoolean::new(false);
    let value = std::ptr::from_ref(false_value).cast::<c_void>();
    for window in attr_array(app.as_ptr(), key("AXWindows")) {
        unsafe { AXUIElementSetAttributeValue(window.as_ptr(), key("AXMinimized"), value) };
    }
    Ok(())
}

/// AX 的错误码 → 契约层的错误。**错误即数据**：模型看到 `PERMISSION_DENIED`
/// 才会停下来问人，看到 `NATIVE_ERROR` 会一直换参数重试。
fn ax_error(code: i32, what: &str) -> CuaError {
    match code {
        AX_ERROR_API_DISABLED | AX_ERROR_CANNOT_COMPLETE => {
            // CannotComplete 在没有「辅助功能」权限时最常出现，其次是应用真的卡住。
            if !trusted() {
                prompt_once();
                CuaError::new(
                    ErrorCode::PermissionDenied,
                    format!("需要「辅助功能」权限：{HINT}"),
                )
            } else {
                CuaError::new(
                    ErrorCode::Native,
                    format!("{what}: 应用没有响应无障碍请求（可能被系统保护或正在卡顿）"),
                )
            }
        }
        AX_ERROR_INVALID_UI_ELEMENT => CuaError::new(
            ErrorCode::WindowChanged,
            format!("{what}: 元素已经失效 —— 重新 get_tree"),
        ),
        AX_ERROR_ATTRIBUTE_UNSUPPORTED => {
            CuaError::new(ErrorCode::Native, format!("{what}: 元素不支持这个属性"))
        }
        AX_ERROR_NO_VALUE => CuaError::new(ErrorCode::Native, format!("{what}: 元素没有这个值")),
        _ => CuaError::new(ErrorCode::Native, format!("{what} 失败（AX 错误 {code}）")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_names_follow_the_windows_vocabulary() {
        assert_eq!(role_name("AXButton"), "button");
        assert_eq!(role_name("AXTextField"), "text_field");
        assert_eq!(role_name("AXMenuItem"), "menu_item");
        assert_eq!(role_name("AXScrollArea"), "scroll_area");
        assert_eq!(role_name("AXWindow"), "window");
        // 没有 AX 前缀的也照样处理
        assert_eq!(role_name("Group"), "group");
        assert_eq!(role_name(""), "unknown");
    }

    #[test]
    fn only_known_roles_are_read_for_values() {
        assert!(value_bearing("AXTextField"));
        assert!(value_bearing("AXCheckBox"));
        assert!(!value_bearing("AXButton"));
        assert!(!value_bearing("AXWindow"));
    }

    #[test]
    fn permission_is_reported_without_prompting() {
        // 只查状态：这里不该弹窗。granted 的真假取决于跑测试的机器。
        let state = permission();
        assert_eq!(state.kind, "accessibility");
        assert_eq!(state.name, "辅助功能");
        assert!(!state.hint.is_empty());
    }

    #[test]
    fn ax_action_whitelist_accepts_short_names_only() {
        assert_eq!(ax_action("press"), Some("AXPress"));
        assert_eq!(ax_action(""), Some("AXPress"));
        assert_eq!(ax_action("confirm"), Some("AXConfirm"));
        assert_eq!(ax_action("show_menu"), Some("AXShowMenu"));
        assert_eq!(ax_action("decrement"), Some("AXDecrement"));
        // 已经带 AX 前缀的、或者干脆不认识的，一律拒绝 —— 让模型自己拼
        // 动作名只会把拼写错误变成一条「元素不支持」的假报错。
        assert_eq!(ax_action("AXPress"), None);
        assert_eq!(ax_action("terminate"), None);
        // 选中不是动作，不该出现在动作表里。
        assert_eq!(ax_action("select"), None);
    }

    #[test]
    fn selection_is_a_property_not_an_action() {
        // Finder 的大纲行不实现 AXPress，只认 AXSelected。把它编进动作表会得到
        // 「元素不支持 press」这种假报错 —— 实测已经踩过一次。
        assert!(matches!(ax_step("select"), Some(AxStep::Selected(true))));
        assert!(matches!(ax_step("deselect"), Some(AxStep::Selected(false))));
        assert!(matches!(ax_step("press"), Some(AxStep::Perform("AXPress"))));
        assert!(ax_step("AXSelected").is_none());
    }

    #[test]
    fn schema_enum_matches_the_action_whitelist() {
        let schema = crate::types::action_schema("invoke").expect("invoke");
        // 参数叫 `ax_action`：`action` 在扁平工具表里已经被分发层占用了。
        let names: Vec<&str> = schema["properties"]["ax_action"]["enum"]
            .as_array()
            .expect("invoke 要有 ax_action 参数")
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        assert!(!names.is_empty());
        for name in names {
            assert!(
                ax_step(name).is_some(),
                "schema 里列的 `{name}` 没有对应的 AX 动作"
            );
        }
    }
}
