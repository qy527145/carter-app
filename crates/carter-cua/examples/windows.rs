//! 打印窗口的前后顺序，用于排查落点判定。
//!
//! `CGWindowListCopyWindowInfo` 的返回顺序就是前后顺序（最前面的排最前）。
//! 这个例程把它原样倒出来，并且标出「包含了给定屏幕点」的那些窗口 ——
//! 排查「点会不会打到别人家里」时，只看这一份就够了。
//!
//! ```bash
//! cargo run -p carter-cua --example windows -- 614 173
//! ```

use objc2_core_foundation::{CFDictionary, CFString, CGRect};
use objc2_core_graphics::{
    CGRectMakeWithDictionaryRepresentation, CGWindowListCopyWindowInfo, CGWindowListOption,
    kCGWindowBounds, kCGWindowLayer, kCGWindowName, kCGWindowNumber, kCGWindowOwnerName,
    kCGWindowOwnerPID,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let point = match args.as_slice() {
        [x, y] => match (x.parse::<f64>(), y.parse::<f64>()) {
            (Ok(x), Ok(y)) => Some((x, y)),
            _ => {
                eprintln!("坐标要是数字：windows <x> <y>");
                return;
            }
        },
        [] => None,
        _ => {
            eprintln!("用法：windows [<x> <y>]");
            return;
        }
    };

    let options =
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(list) = CGWindowListCopyWindowInfo(options, 0) else {
        eprintln!("CGWindowListCopyWindowInfo 返回空");
        return;
    };

    let key = |key: &'static CFString| -> *const CFDictionary {
        std::ptr::from_ref(unsafe { &*std::ptr::from_ref(key) }).cast()
    };
    let _ = key;

    let list_ptr = std::ptr::from_ref(&*list).cast::<std::ffi::c_void>();
    let count = cfi(list_ptr);
    println!("窗口总数 {count}（顺序即前后顺序）");

    for i in 0..count {
        let dict = cfi_at(list_ptr, i);
        if dict.is_null() {
            continue;
        }
        let pid = cfn(cfd(dict, unsafe { kCGWindowOwnerPID })).unwrap_or(0);
        let id = cfn(cfd(dict, unsafe { kCGWindowNumber })).unwrap_or(0);
        let layer = cfn(cfd(dict, unsafe { kCGWindowLayer })).unwrap_or(0);
        let owner = cfs(cfd(dict, unsafe { kCGWindowOwnerName })).unwrap_or_default();
        let title = cfs(cfd(dict, unsafe { kCGWindowName })).unwrap_or_default();

        let mut frame = CGRect::default();
        let ok = unsafe {
            CGRectMakeWithDictionaryRepresentation(
                Some(&*(cfd(dict, kCGWindowBounds) as *const CFDictionary)),
                &mut frame,
            )
        };
        if !ok {
            continue;
        }

        let hit = point.is_some_and(|(x, y)| {
            x >= frame.origin.x
                && x < frame.origin.x + frame.size.width
                && y >= frame.origin.y
                && y < frame.origin.y + frame.size.height
        });

        println!(
            "{:>3} {} pid={:<6} win={:<8} layer={:<4} ({:>5.0},{:>5.0} {:>5.0}x{:<5.0}) {:<20} {}{}",
            i,
            if hit { "HIT" } else { "   " },
            pid,
            id,
            layer,
            frame.origin.x,
            frame.origin.y,
            frame.size.width,
            frame.size.height,
            owner,
            title,
            if hit { "  ← 落点在这里" } else { "" },
        );
    }

    // 无障碍的点位命中：这才是「这个点真正属于谁」。
    if let Some((x, y)) = point {
        println!("\n--- AX 点位命中 ({x}, {y}) ---");
        unsafe {
            let sys = AXUIElementCreateSystemWide();
            if sys.is_null() {
                println!("AXUIElementCreateSystemWide 返回空");
                return;
            }
            let mut element: *const std::ffi::c_void = std::ptr::null();
            let code = AXUIElementCopyElementAtPosition(sys, x as f32, y as f32, &mut element);
            if code != 0 || element.is_null() {
                println!("AXUIElementCopyElementAtPosition 失败，AXError {code}");
                return;
            }
            let mut pid: i32 = 0;
            AXUIElementGetPid(element, &mut pid);
            println!(
                "pid={pid}  role={:?}  title={:?}",
                ax_attr(element, "AXRole"),
                ax_attr(element, "AXTitle"),
            );
            println!("（对照：窗口列表里第一个 HIT 的是谁）");
        }
    }
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXUIElementCreateSystemWide() -> *const std::ffi::c_void;
    fn AXUIElementCopyElementAtPosition(
        application: *const std::ffi::c_void,
        x: f32,
        y: f32,
        element: *mut *const std::ffi::c_void,
    ) -> i32;
    fn AXUIElementGetPid(element: *const std::ffi::c_void, pid: *mut i32) -> i32;
    fn AXUIElementCopyAttributeValue(
        element: *const std::ffi::c_void,
        attribute: *const std::ffi::c_void,
        value: *mut *const std::ffi::c_void,
    ) -> i32;
}

