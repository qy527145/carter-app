//! 元素 id 的代际。
//!
//! 规则抄自 DSH：**元素 id 只对最新一次快照有效**，读一次树就让上一代的 id
//! 全部作废。理由很实际 —— 界面在两次调用之间变了以后，拿旧 id 去 `invoke`
//! 轻则点空，重点会点到原本不该动的东西上。
//!
//! id 的形状是 `<generation>:<index>`：`generation` 是应用级递增计数，`index`
//! 是该次遍历里的序号。驱动不需要知道代际，它只返回序号；代际由契约层贴上去。

use std::collections::HashMap;

use crate::types::{CuaError, CuaResult, ErrorCode};

/// 解析出来的元素 id。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElementId {
    pub generation: u64,
    pub index: usize,
}

impl ElementId {
    pub fn encode(&self) -> String {
        format!("{}:{}", self.generation, self.index)
    }
}

/// `"12:3"` → `ElementId { generation: 12, index: 3 }`。
pub fn parse(raw: &str) -> Option<ElementId> {
    let (g, i) = raw.split_once(':')?;
    Some(ElementId {
        generation: g.parse().ok()?,
        index: i.parse().ok()?,
    })
}

pub fn encode(generation: u64, index: usize) -> String {
    ElementId { generation, index }.encode()
}

/// 每个应用当前的快照代际。
#[derive(Debug, Default)]
pub struct Snapshots {
    next: u64,
    current: HashMap<String, u64>,
}

impl Snapshots {
    pub fn new() -> Self {
        Self::default()
    }

    /// 开一代新快照并把旧的作废，返回新代际。
    pub fn begin(&mut self, app: &str) -> u64 {
        self.next += 1;
        let generation = self.next;
        self.current.insert(app.to_string(), generation);
        generation
    }

    pub fn current(&self, app: &str) -> Option<u64> {
        self.current.get(app).copied()
    }

    /// 操作前校验：这个 id 属于最新一代吗。
    pub fn ensure(&self, app: &str, generation: u64) -> CuaResult<()> {
        match self.current.get(app) {
            Some(cur) if *cur == generation => Ok(()),
            Some(cur) => Err(CuaError::new(
                ErrorCode::ElementStale,
                format!("元素来自第 {generation} 代快照，当前是第 {cur} 代 —— 先重新 get_tree"),
            )),
            None => Err(CuaError::new(
                ErrorCode::WindowChanged,
                format!("应用 {app} 还没有任何快照 —— 先 get_tree"),
            )),
        }
    }

    /// 丢掉全部代际。应用关闭、或用户要求重新开始时用。
    pub fn clear(&mut self) {
        self.current.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let id = ElementId {
            generation: 7,
            index: 42,
        };
        assert_eq!(parse(&id.encode()), Some(id));
        assert_eq!(parse("garbage"), None);
        assert_eq!(parse("1:"), None);
        assert_eq!(parse(":3"), None);
    }

    #[test]
    fn reading_a_new_tree_invalidates_the_old_one() {
        let mut s = Snapshots::new();
        let g1 = s.begin("notepad");
        assert!(s.ensure("notepad", g1).is_ok());

        let g2 = s.begin("notepad");
        assert_ne!(g1, g2);
        assert!(matches!(
            s.ensure("notepad", g1),
            Err(CuaError {
                code: ErrorCode::ElementStale,
                ..
            })
        ));
        assert!(s.ensure("notepad", g2).is_ok());
    }

    #[test]
    fn unknown_app_reports_window_changed() {
        let s = Snapshots::new();
        assert!(matches!(
            s.ensure("ghost", 1),
            Err(CuaError {
                code: ErrorCode::WindowChanged,
                ..
            })
        ));
    }

    #[test]
    fn generations_are_per_app() {
        let mut s = Snapshots::new();
        let a = s.begin("a");
        let _b = s.begin("b");
        // b 的读取不该让 a 作废
        assert!(s.ensure("a", a).is_ok());
    }
}
