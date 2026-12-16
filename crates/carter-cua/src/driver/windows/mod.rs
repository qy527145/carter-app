//! Windows 驱动。
//!
//! 对应 DSH 的 `cua-windows`（.NET + UI Automation）。这一版实现的是**指针/键盘/
//! 窗口/截图**这条线；无障碍树（UIA）留了明确的口子，见文件末尾。
//!
//! 三条从 DSH 抄来的规矩：
//!
//! * **应用 id 就是窗口句柄**。DSH 在 Windows 上用的也是 provider 发的 id，
//!   没有 PID —— 同一个进程的多个窗口必须是不同的目标。
//! * **坐标是窗口内的**。截图与点击共用同一套原点，才不会像"看着图的坐标去点
//!   屏幕"那样整体偏移。
//! * **输入随时可能外泄**。`release_inputs` 不是可选项：一次没松开的 Ctrl 会让
//!   用户接下来所有操作都变形。

use async_trait::async_trait;
use serde_json::{Value, json};

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, HGDIOBJ, ReleaseDC, SRCCOPY,
    SelectObject,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    IsWindowVisible, SW_RESTORE, SetCursorPos, SetForegroundWindow, ShowWindow,
};
use windows::core::BOOL;

use std::collections::HashMap;
use std::sync::Mutex;

mod uia;

use crate::driver::CuaDriver;
use crate::geometry;
use crate::types::{
    ActionSpec, Capabilities, CuaError, CuaResult, ErrorCode, Platform, Point, Rect, action_schema,
};

/// 这一版支持的动作。**不在这里的一律不暴露给模型** —— 能力声明是给模型的
/// 唯一真相源，比在 `dispatch` 里返回 `UNSUPPORTED` 好得多（模型不会再试）。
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
    "release_inputs",
];

pub struct WindowsDriver {
    caps: Capabilities,
    /// 每个窗口上次 `get_tree` 用的遍历参数。
    ///
    /// 元素序号是遍历下标，参数一变下标就整体错位 —— `invoke` 必须按同一组
    /// 参数重走一遍，否则会点到别的控件上。这条约束在契约层看不到，只能驱动自己记。
    traversal: Mutex<HashMap<String, (usize, u32)>>,
}

impl WindowsDriver {
    pub fn new() -> Self {
        Self {
            caps: Capabilities {
                platform: Platform::Windows,
                methods: METHODS.iter().map(|s| (*s).to_string()).collect(),
                app_level_accessibility: true,
                // SendInput 会真的挪光标：这一版没有后台指针投递。
                background_pointer: false,
                // SendInput 会真的挪光标：这一版没有后台输入。
                background_input: false,
                system_input: true,
                screenshots: true,
                coordinate_space: None,
                keystroke_notation: "Ctrl+Shift+S".to_string(),
            },
            traversal: Mutex::new(HashMap::new()),
        }
    }
}

impl WindowsDriver {
    fn traversal_for(&self, app: &str) -> (usize, u32) {
        self.traversal
            .lock()
            .ok()
            .and_then(|t| t.get(app).copied())
            .unwrap_or((uia::DEFAULT_MAX_ELEMENTS, uia::DEFAULT_MAX_DEPTH))
    }
}

impl Default for WindowsDriver {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl CuaDriver for WindowsDriver {
    fn capabilities(&self) -> Capabilities {
        self.caps.clone()
    }

    async fn app_identity(&self, app: &str) -> Option<String> {
        let hwnd = hwnd_from(app).ok()?;
        let mut pid: u32 = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        process_path(pid)
    }

