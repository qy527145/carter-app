//! 简报：秘书定期把这段时间的工作汇总给老板。
//!
//! 老板不看过程，只看结果。简报从工作流里取这段时间的条目，按「替你做了什么 /
//! 正在做 / 卡住的 / 等你拍板的」分组成一段话，记进老板 ↔ 秘书对话。
//!
//! ## 为什么不让模型写
//!
//! 简报是定时发的，没人在场；它的内容全部来自结构化的工作流。确定性地拼出来，
//! 数字不会错，也不会因为模型调不通而断更。老板想要更细的解释，在对话里问秘书即可 ——
//! 秘书的系统提示里同样带着最近的工作流。
//!
//! ## 什么时候发
//!
//! 到了间隔、且这段时间里**有值得说的事**（有新完成、新卡住或新请示）才发。
//! 什么都没发生就不打扰。

use serde::{Deserialize, Serialize};

use super::feed::{FeedItem, FeedKind};
use super::{State, TicketStatus};

/// 简报写进对话时的标记。界面靠它画成简报卡片，模型靠它认出「这是秘书自己记的」。
pub const BRIEFING_MARK: &str = "【秘书简报】";

/// 简报的设置。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BriefingSettings {
    /// 多久发一次（分钟）。0 = 不定期发，只在老板问时说。
    pub every_minutes: u64,
}

impl Default for BriefingSettings {
    fn default() -> Self {
        Self {
            every_minutes: 4 * 60,
        }
    }
}

/// 现在该不该发。
pub fn due(state: &State, now: u64) -> bool {
    let every = state.settings.briefing.every_minutes;
    if every == 0 {
        return false;
    }
    now.saturating_sub(state.last_briefing_at) >= every * 60_000
}

/// 拼一段简报。`None` = 这段时间没有值得说的事。
pub fn compose(state: &State, items: &[FeedItem]) -> Option<String> {
    let done: Vec<&FeedItem> = items
        .iter()
        .filter(|x| x.kind == FeedKind::Close || (x.kind == FeedKind::Verify && x.tone == "ok"))
        .collect();
    let decided: Vec<&FeedItem> = items
        .iter()
        .filter(|x| x.kind == FeedKind::Directive)
        .collect();
    let dispatched: Vec<&FeedItem> = items
        .iter()
        .filter(|x| x.kind == FeedKind::Dispatch)
        .collect();
    let alerts: Vec<&FeedItem> = items.iter().filter(|x| x.kind == FeedKind::Alert).collect();
    let open: Vec<_> = state.escalations.iter().filter(|e| e.is_open()).collect();
    let stuck: Vec<_> = state
        .tickets
        .iter()
        .filter(|t| matches!(t.status, TicketStatus::Blocked | TicketStatus::Failed))
        .collect();
    let ready: Vec<_> = state
        .tickets
        .iter()
        .filter(|t| t.status == TicketStatus::Ready && !t.ignored)
        .collect();
    let running = state.tickets.iter().filter(|t| t.status.running()).count();

    if done.is_empty()
        && decided.is_empty()
        && dispatched.is_empty()
        && alerts.is_empty()
        && open.is_empty()
        && ready.is_empty()
    {
        return None;
    }

    let mut s = format!("{BRIEFING_MARK}这段时间的工作\n");
    if !open.is_empty() {
        s.push_str(&format!("\n**等你拍板（{}）**\n", open.len()));
        for e in open.iter().take(5) {
            s.push_str(&format!(
                "- {}：{}\n",
                e.ticket_label,
                e.brief.proposal.trim()
            ));
        }
    }
    if !ready.is_empty() {
        s.push_str(&format!("\n**做完了，结果可看（{}）**\n", ready.len()));
        for t in ready.iter().take(8) {
            s.push_str(&format!(
                "- {}{}\n",
                t.label(),
                t.summary
                    .as_deref()
                    .map(|x| format!("：{}", first_line(x)))
                    .unwrap_or_default()
            ));
        }
    }
    if !decided.is_empty() {
        s.push_str(&format!("\n**替你拍板（{}）**\n", decided.len()));
        for x in decided.iter().take(6) {
            s.push_str(&format!("- {}\n", x.title));
        }
    }
    if !dispatched.is_empty() {
        s.push_str(&format!("\n**新派出（{}）**\n", dispatched.len()));
        for x in dispatched.iter().take(6) {
            s.push_str(&format!("- {}\n", x.title));
        }
    }
    if !stuck.is_empty() || !alerts.is_empty() {
        s.push_str("\n**需要留意**\n");
        for t in stuck.iter().take(5) {
            s.push_str(&format!("- {}（{}）\n", t.label(), t.status.label()));
        }
        for x in alerts.iter().take(5) {
            s.push_str(&format!("- {}\n", x.title));
        }
    }
    s.push_str(&format!("\n现在还有 {running} 张工单在跑。"));
    Some(s)
}

fn first_line(s: &str) -> String {
    let l = s.trim().lines().next().unwrap_or("").trim();
    if l.chars().count() > 80 {
        let mut o: String = l.chars().take(80).collect();
        o.push('…');
        o
    } else {
        l.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::feed::FeedActor;

    #[test]
    fn nothing_to_say_means_no_briefing() {
        let mut s = State::default();
        s.ensure_defaults();
        assert!(compose(&s, &[]).is_none());
    }

    #[test]
    fn a_briefing_groups_the_work() {
        let mut s = State::default();
        s.ensure_defaults();
        let id = s.open_ticket(
            &crate::assistant::tests::source(),
            "r",
            "修登录",
            "x",
            vec![],
        );
        {
            let t = s.ticket_mut(&id).unwrap();
            t.status = TicketStatus::Ready;
            t.summary = Some("改好了，测试通过".into());
        }
        let items = vec![
            FeedItem::new(FeedKind::Dispatch, FeedActor::Secretary, "派单 · 修登录"),
            FeedItem::new(
                FeedKind::Directive,
                FeedActor::Secretary,
                "替你拍板 · #1 用方案 A",
            ),
        ];
        let text = compose(&s, &items).unwrap();
        assert!(text.starts_with(BRIEFING_MARK));
        assert!(text.contains("做完了"));
        assert!(text.contains("#1 修登录：改好了"));
        assert!(text.contains("替你拍板"));
        assert!(text.contains("新派出"));
    }

    #[test]
    fn the_interval_gates_sending() {
        let mut s = State::default();
        s.settings.briefing.every_minutes = 60;
        s.last_briefing_at = 0;
        assert!(due(&s, 60 * 60_000));
        s.last_briefing_at = 30 * 60_000;
        assert!(!due(&s, 60 * 60_000));
        s.settings.briefing.every_minutes = 0;
        assert!(!due(&s, u64::MAX));
    }
}
