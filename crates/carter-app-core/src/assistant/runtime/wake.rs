//! 轮询结果的分发：先把新行分给在等它们的工单，剩下的再交给评估。

use super::*;

// ---------------------------------------------------------------------------
// 轮询与评估
// ---------------------------------------------------------------------------

pub(crate) async fn poll_and_assess(shell: &Arc<AppShell>, source: &Source, urgent: bool) {
    let (state, result) = crate::assistant::source::poll(source, urgent).await;
    let id = source.id.clone();
    let _ = shell.assistant.with(|s| {
        if let Some(x) = s.sources.iter_mut().find(|x| x.id == id) {
            // 轮询期间用户改了命令的话，那份新配置的基线已经被重置 —— 不能拿旧命令的
            // 结果盖回去。
            if x.command == source.command && x.cwd == source.cwd {
                x.state = state;
            }
        }
    });
    changed(shell);
    let Ok(events) = result else {
        return;
    };
    if events.is_empty() {
        return;
    }
    // 在等回复的工单先挑：它们自己说过在等什么，命中的行直接送进去，不花评估那次调用。
    let events = wake_waiters(shell, source, events);
    if events.is_empty() {
        launch_queued(shell).await;
        return;
    }
    assess(shell, source, events).await;
    launch_queued(shell).await;
}

/// 把新行先分给在等它们的工单（见 [`crate::assistant::wait`]），返回没人认领的行。
///
/// 每张认领到行的工单记一条 `attach` 决定：面板上看得出这条回复去了哪、为什么没经过评估。
pub fn wake_waiters(shell: &Arc<AppShell>, source: &Source, events: Vec<String>) -> Vec<String> {
    let (claims, rest) = shell
        .assistant
        .read(|s| crate::assistant::wait::claim(&s.tickets, &source.id, events));
    for c in claims {
        let label = shell
            .assistant
            .read(|s| s.ticket(&c.ticket_id).map(Ticket::label))
            .unwrap_or_else(|| c.ticket_id.clone());
        let text = crate::assistant::wait::arrived_text(source, &c.wait, &c.lines);
        let delivered = deliver(shell, &c.ticket_id, text, Wake::Automatic);
        let now = now_ms();
        record(
            shell,
            Decision {
                id: new_id("dec", now),
                at: now,
                source_id: source.id.clone(),
                source_name: source.name.clone(),
                events: c.lines,
                verdict: if delivered {
                    Verdict::Attach
                } else {
                    Verdict::Ignore
                },
                rule: None,
                reason: if delivered {
                    crate::assistant::wait::claim_reason(&label, &c.wait)
                } else {
                    format!("{label} 在等这条回复，但送进去时它已经结束了")
                },
                title: None,
                task: None,
                ticket_id: delivered.then(|| c.ticket_id.clone()),
                dismissed: false,
            },
        );
    }
    rest
}

/// 跨来源去重的窗口。事件只在「新出现的行」时产生，但两个盯同一件事的来源会
/// 各自看到同一行；窗口太短挡不住，太长又会把「几分钟后再次失败」当成重复。
pub(crate) const DEDUPE_WINDOW_MS: u64 = 30 * 60 * 1000;

/// 一行在去重里认的键：有消息 id 就按 id，否则按原文（去掉首尾空白）。
///
/// 观察源会把同一条消息报成两种文本（接口字段抖动），只按原文比挡不住。
fn dedupe_key(line: &str) -> &str {
    crate::assistant::source::identity(line).unwrap_or_else(|| line.trim())
}

/// 去掉最近 [`DEDUPE_WINDOW_MS`] 内已经记过的事件行（有消息 id 的按 id 比，其余按
/// 去掉首尾空白后的原文比）。
pub(crate) fn dedupe_recent(state: &State, events: Vec<String>, now: u64) -> Vec<String> {
    let recent: Vec<&str> = state
        .decisions
        .iter()
        .filter(|d| now.saturating_sub(d.at) <= DEDUPE_WINDOW_MS)
        .flat_map(|d| d.events.iter().map(|s| dedupe_key(s)))
        .collect();
    events
        .into_iter()
        .filter(|e| !recent.contains(&dedupe_key(e)))
        .collect()
}

