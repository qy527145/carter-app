//! 区域截图：调**系统自带**的截图工具，拿回一张 PNG。
//!
//! ## 为什么不起自己的截图窗口
//!
//! 选区交互要覆盖全屏、跟随鼠标、处理多显示器缩放 —— 那是一个完整的窗口程序。
//! 各平台的桌面环境都已经有一个用顺手的：macOS 的 `screencapture -i`、
//! GNOME 的 `gnome-screenshot -a`、KDE 的 `spectacle -r`。用它们，行为与用户
//! 平时截图完全一致，也省掉权限弹窗的第二套实现。
//!
//! 拿到的字节交给图片库（`images::save_image`）入库，之后走与粘贴图片同一条路。

use std::path::PathBuf;
// 只有两个平台实现会用到它；Windows 上连截图工具都没有，也就没有 `Stdio::null()`。
#[cfg(not(target_os = "windows"))]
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
    // Windows 没有命令行可用的交互式选区截图工具；要做只能自己画一个全屏遮罩，
    // 那是另一个功能。这里明确说清楚，而不是悄悄截一张全屏图。
    Err("Windows 上还不支持区域截图；可以先截好再粘贴进来".into())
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
}
