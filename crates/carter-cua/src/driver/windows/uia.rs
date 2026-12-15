//! UI Automation：读无障碍树、`invoke`、`set_value`。
//!
//! 对应 DSH 的 `cua-windows` 里那层「基于 UI Automation 的 .NET helper」。
//!
//! ## 为什么不缓存元素对象
//!
//! 元素 id 在契约层是 `<代际>:<序号>`，序号就是一次 BFS 的下标。`invoke` 收到
//! 序号后**重新走一遍同样的遍历**取到元素，而不是把 `IUIAutomationElement`
//! 存在表里。理由：
//!
//! * COM 对象跨线程持有的规矩太多，而工具调用可能落在任意 tokio worker 上；
//! * 界面本来就在动，缓存住的元素很快就是旧的 —— DSH 那边也是「id 只对最新
//!   一次快照有效」，重新遍历反而是语义上最诚实的实现。
//!
//! 代价是每次操作多一次遍历。几百个元素的树是毫秒级，可以接受。
//!
//! ## 遍历参数必须一致
//!
//! `get_tree` 可以带 `max_elements` / `max_depth`，它们会改变下标。所以驱动
//! 记住每个窗口上次用的参数（见 [`super::WindowsDriver`]），`invoke` 时按同一组
//! 参数重走 —— 否则同一个序号会指到别的控件上。

use serde_json::{Value, json};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationInvokePattern,
    IUIAutomationValuePattern, TreeScope_Children, UIA_InvokePatternId, UIA_ValuePatternId,
};

use crate::types::{CuaError, CuaResult, ErrorCode};

/// 一次遍历的最多元素数与最大深度。树大起来能上千个节点，不设上限的话
/// 一次结果就能吃掉整个上下文窗口。
pub const DEFAULT_MAX_ELEMENTS: usize = 300;
pub const DEFAULT_MAX_DEPTH: u32 = 8;

fn automation() -> CuaResult<IUIAutomation> {
    unsafe {
        // 幂等：已经初始化过会返回 S_FALSE 或 RPC_E_CHANGED_MODE，都不影响使用。
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let auto: IUIAutomation = CoCreateInstance(
            &CUIAutomation,
            None::<&windows::core::IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
        .map_err(|e| CuaError::new(ErrorCode::Native, format!("初始化 UI Automation 失败: {e}")))?;
        Ok(auto)
    }
}

fn root_for(auto: &IUIAutomation, hwnd: HWND) -> CuaResult<IUIAutomationElement> {
    unsafe { auto.ElementFromHandle(hwnd) }
        .map_err(|e| CuaError::new(ErrorCode::Native, format!("取窗口元素失败: {e}")))
}

/// BFS 遍历，含根节点。下标即元素序号。
fn walk(
    auto: &IUIAutomation,
    root: &IUIAutomationElement,
    max_elements: usize,
    max_depth: u32,
) -> Vec<IUIAutomationElement> {
    let mut out: Vec<IUIAutomationElement> = Vec::new();
    let mut frontier: std::collections::VecDeque<(IUIAutomationElement, u32)> =
        std::collections::VecDeque::new();
    frontier.push_back((root.clone(), 0));

    while let Some((el, depth)) = frontier.pop_front() {
        if out.len() >= max_elements {
            break;
        }
        out.push(el.clone());
        if depth >= max_depth {
            continue;
        }
        for child in children(auto, &el) {
            if out.len() + frontier.len() >= max_elements {
                break;
            }
            frontier.push_back((child, depth + 1));
        }
    }
    out
}

fn children(auto: &IUIAutomation, el: &IUIAutomationElement) -> Vec<IUIAutomationElement> {
    let Ok(cond) = (unsafe { auto.CreateTrueCondition() }) else {
        return Vec::new();
    };
    let Ok(arr) = (unsafe { el.FindAll(TreeScope_Children, &cond) }) else {
        return Vec::new();
    };
    let len = unsafe { arr.Length() }.unwrap_or(0);
    (0..len)
        .filter_map(|i| unsafe { arr.GetElement(i) }.ok())
        .collect()
}

/// 只有这几类控件值得读 Value：别的去问一遍只是白白多一次跨进程调用。
fn value_bearing(control_type: i32) -> bool {
    matches!(
        control_type,
        50004 // edit
        | 50030 // document
        | 50003 // combo_box
        | 50020 // text
        | 50029 // data_item
    )
}

fn describe(el: &IUIAutomationElement, index: usize) -> Value {
    // 单独读每个属性：某些自定义控件会拒绝其中一两个，不能让整棵树跟着塌。
    let name = unsafe { el.CurrentName() }
        .map(|b| b.to_string())
        .unwrap_or_default();
    let automation_id = unsafe { el.CurrentAutomationId() }
        .map(|b| b.to_string())
        .unwrap_or_default();
    let control_type = unsafe { el.CurrentControlType() }.map(|c| c.0).unwrap_or(0);
    let role = control_type_name(control_type);
    let value = if value_bearing(control_type) {
        read_value(el)
    } else {
        None
    };
    let enabled = unsafe { el.CurrentIsEnabled() }
        .map(|b| b.as_bool())
        .unwrap_or(true);
    let offscreen = unsafe { el.CurrentIsOffscreen() }
        .map(|b| b.as_bool())
        .unwrap_or(false);
    let rect = unsafe { el.CurrentBoundingRectangle() }.unwrap_or(RECT::default());

    json!({
        "index": index,
        "role": role,
        "name": name,
        "automation_id": automation_id,
        "enabled": enabled,
        "offscreen": offscreen,
        "value": value,
        "rect": {
            "x": rect.left,
            "y": rect.top,
            "width": rect.right - rect.left,
            "height": rect.bottom - rect.top,
        },
    })
}

/// 当前文本。只读控件也读 —— 模型需要知道输入框里已经有什么。
fn read_value(el: &IUIAutomationElement) -> Option<String> {
    let pattern =
        unsafe { el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) }.ok()?;
    unsafe { pattern.CurrentValue() }
        .ok()
        .map(|b| b.to_string())
}

