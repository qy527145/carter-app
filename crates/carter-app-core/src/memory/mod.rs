//! 个人档案：从日记里提炼出来的结论。
//!
//! ## 三层
//!
//! ```text
//! 会话原话  →  日记（按天、只追加、不进上下文）  →  档案（按领域、有出处、每轮可注入）
//! ```
//!
//! 日记是原料，档案是成品。整理器只读日记（不重读会话），把一段时间里反复出现的
//! 事合并、去重、淘汰，写成几个领域文件。判断发生在这一层，而不是「用户说出口的
//! 那一刻」—— 那时没有一整天的视野。
//!
//! ## 为什么是文件
//!
//! 可 diff、可手改、可回滚、可整份交给别人看。每一条事实都带着日记里的
//! `^s:<会话>#<轮次>` 锚点，顺着它能回到原话；没有锚点的行一律不收。
//!
//! ## 个人级，先不做项目级
//!
//! 四个领域都是「我」：我是谁、怎么跟我协作、被纠正过什么、手头在做什么。
//! 项目相关的条目先写在正文里（`[carter-app] …`），等这一层跑顺了再拆目录。

pub mod bootstrap;
pub mod consolidate;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// 一个领域文件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Domain {
    pub file: &'static str,
    pub title: &'static str,
    pub hint: &'static str,
}

/// 个人档案的四个领域。顺序就是界面上与提示词里的顺序。
pub const DOMAINS: &[Domain] = &[
    Domain {
        file: "profile.md",
        title: "画像",
        hint: "我是谁：角色、技术栈、当前在做什么",
    },
    Domain {
        file: "preferences.md",
        title: "偏好",
        hint: "怎么跟我协作：表达、工具链、节奏",
    },
    Domain {
        file: "feedback.md",
        title: "纠正",
        hint: "被纠正过的做法，以及以后怎么改",
    },
    Domain {
        file: "work.md",
        title: "手头的事",
        hint: "在做什么、定了什么；项目用 [名字] 标出来",
    },
];

/// 一个领域文件在列表里的概览。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MemoryFile {
    pub file: String,
    pub title: String,
    pub hint: String,
    /// 事实行数（`- ` 开头）。
    pub lines: usize,
    pub chars: usize,
    /// 第一条事实，列表上预览。
    pub preview: String,
}

/// 整理进度：已经整理到哪一天（`""` = 还没整理过）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub last_day: String,
}

/// 一次整理的账。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Summary {
    /// 这次读进了哪几天的日记。
    pub days: Vec<String>,
    /// 每个文件新增 / 改动了多少行（没变的文件不出现）。
    pub files: Vec<FileChange>,
    /// 被校验丢掉的模型输出行数（有锚点缺失、太长、重复）。
    pub dropped: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FileChange {
    pub file: String,
    pub lines: usize,
}

/// 档案目录：`~/.carter-app/memory/`。
pub fn dir() -> PathBuf {
    crate::paths::app_home().join("memory")
}

/// 领域文件对应的路径。界面「在文件夹里打开」用。
pub fn file_path(name: &str) -> PathBuf {
    dir().join(name)
}

/// 文件名认识就返回那个领域。
pub fn domain_of(name: &str) -> Option<&'static Domain> {
    DOMAINS.iter().find(|d| d.file == name)
}

/// 读一个领域文件的正文。不认识的文件名不读 —— 界面与提示词都只认 [`DOMAINS`]。
pub fn read_file(name: &str) -> Option<String> {
    read_file_at(&dir(), name)
}

fn read_file_at(root: &Path, name: &str) -> Option<String> {
    domain_of(name)?;
    std::fs::read_to_string(root.join(name)).ok()
}

/// 列表：四个领域各一行，没有文件也算一行（显示为空）。
pub fn list() -> Vec<MemoryFile> {
    list_at(&dir())
}

fn list_at(root: &Path) -> Vec<MemoryFile> {
    DOMAINS
        .iter()
        .map(|d| {
            let text = read_file_at(root, d.file).unwrap_or_default();
            let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("- ")).collect();
            MemoryFile {
                file: d.file.to_string(),
                title: d.title.to_string(),
                hint: d.hint.to_string(),
                lines: lines.len(),
                chars: text.chars().count(),
                preview: lines
                    .first()
                    .map(|l| l.trim_start_matches("- ").to_string())
                    .unwrap_or_default(),
            }
        })
        .collect()
}

/// 一个文件里的事实行（去掉 `- ` 与首尾空白）。
pub fn fact_lines(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| l.strip_prefix("- "))
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

/// 一行是否可收：必须带出处锚点（`^s:` 来自日记 / 会话，`^m:` 来自旧记忆迁移或初始化）。
pub fn has_anchor(line: &str) -> bool {
    line.contains("^s:") || line.contains("^m:")
}

/// 去掉行尾的出处锚点，只留下事实本身。去重时用：同一句话从不同日记得来，
/// 锚点不同。
pub fn strip_anchors(line: &str) -> String {
    line.split_whitespace()
        .filter(|w| !w.starts_with("^s:") && !w.starts_with("^m:"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// 档案往哪一层注入。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    /// 跟人说话的会话：主对话、助理对话。
    Chat,
    /// 派出去干活的工单：只带做事方式与项目事实，不带个人画像。
    Ticket,
}

/// 每轮注入的预算（字符）。档案再长也不挤占对话。
pub const INJECT_BUDGET: usize = 4000;

fn domains_for(surface: Surface) -> &'static [&'static str] {
    match surface {
        Surface::Chat => &["profile.md", "preferences.md", "feedback.md", "work.md"],
        Surface::Ticket => &["preferences.md", "feedback.md", "work.md"],
    }
}

/// 档案里全部事实（去掉锚点），给旧记忆表去重用。
pub fn fact_set() -> std::collections::HashSet<String> {
    fact_set_at(&dir())
}

fn fact_set_at(root: &Path) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    for d in DOMAINS {
        for l in fact_lines(&read_file_at(root, d.file).unwrap_or_default()) {
            out.insert(strip_anchors(&l));
        }
    }
    out
}