    async fn dispatch(&self, action: &str, args: Value) -> CuaResult<Value> {
        match action {
            "list_apps" => Ok(json!({ "apps": list_apps() })),
            "get_state" => Ok(json!({ "apps": list_apps(), "browsers": [] })),
            "get_windows" => {
                let app = app_arg(&args)?;
                let hwnd = hwnd_from(app)?;
                Ok(json!({ "windows": [window_info(hwnd)?] }))
            }
            "screenshot" => {
                let app = app_arg(&args)?;
                let hwnd = hwnd_from(app)?;
                let rect = window_rect(hwnd)?;
                if rect.is_empty() {
                    return Err(CuaError::new(
                        ErrorCode::WindowChanged,
                        "窗口已最小化或尺寸为 0",
                    ));
                }
                let png = capture(rect)?;
                Ok(json!({
                    "image": png,
                    "width": rect.width,
                    "height": rect.height,
                    "format": "png",
                    "target": { "x": rect.x, "y": rect.y, "width": rect.width, "height": rect.height },
                }))
            }
            "get_tree" => {
                let app = app_arg(&args)?.to_string();
                let hwnd = hwnd_from(&app)?;
                let max_elements = args
                    .get("max_elements")
                    .and_then(Value::as_u64)
                    .map(|v| v.clamp(1, 2000) as usize)
                    .unwrap_or(uia::DEFAULT_MAX_ELEMENTS);
                let max_depth = args
                    .get("max_depth")
                    .and_then(Value::as_u64)
                    .map(|v| v.clamp(1, 32) as u32)
                    .unwrap_or(uia::DEFAULT_MAX_DEPTH);
                if let Ok(mut t) = self.traversal.lock() {
                    t.insert(app.clone(), (max_elements, max_depth));
                }
                uia::tree(hwnd, max_elements, max_depth)
            }
            "invoke" => {
                let app = app_arg(&args)?.to_string();
                let hwnd = hwnd_from(&app)?;
                let index = element_index(&args)?;
                let (max_elements, max_depth) = self.traversal_for(&app);
                uia::invoke(hwnd, index, max_elements, max_depth)
            }
            "set_value" => {
                let app = app_arg(&args)?.to_string();
                let hwnd = hwnd_from(&app)?;
                let index = element_index(&args)?;
                let value = args
                    .get("value")
                    .and_then(Value::as_str)
                    .ok_or_else(|| CuaError::invalid_args("缺少 value"))?;
                let (max_elements, max_depth) = self.traversal_for(&app);
                uia::set_value(hwnd, index, value, max_elements, max_depth)
            }
            "activate" => {
                let hwnd = hwnd_from(app_arg(&args)?)?;
                let _ = unsafe { SetForegroundWindow(hwnd) };
                Ok(json!({ "dispatched": true }))
            }
            "show" => {
                let hwnd = hwnd_from(app_arg(&args)?)?;
                let _ = unsafe { ShowWindow(hwnd, SW_RESTORE) };
                Ok(json!({ "dispatched": true, "window": hwnd_id(hwnd) }))
            }
            "click" => {
                let app = app_arg(&args)?;
                let hwnd = hwnd_from(app)?;
                let p = point_arg(hwnd, &args)?;
                let count = args
                    .get("count")
                    .and_then(Value::as_u64)
                    .unwrap_or(1)
                    .clamp(1, 3);
                let button = args
                    .get("button")
                    .and_then(Value::as_str)
                    .unwrap_or("left")
                    .to_string();
                unsafe { SetCursorPos(p.x, p.y) }.map_err(native("SetCursorPos"))?;
                for _ in 0..count {
                    click_once(&button)?;
                }
                Ok(json!({ "dispatched": true, "x": p.x, "y": p.y }))
            }
            "move_mouse" => {
                let hwnd = hwnd_from(app_arg(&args)?)?;
                let p = point_arg(hwnd, &args)?;
                unsafe { SetCursorPos(p.x, p.y) }.map_err(native("SetCursorPos"))?;
                Ok(json!({ "dispatched": true, "x": p.x, "y": p.y }))
            }
            "drag" => {
                let hwnd = hwnd_from(app_arg(&args)?)?;
                let from = Point {
                    x: int_arg(&args, "from_x")?,
                    y: int_arg(&args, "from_y")?,
                };
                let to = Point {
                    x: int_arg(&args, "to_x")?,
                    y: int_arg(&args, "to_y")?,
                };
                let rect = window_rect(hwnd)?;
                let from = absolute(rect, from);
                let to = absolute(rect, to);
                unsafe { SetCursorPos(from.x, from.y) }.map_err(native("SetCursorPos"))?;
                press_button("left", true)?;
                // 分几步走：一次性跳过去，很多控件认不出来是拖拽。
                for i in 1..=8 {
                    let x = from.x + (to.x - from.x) * i / 8;
                    let y = from.y + (to.y - from.y) * i / 8;
                    unsafe { SetCursorPos(x, y) }.map_err(native("SetCursorPos"))?;
                }
                press_button("left", false)?;
                Ok(json!({ "dispatched": true }))
            }
            "scroll" => {
                let app = app_arg(&args)?;
                let hwnd = hwnd_from(app)?;
                let p = point_arg(hwnd, &args)?;
                let delta = int_arg(&args, "delta")?;
                unsafe { SetCursorPos(p.x, p.y) }.map_err(native("SetCursorPos"))?;
                scroll(delta)?;
                Ok(json!({ "dispatched": true }))
            }
            "type_text" => {
                let text = args
                    .get("text")
                    .and_then(Value::as_str)
                    .ok_or_else(|| CuaError::invalid_args("缺少 text"))?;
                type_text(text)?;
                Ok(json!({ "dispatched": true, "chars": text.chars().count() }))
            }
            "press_key" => {
                let key = args
                    .get("key")
                    .and_then(Value::as_str)
                    .ok_or_else(|| CuaError::invalid_args("缺少 key"))?;
                let mods: Vec<&str> = args
                    .get("modifiers")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                press_key(key, &mods)?;
                Ok(json!({ "dispatched": true }))
            }
            // 这个驱动的每个动作都是「按下 + 立刻释放」，跨调用没有保持住的键。
            // 动作仍然保留：未来走 UIA / 后台输入时会有真正需要松的东西，
            // 而工具层不该为此改一次 schema。
            "release_inputs" => Ok(json!({ "released": [] })),
            other => Err(CuaError::new(
                ErrorCode::Unsupported,
                format!("Windows 驱动没有实现 {other}"),
            )),
        }
    }
}

// ---------------------------------------------------------------------------
// 窗口枚举
// ---------------------------------------------------------------------------

fn hwnd_id(hwnd: HWND) -> String {
    format!("{}", hwnd.0 as isize)
}

fn hwnd_from(app: &str) -> CuaResult<HWND> {
    let raw: isize = app
        .parse()
        .map_err(|_| CuaError::invalid_args(format!("应用 id 不是窗口句柄: {app}")))?;
    let hwnd = HWND(raw as *mut _);
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return Err(CuaError::new(
                ErrorCode::WindowChanged,
                format!("窗口 {app} 不可见或已关闭"),
            ));
        }
    }
    Ok(hwnd)
}

