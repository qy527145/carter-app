//! 面板上的写操作：记忆、设置、观察源、章程、决定。

use super::*;

pub fn save_memory(
    shell: &Arc<AppShell>,
    id: Option<String>,
    text: String,
    audience: Option<String>,
    kind: Option<String>,
) -> Result<(), String> {
    let text = text.trim().to_string();
    let audience = match audience.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(s) => Some(
            crate::assistant::memory::Audience::parse(s)
                .ok_or_else(|| format!("audience 只能是 assistant / worker，收到 `{s}`"))?,
        ),
    };
    let kind = match kind.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(s) => Some(
            crate::assistant::memory::Kind::parse(s)
                .ok_or_else(|| format!("kind 只能是 prefer / pitfall / fact，收到 `{s}`"))?,
        ),
    };
    let now = now_ms();
    shell.assistant.with(|s| match (id, text.is_empty()) {
        (Some(id), true) => s.memories.retain(|m| m.id != id),
        (Some(id), false) => {
            if let Some(m) = s.memories.iter_mut().find(|m| m.id == id) {
                m.text = text;
                m.source = format!("{} · 在面板上改的", crate::assistant::memory::day_of(now));
                if let Some(a) = audience {
                    m.audience = a;
                }
                if let Some(k) = kind {
                    m.kind = k;
                }
                m.updated_at = now;
            }
        }
        (None, false) => s.memories.push(crate::assistant::memory::Memory {
            id: format!("mem_{now}_p"),
            text,
            source: format!("{} · 在面板上加的", crate::assistant::memory::day_of(now)),
            kind: kind.unwrap_or_default(),
            // 面板上新增的默认跟着对话走：用户是「现在跟助理说话」才打开这个面板的。
            audience: audience.unwrap_or_default(),
            project: None,
            confidence: 100,
            evidence: Vec::new(),
            created_at: now,
            updated_at: now,
        }),
        (None, true) => {}
    })?;
    changed(shell);
    Ok(())
}

/// 界面保存设置。规则补 id、去空白；空的规则直接拒，不替用户猜。
pub fn save_settings(shell: &Arc<AppShell>, mut next: Settings) -> Result<(), String> {
    next.scope = next.scope.trim().to_string();
    next.name = next.name.trim().to_string();
    if next.name.chars().count() > 12 {
        return Err("名字最多 12 个字".into());
    }
    if next.name.is_empty() {
        next.name = crate::assistant::DEFAULT_NAME.to_string();
    }
    if !(1..=8).contains(&next.max_running) {
        return Err("同时运行的工单数应在 1 到 8 之间".into());
    }
    for r in &mut next.rules {
        r.name = r.name.trim().to_string();
        r.instruction = r.instruction.trim().to_string();
        if r.name.is_empty() || r.instruction.is_empty() {
            return Err("每条规则都要有名字和说明".into());
        }
        if r.id.trim().is_empty() {
            r.id = new_id("rule", now_ms());
        }
    }
    let mut names: Vec<&str> = next.rules.iter().map(|r| r.name.as_str()).collect();
    names.sort_unstable();
    if names.windows(2).any(|w| w[0] == w[1]) {
        return Err("规则名字不能重复 —— 评估按名字引用规则".into());
    }
    for m in [&mut next.eval_model, &mut next.work_model] {
        if m.as_deref().is_some_and(|x| x.trim().is_empty()) {
            *m = None;
        }
    }
    shell.assistant.with(|s| s.settings = next)?;
    changed(shell);
    Ok(())
}

pub fn save_source(shell: &Arc<AppShell>, mut source: Source) -> Result<(), String> {
    source.name = source.name.trim().to_string();
    source.command = source.command.trim().to_string();
    source.trigger = source.trigger.trim().to_string();
    source.cwd = source.cwd.trim().to_string();
    if source.id.trim().is_empty() {
        source.id = new_id("src", now_ms());
    }
    source.validate()?;
    if !std::path::Path::new(&source.cwd).is_dir() {
        return Err(format!("工作目录 {} 不存在", source.cwd));
    }
    // 命令改了就得换一份进程：旧的那条还在盯旧的东西，重启次数与最后一行也不再算数。
    let old = shell.assistant.read(|s| {
        s.sources
            .iter()
            .find(|x| x.id == source.id)
            .map(|x| x.trigger.clone())
    });
    if old.as_deref().is_some_and(|t| t != source.trigger) {
        shell.assistant.triggers.stop(&source.id);
    }
    shell.assistant.with(|s| s.upsert_source(source))?;
    changed(shell);
    Ok(())
}

pub fn delete_source(shell: &Arc<AppShell>, id: &str) -> Result<(), String> {
    shell.assistant.triggers.stop(id);
    shell.assistant.with(|s| s.sources.retain(|x| x.id != id))?;
    changed(shell);
    Ok(())
}

