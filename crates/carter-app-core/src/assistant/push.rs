//! 主动推送：助理按画像自己找资讯，把高度匹配的推给老板。
//!
//! ## 为什么不派工单
//!
//! 工单是「活儿」：有验收标准、占并发名额、进桌台、进简报、可能要人拍板。资讯一样都
//! 不占。拿工单装推送，桌台会被资讯淹没，简报也被冲淡 —— 那正好是这个产品最不该有的
//! 样子。推送只是一条**消息**：进助理对话，老板可以接着追问，上下文自然连得上。
//!
//! ## 什么时候推
//!
//! 默认关。打开后按 `every_minutes` 跑一轮「选题」：助理在一个专用会话里，带着画像
//! （长期记忆里的偏好）、兴趣主题和最近推过的标题去检索，只有**高度匹配**的才调
//! `assistant_push` 落地。没有值得推的就什么都不发 —— 宁可这一轮空跑，也不要为了
//! 「有输出」凑一条。
//!
//! ## 落在哪
//!
//! * `State::pushes`：结构化记录，去重、回看、限流都靠它；
//! * 助理对话（`chat::record`，带 [`PUSH_MARK`]）：老板读到的就是这一条，追问接在后面；
//! * 工作流（`feed::FeedKind::Push`）：工作台上看得到「推过什么」。
//!
//! 三处都是**同一条** PushItem 渲染出来的，不各写一份文案。

use serde::{Deserialize, Serialize};

use super::State;
use crate::protocol::now_ms;

/// 推送写进助理对话时的标记。界面靠它画成推送卡片，模型靠它认出「这是我自己推的」。
pub const PUSH_MARK: &str = "【推送】";

/// 选题会话的 id。与助理对话、值守分开：它的历史里全是检索过程，不该混进老板的对话。
pub const SESSION_ID: &str = "assistant-push";

/// 选题会话的标题（侧栏里可见，老板回候选、追问「凭什么推这条」都在这里）。
pub const SESSION_TITLE: &str = "资讯选题";

/// 留几条推送记录。再多也不会被老板翻到，只会占状态文件。
pub const MAX_PUSHES: usize = 120;

/// 选题轮带给模型的「最近推过什么」条数 —— 去重用的上下文，不必太多。
const RECENT_FOR_DEDUPE: usize = 20;

/// 主动推送的设置。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PushSettings {
    /// 总开关。默认关：会主动打扰人的功能，不该默认打开。
    pub enabled: bool,
    /// 多久找一次（分钟）。默认 6 小时。
    pub every_minutes: u64,
    /// 一天最多推几条。超过就不再跑选题轮 —— 宁可少推，也别把对话刷成信息流。
    pub daily_max: u32,
    /// 老板自己写的兴趣主题。空 = 只按画像判断。
    pub topics: Vec<String>,
}

impl Default for PushSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            every_minutes: 6 * 60,
            daily_max: 3,
            topics: Vec::new(),
        }
    }
}

/// 一条资讯的来源。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushLink {
    pub title: String,
    pub url: String,
}

/// 推给老板的一条资讯。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PushItem {
    pub id: String,
    pub at: u64,
    /// 归到哪个主题（「AI 编程工具」「你盯的那家公司」）。
    pub topic: String,
    /// 吸引眼球但不夸张的一行标题。
    pub title: String,
    /// 两三句话的摘要：是什么、为什么值得现在知道。
    pub summary: String,
    /// 为什么推给**你**：对上的是哪条偏好或哪件事。
    pub why: String,
    /// 原始来源。老板要核对时点得进去。
    #[serde(default)]
    pub links: Vec<PushLink>,
}

impl PushItem {
    /// 写进助理对话的那段话。四段都在正文里，界面即使不认结构化卡片也读得懂。
    pub fn text(&self) -> String {
        let mut s = format!("{PUSH_MARK}{}\n\n", self.title.trim());
        s.push_str(self.summary.trim());
        s.push('\n');
        if !self.why.trim().is_empty() {
            s.push_str(&format!("\n为什么推给你：{}\n", self.why.trim()));
        }
        if !self.links.is_empty() {
            s.push_str("\n来源：\n");
            for l in &self.links {
                if l.title.trim().is_empty() {
                    s.push_str(&format!("- {}\n", l.url.trim()));
                } else {
                    s.push_str(&format!("- {} {}\n", l.title.trim(), l.url.trim()));
                }
            }
        }
        s.trim_end().to_string()
    }
}

