//! 秘书的工作流：一条按时间排的消息瀑布，记下秘书做的每一件事。
//!
//! ## 为什么要有它
//!
//! 用户是老板，秘书替他派活、跟进、拍板。老板不该在和秘书的对话里看到「派了一张单」
//! 「工单回了一句」「验证没过」这些过程 —— 那是秘书的工作，不是老板的。但老板随时
//! 想看秘书在干什么时，必须有地方看，而且看得到全貌。
//!
//! 所以两条线分开：
//!
//! * **老板 ↔ 秘书对话**（`CHAT_SESSION_ID`）：只有请示、周期简报、以及两人说的话。
//! * **秘书工作流**（本模块）：秘书接活、派单、指令、替你拍板、向你请示、工单汇报、
//!   验证、收尾……每一件都是一条。工作台页面就是它的瀑布式展示。
//!
//! ## 它与台账的关系
//!
//! 台账（`ledger.rs`）是审计：结构化、给机器复盘，关注「谁授权了什么」。工作流是
//! 给人读的：每条一句标题、一段正文、关联到哪张工单。两者分开写，各自轮转，
//! 互相不作为对方的事实源。

use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::protocol::now_ms;

/// 工作流里的一条是什么事。界面按它选图标、颜色、能不能点开。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedKind {
    /// 老板交代了一件事（秘书接下来要做什么）。
    Brief,
    /// 观察源来了事件，秘书判断了一次（接 / 不接 / 送进工单）。
    Intake,
    /// 秘书派出一张工单。
    Dispatch,
    /// 工单向秘书汇报（做完、卡住、要判断、等回复……）。
    Report,
    /// 工单给秘书写信（中途的情况说明）。
    Letter,
    /// 验证：核对 ready 的证据。
    Verify,
    /// 秘书给工单下了指令（替老板拍板 / 让它返工 / 换个做法）。
    Directive,
    /// 秘书本来会这样定，但在观察模式下只记建议。
    Proposal,
    /// 秘书拿不准，向老板请示。
    Escalation,
    /// 老板答复了请示（秘书把批示转达给工单）。
    Answer,
    /// 秘书收尾一张工单（完成 / 无需处理 / 叫停）。
    Close,
    /// 工单执行了对外动作（推送、发消息……）。
    Action,
    /// 异常：工单停滞、预算用尽、未授权动作、值守判断不了……
    Alert,
    /// 秘书给老板发了一次简报。
    Briefing,
    /// 秘书主动推给老板的一条资讯（见 [`super::push`]）。
    Push,
}

/// 这条是谁做的。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedActor {
    /// 老板（用户）。
    Boss,
    /// 秘书（助理）。
    Secretary,
    /// 某张工单（执行者）。
    Worker,
    /// 系统（验证、预算、过期……）。
    System,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeedItem {
    pub id: String,
    pub at: u64,
    pub kind: FeedKind,
    pub actor: FeedActor,
    /// 一句话标题：「派单 · 修登录」「替你拍板 · #3 用方案 A」。
    pub title: String,
    /// 正文：可以多行。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    /// 关联的工单 id。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket: Option<String>,
    /// 工单编号与标题的快照（`#3 修登录`），工单被清理后仍看得懂。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ticket_label: String,
    /// 关联的请示 id。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escalation: Option<String>,
    /// 状态色：`ok` / `warn` / `error` / 空。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tone: String,
}

impl FeedItem {
    pub fn new(kind: FeedKind, actor: FeedActor, title: impl Into<String>) -> Self {
        Self {
            id: new_id(),
            at: now_ms(),
            kind,
            actor,
            title: title.into(),
            body: String::new(),
            ticket: None,
            ticket_label: String::new(),
            escalation: None,
            tone: String::new(),
        }
    }

    pub fn body(mut self, b: impl Into<String>) -> Self {
        self.body = b.into();
        self
    }

    pub fn ticket(mut self, id: impl Into<String>, label: impl Into<String>) -> Self {
        self.ticket = Some(id.into());
        self.ticket_label = label.into();
        self
    }

    pub fn escalation(mut self, id: impl Into<String>) -> Self {
        self.escalation = Some(id.into());
        self
    }

