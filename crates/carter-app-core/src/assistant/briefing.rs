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
/// **只看这段时间真动过的工单**，而且**同一张工单最多出现一次** —— 按它在这段时间
/// 里的最终状态归到一段里。之前按事件类型分段（做完 / 拍板 / 新派出 / 留意），同一件
/// 事会在三四段里各出现一次，简报一半篇幅是重复的同一句话。
///
/// 只讲三种事：要你拍板、做完了、需要留意。派单是过程，老板不需要知道；「替你拍板」
/// 也不单独成段 —— 单独列出来只是把工单标题再念一遍，它跟着结果说一句就够。
pub fn compose(state: &State, items: &[FeedItem]) -> Option<String> {
    use std::collections::HashSet;

    // 这段时间里出现过的工作条目。工单状态只用来取标题与结论，是否算数看它有没有条目。
    let touched: HashSet<&str> = items.iter().filter_map(|x| x.ticket.as_deref()).collect();
    let alerts: Vec<&FeedItem> = items.iter().filter(|x| x.kind == FeedKind::Alert).collect();
    // 这段时间替老板拍过板的工单：结论后面补一句，说明这个结果没经过他点头。
    let decided: HashSet<&str> = items
        .iter()
        .filter(|x| x.kind == FeedKind::Directive)
        .filter_map(|x| x.ticket.as_deref())
        .collect();
    // 请示只认这段时间新开、现在还开着的那几条。
    let open: Vec<&super::escalation::Escalation> = items
        .iter()
        .filter(|x| x.kind == FeedKind::Escalation)
        .filter_map(|x| x.escalation.as_deref())
        .filter_map(|id| state.escalations.iter().find(|e| e.id == id && e.is_open()))
        .collect();
    let finished: Vec<&super::Ticket> = state
        .tickets
        .iter()
        .filter(|t| {
            matches!(
                t.status,
                TicketStatus::Ready | TicketStatus::Done | TicketStatus::Dropped
            )
        })
        .filter(|t| !t.ignored && touched.contains(t.id.as_str()))
        .collect();
    let stuck: Vec<&super::Ticket> = state
        .tickets
        .iter()
        .filter(|t| {
            matches!(
                t.status,
                TicketStatus::Blocked | TicketStatus::Failed | TicketStatus::Unreported
            )
        })
        .filter(|t| touched.contains(t.id.as_str()))
        .collect();
    let running = state.tickets.iter().filter(|t| t.status.running()).count();

    if open.is_empty() && finished.is_empty() && stuck.is_empty() && alerts.is_empty() {
        return None;
    }

    // 一张单已经讲过一面，就别在后面的段里再讲一遍。
    let mut said: HashSet<&str> = HashSet::new();
    let mut s = format!("{BRIEFING_MARK}这段时间的工作\n");

    if !open.is_empty() {
        s.push_str(&format!("\n**要你拍板（{}）**\n", open.len()));
        for e in open.iter().take(3) {
            let t = e
                .ticket
                .as_deref()
                .and_then(|id| state.tickets.iter().find(|t| t.id == id));
            // 有工单就用「这件事为什么会存在」，没有就用它自己的标签。
            let head = t
                .and_then(|t| t.cause_short(50))
                .unwrap_or_else(|| e.ticket_label.clone());
            s.push_str(&format!("- {head}：{}\n", first_line(&e.brief.proposal)));
            if let Some(t) = t {
                said.insert(t.id.as_str());
            }
        }
    }

    if !finished.is_empty() {
        s.push_str(&format!("\n**做完了（{}）**\n", finished.len()));
        for t in finished.iter().take(5) {
            if !said.insert(t.id.as_str()) {
                continue;
            }
            let head = t
                .cause_short(60)
                .unwrap_or_else(|| format!("「{}」", t.title));
            let tail = match t.summary.as_deref().map(first_line) {
                Some(r) if !r.is_empty() => r,
                _ => t.status.label().to_string(),
            };
            let who = if decided.contains(t.id.as_str()) {
                "（替你定的）"
            } else {
                ""
            };
            s.push_str(&format!("- {head} → {tail}{who}\n"));
        }
    }

    if !stuck.is_empty() || !alerts.is_empty() {
        s.push_str("\n**需要留意**\n");
        for t in stuck.iter().take(3) {
            if !said.insert(t.id.as_str()) {
                continue;
            }
            let head = t
                .cause_short(50)
                .unwrap_or_else(|| format!("「{}」", t.title));
            s.push_str(&format!("- {head} —— {}\n", t.status.label()));
        }
        // 同一件事反复告警（比如一张工单连续几次碰到同一条授权限制）只算一条，
        // 否则「需要留意」里全是重复的同一句话。已经讲过的工单不再重复。
        let mut rows: Vec<(&str, usize)> = Vec::new();
        for x in &alerts {
            if x.ticket.as_deref().is_some_and(|id| said.contains(id)) {
                continue;
            }
            match rows.iter_mut().find(|(t, _)| *t == x.title.as_str()) {
                Some(row) => row.1 += 1,
                None => rows.push((x.title.as_str(), 1)),
            }
        }
        for (title, n) in rows.into_iter().take(3) {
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
        // 结论行带「为什么会做这件事」：老板没盯工单，只看标题接不上。
        assert!(
            text.contains("13:18，张三在群里说登录挂了 → 改好了，测试通过"),
            "{text}"
        );
        // 派单是过程，不进简报。
        assert!(!text.contains("派出"), "{text}");
        assert!(text.contains("现在没有工单在跑"));
    }

    /// 同一张工单这段时间既有派单、又有拍板、最后还做完了：只讲一次。
    /// 之前按事件类型分段，同一句话会在一份简报里出现三四遍。
    #[test]
    fn one_ticket_is_told_once() {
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
            t.summary = Some("改好了".into());
            t.why = "张三说登录挂了".into();
        }
        let items: Vec<FeedItem> = [
            FeedKind::Dispatch,
            FeedKind::Directive,
            FeedKind::Report,
            FeedKind::Close,
        ]
        .into_iter()
        .map(|k| FeedItem::new(k, FeedActor::Secretary, "同一件事").ticket(&id, "#1 修登录"))
        .collect();
        let text = compose(&s, &items).unwrap();
        assert_eq!(text.matches("张三说登录挂了").count(), 1, "{text}");
    }

    /// 简报里不许出现决策元数据：规则名、置信度、「Jev 判为接单」。
    /// 老板要知道的是「谁出了什么事」，不是「哪条规则被命中了几成把握」。
    #[test]
    fn the_briefing_reads_like_a_report_not_a_log() {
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
            t.summary = Some("改好了".into());
            // 老工单上可能还留着这种起因；新写法不再产生它。
            t.why = "13:18，张三在群里说登录挂了".into();
            t.rule = "重点消息跟进".into();
        }
        let items = vec![
            FeedItem::new(FeedKind::Dispatch, FeedActor::Secretary, "派单 · 修登录")
                .ticket(&id, "#1 修登录"),
        ];
        let text = compose(&s, &items).unwrap();
        assert!(!text.contains("Jev"), "{text}");
        assert!(!text.contains("置信度"), "{text}");
        assert!(!text.contains("重点消息跟进"), "{text}");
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
