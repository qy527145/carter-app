//! 对话管理：列举、重命名、fork、删除、搜索、导出。
//!
//! carter 提供了 `session::{list, load, fork}` 与 `Recorder` / `RecordKind`，
//! 但**没有** rename / delete / search / export —— 那些由这里补。
//! 补的方式是复用 carter 的读写原语，而不是自己重写一遍文件格式：
//!
//! * 重命名 = 往会话文件追加一条 `RecordKind::Title`，与自动标题走的是同一条记录。
//! * fork = 直接调 `carter::session::fork`，它会把种子历史写成一个**自包含**的新文件
//!   并带上 `forked_from` 血缘，我们只负责把新 id 报出去。
//! * 删除 = 删文件（调用方要先关掉会话任务，见 src-tauri 的命令层）。

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use serde::Serialize;

use carter::provider::{Block, WireMessage};
use carter::session::{Record, RecordKind, Recorder, SessionEntry};

/// 会话列表项。字段与 `SessionMeta` 对齐，另加两个界面用得上的。
#[derive(Debug, Clone, Serialize)]
pub struct SessionRow {
    pub id: String,
    pub title: Option<String>,
    pub model: String,
    pub cwd: String,
    /// epoch 毫秒。
    pub created_at: u64,
    /// 从哪条会话 fork 来的。
    pub forked_from: Option<String>,
    /// 文件字节数。界面上用来判断「这条会话是不是已经很大了」。
    pub bytes: u64,
    /// 最后一次写入的时间（文件 mtime，epoch 毫秒）。
    ///
    /// 界面按它排「最近」，行上显示的也是它：续接一条老会话接着聊，`created_at` 不动，
    /// 只有这个会变，而用户心里的「这条会话是什么时候的」说的正是最后一次说话。
    /// 文件还没建出来（读不到 mtime）时退回 `created_at`。
    pub updated_at: u64,
    /// 会话记的工作目录现在还在不在。
    ///
    /// 会话文件存在 `~/.carter/projects/` 下，项目目录被删掉后它们照样列得出来；
    /// 界面据此把那一组标成「目录已不存在」，并禁掉「在此目录新建」。
    pub cwd_exists: bool,
}

