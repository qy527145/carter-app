//! 区域截图：调**系统自带**的截图工具，拿回一张 PNG。
//!
//! ## 为什么不起自己的截图窗口
//!
//! 选区交互要覆盖全屏、跟随鼠标、处理多显示器缩放 —— 那是一个完整的窗口程序。
//! 各平台的桌面环境都已经有一个用顺手的：macOS 的 `screencapture -i`、
//! GNOME 的 `gnome-screenshot -a`、KDE 的 `spectacle -r`、Windows 的截图浮层
//! （`ms-screenclip:`）。用它们，行为与用户平时截图完全一致，也省掉权限弹窗的
//! 第二套实现。
//!
//! 拿到的字节交给图片库（`images::save_image`）入库，之后走与粘贴图片同一条路。
//!
//! ## Windows 为什么是从剪贴板里捞图
//!
//! Windows 的截图浮层（`ms-screenclip:`，Win10 1809 起就有）**没有「截到文件」的
//! 命令行长参数**：它跟 Win+Shift+S 走同一条路，选完把图放进剪贴板。所以这里
//! 的顺序是「叫出浮层 → 等剪贴板 → 读图」，而不是像 macOS 那样等它往文件里写。
//! 剪贴板里是原始位图，要自己编成 PNG。

use std::path::PathBuf;
// Windows 上 `explorer.exe` 的输出同样要丢掉（它会往 stderr 吐 URI 转发失败的话）。
use std::process::Stdio;

/// 截一张区域图，返回读到的 PNG 字节。用户取消选区时返回 `Err`。
pub fn capture_region() -> Result<Vec<u8>, String> {
    let path = temp_png();
    let result = run_platform_capture(&path);
    // 不管成功失败都清掉临时文件：成功已经读进内存，失败则本来就没写出来。
    let bytes = result?;
    let _ = std::fs::remove_file(&path);
    Ok(bytes)
}

/// 截图并包成 `data:image/png;base64,…`，交给前端直接塞进图片库。
pub fn capture_region_data_url() -> Result<String, String> {
    use base64::Engine as _;
    let bytes = capture_region()?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(format!("data:image/png;base64,{b64}"))
}

fn temp_png() -> PathBuf {
    std::env::temp_dir().join(format!(
        "carter-shot-{}-{}.png",
        std::process::id(),
        crate::protocol::now_ms()
    ))
}

#[cfg(target_os = "macos")]
fn run_platform_capture(path: &PathBuf) -> Result<Vec<u8>, String> {
    // `-i` 交互选区，`-x` 关掉快门声，`-t png` 固定格式。
    let status = crate::platform::command("screencapture")
        .args(["-i", "-x", "-t", "png"])
        .arg(path)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("调不起系统截图工具：{e}"))?;
    if !status.success() {
        return Err("截图已取消".into());
    }
    std::fs::read(path).map_err(|_| "截图已取消".to_string())
}

#[cfg(target_os = "windows")]
fn run_platform_capture(_path: &PathBuf) -> Result<Vec<u8>, String> {
    // 截图结果经剪贴板回来。先记下剪贴板序号：用户截之前很可能刚复制过一张图，
    // 不记序号就会把那张旧的当成这次的结果。
    let before = clipboard_seq();

    // `ms-screenclip:` 是「截图工具」注册的 URI。**不判退出码**：explorer 只负责
    // 转发，成功与否 0/1 都有，判它会在正常的机器上误报。浮层到底起没起来，
    // 交给下面的轮询看。
    crate::platform::command("explorer.exe")
        .arg("ms-screenclip:")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("调不起系统的截图工具：{e}"))?;

    wait_for_shot(before)?;
    read_clipboard_png()
}

/// 浮层从叫起到出现最多等多久。冷启动的「截图工具」要几秒。
#[cfg(target_os = "windows")]
const OVERLAY_GRACE: std::time::Duration = std::time::Duration::from_secs(8);

/// 浮层出现之后还能磨多久。到这个点还没选完，就当用户把窗口丢在那儿了 ——
/// 不设上限的话，一个忘了关的浮层会把这个阻塞线程一直占着。
#[cfg(target_os = "windows")]
const SHOT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

#[cfg(target_os = "windows")]
const POLL: std::time::Duration = std::time::Duration::from_millis(80);

/// 等用户选完区域。
///
/// 三种结局：剪贴板变了（选完了）、截图浮层退场而剪贴板没变（取消了）、
/// 浮层压根没起来（这台机器上没有「截图工具」）。
///
/// 「浮层还在不在」看的是**有没有一个可见窗口属于截图宿主进程**，而不是前台窗口
/// 是谁：浮层在场时它当然拿着焦点，但用户一旦点到别处，前台就换了 —— 而浮层通常
/// 还挂在那儿。反过来，只看前台会把「用户点了一下别的窗口」误判成取消。
#[cfg(target_os = "windows")]
fn wait_for_shot(before: u32) -> Result<(), String> {
    use std::time::Instant;

    let started = Instant::now();
    let mut seen = false;
    loop {
        // 先看剪贴板：确认的那一刻，图进剪贴板与浮层退场几乎同时发生。
        if clipboard_seq() != before {
            return Ok(());
        }
        if snip_overlay_up() {
            seen = true;
            if started.elapsed() > SHOT_TIMEOUT {
                return Err("截图已取消".into());
            }
        } else if seen {
            return Err("截图已取消".into());
        } else if started.elapsed() > OVERLAY_GRACE {
            return Err("没有等到系统的截图浮层；可以先截好再粘贴进来".into());
        }
        std::thread::sleep(POLL);
    }
}