/// 选题会话的开会参数。与值守同形：固定 id、固定标题、家目录。
pub fn options(model: Option<String>) -> crate::session::SessionOptions {
    crate::session::SessionOptions {
        cwd: std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_dir())
            .unwrap_or_else(std::env::temp_dir),
        model,
        resume_latest: false,
        resume_id: Some(SESSION_ID.into()),
        new_id: Some(SESSION_ID.into()),
        title: Some(SESSION_TITLE.into()),
    }
}

/// 这条会话是不是选题会话。
pub fn is_session(id: &str) -> bool {
    id == SESSION_ID
}

/// 本机时区当天 0 点（epoch 毫秒）。时区算不出来时退回「24 小时前」。
fn day_start(now: u64) -> u64 {
    use chrono::{Local, TimeZone};
    let fallback = now.saturating_sub(86_400_000);
    let Some(local) = i64::try_from(now)
        .ok()
        .and_then(|ms| Local.timestamp_millis_opt(ms).single())
    else {
        return fallback;
    };
    let Some(midnight) = local.date_naive().and_hms_opt(0, 0, 0) else {
        return fallback;
    };
    midnight
        .and_local_timezone(Local)
        .single()
        .and_then(|at| u64::try_from(at.timestamp_millis()).ok())
        .unwrap_or(fallback)
}

/// 今天已经推了几条。
pub fn pushed_today(state: &State, now: u64) -> usize {
    let since = day_start(now);
    state.pushes.iter().filter(|p| p.at >= since).count()
}

/// 现在该不该跑一轮选题。
pub fn due(state: &State, now: u64) -> bool {
    let c = &state.settings.push;
    if !c.enabled || state.settings.paused {
        return false;
    }
    if c.daily_max > 0 && pushed_today(state, now) as u32 >= c.daily_max {
        return false;
    }
    now.saturating_sub(state.last_push_at) >= c.every_minutes.min(1) * 60_000
}

/// 选题轮发给模型的正文：我是谁、你该找什么、最近推过什么、怎么交付。
///
/// 这里刻意不写「一定要找到一条」：凑数的推送比不推更糟 —— 老板会因此关掉这个功能。
pub fn digest(state: &State, now: u64) -> String {
    let mut s = String::from("【选题】找一条值得推给老板的资讯。\n");

    // 画像：长期记忆里的偏好与约定。这是「了解他」的全部来源，不另存一份。
    let profile = super::memory::inject(&state.memories, None, super::memory::Surface::Chat);
    if profile.trim().is_empty() {
        s.push_str("\n## 你目前对他的了解\n\n（还没有积累。先按他写下的兴趣主题找。）\n");
    } else {
        s.push_str("\n## 你目前对他的了解\n\n");
        s.push_str(profile.trim());
        s.push('\n');
    }

    let topics: Vec<&str> = state
        .settings
        .push
        .topics
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect();
    if !topics.is_empty() {
        s.push_str("\n## 他写下的兴趣主题\n\n");
        for t in &topics {
            s.push_str(&format!("- {t}\n"));
        }
    }

    if !state.pushes.is_empty() {
        s.push_str("\n## 最近推过的（别重复，也别换个说法再推一遍）\n\n");
        for p in state.pushes.iter().take(RECENT_FOR_DEDUPE) {
            s.push_str(&format!(
                "- [{}] {}（{}）\n",
                p.topic,
                p.title,
                often(p.at, now)
            ));
        }
    }

    s.push_str(&format!(
        "\n## 要求\n\n\
         今天是 {}。去找**最近几天**的资讯 —— 用你手上的工具（bash / 网页 / 已装的技能与\n\
         MCP）都行，尽量给出来源链接。\n\n\
         ## 先把候选交给老板，别自己推\n\n\
         找到之后，先列 **2–3 条候选**（最多 3 条），**不要**在这一轮调用 `assistant_push`。\n\
         每条写清：\n\
         - 标题；\n\
         - 两三句话：是什么、为什么值得他现在知道；\n\
         - 为什么推给他：对上的是哪条偏好、哪件他在意的事；\n\
         - 来源：标题 + 链接。\n\n\
         列完问一句：「要推哪一条？」老板回复之后，再用 `assistant_push` 推他选中的那一条。\n\
         如果上一轮已经问过、老板还没回，不要重复问，直接回一句「等你选」。\n\n\
         如果一条都不值得推，直接回「这轮没有值得推的」，不要为了凑数推一条泛泛的行业新闻。\n",
        today(now)
    ));
    s
}

fn today(now: u64) -> String {
    use chrono::{Local, TimeZone};
    Local
        .timestamp_millis_opt(i64::try_from(now).unwrap_or_default())
        .single()
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| "（日期未知）".to_string())
}

