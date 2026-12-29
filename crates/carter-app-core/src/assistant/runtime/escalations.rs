//! 值守：请示、验证、值守轮。
//!
//! 从 `runtime/mod.rs` 拆出来 —— 这一摊是「模型想让人拍板时怎么问、用户答了
//! 之后怎么送回、谁来验收、什么时候叫值守」的完整闭环，与调度循环和开工
//! 用的不是同一份状态。

use std::sync::Arc;

use super::super::{TicketStatus, chat, escalation, ledger, new_id, supervise, verify};
use super::launch::launch_queued;
use super::{Wake, changed, clip, deliver, feed};
use crate::protocol::{AppEvent, Command, now_ms};
use crate::session::start_session;
use crate::shell::AppShell;

// ---------------------------------------------------------------------------
// 值守：请示、验证、值守轮
// ---------------------------------------------------------------------------

/// 建一条请示并把工单推到「等你拍板」。失败只可能是预算用尽或同一话题已经在等。
pub fn push_escalation(shell: &Arc<AppShell>, mut e: escalation::Escalation) -> Result<(), String> {
    e.brief.validate()?;
    let now = now_ms();
    let (cfg, count, quiet) = shell.assistant.read(|s| {
        (
            s.settings.supervisor.clone(),
            supervise::escalated_today(&s.escalations, now),
            supervise::quiet(now, s.settings.supervisor.quiet_hours),
        )
    });
    if count >= cfg.daily_escalations {
        return Err(format!(
            "今天的请示预算用完了（{} 次）。能自决的就自决；不能的写进台账，明天再说。",
            cfg.daily_escalations
        ));
    }
    if let Some(tid) = e.ticket.clone()
        && let Some(id) = shell
            .assistant
            .read(|s| s.dedupe_escalation(&tid, &e.topic, now, 10 * 60 * 1000))
    {
        return Err(format!("同一话题的请示还开着（{id}），不要重复问"));
    }
    e.created_at = now;
    e.expires_at = now + (e.expires_at.saturating_sub(e.created_at)).max(escalation::MIN_TTL_MS);
    let id = shell.assistant.with(|s| {
        let id = s.push_escalation(e.clone());
        if let Some(tid) = &e.ticket
            && let Some(t) = s.ticket_mut(tid)
            && !t.status.ended()
        {
            t.status = TicketStatus::NeedsUser;
            t.question = Some(e.brief.proposal.clone());
            t.options = e
                .brief
                .options
                .iter()
                .map(|o| format!("{}：{}", o.id, o.label))
                .collect();
            t.judgement.escalation = Some(id.clone());
            t.updated_at = now;
        }
        id
    })?;
    shell.assistant.ledger.append(
        &ledger::LedgerEntry::new(ledger::LedgerKind::Escalation, ledger::Actor::Supervisor)
            .ticket(e.ticket.clone().unwrap_or_default())
            .data(&e),
    );
    let _ = chat::push_escalation(shell, &e);
    if !quiet {
        shell.emit(AppEvent::AssistantAlert {
            ticket_id: e.ticket.clone().unwrap_or_default(),
            title: format!("等你拍板 · {}", e.ticket_label),
            body: clip(&e.brief.proposal, 160),
        });
    }
    let _ = id;
    changed(shell);
    Ok(())
}