fn list_apps() -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return BOOL(1);
        }
        let mut buf = vec![0u16; len as usize + 1];
        let written = GetWindowTextW(hwnd, &mut buf);
        if written <= 0 {
            return BOOL(1);
        }
        let title = String::from_utf16_lossy(&buf[..written as usize]);

        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));

        let acc = &mut *(lparam.0 as *mut Vec<Value>);
        acc.push(json!({
            "id": hwnd_id(hwnd),
            // 稳定身份：授权按它记账，不按 id（句柄会被系统回收再分配）
            "identity": process_path(pid).unwrap_or_default(),
            "name": title,
            "pid": pid,
        }));
        BOOL(1)
    }
}

/// 进程的可执行文件路径。拿不到时返回 `None`（权限不足、进程已退出），
/// 契约层会退回用窗口 id 当身份。
fn process_path(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(handle);
        ok.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

fn window_rect(hwnd: HWND) -> CuaResult<Rect> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r) }.map_err(native("GetWindowRect"))?;
    Ok(Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top))
}

fn window_info(hwnd: HWND) -> CuaResult<Value> {
    let rect = window_rect(hwnd)?;
    Ok(json!({
        "id": hwnd_id(hwnd),
        "title": window_title(hwnd),
        "rect": { "x": rect.x, "y": rect.y, "width": rect.width, "height": rect.height },
    }))
}

fn window_title(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let written = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..written.max(0) as usize])
    }
}

// ---------------------------------------------------------------------------
// 截图
// ---------------------------------------------------------------------------

/// 截窗口所在的那块屏幕区域，返回 base64 的 PNG。
///
/// 用 GDI 的 `BitBlt` 而不是 Windows Graphics Capture：后者要 COM + 异步帧池，
/// 在 1568px 这个尺寸上没有任何收益，而 `BitBlt` 连 DPI 都不用特意处理。
fn capture(rect: Rect) -> CuaResult<String> {
    use base64::Engine as _;

    let width = rect.width;
    let height = rect.height;
    if width <= 0 || height <= 0 {
        return Err(CuaError::new(ErrorCode::WindowChanged, "窗口尺寸为 0"));
    }

    let (pixels, w, h) = unsafe { grab_bgra(rect.x, rect.y, width, height) }?;

    // BGRA → RGBA
    let mut rgba = pixels;
    for px in rgba.chunks_mut(4) {
        px.swap(0, 2);
        px[3] = 255;
    }

    let image = image::RgbaImage::from_raw(w, h, rgba)
        .ok_or_else(|| CuaError::new(ErrorCode::Internal, "构造位图失败"))?;

    // 长边超限就降采样 —— 和 carter 的图片管线用同一个上限。
    let image = if w.max(h) > crate::MAX_SCREENSHOT_EDGE {
        let scale = f64::from(crate::MAX_SCREENSHOT_EDGE) / f64::from(w.max(h));
        image::imageops::resize(
            &image,
            (f64::from(w) * scale).round() as u32,
            (f64::from(h) * scale).round() as u32,
            image::imageops::FilterType::Triangle,
        )
    } else {
        image
    };

    let mut png = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| CuaError::new(ErrorCode::Native, format!("PNG 编码失败: {e}")))?;

    Ok(base64::engine::general_purpose::STANDARD.encode(png))
}