/// 「3 小时前」。给模型看的相对时间比绝对时间戳好判断。
fn often(at: u64, now: u64) -> String {
    let mins = now.saturating_sub(at) / 60_000;
    if mins < 60 {
        format!("{mins} 分钟前")
    } else if mins < 60 * 24 {
        format!("{} 小时前", mins / 60)
    } else {
        format!("{} 天前", mins / (60 * 24))
    }
}

impl State {
    /// 记一条推送（新的在前）。返回它的 id。
    pub fn remember_push(&mut self, p: PushItem) -> String {
        let id = p.id.clone();
        self.last_push_at = p.at;
        self.pushes.insert(0, p);
        self.pushes.truncate(MAX_PUSHES);
        id
    }

    /// 这个标题最近推过吗？选题轮自己也会看一眼，这里再挡一次 ——
    /// 模型偶尔会忽略提示词里那份清单。
    pub fn pushed_recently(&self, title: &str, now: u64, within_ms: u64) -> bool {
        let t = title.trim();
        if t.is_empty() {
            return false;
        }
        self.pushes.iter().any(|p| {
            now.saturating_sub(p.at) < within_ms && (p.title.trim() == t || p.title.contains(t))
        })
    }
}

/// 新建一条推送。编号在这里生，调用方只管内容。
pub fn new_item(
    topic: impl Into<String>,
    title: impl Into<String>,
    summary: impl Into<String>,
    why: impl Into<String>,
    links: Vec<PushLink>,
) -> PushItem {
    let now = now_ms();
    PushItem {
        id: super::new_id("push", now),
        at: now,
        topic: topic.into().trim().to_string(),
        title: title.into().trim().to_string(),
        summary: summary.into().trim().to_string(),
        why: why.into().trim().to_string(),
        links,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> State {
        let mut s = State::default();
        s.ensure_defaults();
        s
    }

    #[test]
    fn push_is_off_until_you_turn_it_on() {
        let mut s = state();
        s.settings.push.every_minutes = 1;
        assert!(!due(&s, now_ms()), "默认必须是关的");
        s.settings.push.enabled = true;
        assert!(due(&s, now_ms()));
    }

    #[test]
    fn the_daily_cap_stops_it_even_when_the_interval_is_due() {
        let mut s = state();
        s.settings.push.enabled = true;
        s.settings.push.every_minutes = 1;
        s.settings.push.daily_max = 2;
        let now = now_ms();
        for i in 0..2 {
            s.remember_push(new_item("t", format!("第 {i} 条"), "s", "w", vec![]));
        }
        assert_eq!(pushed_today(&s, now), 2);
        assert!(!due(&s, now), "今天的额度用完了");
    }

    #[test]
    fn pausing_the_assistant_pauses_pushes() {
        let mut s = state();
        s.settings.push.enabled = true;
        s.settings.push.every_minutes = 1;
        s.settings.paused = true;
        assert!(!due(&s, now_ms()));
    }

    #[test]
    fn a_pushed_title_is_not_pushed_twice() {
        let mut s = state();
        let now = now_ms();
        s.remember_push(new_item("AI", "Claude 5.5 发布", "s", "w", vec![]));
        assert!(s.pushed_recently("Claude 5.5 发布", now, 86_400_000));
        assert!(!s.pushed_recently("别的消息", now, 86_400_000));
    }

    #[test]
    fn the_digest_carries_the_profile_topics_and_recent_pushes() {
        let mut s = state();
        s.settings.push.topics = vec!["AI 编程工具".into()];
        s.remember_push(new_item("AI", "上次推的那条", "s", "w", vec![]));
        let text = digest(&s, now_ms());
        assert!(text.contains("AI 编程工具"), "{text}");
        assert!(text.contains("上次推的那条"), "{text}");
        assert!(text.contains("assistant_push"), "要告诉它用哪个工具落地");
        assert!(text.contains("没有值得推的"), "要允许它空跑");
    }

    #[test]
    fn a_push_reads_as_a_message_with_sources() {
        let p = new_item(
            "AI",
            "标题",
            "摘要",
            "因为你在做桌面客户端",
            vec![PushLink {
                title: "原文".into(),
                url: "https://example.com/x".into(),
            }],
        );
        let text = p.text();
        assert!(text.starts_with(PUSH_MARK));
        assert!(text.contains("为什么推给你：因为你在做桌面客户端"));
        assert!(text.contains("https://example.com/x"));
    }

    #[test]
    fn pushes_are_capped() {
        let mut s = state();
        for i in 0..MAX_PUSHES + 10 {
            s.remember_push(new_item("t", format!("{i}"), "s", "w", vec![]));
        }
        assert_eq!(s.pushes.len(), MAX_PUSHES);
    }
}
