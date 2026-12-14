//! 助理对话：一条固定 id 的真实会话，用户在里面用话配置观察源与规则，助理也在里面汇报。
//!
//! 原型的 Main Session 是一条人也能打开的会话（面板顶栏有入口），但日常对话发生在飞书
//! 线程、GitHub 评论里，助理回到原线程。桌面应用没有那些线程，这条对话同时充当 Main
//! Session 和它们的替身，所以它得像线程一样**一直在**：
//!
//! - 应用启动就开着（[`ensure`]），不等用户点进来。汇报随时能送进去，不会因为「对话
//!   没开」就只剩一条转瞬即逝的系统通知。
//! - 界面切走时不关它，切回来复用同一个任务（[`open`]）。关掉重开会打断正在说的话。
//!
//! 配置工具、工单工具与当前状态段在 `session/turn.rs` / `tools/mod.rs` 里按 `CHAT_SESSION_ID` 挂上。

use std::path::PathBuf;
use std::sync::Arc;

use crate::protocol::{AppEvent, Command};
use crate::session::{SessionOptions, StartedSession, start_session};
use crate::shell::AppShell;
use crate::timeline::ReportTag;

use super::{
    CHAT_SESSION_ID, DETAILS_MARK, Decision, REPORT_MARK, Ticket, TicketStatus, escalation,
};

/// 打开或续接助理对话的参数。盘上有就续接，没有就用固定 id 新建。
pub fn options(model: Option<String>) -> SessionOptions {
    // 第一次开会话（盘上还没有）才用到 `cwd`；续接时以会话文件里记的为准。
    // 家目录会被侧栏当成一个「项目」自动展开，所以这里能躲就躲（见 [`resume_cwd`]）。
    let cwd = home();
    SessionOptions {
        cwd,
        model,
        resume_latest: false,
        resume_id: Some(CHAT_SESSION_ID.into()),
        new_id: Some(CHAT_SESSION_ID.into()),
        title: None,
    }
}

/// 家目录（会话的兜底目录）。
fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(std::env::temp_dir)
}

/// 助理对话上次在哪里干活：最近一张工单的执行目录，那个目录还在就用它。
///
/// 助理对话本身不碰项目文件，它只是**派工单时**顺手定一个起点（见
/// `assistant_ticket.rs` 的 `cwd` 参数）。固定在 `~` 的话，侧栏里家目录永远被
/// 自动展开 —— 而用户真正在看的是工单所在的项目。跟着最近一张工单走，展开的就是
/// 那个项目；一张工单都没有（全新安装）时才回家目录。
///
/// 用 shell 里那份现成的状态，不另开一个 store：另开一份读的是同一个文件，但会
/// 多一次全量解析。
pub fn resume_cwd(shell: &crate::shell::AppShell) -> Option<PathBuf> {
    shell.assistant.read(|s| {
        s.tickets
            .iter()
            .rev()
            .map(|t| PathBuf::from(&t.cwd))
            .find(|p| p.is_dir())
    })
}

/// 确保助理对话在后台跑着。已经在跑（或正在收尾）就什么都不做。
pub fn ensure(shell: &Arc<AppShell>) -> Result<(), String> {
    if shell.session(CHAT_SESSION_ID).is_some() || shell.is_closing(CHAT_SESSION_ID) {
        return Ok(());
    }
    start_with(shell, None)
}

