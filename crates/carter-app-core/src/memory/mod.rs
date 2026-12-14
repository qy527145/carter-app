//! 个人档案：按领域分目录、一篇一个主题的 Markdown 记忆。
//!
//! ## 三层
//!
//! ```text
//! 会话原话  →  日记（按天、只追加、不进上下文）  →  档案（按领域成篇、每轮注入）
//! ```
//!
//! 日记是原料，档案是成品。整理器只读日记（不重读会话），把一段时间里反复出现的
//! 事合并、去重、淘汰，写成几篇文章。判断发生在这一层，而不是「用户说出口的那一
//! 刻」—— 那时没有一整天的视野。
//!
//! ## 目录
//!
//! ```text
//! ~/.carter-app/memory/
//! ├── profile/        画像
//! ├── preferences/    偏好
//! ├── feedback/       纠正
//! ├── work/           手头的事
//! └── state.json      整理进度
//! ```
//!
//! 每个目录里可以有多篇 `.md`，一篇一个主题，正文是自然语言：短段落 + 必要的列表，
//! 讲清条件、做法与为什么。刻意不再「一条一行、带锚点」—— 那种格式写出来的就是
//! 流水账：每条单独成立，却没有合并，也没有取舍发生的地方。
//!
//! ## 写入不用专用工具
//!
//! 建立档案、整理记忆都是普通会话，用 `write_file` / `bash` 直接改这些文件。本模块
//! 只做三件事：给界面列目录、给每轮拼注入、管整理进度。工具越专，格式就越被工具
//! 的 schema 绑架（上一版就是这样被压成一行一条的）。

pub mod bootstrap;
pub mod consolidate;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// 一个领域：一个目录，下面可以有多篇文章。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Domain {
    /// 目录名，也是旧版单文件的文件名（迁移时用）。
    pub dir: &'static str,
    pub title: &'static str,
    pub hint: &'static str,
}

/// 个人档案的四个领域。顺序就是界面上与提示词里的顺序。
pub const DOMAINS: &[Domain] = &[
    Domain {
        dir: "profile",
        title: "画像",
        hint: "我是谁：身份、技术定位、在推进的方向、协作风格",
    },
    Domain {
        dir: "preferences",
        title: "偏好",
        hint: "怎么跟我协作：表达、工具链、提交与测试、什么时候别打扰",
    },
    Domain {
        dir: "feedback",
        title: "纠正",
        hint: "我纠正过的做法：错在哪、以后怎么做",
    },
    Domain {
        dir: "work",
        title: "手头的事",
        hint: "按项目成篇：在做、已定、卡住、放弃",
    },
];

/// 领域目录里的一篇。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Doc {
    /// 文件名（不含目录）。
    pub file: String,
    /// 文章标题：正文第一个 `# ` 标题，没有就用文件名。
    pub title: String,
    /// 正文字数（不含标题行）。
    pub chars: usize,
    /// 列表上的一行预览。
    pub preview: String,
}

/// 一个领域目录的概览。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MemoryDomain {
    pub dir: String,
    pub title: String,
    pub hint: String,
    /// 这个目录下全部文章的字数合计。
    pub chars: usize,
    pub docs: Vec<Doc>,
}

/// 整理进度：已经整理到哪一天（`""` = 还没整理过）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub last_day: String,
}

/// 档案根目录：`~/.carter-app/memory/`。
pub fn dir() -> PathBuf {
    crate::paths::app_home().join("memory")
}

/// 文件名认识就返回那个领域。
pub fn domain_of(dir: &str) -> Option<&'static Domain> {
    DOMAINS.iter().find(|d| d.dir == dir)
}

/// 列四个领域目录。目录不存在也算一条（界面显示为空）。
pub fn list() -> Vec<MemoryDomain> {
    migrate_layout();
    list_at(&dir())
}

fn list_at(root: &Path) -> Vec<MemoryDomain> {
    DOMAINS
        .iter()
        .map(|d| {
            let docs: Vec<Doc> = docs_in(root, d)
                .iter()
                .map(|p| {
                    let text = std::fs::read_to_string(p).unwrap_or_default();
                    let file = p
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_default();
                    doc_view(&file, &text)
                })
                .collect();
            MemoryDomain {
                dir: d.dir.to_string(),
                title: d.title.to_string(),
                hint: d.hint.to_string(),
                chars: docs.iter().map(|d| d.chars).sum(),
                docs,
            }
        })
        .collect()
}

/// 读一篇文章。文件名必须是该目录下直接的 `.md` —— 不允许 `..`、不允许跨目录。
pub fn read_doc(domain: &str, file: &str) -> Result<String, String> {
    read_doc_at(&dir(), domain, file)
}

fn read_doc_at(root: &Path, domain: &str, file: &str) -> Result<String, String> {
    domain_of(domain).ok_or_else(|| format!("不认识的领域：{domain}"))?;
    let file = check_file(file)?;
    std::fs::read_to_string(root.join(domain).join(file))
        .map_err(|e| format!("读不到 {domain}/{file}：{e}"))
}

