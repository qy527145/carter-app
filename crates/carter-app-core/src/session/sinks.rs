use super::helpers::*;
use super::*;

/// carter `run_turn` 的渲染出口 → IPC 事件。
///
/// 工具卡片不从这里走：那一路是 [`crate::tools::record::Recorded`] 发的（带完整的
/// 参数与结果），carter 那两条只有截断的预览。
pub(super) struct TxSink {
    pub(super) shell: Arc<AppShell>,
    pub(super) session_id: String,
    /// 进行中那一轮的记录，见 `shell.rs::LiveLog`。
    pub(super) live: Option<Arc<crate::shell::LiveLog>>,
    /// 待办落在这里（`thread.todos` 由 carter 自己维护并复诵给模型）。
    pub(super) todos: Arc<arc_swap::ArcSwap<Vec<carter::tools::TodoItem>>>,
    /// carter 在一轮**中途**自己压缩过时的摘要档位（见 [`Runner::after_turn`]）。
    pub(super) mid: Arc<std::sync::Mutex<Option<String>>>,
}

impl UiSink for TxSink {
    fn emit(&mut self, ev: UiEvent) {
        let event = match ev {
            UiEvent::AssistantTextDelta(text) => {
                if let Some(live) = &self.live {
                    live.text(&text);
                }
                SessionEvent::TextDelta { text }
            }
            UiEvent::ThinkingDelta(text) => SessionEvent::ThinkingDelta { text },
            UiEvent::AssistantTextEnd => {
                // 一轮里的每个文本 / 思考块结束时都会来一次。`live` 里几段之间补个
                // 空行，切走再回来时读起来才不像连成一句。
                if let Some(live) = &self.live {
                    live.text("\n");
                }
                SessionEvent::TextEnd
            }
            UiEvent::TodoUpdated(todos) => {
                self.todos.store(Arc::new(todos.clone()));
                SessionEvent::TodoUpdated {
                    todos: todos.iter().map(todo_view).collect(),
                }
            }
            UiEvent::TurnUsage { usage, cost, model } => {
                let view = UsageView::from(&usage);
                // 先落一笔累计账再往界面送：事件不回放，切走再回来时
                // `create_session` 靠这份文件把底栏的统计补回来（见 `usage.rs`）。
                if let Err(e) = crate::usage::record(&self.session_id, &model, &view, cost) {
                    tracing::warn!(error = %e, "累计用量写不进 usage/，这一轮的账先丢着");
                }
                SessionEvent::TurnUsage {
                    usage: view,
                    cost,
                    model,
                }
            }
            UiEvent::Notice(msg) => {
                // carter 的压缩过程日志（英文、按档逐条）不往界面送：摘要成了的话
                // 轮后会有一条 `compacted` 事件把对话整个重建。失败的那几句照常送。
                if let Some(tier) = summary_tier(&msg) {
                    if let Ok(mut slot) = self.mid.lock() {
                        *slot = Some(tier);
                    }
                    return;
                }
                if msg.starts_with("[compact] L0") || msg.starts_with("[compact] L1") {
                    return;
                }
                let level = notice_level(&msg);
                SessionEvent::Notice {
                    message: msg,
                    level,
                }
            }
            UiEvent::Retrying {
                attempt,
                max,
                delay_ms,
                error,
            } => {
                // 没成的那次说到一半的话不进历史：`live` 里也撤掉，否则切走再回来时
                // 半截正文与重发之后的完整回答会各出现一遍。
                if let Some(live) = &self.live {
                    live.retract_text();
                }
                SessionEvent::Retrying {
                    attempt,
                    max,
                    delay_ms,
                    error,
                }
            }
            UiEvent::Divider(label) => SessionEvent::Notice {
                message: label,
                level: None,
            },
            UiEvent::ModelChanged(model) => SessionEvent::Notice {
                message: format!("模型：{model}"),
                level: Some("transient".to_string()),
            },
            // 下面这些由我们自己发（标题、历史回放），或已被顶掉的实现接管。
            UiEvent::Title(_)
            | UiEvent::ReplayHistory(_)
            | UiEvent::Idle
            | UiEvent::ToolCallStarted { .. }
            | UiEvent::ToolResult { .. }
            | UiEvent::AskUser { .. }
            | UiEvent::AgentProgress { .. } => return,
        };
        self.shell.emit(AppEvent::Session {
            session_id: self.session_id.clone(),
            event,
        });
    }
}