/// 剪贴板序号。系统在**任何**剪贴板写入后都会把它 +1（包括用户自己复制的）。
#[cfg(target_os = "windows")]
fn clipboard_seq() -> u32 {
    unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() }
}

/// 屏幕上有没有截图宿主的窗口。
#[cfg(target_os = "windows")]
fn snip_overlay_up() -> bool {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, TRUE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsWindowVisible,
    };

    /// 枚举回调不能带闭包状态，命中与否递一个 `&mut bool` 进出参。
    unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> windows_sys::core::BOOL {
        let found = unsafe { &mut *(lparam as *mut bool) };
        // 浮层一定看得见；不可见的窗口连问都不用问。
        if unsafe { IsWindowVisible(hwnd) } == 0 {
            return TRUE;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == 0 {
            return TRUE; // 系统进程打不开，名字都查不到，不可能是浮层
        }
        if process_name(pid).is_some_and(|name| is_snipper(&name)) {
            *found = true;
            return 0; // 找到了，别再枚举下去
        }
        TRUE
    }

    let mut found = false;
    unsafe { EnumWindows(Some(visit), &mut found as *mut bool as LPARAM) };
    found
}

/// 进程可执行文件名（小写，只留最后一段）。
#[cfg(target_os = "windows")]
fn process_name(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };

    // 系统进程（System / Idle）打不开，返回 None 就够了 —— 它们不可能是截图浮层。
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let mut buf = [0u16; 512];
    let mut len = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) };
    unsafe { CloseHandle(handle) };
    if ok == 0 {
        return None;
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    let name = path.rsplit(['\\', '/']).next().unwrap_or(&path);
    Some(name.to_ascii_lowercase())
}

/// 各代 Windows 的截图宿主：Win11 合并成了 `SnippingTool`，Win10 是
/// `ScreenClippingHost`（浮层）/ `ScreenSketch`（编辑器）。
#[cfg(target_os = "windows")]
fn is_snipper(name: &str) -> bool {
    matches!(
        name,
        "snippingtool.exe" | "screenclippinghost.exe" | "screensketch.exe"
    )
}

/// 从剪贴板取图，编成 PNG。取不到就是「没截」（用户取消，或者剪贴板里不是图）。
#[cfg(target_os = "windows")]
fn read_clipboard_png() -> Result<Vec<u8>, String> {
    let mut cb = arboard::Clipboard::new().map_err(|e| format!("读不出剪贴板：{e}"))?;
    let img = cb
        .get_image()
        .map_err(|_| "剪贴板里没有图片；截图可能被取消了".to_string())?;
    let rgba =
        image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned())
            .ok_or_else(|| "剪贴板里的图片尺寸对不上".to_string())?;

    let mut png = Vec::new();
    rgba.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| format!("把截图编成 PNG 失败：{e}"))?;
    Ok(png)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn run_platform_capture(path: &PathBuf) -> Result<Vec<u8>, String> {
    // 依次试常见的三个：GNOME、KDE、scrot。哪台机器上装了哪个都能用。
    let candidates: &[(&str, &[&str])] = &[
        ("gnome-screenshot", &["-a", "-f"]),
        ("spectacle", &["-r", "-b", "-n", "-o"]),
        ("scrot", &["-s", "-o"]),
    ];
    for (program, args) in candidates {
        let Ok(status) = crate::platform::command(program)
            .args(*args)
            .arg(path)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .status()
        else {
            continue; // 没装这个工具
        };
        if status.success() {
            return std::fs::read(path).map_err(|e| format!("读不出截图文件：{e}"));
        }
        // 装了但用户取消了：不要再试下一个，会连弹三个选区框。
        return Err("截图已取消".into());
    }
    Err("没找到可用的截图工具（gnome-screenshot / spectacle / scrot）".into())
}

#[cfg(test)]
mod tests {
    use super::temp_png;

    /// 临时文件名每次都不一样 —— 同时截两张时不能互相覆盖。
    #[test]
    fn temp_paths_are_unique() {
        let a = temp_png();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let b = temp_png();
        assert_ne!(a, b);
        assert!(a.extension().is_some_and(|e| e == "png"));
    }

    /// 「浮层是不是在前台」这条判据只认这几个宿主进程。大小写要吃掉：
    /// `QueryFullProcessImageNameW` 给的是磁盘上的原样（`SnippingTool.exe`）。
    #[cfg(target_os = "windows")]
    #[test]
    fn recognizes_snipper_process_names() {
        use super::is_snipper;
        assert!(is_snipper("snippingtool.exe"));
        assert!(is_snipper("screenclippinghost.exe"));
        assert!(is_snipper("screensketch.exe"));
        // 自己显然不是截图浮层。少了这条，一个「什么都算浮层」的实现也能过。
        assert!(!is_snipper("carter-app.exe"));
        assert!(!is_snipper("explorer.exe"));
        assert!(!is_snipper(""));
    }

    /// 从 PID 反查可执行文件名这条 Win32 路径真的能走通（拿自己试）。
    #[cfg(target_os = "windows")]
    #[test]
    fn resolves_own_process_name() {
        use super::process_name;
        let name = process_name(std::process::id()).expect("自己的进程名应该查得到");
        assert!(name.ends_with(".exe"), "拿到的不是可执行文件名：{name}");
        // 只要最后一段，不是整条路径。
        assert!(!name.contains('\\') && !name.contains('/'));
    }
}