/// 与 [`ensure`] 同一条路，只是能指定模型（界面上第一次打开时带的那个）。
fn start_with(shell: &Arc<AppShell>, model: Option<String>) -> Result<(), String> {
    // 没显式指定就用「助理对话」的场景模型（没配则交给会话入口用主模型）。
    let model = model.or_else(|| {
        crate::scene_models::standalone_ref(shell, crate::scene_models::Scene::AssistantChat)
    });
    let mut opts = options(model);
    // 新起一条（盘上没有）时的工作目录跟着最近的工单走，见 [`resume_cwd`]。
    if let Some(dir) = resume_cwd(shell) {
        opts.cwd = dir;
    }
    start_session(shell.clone(), opts)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 界面要显示助理对话：在跑就接上那一个，不在就开一个。
///
/// 接上时历史取自句柄上的快照（每轮开始与结束时刷新）—— 不能关掉重开去读盘，
/// 那会打断它正在说的话、丢掉排着队的汇报。
pub fn open(shell: &Arc<AppShell>, model: Option<String>) -> Result<StartedSession, String> {
    if let Some(started) = crate::session::attach_session(shell, CHAT_SESSION_ID) {
        return Ok(started);
    }
    start_with(shell, model)?;
    Ok(
        crate::session::attach_session(shell, CHAT_SESSION_ID)
            .expect("刚起来的会话必须在 shell 里"),
    )
}

/// 这一轮是不是汇报推起来的（最后一条用户输入带汇报标记）。
///
/// 汇报里有外部事件的文字。原型的规矩是配置「never on observed content」，提示词拦不
/// 住的事不能只靠提示词，所以这一轮只给一个只读工具（见 `session/turn.rs::turn_tools`）。
pub fn is_report_turn(messages: &[llm_adapt_core::WireMessage]) -> bool {
    messages
        .iter()
        .rev()
        .find(|m| crate::view::is_turn_start(m))
        .is_some_and(|m| {
            m.content.iter().any(|b| match b {
                llm_adapt_core::Block::Text { text, .. } => text.starts_with(REPORT_MARK),
                _ => false,
            })
        })
}

/// 一张工单要人处理时，推进对话的那段话。
///
/// 先交代起因：老板没盯着这张工单，直接读「要你拍板」的那句话，他接不上
/// 「我什么时候让它干这个了」。
pub fn report_text(t: &Ticket) -> String {
    let body = t
        .question
        .clone()
        .or_else(|| t.summary.clone())
        .unwrap_or_default();
    let mut s = format!("{REPORT_MARK}{} · {}\n", t.status.label(), t.label());
    if let Some(cause) = t.cause() {
        s.push_str(&format!("起因：{cause}\n\n"));
    }
    s.push_str(body.trim());
    if !t.options.is_empty() {
        s.push_str("\n候选：");
        s.push_str(&t.options.join(" / "));
    }
    s
}

/// 用户直接（面板、汇报卡片上）结束了一张工单 —— 记进助理对话的那段话。
pub fn closed_text(label: &str) -> String {
    format!("{REPORT_MARK}已结束 · {label}\n用户看过了，结束了这张工单，不用再跟进。")
}

/// 用户直接（面板、汇报卡片上）回答了一张工单 —— 记进助理对话的那段话。
pub fn answered_text(label: &str, text: &str) -> String {
    format!("{REPORT_MARK}已答复 · {label}\n用户直接回复了这张工单（已送进去，不用再转达）：{text}")
}

/// 助理对话里每张工单**最近一条汇报**在第几轮（工单 id → 轮次）—— 面板卡片上的
/// 「跳到这条汇报」据此跳过去。
///
/// 只看记录时挂上的归属（`timeline` 里的 [`ReportTag`]），不看正文。等着用户回答的那
/// 条优先；一张工单只有事后记的几笔（已答复、来信……）时退回最近的那一笔。
pub fn report_turns(times: &[crate::timeline::TurnTime]) -> std::collections::HashMap<String, u32> {
    let mut ask = std::collections::HashMap::new();
    let mut any = std::collections::HashMap::new();
    // `times` 按轮次升序，后写的覆盖先写的 = 留下最近的。
    for t in times {
        let Some(r) = &t.report else { continue };
        any.insert(r.ticket_id.clone(), t.turn);
        if r.ask {
            ask.insert(r.ticket_id.clone(), t.turn);
        }
    }
    any.extend(ask);
    any
}

/// 用户在助理对话里对这张工单做了一件事（回了一句、划掉了汇报）—— 记进对话的那段话。
///
/// 不结束工单（面板上还在），只是让助理知道「这条我处理过了」，下次开口别再当成
/// 还等着它、也别再问一遍。
pub fn noted_text(what: &str, label: &str, detail: &str) -> String {
    format!("{REPORT_MARK}{what} · {label}\n{detail}")
}

/// 观察模式下「本来会接」的那件事，推进对话时的那段话：请用户拍板。
pub fn proposal_text(d: &Decision) -> String {
    let mut s = format!(
        "{REPORT_MARK}本来会接 · {}\n",
        d.title.as_deref().unwrap_or("未命名")
    );
    if let Some(rule) = &d.rule {
        s.push_str(&format!("依据规则「{rule}」，来源「{}」。", d.source_name));
    }
    if !d.reason.trim().is_empty() {
        s.push_str(&format!("{}\n", d.reason.trim()));
    }
    s.push_str(&format!("（提议编号 {}）", d.id));
    s
}

/// 往助理对话里记一条汇报。对话没在跑就先开起来；开不起来返回 false，
/// 调用方还有系统通知兜底。
///
/// 只记、不跑模型（`Command::Record`）：用户不在场时那一轮没人看，汇报却会把上下文
/// 越撑越大。用户下次开口时，模型连同这期间的汇报一起看到。
///
/// `report` 是这段话属于哪张工单 —— 调用方手里有工单就用 [`tag`] / [`ask_tag`] 填上。
/// 界面靠它（而不是正文里的任何字样）把卡片绑到工单、给出「打开工单对话」。
pub(crate) fn record(shell: &Arc<AppShell>, text: String, report: Option<ReportTag>) -> bool {
    if let Err(e) = ensure(shell) {
        tracing::warn!(error = %e, "助理：开不出助理对话，汇报只走系统通知");
        return false;
    }
    shell.send(CHAT_SESSION_ID, Command::Record { text, report })
}

/// 一张工单的汇报：进秘书工作流，**不进老板的对话**。
///
/// 老板只跟秘书打交道。工单的汇报是秘书的事；需要老板拍板的由秘书整理成请示
/// （[`push_escalation`]），做完的进简报。
pub fn push_report(shell: &Arc<AppShell>, t: &Ticket) -> bool {
    use super::feed::{FeedActor, FeedKind};
    super::runtime::feed(
        shell,
        super::runtime::ticket_feed(
            t,
            FeedKind::Report,
            FeedActor::Worker,
            format!("{} · {}", t.status.label(), t.label()),
        )
        .body(
            t.question
                .clone()
                .or_else(|| t.summary.clone())
                .unwrap_or_default(),
        ),
    );
    true
}

/// 秘书向老板请示：这是老板对话里**唯一**由系统写进去的「要你回答」的东西。
/// 同时在工作流里留一笔。
pub fn push_escalation(shell: &Arc<AppShell>, e: &escalation::Escalation) -> bool {
    use super::feed::{FeedActor, FeedItem, FeedKind};
    let mut item = FeedItem::new(
        FeedKind::Escalation,
        FeedActor::Secretary,
        format!("向你请示 · {}", e.ticket_label),
    )
    .body(format!(
        "{}\n\n建议：{}",
        e.brief.situation, e.brief.proposal
    ))
    .escalation(e.id.clone())
    .tone("warn");
    if let Some(t) = &e.ticket {
        item.ticket = Some(t.clone());
        item.ticket_label = e.ticket_label.clone();
    }
    super::runtime::feed(shell, item);
    let report = e
        .ticket
        .as_deref()
        .and_then(|tid| shell.assistant.read(|s| s.ticket(tid).map(ask_tag)));
    record(shell, escalation_text(e), report)
}

/// 请示写进对话的那段话。四段都在正文里，界面即使不认结构化卡片也读得懂。
pub fn escalation_text(e: &escalation::Escalation) -> String {
    format!(
        "{REPORT_MARK}{} · {}\n{}\n\n（请示 {}）",
        e.status.label(),
        e.ticket_label,
        e.text(),
        e.id
    )
}

/// 派出去一张工单：进秘书工作流。老板在工作台上看得到「派给谁做了」，
/// 对话里不刷屏 —— 秘书回复老板时自己会说一句「已经安排了」。
pub fn push_dispatch(shell: &Arc<AppShell>, t: &Ticket, by_person: bool) -> bool {
    use super::feed::{FeedActor, FeedKind};
    let why = if by_person {
        "按你交代的".to_string()
    } else if t.rule.is_empty() {
        String::new()
    } else {
        format!("依据规则「{}」", t.rule)
    };
    let mut body = format!("在 {} 里做。", t.cwd);
    if !why.is_empty() {
        body = format!("{why}，{body}");
    }
    if !t.acceptance.is_empty() {
        body.push_str(&format!("\n验收：{}", t.acceptance.join("；")));
    }
    body.push_str(&format!("\n\n{}", t.task.trim()));
    super::runtime::feed(
        shell,
        super::runtime::ticket_feed(
            t,
            FeedKind::Dispatch,
            FeedActor::Secretary,
            format!("派单 · {}", t.label()),
        )
        .body(body),
    );
    true
}

/// 「本来会接」的提议：这是请老板批准开工，所以进对话；工作流里也记一笔。
pub fn push_proposal(shell: &Arc<AppShell>, d: &Decision) -> bool {
    use super::feed::{FeedActor, FeedItem, FeedKind};
    super::runtime::feed(
        shell,
        FeedItem::new(
            FeedKind::Intake,
            FeedActor::Secretary,
            format!("本来会接 · {}", d.title.as_deref().unwrap_or("未命名")),
        )
        .body(d.reason.clone()),
    );
    record(shell, proposal_text(d), None)
}

/// 秘书的简报：进老板对话。
pub fn push_briefing(shell: &Arc<AppShell>, text: String) -> bool {
    use super::feed::{FeedActor, FeedItem, FeedKind};
    super::runtime::feed(
        shell,
        FeedItem::new(FeedKind::Briefing, FeedActor::Secretary, "给你发了一份简报").body(
            text.trim_start_matches(super::briefing::BRIEFING_MARK)
                .to_string(),
        ),
    );
    record(shell, text, None)
}

/// 主动推给老板的一条资讯。
///
/// 三条腿一起走：进**助理对话**（老板读到的是这一条，追问直接接在后面，上下文自然连贯）、
/// 进**工作流**（工作台上看得见推过什么）、发一条**系统通知**（他不在这个页面时也知道）。
/// 正文只由 [`super::push::PushItem::text`] 生成一份，不各写一遍。
pub fn push_item(shell: &Arc<AppShell>, p: &super::push::PushItem) -> bool {
    use super::feed::{FeedActor, FeedItem, FeedKind};
    let mut item = FeedItem::new(
        FeedKind::Push,
        FeedActor::Secretary,
        format!("推给你 · {}", p.title),
    )
    .body(p.summary.clone())
    .tone("blue");
    if let Some(first) = p.links.first() {
        item.body = format!("{}\n\n{}", p.summary.trim(), first.url.trim());
    }
    super::runtime::feed(shell, item);
    let name = shell
        .assistant
        .read(|s| s.settings.display_name().to_string());
    shell.emit(AppEvent::AssistantAlert {
        ticket_id: String::new(),
        title: format!("{name}推了一条 · {}", p.title),
        body: super::clip_text(&p.summary, 160),
    });
    record(shell, p.text(), None)
}

/// 事后记的一笔（已答复、已结束、已忽略、工单来信）的归属：绑工单，不给回答框。
pub fn tag(t: &Ticket) -> ReportTag {
    ReportTag {
        ticket_id: t.id.clone(),
        session_id: t.session_id.clone(),
        ask: false,
        dispatch: false,
        done: false,
    }
}

/// 要人处理的汇报的归属：绑工单，并且是一次提问。
pub fn ask_tag(t: &Ticket) -> ReportTag {
    ReportTag {
        ask: true,
        ..tag(t)
    }
}

/// 派单那一刻记的那条：绑工单，但既不是提问也不是「事后记的一笔」。
///
/// 助理对话是用户唯一的入口 —— 派出去干活的每一张工单，不管是谁派出去的（用户
/// 亲口交代的、观察源命中规则自动开的、批准了「本来会接」的），都得在这儿留一条
/// 看得见、点得过去的记录。否则用户得自己去面板里翻「进行中」才知道有活在做。
pub fn dispatch_tag(t: &Ticket) -> ReportTag {
    ReportTag {
        dispatch: true,
        ..tag(t)
    }
}

/// 一件事做完了的汇报的归属：绑工单，等界面把它画成「做完了」卡片。
fn completion_tag(t: &Ticket) -> ReportTag {
    ReportTag {
        done: true,
        ..tag(t)
    }
}

/// 一件事做完（或判定不用做），秘书**立刻**给老板的一条汇报。
///
/// 默认只给一段汇总：结果是什么、在哪看、验证过什么。全部过程收在 [`DETAILS_MARK`]
/// 之后 —— 界面上折成「看详情」，老板想查再展开；模型读得到全文，追问细节时不用
/// 重新翻工作台。
///
/// 这与定期简报不冲突，两者互补：这一条在事情办完的那个瞬间到，简报在整段时间
/// 结束时把几件事归拢起来说。简报只汇总这段时间真动过的工单，没有就不发。
pub fn push_completion(shell: &Arc<AppShell>, t: &Ticket) -> bool {
    use super::feed::{FeedActor, FeedKind};
    let dropped = t.status == TicketStatus::Dropped;
    let title = if dropped {
        format!("这件不用做 · {}", t.label())
    } else {
        format!("做完了 · {}", t.label())
    };
    let summary = t
        .summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(if dropped {
            "看过之后判断不需要处理。"
        } else {
            "做完了，没有留下说明。"
        });
    let text = completion_text(t);
    super::runtime::feed(
        shell,
        super::runtime::ticket_feed(t, FeedKind::Close, FeedActor::Secretary, title.clone())
            .body(summary.to_string())
            .tone(if dropped { "warn" } else { "ok" }),
    );
    record(shell, text, Some(completion_tag(t)))
}

/// 一条「做完了」汇报的全文：标题、起因、一段汇总、要老板做什么、`【详情】`。
///
/// 顺序是给老板定的：先告诉他「这件事为什么会存在」，再给结论。老板没在看工单，
/// 只剩一句结论时他根本接不上——「我什么时候让谁干了这事？」
fn completion_text(t: &Ticket) -> String {
    let dropped = t.status == TicketStatus::Dropped;
    let title = if dropped {
        format!("这件不用做 · {}", t.label())
    } else {
        format!("做完了 · {}", t.label())
    };
    let summary = t
        .summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(if dropped {
            "看过之后判断不需要处理。"
        } else {
            "做完了，没有留下说明。"
        });
    let mut s = format!("{REPORT_MARK}{title}\n");
    if let Some(cause) = t.cause() {
        s.push_str(&format!("起因：{cause}\n\n"));
    }
    s.push_str(summary);
    s.push_str(&format!("\n\n{}", boss_next(t)));
    s.push_str(&format!("\n\n{DETAILS_MARK}\n{}", completion_details(t)));
    s
}

/// 卡片最后那句「你要不要动手」。写给老板看，不是给模型的指令。
fn boss_next(t: &Ticket) -> &'static str {
    match t.status {
        TicketStatus::Dropped => "你要做什么：不用，这件事到此为止。",
        TicketStatus::Blocked | TicketStatus::Failed => {
            "你要做什么：这件事卡住了，等你给条件，或者换一种办法。"
        }
        _ => "你要做什么：不用，知道有这回事就行。",
    }
}