/// 套在主模型 provider 外面：**每次主对话请求**收到上游的 usage 就刷新一次百分比环。
///
/// 一轮里工具回灌会让模型被调好几次，只在轮末刷新的话，一条长任务跑上十几分钟环
/// 都纹丝不动；carter 的 `TurnUsage` 又是整轮累加的，拿它算占用会越算越大 ——
/// 所以在流上直接看每一次请求自己的 usage。
///
/// 只套主对话：压缩走 `compact_model`、子 agent 走它们自己的线程，它们的 usage
/// 不会把环带歪。
pub(super) struct ContextTap {
    pub(super) inner: Arc<dyn carter::provider::LlmProvider>,
    pub(super) shell: Arc<AppShell>,
    pub(super) session_id: String,
    pub(super) window: u32,
    pub(super) reported: Arc<AtomicU64>,
    /// 这一轮里连续「只有工具调用、没有正文」的模型请求数。
    ///
    /// 存在 tap 上而不是进程级：用户每发一句话就该重新计数 —— 上一轮闷头干了
    /// 九轮，不代表这一轮也要被提醒。`run_one_turn` 每轮新建一个 tap，正好。
    pub(super) silent_rounds: Arc<std::sync::atomic::AtomicU32>,
    /// 已经攒够次数、下一次请求该把提醒塞进去。
    pub(super) nudge_pending: Arc<std::sync::atomic::AtomicBool>,
    /// 设置里的「提醒模型汇报进展」。关掉之后不计沉默轮数、也不注入。
    pub(super) nudge_enabled: bool,
}

/// 连续多少轮「只调工具、没有正文」之后提醒模型汇报。
///
/// 与 Claude Code 的做法一致：模型很容易陷进「工具 → 结果 → 再工具」的循环，
/// 界面上只有一串工具卡片、用户看不出它在干什么。十轮之后插一句提醒，既不打断
/// 正常的多步任务，也不让它一路沉默到底。
pub(super) const SILENT_ROUNDS_TO_NUDGE: u32 = 10;

/// 注入到下一次请求末尾的提醒。作为最后一条 user 消息里的一个 text 块追加，
/// 排在 tool_result 之后 —— 不新增消息角色，也不破坏工具往返的结构。
///
/// 措辞刻意**不要求模型先停下来**。原来那句「先停下来，用一两句话讲清…」在长任务
/// 里会被当成中断指令：模型写完一段进展就不往下做了。这里要的是「边说边做」——
/// 继续跑，同时在回复里带上进展。
pub(super) fn nudge_text() -> String {
    format!(
        "（系统提醒：你已经连续 {SILENT_ROUNDS_TO_NUDGE} 轮只调用工具、没有文字说明，\
用户看不到你在做什么。这不是让你停下的信号 —— 任务没做完就照常做下去，\
只要在后面的回复里顺带用一两句话讲清现在做到哪了、下一步是什么；\
已经做完了就直接给出结论，别让工具调用代替回答。）"
    )
}

/// 一次请求收尾之后，「连续沉默轮数」该变成多少、要不要提醒。
///
/// 纯函数：`Finish` 那一帧调它，测试也直接调它。
/// * 说过正文 → 清零（沉默被打破）；
/// * 只调了工具 → 累加，到线时清零并返回「该提醒」；
/// * 既没说话也没调工具（空响应 / 报错）→ 不动，免得把故障算成沉默。
pub(super) fn silent_round_after(silent: u32, saw_text: bool, saw_tool: bool) -> (u32, bool) {
    if saw_text {
        return (0, false);
    }
    if !saw_tool {
        return (silent, false);
    }
    let n = silent.saturating_add(1);
    if n >= SILENT_ROUNDS_TO_NUDGE {
        (0, true)
    } else {
        (n, false)
    }
}

