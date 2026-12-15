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
//! 默认关。打开后按 `every_minutes` 跑一轮「选题」：助理在一个专用会话里，带着档案
//! （画像 / 偏好 / 纠正 / 手头的事）、近期工单和最近推过的标题去检索，**这一轮自己
//! 决定**推不推 —— 只有能对上具体一条的才调 `assistant_push` 落地。没有值得推的就
//! 什么都不发 —— 宁可这一轮空跑，也不要为了「有输出」凑一条。
//!
//! ## 为什么不先问老板挑
//!
//! 早先的做法是「先列 2–3 条候选，等老板选」。但这一轮是后台按点跑的，老板不在场：
//! 列完候选只能得到一句「等你选」，下一轮又因为「已经问过」回同一句话 —— 资讯永远
//! 推不出来，还把选题会话刷成一片「等你选」。所以现在**一次做完**：够格就推，不够
//! 就不推。老板读到的是结果，不是问卷；不想看这类，直接在对话里回一句就行。
//!
//! ## 主题从哪来
//!
//! **不用订阅**。默认整份判断都来自档案（见 `crate::memory`）与近期工单；设置里的
//! `topics` 只是可选的补充，空着完全按档案走。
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

/// 选题轮里列出「他手上正在做的事」的工单条数。太多会把提示词撑满，也会让模型
/// 抓不住重点；六条足够看出他最近在忙什么。
const MAX_WORKING: usize = 6;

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

/// 总开关与暂停。这两样任何时候都不该被「点一下」绕过 —— 关着就是关着。
pub fn enabled(state: &State) -> bool {
    state.settings.push.enabled && !state.settings.paused
}

/// 今天还有没有额度。
pub fn has_quota(state: &State, now: u64) -> bool {
    let c = &state.settings.push;
    c.daily_max == 0 || (pushed_today(state, now) as u32) < c.daily_max
}

/// 现在该不该跑一轮选题。
///
/// 间隔按 `every_minutes` 算 —— 这里曾经写成 `.min(1)`，把任何设置都压成 60 秒，
/// 于是打开推送之后每过一分钟就检索一轮，选题会话里刷出一串「等你选」。
pub fn due(state: &State, now: u64) -> bool {
    if !enabled(state) || !has_quota(state, now) {
        return false;
    }
    let period = state.settings.push.every_minutes.max(1) * 60_000;
    now.saturating_sub(state.last_push_at) >= period
}

/// 老板刚在界面上点了「找一条」：跳过**间隔**，但不跳过总开关与每日上限。
pub fn forced_due(state: &State, now: u64) -> bool {
    enabled(state) && has_quota(state, now)
}

/// 选题轮发给模型的正文：他是谁、手上在做什么、推过什么、怎么交付。
///
/// 这份提示词是**后台**在跑：老板不在这一轮里。所以它不列候选、不问「要推哪一条」——
/// 早先那样写的时候，每一轮都只能得到一句「等你选」，一条资讯也推不出来（见模块头）。
/// 这里也不写「一定要找到一条」：凑数的推送比不推更糟 —— 老板会因此关掉这个功能。
pub fn digest(state: &State, now: u64) -> String {
    let mut s = String::from("【选题】自己找，找到一条值得的才推。\n");

    // 画像：日记整理出来的档案（画像 / 偏好 / 纠正 / 手头的事）。这是「了解他」的
    // 主要来源，不另存一份；设置里的额外关注只是补充。
    let profile = super::memory::inject(&state.memories, None, super::memory::Surface::Chat);
    if profile.trim().is_empty() {
        s.push_str(
            "\n## 你目前对他的了解\n\n\
             （档案还没有积累。只能按下面「他手上正在做的事」判断；判断不了就这一轮不推，\
             也不要问他。）\n",
        );
    } else {
        s.push_str("\n## 你目前对他的了解\n\n");
        s.push_str(profile.trim());
        s.push('\n');
    }

    // 手上的事：未结束的工单就是「这几天他在忙什么」最直接的线索。
    let working = working_on(state);
    if !working.is_empty() {
        s.push_str("\n## 他手上正在做的事（来自近期工单）\n\n");
        for w in &working {
            s.push_str(w);
            s.push('\n');
        }
    }

    // 额外关注：可选的补充，不是订阅。空着完全按上面的档案判断。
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
        s.push_str("\n## 他额外写下的关注（可选补充，权重高于你的推断）\n\n");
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
        "\n## 什么算「值得推」\n\n\
         - 能对上上面**某一条具体的内容**：他在推进的方向、正在踩的坑、盯着的工具 / 产品 / 公司。\n\
         只沾一点边的不算。\n\
         - 最近几天内发生的：新版本、新发布、规则或价格变了、一篇真有信息量的分析。\n\
         - 他多半还没看到。泛泛的行业综述、标题党、旧闻重发、你已经推过的，都不算。\n\
         - 一次只推一条。没有够格的，这一轮就什么都不推 —— 凑数比不推更伤。\n\n\
         ## 怎么交付\n\n\
         - 找到一条够格的，**直接调用 `assistant_push`** 推给他。一轮最多一条。\n\
         - `why` 必须写出对上了哪条具体内容（档案里的哪一句、工单里的哪一件）。写不出就别推。\n\
         - **不要**先列候选，**不要**问「要推哪一条」，也**不要**回「等你选」—— 这是后台在跑，\n\
         老板不在这一轮里。历史里如果有这种回复，忽略它。\n\
         - 没有值得推的，直接回一句「这轮没有值得推的」，不要调用 `assistant_push`。\n\n\
         今天是 {}。用你手上的工具（bash / 网页 / 已装的技能与 MCP）检索，尽量给出来源链接。\n",
        today(now)
    ));
    s
}