/// 汇报里 `【详情】` 之后的那段 Markdown：这张工单从交办到收尾的全貌。
fn completion_details(t: &Ticket) -> String {
    let mut d = String::new();
    if let Some(cause) = t.cause() {
        d.push_str(&format!("### 起因\n\n{cause}\n\n"));
    }
    if !t.events.is_empty() {
        d.push_str("### 当时的原始消息\n\n");
        for e in t.events.iter().take(5) {
            d.push_str(&format!("- `{}`\n", super::clip_text(e, 300)));
        }
        d.push('\n');
    }
    d.push_str(&format!(
        "### 交给了谁\n\n{} · 在 `{}` 里做，第 {} 次开工。\n",
        t.label(),
        t.cwd,
        t.runs.max(1)
    ));
    if !t.task.trim().is_empty() {
        d.push_str(&format!("\n### 要它做的\n\n{}\n", t.task.trim()));
    }
    if !t.acceptance.is_empty() {
        d.push_str("\n### 验收标准\n\n");
        for a in &t.acceptance {
            d.push_str(&format!("- {a}\n"));
        }
    }
    if let Some(s) = t
        .summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        d.push_str(&format!("\n### 它报的结果\n\n{s}\n"));
    }
    if let Some(ev) = &t.evidence {
        let mut rows: Vec<String> = Vec::new();
        for c in &ev.checks {
            let mark = if c.ok { "✅" } else { "❌" };
            let mut row = format!("- {mark} `{}`", c.cmd);
            let tail = c.tail.trim();
            let tail = tail.lines().last().unwrap_or("").trim();
            if !tail.is_empty() {
                row.push_str(&format!(" —— {}", super::clip_text(tail, 120)));
            }
            rows.push(row);
        }
        if !ev.changes.is_empty() {
            let files = ev
                .changes
                .iter()
                .take(20)
                .cloned()
                .collect::<Vec<_>>()
                .join("`、`");
            rows.push(format!("- 改了 {} 个文件：`{files}`", ev.changes.len()));
        }
        let note = ev.note.trim();
        if !note.is_empty() {
            rows.push(format!("- {note}"));
        }
        if !rows.is_empty() {
            d.push_str("\n### 核对过的证据\n\n");
            d.push_str(&rows.join("\n"));
            d.push('\n');
        }
    }
    d
}

