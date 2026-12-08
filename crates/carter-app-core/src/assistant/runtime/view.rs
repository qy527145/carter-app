//! 面板与界面守卫：快照、需要人看的数量、UI 命令的拦截。

use super::*;

// ---------------------------------------------------------------------------
// 给界面的视图
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct AssistantView {
    #[serde(flatten)]
    pub state: State,
    /// 正在检查的观察源。
    pub busy: Vec<String>,
    /// 要人处理的工单数（侧栏角标、托盘）。
    pub attention: usize,
    /// 各来源触发命令的运行状态（来源 id → 状态）。没配触发命令的来源不在这里。
    pub triggers: std::collections::HashMap<String, crate::assistant::trigger::TriggerStatus>,
    /// 有工单在等回复、因而被加密轮询的来源 id。见 `source::URGENT_SECS`。
    pub urgent_sources: Vec<String>,
    /// 每张工单最近一条汇报在助理对话里的轮次号（工单 id → 轮）。
    ///
    /// 助理对话的卡片上要能「跳到那一轮」；事件不回放，这个映射随面板状态一起带回，
    /// 卡片才不用自己把整段历史翻一遍（它在别的会话里，界面手里没有）。
    pub report_turns: std::collections::HashMap<String, u32>,
    /// 值守指标（今天的计数与自决率）。
    pub metrics: crate::assistant::metrics::Metrics,
}

pub fn view(shell: &AppShell) -> AssistantView {
    let mut state = shell.assistant.snapshot();
    // 指纹对界面没用，还占传输。
    for s in &mut state.sources {
        s.state.seen.clear();
    }
    let busy = state
        .sources
        .iter()
        .filter(|s| shell.assistant.is_busy(&s.id))
        .map(|s| s.id.clone())
        .collect();
    let attention = attention(&state);
    // 归属在记录汇报时就和那一轮一起存进了 `timeline`（见 `chat::record`），这里只是查表。
    let report_turns = crate::assistant::chat::report_turns(&crate::timeline::load(
        crate::assistant::CHAT_SESSION_ID,
    ));
    let triggers: std::collections::HashMap<String, crate::assistant::trigger::TriggerStatus> =
        state
            .sources
            .iter()
            .filter_map(|s| {
                shell
                    .assistant
                    .triggers
                    .status_of(&s.id)
                    .map(|st| (s.id.clone(), st))
            })
            .collect();
    let urgent_sources = state
        .sources
        .iter()
        .filter(|s| Source::is_awaited(&state, &s.id))
        .map(|s| s.id.clone())
        .collect();
    let metrics = crate::assistant::metrics::compute(
        &state,
        &shell.assistant.ledger,
        crate::protocol::now_ms(),
    );
    AssistantView {
        state,
        busy,
        attention,
        triggers,
        urgent_sources,
        report_turns,
        metrics,
    }
}

/// 要人处理的东西有几件：要人处理的工单 + 等批准的「本来会接」+ 出问题的来源。
pub fn attention(state: &State) -> usize {
    // 用户划掉过的那些不再算「等着我」：他看过了，只是没回答、也没结束它。
    let tickets = state
        .tickets
        .iter()
        .filter(|t| t.status.needs_person() && !t.ignored)
        .count();
    let approvals = state
        .decisions
        .iter()
        .filter(|d| d.verdict == Verdict::WouldAccept && d.ticket_id.is_none() && !d.dismissed)
        .count();
    let sources = state
        .sources
        .iter()
        .filter(|s| s.enabled && s.state.failures >= crate::assistant::source::FAILURES_TO_SHOW)
        .count();
    tickets + approvals + sources
}

