//! 输入：CGEvent。
//!
//! ## 只做「按下 + 立刻释放」
//!
//! 和 Windows 驱动同一条规矩：一次调用里按下的键一定在同一次调用里松开。
//! `release_inputs` 因此是空操作 —— 但动作保留，工具层的 schema 不必为平台改。
//!
//! ## 修饰键为什么只设 flags，不单独发修饰键事件
//!
//! 真实的键盘会先发一次 Command 的 keydown，再在后续按键事件上带
//! `MaskCommand` 标记。合成时只看标记就够了（`CGEventSetFlags`），单独补发
//! 修饰键反而会在部分应用里产生两次「按下 Command」的边沿。
//!
//! ## 权限
//!
//! 向别的应用投递合成事件需要「辅助功能」权限。没有权限时事件会被系统静默丢掉 ——
//! 静默失败是最难排查的一种，所以每个动作前都先查一次，明确报 `PERMISSION_DENIED`。

use objc2_core_foundation::{CFRetained, CGPoint};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
    CGEventType, CGMouseButton, CGScrollEventUnit,
};

use super::ax;
use crate::types::{CuaError, CuaResult, ErrorCode, Point};

/// 事件投递目标。这是「后台操作」与「接管输入」之间的唯一开关。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// 全局事件流（HID tap）。指针真的挪过去，落在哪个窗口上就算哪个窗口 ——
    /// 用户正在别处操作时会被直接打断。
    System,
    /// 直接投进目标进程的事件队列，不进全局流。
    ///
    /// 三条推论：硬件光标不动、用户在别处敲的字不受影响、前台应用不切换。
    /// 代价是**没有任何回执** —— 投递成功不等于动作生效：窗口不是 key window 时，
    /// 多数 AppKit 应用会把后台送来的鼠标点击直接丢掉，所以这里只报 `dispatched`。
    Pid(i32),
}

impl Target {
    /// 指针与键盘动作的默认投递目标：**效果优先**。
    ///
    /// 后台投递（`Pid`）没有回执 —— 投递成功不等于动作生效，窗口不是 key window
    /// 时多数 AppKit 应用会把点击直接丢掉。既然两种方式里只能选一个当默认，
    /// 就选那个「一定落下去」的：宁可见到光标动，也不要点了没反应。
    ///
    /// 想要无感时显式传 `mode: "background"`。
    pub const DEFAULT: Target = Target::System;
}

thread_local! {
    /// 私有事件源。
    ///
    /// 传 `None` 时事件继承 combined session state：用户物理按住 Shift 时，agent
    /// 敲的字会被 Shift 掉；按住 ⌘ 时，agent 的点击会变成 ⌘-click。私有源让合成
    /// 事件的修饰键状态只来自我们自己，物理键盘按成什么样都不影响。
    ///
    /// 放线程局部而不是 `static`：`CGEventSource` 不是 `Sync`，进不了全局静态。
    /// 顺带也保证了它在整个线程存活期间都在 —— 事件的内部引用不会悬空。
    static SOURCE: Option<CFRetained<CGEventSource>> =
        CGEventSource::new(CGEventSourceStateID::Private);
}

fn post(event: &CGEvent, target: Target) {
    match target {
        Target::System => CGEvent::post(CGEventTapLocation::HIDEventTap, Some(event)),
        Target::Pid(pid) => CGEvent::post_to_pid(pid, Some(event)),
    }
}

/// 把事件标记成「发生在某个窗口上」。
///
/// 后台投递时，目标应用靠这两个字段决定把事件路由给哪一层视图；不填的话事件
/// 会落到 app 自己身上，子视图的命中测试经常对不上。系统投递本来就带着真实的
/// 光标位置，不需要也不应该覆盖。
fn tag_window(event: &CGEvent, target: Target, window: Option<u32>) {
    if !matches!(target, Target::Pid(_)) {
        return;
    }
    let Some(id) = window else { return };
    for field in [
        CGEventField::MouseEventWindowUnderMousePointer,
        CGEventField::MouseEventWindowUnderMousePointerThatCanHandleThisEvent,
    ] {
        CGEvent::set_integer_value_field(Some(event), field, i64::from(id));
    }
}