#[async_trait::async_trait]
impl carter::provider::LlmProvider for ContextTap {
    async fn stream(
        &self,
        mut req: carter::provider::ChatRequest,
    ) -> carter::Result<carter::provider::EventStream> {
        use carter::provider::{RequestPurpose, StreamChunk, Usage};
        use futures::StreamExt;

        // 只对主对话的请求计数：起标题、压缩这些不产生「工具轮」。
        if req.wire.meta.purpose != RequestPurpose::MainTurn {
            return self.inner.stream(req).await;
        }
        if self.nudge_enabled
            && self
                .nudge_pending
                .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            let text = nudge_text();
            let block = carter::provider::Block::text(text.clone());
            match req.wire.messages.last_mut() {
                // 工具往返的最后一根消息是 user（里面是 tool_result），
                // text 追加在它后面；不新起一条 user 消息。
                Some(m) if m.role == carter::provider::Role::User => m.content.push(block),
                _ => req
                    .wire
                    .messages
                    .push(carter::provider::WireMessage::user_text(text)),
            }
            emit(
                &self.shell,
                &self.session_id,
                SessionEvent::Notice {
                    message: format!(
                        "已经连续 {SILENT_ROUNDS_TO_NUDGE} 轮只调工具没有说明进展，提醒它顺便汇报"
                    ),
                    level: Some("transient".to_string()),
                },
            );
            tracing::info!(session = %self.session_id, "注入「汇报进展」提醒");
        }
        let nudge_enabled = self.nudge_enabled;
        let stream = self.inner.stream(req.clone()).await?;
        let shell = self.shell.clone();
        let session_id = self.session_id.clone();
        let window = self.window;
        let reported = self.reported.clone();
        let silent = self.silent_rounds.clone();
        let nudge = self.nudge_pending.clone();
        let mut saw_text = false;
        let mut saw_tool = false;
        // 用量常被拆成几帧下发（Claude 的 `message_start` 给输入、`message_delta`
        // 给输出），按非零覆盖合并，每来一帧就按合并后的数刷新。
        let mut usage = Usage::default();
        Ok(Box::pin(stream.map(move |chunk| {
            match &chunk {
                Ok(StreamChunk::TextDelta { text, .. }) if !text.is_empty() => saw_text = true,
                Ok(StreamChunk::ToolCallDelta { .. }) => saw_tool = true,
                // 一次请求收尾：按「有没有说过话、有没有调工具」更新计数。
                // 关掉提醒时连计数也跳过 —— 重新打开开关应该从头数起，
                // 而不是接手一份看不见的旧状态。
                Ok(StreamChunk::Finish { .. }) if nudge_enabled => {
                    let (next, nudged) = silent_round_after(
                        silent.load(std::sync::atomic::Ordering::Relaxed),
                        saw_text,
                        saw_tool,
                    );
                    silent.store(next, std::sync::atomic::Ordering::Relaxed);
                    if nudged {
                        nudge.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                }
                _ => {}
            }
            if let Ok(StreamChunk::Usage { usage: u }) = &chunk {
                usage.merge_non_zero(u);
                let used = u64::from(usage.total_input_billed()) + u64::from(usage.output_tokens);
                if used > 0 {
                    reported.store(used, Ordering::Relaxed);
                    let config = shell.config.load();
                    emit(
                        &shell,
                        &session_id,
                        SessionEvent::Context(context_view(used, window, &config.agent)),
                    );
                }
            }
            chunk
        })))
    }
}

