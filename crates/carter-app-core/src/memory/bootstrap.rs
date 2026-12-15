//! 初始化：从系统信息与历史对话建立第一版个人档案。
//!
//! 整理器只能看见「日记写出来之后」的事；刚装好应用时档案是空的。这里补一次
//! 冷启动：读本机能查到的个人数据（系统、shell、工具链、默认模型、常去的项目）
//! 和已有会话里用户亲口说过的话，让模型写出四个领域目录的初稿。
//!
//! 走一条真实会话，而不是一次隐藏的单轮调用：一条会话能先列目录、逐篇读、分文件写，
//! 写错了自己重试；用户也能在旁边看着。它用的就是通用文件工具 —— 没有为记忆再做
//! 一套读写工具。
//!
//! 只在用户点「从历史初始化」时跑，不在启动时自动跑：它要扫几十条历史会话，花一次
//! 模型调用，而且用户应该知道这件事发生了。

use std::collections::BTreeMap;
use std::path::Path;

use llm_adapt_core::{Block, Role, WireMessage};

use crate::shell::AppShell;

/// 最多扫几条历史会话。
const MAX_SESSIONS: usize = 30;
/// 每条会话最多取几句用户的话。
const MAX_MSGS: usize = 15;
/// 一句最多多长（字符）。
const MAX_TEXT: usize = 300;
/// 全部历史摘录的上限（字符）。
const MAX_TOTAL: usize = 30_000;

/// 一条历史会话摘出来的用户原话。
struct History {
    id: String,
    day: String,
    project: String,
    lines: Vec<String>,
}