/// 评估一批事件，并按决定执行。返回记下的那条决定。
pub async fn assess(shell: &Arc<AppShell>, source: &Source, events: Vec<String>) -> Decision {
    let (settings, state) = shell.assistant.read(|s| (s.settings.clone(), s.clone()));
    let mut d = Decision {
        id: new_id("dec", now_ms()),
        at: now_ms(),
        source_id: source.id.clone(),
        source_name: source.name.clone(),
        events: events.clone(),
        verdict: Verdict::Ignore,
        rule: None,
        reason: String::new(),
        title: None,
        task: None,
        ticket_id: None,
        dismissed: false,
    };

    // 闸门：没有启用的规则就不花这次模型调用。
    if settings.enabled_rules().next().is_none() {
        d.reason = "没有启用的接单规则".into();
        record(shell, d.clone());
        return d;
    }

    // 去重：同一行在窗口内已经被别的来源（或本来源上一轮）处理过，就不再评估一遍。
    // 多个观察源盯同一件事很常见（一个看 CI、一个看 PR），重复派单等于同一件事做两次。
    let events = dedupe_recent(&state, events, now_ms());
    if events.is_empty() {
        d.reason = "这批事件最近已经处理过（30 分钟内），不再重复评估".into();
        record(shell, d.clone());
        return d;
    }
    d.events = events.clone();

    // 同一条消息已经开过单：不再评估、也不再开第二张。这是**快路**：消息 id 能认出来时
    // 不必花钱问模型。认不出来的格式交给评估模型判 duplicate（见 `eval::SYSTEM`）——
    // 观察源的输出格式本来就不总是可控的，光靠解析去重靠不住。
    if let Some((id, label)) = shell.assistant.read(|s| {
        s.ticket_for_events(&events)
            .map(|t| (t.id.clone(), t.label()))
    }) {
        d.verdict = Verdict::Duplicate;
        d.reason = format!("这条消息已经由 {label} 处理过，不再重复开单");
        d.ticket_id = Some(id);
        record(shell, d.clone());
        return d;
    }

    let outcome = match judge(shell, &settings, &state, source, &events).await {
        Ok(o) => o,
        Err(e) => {
            d.verdict = Verdict::Unavailable;
            d.reason = e;
            record(shell, d.clone());
            return d;
        }
    };

    match outcome {
        Outcome::Ignore { reason } => d.reason = reason,
        Outcome::Duplicate { ticket_id, reason } => {
            let label = shell
                .assistant
                .read(|s| s.ticket(&ticket_id).map(Ticket::label))
                .unwrap_or_else(|| ticket_id.clone());
            d.verdict = Verdict::Duplicate;
            d.reason = format!("同一条消息已经由 {label} 处理过，不再重复开单 —— {reason}");
            d.ticket_id = Some(ticket_id);
        }
        Outcome::Accept {
            rule,
            title,
            task,
            reason,
            why,
        } => {
            d.rule = Some(rule.clone());
            d.title = Some(title.clone());
            d.task = Some(task.clone());
            d.reason = reason.clone();
            if settings.mode == Mode::Auto {
                d.verdict = Verdict::Accept;
                let opened = shell.assistant.with(|s| {
                    let id = s.open_ticket(source, &rule, &title, &task, events.clone());
                    // 起因只收「写给老板的一句话」。没有就留空，让 `Ticket::cause`
                    // 从事件原文里还原（「16:49，张三在群里说：…」）—— 空着比塞一段
                    // 「命中规则 X，置信度 57%」强。
                    if let (Some(t), Some(w)) = (s.ticket_mut(&id), why) {
                        t.why = w;
                    }
                    id
                });
                // 观察源命中的也要在对话里留一条：「有活开始干了」。助理对话是用户
                // 唯一的入口，只有出事时才浮上来的话，他会以为助理一直闲着。
                if let Ok(id) = &opened
                    && let Some(t) = shell.assistant.read(|s| s.ticket(id).cloned())
                {
                    crate::assistant::chat::push_dispatch(shell, &t, false);
                }
                d.ticket_id = opened.ok();
            } else {
                d.verdict = Verdict::WouldAccept;
            }
        }
        Outcome::Attach {
            ticket_id,
            task,
            reason,
        } => {
            let mut text = format!(
                "{}来源「{}」 · 与这张工单相关\n",
                crate::assistant::EVENT_MARK,
                source.name
            );
            for e in &events {
                text.push_str(&format!("- {e}\n"));
            }
            if !task.trim().is_empty() {
                text.push_str(&format!("\n评估的说明：{}", task.trim()));
            }
            // `validate` 已经挡掉了结束的工单，但那是拿模型思考**之前**的状态校验的：
            // 这几秒里用户可能把它关掉、或者在它叫停的那一刻同时到了。收不下就别记成
            // 「送进工单」—— 那会让界面上显示一件其实没发生的事，事件也就悄悄丢了。
            if deliver(shell, &ticket_id, text, Wake::Automatic) {
                d.verdict = Verdict::Attach;
                d.reason = reason;
                d.ticket_id = Some(ticket_id.clone());
                // 这次带来的要求同时进验收标准：执行者收工前要对着它检查。
                // 不补的话，它会按开单时那份标准收工，而这件事根本没被验过。
                if !task.trim().is_empty() {
                    let added = shell
                        .assistant
                        .with(|s| {
                            s.ticket_mut(&ticket_id)
                                .is_some_and(|t| eval::extend_acceptance(t, &task))
                        })
                        .unwrap_or(false);
                    if added {
                        changed(shell);
                    }
                }
            } else {
                d.reason = format!("要送进去的那张工单已经结束，事件没有送达 —— {reason}");
            }
        }
    }
    record(shell, d.clone());
    // 观察模式下命中了：这正是要人拍板的时候。在对话里问一句，用户回「开工」就批准。
    if d.verdict == Verdict::WouldAccept {
        propose(shell, &d);
    }
    d
}