/// 保存整张授权表。界面按列编辑后一次性提交，避免半张表落盘。
pub fn save_policy(
    shell: &Arc<AppShell>,
    mut policy: charter::Policy,
) -> Result<charter::Policy, String> {
    policy.normalize();
    policy.validate()?;
    shell.assistant.with(|s| s.policy = policy.clone())?;
    changed(shell);
    Ok(policy)
}

/// 开一个临时窗口：在一段时间内放开几个动作，到点自动收回。
pub fn add_window(
    shell: &Arc<AppShell>,
    mut w: charter::Window,
) -> Result<charter::Window, String> {
    let now = now_ms();
    if w.id.trim().is_empty() {
        w.id = new_id("win", now);
    }
    w.created_at = now;
    if w.until <= now {
        return Err("临时窗口的结束时间要在以后".into());
    }
    if w.actions.is_empty() {
        return Err("至少选一个动作".into());
    }
    shell.assistant.with(|s| {
        s.policy.windows.retain(|x| x.id != w.id);
        s.policy.windows.push(w.clone());
    })?;
    changed(shell);
    Ok(w)
}

/// 提前收回一个临时窗口。
pub fn close_window(shell: &Arc<AppShell>, id: &str) -> Result<(), String> {
    shell.assistant.with(|s| {
        let before = s.policy.windows.len();
        s.policy.windows.retain(|w| w.id != id);
        if before == s.policy.windows.len() {
            return Err(format!("没有这个临时窗口：{id}"));
        }
        Ok(())
    })??;
    changed(shell);
    Ok(())
}

/// 观察模式下「本来会接」的那一条，用户批准开工。
pub async fn approve(shell: &Arc<AppShell>, decision_id: &str) -> Result<String, String> {
    let id = shell.assistant.with(|s| {
        let d = s
            .decisions
            .iter()
            .find(|d| d.id == decision_id)
            .cloned()
            .ok_or("找不到这条记录")?;
        if d.verdict != Verdict::WouldAccept || d.ticket_id.is_some() || d.dismissed {
            return Err("这条已经处理过了".to_string());
        }
        let source = s
            .sources
            .iter()
            .find(|x| x.id == d.source_id)
            .cloned()
            .ok_or("产生它的观察源已经删掉了")?;
        let id = s.open_ticket(
            &source,
            d.rule.as_deref().unwrap_or(""),
            d.title.as_deref().unwrap_or("未命名工单"),
            d.task.as_deref().unwrap_or(""),
            d.events.clone(),
        );
        if let Some(t) = s.ticket_mut(&id) {
            t.why = d.reason.clone();
        }
        if let Some(x) = s.decisions.iter_mut().find(|x| x.id == decision_id) {
            x.ticket_id = Some(id.clone());
        }
        Ok(id)
    })??;
    // 批准了「本来会接」= 真的开工了，对话里也留一条可跳转的记录。
    if let Some(t) = shell.assistant.read(|s| s.ticket(&id).cloned()) {
        crate::assistant::chat::push_dispatch(shell, &t, false);
    }
    changed(shell);
    launch_queued(shell).await;
    Ok(id)
}

/// 「本来会接」的那一条，用户说不用。
pub fn dismiss(shell: &Arc<AppShell>, decision_id: &str) -> Result<(), String> {
    shell.assistant.with(|s| {
        if let Some(d) = s.decisions.iter_mut().find(|d| d.id == decision_id) {
            d.dismissed = true;
        }
    })?;
    changed(shell);
    Ok(())
}

/// 拿一条决定的事件重新评估一次（评估失败之后、或改了规则之后想再试）。
pub async fn reassess(shell: &Arc<AppShell>, decision_id: &str) -> Result<Decision, String> {
    let (d, source) = shell.assistant.read(|s| {
        let d = s.decisions.iter().find(|d| d.id == decision_id).cloned();
        let src = d
            .as_ref()
            .and_then(|d| s.sources.iter().find(|x| x.id == d.source_id).cloned());
        (d, src)
    });
    let d = d.ok_or("找不到这条记录")?;
    let source = source.ok_or("产生它的观察源已经删掉了")?;
    let out = assess(shell, &source, d.events).await;
    launch_queued(shell).await;
    Ok(out)
}

/// 立即轮询一个来源（面板上「立即检查」）。返回这次的新行数。
pub async fn poll_now(shell: &Arc<AppShell>, source_id: &str) -> Result<u32, String> {
    let source = shell
        .assistant
        .read(|s| s.sources.iter().find(|x| x.id == source_id).cloned())
        .ok_or("没有这个观察源")?;
    if !shell.assistant.claim(&source.id) {
        return Err("这个观察源正在检查中".into());
    }
    poll_and_assess(shell, &source, false).await;
    shell.assistant.release(&source.id);
    let s = shell
        .assistant
        .read(|s| {
            s.sources
                .iter()
                .find(|x| x.id == source_id)
                .map(|x| x.state.clone())
        })
        .unwrap_or_default();
    match s.last_error {
        Some(e) => Err(e),
        None => Ok(s.last_new),
    }
}
