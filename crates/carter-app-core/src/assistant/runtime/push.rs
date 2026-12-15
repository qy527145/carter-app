//! 选题轮：到点了就让助理自己去外网找一条值得推的资讯。
//!
//! 与值守轮同形（`escalations::run_supervise`）：一个专用的常驻会话、一条提示词、
//! 跑完由 `Idle` 收尾。区别是它**不需要解析模型的话** —— 推没推出来由
//! `assistant_push` 这个工具说了算（见 `tools/assistant_push.rs`）。所以收尾只做两件事：
//! 把时钟往前拨（空跑的一轮也算跑过，不能十秒后再问一遍）、放开占位。
//!
//! 频率、每日上限、总开关都在 `push::due` 里判；这里只管「该跑就跑一轮」。

use std::sync::Arc;

use super::super::push;
use super::{changed, run_supervise};
use crate::protocol::{Command, now_ms};
use crate::session::start_session;
use crate::shell::AppShell;

/// 到点就跑一轮选题。失败不抛给调用方 —— 这是后台行为，没人接着。
///
/// `force` = 用户刚在界面上点了「找一条」：跳过间隔判断，但**不**跳过总开关与
/// 每日上限 —— 关着就是关着，点一下也不该把它打开。
pub async fn run_push(shell: &Arc<AppShell>, force: bool) {
    if shell.assistant.is_pushing() {
        return;
    }
    let Some(digest) = shell.assistant.read(|s| {
        let now = now_ms();
        let ready = if force {
            push::forced_due(s, now)
        } else {
            push::due(s, now)
        };
        ready.then(|| push::digest(s, now))
    }) else {
        return;
    };
    if !shell.assistant.claim_push() {
        return;
    }
    if let Err(e) = ensure_push(shell) {
        tracing::warn!(error = %e, "助理：开不出选题会话，这一轮跳过");
        shell.assistant.release_push();
        return;
    }
    if !shell.send(
        push::SESSION_ID,
        Command::SendPrompt {
            text: digest,
            id: None,
            interject: false,
        },
    ) {
        shell.assistant.release_push();
    }
}

/// 选题那一轮跑完了。
pub(super) fn on_push_idle(shell: &Arc<AppShell>) {
    // 无论推没推，都把时钟往前拨：这一轮该花的检索成本已经花了，不该立刻再来一轮。
    // 推了的那条在 `remember_push` 里已经把时间写得更晚，这里只在它没写时补上。
    let _ = shell.assistant.with(|s| {
        s.last_push_at = s.last_push_at.max(now_ms());
    });
    shell.assistant.release_push();
    changed(shell);
    // 值守那边可能还积着一批事件；选题轮结束了，顺手把它也推一把。
    tokio::spawn({
        let shell = shell.clone();
        async move { run_supervise(&shell).await }
    });
}

fn ensure_push(shell: &Arc<AppShell>) -> Result<(), String> {
    if shell.session(push::SESSION_ID).is_some() {
        return Ok(());
    }
    let model =
        crate::scene_models::standalone_ref(shell, crate::scene_models::Scene::AssistantChat);
    let opts = push::options(model);
    start_session(shell.clone(), opts)
        .map(|_| ())
        .map_err(|e| e.to_string())
}