/// 他手上正在做的事：未结束的工单，按最近动过排序。给模型一个「这几天他在忙什么」的抓手。
///
/// 只取标题、项目与状态 —— 工单正文里可能有账号、链接之类的现场细节，找资讯用不上。
fn working_on(state: &State) -> Vec<String> {
    let mut items: Vec<&super::Ticket> = state
        .tickets
        .iter()
        .filter(|t| !t.status.ended() && !t.title.trim().is_empty())
        .collect();
    items.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
    items
        .into_iter()
        .take(MAX_WORKING)
        .map(|t| {
            let project = std::path::Path::new(&t.cwd)
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .filter(|s| !s.is_empty());
            match project {
                Some(p) => format!("- [{p}] {}（{}）", t.title.trim(), t.status.label()),
                None => format!("- {}（{}）", t.title.trim(), t.status.label()),
            }
        })
        .collect()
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
    fn the_interval_comes_from_the_setting_not_one_minute() {
        let mut s = state();
        s.settings.push.enabled = true;
        s.settings.push.every_minutes = 360;
        let now = now_ms();
        s.last_push_at = now.saturating_sub(60_000);
        assert!(!due(&s, now), "一分钟前刚跑过，不该再来一轮");
        s.last_push_at = now.saturating_sub(361 * 60_000);
        assert!(due(&s, now), "过了设置里的间隔就该跑");
    }

    #[test]
    fn clicking_find_one_skips_the_interval_but_not_the_switch() {
        let mut s = state();
        s.settings.push.every_minutes = 360;
        let now = now_ms();
        s.last_push_at = now;
        assert!(!forced_due(&s, now), "关着就是关着，点一下也不该打开");
        s.settings.push.enabled = true;
        assert!(forced_due(&s, now), "点「找一条」不该被间隔挡住");
        s.settings.push.daily_max = 1;
        s.remember_push(new_item("t", "已经推过一条", "s", "w", vec![]));
        assert!(!forced_due(&s, now), "每日上限仍然有效");
    }

    #[test]
    fn the_digest_never_asks_the_boss_to_pick() {
        let s = state();
        let text = digest(&s, now_ms());
        // 「等你选」只允许出现在「不要这么说」那句里；不能再有「先问老板」的流程。
        assert!(
            !text.contains("如果上一轮已经问过"),
            "后台轮不该等老板回复：{text}"
        );
        assert!(!text.contains("要推哪一条？"), "后台轮不该让老板挑：{text}");
        assert!(
            text.contains("直接调用 `assistant_push`"),
            "要明确说这一轮自己推：{text}"
        );
        assert!(text.contains("不要**回「等你选」"), "{text}");
    }

    #[test]
    fn the_digest_lists_what_he_is_working_on() {
        let mut s = state();
        s.open(
            "规则",
            "src",
            "观察源",
            "/Users/me/code/dev/carter-app",
            "修主干 CI",
            "看日志修掉",
            vec![],
        );
        let text = digest(&s, now_ms());
        assert!(text.contains("修主干 CI"), "{text}");
        assert!(text.contains("carter-app"), "项目名要带上：{text}");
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