/// 用户答复一条请示：落状态、写台账、把批示送回工单。
pub async fn answer_escalation(
    shell: &Arc<AppShell>,
    id: &str,
    choice: Option<String>,
    text: Option<String>,
) -> Result<(), String> {
    let now = now_ms();
    let answer = escalation::Answer {
        choice: choice.clone().filter(|s| !s.trim().is_empty()),
        text: text.clone().filter(|s| !s.trim().is_empty()),
        at: now,
    };
    let esc = shell
        .assistant
        .with(|s| -> Result<escalation::Escalation, String> {
            // 工单已经结束 / 被叫停：答复不再有意义，也不该被它复活。
            if let Some(status) = s
                .escalation(id)
                .and_then(|e| e.ticket.clone())
                .and_then(|tid| s.ticket(&tid).map(|t| t.status))
                && (status.ended() || status == TicketStatus::Stopped)
            {
                return Err(format!(
                    "这张工单已经{}，不再接受答复",
                    if status == TicketStatus::Stopped {
                        "被叫停"
                    } else {
                        "结束"
                    }
                ));
            }
            let e = s
                .escalation_mut(id)
                .ok_or_else(|| format!("没有这条请示：{id}"))?;
            e.answer(answer.clone())?;
            let esc = e.clone();
            if let Some(tid) = &esc.ticket
                && let Some(t) = s.ticket_mut(tid)
            {
                t.status = TicketStatus::Queued;
                t.question = None;
                t.options.clear();
                t.judgement.escalation = None;
                // 用户选了哪条，就把那条里写明的动作逐次授予这张工单 —— 只到下一轮结束。
                if let Some(cid) = esc.answer.as_ref().and_then(|a| a.choice.as_ref())
                    && let Some(ch) = esc.brief.options.iter().find(|o| &o.id == cid)
                {
                    t.authorized.extend(ch.actions.iter().copied());
                    t.authorized.sort_by_key(|a| a.id());
                    t.authorized.dedup();
                }
                t.updated_at = now;
            }
            Ok(esc)
        })??;
    let rendered = answer.render(&esc);
    shell.assistant.ledger.append(
        &ledger::LedgerEntry::new(ledger::LedgerKind::Answer, ledger::Actor::User)
            .ticket(esc.ticket.clone().unwrap_or_default())
            .auth(ledger::AuthRef::UserAnswer(id.to_string()))
            .data(serde_json::json!({
                "choice": choice,
                "text": text,
                "escalation": id,
                "brief": esc.brief.proposal,
            })),
    );
    if let Some(tid) = &esc.ticket {
        let directive = new_id("dir", now);
        let msg = format!(
            "【用户批示】{rendered}\n\n（对应请示 {id}。按这个执行；有冲突先说明，不要自行改。)"
        );
        if deliver(shell, tid, msg, Wake::Person) {
            let _ = shell.assistant.with(|s| {
                if let Some(t) = s.ticket_mut(tid) {
                    t.open_directive = Some(directive.clone());
                }
            });
        }
        let mut item = super::super::feed::FeedItem::new(
            super::super::feed::FeedKind::Answer,
            super::super::feed::FeedActor::Boss,
            format!("你拍板了 · {}", esc.ticket_label),
        )
        .body(format!(
            "{rendered}\n\n{}已把批示转达给工单。",
            shell
                .assistant
                .read(|s| s.settings.display_name().to_string())
        ))
        .escalation(esc.id.clone())
        .tone("ok");
        item.ticket = Some(tid.clone());
        item.ticket_label = esc.ticket_label.clone();
        feed(shell, item);
    }
    changed(shell);
    launch_queued(shell).await;
    Ok(())
}

/// 到期的请示：标过期、记台账。`Hold` 不会自动执行任何动作。
///
/// 顺带把「请示 ↔ 工单」的状态对齐一次（见 [`State::reconcile_escalations`]）：
/// 这条路上跑的是每 10 秒一次的巡检，用户从面板上关掉的单就是在这里被收干净的。
pub(super) fn expire_escalations_now(shell: &Arc<AppShell>, now: u64) {
    // 没有到期的、也没有对不齐的就别写盘：这个函数每 10 秒跑一次。
    let due = shell.assistant.read(|s| {
        s.escalations.iter().any(|e| e.expired(now))
            || s.tickets.iter().any(|t| {
                (t.status == TicketStatus::NeedsUser
                    && !s
                        .escalations
                        .iter()
                        .any(|e| e.is_open() && e.ticket.as_deref() == Some(t.id.as_str())))
                    || s.escalations.iter().any(|e| {
                        e.is_open()
                            && e.ticket.as_deref().is_some_and(|id| {
                                s.ticket(id).is_none_or(|t| {
                                    t.status.ended() || t.status == TicketStatus::Stopped
                                })
                            })
                    })
            })
    });
    if !due {
        return;
    }
    let fired = shell
        .assistant
        .with(|s| {
            let fired = s.expire_escalations(now);
            s.reconcile_escalations(now);
            fired
        })
        .unwrap_or_default();
    for e in fired {
        shell.assistant.ledger.append(
            &ledger::LedgerEntry::new(ledger::LedgerKind::Interrupt, ledger::Actor::System)
                .ticket(e.ticket.clone().unwrap_or_default())
                .data(serde_json::json!({
                    "reason": "escalation_expired",
                    "escalation": e.id,
                    "on_expiry": e.on_expiry,
                })),
        );
        let mut item = super::super::feed::FeedItem::new(
            super::super::feed::FeedKind::Alert,
            super::super::feed::FeedActor::System,
            format!("请示已过期 · {}", e.ticket_label),
        )
        .body("没等到你的答复，这件事先搁置，工单停着不动。")
        .escalation(e.id.clone())
        .tone("warn");
        item.ticket = e.ticket.clone();
        item.ticket_label = e.ticket_label.clone();
        feed(shell, item);
    }
    changed(shell);
}