/// 占用 + 窗口 + 配置 → 界面上那个环要的数。
pub(super) fn context_view(
    used: u64,
    window: u32,
    agent: &carter::config::AgentConfig,
) -> ContextView {
    let window = u64::from(window);
    let ratio = agent.compact_threshold_ratio.clamp(0.0, 1.0);
    ContextView {
        used,
        window,
        threshold: (window as f64 * ratio) as u64,
        auto: agent.compact_enabled && window > 0,
        // 这条路只有上游回报的 `used`，没有固定部分的构成 —— 缺省即「沿用界面
        // 上一次拿到的那份」（见 `compact.rs::Runner::context_view`）。
        breakdown: None,
    }
}

/// carter 透传上来的那些 notice 里，哪些是「几秒就过」的过程回执。
///
/// `[stream] …`（上游流内的软错误，重试逻辑会接着处理）、`[compact] skipped…`
/// 都是过程消息，用 toast 就够了；其余（含我们自己的压缩说明、经它转发的
/// 上游报错）仍走顶部挂条。
fn notice_level(msg: &str) -> Option<String> {
    (msg.starts_with("[stream]") || msg.starts_with("[compact] skipped"))
        .then(|| "transient".to_string())
}

/// carter 压缩日志里「摘要成功」那一句（`[compact] L3 rolling summary applied: …`）
/// 用的是哪一档。不是这句就返回 `None`。
pub(super) fn summary_tier(notice: &str) -> Option<String> {
    let rest = notice.strip_prefix("[compact] ")?;
    if !rest.contains("rolling summary applied") {
        return None;
    }
    rest.split_whitespace().next().map(str::to_string)
}

/// 手动 / 自动压缩时接 carter 压缩日志的出口。
///
/// 那几句英文日志（`[compact] L1 elided …`）不往界面送：压完之后由
/// [`Runner::compact`] 给一句说人话的结果。这里只从里面捞两件事 —— 摘要成没成、
/// 没成的话为什么。
#[derive(Default)]
pub(super) struct CompactSink {
    pub(super) tier: Option<String>,
    pub(super) failures: Vec<String>,
}

impl UiSink for CompactSink {
    fn emit(&mut self, ev: UiEvent) {
        let UiEvent::Notice(msg) = ev else {
            return;
        };
        if let Some(tier) = summary_tier(&msg) {
            self.tier = Some(tier);
        } else if msg.contains("failed") || msg.contains("error") {
            self.failures
                .push(msg.trim_start_matches("[compact] ").to_string());
        }
    }
}

