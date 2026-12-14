//! 个人日记：按天一份，只追加。
//!
//! ## 为什么先有日记，再有记忆
//!
//! 原来的做法是在「用户说出口的那一刻」就判断这句话值不值得记 —— 那时只看得到眼前
//! 一句，不知道同类的事今天已经出现过三次，也不知道明天会不会被推翻。于是记忆变成
//! 一份长长的账单：每一条都很小，合起来却读不出一天里到底发生了什么。
//!
//! 这一层把两件事拆开：
//!
//! * **采集**只负责如实记下今天说过什么、定了什么、做完或没做完什么；
//! * **判断**推迟到整理时，那时才看得到一整天的上下文，也才谈得上合并、取舍。
//!
//! 日记本身**不进系统提示、不进检索**。它只是原料：一旦图省事拿它当记忆用，它就会
//! 变成新的垃圾堆。这条约束比格式本身更重要。
//!
//! ## 按天，不按会话
//!
//! 个人只有一个人，按天一份最密：同一天里主对话、助理对话、工单里说过的话能放在
//! 一起看。文件按本地时区命名（`2026-12-14.md`），跨天时自然分成两份。
//!
//! ## 错过时机怎么办
//!
//! 日记不是「关掉应用时写」—— 应用可能被直接杀掉。每一轮有意义的对话先以一条
//! **待整理记录**落到 `pending.jsonl`（纯追加，不调模型，几乎没有成本）；真正写成
//! 日记的时机是「这一天结束之后」：下次启动时补写，或者应用一直开着时下一天的第一轮
//! 触发补写。记录先落盘，所以中间怎么关都不丢。
//!
//! ## 宁缺毋滥
//!
//! 一天里只有寒暄、空转、问一句答一句，就不写文件。整理模型给不出任何一行时，
//! 这一天作废，不建空壳。

pub mod distill;
pub mod pending;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;

pub use distill::{catch_up, flush_due};
pub use pending::Record;

/// 日记目录：`~/.carter-app/diary/`。
pub fn dir() -> PathBuf {
    crate::paths::app_home().join("diary")
}

/// 待整理记录的落点。它和日记放在一起，备份 / 清空时是一件事。
pub fn pending_path() -> PathBuf {
    dir().join("pending.jsonl")
}

/// 某一天的日记文件。
pub fn day_path(day: &str) -> PathBuf {
    dir().join(format!("{day}.md"))
}

/// 本地时区的日期（`2026-12-14`）。
pub fn day_of(ms: u64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(ms as i64)
        .single()
        .map(|t| t.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

/// 本地时区的一天里的时刻（`14:30`）。
pub fn time_of(ms: u64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(ms as i64)
        .single()
        .map(|t| t.format("%H:%M").to_string())
        .unwrap_or_default()
}

/// 会话的工作目录在日记里怎么称呼：取最后一段。名字取不出来就不带。
pub fn project_label(cwd: &Path) -> String {
    cwd.file_name()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_default()
}

/// 读取一天的日记。界面与调试用；注入路径不读它。
pub fn read_day(day: &str) -> Option<String> {
    std::fs::read_to_string(day_path(day)).ok()
}

/// 列出已经有日记的日期，新的在前。
pub fn days() -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(dir()) else {
        return Vec::new();
    };
    let mut out: Vec<String> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let day = name.strip_suffix(".md")?.to_string();
            // 只认 `YYYY-MM-DD.md`，别的文件（pending.jsonl、备份）不算。
            (day.len() == 10 && day.as_bytes()[4] == b'-' && day.as_bytes()[7] == b'-')
                .then_some(day)
        })
        .collect();
    out.sort();
    out.reverse();
    out
}

/// 日记列表里的一行。只带概览，正文按需再读（`read_day`）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DiaryDay {
    pub day: String,
    /// 这一天的日记有多少字。
    pub chars: usize,
    /// 事实行数（`- ` 开头的行）。
    pub lines: usize,
    /// 第一行事实，列表上让人一眼看出那天干了什么。
    pub preview: String,
}

/// 还没整理成日记的原料有多少。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct PendingView {
    pub records: usize,
    /// 这些记录覆盖了哪几天（旧的在前）。
    pub days: Vec<String>,
}

/// 日记列表，新的在前。
pub fn list() -> Vec<DiaryDay> {
    days()
        .into_iter()
        .filter_map(|day| {
            let text = read_day(&day)?;
            let lines = text.lines().filter(|l| l.starts_with("- ")).count();
            let preview = text
                .lines()
                .find(|l| l.starts_with("- "))
                .map(|l| l.trim_start_matches("- ").to_string())
                .unwrap_or_default();
            Some(DiaryDay {
                day,
                chars: text.chars().count(),
                lines,
                preview,
            })
        })
        .collect()
}

/// 待整理原料的概览。
pub fn pending_view() -> PendingView {
    let records = pending::load(&dir());
    let mut days: Vec<String> = records.iter().map(|r| r.day.clone()).collect();
    days.retain(|d| !d.is_empty());
    days.sort();
    days.dedup();
    PendingView {
        records: records.len(),
        days,
    }
}

/// 手动整理：把还没写进日记的原料压成日记。返回写了几行。
///
/// `day` 给了就只整理那一天；没给就把所有待整理的都整理掉，**包括今天**。
/// 自动补写只在「这一天过去之后」发生（见 [`catch_up`]）；手动触发是用户主动
/// 要现在看到，所以今天也整理。
pub async fn write_now(
    shell: &Arc<crate::shell::AppShell>,
    day: Option<String>,
) -> Result<usize, String> {
    let (provider, model) = distill::helper(shell)?;
    let dir = dir();
    if let Some(day) = day {
        return distill::flush_day(&dir, &*provider, &model, &day).await;
    }
    let today = day_of(crate::protocol::now_ms());
    let mut days = pending::due_days(&dir, &today);
    if pending::load(&dir).iter().any(|r| r.day == today) {
        days.push(today);
    }
    days.dedup();
    let mut total = 0;
    for d in days {
        total += distill::flush_day(&dir, &*provider, &model, &d).await?;
    }
    Ok(total)
}

#[cfg(test)]
mod tests;