fn ax_attr(element: *const std::ffi::c_void, name: &str) -> Option<String> {
    let key = CFString::from_str(name);
    let mut value: *const std::ffi::c_void = std::ptr::null();
    // 注意 `&*key`：CFRetained 是个包装，真正的对象指针在里面，直接取 `&key`
    // 会把包装体的地址当成 CFString 传出去。
    let code = unsafe {
        AXUIElementCopyAttributeValue(element, std::ptr::from_ref(&*key).cast(), &mut value)
    };
    if code != 0 {
        return None;
    }
    cfs(value)
}

// --- 最小 CF 辅助：只够本示例用 ---

unsafe extern "C" {
    fn CFArrayGetCount(array: *const std::ffi::c_void) -> isize;
    fn CFArrayGetValueAtIndex(
        array: *const std::ffi::c_void,
        idx: isize,
    ) -> *const std::ffi::c_void;
    fn CFDictionaryGetValue(
        dict: *const std::ffi::c_void,
        key: *const std::ffi::c_void,
    ) -> *const std::ffi::c_void;
    fn CFNumberGetValue(
        number: *const std::ffi::c_void,
        the_type: isize,
        value: *mut std::ffi::c_void,
    ) -> u8;
    fn CFStringGetCString(
        string: *const std::ffi::c_void,
        buffer: *mut i8,
        size: isize,
        encoding: u32,
    ) -> u8;
}

fn cfi(array: *const std::ffi::c_void) -> isize {
    unsafe { CFArrayGetCount(array) }
}

fn cfi_at(array: *const std::ffi::c_void, idx: isize) -> *const std::ffi::c_void {
    unsafe { CFArrayGetValueAtIndex(array, idx) }
}

fn cfd(dict: *const std::ffi::c_void, key: &CFString) -> *const std::ffi::c_void {
    let key = std::ptr::from_ref(key).cast::<std::ffi::c_void>();
    unsafe { CFDictionaryGetValue(dict, key) }
}

fn cfn(number: *const std::ffi::c_void) -> Option<i64> {
    if number.is_null() {
        return None;
    }
    let mut out: i64 = 0;
    let ok = unsafe {
        CFNumberGetValue(
            number,
            /* kCFNumberSInt64Type */ 4,
            std::ptr::from_mut(&mut out).cast(),
        )
    };
    (ok != 0).then_some(out)
}

fn cfs(string: *const std::ffi::c_void) -> Option<String> {
    if string.is_null() {
        return None;
    }
    let mut buf = [0i8; 1024];
    let ok = unsafe {
        CFStringGetCString(
            string,
            buf.as_mut_ptr(),
            buf.len() as isize,
            /* kCFStringEncodingUTF8 */ 0x0800_0100,
        )
    };
    if ok == 0 {
        return None;
    }
    Some(
        unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) }
            .to_string_lossy()
            .into_owned(),
    )
}