/// `ready` 的核对。证据不足就降成 `Rework`，把缺什么退回去。
pub(super) async fn finish_verification(shell: &Arc<AppShell>, ticket_id: &str) {
    let Some((cwd, mut ev, checks_cfg, level, label)) = shell.assistant.read(|s| {
        let t = s.ticket(ticket_id)?;
        let ev = t.evidence.clone().unwrap_or_default();
        let checks = s.checks_for(t);
        Some((
            t.cwd.clone(),
            ev,
            checks,
            s.settings.supervisor.verify,
            t.label(),
        ))
    }) else {
        return;
    };
    if level == verify::Level::Rerun {
        ev.checks.extend(verify::rerun(&cwd, &checks_cfg).await);
    }
    let ev = verify::collect(&cwd, ev.checks, ev.note, level).await;
    let failed = ev.checks.iter().any(|c| !c.ok);
    let ok = ev.sufficient() && !failed;
    let now = now_ms();
    let _ = shell.assistant.with(|s| {
        if let Some(t) = s.ticket_mut(ticket_id) {
            t.evidence = Some(ev.clone());
            t.status = if ok {
                TicketStatus::Ready
            } else {
                TicketStatus::Rework
            };
            t.updated_at = now;
        }
    });
    shell.assistant.ledger.append(
        &ledger::LedgerEntry::new(ledger::LedgerKind::Verify, ledger::Actor::System)
            .ticket(ticket_id.to_string())
            .data(serde_json::json!({
                "ok": ok,
                "evidence": ev,
            })),
    );
    if !ok {
        let missing = if failed {
            ev.summary()
        } else {
            "没有跑过检查、没有改动记录，也没给出可核对的说明".to_string()
        };
        tracing::info!(ticket = %ticket_id, %missing, "助理：汇报缺少证据，退回返工");
        deliver(
            shell,
            ticket_id,
            verify::rework_text(&missing),
            Wake::Supervisor,
        );
    } else {
        tracing::info!(ticket = %ticket_id, "助理：验证通过");
        let _ = label;
    }
    changed(shell);
}

fn requeue_batch(shell: &Arc<AppShell>, batch: Vec<supervise::Event>) {
    let _ = shell.assistant.with(|s| {
        for e in batch {
            s.pending_supervision.push(e);
        }
    });
}