fn mouse_event(
    kind: CGEventType,
    point: Point,
    button: CGMouseButton,
    target: Target,
    window: Option<u32>,
) -> CuaResult<CFRetained<CGEvent>> {
    let location = CGPoint {
        x: f64::from(point.x),
        y: f64::from(point.y),
    };
    let event = SOURCE
        .with(|source| CGEvent::new_mouse_event(source.as_deref(), kind, location, button))
        .ok_or_else(|| {
            CuaError::new(
                ErrorCode::Native,
                "CGEventCreateMouseEvent 返回空 —— 输入事件被系统拒绝",
            )
        })?;
    tag_window(&event, target, window);
    Ok(event)
}

fn ensure_input_allowed() -> CuaResult<()> {
    if ax::trusted() {
        Ok(())
    } else {
        Err(CuaError::new(
            ErrorCode::PermissionDenied,
            "需要「辅助功能」权限才能模拟鼠标键盘：系统设置 → 隐私与安全性 → 辅助功能",
        ))
    }
}

/// 指针移到指定位置。
///
/// `System` 是真的把光标挪过去；`Pid` 只给目标应用发一条 `MouseMoved`，用来更新
/// 它内部的 hover / tracking area —— 系统光标一动不动，用户看不出有人在动鼠标。
pub fn move_mouse(point: Point, target: Target, window: Option<u32>) -> CuaResult<()> {
    let event = mouse_event(
        CGEventType::MouseMoved,
        point,
        CGMouseButton::Left,
        target,
        window,
    )?;
    post(&event, target);
    Ok(())
}

fn button_types(button: &str) -> CuaResult<(CGEventType, CGEventType, CGMouseButton)> {
    Ok(match button {
        "left" => (
            CGEventType::LeftMouseDown,
            CGEventType::LeftMouseUp,
            CGMouseButton::Left,
        ),
        "right" => (
            CGEventType::RightMouseDown,
            CGEventType::RightMouseUp,
            CGMouseButton::Right,
        ),
        "middle" => (
            CGEventType::OtherMouseDown,
            CGEventType::OtherMouseUp,
            CGMouseButton::Center,
        ),
        other => {
            return Err(CuaError::invalid_args(format!("不认识的鼠标键: {other}")));
        }
    })
}

/// 在指定位置点击。`count` > 1 时连续点，靠 `MouseEventClickState` 让系统
/// 认出是双击 / 三击，而不是三次独立单击。
pub fn click(
    point: Point,
    button: &str,
    count: u32,
    target: Target,
    window: Option<u32>,
) -> CuaResult<()> {
    ensure_input_allowed()?;
    let (down, up, cg_button) = button_types(button)?;
    // 先发一次移动：部分应用只认「移动过」的点击。后台模式下这一条并不挪光标，
    // 它负责唤醒目标窗口的 tracking area。
    move_mouse(point, target, window)?;
    for i in 1..=count.max(1) {
        let down_event = mouse_event(down, point, cg_button, target, window)?;
        CGEvent::set_integer_value_field(
            Some(&down_event),
            CGEventField::MouseEventClickState,
            i64::from(i),
        );
        post(&down_event, target);

        let up_event = mouse_event(up, point, cg_button, target, window)?;
        CGEvent::set_integer_value_field(
            Some(&up_event),
            CGEventField::MouseEventClickState,
            i64::from(i),
        );
        post(&up_event, target);
    }
    Ok(())
}

/// 按住左键从一点拖到另一点。分几步走：一次性跳过去，很多控件认不出是拖拽。
pub fn drag(from: Point, to: Point, target: Target, window: Option<u32>) -> CuaResult<()> {
    ensure_input_allowed()?;
    move_mouse(from, target, window)?;
    let down = mouse_event(
        CGEventType::LeftMouseDown,
        from,
        CGMouseButton::Left,
        target,
        window,
    )?;
    post(&down, target);
    for i in 1..=8 {
        let interpolated = Point {
            x: from.x + (to.x - from.x) * i / 8,
            y: from.y + (to.y - from.y) * i / 8,
        };
        let moved = mouse_event(
            CGEventType::LeftMouseDragged,
            interpolated,
            CGMouseButton::Left,
            target,
            window,
        )?;
        post(&moved, target);
    }
    let up = mouse_event(
        CGEventType::LeftMouseUp,
        to,
        CGMouseButton::Left,
        target,
        window,
    )?;
    post(&up, target);
    Ok(())
}

/// 在指定位置滚动。`delta` 正数向下（与 Windows 驱动的口径一致）。
pub fn scroll(point: Point, delta: i32, target: Target, window: Option<u32>) -> CuaResult<()> {
    ensure_input_allowed()?;
    move_mouse(point, target, window)?;
    // CGEvent 的 wheel1 正数是向上滚，这里取反。
    let event = SOURCE
        .with(|source| {
            CGEvent::new_scroll_wheel_event2(
                source.as_deref(),
                CGScrollEventUnit::Line,
                1,
                -delta,
                0,
                0,
            )
        })
        .ok_or_else(|| CuaError::new(ErrorCode::Native, "CGEventCreateScrollWheelEvent 失败"))?;
    tag_window(&event, target, window);
    post(&event, target);
    Ok(())
}