/// 派单时记进助理对话的那段话。
///
/// **不写编号。** 编号是模型之间的地址（`send_message(to="#3")`、`assistant_ticket_act`
/// 都按它找），它出现在派单工具的结果里就够了 —— 那段是折叠的工具卡，只有模型看。
/// 用户看到的这一条是「派了件什么事、在哪儿做、什么时候回来」。
pub fn dispatch_text(t: &Ticket, by_person: bool) -> String {
    let who = if by_person {
        "按你说的".to_string()
    } else if t.rule.is_empty() {
        String::new()
    } else {
        format!("依据规则「{}」", t.rule)
    };
    let head = if who.is_empty() {
        format!("{REPORT_MARK}已派单 · {}\n", t.title)
    } else {
        format!("{REPORT_MARK}已派单 · {}（{who}）\n", t.title)
    };
    format!(
        "{head}在 {} 里做。做完、卡住、要拍板时会汇报回这条对话。",
        t.cwd
    )
}

/// 面板上的「开新一期」：之前的对话不再进上下文，只留纪要与记忆（见 `Command::NewEpisode`）。
/// 对话没在跑就先开起来 —— 盘上的本期历史照样要收进存档。
pub fn new_episode(shell: &Arc<AppShell>) -> Result<(), String> {
    ensure(shell)?;
    if shell.send(CHAT_SESSION_ID, Command::NewEpisode) {
        Ok(())
    } else {
        Err("助理对话没在运行".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use llm_adapt_core::WireMessage;

    #[test]
    fn the_chat_uses_a_fixed_id_for_both_new_and_resume() {
        let o = options(None);
        assert_eq!(o.resume_id.as_deref(), Some(CHAT_SESSION_ID));
        assert_eq!(o.new_id.as_deref(), Some(CHAT_SESSION_ID));
        assert!(o.cwd.is_dir());
    }

    #[test]
    fn a_report_carries_the_mark_and_prefers_the_question() {
        let mut s = super::super::State::default();
        let id = s.open_ticket(
            &super::super::tests::source(),
            "修 CI",
            "修主干 CI",
            "x",
            vec![],
        );
        let t = s.ticket_mut(&id).unwrap();
        t.summary = Some("改好了".into());
        t.question = Some("要推送吗？".into());
        let text = report_text(&t.clone());
        assert!(text.starts_with(REPORT_MARK));
        assert!(text.contains("要推送吗？"));
        assert!(!text.contains("改好了"));
    }

    /// 标题是写给模型看的（它靠编号用 `send_message(to="#N")` 指工单），候选放在末行，
    /// 界面画成按钮时去掉那行重复。界面**不**从标题里认工单 —— 那靠 [`ReportTag`]。
    #[test]
    fn report_titles_carry_the_ticket_number_and_options_go_last() {
        let mut s = super::super::State::default();
        let id = s.assign_ticket("/tmp", "修登录", "x");
        let t = s.ticket_mut(&id).unwrap();
        t.status = super::super::TicketStatus::NeedsUser;
        t.question = Some("用哪个方案？".into());
        t.options = vec!["A：改接口".into(), "B：加适配层".into()];
        let text = report_text(&t.clone());
        let first = text.lines().next().unwrap();
        assert_eq!(first, format!("{REPORT_MARK}等你拍板 · #1 修登录"));
        assert!(text.ends_with("\n候选：A：改接口 / B：加适配层"), "{text}");
        assert!(
            answered_text("#1 修登录", "用 A")
                .starts_with(&format!("{REPORT_MARK}已答复 · #1 修登录\n"))
        );
        assert!(
            closed_text("#1 修登录").starts_with(&format!("{REPORT_MARK}已结束 · #1 修登录\n"))
        );
    }

    /// 归属按工单本身填：提问带 `ask`，事后记的一笔不带；会话 id 取工单上记的那条。
    #[test]
    fn tags_come_from_the_ticket_itself() {
        let mut s = super::super::State::default();
        let id = s.assign_ticket("/tmp", "修登录", "x");
        let t = s.ticket_mut(&id).unwrap();
        t.session_id = Some("1-abcd-w".into());
        let t = t.clone();
        let ask = ask_tag(&t);
        assert_eq!(ask.ticket_id, id);
        assert_eq!(ask.session_id.as_deref(), Some("1-abcd-w"));
        assert!(ask.ask);
        assert!(!tag(&t).ask);
    }

    /// 划掉一条汇报的那句话：正文说清不是结束 —— 面板上那张工单还在。
    #[test]
    fn an_ignored_note_says_the_ticket_is_not_closed() {
        let text = noted_text("已忽略", "#3 修登录", "知道了，不用再催。");
        assert!(text.starts_with(&format!("{REPORT_MARK}已忽略 · #3 修登录\n")));
        assert!(text.contains("知道了，不用再催。"));
    }

    /// 派单那条：绑工单、能跳转，但**不给回答框**；正文里不出现编号。
    ///
    /// 编号是模型之间的地址（`send_message(to="#3")`），它出现在工具结果里就够了 ——
    /// 用户看到的是「派了件什么事、在哪儿做、什么时候回来」。
    #[test]
    fn a_dispatch_record_is_jumpable_but_not_answered_and_carries_no_number() {
        let mut s = super::super::State::default();
        let id = s.assign_ticket("/tmp", "修登录", "x");
        let t = s.ticket(&id).unwrap().clone();

        let tag = dispatch_tag(&t);
        assert_eq!(tag.ticket_id, id);
        assert!(tag.dispatch, "界面靠它换个图标");
        assert!(!tag.ask, "派单不是提问，不该长回答框");

        let text = dispatch_text(&t, true);
        assert!(
            text.starts_with(&format!("{REPORT_MARK}已派单 · 修登录")),
            "{text}"
        );
        assert!(text.contains("按你说的"), "{text}");
        assert!(!text.contains('#'), "给人看的这条不该带编号：{text}");
        assert!(!text.contains("send_message"), "{text}");

        // 观察源/规则派出去的那种：写明依据。
        let mut t2 = t.clone();
        t2.rule = "修 CI".into();
        let text = dispatch_text(&t2, false);
        assert!(text.contains("依据规则「修 CI」"), "{text}");
    }

    /// 跳转只认记录时挂的归属：正文里写什么编号都不算；提问优先于事后记的一笔。
    #[test]
    fn report_turns_follow_the_tags_not_the_text() {
        use crate::timeline::{ReportTag, TurnTime};
        let at = |turn, report| TurnTime {
            turn,
            started_at: 0,
            ended_at: None,
            report,
        };
        let tag = |id: &str, ask| {
            Some(ReportTag {
                ticket_id: id.into(),
                session_id: Some(format!("{id}-w")),
                ask,
                dispatch: false,
                done: false,
            })
        };
        let times = vec![
            at(0, None),
            at(1, tag("a", true)),
            at(2, tag("a", false)),
            at(3, tag("b", false)),
            at(4, tag("b", false)),
        ];
        let got = report_turns(&times);
        assert_eq!(got.get("a"), Some(&1), "提问优先于之后的「已答复」");
        assert_eq!(got.get("b"), Some(&4), "只有事后记的就落在最近那一笔");
        assert_eq!(got.len(), 2);
    }

    #[test]
    fn only_a_turn_started_by_a_report_counts_as_one() {
        let report = WireMessage::user_text(format!("{REPORT_MARK}待查看 · #1 修 CI\n改好了"));
        let person = WireMessage::user_text("开工");
        assert!(is_report_turn(&[person.clone(), report.clone()]));
        assert!(
            !is_report_turn(&[report, person]),
            "用户接着说话，工具就回来了"
        );
        assert!(!is_report_turn(&[]));
    }

    /// 做完了的汇报：一句汇总打头，过程收在「【详情】」之后 —— 界面默认只显示
    /// 前面，老板要查再展开。
    #[test]
    fn a_finished_ticket_reports_a_summary_then_the_details() {
        let dir = std::env::temp_dir().join(format!(
            "carter-completion-{}-{}",
            std::process::id(),
            crate::protocol::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = super::super::AssistantStore::open(dir.join("assistant.json"));
        let id = store
            .with(|s| {
                let src = crate::assistant::tests::source();
                let id = s.open_ticket(&src, "r", "修登录", "把登录接口的用例修好", Vec::new());
                let t = s.ticket_mut(&id).unwrap();
                t.cwd = "/tmp/proj".into();
                t.status = TicketStatus::Ready;
                t.summary = Some("改了 3 个用例，全部通过。".into());
                t.acceptance = vec!["cargo test 通过".into()];
                t.evidence = Some(crate::assistant::verify::Evidence {
                    checks: vec![crate::assistant::verify::CheckRun {
                        cmd: "cargo test".into(),
                        ok: true,
                        exit: Some(0),
                        tail: "test result: ok".into(),
                        at: 0,
                    }],
                    changes: vec!["src/login.rs".into()],
                    ..Default::default()
                });
                id
            })
            .unwrap();
        let mut t = store.read(|s| s.ticket(&id).cloned().unwrap());
        let text = completion_text(&t);
        let (head, details) = text.split_once(DETAILS_MARK).expect("汇总与详情分开");
        assert!(head.starts_with(REPORT_MARK));
        assert!(head.contains("做完了 · #1 修登录"));
        assert!(head.contains("改了 3 个用例"));
        assert!(!head.contains("cargo test"), "默认那一段只有结论");
        assert!(
            head.contains("你要做什么：不用"),
            "老板一眼就知道要不要动手"
        );
        assert!(details.contains("cargo test"));
        assert!(details.contains("src/login.rs"));

        // 有起因时，起因排在结果前面：老板先知道「这事从哪来的」。
        t.why = "13:18，龚钊在钉钉单聊说：徐工，麻烦批阅下这份笔试题".into();
        let text = completion_text(&t);
        let (head, _) = text.split_once(DETAILS_MARK).unwrap();
        let cause_at = head.find("起因：13:18").expect("带上来龙去脉");
        let result_at = head.find("改了 3 个用例").unwrap();
        assert!(cause_at < result_at, "起因要先于结论：{head}");
        // 判定不用做的也一样：结论先行，详情照给。
        let mut dropped = t.clone();
        dropped.status = TicketStatus::Dropped;
        assert!(completion_text(&dropped).contains("这件不用做"));
    }

    #[test]
    fn a_proposal_names_its_id_so_the_model_can_approve_it() {
        let d = Decision {
            id: "dec-1".into(),
            at: 0,
            source_id: "s".into(),
            source_name: "主干 CI".into(),
            events: vec![],
            verdict: super::super::Verdict::WouldAccept,
            rule: Some("修 CI".into()),
            reason: "主干 build 挂了".into(),
            title: Some("修主干 build".into()),
            task: None,
            ticket_id: None,
            dismissed: false,
        };
        let text = proposal_text(&d);
        assert!(text.starts_with(REPORT_MARK));
        assert!(text.contains("本来会接 · 修主干 build"));
        assert!(text.contains("dec-1"));
    }
}
