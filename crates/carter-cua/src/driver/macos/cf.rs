//! CoreFoundation 的最小封装。
//!
//! 只做四件事：拿指针、读类型、取数组元素、把属性值转成 Rust 字符串。
//! 为什么不用现成的 CF 封装：AX 属性值是一个**异构**的 `CFTypeRef`
//! （字符串 / 数字 / 布尔 / AXValue 都可能），按泛型包装反而要一路 downcast，
//! 而这里需要的只是「看一眼类型，再读出来」。

use std::ffi::c_void;

use objc2_core_foundation::CFString;

pub type Ptr = *const c_void;

const CF_NUMBER_SINT64: i32 = 4;
const CF_NUMBER_FLOAT64: i32 = 6;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    pub fn CFRelease(cf: Ptr);
    pub fn CFRetain(cf: Ptr) -> Ptr;
    pub fn CFGetTypeID(cf: Ptr) -> usize;
    pub fn CFStringGetTypeID() -> usize;
    pub fn CFNumberGetTypeID() -> usize;
    pub fn CFBooleanGetTypeID() -> usize;
    pub fn CFArrayGetTypeID() -> usize;
    pub fn CFDictionaryGetTypeID() -> usize;
    pub fn CFArrayGetCount(array: Ptr) -> isize;
    pub fn CFArrayGetValueAtIndex(array: Ptr, index: isize) -> Ptr;
    pub fn CFArrayCreate(
        allocator: Ptr,
        values: *const Ptr,
        num_values: isize,
        call_backs: *const ArrayCallBacks,
    ) -> Ptr;
    pub fn CFDictionaryGetValue(dict: Ptr, key: Ptr) -> Ptr;
    fn CFNumberGetValue(number: Ptr, the_type: i32, value_ptr: *mut c_void) -> u8;
    fn CFBooleanGetValue(boolean: Ptr) -> u8;
}

/// `CFArrayCallBacks`（CFArray.h）。
///
/// 只需要 retain / release 两项 —— 那正是 `kCFTypeArrayCallBacks` 的行为。
/// 自己写一份，就不用为一个导出数据符号做 `extern static`。
#[repr(C)]
pub struct ArrayCallBacks {
    version: isize,
    retain: Option<unsafe extern "C" fn(*const c_void, *const c_void) -> *const c_void>,
    release: Option<unsafe extern "C" fn(*const c_void, *const c_void)>,
    copy_description: Option<unsafe extern "C" fn(*const c_void) -> *const c_void>,
    equal: Option<unsafe extern "C" fn(*const c_void, *const c_void) -> u8>,
}

unsafe extern "C" fn array_retain(_alloc: *const c_void, value: *const c_void) -> *const c_void {
    unsafe { CFRetain(value) }
}

unsafe extern "C" fn array_release(_alloc: *const c_void, value: *const c_void) {
    unsafe { CFRelease(value) };
}

static ARRAY_CALLBACKS: ArrayCallBacks = ArrayCallBacks {
    version: 0,
    retain: Some(array_retain),
    release: Some(array_release),
    copy_description: None,
    equal: None,
};

/// 持有 +1 引用的 CF 对象。所有 `Copy*` 规则的返回值都该包一层，
/// 否则每次读树都会漏一个对象 —— 几百个元素乘上每轮调用，泄漏很快就有感知。
pub struct Owned(Ptr);

impl Owned {
    /// 接管一个 +1 引用。空指针返回 `None`（AX 的「没有这个值」）。
    pub fn new(ptr: Ptr) -> Option<Self> {
        (!ptr.is_null()).then_some(Self(ptr))
    }

    /// 从别人的指针拿一份自己的引用。数组里的元素在数组释放后不再有效，
    /// 遍历时必须先 retain。
    ///
    /// # Safety
    ///
    /// `ptr` 必须是有效的 CF 对象指针。
    pub unsafe fn retain(ptr: Ptr) -> Option<Self> {
        if ptr.is_null() {
            None
        } else {
            Some(Self(unsafe { CFRetain(ptr) }))
        }
    }

    pub fn as_ptr(&self) -> Ptr {
        self.0
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) };
    }
}

pub fn type_id(ptr: Ptr) -> usize {
    if ptr.is_null() {
        return 0;
    }
    unsafe { CFGetTypeID(ptr) }
}

pub fn is_type(ptr: Ptr, type_id_of: unsafe extern "C" fn() -> usize) -> bool {
    !ptr.is_null() && type_id(ptr) == unsafe { type_id_of() }
}