/// 写一篇文章。建档案 / 迁移用；平时由会话里的通用文件工具写。
pub fn write_doc(domain: &str, file: &str, body: &str) -> Result<(), String> {
    write_doc_at(&dir(), domain, file, body)
}

fn write_doc_at(root: &Path, domain: &str, file: &str, body: &str) -> Result<(), String> {
    domain_of(domain).ok_or_else(|| format!("不认识的领域：{domain}"))?;
    let file = check_file(file)?;
    let d = root.join(domain);
    std::fs::create_dir_all(&d).map_err(|e| format!("建档案目录失败：{e}"))?;
    let path = d.join(file);
    let tmp = path.with_extension("md.tmp");
    std::fs::write(&tmp, body).map_err(|e| format!("写档案失败：{e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("写档案失败：{e}"))
}

/// 文件名是否安全：只认本目录下的 `.md`，挡住路径穿越与隐藏文件。
fn check_file(file: &str) -> Result<&str, String> {
    let ok = !file.is_empty()
        && file.ends_with(".md")
        && !file.starts_with('.')
        && !file.contains(['/', '\\', '\0']);
    if !ok {
        return Err(format!("文件名不合法：{file}"));
    }
    Ok(file)
}

/// 某个领域目录下的文章，按文件名排。
fn docs_in(root: &Path, d: &Domain) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(root.join(d.dir))
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && p.extension().map(|x| x == "md").unwrap_or(false)
                        && !p
                            .file_name()
                            .map(|n| n.to_string_lossy().starts_with('.'))
                            .unwrap_or(true)
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// 一篇的标题：正文第一个 `# `；没有就用文件名去掉 `.md`。
fn doc_title(text: &str, file: &str) -> String {
    for line in text.lines() {
        if let Some(t) = line.trim().strip_prefix("# ") {
            let t = t.trim();
            if !t.is_empty() {
                return t.to_string();
            }
        }
    }
    file.strip_suffix(".md").unwrap_or(file).to_string()
}

/// 去掉正文开头的标题行与随后的空行。
fn strip_title(text: &str) -> String {
    let mut lines = text.lines().peekable();
    if lines.peek().is_some_and(|l| l.trim().starts_with("# ")) {
        lines.next();
    }
    let rest: Vec<&str> = lines.collect();
    let joined = rest.join("\n");
    joined.trim_start_matches('\n').trim_end().to_string()
}

fn doc_view(file: &str, text: &str) -> Doc {
    let body = strip_title(text);
    Doc {
        file: file.to_string(),
        title: doc_title(text, file),
        chars: body.chars().count(),
        preview: body
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#'))
            .map(plain)
            .map(|l| l.chars().take(80).collect())
            .unwrap_or_default(),
    }
}

/// 列表预览用的一行纯文本：去掉列表符号和行内 Markdown 记号，别让 `**…**` 跑到界面上。
fn plain(line: &str) -> String {
    line.trim_start_matches(['-', '>', '#', ' '])
        .replace("**", "")
        .replace("__", "")
        .replace('`', "")
        .trim()
        .to_string()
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
        Surface::Chat => &["profile", "preferences", "feedback", "work"],
        Surface::Ticket => &["preferences", "feedback", "work"],
    }
}

/// 档案里任何一篇文章提到过这段文字吗。旧记忆表与档案去重用。
pub fn mentions(text: &str) -> bool {
    mentions_at(&dir(), text)
}

fn mentions_at(root: &Path, text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return false;
    }
    DOMAINS.iter().any(|d| {
        docs_in(root, d)
            .iter()
            .any(|p| std::fs::read_to_string(p).is_ok_and(|s| s.contains(t)))
    })
}

/// 给某一面拼的记忆段。没有档案时返回空串 —— 不给每条会话加空标题。
pub fn inject(surface: Surface) -> String {
    // 每次注入前顺手确认布局：旧版四个根文件只在第一次启动时搬一次，之后是几次 stat。
    migrate_layout();
    inject_at(&dir(), surface)
}

fn inject_at(root: &Path, surface: Surface) -> String {
    let names = domains_for(surface);
    let mut body = String::new();
    let mut used = 0usize;
    for (i, name) in names.iter().enumerate() {
        let Some(d) = domain_of(name) else { continue };
        let left = INJECT_BUDGET.saturating_sub(used);
        // 按剩余领域数均分：排在后面的领域不会因为前面的画像写得长就整段消失。
        let cap = left / (names.len() - i).max(1);
        let section = domain_section(root, d, cap);
        if section.is_empty() {
            continue;
        }
        used += section.chars().count();
        body.push_str(&section);
        body.push('\n');
    }
    if body.is_empty() {
        return String::new();
    }
    let intro = match surface {
        Surface::Chat => {
            "## 记住的事\n\n下面是从以前日记里整理出来的档案：我是谁、怎么跟我协作、\
             被纠正过什么、手头在做什么。它只是背景；和用户当场说的话冲突时，以当场说的为准。\n\n"
        }
        Surface::Ticket => {
            "## 记住的事\n\n下面是从以前日记里整理出来的做事方式与本项目的事实。\
             它们与上面的任务书同样有效；和这次任务里用户的话冲突时，以这次的话为准。\n\n"
        }
    };
    format!("{intro}{body}")
}