/// 输入一段字面文字。整段放进一个事件：UTF-16 码元一起给，emoji 不会被拆坏，
/// 中文也绕过输入法直接落成字符（模型要的正是「字面文字」）。
///
/// `Pid` 目标只在少数应用上有效：标准 AppKit 的文本输入路径要求应用是 active、
/// 窗口是 key window。真要往后台的输入框里写字，用 `set_value`（AX）而不是这里。
pub fn type_text(text: &str, target: Target) -> CuaResult<()> {
    ensure_input_allowed()?;
    let utf16: Vec<u16> = text.encode_utf16().collect();
    if utf16.is_empty() {
        return Ok(());
    }
    if utf16.len() > u32::MAX as usize {
        return Err(CuaError::invalid_args("文本过长"));
    }

    let down = SOURCE
        .with(|source| CGEvent::new_keyboard_event(source.as_deref(), 0, true))
        .ok_or_else(|| CuaError::new(ErrorCode::Native, "CGEventCreateKeyboardEvent 失败"))?;
    unsafe {
        CGEvent::keyboard_set_unicode_string(Some(&down), utf16.len() as u64, utf16.as_ptr())
    };
    post(&down, target);

    let up = SOURCE
        .with(|source| CGEvent::new_keyboard_event(source.as_deref(), 0, false))
        .ok_or_else(|| CuaError::new(ErrorCode::Native, "CGEventCreateKeyboardEvent 失败"))?;
    post(&up, target);
    Ok(())
}

/// 按一次键，可带修饰键。
pub fn press_key(key: &str, modifiers: &[&str], target: Target) -> CuaResult<()> {
    ensure_input_allowed()?;
    let code = keycode(key)?;
    let mut flags = CGEventFlags::empty();
    for modifier in modifiers {
        flags |= match *modifier {
            "ctrl" => CGEventFlags::MaskControl,
            "alt" => CGEventFlags::MaskAlternate,
            "shift" => CGEventFlags::MaskShift,
            "meta" => CGEventFlags::MaskCommand,
            other => {
                return Err(CuaError::invalid_args(format!("不认识的修饰键: {other}")));
            }
        };
    }

    let down = SOURCE
        .with(|source| CGEvent::new_keyboard_event(source.as_deref(), code, true))
        .ok_or_else(|| CuaError::new(ErrorCode::Native, "CGEventCreateKeyboardEvent 失败"))?;
    CGEvent::set_flags(Some(&down), flags);
    post(&down, target);

    let up = SOURCE
        .with(|source| CGEvent::new_keyboard_event(source.as_deref(), code, false))
        .ok_or_else(|| CuaError::new(ErrorCode::Native, "CGEventCreateKeyboardEvent 失败"))?;
    CGEvent::set_flags(Some(&up), flags);
    post(&up, target);
    Ok(())
}

/// 键名 → 虚拟键码。键码是**物理位置**，这里按 US 布局的对应关系给出，
/// 与模型看到的字符一致；非 US 布局上字符映射会随布局变，但功能键不受影响。
fn keycode(key: &str) -> CuaResult<u16> {
    let key = key.trim();
    if key.is_empty() {
        return Err(CuaError::invalid_args("缺少键名"));
    }

    // 单字符：字母、数字、常见标点。
    if key.chars().count() == 1
        && let Some(code) = char_keycode(key.chars().next().unwrap())
    {
        return Ok(code);
    }

    let lower = key.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix('f')
        && let Ok(n) = rest.parse::<u16>()
        && (1..=20).contains(&n)
    {
        return Ok(match n {
            1 => 0x7A,
            2 => 0x78,
            3 => 0x63,
            4 => 0x76,
            5 => 0x60,
            6 => 0x61,
            7 => 0x62,
            8 => 0x64,
            9 => 0x65,
            10 => 0x6D,
            11 => 0x67,
            12 => 0x6F,
            13 => 0x69,
            14 => 0x6B,
            15 => 0x71,
            16 => 0x6A,
            17 => 0x40,
            18 => 0x4F,
            19 => 0x50,
            20 => 0x5A,
            _ => unreachable!(),
        });
    }

    Ok(match lower.as_str() {
        "enter" | "return" => 0x24,
        "tab" => 0x30,
        "esc" | "escape" => 0x35,
        "space" | "spacebar" => 0x31,
        "backspace" | "delete" => 0x33,
        "forwarddelete" => 0x75,
        "home" => 0x73,
        "end" => 0x77,
        "pageup" | "page_up" => 0x74,
        "pagedown" | "page_down" => 0x79,
        "up" | "arrowup" => 0x7E,
        "down" | "arrowdown" => 0x7D,
        "left" | "arrowleft" => 0x7B,
        "right" | "arrowright" => 0x7C,
        "minus" => 0x1B,
        "equal" => 0x18,
        "leftbracket" => 0x21,
        "rightbracket" => 0x1E,
        "backslash" => 0x2A,
        "semicolon" => 0x29,
        "quote" => 0x27,
        "comma" => 0x2B,
        "period" => 0x2F,
        "slash" => 0x2C,
        "grave" | "backtick" => 0x32,
        "capslock" => 0x39,
        other => {
            return Err(CuaError::invalid_args(format!("不认识的键: {other}")));
        }
    })
}