/// 给某一面拼的记忆段。没有档案时返回空串 —— 不给每条会话加空标题。
pub fn inject(surface: Surface) -> String {
    inject_at(&dir(), surface)
}

fn inject_at(root: &Path, surface: Surface) -> String {
    let mut body = String::new();
    let mut used = 0usize;
    for name in domains_for(surface) {
        let Some(d) = domain_of(name) else { continue };
        let lines = fact_lines(&read_file_at(root, name).unwrap_or_default());
        if lines.is_empty() {
            continue;
        }
        let mut section = format!("### {}\n\n", d.title);
        let mut n = 0;
        for l in lines {
            let line = format!("- {l}\n");
            if used + section.chars().count() + line.chars().count() > INJECT_BUDGET {
                break;
            }
            section.push_str(&line);
            used += line.chars().count();
            n += 1;
        }
        if n > 0 {
            body.push_str(&section);
            body.push('\n');
        }
        if used >= INJECT_BUDGET {
            break;
        }
    }
    if body.is_empty() {
        return String::new();
    }
    let intro = match surface {
        Surface::Chat => {
            "## 记住的事\n\n以下是从以前的日记里整理出来的个人档案：怎么做事、被纠正过什么、\
             手头在做什么。它只是背景；和用户当场说的话冲突时，以当场说的为准。\n\n"
        }
        Surface::Ticket => {
            "## 记住的事\n\n以下是从以前的日记里整理出来的做事方式与本项目的事实。\
             它们与上面的任务书同样有效；和这次任务里用户的话冲突时，以这次的话为准。\n\n"
        }
    };
    format!("{intro}{body}")
}

/// 整理器写回来的那一行能不能收。太长、没锚点都丢掉。
pub fn clean_line(raw: &str) -> Option<String> {
    let line = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let line = line.trim_start_matches("- ").trim();
    if line.is_empty() || line.chars().count() > 120 || !has_anchor(line) {
        return None;
    }
    Some(line.to_string())
}

/// 写一个领域文件。内容没变就不动；变了先留一份旧版。
///
/// 返回新增 / 改动后的总行数。`lines` 是事实正文（不带 `- `）。
pub fn write_file(name: &str, lines: &[String]) -> Result<usize, String> {
    write_file_at(&dir(), name, lines)
}

fn write_file_at(root: &Path, name: &str, lines: &[String]) -> Result<usize, String> {
    let Some(d) = domain_of(name) else {
        return Err(format!("不认识的档案文件：{name}"));
    };
    std::fs::create_dir_all(root).map_err(|e| format!("建档案目录失败：{e}"))?;
    let path = root.join(name);
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let mut body = format!("# {}\n\n", d.title);
    for l in lines {
        body.push_str("- ");
        body.push_str(l);
        body.push('\n');
    }
    if old == body {
        return Ok(lines.len());
    }
    if !old.trim().is_empty() {
        backup(root, name, &old)?;
    }
    let tmp = path.with_extension("md.tmp");
    std::fs::write(&tmp, &body).map_err(|e| format!("写档案失败：{e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("写档案失败：{e}"))?;
    Ok(lines.len())
}

/// 改之前留一份旧版，只留最近 5 份。整理器改坏文件时可以人工翻回来。
fn backup(root: &Path, name: &str, old: &str) -> Result<(), String> {
    let dir = root.join(".versions");
    std::fs::create_dir_all(&dir).map_err(|e| format!("建档案备份目录失败：{e}"))?;
    let stem = Path::new(name)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| name.to_string());
    let ts = crate::protocol::now_ms();
    let path = dir.join(format!("{stem}.{ts}.md"));
    std::fs::write(&path, old).map_err(|e| format!("备份档案失败：{e}"))?;
    // 只留最近 5 份：按文件名里的时间戳排序，早的删掉。
    let mut olds: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .map(|n| n.to_string_lossy().starts_with(&format!("{stem}.")))
                        .unwrap_or(false)
                })
                .collect()
        })
        .unwrap_or_default();
    olds.sort();
    while olds.len() > 5 {
        let oldest = olds.remove(0);
        let _ = std::fs::remove_file(oldest);
    }
    Ok(())
}

/// 读整理进度。文件坏了就当没整理过 —— 宁可重整理一次，也不要卡住。
pub fn load_state() -> State {
    load_state_at(&dir())
}

fn load_state_at(root: &Path) -> State {
    std::fs::read_to_string(root.join("state.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// 记下这次整理到哪一天。
pub fn save_state(state: &State) -> Result<(), String> {
    save_state_at(&dir(), state)
}

fn save_state_at(root: &Path, state: &State) -> Result<(), String> {
    std::fs::create_dir_all(root).map_err(|e| format!("建档案目录失败：{e}"))?;
    let json = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    std::fs::write(root.join("state.json"), json).map_err(|e| format!("写整理进度失败：{e}"))
}

#[cfg(test)]
mod tests;