/// 一个领域目录拼成一段。预算按行截，不从一行中间断。
fn domain_section(root: &Path, d: &Domain, cap: usize) -> String {
    let head = format!("### {}\n\n", d.title);
    if head.chars().count() >= cap {
        return String::new();
    }
    let mut out = String::new();
    let mut used = head.chars().count();
    for path in docs_in(root, d) {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let body = strip_title(&text);
        if body.is_empty() {
            continue;
        }
        let file = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let mut chunk = format!("#### {}\n\n", doc_title(&text, &file));
        let mut added = 0usize;
        for line in body.lines() {
            let line = format!("{line}\n");
            if used + chunk.chars().count() + line.chars().count() > cap {
                break;
            }
            chunk.push_str(&line);
            added += 1;
        }
        if added == 0 {
            continue;
        }
        chunk.push('\n');
        used += chunk.chars().count();
        out.push_str(&chunk);
    }
    if out.is_empty() {
        return String::new();
    }
    format!("{head}{out}")
}

/// 把旧版根目录下的 `<领域>.md` 搬进 `<领域>/旧记忆.md`。
///
/// 上一版是四个固定文件，内容一条一行；这里只搬位置，不改内容 —— 怎么合并由下一次
/// 整理去判断。每次启动调用，已经是新布局时只是几次 stat。
pub fn migrate_layout() {
    migrate_layout_at(&dir());
}

fn migrate_layout_at(root: &Path) {
    for d in DOMAINS {
        let old = root.join(format!("{}.md", d.dir));
        if !old.is_file() {
            continue;
        }
        let dest_dir = root.join(d.dir);
        if std::fs::create_dir_all(&dest_dir).is_err() {
            continue;
        }
        let dest = dest_dir.join("旧记忆.md");
        let text = std::fs::read_to_string(&old).unwrap_or_default();
        let body = strip_title(&text);
        if dest.exists() {
            let mut merged = std::fs::read_to_string(&dest).unwrap_or_default();
            if !merged.ends_with('\n') {
                merged.push('\n');
            }
            merged.push('\n');
            merged.push_str(&body);
            let _ = std::fs::write(&dest, merged);
        } else {
            let _ = std::fs::write(&dest, format!("# 旧记忆\n\n{body}\n"));
        }
        let _ = std::fs::remove_file(&old);
    }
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

/// 整理与初始化共用的准入标准。两个入口引用同一份，口径才不会各说各的。
pub const QUALITY: &str = "\
## 什么值得写

判据只有一条：**下一次对话里，这段内容能不能改变你的做法、说法或判断**。\
答不上来就删掉，宁可整篇不写。空档案比写满流水账有用。

值得写：
- 长期成立的偏好与边界，尤其带条件和例外的（什么情况适用、什么情况不适用）。
- 反复出现的做事方式：怎么验证、怎么交付、怎么汇报、什么时候坚持要证据。
- 被纠正过的错误：错在哪、正确的做法、为什么；有具体例子更好。
- 在推进的事与已经定下的决定；放弃的方案也留一句，免得以后再提。
- 稳定的事实：身份、设备、技术栈、项目结构。

不要写：
- 一次性的：某次命令的参数、临时目录、报错原文、当天改了哪些文件。
- 过程叙述：谁先说了什么、助手回了几轮、任务跑到第几步。
- 「用户说 / 用户要求」式的转述 —— 直接写成结论。
- 没有依据的推断；拿不准就写「未确认」，或者不写。
- 客套话、评价、读书笔记式的感想。
";

/// 整理与初始化共用的写法。重点是「成篇」而不是「成条」。
pub const SHAPE: &str = "\
## 怎么写

- 一个领域一个目录，目录下**一篇一个主题**。文件名说清主题（`提交与测试.md`、\
  `carter-app.md`），不要日期、不要编号 —— 记忆不是日志。只有确实是新主题才新建文件。
- 每篇第一行 `# 标题`，正文用 `##` 分小节；一篇只讲一件事时可以不分。
- 自然语言写，短段落为主，必要处用列表。每段讲清：条件 → 做法 → 为什么。
- 信息密度高：一句里有一件事，不铺垫、不重复、不解释常识。
- 一篇 300–800 字。写不满 200 字说明这个主题还不值得单独成篇，并进别的文章；\
  超过 1000 字就按主题拆开。
- 新信息优先并进已有文章：改写相关段落，而不是在文件末尾追加。
- 被推翻、过时的内容就删掉或改写，不要留「以前是这样」的残渣。
";

#[cfg(test)]
mod tests;
