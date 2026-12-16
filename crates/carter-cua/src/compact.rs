//! 读树结果的瘦身、限长与差分。
//!
//! 无障碍树是 computer use 里最贵的一次读取：普通窗口两三百个元素，每个元素
//! 带一串空字段和完整文本，一次就能吃掉上万 token。这里做三件事，且都只改
//! **字段**、不改元素顺序 —— 元素序号是驱动的遍历下标，删元素会让后续 id
//! 全部错位。
//!
//! 1. **逐元素瘦身**：丢掉空 `name`/`value`/`identifier`、默认的
//!    `enabled: true` / `focused: false`，长文本截断。
//! 2. **整棵树限长**：超过 [`MAX_TREE_BYTES`] 只保留前缀；前缀的序号不变。
//! 3. **差分**：`show_diff: true` 时只回变化的元素。元素顺序没变就沿用上一次
//!    的代际，**未变化的 id 继续可用** —— 模型不必为了拿一个新 id 再读一遍整棵树。

use serde_json::{Map, Value, json};

/// 一次 `get_tree` 默认读多少个元素。
///
/// 比驱动自己的 300 更保守：第一次读树只需要看到主要控件。真缺了再显式调大，
/// 而不是每次都把 300 个元素塞进上下文。
pub const DEFAULT_MAX_ELEMENTS: usize = 200;

/// 默认遍历深度。与两个平台的驱动默认值一致。
pub const DEFAULT_MAX_DEPTH: u32 = 8;

/// 一次读树结果正文的字节上限。超过就只保留前面的元素。
pub const MAX_TREE_BYTES: usize = 24_000;

const MAX_NAME_CHARS: usize = 120;
const MAX_VALUE_CHARS: usize = 240;
const MAX_IDENTIFIER_CHARS: usize = 96;

/// 上次读到的树。用来判断这次能不能走差分。
#[derive(Debug, Clone)]
pub struct TreeState {
    pub generation: u64,
    pub max_elements: usize,
    pub max_depth: u32,
    pub elements: Vec<Value>,
}

impl TreeState {
    /// 这次还能不能沿用上一代的 id。
    ///
    /// 两个条件缺一不可：
    /// - 遍历参数相同 —— 参数一变，驱动的序号整体错位；
    /// - 每个位置上元素的 role 没变 —— 说明没有元素被插到中间，下标仍然对应
    ///   同一批控件。role 相同但内容变了没关系，那正是差分要报的。
    pub fn can_diff(&self, next: &[Value], max_elements: usize, max_depth: u32) -> bool {
        self.max_elements == max_elements
            && self.max_depth == max_depth
            && order_matches(&self.elements, next)
    }
}

fn role(el: &Value) -> Option<&str> {
    el.get("role").and_then(Value::as_str)
}

fn order_matches(prev: &[Value], next: &[Value]) -> bool {
    // 空树不当作「顺序没变」：从有到无、从无到有都是结构变化，走完整读取更稳。
    if prev.is_empty() || next.is_empty() {
        return false;
    }
    let n = prev.len().min(next.len());
    (0..n).all(|i| role(&prev[i]) == role(&next[i]))
}

/// 逐元素瘦身。只删字段、截断文本，不增删元素。
pub fn compact_element(el: &mut Value) {
    let Value::Object(m) = el else {
        return;
    };
    // 数组下标就是序号，`index` 是驱动带出来的冗余；`id` 由契约层重新贴。
    m.remove("index");
    m.remove("id");

    for key in ["subrole", "name", "identifier", "value"] {
        if matches!(m.get(key), Some(Value::String(s)) if s.is_empty()) {
            m.remove(key);
        }
    }
    // 默认值不用重复说。反过来 `enabled: false` / `focused: true` 是有效信息。
    if m.get("enabled") == Some(&Value::Bool(true)) {
        m.remove("enabled");
    }
    if m.get("focused") == Some(&Value::Bool(false)) {
        m.remove("focused");
    }

    truncate_field(m, "name", MAX_NAME_CHARS);
    truncate_field(m, "value", MAX_VALUE_CHARS);
    truncate_field(m, "identifier", MAX_IDENTIFIER_CHARS);
}

fn truncate_field(m: &mut Map<String, Value>, key: &str, max: usize) {
    let Some(Value::String(s)) = m.get_mut(key) else {
        return;
    };
    // nth(max) 是第 max+1 个字符的字节位置 —— 从那里截断正好留下前 max 个。
    if let Some((cut, _)) = s.char_indices().nth(max) {
        s.truncate(cut);
        s.push('…');
    }
}

/// 按字节预算只保留前缀，返回被丢掉的元素数。
///
/// 至少保留一个元素：一个元素就超预算时也让它出去，否则模型会以为窗口是空的。
pub fn trim_to_budget(elements: &mut Vec<Value>, budget: usize) -> usize {
    if elements.is_empty() {
        return 0;
    }
    let mut used = 0usize;
    let mut keep = 0usize;
    for el in elements.iter() {
        let len = serde_json::to_string(el).map(|s| s.len()).unwrap_or(0) + 1;
        if keep > 0 && used + len > budget {
            break;
        }
        used += len;
        keep += 1;
    }
    let omitted = elements.len() - keep;
    if omitted > 0 {
        elements.truncate(keep);
    }
    omitted
}

/// 差分结果。
#[derive(Debug, Default)]
pub struct TreeDiff {
    /// 变化与新增的元素（已经带着当前代的 id）。
    pub elements: Vec<Value>,
    pub unchanged: usize,
    pub changed: usize,
    pub added: usize,
    /// 消失的元素。只给 role/name，不给 id —— 那些 id 已经指向别处了。
    pub removed: Vec<Value>,
}

