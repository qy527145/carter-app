//! 截图：ScreenCaptureKit。
//!
//! ## 为什么是 `SCScreenshotManager` 而不是 `SCStream`
//!
//! 一个动作只要一张图。`SCStream` 要建会话、收 `CMSampleBuffer`、再停止 ——
//! macOS 14 起的 `SCScreenshotManager.captureImageWithFilter:configuration:`
//! 一次调用直接给一张 `CGImage`，代码量和出错面都小一个量级。
//!
//! ## 坐标与像素
//!
//! macOS 的坐标单位是「点」，Retina 屏上 1 点 = 2 像素。这里按窗口所在显示器的
//! 实际倍率算输出尺寸，再把「每点多少像素」放进返回值（`scale`）——
//! 模型在图上量出来的位置除以它，就是窗口内的点坐标。
//!
//! ## 权限
//!
//! 没有「屏幕录制」权限时，ScreenCaptureKit 拿到的是空窗口列表或直接报错。
//! 首次用到时主动申请一次（系统只会弹一次），之后明确返回 `PERMISSION_DENIED`。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_core_foundation::{CFData, CFMutableData, CFString, CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSArray, NSError};
use objc2_image_io::CGImageDestination;
use objc2_screen_capture_kit::{
    SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration, SCWindow,
};

use crate::types::{CuaError, CuaResult, ErrorCode, PermissionState, Rect};

const HINT: &str =
    "系统设置 → 隐私与安全性 → 屏幕录制，勾选运行 carter 的程序；授权后通常要重启应用才生效";
const TIMEOUT: Duration = Duration::from_secs(10);

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> u8;
    fn CGRequestScreenCaptureAccess() -> u8;
}

/// 截好的一张图。
pub struct Captured {
    /// base64 的 PNG。
    pub image: String,
    /// 图像实际像素尺寸（可能被 `MAX_SCREENSHOT_EDGE` 降过）。
    pub width: u32,
    pub height: u32,
    /// 图像像素 / 窗口点。模型用它把图上的坐标换回窗口坐标。
    pub scale: f64,
}

pub fn screen_recording() -> bool {
    unsafe { CGPreflightScreenCaptureAccess() != 0 }
}

pub fn request_screen_recording() -> bool {
    unsafe { CGRequestScreenCaptureAccess() != 0 }
}

fn prompt_once() {
    static PROMPTED: AtomicBool = AtomicBool::new(false);
    if !PROMPTED.swap(true, Ordering::SeqCst) {
        let _ = request_screen_recording();
    }
}

pub fn permission() -> PermissionState {
    PermissionState {
        kind: "screen_recording".into(),
        name: "屏幕录制".into(),
        granted: screen_recording(),
        hint: HINT.into(),
    }
}

fn permission_error() -> CuaError {
    CuaError::new(
        ErrorCode::PermissionDenied,
        format!("需要「屏幕录制」权限：{HINT}"),
    )
}

/// 截图指定的窗口（CGWindowID）。
pub fn capture_window(window_id: u32, fallback_rect: Rect) -> CuaResult<Captured> {
    if !screen_recording() {
        prompt_once();
        return Err(permission_error());
    }
    if fallback_rect.is_empty() {
        return Err(CuaError::new(ErrorCode::WindowChanged, "窗口尺寸为 0"));
    }

    let content = shareable_content()?;
    let window = find_window(&content, window_id)?;

    let frame = unsafe { window.frame() };
    let frame = if frame.size.width > 0.0 && frame.size.height > 0.0 {
        frame
    } else {
        CGRect {
            origin: CGPoint {
                x: f64::from(fallback_rect.x),
                y: f64::from(fallback_rect.y),
            },
            size: CGSize {
                width: f64::from(fallback_rect.width),
                height: f64::from(fallback_rect.height),
            },
        }
    };

    let scale = backing_scale(&content, frame);

    // 目标像素尺寸：先按显示器倍率放大，再压到长边上限以内。
    let mut pixel_width = (frame.size.width * scale).round().max(1.0) as u32;
    let mut pixel_height = (frame.size.height * scale).round().max(1.0) as u32;
    let max_edge = crate::MAX_SCREENSHOT_EDGE;
    if pixel_width.max(pixel_height) > max_edge {
        let shrink = f64::from(max_edge) / f64::from(pixel_width.max(pixel_height));
        pixel_width = (f64::from(pixel_width) * shrink).round().max(1.0) as u32;
        pixel_height = (f64::from(pixel_height) * shrink).round().max(1.0) as u32;
    }
    // 偶数宽高：部分编码路径对奇数尺寸不友好，提前对齐没有代价。
    pixel_width &= !1;
    pixel_height &= !1;
    let pixel_width = pixel_width.max(2);
    let pixel_height = pixel_height.max(2);
    let effective_scale = f64::from(pixel_width) / frame.size.width.max(1.0);

    let filter = unsafe {
        SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &window)
    };
    let config = unsafe { SCStreamConfiguration::new() };
    unsafe {
        config.setWidth(pixel_width as usize);
        config.setHeight(pixel_height as usize);
        config.setShowsCursor(false);
        config.setScalesToFit(true);
    }

    let (tx, rx) = mpsc::channel::<Result<(Vec<u8>, u32, u32), String>>();
    let block = RcBlock::new(move |image: *mut CGImage, error: *mut NSError| {
        let message = ns_error_message(error);
        // CGImage 只在回调期间有效：编码必须在这里做，不能把指针送出去。
        let result = if image.is_null() {
            Err(message.unwrap_or_else(|| "ScreenCaptureKit 返回了空图".into()))
        } else {
            encode_png(image)
        };
        let _ = tx.send(result);
    });

    unsafe {
        SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
            &filter,
            &config,
            Some(&block),
        );
    }

    let (png, width, height) = match rx.recv_timeout(TIMEOUT) {
        Ok(Ok(image)) => image,
        Ok(Err(message)) => return Err(map_capture_error(message)),
        Err(_) => {
            return Err(CuaError::new(
                ErrorCode::NativeTimeout,
                "ScreenCaptureKit 10 秒没有返回图像",
            ));
        }
    };

    use base64::Engine as _;
    Ok(Captured {
        image: base64::engine::general_purpose::STANDARD.encode(png),
        width,
        height,
        scale: effective_scale,
    })
}