/// 会话文件的最后写入时间（epoch 毫秒）。读不到（文件还没建出来）时退回创建时间。
///
/// 列表行与搜索结果都要用，且必须是同一个口径 —— 两处显示的时间不一样的话，
/// 用户会以为那是两种不同的东西。
fn updated_at_of(entry: &SessionEntry) -> u64 {
    std::fs::metadata(&entry.path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(entry.meta.created_at)
}

/// 会话**当前**用的模型：盘上最后一条 `SessionMeta` 记着的那个（见
/// `transcript::model_ref`）。carter 列出来的 `entry.meta` 只有建会话时文件头
/// 那一份，在对话里切过模型之后它是旧的。
fn current_model(entry: &SessionEntry) -> String {
    crate::transcript::model_ref(&entry.path).unwrap_or_else(|| entry.meta.model.clone())
}

fn row(entry: &SessionEntry) -> SessionRow {
    let meta = std::fs::metadata(&entry.path).ok();
    SessionRow {
        id: entry.meta.id.clone(),
        title: entry.meta.title.clone(),
        model: current_model(entry),
        cwd: entry.meta.cwd.clone(),
        created_at: entry.meta.created_at,
        forked_from: entry.meta.forked_from.clone(),
        updated_at: updated_at_of(entry),
        bytes: meta.map(|m| m.len()).unwrap_or(0),
        cwd_exists: Path::new(&entry.meta.cwd).is_dir(),
    }
}

/// 列举会话。`all = false` 只列当前目录，`true` 跨所有项目。
///
/// 按**最后一次写入**倒序。carter 那边给的是 `created_at` 倒序，续接一条老会话
/// 接着聊之后，它会一直钉在创建时的位置上 —— 而用户找的是「我刚才在弄的那个」。
pub fn list(cwd: &Path, all: bool) -> Vec<SessionRow> {
    let mut rows: Vec<SessionRow> = carter::session::list(cwd, all).iter().map(row).collect();
    // 值守是内部轮次，不是给用户翻的对话，侧栏不列；选题会话现在是老板要回候选、
    // 追问依据的对话，留在侧栏里。台账与面板照旧能看。
    rows.retain(|r| !crate::assistant::supervise::is_session(&r.id));
    rows.sort_by_key(|r| std::cmp::Reverse(r.updated_at));
    rows
}

/// 某个工作目录下全部会话的 id（按会话文件里记的 `cwd` 精确匹配）。
///
/// 按 `cwd` 字段而不是 `projects/<键>/` 目录来认：键是 cwd 的有损转写（`Kotei_Code`
/// 与 `Kotei-Code` 落在同一个键下），按目录删会误伤另一个项目。
pub fn ids_in(cwd: &str) -> Vec<String> {
    carter::session::list(Path::new("."), true)
        .into_iter()
        .filter(|e| e.meta.cwd == cwd)
        .map(|e| e.meta.id)
        .collect()
}

/// 按 id 找会话，**跨所有项目**。
///
/// 刻意不接受 cwd：会话 id 是 uuid，全局唯一，而界面上能点到的会话就应该能操作 ——
/// 包括那些属于别的目录的。让调用方传 cwd 只会引入「传错了目录所以找不到」这类
/// 沉默的失败。
fn find(id: &str) -> Option<SessionEntry> {
    // `all = true` 时 cwd 不参与，随便给一个。
    carter::session::list(Path::new("."), true)
        .into_iter()
        .find(|e| e.meta.id == id)
}

/// 给会话改标题。
///
/// 走「追加一条 Title 记录」而不是原地改文件头：会话文件是**追加写**的，
/// 原地改要先读全量再重写，中途失败就是一个半截文件。追加一条记录则是原子的，
/// 而且 `fold_file` 本来就按「后出现的 Title 覆盖先前的」来折叠。
pub fn rename(id: &str, title: &str) -> Result<(), String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("标题不能为空".into());
    }
    let entry = find(id).ok_or_else(|| format!("找不到会话 {id}"))?;
    // 文件还没建出来 = 这条会话一条消息都没有。`Recorder::open` 会把文件建出来，
    // 那样会得到一个只有 Title、没有 SessionMeta 的文件，fold 时读不出 meta，
    // 会话反而从列表里消失。
    if !entry.path.exists() {
        return Err("这条会话还没有任何消息，不需要命名".into());
    }
    let rec = Recorder::open(&entry.path).map_err(|e| format!("打开会话文件失败：{e}"))?;
    rec.record(RecordKind::Title {
        title: title.to_string(),
    });
    Ok(())
}

/// 会话当前的标题（盘上折叠后的结果）。会话还没落盘、读不出来都返回 `None`。
pub fn title_of(id: &str) -> Option<String> {
    find(id).and_then(|e| e.meta.title)
}

/// 自动标题能不能写：**已经有名字就不能**。
///
/// 起标题是几百毫秒前发起的模型调用（跑在另一条任务上），结果回来时用户完全可能
/// 已经自己改过名字 —— 那时再拿机器起的名字盖回去，就是把人的操作丢掉。
/// 手动改名走 [`rename`]（无条件覆盖），这条只管自动生成的那一次。
///
/// 抽成纯函数是为了给这条规则一个能测的落点：它在真实路径上要读写会话文件，
/// 而那些文件在用户的家目录里。
pub fn auto_title_allowed(existing: Option<&str>) -> bool {
    existing.is_none()
}