/// 旧记忆表里的条目怎么落到领域目录。上一版的条目一条一行，搬进 `旧记忆.md` 等
/// 会话把它们改写成文章。
fn old_lines(memories: &[crate::assistant::memory::Memory]) -> Vec<(&'static str, String)> {
    use crate::assistant::memory::Kind;
    let mut out = Vec::new();
    for m in memories {
        let dir = match m.kind {
            Kind::Prefer => "preferences",
            Kind::Pitfall | Kind::Fact => "work",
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
        out.push((dir, format!("{text} ^m:{}", m.id)));
    }
    out
}

/// 把旧记忆原样搬进对应领域的 `旧记忆.md`。档案里已经提到过的不再搬第二次。
fn migrate_old(shell: &AppShell) -> Result<(), String> {
    let memories = shell.assistant.read(|s| s.memories.clone());
    if memories.is_empty() {
        return Ok(());
    }
    let mut by_dir: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
    for (dir, line) in old_lines(&memories) {
        if crate::memory::mentions(&line) {
            continue;
        }
        by_dir.entry(dir).or_default().push(line);
    }
    for (dir, lines) in by_dir {
        let mut body = crate::memory::read_doc(dir, "旧记忆.md").unwrap_or_else(|_| {
            String::from("# 旧记忆\n\n这些是上一版一条一行的旧记录，整理时能并进文章的就并进去，然后删掉这个文件。\n\n")
        });
        if !body.ends_with('\n') {
            body.push('\n');
        }
        for l in lines {
            body.push_str("- ");
            body.push_str(&l);
            body.push('\n');
        }
        crate::memory::write_doc(dir, "旧记忆.md", &body)?;
    }
    Ok(())
}

/// 初始化会话的 id 前缀。
pub const SESSION_PREFIX: &str = "memory-init-";

/// 开一条真实会话来建立档案。返回会话 id，界面切过去让用户看着它做。
pub fn start_chat(shell: &std::sync::Arc<AppShell>) -> Result<String, String> {
    crate::memory::migrate_layout();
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
    crate::session::start_task(shell.clone(), &id, "建立个人档案", cwd, task)?;
    Ok(id)
}

/// 开给模型的任务书：目录、怎么成篇、系统数据与历史摘录。
fn task_text(facts: &[String], history: &[History]) -> String {
    let root = crate::memory::dir();
    let mut s = String::new();
    s.push_str(
        "【建立个人档案】读本机的个人数据和最近的对话，写出第一版档案。\n\
         这不是普通问答：用普通的文件工具（`bash` / `read_file` / `write_file`）把结果写进\
         下面几个目录，最后用一段话汇报。\n\n",
    );
    s.push_str(&format!("档案目录：{}\n\n", root.display()));
    s.push_str("## 目录\n");
    for d in crate::memory::DOMAINS {
        s.push_str(&format!("- `{}/{}`：{}\n", root.display(), d.dir, d.hint));
    }
    s.push('\n');
    s.push_str(&format!(
        "## 步骤\n\
         1. 看现状：`find \"{}\" -name '*.md'`（或 `ls -R`），已有的文件逐个读完。\
         某个领域里可能有 `旧记忆.md` —— 上一版一条一行的旧记录，能并进文章的就并进去，\
         并完删掉该文件。已有内容默认保留，除非明显过时或与这次材料矛盾。\n",
        root.display()
    ));
    s.push_str(
        "2. 从下面的系统数据与历史对话里提炼能核实的东西。不要从一句话推断太多：一句\
         「帮我改个 bug」不能推出「用户是后端」。\n\
         3. 写：`mkdir -p` 后 `write_file` 覆盖整篇。一篇一个主题，第一行 `# 标题`，\
         正文用 `##` 分小节。\n\
         4. 自查：随机挑三段问「下一次对话会用上吗」，答不上来就删；别把历史原话\
         一条条抄进来，要写成结论。\n\
         5. 汇报：每个领域写了哪些文件、各多少字，合并或删掉了什么。\n\n",
    );
    s.push_str(crate::memory::QUALITY);
    s.push('\n');
    s.push_str(crate::memory::SHAPE);
    s.push('\n');
    s.push_str(
        "## 这次的边界\n\
         这是初稿：先建立能核实的骨架，细节留给以后从日记里慢慢补。宁可只有三五篇真的\
         有内容的文章，也不要四个目录塞满凑数的段落。\n\n",
    );
    s.push_str("## 系统与个人数据\n\n");
    for f in facts {
        s.push_str("- ");
        s.push_str(f);
        s.push('\n');
    }
    s.push_str("\n## 历史对话里用户说过的话\n\n");
    for h in history {
        s.push_str(&format!("### 会话 {}（{}，{}）\n", h.id, h.day, h.project));
        for l in &h.lines {
            s.push_str("- ");
            s.push_str(l);
            s.push('\n');
        }
        s.push('\n');
    }
    s.push_str("做完之后用一段话告诉我每个领域写了什么。\n");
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
    let out = crate::platform::command(bin).args(args).output().ok()?;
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
            let Some(text) = excerpt_of(m) else {
                continue;
            };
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

/// 一条历史消息能当材料用的话；不值得摘的返回 `None`。
///
/// 先剥掉界面写进消息的标记（`<carter-context>` 卡片、`<carter-quote>` 引文）：
/// 摘录是给模型当材料的，而卡片标签混在里面会被界面重新认成一张卡片 ——
/// 一次「建立个人档案」的消息顶上凭空多出一张「新建目标」，就是这么来的。
/// 剥完一个字不剩的消息（只摆了张卡片、没说别的话）直接跳过。
fn excerpt_of(m: &WireMessage) -> Option<String> {
    let text = crate::markup::strip(&text_of(m));
    let text = text.trim();
    if text.is_empty() || injected(text) {
        return None;
    }
    Some(clip(text, MAX_TEXT))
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
    fn the_task_text_names_the_dirs_and_carries_the_quality_bar() {
        let facts = vec!["系统：macOS / aarch64".to_string()];
        let history = vec![History {
            id: "abc123".into(),
            day: "2026-12-10".into(),
            project: "carter-app".into(),
            lines: vec!["以后提交信息用中文".into()],
        }];
        let p = task_text(&facts, &history);
        assert!(p.contains("档案目录："));
        for d in crate::memory::DOMAINS {
            assert!(p.contains(d.dir), "缺少领域目录 {}", d.dir);
        }
        assert!(p.contains("### 会话 abc123（2026-12-10，carter-app）"));
        assert!(p.contains("- 以后提交信息用中文"));
        assert!(p.contains("什么值得写"), "没有带上准入标准");
        assert!(p.contains("一篇一个主题"), "没有带上成篇的写法");
    }

    #[test]
    fn clips_long_lines() {
        assert_eq!(clip("  短  ", 10), "短");
        assert_eq!(clip(&"长".repeat(20), 5), "长长长长长…");
    }

    #[test]
    fn a_card_in_a_past_message_never_reaches_the_prompt() {
        // 历史里真实存在过的形态：「新建一个目标并创建几个测试用的任务」后面
        // 挂着一枚从团队页摆进输入框的卡片。摘进任务书后，界面会把这段标签
        // 重新解析成卡片，于是建档消息顶上凭空多出一张「新建目标」。
        let m = WireMessage::user_text(
            "新建一个目标并创建几个测试用的任务\n\
             <carter-context kind=\"goal\" title=\"新建目标\">\n\
             帮我在团队目录里建一个目标。\n\
             先把要做成什么说清楚。\n\
             </carter-context>",
        );
        assert_eq!(
            excerpt_of(&m).as_deref(),
            Some("新建一个目标并创建几个测试用的任务")
        );
    }

    #[test]
    fn a_message_that_only_carried_a_card_is_skipped() {
        let m = WireMessage::user_text(
            "<carter-context kind=\"board\" title=\"新建看板\">\n帮我建一块看板。\n</carter-context>",
        );
        assert_eq!(excerpt_of(&m), None, "摆张卡片就发出去的话不值得摘");
    }

    #[test]
    fn a_quote_in_a_past_message_keeps_the_words() {
        let m = WireMessage::user_text(
            "<carter-quote>\n这一段是他自己圈出来的\n</carter-quote>\n这段为什么这么写？",
        );
        let excerpt = excerpt_of(&m).unwrap();
        assert!(excerpt.contains("这一段是他自己圈出来的"));
        assert!(excerpt.contains("这段为什么这么写？"));
        assert!(!excerpt.contains("carter-quote"));
    }

    #[test]
    fn old_memories_land_in_the_right_dirs() {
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
        assert_eq!(rows[0], ("preferences", "回复用中文。 ^m:m1".to_string()));
        assert_eq!(
            rows[1],
            (
                "work",
                "[carter-app] 打包偶发哈希不匹配。 ^m:m2".to_string()
            )
        );
    }
}