fn ensure_supervisor(shell: &Arc<AppShell>) -> Result<(), String> {
    if shell.session(supervise::SESSION_ID).is_some() {
        return Ok(());
    }
    let model =
        crate::scene_models::standalone_ref(shell, crate::scene_models::Scene::AssistantChat);
    let mut opts = supervise::options(model);
    if let Some(dir) = chat::resume_cwd(shell) {
        opts.cwd = dir;
    }
    start_session(shell.clone(), opts)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 到点就跑一轮值守。失败时把事件放回队列，不丢。
pub async fn run_supervise(shell: &Arc<AppShell>) {
    if shell.assistant.is_supervising() {
        return;
    }
    let now = now_ms();
    // 上一轮因为模型失败（欠费、断网）而在退避中：这一拍先不跑。
    // 不退避的话，事件被放回队列后每一拍都会重发一遍，值守会话很快就堆满。
    if now < shell.assistant.supervisor_retry_at() {
        return;
    }
    let Some(n) = shell.assistant.read(|s| supervise::due(s, now, false)) else {
        return;
    };
    if !shell.assistant.claim_supervisor() {
        return;
    }
    let batch = match shell.assistant.with(|s| {
        let n = n.min(s.pending_supervision.len());
        s.pending_supervision
            .drain(..n)
            .collect::<Vec<supervise::Event>>()
    }) {
        Ok(b) => b,
        Err(e) => {
            tracing::warn!(error = %e, "助理：取值守事件写盘失败");
            shell.assistant.release_supervisor();
            return;
        }
    };
    if batch.is_empty() {
        shell.assistant.release_supervisor();
        return;
    }
    *shell.assistant.batch.lock().unwrap() = batch.clone();
    // 新一轮开始，上一轮留下的 stand_down 记号作废。
    shell
        .assistant
        .stood_down
        .store(false, std::sync::atomic::Ordering::SeqCst);
    if let Err(e) = ensure_supervisor(shell) {
        tracing::warn!(error = %e, "助理：开不出值守会话，事件放回队列");
        requeue_batch(shell, batch);
        shell.assistant.batch.lock().unwrap().clear();
        shell.assistant.release_supervisor();
        return;
    }
    let snap = shell.assistant.snapshot();
    let text = supervise::digest(&snap, &batch);
    if !shell.send(
        supervise::SESSION_ID,
        Command::SendPrompt {
            text,
            id: None,
            interject: false,
        },
    ) {
        requeue_batch(shell, batch);
        shell.assistant.batch.lock().unwrap().clear();
        shell.assistant.release_supervisor();
    }
}

pub(super) async fn on_supervisor_idle(shell: &Arc<AppShell>) {
    // 先取走标记：这一轮是不是失败收场，以及最后的错误信息。
    let failed = shell.assistant.take_turn_failed(supervise::SESSION_ID);
    let error = shell.assistant.take_error(supervise::SESSION_ID);
    let batch = std::mem::take(&mut *shell.assistant.batch.lock().unwrap());
    if batch.is_empty() {
        shell.assistant.release_supervisor();
        return;
    }
    if failed {
        // 模型这一轮没跑起来（欠费、断网、模型被删）：事件原样放回，不消耗判断次数，
        // 整条值守按连续失败次数退避。**不要**走 `settle` —— 那会把这些事件当成
        // 「值守看过了但没处理」，第二次就误降级成请示。
        supervise::requeue_unhandled(shell, &batch);
        let (consecutive, wait) = shell.assistant.note_supervisor_failure(now_ms());
        notify_supervisor_failure(
            shell,
            error.as_deref().unwrap_or("模型这一轮没有跑起来"),
            consecutive,
            wait,
        );
        shell.assistant.release_supervisor();
        changed(shell);
        return;
    }
    if shell.assistant.note_supervisor_ok() > 0 {
        tracing::info!("助理：值守已恢复");
    }
    let stood_down = shell
        .assistant
        .stood_down
        .swap(false, std::sync::atomic::Ordering::SeqCst);
    supervise::settle(shell, &batch, stood_down);
    shell.assistant.release_supervisor();
    changed(shell);
    // 队列里还有积压就接着跑下一批（`due` 会再检查节奏）。
    run_supervise(shell).await;
}

/// 值守轮失败时告诉用户一声。同一段连续失败只在**第一次**发通知，后面的靠日志 ——
/// 每拍都发一条只是把同一个错误刷屏。
fn notify_supervisor_failure(shell: &Arc<AppShell>, error: &str, consecutive: u32, wait: u64) {
    let seconds = (wait / 1000).max(1);
    tracing::warn!(
        error,
        consecutive,
        retry_in_secs = seconds,
        "助理：值守轮失败，放慢重试"
    );
    if consecutive != 1 {
        return;
    }
    let name = shell
        .assistant
        .read(|s| s.settings.display_name().to_string());
    let item = super::super::feed::FeedItem::new(
        super::super::feed::FeedKind::Alert,
        super::super::feed::FeedActor::System,
        "值守暂停：模型请求失败",
    )
    .body(format!(
        "这一批事件没能处理：{error}\n\n\
         {seconds} 秒后自动重试；连续失败会逐步放慢（最长 30 分钟一次），恢复后自动继续。\n\n\
         如果是模型欠费或渠道出了问题，去「设置 → 模型」充值或换一个 —— 换完会立刻重试。"
    ))
    .tone("warn");
    feed(shell, item);
    let quiet = shell
        .assistant
        .read(|s| supervise::quiet(now_ms(), s.settings.supervisor.quiet_hours));
    if !quiet {
        shell.emit(AppEvent::AssistantAlert {
            ticket_id: String::new(),
            title: format!("{name}的值守暂停了"),
            body: clip(error, 160),
        });
    }
}