async fn judge(
    shell: &Arc<AppShell>,
    settings: &Settings,
    state: &State,
    source: &Source,
    events: &[String],
) -> Result<Outcome, String> {
    let raw = ask(shell, settings, state, source, events).await?;
    // 用**此刻**的状态校验：模型想的这几秒里，用户可能叫停了它要送进去的那张工单。
    let (stale, outcome) = shell.assistant.read(|s| {
        (
            eval::stale_attach(&raw, s),
            eval::validate(&raw, &s.settings, s),
        )
    });
    // 送去的那张正好在这几秒里被关掉了：带新状态重判一次，而不是把事件降成忽略。
    // 只重判一次 —— 再撞上就是又有人动过它，那时按忽略处理也不会差。
    if stale {
        let now = shell.assistant.snapshot();
        let raw = ask(shell, &now.settings, &now, source, events).await?;
        return Ok(shell
            .assistant
            .read(|s| eval::validate(&raw, &s.settings, s)));
    }
    Ok(outcome)
}

/// 问一次判定引擎。两个引擎吃同一段提示词、吐同一个 [`eval::Raw`]，之后走同一套校验。
async fn ask(
    shell: &Arc<AppShell>,
    settings: &Settings,
    state: &State,
    source: &Source,
    events: &[String],
) -> Result<eval::Raw, String> {
    match settings.judge_engine {
        JudgeEngine::Llm => {
            let prompt = eval::prompt(settings, state, &source.id, &source.name, events);
            let config = shell.config.load_full();
            let (provider, model) = eval::resolve(&config, settings)?;
            // 关思考与结构化输出都按线协议分叉，这里把渠道种类带上。
            let kind = config.provider_for(&model.provider).kind;
            eval::judge_call(provider, &model, &kind, prompt).await
        }
        JudgeEngine::Jev => {
            // 地址与密钥存在应用设置里：与语音转写同一种「用户自己配的外部接口」。
            let app = crate::app_settings::AppSettings::load();
            let cfg = crate::assistant::decision::Config::from_settings(&app)?;
            let ctx = crate::assistant::decision::Context {
                settings,
                state,
                source_id: &source.id,
                source_name: &source.name,
                events,
            };
            crate::assistant::decision::call(&cfg, &ctx).await
        }
    }
}

pub(crate) fn record(shell: &Arc<AppShell>, d: Decision) {
    // 观察源的每次判断都是秘书的一件工作：进工作流。「没有规则」这种空转不记，免得刷屏。
    if !(d.verdict == Verdict::Ignore && d.reason == "没有启用的接单规则") {
        let what = match d.verdict {
            Verdict::Accept => "接了",
            Verdict::WouldAccept => "本来会接",
            Verdict::Attach => "转给工单",
            Verdict::Duplicate => "重复",
            Verdict::Ignore => "不用管",
            Verdict::Unavailable => "判断失败",
        };
        let mut item = crate::assistant::feed::FeedItem::new(
            crate::assistant::feed::FeedKind::Intake,
            crate::assistant::feed::FeedActor::Secretary,
            format!(
                "{what} · {}",
                d.title.clone().unwrap_or_else(|| d.source_name.clone())
            ),
        )
        .body(format!(
            "来源「{}」：{}\n\n{}",
            d.source_name,
            d.events
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n"),
            d.reason
        ));
        if d.verdict == Verdict::Unavailable {
            item = item.tone("error");
        }
        if let Some(tid) = &d.ticket_id
            && let Some(t) = shell.assistant.read(|s| s.ticket(tid).cloned())
        {
            item.ticket = Some(t.id.clone());
            item.ticket_label = t.label();
        }
        feed(shell, item);
    }
    let _ = shell.assistant.with(|s| s.push_decision(d));
    changed(shell);
}