fn char_keycode(c: char) -> Option<u16> {
    Some(match c.to_ascii_lowercase() {
        'a' => 0x00,
        's' => 0x01,
        'd' => 0x02,
        'f' => 0x03,
        'h' => 0x04,
        'g' => 0x05,
        'z' => 0x06,
        'x' => 0x07,
        'c' => 0x08,
        'v' => 0x09,
        'b' => 0x0B,
        'q' => 0x0C,
        'w' => 0x0D,
        'e' => 0x0E,
        'r' => 0x0F,
        'y' => 0x10,
        't' => 0x11,
        '1' => 0x12,
        '2' => 0x13,
        '3' => 0x14,
        '4' => 0x15,
        '6' => 0x16,
        '5' => 0x17,
        '9' => 0x19,
        '7' => 0x1A,
        '8' => 0x1C,
        '0' => 0x1D,
        'o' => 0x1F,
        'u' => 0x20,
        'i' => 0x22,
        'p' => 0x23,
        'l' => 0x25,
        'j' => 0x26,
        'k' => 0x28,
        'n' => 0x2D,
        'm' => 0x2E,
        '=' => 0x18,
        '-' => 0x1B,
        ']' => 0x1E,
        '[' => 0x21,
        '\\' => 0x2A,
        ';' => 0x29,
        '\'' => 0x27,
        ',' => 0x2B,
        '/' => 0x2C,
        '.' => 0x2F,
        '`' => 0x32,
        ' ' => 0x31,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_and_digits_map_to_us_layout_keycodes() {
        assert_eq!(keycode("a").unwrap(), 0x00);
        assert_eq!(keycode("S").unwrap(), 0x01);
        assert_eq!(keycode("z").unwrap(), 0x06);
        assert_eq!(keycode("0").unwrap(), 0x1D);
        assert_eq!(keycode("1").unwrap(), 0x12);
    }

    #[test]
    fn named_keys_cover_the_schema_examples() {
        assert_eq!(keycode("Enter").unwrap(), 0x24);
        assert_eq!(keycode("return").unwrap(), 0x24);
        assert_eq!(keycode("Tab").unwrap(), 0x30);
        assert_eq!(keycode("Escape").unwrap(), 0x35);
        assert_eq!(keycode("Up").unwrap(), 0x7E);
        assert_eq!(keycode("F5").unwrap(), 0x60);
        assert_eq!(keycode("f20").unwrap(), 0x5A);
    }

    #[test]
    fn unknown_keys_are_rejected_instead_of_guessed() {
        assert_eq!(keycode("").unwrap_err().code, ErrorCode::InvalidArgs);
        assert_eq!(
            keycode("hyperkey").unwrap_err().code,
            ErrorCode::InvalidArgs
        );
        assert_eq!(keycode("F21").unwrap_err().code, ErrorCode::InvalidArgs);
        assert_eq!(
            keycode("é").unwrap_err().code,
            ErrorCode::InvalidArgs,
            "非 ASCII 单字符没有可靠的物理键位"
        );
    }

    #[test]
    fn mouse_buttons_are_limited_to_the_schema_enum() {
        assert!(button_types("left").is_ok());
        assert!(button_types("right").is_ok());
        assert!(button_types("middle").is_ok());
        assert_eq!(
            button_types("back").unwrap_err().code,
            ErrorCode::InvalidArgs
        );
    }
}
