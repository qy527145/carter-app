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
use crate::protocol::now_ms;

/// 简报写进对话时的标记。界面靠它画成简报卡片，模型靠它认出「这是秘书自己记的」。
pub const BRIEFING_MARK: &str = "【简报】";

/// 老版本写进历史的简报标记。界面与模型都还要认得它。
pub const LEGACY_BRIEFING_MARK: &str = "【秘书简报】";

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
///
/// **只看这段时间真动过的工单。** 到了点、但这段时间一张工单都没动（没有派出、
/// 没有收尾、没有替你拍板、没有异常、也没有新请示），就整段不发 —— 简报讲的是
/// 「这段时间发生了什么」，不是「现在系统里有什么」。之前按全量状态拼，一张很久
/// 以前做完、一直没划掉的工单会让它每次都发同一段话。
pub fn compose(state: &State, items: &[FeedItem]) -> Option<String> {
    // 这段时间里出现过的工作条目。工单状态只用来取标题与结论，是否算数看它有没有条目。
    let touched: std::collections::HashSet<&str> =
        items.iter().filter_map(|x| x.ticket.as_deref()).collect();
    let done: Vec<&FeedItem> = items.iter().filter(|x| x.kind == FeedKind::Close).collect();
    let decided: Vec<&FeedItem> = items
        .iter()
        .filter(|x| x.kind == FeedKind::Directive)
        .collect();
    let dispatched: Vec<&FeedItem> = items
        .iter()
        .filter(|x| x.kind == FeedKind::Dispatch)
        .collect();
    let alerts: Vec<&FeedItem> = items.iter().filter(|x| x.kind == FeedKind::Alert).collect();
    // 请示也只认这段时间新开的那几条。
    let open: Vec<_> = items
        .iter()
        .filter(|x| x.kind == FeedKind::Escalation)
        .filter_map(|x| {
            let id = x.escalation.as_deref()?;
            state.escalations.iter().find(|e| e.id == id && e.is_open())
        })
        .collect();
    let ready: Vec<_> = state
        .tickets
        .iter()
        .filter(|t| t.status == TicketStatus::Ready && !t.ignored)
        .filter(|t| touched.contains(t.id.as_str()))
        .collect();
    let stuck: Vec<_> = state
        .tickets
        .iter()
        .filter(|t| matches!(t.status, TicketStatus::Blocked | TicketStatus::Failed))
        .filter(|t| touched.contains(t.id.as_str()))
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
            let cause = e
                .ticket
                .as_deref()
                .and_then(|id| state.tickets.iter().find(|t| t.id == id))
                .and_then(|t| t.cause_short(50));
            match cause {
                Some(c) => s.push_str(&format!(
                    "- {}（起因：{c}）：{}\n",
                    e.ticket_label,
                    e.brief.proposal.trim()
                )),
                None => s.push_str(&format!(
                    "- {}：{}\n",
                    e.ticket_label,
                    e.brief.proposal.trim()
                )),
            }
        }
    }
    if !ready.is_empty() {
        s.push_str(&format!("\n**做完了，结果可看（{}）**\n", ready.len()));
        for t in ready.iter().take(8) {
            let result = t.summary.as_deref().map(first_line).unwrap_or_default();
            match (t.cause_short(60), result.is_empty()) {
                (Some(c), false) => s.push_str(&format!("- {c} → 「{}」：{result}\n", t.title)),
                (Some(c), true) => s.push_str(&format!("- {c} → 「{}」做完了\n", t.title)),
                (None, false) => s.push_str(&format!("- 「{}」：{result}\n", t.title)),
                (None, true) => s.push_str(&format!("- 「{}」做完了\n", t.title)),
            }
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
            // 派单条目只带标题；能对上工单就把「为什么会有这件事」补上 ——
            // 「派单 · #106 盘点…」本身不说明老板为什么突然要盘这个。
            let cause = x
                .ticket
                .as_deref()
                .and_then(|id| state.tickets.iter().find(|t| t.id == id))
                .and_then(|t| t.cause_short(60));
            let what = x
                .ticket_label
                .split_once(' ')
                .map(|(_, title)| title)
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| x.title.trim_start_matches("派单 · "));
            match cause {
                Some(c) => s.push_str(&format!("- {c} → 派出「{what}」，在办。\n")),
                None => s.push_str(&format!("- 派出「{what}」，在办。\n")),
            }
        }
    }
    if !stuck.is_empty() || !alerts.is_empty() {
        s.push_str("\n**需要留意**\n");
        for t in stuck.iter().take(5) {
            let cause = t.cause_short(50);
            match cause {
                Some(c) => s.push_str(&format!("- {c} → 「{}」{}了\n", t.title, t.status.label())),
                None => s.push_str(&format!("- 「{}」{}\n", t.title, t.status.label())),
            }
        }
        // 同一件事反复告警（比如一张工单连续几次碰到同一条授权限制）只算一条，
        // 否则「需要留意」里全是重复的同一句话。
        let mut rows: Vec<(&str, usize)> = Vec::new();
        for x in &alerts {
            match rows.iter_mut().find(|(t, _)| *t == x.title.as_str()) {
                Some(row) => row.1 += 1,
                None => rows.push((x.title.as_str(), 1)),
            }
        }
        for (title, n) in rows.into_iter().take(5) {
            if n > 1 {
                s.push_str(&format!("- {title}（×{n}）\n"));
            } else {
                s.push_str(&format!("- {title}\n"));
            }
        }
    }
    if running > 0 {
        s.push_str(&format!("\n现在还有 {running} 张工单在跑。"));
    } else {
        s.push_str("\n现在没有工单在跑。");
    }
    if let Some(stats) = stats_line(state, now_ms()) {
        s.push('\n');
        s.push_str(&stats);
        s.push('\n');
    }
    Some(s)
}