unsafe fn grab_bgra(x: i32, y: i32, width: i32, height: i32) -> CuaResult<(Vec<u8>, u32, u32)> {
    unsafe {
        let screen = GetDC(None);
        if screen.0.is_null() {
            return Err(CuaError::new(ErrorCode::Native, "GetDC 失败"));
        }
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, width, height);
        if bmp.0.is_null() {
            let _ = ReleaseDC(None, screen);
            return Err(CuaError::new(
                ErrorCode::Native,
                "CreateCompatibleBitmap 失败",
            ));
        }

        let old = SelectObject(mem, HGDIOBJ(bmp.0));
        let copied = BitBlt(mem, 0, 0, width, height, Some(screen), x, y, SRCCOPY);

        let mut bi = BITMAPINFO::default();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = width;
        // 负数 = 自上而下，省一次整图翻转
        bi.bmiHeader.biHeight = -height;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;

        let mut buf = vec![0u8; (width as usize) * (height as usize) * 4];
        let lines = GetDIBits(
            mem,
            bmp,
            0,
            height as u32,
            Some(buf.as_mut_ptr() as *mut _),
            &mut bi,
            DIB_RGB_COLORS,
        );

        let _ = SelectObject(mem, old);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mem);
        let _ = ReleaseDC(None, screen);

        if copied.is_err() || lines == 0 {
            return Err(CuaError::new(ErrorCode::Native, "BitBlt/GetDIBits 失败"));
        }
        Ok((buf, width as u32, height as u32))
    }
}

// ---------------------------------------------------------------------------
// 输入
// ---------------------------------------------------------------------------

fn click_once(button: &str) -> CuaResult<()> {
    press_button(button, true)?;
    press_button(button, false)
}

fn press_button(button: &str, down: bool) -> CuaResult<()> {
    // 用 SendInput 而不是 mouse_event：后者已废弃，且在高 DPI 下行为不一致。
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT_MOUSE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
        MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
        MOUSEINPUT,
    };

    let flags: MOUSE_EVENT_FLAGS = match (button, down) {
        ("left", true) => MOUSEEVENTF_LEFTDOWN,
        ("left", false) => MOUSEEVENTF_LEFTUP,
        ("right", true) => MOUSEEVENTF_RIGHTDOWN,
        ("right", false) => MOUSEEVENTF_RIGHTUP,
        ("middle", true) => MOUSEEVENTF_MIDDLEDOWN,
        ("middle", false) => MOUSEEVENTF_MIDDLEUP,
        _ => return Err(CuaError::invalid_args(format!("不认识的鼠标键: {button}"))),
    };

    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let sent = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
    if sent == 0 {
        return Err(CuaError::new(ErrorCode::Native, "SendInput 被拒绝"));
    }
    Ok(())
}

fn scroll(delta: i32) -> CuaResult<()> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT_MOUSE, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput,
    };
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                // 一格 120；正数向下卷
                mouseData: (-delta * 120) as u32,
                dwFlags: MOUSEEVENTF_WHEEL,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let sent = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
    if sent == 0 {
        return Err(CuaError::new(ErrorCode::Native, "SendInput 被拒绝"));
    }
    Ok(())
}

