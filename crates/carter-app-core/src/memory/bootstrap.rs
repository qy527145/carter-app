//! 初始化：从系统信息与历史对话建立第一版个人档案。
//!
//! 整理器只能看见「日记写出来之后」的事；刚装好应用时档案是空的。这里补一次
//! 冷启动：读本机能查到的个人数据（系统、shell、工具链、默认模型、常去的项目）
//! 和已有会话里用户亲口说过的话，让模型抽出四个文件的初稿。
//!
//! 这是一次性的「打底」，不是另一套记忆：每条同样必须带出处 —— 系统数据写
//! `^m:system`，历史对话写 `^m:<会话 id>`。之后再靠日记整理慢慢修正。
//!
//! 只在用户点「从历史初始化」时跑，不在启动时自动跑：它要扫几十条历史会话，
//! 花一次模型调用，而且用户应该知道这件事发生了。

use std::collections::BTreeMap;
use std::path::Path;

use llm_adapt_core::{Block, Role, WireMessage};

use crate::assistant::eval::ask_with;
use crate::shell::AppShell;

use super::consolidate;
use super::{DOMAINS, FileChange, Summary, fact_lines, read_file, write_file};

/// 最多扫几条历史会话。
const MAX_SESSIONS: usize = 30;
/// 每条会话最多取几句用户的话。
const MAX_MSGS: usize = 15;
/// 一句最多多长（字符）。
const MAX_TEXT: usize = 300;
/// 全部历史摘录的上限（字符）。
const MAX_TOTAL: usize = 30_000;
/// 已有档案给模型看的上限（字符）。
const MAX_EXISTING: usize = 8_000;
/// 副模型的输出额度。
const MAX_TOKENS: u32 = 3000;

const SYSTEM: &str = "\
你在给一个程序员建立「个人档案」的初稿。输入有三部分：系统里能查到的个人数据、\
历史对话里用户亲口说过的话、已有的档案（可能为空）。

目标不是写总结，而是建立一份以后每次对话都要照着做的底稿：
- profile.md 画像：他是谁 —— 角色、技术栈、常用项目、长期方向。只写能核实的，不写评价。
- preferences.md 偏好：怎么跟他协作 —— 表达方式、常用工具链、提交与测试习惯。
- feedback.md 纠正：历史里他明确纠正过的做法，以及以后怎么改。
- work.md 手头的事：最近在做什么项目、定了什么。项目用 [名字] 标出来。

规矩：
- 这是初稿，宁少勿多：先建立能核实的骨架，细节留给以后从日记里慢慢补。
- 每条必须带出处：系统数据写 ^m:system；历史对话写 ^m:<输入里那个会话 id>。\
  合并几条时把锚点都带上。
- 不要从一句话推断太多：一句「帮我改个 bug」不能推出「用户是后端」。
- 不写一次性的任务细节、不写猜测、不写密钥凭据；不写「用户希望……」这种转述口吻。
- 一条一行，不超过 80 个字。已有条目默认保留，除非明显过时。
- 每个文件输出完整正文（不含标题）。没有内容就给空数组；没提到的文件保持原样。