/// 最近 7 天的账：派了几张、完成几张、花了多少。
///
/// 简报本身只讲「这段时间发生了什么」，用户看不到总量 —— 而「卡特这一周到底替
/// 我干了多少事」是隔一阵最想知道的一句话。放在简报末尾，不单独开一页。
///
/// 口径：按工单**创建时间**落在一周内算；花费取这些工单执行会话的累计成本。
/// 被清理掉的老工单不计 —— 那已经超出一周了。
pub(super) fn stats_line(state: &State, now: u64) -> Option<String> {
    const WEEK_MS: u64 = 7 * 86_400_000;
    let since = now.saturating_sub(WEEK_MS);
    let recent: Vec<&crate::assistant::Ticket> = state
        .tickets
        .iter()
        .filter(|t| t.created_at >= since)
        .collect();
    if recent.is_empty() {
        return None;
    }
    let finished = recent
        .iter()
        .filter(|t| matches!(t.status, TicketStatus::Done | TicketStatus::Dropped))
        .count();
    let blocked = recent
        .iter()
        .filter(|t| matches!(t.status, TicketStatus::Blocked | TicketStatus::Failed))
        .count();
    let cost: f64 = recent
        .iter()
        .filter_map(|t| t.session_id.as_deref())
        .map(|sid| crate::usage::load(sid).cost)
        .sum();
    let mut line = format!("本周（7 天）：派单 {} 张，完成 {finished} 张", recent.len());
    if blocked > 0 {
        line.push_str(&format!("，受阻或失败 {blocked} 张"));
    }
    if cost > 0.0 {
        line.push_str(&format!("，花费 ${cost:.2}"));
    }
    line.push('。');
    Some(line)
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
    fn the_briefing_ends_with_a_weekly_tally() {
        let mut s = State::default();
        s.ensure_defaults();
        let a = s.open_ticket(&crate::assistant::tests::source(), "r", "a", "a", vec![]);
        s.ticket_mut(&a).unwrap().created_at = 1_000;
        s.ticket_mut(&a).unwrap().status = TicketStatus::Done;
        let line = stats_line(&s, 2_000).expect("一周内有工单");
        assert!(line.contains("派单 1 张"), "{line}");
        assert!(line.contains("完成 1 张"), "{line}");

        // 一周之前创建的工单不计入本周。
        s.ticket_mut(&a).unwrap().created_at = 0;
        assert!(stats_line(&s, 7 * 86_400_000 + 1).is_none());
    }

    #[test]
    fn nothing_to_say_means_no_briefing() {
        let mut s = State::default();
        s.ensure_defaults();
        assert!(compose(&s, &[]).is_none());
    }

    /// 到了点、但这段时间没有任何工单动静：不发。哪怕系统里还挂着一张老早做完、
    /// 一直没划掉的工单 —— 简报讲这段时间发生了什么，不是复述状态。
    #[test]
    fn no_ticket_activity_means_no_briefing() {
        let mut s = State::default();
        s.ensure_defaults();
        let id = s.open_ticket(
            &crate::assistant::tests::source(),
            "r",
            "修登录",
            "x",
            vec![],
        );
        s.ticket_mut(&id).unwrap().status = TicketStatus::Ready;
        assert!(compose(&s, &[]).is_none());

        // 这段时间只来了新事件、什么都没派、没做完：也不发。
        let items = vec![FeedItem::new(
            FeedKind::Intake,
            FeedActor::Secretary,
            "看一眼 · 没有可接的",
        )];
        assert!(compose(&s, &items).is_none());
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
            t.why = "13:18，张三在群里说登录挂了".into();
        }
        let items = vec![
            FeedItem::new(FeedKind::Dispatch, FeedActor::Secretary, "派单 · 修登录")
                .ticket(&id, "#1 修登录"),
            FeedItem::new(
                FeedKind::Directive,
                FeedActor::Secretary,
                "替你拍板 · #1 用方案 A",
            )
            .ticket(&id, "#1 修登录"),
        ];
        let text = compose(&s, &items).unwrap();
        assert!(text.starts_with(BRIEFING_MARK));
        assert!(text.contains("做完了"));
        // 每条都带「为什么会做这件事」：老板没盯工单，只看标题接不上。
        assert!(
            text.contains("13:18，张三在群里说登录挂了 → 「修登录」：改好了，测试通过"),
            "{text}"
        );
        assert!(
            text.contains("13:18，张三在群里说登录挂了 → 派出「修登录」，在办。"),
            "{text}"
        );
        assert!(text.contains("替你拍板"));
        assert!(text.contains("现在没有工单在跑"));
    }

    /// 同一件事反复告警只列一条，带上次数。否则「需要留意」里全是同一句话。
    #[test]
    fn repeated_alerts_are_collapsed() {
        let items: Vec<FeedItem> = (0..4)
            .map(|_| {
                FeedItem::new(
                    FeedKind::Alert,
                    FeedActor::Worker,
                    "未授权动作 · #7 排查同步异常（对外发消息）",
                )
            })
            .collect();
        let mut s = State::default();
        s.ensure_defaults();
        let text = compose(&s, &items).unwrap();
        assert_eq!(text.matches("未授权动作").count(), 1, "{text}");
        assert!(text.contains("（×4）"), "{text}");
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