/// 按位置比较两棵树。调用方保证顺序兼容（见 [`TreeState::can_diff`]）。
pub fn diff(prev: &[Value], cur: &[Value]) -> TreeDiff {
    let mut out = TreeDiff::default();
    for (i, el) in cur.iter().enumerate() {
        match prev.get(i) {
            Some(old) if same(old, el) => out.unchanged += 1,
            Some(_) => {
                out.changed += 1;
                out.elements.push(el.clone());
            }
            None => {
                out.added += 1;
                out.elements.push(el.clone());
            }
        }
    }
    for old in prev.iter().skip(cur.len()) {
        out.removed.push(describe_removed(old));
    }
    out
}

fn same(a: &Value, b: &Value) -> bool {
    let (Some(a), Some(b)) = (a.as_object(), b.as_object()) else {
        return a == b;
    };
    // id 每代都不同，不参与比较。
    a.len() == b.len()
        && a.iter()
            .filter(|(k, _)| k.as_str() != "id")
            .all(|(k, v)| b.get(k) == Some(v))
}

fn describe_removed(el: &Value) -> Value {
    let role = role(el).unwrap_or("element");
    match el.get("name").and_then(Value::as_str) {
        Some(name) if !name.is_empty() => json!({ "role": role, "name": name }),
        _ => json!({ "role": role }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_default_fields_are_dropped() {
        let mut el = json!({
            "index": 3,
            "role": "button",
            "subrole": "",
            "name": "保存",
            "identifier": "",
            "value": "",
            "enabled": true,
            "focused": false,
            "rect": { "x": 1, "y": 2, "width": 3, "height": 4 }
        });
        compact_element(&mut el);
        assert_eq!(
            el,
            json!({
                "role": "button",
                "name": "保存",
                "rect": { "x": 1, "y": 2, "width": 3, "height": 4 }
            })
        );
    }

    #[test]
    fn informative_flags_survive() {
        let mut el = json!({ "role": "button", "enabled": false, "focused": true });
        compact_element(&mut el);
        assert_eq!(el["enabled"], json!(false));
        assert_eq!(el["focused"], json!(true));
    }

    #[test]
    fn long_text_is_truncated_by_chars_not_bytes() {
        let mut el = json!({ "role": "text_field", "value": "汉".repeat(500) });
        compact_element(&mut el);
        let value = el["value"].as_str().unwrap();
        assert_eq!(
            value.chars().count(),
            MAX_VALUE_CHARS + 1,
            "保留上限个字符再补省略号"
        );
        assert!(value.ends_with('…'));
    }

    #[test]
    fn budget_keeps_a_prefix_and_never_drops_everything() {
        let mut els: Vec<Value> = (0..100)
            .map(|i| json!({ "role": "button", "name": format!("按钮 {i}") }))
            .collect();
        let omitted = trim_to_budget(&mut els, 400);
        assert!(omitted > 0);
        assert!(!els.is_empty());
        assert_eq!(els[0]["name"], json!("按钮 0"));
        assert_eq!(els.len() + omitted, 100);

        let mut one = vec![json!({ "role": "text_field", "value": "x".repeat(1000) })];
        assert_eq!(trim_to_budget(&mut one, 10), 0);
        assert_eq!(one.len(), 1);
    }

    #[test]
    fn diff_reports_only_changed_and_added_elements() {
        let prev = vec![
            json!({ "role": "button", "name": "A", "id": "1:0" }),
            json!({ "role": "button", "name": "B", "id": "1:1" }),
            json!({ "role": "button", "name": "C", "id": "1:2" }),
        ];
        let cur = vec![
            json!({ "role": "button", "name": "A", "id": "1:0" }),
            json!({ "role": "button", "name": "B2", "id": "1:1" }),
            json!({ "role": "button", "name": "C", "id": "1:2" }),
            json!({ "role": "button", "name": "D", "id": "1:3" }),
        ];
        let d = diff(&prev, &cur);
        assert_eq!(d.unchanged, 2);
        assert_eq!(d.changed, 1);
        assert_eq!(d.added, 1);
        assert_eq!(d.elements.len(), 2);
        assert_eq!(d.elements[0]["name"], json!("B2"));
        assert_eq!(d.elements[1]["name"], json!("D"));
        assert!(d.removed.is_empty());
    }

    #[test]
    fn diff_lists_removed_elements_without_ids() {
        let prev = vec![
            json!({ "role": "button", "name": "A", "id": "1:0" }),
            json!({ "role": "button", "name": "B", "id": "1:1" }),
        ];
        let cur = vec![json!({ "role": "button", "name": "A", "id": "1:0" })];
        let d = diff(&prev, &cur);
        assert_eq!(d.removed, vec![json!({ "role": "button", "name": "B" })]);
    }

    #[test]
    fn order_is_compatible_only_when_roles_line_up() {
        let prev = vec![
            json!({ "role": "button", "name": "A" }),
            json!({ "role": "button", "name": "B" }),
        ];
        let same_roles = vec![
            json!({ "role": "button", "name": "A" }),
            json!({ "role": "text_field", "name": "B" }),
        ];
        assert!(!order_matches(&prev, &same_roles));

        let shifted = vec![
            json!({ "role": "text_field", "name": "X" }),
            json!({ "role": "button", "name": "A" }),
            json!({ "role": "button", "name": "B" }),
        ];
        assert!(!order_matches(&prev, &shifted));

        let changed_text = vec![
            json!({ "role": "button", "name": "A" }),
            json!({ "role": "button", "name": "B（已改）" }),
        ];
        assert!(order_matches(&prev, &changed_text));
    }
}