只回一个 JSON 对象，不要代码块、不要解释：
{\"files\": {\"profile.md\": [\"… ^m:system\"], \"preferences.md\": [], \"feedback.md\": [], \"work.md\": []}}";

/// 一条历史会话摘出来的用户原话。
struct History {
    id: String,
    day: String,
    project: String,
    lines: Vec<String>,
}

/// 建初稿。返回写进了哪些文件、各多少条。
pub async fn run(shell: &std::sync::Arc<AppShell>) -> Result<Summary, String> {
    // 旧记忆表里的条目先原样搬进档案（带 `^m:<id>` 出处）。搬完模型在「已有档案」
    // 里看得到它们，可以合并、改写；不搬的话这些知识只留在旧表里，注入时和档案
    // 各说一遍。
    if let Err(e) = migrate_old(shell) {
        tracing::warn!(error = %e, "档案：旧记忆迁移失败，接着用历史初始化");
    }
    let facts = system_facts(shell);
    let history = history_excerpts();
    if facts.is_empty() && history.is_empty() {
        return Err("没有可用的历史对话或个人数据".into());
    }
    let existing: BTreeMap<&'static str, String> = DOMAINS
        .iter()
        .map(|d| (d.file, read_file(d.file).unwrap_or_default()))
        .collect();
    let (provider, model) = crate::diary::distill::helper(shell)?;
    let answer = ask_with(
        &*provider,
        &model,
        SYSTEM,
        prompt(&facts, &history, &existing),
        MAX_TOKENS,
    )
    .await?;
    let (files, dropped) = consolidate::parse(&answer)?;
    if files.is_empty() {
        return Err("整理模型没有给出可用的条目".into());
    }
    let mut summary = Summary {
        dropped,
        ..Default::default()
    };
    for (name, lines) in files {
        let old = fact_lines(
            existing
                .get(name.as_str())
                .map(String::as_str)
                .unwrap_or(""),
        );
        if old == lines {
            continue;
        }
        let n = write_file(&name, &lines)?;
        summary.files.push(FileChange {
            file: name,
            lines: n,
        });
    }
    Ok(summary)
}

/// 旧记忆表里的条目怎么落到四个文件。
fn old_lines(memories: &[crate::assistant::memory::Memory]) -> Vec<(&'static str, String)> {
    use crate::assistant::memory::Kind;
    let mut out = Vec::new();
    for m in memories {
        let file = match m.kind {
            Kind::Prefer => "preferences.md",
            Kind::Pitfall | Kind::Fact => "work.md",
        };
        let project = m
            .project
            .as_deref()
            .and_then(|p| Path::new(p).file_name())
            .map(|s| s.to_string_lossy().to_string())
            .filter(|s| !s.is_empty());
        let text = match project {
            Some(p) => format!("[{p}] {}", m.text),
            None => m.text.clone(),
        };
        out.push((file, format!("{text} ^m:{}", m.id)));
    }
    out
}

/// 把旧记忆原样搬进档案。同一条（去掉锚点后文本相同）已经在了就跳过。
fn migrate_old(shell: &AppShell) -> Result<(), String> {
    let memories = shell.assistant.read(|s| s.memories.clone());
    if memories.is_empty() {
        return Ok(());
    }
    let mut by_file: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
    for d in DOMAINS {
        by_file.insert(d.file, fact_lines(&read_file(d.file).unwrap_or_default()));
    }
    for (file, line) in old_lines(&memories) {
        let lines = by_file.entry(file).or_default();
        if lines
            .iter()
            .any(|l| super::strip_anchors(l) == super::strip_anchors(&line))
        {
            continue;
        }
        lines.push(line);
    }
    for (file, lines) in by_file {
        write_file(file, &lines)?;
    }
    Ok(())
}

/// 初始化会话的 id 前缀。`session/turn.rs` 按它认出「这条会话可以写档案」。
pub const SESSION_PREFIX: &str = "memory-init-";

/// 开一条真实会话来建立档案。返回会话 id，界面切过去让用户看着它做。
///
/// 为什么不再走一次隐藏的单轮调用：它要求模型一口气回一个完整 JSON，遇到推理型
/// 模型把额度全花在思考上就只剩「模型没有给出回答」；而且历史一多，一次请求里
/// 塞不下也改不动。开成会话之后，模型能先用 `memory_archive list/read` 看现状、
/// 再分文件写，失败了还能自己重试。
pub fn start_chat(shell: &std::sync::Arc<AppShell>) -> Result<String, String> {
    if let Err(e) = migrate_old(shell) {
        tracing::warn!(error = %e, "档案：旧记忆迁移失败，接着用历史初始化");
    }
    let facts = system_facts(shell);
    let history = history_excerpts();
    if facts.is_empty() && history.is_empty() {
        return Err("没有可用的历史对话或个人数据".into());
    }
    let task = task_text(&facts, &history);
    // 工作目录放在家目录：档案与会话都在它下面，模型用绝对路径也走得通。
    let cwd = crate::paths::home_dir().unwrap_or_else(crate::paths::app_home);
    let id = format!("{SESSION_PREFIX}{}", crate::protocol::now_ms());
    let started = crate::session::start_session(
        shell.clone(),
        crate::session::SessionOptions {
            cwd,
            model: None,
            resume_latest: false,
            resume_id: None,
            new_id: Some(id.clone()),
            title: Some("建立个人档案".into()),
        },
    )
    .map_err(|e| e.to_string())?;
    if !shell.send(
        &started.handle.id,
        crate::protocol::Command::SendPrompt {
            text: task,
            id: None,
            interject: false,
        },
    ) {
        return Err("初始化会话刚起来就退出了".into());
    }
    Ok(id)
}

/// 开给模型的任务书：步骤、四个文件的口径、系统数据与历史摘录。
fn task_text(facts: &[String], history: &[History]) -> String {
    let mut s = String::from(
        "你要在这个会话里建立我的个人档案。这不是普通问答：用 memory_archive 工具把结果写进四个文件，\
         最后再用一段话汇报你写了什么。\n\n\
         ## 步骤\n\
         1. 先 memory_archive list，再 read 四个文件，了解已有内容；已有条目默认保留。\n\
         2. 从下面的系统数据和历史对话里提炼能核实的东西。不要从一句话推断太多：一句「帮我改个 bug」\
         不能推出「用户是后端」。\n\
         3. 用 memory_archive write 写出每个文件的**完整正文**。每行必须以出处结尾：\
         系统数据用 ^m:system，历史对话用 ^m:<下面那个会话 id>。没有出处的行会被工具丢掉。\n\
         4. 最后汇报：每个文件多少条，合并 / 删掉了什么。\n\n\
         ## 文件口径\n\
         - profile.md 画像：我是谁 —— 角色、技术栈、常用项目、长期方向。写可核对的描述，不写评价。\n\
         - preferences.md 偏好：怎么跟我协作 —— 表达方式、工具链、提交与测试习惯。\n\
         - feedback.md 纠正：历史上我明确纠正过的做法，以及以后怎么改。\n\
         - work.md 手头的事：最近在做什么项目、定了什么。项目用 [名字] 标出来。\n\n\
         这是初稿，宁少勿多；细节留给以后从日记里慢慢补。\n\n\
         ## 系统与个人数据（出处 ^m:system）\n\n",
    );
    for f in facts {
        s.push_str("- ");
        s.push_str(f);
        s.push('\n');
    }
    s.push_str("\n## 历史对话里用户说过的话（出处写 ^m:<会话 id>）\n\n");
    for h in history {
        s.push_str(&format!("### ^m:{}（{}，{}）\n", h.id, h.day, h.project));
        for l in &h.lines {
            s.push_str("- ");
            s.push_str(l);
            s.push('\n');
        }
        s.push('\n');
    }
    s.push_str("做完之后用一段话告诉我每个文件写了多少条。\n");
    s
}

/// 拼给模型的用户消息。
fn prompt(
    facts: &[String],
    history: &[History],
    existing: &BTreeMap<&'static str, String>,
) -> String {
    let mut s = String::from("## 已有档案\n\n");
    for d in DOMAINS {
        s.push_str(&format!("### {}（{}）\n", d.title, d.file));
        let text = existing.get(d.file).map(String::as_str).unwrap_or("");
        let lines = fact_lines(text);
        if lines.is_empty() {
            s.push_str("（空）\n");
        } else {
            let mut used = 0;
            for l in lines {
                // 四个文件平分额度：已有档案再长也不能把历史挤掉。
                if used + l.chars().count() > MAX_EXISTING / DOMAINS.len() {
                    break;
                }
                used += l.chars().count();
                s.push_str("- ");
                s.push_str(&l);
                s.push('\n');
            }
        }
        s.push('\n');
    }

    s.push_str("## 系统与个人数据（出处一律写 ^m:system）\n\n");
    for f in facts {
        s.push_str("- ");
        s.push_str(f);
        s.push('\n');
    }

    s.push_str("\n## 历史对话里用户说过的话\n\n");
    for h in history {
        s.push_str(&format!("### ^m:{}（{}，{}）\n", h.id, h.day, h.project));
        for l in &h.lines {
            s.push_str("- ");
            s.push_str(l);
            s.push('\n');
        }
        s.push('\n');
    }
    s.push_str("只回 JSON。\n");
    s
}

/// 本机能查到的个人数据。全部是技术事实，不含邮箱、令牌之类的凭据。
fn system_facts(shell: &AppShell) -> Vec<String> {
    let mut out = vec![format!(
        "系统：{} / {}",
        crate::platform::os_label(),
        std::env::consts::ARCH
    )];
    let sh = crate::platform::detect_shell();
    out.push(format!("shell：{}", sh.program.display()));

    let app = crate::app_settings::AppSettings::load();
    out.push(format!("界面语言：{}；主题：{}", app.locale, app.theme));

    let config = shell.config.load_full();
    out.push(format!("默认模型：{}", config.agent.model));
    if let Some(f) = config
        .agent
        .fast_model
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        out.push(format!("快速模型：{f}"));
    }

    for (bin, args) in [
        ("bun", &["--version"][..]),
        ("node", &["--version"][..]),
        ("rustc", &["--version"][..]),
        ("python3", &["--version"][..]),
    ] {
        if let Some(v) = run_cmd(bin, args) {
            out.push(format!("{bin}：{v}"));
        }
    }
    if let Some(name) = run_cmd("git", &["config", "--global", "user.name"]) {
        out.push(format!("git 用户名：{name}"));
    }

    // 常去的项目目录：从最近的会话里取，只留目录名。
    let mut projects: Vec<String> = Vec::new();
    for e in carter::session::list(Path::new("."), true).iter().take(60) {
        if crate::assistant::supervise::is_session(&e.meta.id)
            || crate::assistant::push::is_session(&e.meta.id)
        {
            continue;
        }
        let Some(name) = Path::new(&e.meta.cwd).file_name() else {
            continue;
        };
        let name = name.to_string_lossy().to_string();
        if !name.is_empty() && !projects.contains(&name) {
            projects.push(name);
        }
        if projects.len() >= 6 {
            break;
        }
    }
    if !projects.is_empty() {
        out.push(format!("常去的项目目录：{}", projects.join("、")));
    }
    out
}