/// 界面发来的命令能不能进这条会话。
///
/// 工单的执行对话，老板**可以直接说话**。
///
/// 老板是老板：他当然有权进任何一条对话，直接让人干活、纠偏、叫停。挡住的只是
/// 几条会让「谁在指挥」变得说不清、也没法记账的命令（重跑某一轮、改目标、答提问表单、
/// 换模型、压缩历史）：这些在工单里没有对应的记账位置，而且它们都不是「说一句话」。
///
/// 老板在工单里说的话由 [`note_boss_spoke`] 记一笔，同时让值守知道 —— 否则值守下一轮
/// 的判断还按旧方向做，两边打架。
pub fn guard_ui_command(shell: &AppShell, session_id: &str, cmd: &Command) -> Result<(), String> {
    let Some(t) = shell
        .assistant
        .read(|s| s.ticket_by_session(session_id).cloned())
    else {
        return Ok(());
    };
    let name = shell
        .assistant
        .read(|s| s.settings.display_name().to_string());
    let blocked = match cmd {
        Command::Regenerate { .. } | Command::RetryReply { .. } => {
            Some("重跑某一轮会让已经发生的对外动作重来一次".to_string())
        }
        Command::Goal { .. } => Some(format!("工单的目标由{name}定，改目标请跟{name}说")),
        Command::AnswerForm { .. } => Some("这不是提问表单能回答的会话".to_string()),
        _ => None,
    };
    if let Some(why) = blocked {
        return Err(format!("{} 是{name}派的工单：{why}。", t.label()));
    }
    Ok(())
}

/// 老板在工单的执行对话里说了话：记进工作台、写台账、叫醒值守。
///
/// 这么做是为了让「谁在什么时候让这张工单做了什么」始终有一条完整的线：老板亲口
/// 说的话和秘书转达的指令落在同一处，值守下一轮也不会逆着他的方向继续。
pub fn note_boss_spoke(shell: &Arc<AppShell>, session_id: &str, text: &str) {
    let Some(t) = shell
        .assistant
        .read(|s| s.ticket_by_session(session_id).cloned())
    else {
        return;
    };
    let said = clip(text.trim(), 400);
    feed(
        shell,
        ticket_feed(
            &t,
            crate::assistant::feed::FeedKind::Answer,
            crate::assistant::feed::FeedActor::Boss,
            format!("你直接交代 · {}", t.label()),
        )
        .body(said.clone()),
    );
    shell.assistant.ledger.append(
        &ledger::LedgerEntry::new(ledger::LedgerKind::Interrupt, ledger::Actor::User)
            .ticket(t.id.clone())
            .session(session_id.to_string())
            .auth(ledger::AuthRef::UserDirective)
            .data(serde_json::json!({ "said": said })),
    );
    let _ = shell.assistant.with(|s| {
        s.enqueue_supervision(supervise::Event::new(&t.id, supervise::Kind::UserDirective))
    });
    changed(shell);
}

/// 会话文件里记的目录属于哪张工单（用来挂 `assistant_report`）。
///
/// 返回 `(工单 id, 是不是助理在后台推着这一轮)`。后者只说明「这一轮是谁推起来的」，
/// **不再**决定给不给提问表单 —— 工单执行会话一律不给，理由见 `turn_tools`。
///
/// 按 id 续接工单会话时工单状态里还没有 `session_id`（它要等 `start` 借用完那个句柄
/// 才写回），所以这里按目录加上「用户点名续接」认一次，并顺手把 `session_id` 补上。
pub fn ticket_for_session(shell: &AppShell, handle: &Arc<SessionHandle>) -> Option<(String, bool)> {
    let id = match shell
        .assistant
        .read(|s| s.ticket_by_session(&handle.id).map(|t| t.id.clone()))
    {
        Some(id) => id,
        None if handle
            .user_resumed
            .load(std::sync::atomic::Ordering::SeqCst) =>
        {
            shell
                .assistant
                .with(|s| {
                    let t = s
                        .tickets
                        .iter_mut()
                        .find(|t| t.cwd == handle.cwd.to_string_lossy() && !t.status.ended())?;
                    t.session_id = Some(handle.id.clone());
                    Some(t.id.clone())
                })
                .ok()??
        }
        None => return None,
    };
    Some((id, shell.assistant.is_unattended(&handle.id, handle)))
}