/// fork 一条会话。返回新会话的 id。
///
/// `keep_before` 是**保留到第几轮之前**（不含该轮；`None` = 整条复制）：
///
/// * 从某条回答之后分叉 → 传 `turn + 1`（留住这一轮）；
/// * 从某句提问之前分叉 → 传 `turn`（这句话本身不要）；
/// * 改写某句提问再问 → 同样传 `turn`，再把改写后的句子发进新会话（见前端
///   `sessionOps.editInFork`）—— 这就是「编辑历史消息」的实现：**开一条新分支**，
///   原来那条一个字都不动。
///
/// 先照常 fork 出一份自包含的新文件，再按同一套折叠方式截断它；截断点之后的数据
/// （按轮的文件清单、用户打的原文）也一起跟着截 —— 它们按会话 id 存在应用私有
/// 目录里，不复制的话，保留下来的那些回答在界面上会突然没有文件清单，历史提问
/// 也没有原文可回填「编辑」框。
pub fn fork(id: &str, keep_before: Option<u32>) -> Result<String, String> {
    let entry = find(id).ok_or_else(|| format!("找不到会话 {id}"))?;
    if !entry.path.exists() {
        return Err("这条会话还没有任何消息，无法 fork".into());
    }
    let (_, meta) = carter::session::fork(&entry).map_err(|e| format!("fork 失败：{e}"))?;
    let copied = (|| -> Result<(), String> {
        crate::changes::copy(id, &meta.id, keep_before)?;
        crate::prompts::copy(id, &meta.id, keep_before)?;
        crate::timeline::copy(id, &meta.id, keep_before)?;
        if let Some(cut) = keep_before {
            truncate_forked(&meta.id, cut)?;
        }
        Ok(())
    })();
    if let Err(e) = copied {
        // 半成品要清掉：一条只有一半历史、也没有变更记录的新会话留着，用户点开时
        // 看到的是「少了一截的对话」，比 fork 失败本身更难理解。
        let _ = delete(&meta.id);
        return Err(e);
    }
    Ok(meta.id)
}

/// 把刚 fork 出来的那条截到第 `turn` 轮**之前**（不含这一轮）。
///
/// 走的是 `history::truncate_before_turn` + 一条 `Compacted` 快照：会话文件只能追加，
/// 要「删掉后半截」就只能靠快照整体替换（与 `/clear`、重试同一条路）。
fn truncate_forked(id: &str, turn: u32) -> Result<(), String> {
    let entry = find(id).ok_or_else(|| format!("找不到新会话 {id}"))?;
    let (mut thread, _) =
        carter::session::load(&entry).map_err(|e| format!("打开新会话失败：{e}"))?;
    // 分叉点可能落在压缩之前：那一轮不在模型的历史里，得拿会话文件里的原话重建。
    let all = crate::transcript::replay(&entry.path);
    crate::history::truncate_before(&mut thread, Some(&all), turn)?;
    Ok(())
}

/// 删除会话文件。调用方要保证那会话的后台任务已经关掉 ——
/// 任务持有同一个文件的 `Recorder`，不先关掉的话下一轮 append 会把文件重新写出来
/// （表现为「删了又回来了」）。
pub fn delete(id: &str) -> Result<(), String> {
    let entry = find(id).ok_or_else(|| format!("找不到会话 {id}"))?;
    match std::fs::remove_file(&entry.path) {
        Ok(()) => Ok(()),
        // 文件本来就没有（会话建成后一条消息都没发）—— 目标达成，不算错。
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("删除失败：{e}")),
    }
}

// ---------------------------------------------------------------------------
// 搜索
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct SearchHit {
    pub id: String,
    pub title: Option<String>,
    pub model: String,
    /// 会话所属目录。搜索是跨项目的，命中列表里得能看出这条属于哪儿。
    pub cwd: String,
    pub created_at: u64,
    /// 最后写入时间。搜索结果的「新旧」与列表用同一口径。
    pub updated_at: u64,
    /// 命中的那一小段上下文。
    pub snippet: String,
    /// 第一个命中落在哪一类文本上：`user` / `assistant` / `title`。
    /// 界面上标一句「在我的话里」还是「在回答里」，比只给个片段更能说明该不该点。
    pub role: String,
    /// 这条会话里一共命中多少次。让「哪条会话更相关」有个依据。
    pub matches: usize,
}

/// 搜索的筛选条件。全部为空 = 在全部会话的全部文本里找。
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(default)]
pub struct SearchFilter {
    /// `user` / `assistant`：只看其中一侧说的话。其它值等于不过滤。
    pub role: Option<String>,
    /// 只看这个工作目录下的会话。
    pub cwd: Option<String>,
    /// 只看这个时刻之后更新过的会话（epoch 毫秒）。
    pub since: Option<u64>,
}

impl SearchFilter {
    /// 这条会话要不要看。
    fn keeps_entry(&self, cwd: &str, updated_at: u64) -> bool {
        if let Some(want) = &self.cwd
            && !want.is_empty()
            && cwd != want
        {
            return false;
        }
        if let Some(since) = self.since
            && updated_at < since
        {
            return false;
        }
        true
    }