/// 跑一条命令，取第一行。失败、空输出都返回 `None`。
fn run_cmd(bin: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(bin).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().next()?.trim();
    (!line.is_empty()).then(|| clip(line, 80))
}

/// 从最近的会话里摘用户亲口说过的话。汇报、事件、后台通知都不算。
fn history_excerpts() -> Vec<History> {
    let mut entries = carter::session::list(Path::new("."), true);
    entries.sort_by_key(|e| std::cmp::Reverse(mtime(&e.path)));
    let mut out = Vec::new();
    let mut total = 0usize;
    for e in entries.into_iter().take(MAX_SESSIONS) {
        if crate::assistant::supervise::is_session(&e.meta.id)
            || crate::assistant::push::is_session(&e.meta.id)
        {
            continue;
        }
        let Ok((thread, meta)) = carter::session::load(&e) else {
            continue;
        };
        let mut lines: Vec<String> = Vec::new();
        for m in thread.messages.iter().filter(|m| m.role == Role::User) {
            let text = text_of(m);
            let text = text.trim();
            if text.is_empty() || injected(text) {
                continue;
            }
            let text = clip(text, MAX_TEXT);
            if lines.iter().any(|l| l == &text) {
                continue;
            }
            total += text.chars().count();
            lines.push(text);
            if lines.len() >= MAX_MSGS || total >= MAX_TOTAL {
                break;
            }
        }
        if !lines.is_empty() {
            out.push(History {
                id: meta.id.clone(),
                day: crate::diary::day_of(meta.created_at),
                project: Path::new(&meta.cwd)
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default(),
                lines,
            });
        }
        if total >= MAX_TOTAL {
            break;
        }
    }
    out
}