fn shareable_content() -> CuaResult<Retained<SCShareableContent>> {
    let (tx, rx) = mpsc::channel::<(Option<Retained<SCShareableContent>>, Option<String>)>();
    let block = RcBlock::new(
        move |content: *mut SCShareableContent, error: *mut NSError| {
            let message = ns_error_message(error);
            // SAFETY: 回调给的指针在回调期间有效；retain 之后才能带出去。
            let content = unsafe { Retained::retain(content) };
            let _ = tx.send((content, message));
        },
    );
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&block) };

    match rx.recv_timeout(TIMEOUT) {
        Ok((Some(content), _)) => Ok(content),
        Ok((None, Some(message))) => Err(map_capture_error(message)),
        Ok((None, None)) => Err(CuaError::new(
            ErrorCode::Native,
            "ScreenCaptureKit 没有返回可共享内容",
        )),
        Err(_) => Err(CuaError::new(
            ErrorCode::NativeTimeout,
            "ScreenCaptureKit 10 秒没有返回可共享内容",
        )),
    }
}

fn find_window(content: &SCShareableContent, window_id: u32) -> CuaResult<Retained<SCWindow>> {
    let windows = unsafe { content.windows() };
    for i in 0..windows.count() {
        let window = windows.objectAtIndex(i);
        if unsafe { window.windowID() } == window_id {
            return Ok(window);
        }
    }
    Err(CuaError::new(
        ErrorCode::WindowChanged,
        format!("窗口 {window_id} 已关闭或不在可共享列表里 —— 先 get_windows"),
    ))
}

/// 窗口所在显示器的像素/点倍率。Retina 上是 2，外接 1x 屏是 1。
fn backing_scale(content: &SCShareableContent, frame: CGRect) -> f64 {
    let displays: Retained<NSArray<objc2_screen_capture_kit::SCDisplay>> =
        unsafe { content.displays() };
    let center_x = frame.origin.x + frame.size.width / 2.0;
    let center_y = frame.origin.y + frame.size.height / 2.0;

    for i in 0..displays.count() {
        let display = displays.objectAtIndex(i);
        let area = unsafe { display.frame() };
        let inside = center_x >= area.origin.x
            && center_x <= area.origin.x + area.size.width
            && center_y >= area.origin.y
            && center_y <= area.origin.y + area.size.height;
        if inside && area.size.width > 0.0 {
            let pixels = unsafe { display.width() } as f64;
            if pixels > 0.0 {
                return (pixels / area.size.width).max(1.0);
            }
        }
    }
    // 找不到就按 Retina 估。截图会被压到长边上限，估高的代价只是多降一次采样。
    2.0
}

fn ns_error_message(error: *mut NSError) -> Option<String> {
    if error.is_null() {
        return None;
    }
    Some(unsafe { (*error).localizedDescription() }.to_string())
}

/// ScreenCaptureKit 的失败字符串 → 契约层的错误。没有权限时它给的是
/// 「user declined TCC」一类的话，直白地翻成权限错误比原样回灌有用。
fn map_capture_error(message: String) -> CuaError {
    let lower = message.to_lowercase();
    if lower.contains("tcc")
        || lower.contains("declined")
        || lower.contains("not authorized")
        || lower.contains("permission")
    {
        permission_error()
    } else {
        CuaError::new(ErrorCode::Native, format!("ScreenCaptureKit: {message}"))
    }
}

/// CGImage → PNG 字节。在 ScreenCaptureKit 的回调里同步执行。
fn encode_png(image: *mut CGImage) -> Result<(Vec<u8>, u32, u32), String> {
    // SAFETY: 调用方保证 image 非空且在回调期间有效。
    let image = unsafe { &*image };
    let width = CGImage::width(Some(image)) as u32;
    let height = CGImage::height(Some(image)) as u32;
    if width == 0 || height == 0 {
        return Err("ScreenCaptureKit 返回了 0×0 的图".into());
    }

    let data = CFMutableData::new(None, 0).ok_or("CFDataCreateMutable 失败")?;
    let png = CFString::from_static_str("public.png");
    let destination = unsafe { CGImageDestination::with_data(&data, &png, 1, None) }
        .ok_or("创建 PNG 目标失败")?;
    unsafe { CGImageDestination::add_image(&destination, image, None) };
    if !unsafe { CGImageDestination::finalize(&destination) } {
        return Err("PNG 编码失败".into());
    }
    // CFMutableData 通过 Deref 走 CFData 的读取接口。
    Ok((CFData::to_vec(&data), width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_is_reported_without_prompting() {
        let state = permission();
        assert_eq!(state.kind, "screen_recording");
        assert_eq!(state.name, "屏幕录制");
        assert!(!state.hint.is_empty());
    }

    #[test]
    fn tcc_failures_become_permission_errors() {
        let cases = [
            "The user declined TCCs for application, window, display capture",
            "SCStreamError not authorized",
            "permission denied",
        ];
        for message in cases {
            assert_eq!(
                map_capture_error(message.to_string()).code,
                ErrorCode::PermissionDenied,
                "{message}"
            );
        }
        assert_eq!(
            map_capture_error("some other failure".into()).code,
            ErrorCode::Native
        );
    }
}