    /// 这一段文本要不要参与匹配。`role` 为空（标题、摘要）的段只在不过滤时算。
    fn keeps_text(&self, role: &str) -> bool {
        match &self.role {
            None => true,
            Some(want) => want.is_empty() || want == role,
        }
    }
}

/// 把一条消息里的可读文本拼出来。
///
/// 只取 `Text` 块：思考块是模型的草稿，工具结果通常是大段无关输出 ——
/// 拿它们去匹配只会让搜索变成噪声源。
fn message_text(msg: &WireMessage) -> String {
    msg.content
        .iter()
        .filter_map(|b| match b {
            Block::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// 会话文件里能参与匹配的那些文本（按记录顺序）。
///
/// 每条带上它属于谁 —— 「只看我说过的话」是按段过滤的，不能先拼成一坨再找。
/// 标题与压缩后的摘要归到 `title` / `summary` 这一类，角色过滤时不算。
fn searchable(entry: &SessionEntry) -> Vec<(String, String)> {
    let Ok(raw) = std::fs::read_to_string(&entry.path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in raw.lines() {
        let Ok(rec) = serde_json::from_str::<Record>(line) else {
            continue; // 坏行不该让整条搜索失败
        };
        match rec.kind {
            RecordKind::Message(m) => out.push((role_name(&m), message_text(&m))),
            RecordKind::Compacted { messages, .. } => {
                for m in &messages {
                    out.push((role_name(m), message_text(m)));
                }
            }
            RecordKind::Title { title } => out.push(("title".to_string(), title)),
            _ => {}
        }
    }
    out
}

fn role_name(msg: &WireMessage) -> String {
    match msg.role {
        carter::provider::Role::User => "user",
        carter::provider::Role::Assistant => "assistant",
        carter::provider::Role::System => "system",
    }
    .to_string()
}

/// 拿命中位置附近的一小段做摘要。
///
/// 按**字节**切会切碎中文（一个汉字三字节），所以先按 char 定位再切。
fn snippet_around(text: &str, needle_lower: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let hit = lower.find(needle_lower)?;
    let chars: Vec<char> = text.chars().collect();
    // 命中的字节偏移要换算成 char 下标，否则中英文混排时位置会错。
    let char_idx = text[..hit].chars().count();
    let start = char_idx.saturating_sub(30);
    let end = (char_idx + 70).min(chars.len());
    let mut s = String::new();
    if start > 0 {
        s.push('…');
    }
    s.extend(&chars[start..end]);
    if end < chars.len() {
        s.push('…');
    }
    Some(s.trim().replace('\n', " "))
}

/// 在所有会话里全文搜索。
///
/// 会话文件是本地的、按会话分片，但「每次查询把每条会话整个读一遍再解析」
/// 在会话攒到几百条之后会明显卡住输入框。这里按「会话 id + 最后写入时间」
/// 缓存解析好的文本：文件没变就直接用上一次的结果，变了才重读。
///
/// 缓存不设淘汰上限，但**单条会话超过 [`INDEX_MAX_CHARS`] 字符时不缓存** ——
/// 几十 MB 的巨型会话不该为了搜索常驻内存，它每次重读也只是一次文件读。
pub fn search(query: &str, filter: &SearchFilter) -> Vec<SearchHit> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let mut cache = index().lock().unwrap();
    let mut next: HashMap<String, Indexed> = HashMap::new();
    // `all = true` 时 cwd 参数其实不参与，随便给一个。
    let mut hits: Vec<SearchHit> = Vec::new();
    for entry in carter::session::list(Path::new("."), true) {
        let updated_at = updated_at_of(&entry);
        if !filter.keeps_entry(&entry.meta.cwd, updated_at) {
            continue;
        }
        let texts = match cache.get(&entry.meta.id) {
            Some(hit) if hit.updated_at == updated_at => hit.texts.clone(),
            _ => {
                let fresh = searchable(&entry);
                if fresh.iter().map(|(_, t)| t.chars().count()).sum::<usize>() <= INDEX_MAX_CHARS {
                    next.insert(
                        entry.meta.id.clone(),
                        Indexed {
                            updated_at,
                            texts: Arc::new(fresh.clone()),
                        },
                    );
                }
                Arc::new(fresh)
            }
        };
        let mut matches = 0;
        let mut snippet: Option<String> = None;
        let mut role = String::new();
        for (r, t) in texts.iter() {
            if !filter.keeps_text(r) {
                continue;
            }
            if t.to_lowercase().contains(&q) {
                matches += 1;
                if snippet.is_none() {
                    snippet = snippet_around(t, &q);
                    role = r.clone();
                }
            }
        }
        if matches > 0 {
            hits.push(SearchHit {
                id: entry.meta.id.clone(),
                title: entry.meta.title.clone(),
                model: current_model(&entry),
                cwd: entry.meta.cwd.clone(),
                created_at: entry.meta.created_at,
                updated_at,
                snippet: snippet.unwrap_or_default(),
                role,
                matches,
            });
        }
    }
    *cache = next;
    // 命中多的排前面，同样多的按最后写入时间倒序 —— 与列表同一口径。
    hits.sort_by(|a, b| {
        a.matches
            .cmp(&b.matches)
            .reverse()
            .then(b.updated_at.cmp(&a.updated_at))
    });
    hits
}

/// 单条会话参与缓存的上限（字符数）。超过它每次查询重读，不占常驻内存。
const INDEX_MAX_CHARS: usize = 2_000_000;

/// 缓存里的一条：文件最后写入时间 + 解析好的文本（角色，正文）。
struct Indexed {
    updated_at: u64,
    texts: Arc<Vec<(String, String)>>,
}

fn index() -> &'static std::sync::Mutex<HashMap<String, Indexed>> {
    static INDEX: std::sync::OnceLock<std::sync::Mutex<HashMap<String, Indexed>>> =
        std::sync::OnceLock::new();
    INDEX.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

// ---------------------------------------------------------------------------
// 导出
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Markdown,
    Json,
    /// 单文件网页：把整条会话摊成一页，发给同事用浏览器就能看。
    Html,
}

/// 把一条会话导出成可读文本。返回 (文件名, 内容)。
pub fn export(id: &str, format: ExportFormat) -> Result<(String, String), String> {
    let entry = find(id).ok_or_else(|| format!("找不到会话 {id}"))?;
    let (thread, mut meta) =
        carter::session::load(&entry).map_err(|e| format!("读取会话失败：{e}"))?;
    // 导出里的「模型」是这条会话最后一次换成的那个，不是建会话时文件头里的。
    meta.model = current_model(&entry);

    let title = meta.title.clone().unwrap_or_else(|| "未命名会话".into());
    let stem: String = title
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();

    match format {
        ExportFormat::Json => {
            let body = serde_json::json!({
                "meta": {
                    "id": meta.id,
                    "title": meta.title,
                    "model": meta.model,
                    "cwd": meta.cwd,
                    "created_at": meta.created_at,
                    "forked_from": meta.forked_from,
                },
                "messages": thread.messages.iter().map(message_json).collect::<Vec<_>>(),
            });
            Ok((
                format!("{stem}.json"),
                serde_json::to_string_pretty(&body).map_err(|e| e.to_string())?,
            ))
        }
        ExportFormat::Markdown => {
            let mut out = format!("# {title}\n\n");
            out.push_str(&format!(
                "- 模型：`{}`\n- 目录：`{}`\n- 会话 id：`{}`\n\n---\n\n",
                meta.model, meta.cwd, meta.id
            ));
            for msg in &thread.messages {
                let who = match msg.role {
                    carter::provider::Role::User => "用户",
                    carter::provider::Role::Assistant => "助手",
                    carter::provider::Role::System => "系统",
                };
                out.push_str(&format!("## {who}\n\n"));
                for b in &msg.content {
                    match b {
                        Block::Text { text, .. } => {
                            out.push_str(text);
                            out.push_str("\n\n");
                        }
                        Block::Thinking { text, .. } => {
                            out.push_str("<details><summary>思考</summary>\n\n");
                            out.push_str(text);
                            out.push_str("\n\n</details>\n\n");
                        }
                        Block::ToolUse { name, input, .. } => {
                            out.push_str(&format!(
                                "> 工具调用 `{name}`\n> ```json\n> {input}\n> ```\n\n"
                            ));
                        }
                        Block::ToolResult { content, .. } => {
                            out.push_str("> 工具结果\n");
                            for line in content.as_text().lines() {
                                out.push_str(&format!("> {line}\n"));
                            }
                            out.push('\n');
                        }
                        _ => {}
                    }
                }
                out.push_str("---\n\n");
            }
            Ok((format!("{stem}.md"), out))
        }
        ExportFormat::Html => Ok((
            format!("{stem}.html"),
            html_document(&meta, &thread, &title),
        )),
    }
}

/// 单文件网页版导出。
///
/// 目标是「发给同事、双击就能读」：样式内联、不引任何外部资源、不执行脚本。
/// 正文里的 Markdown 只做最小渲染（标题、列表、代码块、行内代码、粗体、链接），
/// 不做完整 CommonMark —— 这是一份分享用的快照，不是阅读器。
fn html_document(
    meta: &carter::session::SessionMeta,
    thread: &carter::agent::Thread,
    title: &str,
) -> String {
    let mut body = String::new();
    for msg in &thread.messages {
        let (who, class) = match msg.role {
            carter::provider::Role::User => ("用户", "user"),
            carter::provider::Role::Assistant => ("助手", "assistant"),
            carter::provider::Role::System => ("系统", "system"),
        };
        body.push_str(&format!("<section class=\"msg {class}\"><h2>{who}</h2>"));
        for b in &msg.content {
            match b {
                Block::Text { text, .. } => body.push_str(&md_to_html(text)),
                Block::Thinking { text, .. } => body.push_str(&format!(
                    "<details><summary>思考</summary>{}</details>",
                    md_to_html(text)
                )),
                Block::ToolUse { name, input, .. } => body.push_str(&format!(
                    "<details><summary>工具调用 <code>{}</code></summary><pre>{}</pre></details>",
                    escape_html(name),
                    escape_html(&input.to_string())
                )),
                Block::ToolResult { content, .. } => body.push_str(&format!(
                    "<details><summary>工具结果</summary><pre>{}</pre></details>",
                    escape_html(&content.as_text())
                )),
                _ => {}
            }
        }
        body.push_str("</section>");
    }
    format!(
        "<!doctype html>\n<html lang=\"zh-CN\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>{title}</title><style>{CSS}</style></head><body>\
         <header><h1>{title}</h1><p class=\"meta\">模型 <code>{model}</code> · 目录 <code>{cwd}</code> · 会话 <code>{id}</code></p></header>\
         <main>{body}</main>\
         <footer>由 Carter 导出 · {when}</footer></body></html>\n",
        title = escape_html(title),
        model = escape_html(&meta.model),
        cwd = escape_html(&meta.cwd),
        id = escape_html(&meta.id),
        when = escape_html(&crate::schedules::fmt_local(crate::protocol::now_ms())),
        CSS = HTML_CSS,
    )
}

const HTML_CSS: &str = "\
:root{color-scheme:light dark}\
body{margin:0 auto;max-width:52rem;padding:2rem 1.25rem 4rem;font:15px/1.65 -apple-system,BlinkMacSystemFont,'Segoe UI',sans-serif;background:#fafafa;color:#1a1a1a}\
header h1{font-size:1.5rem;margin:0 0 .35rem}\
.meta{color:#666;font-size:.8rem;margin:0 0 2rem}\
.msg{margin:0 0 1.75rem;padding:1rem 1.1rem;border-radius:.75rem;background:#fff;border:1px solid #e5e5e5}\
.msg.user{background:#eef4ff;border-color:#d6e4ff}\
.msg h2{font-size:.72rem;font-weight:600;letter-spacing:.06em;text-transform:uppercase;color:#777;margin:0 0 .6rem}\
pre{overflow:auto;padding:.75rem;border-radius:.5rem;background:#f2f2f2;font-size:.82rem}\
code{font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:.86em}\
details{margin:.5rem 0;border:1px solid #e5e5e5;border-radius:.5rem;padding:.35rem .6rem}\
summary{cursor:pointer;color:#666;font-size:.85rem}\
a{color:#0b63ce}\
ul{padding-left:1.4rem}\
footer{margin-top:3rem;color:#888;font-size:.75rem;text-align:center}\
@media (prefers-color-scheme:dark){body{background:#121212;color:#e8e8e8}.msg{background:#1b1b1b;border-color:#2e2e2e}.msg.user{background:#16202e;border-color:#24344a}pre{background:#242424}details{border-color:#2e2e2e}a{color:#6ea8ff}}";

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// 最小 Markdown → HTML。输入先整体转义，所以正文里的标签不会变成可执行内容。
fn md_to_html(src: &str) -> String {
    let mut out = String::new();
    let mut code = String::new();
    let mut in_code = false;
    let mut list_open = false;
    let mut paragraph: Vec<String> = Vec::new();

    let flush_para = |paragraph: &mut Vec<String>, out: &mut String| {
        if paragraph.is_empty() {
            return;
        }
        let text = paragraph.join(" ");
        paragraph.clear();
        out.push_str(&format!("<p>{}</p>", inline_html(&escape_html(&text))));
    };
    let close_list = |open: &mut bool, out: &mut String| {
        if *open {
            out.push_str("</ul>");
            *open = false;
        }
    };

    for raw in src.lines() {
        let line = raw.trim_end();
        if line.trim_start().starts_with("```") {
            if in_code {
                out.push_str(&format!("<pre><code>{}</code></pre>", escape_html(&code)));
                code.clear();
                in_code = false;
            } else {
                flush_para(&mut paragraph, &mut out);
                close_list(&mut list_open, &mut out);
                in_code = true;
            }
            continue;
        }
        if in_code {
            code.push_str(raw);
            code.push('\n');
            continue;
        }
        if line.trim().is_empty() {
            flush_para(&mut paragraph, &mut out);
            close_list(&mut list_open, &mut out);
            continue;
        }
        if let Some(rest) = line.strip_prefix('#') {
            let rest = rest.trim_start_matches('#').trim();
            if !rest.is_empty() {
                flush_para(&mut paragraph, &mut out);
                close_list(&mut list_open, &mut out);
                out.push_str(&format!("<h3>{}</h3>", inline_html(&escape_html(rest))));
                continue;
            }
        }
        if let Some(rest) = line
            .trim_start()
            .strip_prefix("- ")
            .or_else(|| line.trim_start().strip_prefix("* "))
        {
            flush_para(&mut paragraph, &mut out);
            if !list_open {
                out.push_str("<ul>");
                list_open = true;
            }
            out.push_str(&format!("<li>{}</li>", inline_html(&escape_html(rest))));
            continue;
        }
        close_list(&mut list_open, &mut out);
        paragraph.push(line.to_string());
    }
    if in_code {
        out.push_str(&format!("<pre><code>{}</code></pre>", escape_html(&code)));
    }
    flush_para(&mut paragraph, &mut out);
    close_list(&mut list_open, &mut out);
    out
}

/// 行内格式：`**粗体**`、反引号、`[文字](地址)`。输入已转义。
fn inline_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == '`'
            && let Some(end) = s[byte_index(&bytes, i + 1)..].find('`')
        {
            let start_b = byte_index(&bytes, i + 1);
            let end_b = start_b + end;
            out.push_str("<code>");
            out.push_str(&s[start_b..end_b]);
            out.push_str("</code>");
            i = char_index(&bytes, end_b) + 1;
            continue;
        }
        if bytes[i] == '*' && i + 1 < bytes.len() && bytes[i + 1] == '*' {
            let start_b = byte_index(&bytes, i + 2);
            if let Some(end) = s[start_b..].find("**") {
                let end_b = start_b + end;
                if end_b > start_b {
                    out.push_str("<strong>");
                    out.push_str(&s[start_b..end_b]);
                    out.push_str("</strong>");
                    i = char_index(&bytes, end_b + 2);
                    continue;
                }
            }
        }
        if bytes[i] == '['
            && let Some(close) = s[byte_index(&bytes, i + 1)..].find("](")
        {
            let text_start = byte_index(&bytes, i + 1);
            let text_end = text_start + close;
            let url_start = text_end + 2;
            if let Some(url_end_rel) = s[url_start..].find(')') {
                let url_end = url_start + url_end_rel;
                let url = &s[url_start..url_end];
                if is_safe_url(url) {
                    out.push_str("<a href=\"");
                    out.push_str(url);
                    out.push_str("\" rel=\"noopener noreferrer\">");
                    out.push_str(&s[text_start..text_end]);
                    out.push_str("</a>");
                    i = char_index(&bytes, url_end) + 1;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

fn is_safe_url(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    u.starts_with("http://") || u.starts_with("https://") || u.starts_with("mailto:")
}

fn byte_index(chars: &[char], i: usize) -> usize {
    chars.iter().take(i).map(|c| c.len_utf8()).sum()
}

fn char_index(chars: &[char], byte: usize) -> usize {
    let mut acc = 0;
    for (i, c) in chars.iter().enumerate() {
        if acc >= byte {
            return i;
        }
        acc += c.len_utf8();
    }
    chars.len()
}

fn message_json(msg: &WireMessage) -> serde_json::Value {
    serde_json::json!({
        "role": match msg.role {
            carter::provider::Role::User => "user",
            carter::provider::Role::Assistant => "assistant",
            carter::provider::Role::System => "system",
        },
        "blocks": msg.content.iter().filter_map(|b| match b {
            Block::Text { text, .. } => Some(serde_json::json!({"type": "text", "text": text})),
            Block::Thinking { text, .. } => Some(serde_json::json!({"type": "thinking", "text": text})),
            Block::ToolUse { id, name, input, .. } => Some(serde_json::json!({
                "type": "tool_call", "id": id, "name": name, "input": input
            })),
            Block::ToolResult { tool_use_id, content, is_error, .. } => Some(serde_json::json!({
                "type": "tool_result", "tool_use_id": tool_use_id,
                "text": content.as_text(), "is_error": is_error
            })),
            _ => None,
        }).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::{SearchFilter, auto_title_allowed, md_to_html};

    /// 筛选条件的三条口径：角色只过对应的一侧、目录要一致、时间看最后写入。
    #[test]
    fn search_filters_narrow_by_role_directory_and_time() {
        let f = SearchFilter {
            role: Some("user".into()),
            cwd: Some("/work/a".into()),
            since: Some(1_000),
        };
        assert!(f.keeps_entry("/work/a", 2_000));
        assert!(!f.keeps_entry("/work/b", 2_000), "别的目录不算");
        assert!(!f.keeps_entry("/work/a", 999), "太久没动的不算");
        assert!(f.keeps_text("user"));
        assert!(!f.keeps_text("assistant"));
        assert!(!f.keeps_text("title"), "角色过滤时标题不算命中");

        // 全空 = 什么都看。
        let all = SearchFilter::default();
        assert!(all.keeps_entry("/anywhere", 0));
        assert!(all.keeps_text("title"));
    }

    /// 自动标题不覆盖已有的名字。
    ///
    /// 这是异步链路与用户抢同一份数据的那条缝：标题是几百毫秒前发起的模型调用，
    /// 结果回来时用户完全可能已经自己改过名字 —— 覆盖掉就是把人的操作丢了。
    #[test]
    fn auto_title_never_overwrites_a_name_that_is_already_there() {
        assert!(auto_title_allowed(None), "没名字：该写");
        assert!(!auto_title_allowed(Some("我自己起的")), "已有名字：不写");
    }

    #[test]
    fn html_export_escapes_content_and_keeps_structure() {
        let md = "## 标题\n\n- 一\n- 二\n\n**粗** 与 `code`\n\n```\n<script>alert(1)</script>\n```";
        let html = md_to_html(md);
        assert!(html.contains("<h3>标题</h3>"), "{html}");
        assert!(html.contains("<ul><li>一</li><li>二</li></ul>"), "{html}");
        assert!(html.contains("<strong>粗</strong>"), "{html}");
        assert!(html.contains("<code>code</code>"), "{html}");
        // 代码块里的标签被转义，不会变成可执行内容。
        assert!(html.contains("&lt;script&gt;"), "{html}");
        assert!(!html.contains("<script>"), "{html}");
    }

    #[test]
    fn html_export_only_links_to_safe_schemes() {
        let html = md_to_html("[好](https://example.com) [坏](javascript:alert(1))");
        assert!(html.contains("href=\"https://example.com\""), "{html}");
        // 不安全的协议不生成链接，原样留成文字（已经被转义过）。
        assert!(!html.contains("href=\"javascript:"), "{html}");
    }
}