fn bstr(text: &str) -> windows::core::BSTR {
    windows::core::BSTR::from(text)
}

/// 读一整个窗口的树。
pub fn tree(hwnd: HWND, max_elements: usize, max_depth: u32) -> CuaResult<Value> {
    let auto = automation()?;
    let root = root_for(&auto, hwnd)?;
    let elements = walk(&auto, &root, max_elements, max_depth);
    let mut out = Vec::with_capacity(elements.len());
    for (i, el) in elements.iter().enumerate() {
        out.push(describe(el, i));
    }
    Ok(json!({ "elements": out, "truncated": elements.len() >= max_elements }))
}

fn element_at(
    hwnd: HWND,
    index: usize,
    max_elements: usize,
    max_depth: u32,
) -> CuaResult<IUIAutomationElement> {
    let auto = automation()?;
    let root = root_for(&auto, hwnd)?;
    walk(&auto, &root, max_elements, max_depth)
        .into_iter()
        .nth(index)
        .ok_or_else(|| {
            CuaError::new(
                ErrorCode::ElementStale,
                format!("序号 {index} 超出本次遍历范围 —— 重新 get_tree"),
            )
        })
}

/// 触发元素默认动作。**不移动指针** —— 这是整条链路里最不打扰用户的一步。
pub fn invoke(hwnd: HWND, index: usize, max_elements: usize, max_depth: u32) -> CuaResult<Value> {
    let el = element_at(hwnd, index, max_elements, max_depth)?;
    let pattern =
        unsafe { el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) }
            .map_err(|e| {
                CuaError::new(
                    ErrorCode::Native,
                    format!("元素 {index} 不支持 Invoke 模式（可能不是按钮）: {e}"),
                )
            })?;
    unsafe { pattern.Invoke() }
        .map_err(|e| CuaError::new(ErrorCode::Native, format!("Invoke 失败: {e}")))?;
    Ok(json!({ "dispatched": true }))
}

/// 直接写 Value。比模拟键盘可靠：不依赖焦点，也不会把输入法搅进来。
pub fn set_value(
    hwnd: HWND,
    index: usize,
    value: &str,
    max_elements: usize,
    max_depth: u32,
) -> CuaResult<Value> {
    let el = element_at(hwnd, index, max_elements, max_depth)?;
    let pattern =
        unsafe { el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) }
            .map_err(|e| {
                CuaError::new(
                    ErrorCode::Native,
                    format!("元素 {index} 不支持 Value 模式（可能不是输入框）: {e}"),
                )
            })?;
    unsafe { pattern.SetValue(&bstr(value)) }
        .map_err(|e| CuaError::new(ErrorCode::Native, format!("SetValue 失败: {e}")))?;
    Ok(json!({ "dispatched": true }))
}

/// UIA 的控件类型 → 可读名字。没列到的返回 `control:<id>`，模型至少能看出
/// 「这是同一类东西」。
fn control_type_name(id: i32) -> &'static str {
    match id {
        50000 => "button",
        50001 => "calendar",
        50002 => "checkbox",
        50003 => "combobox",
        50004 => "edit",
        50005 => "hyperlink",
        50006 => "image",
        50007 => "list_item",
        50008 => "list",
        50009 => "menu",
        50010 => "menu_bar",
        50011 => "menu_item",
        50012 => "progress_bar",
        50013 => "radio_button",
        50014 => "scroll_bar",
        50015 => "slider",
        50016 => "spinner",
        50017 => "status_bar",
        50018 => "tab",
        50019 => "tab_item",
        50020 => "text",
        50021 => "tool_bar",
        50022 => "tool_tip",
        50023 => "tree",
        50024 => "tree_item",
        50025 => "custom",
        50026 => "group",
        50027 => "thumb",
        50028 => "data_grid",
        50029 => "data_item",
        50030 => "document",
        50031 => "split_button",
        50032 => "window",
        50033 => "pane",
        50034 => "header",
        50035 => "header_item",
        50036 => "table",
        50037 => "title_bar",
        50038 => "separator",
        50039 => "semantic_zoom",
        50040 => "app_bar",
        _ => "unknown",
    }
}