fn key_event(vk: u16, up: bool) -> CuaResult<()> {
    let flags = if up {
        KEYEVENTF_KEYUP
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let sent = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
    if sent == 0 {
        return Err(CuaError::new(ErrorCode::Native, "SendInput 被拒绝"));
    }
    Ok(())
}

fn type_text(text: &str) -> CuaResult<()> {
    // UTF-16：emoji 这类非 BMP 字符是两个码元，`chars()` 会拆坏。
    for unit in text.encode_utf16() {
        let down = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: unit,
                    dwFlags: KEYEVENTF_UNICODE,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let up = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: unit,
                    dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let sent = unsafe { SendInput(&[down, up], std::mem::size_of::<INPUT>() as i32) };
        if sent == 0 {
            return Err(CuaError::new(ErrorCode::Native, "SendInput 被拒绝"));
        }
    }
    Ok(())
}

fn press_key(key: &str, modifiers: &[&str]) -> CuaResult<()> {
    let vk = virtual_key(key)?;
    let mut mods = Vec::new();
    for m in modifiers {
        mods.push(match *m {
            "ctrl" => 0x11u16,
            "alt" => 0x12,
            "shift" => 0x10,
            "meta" => 0x5B,
            other => return Err(CuaError::invalid_args(format!("不认识的修饰键: {other}"))),
        });
    }

    for m in &mods {
        key_event(*m, false)?;
    }
    key_event(vk, false)?;
    key_event(vk, true)?;
    for m in mods.iter().rev() {
        key_event(*m, true)?;
    }

    Ok(())
}

fn virtual_key(key: &str) -> CuaResult<u16> {
    let upper = key.trim().to_uppercase();
    if upper.len() == 1 {
        let c = upper.chars().next().unwrap();
        if c.is_ascii_alphanumeric() {
            return Ok(c as u16);
        }
    }
    if let Some(rest) = upper.strip_prefix('F')
        && let Ok(n) = rest.parse::<u16>()
        && (1..=24).contains(&n)
    {
        return Ok(0x70 + n - 1);
    }
    Ok(match upper.as_str() {
        "ENTER" | "RETURN" => 0x0D,
        "TAB" => 0x09,
        "ESC" | "ESCAPE" => 0x1B,
        "SPACE" => 0x20,
        "BACKSPACE" => 0x08,
        "DELETE" | "DEL" => 0x2E,
        "HOME" => 0x24,
        "END" => 0x23,
        "PAGEUP" | "PAGE_UP" => 0x21,
        "PAGEDOWN" | "PAGE_DOWN" => 0x22,
        "UP" | "ARROWUP" => 0x26,
        "DOWN" | "ARROWDOWN" => 0x28,
        "LEFT" | "ARROWLEFT" => 0x25,
        "RIGHT" | "ARROWRIGHT" => 0x27,
        other => return Err(CuaError::invalid_args(format!("不认识的键: {other}"))),
    })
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

/// 窗口相对坐标 → 屏幕绝对坐标，并夹在窗口里。
fn point_arg(hwnd: HWND, args: &Value) -> CuaResult<Point> {
    let x = int_arg(args, "x")?;
    let y = int_arg(args, "y")?;
    let rect = window_rect(hwnd)?;
    if rect.is_empty() {
        return Err(CuaError::new(ErrorCode::WindowChanged, "窗口尺寸为 0"));
    }
    let p = if args
        .get("relative")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        geometry::relative_to_window(x, y, rect.width, rect.height)
    } else {
        Point { x, y }
    };
    Ok(absolute(rect, rect.clamp(p)))
}

fn absolute(rect: Rect, p: Point) -> Point {
    Point {
        x: rect.x + p.x,
        y: rect.y + p.y,
    }
}

fn native(what: &'static str) -> impl Fn(windows::core::Error) -> CuaError {
    move |e| CuaError::new(ErrorCode::Native, format!("{what} 失败: {e}"))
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

// ---------------------------------------------------------------------------
// 下一里程碑：无障碍树
// ---------------------------------------------------------------------------
//
// `get_tree` / `invoke` / `set_value` 走 UI Automation：
//
//   CoInitializeEx(MTA) → CoCreateInstance(&CUIAutomation) → ElementFromHandle(hwnd)
//   → FindAll(TreeScope_Subtree, CreateTrueCondition()) → 逐个读 CurrentName /
//   CurrentControlType / CurrentAutomationId / CurrentBoundingRectangle
//   → 按遍历序号返回，代际由契约层贴（见 snapshot.rs）
//
//   invoke = GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).Invoke()
//   set_value = GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).SetValue()
//
// 写好之后把 `METHODS` 里补上这三个、`app_level_accessibility` 置 true 即可，
// 上层一行不用改 —— 这正是这套分层要达到的效果。