fn mtime(path: &Path) -> u64 {
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn text_of(m: &WireMessage) -> String {
    m.content
        .iter()
        .filter_map(|b| match b {
            Block::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn injected(text: &str) -> bool {
    crate::assistant::is_injected(text)
        || text.starts_with(carter::tools::DONE_MARK)
        || text.starts_with(crate::peers::PEER_MARK)
        || text.starts_with(carter::goal::CONTINUE_PROMPT)
}

fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prompt_marks_system_facts_and_each_session_with_an_anchor() {
        let facts = vec!["系统：macOS / aarch64".to_string()];
        let history = vec![History {
            id: "abc123".into(),
            day: "2026-12-10".into(),
            project: "carter-app".into(),
            lines: vec!["以后提交信息用中文".into()],
        }];
        let existing = BTreeMap::new();
        let p = prompt(&facts, &history, &existing);
        assert!(p.contains("系统与个人数据（出处一律写 ^m:system）"));
        assert!(p.contains("### ^m:abc123（2026-12-10，carter-app）"));
        assert!(p.contains("- 以后提交信息用中文"));
        assert!(p.contains("（空）"));
    }

    #[test]
    fn clips_long_lines() {
        assert_eq!(clip("  短  ", 10), "短");
        assert_eq!(clip(&"长".repeat(20), 5), "长长长长长…");
    }

    #[test]
    fn old_memories_land_in_the_right_files_with_their_ids() {
        use crate::assistant::memory::{Audience, Kind, Memory};
        let mem = |id: &str, kind: Kind, text: &str, project: Option<&str>| Memory {
            id: id.into(),
            text: text.into(),
            source: String::new(),
            kind,
            audience: Audience::default(),
            project: project.map(str::to_string),
            confidence: 100,
            evidence: Vec::new(),
            created_at: 0,
            updated_at: 0,
        };
        let rows = old_lines(&[
            mem("m1", Kind::Prefer, "回复用中文。", None),
            mem(
                "m2",
                Kind::Pitfall,
                "打包偶发哈希不匹配。",
                Some("/w/carter-app"),
            ),
        ]);
        assert_eq!(
            rows[0],
            ("preferences.md", "回复用中文。 ^m:m1".to_string())
        );
        assert_eq!(
            rows[1],
            (
                "work.md",
                "[carter-app] 打包偶发哈希不匹配。 ^m:m2".to_string()
            )
        );
    }
}