pub(super) fn todo_view(t: &carter::tools::TodoItem) -> TodoView {
    TodoView {
        content: t.content.clone(),
        active_form: t.active_form.clone(),
        status: match t.status {
            carter::tools::TodoStatus::Pending => "pending",
            carter::tools::TodoStatus::InProgress => "in_progress",
            carter::tools::TodoStatus::Completed => "completed",
        }
        .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{SILENT_ROUNDS_TO_NUDGE, silent_round_after};

    #[test]
    fn silence_is_counted_until_the_threshold_then_reset() {
        let mut n = 0;
        for round in 1..SILENT_ROUNDS_TO_NUDGE {
            let (next, nudged) = silent_round_after(n, false, true);
            assert!(!nudged, "第 {round} 轮不该提醒");
            n = next;
            assert_eq!(n, round);
        }
        // 第 10 轮：提醒，并把计数清零。
        assert_eq!(silent_round_after(n, false, true), (0, true));
    }

    #[test]
    fn saying_anything_resets_the_count() {
        assert_eq!(silent_round_after(9, true, true), (0, false));
        assert_eq!(silent_round_after(9, true, false), (0, false));
    }

    #[test]
    fn an_empty_round_does_not_move_the_counter() {
        assert_eq!(silent_round_after(5, false, false), (5, false));
    }
}

/// 开关真的管用：关掉之后十轮沉默也一个字都不注进去。
#[cfg(test)]
mod nudge_switch {
    use super::*;
    use std::sync::{Arc, Mutex};

    use carter::provider::{
        ChatRequest, EventStream, FinishReason, LlmProvider, RequestPurpose, StreamChunk,
    };

    /// 只发工具增量、从不说话 —— 正是要触发提醒的那种模型。
    struct Silent {
        seen: Arc<Mutex<Vec<String>>>,
    }

    #[async_trait::async_trait]
    impl LlmProvider for Silent {
        async fn stream(&self, req: ChatRequest) -> carter::Result<EventStream> {
            let last = req
                .wire
                .messages
                .last()
                .map(|m| m.concat_text())
                .unwrap_or_default();
            self.seen.lock().unwrap().push(last);
            Ok(Box::pin(futures::stream::iter(vec![
                Ok(StreamChunk::ToolCallDelta {
                    index: 0,
                    id: "call".into(),
                    name_delta: Some("bash".into()),
                    arguments_delta: Some("{}".into()),
                }),
                Ok(StreamChunk::Finish {
                    reason: FinishReason::ToolCall,
                }),
            ])))
        }
    }

    fn tap(enabled: bool, seen: Arc<Mutex<Vec<String>>>) -> ContextTap {
        ContextTap {
            inner: Arc::new(Silent { seen }),
            shell: AppShell::new(carter::config::Config::default()),
            session_id: "nudge-switch-test".into(),
            window: 100_000,
            reported: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            silent_rounds: Arc::new(std::sync::atomic::AtomicU32::new(0)),
            nudge_pending: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            nudge_enabled: enabled,
        }
    }

    fn request() -> ChatRequest {
        let mut wire = carter::provider::WireRequest::new("test-model");
        wire.messages
            .push(carter::provider::WireMessage::user_text("hi"));
        wire.meta.purpose = RequestPurpose::MainTurn;
        ChatRequest {
            protocol: None,
            wire,
        }
    }

    /// 跑 `rounds` 次，每次都把流读干 —— 计数与注入都在流里发生。
    async fn drive(tap: &ContextTap, rounds: usize) {
        use futures::StreamExt;
        for _ in 0..rounds {
            let mut s = tap.stream(request()).await.unwrap();
            while s.next().await.is_some() {}
        }
    }

    #[tokio::test]
    async fn enabled_injects_once_at_the_threshold() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let tap = tap(true, seen.clone());
        // 计数在每次请求**收尾**时累加，所以提醒落在第 11 次请求上：
        // 前十次是沉默本身，第 n+1 次才带着提醒出发。
        let rounds = SILENT_ROUNDS_TO_NUDGE as usize + 1;
        drive(&tap, rounds).await;

        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), rounds);
        for (i, text) in seen.iter().enumerate() {
            let has = text.contains("只调用工具");
            assert_eq!(
                has,
                i + 1 == rounds,
                "第 {} 次请求：{}",
                i + 1,
                if has {
                    "不该提前注入"
                } else {
                    "该注入"
                }
            );
        }
        // 提醒不要求模型停下 —— 那是原有措辞最要命的一处。
        assert!(!seen.last().unwrap().contains("先停下来"));
        // 提醒发生在第 10 次收尾，把计数清零；第 11 次自己仍是沉默的，
        // 于是新一轮计数从 1 开始 —— 模型要是一直不理，还得再攒十轮。
        assert_eq!(
            tap.silent_rounds.load(std::sync::atomic::Ordering::Relaxed),
            1,
            "提醒过之后重新计数"
        );
    }

    #[tokio::test]
    async fn disabled_never_injects_and_never_counts() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let tap = tap(false, seen.clone());
        // 多跑几轮：关掉之后连「攒够次数」都不该发生。
        drive(&tap, 3 * SILENT_ROUNDS_TO_NUDGE as usize).await;

        let seen = seen.lock().unwrap();
        assert!(seen.iter().all(|t| !t.contains("只调用工具")));
        assert_eq!(
            tap.silent_rounds.load(std::sync::atomic::Ordering::Relaxed),
            0
        );
    }
}