/// CFString → String。不是字符串返回 `None`。
pub fn string(ptr: Ptr) -> Option<String> {
    if !is_type(ptr, CFStringGetTypeID) {
        return None;
    }
    // 类型刚刚核对过，按 CFString 解读是安全的；Display 走的是 CFStringGetCString。
    Some(unsafe { &*(ptr as *const CFString) }.to_string())
}

pub fn number(ptr: Ptr) -> Option<i64> {
    if !is_type(ptr, CFNumberGetTypeID) {
        return None;
    }
    let mut value: i64 = 0;
    let ok = unsafe { CFNumberGetValue(ptr, CF_NUMBER_SINT64, (&raw mut value).cast()) };
    (ok != 0).then_some(value)
}

pub fn boolean(ptr: Ptr) -> Option<bool> {
    if !is_type(ptr, CFBooleanGetTypeID) {
        return None;
    }
    Some(unsafe { CFBooleanGetValue(ptr) } != 0)
}

/// 属性值的可读形式。数字与布尔也转成字符串：契约层给值留的位置只有一个，
/// 模型读 "true" / "0.5" 都够用，而多分几个字段会让树大一圈、模型更容易挑错。
pub fn value_string(ptr: Ptr) -> Option<String> {
    if is_type(ptr, CFStringGetTypeID) {
        return string(ptr);
    }
    if is_type(ptr, CFNumberGetTypeID) {
        // 先试整数，再试浮点：滑块的 0.5 用整数读会失败而不是变 0。
        if let Some(n) = number(ptr) {
            return Some(n.to_string());
        }
        let mut value: f64 = 0.0;
        let ok = unsafe { CFNumberGetValue(ptr, CF_NUMBER_FLOAT64, (&raw mut value).cast()) };
        return (ok != 0).then(|| value.to_string());
    }
    if is_type(ptr, CFBooleanGetTypeID) {
        return boolean(ptr).map(|b| b.to_string());
    }
    None
}

/// 数组元素。返回的指针只在数组活着时有效，调用方需要 retain 才能留。
pub fn array_items(array: Ptr) -> Vec<Ptr> {
    if !is_type(array, CFArrayGetTypeID) {
        return Vec::new();
    }
    let count = unsafe { CFArrayGetCount(array) };
    (0..count)
        .map(|i| unsafe { CFArrayGetValueAtIndex(array, i) })
        .collect()
}

/// 用一组 CF 对象造一个 CFArray（+1 引用，调用方负责释放）。
///
/// AX 的 `AXSelectedRows` 这类属性要的是一个数组，而 CoreFoundation 没有
/// 「从裸指针造数组」的安全入口，只能过 `CFArrayCreate`。
pub fn array_of(items: &[Ptr]) -> Option<Owned> {
    let array = unsafe {
        CFArrayCreate(
            std::ptr::null(),
            items.as_ptr(),
            items.len() as isize,
            &raw const ARRAY_CALLBACKS,
        )
    };
    Owned::new(array)
}

/// 字典取值。AX 的字典很少，但 `CGWindowListCopyWindowInfo` 返回的就是字典数组。
pub fn dict_get(dict: Ptr, key: Ptr) -> Ptr {
    if !is_type(dict, CFDictionaryGetTypeID) || key.is_null() {
        return std::ptr::null();
    }
    unsafe { CFDictionaryGetValue(dict, key) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_core_foundation::CFBoolean;

    #[test]
    fn reads_a_cfstring() {
        let s = CFString::from_str("hello");
        assert_eq!(string(&*s as *const CFString as Ptr), Some("hello".into()));
        assert_eq!(
            value_string(&*s as *const CFString as Ptr),
            Some("hello".into())
        );
    }

    #[test]
    fn reads_a_cfboolean() {
        let t = CFBoolean::new(true);
        let ptr = t as *const CFBoolean as Ptr;
        assert_eq!(boolean(ptr), Some(true));
        assert_eq!(value_string(ptr), Some("true".into()));
    }

    #[test]
    fn rejects_the_wrong_type_instead_of_guessing() {
        let t = CFBoolean::new(false);
        let ptr = t as *const CFBoolean as Ptr;
        assert_eq!(string(ptr), None);
        assert_eq!(number(ptr), None);
    }

    #[test]
    fn null_is_none_everywhere() {
        let null = std::ptr::null();
        assert_eq!(string(null), None);
        assert_eq!(number(null), None);
        assert_eq!(boolean(null), None);
        assert!(array_items(null).is_empty());
        assert_eq!(dict_get(null, null), null);
    }
}