    pub fn tone(mut self, t: &str) -> Self {
        self.tone = t.to_string();
        self
    }
}

fn new_id() -> String {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("fd_{}_{}", now_ms(), n)
}

/// 单个文件超过这个大小就轮转。
pub const MAX_BYTES: u64 = 4 * 1024 * 1024;
const KEEP: usize = 2;

/// 工作流文件。追加写，读的时候取最近若干条。
pub struct Feed {
    path: PathBuf,
    write: Mutex<()>,
}

impl Feed {
    pub fn open(path: PathBuf) -> Arc<Self> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        Arc::new(Self {
            path,
            write: Mutex::new(()),
        })
    }

    pub fn push(&self, item: &FeedItem) {
        let _guard = self.write.lock().unwrap();
        let size = std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        if size >= MAX_BYTES {
            for i in (1..KEEP).rev() {
                let _ = std::fs::rename(
                    self.path.with_extension(format!("jsonl.{i}")),
                    self.path.with_extension(format!("jsonl.{}", i + 1)),
                );
            }
            let _ = std::fs::rename(&self.path, self.path.with_extension("jsonl.1"));
        }
        let Ok(line) = serde_json::to_string(item) else {
            return;
        };
        let res = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .and_then(|mut f| writeln!(f, "{line}"));
        if let Err(e) = res {
            tracing::warn!(path = %self.path.display(), error = %e, "工作流：写入失败");
        }
    }

    /// 最近 `limit` 条，新的在后。`before` 给了就只取那之前的（往上翻页）。
    pub fn tail(&self, limit: usize, before: Option<u64>) -> Vec<FeedItem> {
        let mut out = read(&self.path);
        for i in 1..=KEEP {
            if out.len() >= limit * 2 {
                break;
            }
            let mut older = read(&self.path.with_extension(format!("jsonl.{i}")));
            older.extend(out);
            out = older;
        }
        if let Some(b) = before {
            out.retain(|x| x.at < b);
        }
        let start = out.len().saturating_sub(limit);
        out.split_off(start)
    }

    /// 某张工单的全部条目（新的在后）。
    pub fn for_ticket(&self, ticket: &str, limit: usize) -> Vec<FeedItem> {
        let mut v: Vec<FeedItem> = self
            .tail(2000, None)
            .into_iter()
            .filter(|x| x.ticket.as_deref() == Some(ticket))
            .collect();
        let start = v.len().saturating_sub(limit);
        v.split_off(start)
    }

    /// `since` 之后的条目（简报用）。
    pub fn since(&self, since: u64) -> Vec<FeedItem> {
        self.tail(2000, None)
            .into_iter()
            .filter(|x| x.at > since)
            .collect()
    }
}

fn read(path: &Path) -> Vec<FeedItem> {
    let Ok(f) = File::open(path) else {
        return Vec::new();
    };
    BufReader::new(f)
        .lines()
        .map_while(Result::ok)
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str(&l).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "carter-feed-{tag}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("feed.jsonl")
    }

    #[test]
    fn items_round_trip_in_order_and_filter_by_ticket() {
        let f = Feed::open(tmp("order"));
        f.push(
            &FeedItem::new(FeedKind::Dispatch, FeedActor::Secretary, "派单 · a")
                .ticket("t1", "#1 a"),
        );
        f.push(&FeedItem::new(FeedKind::Report, FeedActor::Worker, "汇报").ticket("t1", "#1 a"));
        f.push(
            &FeedItem::new(FeedKind::Dispatch, FeedActor::Secretary, "派单 · b")
                .ticket("t2", "#2 b"),
        );
        let all = f.tail(10, None);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].title, "派单 · a");
        assert_eq!(f.for_ticket("t1", 10).len(), 2);
    }

    #[test]
    fn paging_returns_older_items() {
        let f = Feed::open(tmp("page"));
        for i in 0..5u64 {
            let mut it = FeedItem::new(FeedKind::Intake, FeedActor::Secretary, format!("{i}"));
            it.at = 100 + i;
            f.push(&it);
        }
        let older = f.tail(2, Some(103));
        assert_eq!(
            older.iter().map(|x| x.at).collect::<Vec<_>>(),
            vec![101, 102]
        );
        assert_eq!(f.since(102).len(), 2);
    }
}
