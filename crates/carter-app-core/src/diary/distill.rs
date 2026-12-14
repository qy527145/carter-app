//! 把一天的待整理记录压成日记，以及启动时补写。
//!
//! 这里只做一件事：**一天结束后**，拿这一天的原料问一次副模型，得到几行日记。
//! 合并、去重、淘汰留给后面的「档案」层 —— 日记本身不需要被压缩成结论，只需要
//! 如实、有出处。每一行都带 `^s:<会话>#<轮次>`，顺着它回得到原话。
//!
//! ## 什么时候写
//!
//! 不按「关闭应用」写：应用可能被直接杀掉。判据只有一个 —— **这一天是否已经过去**。
//! 下次启动时 [`catch_up`] 补写；应用一直开着，则下一天的第一轮触发
//! [`flush_due`]。今天还在进行中，不切。

use std::path::Path;
use std::sync::Arc;

use serde::Deserialize;

use carter::provider::LlmProvider;
use carter::registry::ModelInfo;

use crate::assistant::eval::ask_with;
use crate::shell::AppShell;

use super::pending::{self, Record};

/// 一次最多看几条记录。一天轮次很多时分批问，免得把整天的原话一次性塞进去。
const CHUNK: usize = 24;
/// 一次最多写几行。一天的核心事实不会更多，多了基本是流水。
const MAX_LINES: usize = 12;
/// 一行日记的字数上限。
const MAX_LINE_CHARS: usize = 120;
/// 给编排模型看的原话 / 回答各自的上限（字符）。
const MAX_USER_CHARS: usize = 800;
const MAX_REPLY_CHARS: usize = 500;
/// 副模型的输出额度。
const MAX_TOKENS: u32 = 1200;

const SYSTEM: &str = "\
你在给一个程序员写当天的日记。下面是这一天他跟编程助手说过的话、助手当时的回答，\
每条前面有编号。

把它压成几行日记，只写**真正发生过的事**：他决定了什么、要求了什么、纠正了什么、\
在做什么、做完或没做完什么、卡在哪儿。

规矩：
- 每条一行，不超过 80 个字，写成陈述句，主语用「用户」。
- 每条必须带 src，填它来自上面哪一条记录的编号。宁可少写一条，也不要瞎填。
- 同一天里重复的事合并成一条；一次性命令的参数、路径、报错原文不写。
- 不写客套、不写「助手回复了」这类过程、不写你的评价和猜测。
- 如果这一天只有寒暄、空转、问一句答一句，返回空数组 —— 宁可不写。

只回一个 JSON 对象，不要代码块、不要解释：
{\"lines\": [{\"text\": \"…\", \"src\": 0}]}";

/// 解析后的的一行日记。
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub text: String,
    /// 来自第几条记录（绝对编号）。
    pub src: usize,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Raw {
    lines: Vec<RawLine>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawLine {
    text: String,
    src: Option<usize>,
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

/// 拼给副模型的用户消息。`offset` 是这一批在整天的记录里的起始编号。
pub fn prompt(day: &str, records: &[Record], offset: usize) -> String {
    let mut s = format!("## {day}\n\n");
    for (i, r) in records.iter().enumerate() {
        s.push_str(&format!("### {} · {}", offset + i, super::time_of(r.ts)));
        if !r.project.is_empty() {
            s.push_str(&format!(" · {}", r.project));
        }
        if let Some(n) = r.ticket {
            s.push_str(&format!(" · 工单 #{n}"));
        }
        s.push('\n');
        if !r.user.trim().is_empty() {
            s.push_str(&format!("用户：{}\n", clip(&r.user, MAX_USER_CHARS)));
        }
        if !r.reply.trim().is_empty() {
            s.push_str(&format!("助手：{}\n", clip(&r.reply, MAX_REPLY_CHARS)));
        }
        for c in &r.corrections {
            s.push_str(&format!("纠正候选：{}\n", clip(c, MAX_USER_CHARS)));
        }
        s.push('\n');
    }
    s.push_str("只回 JSON。\n");
    s
}

/// 解析副模型的回答。
///
/// `total` 是这一整天记录的总数：`src` 越界的一律丢掉 —— 出处对不上的行不许进日记，
/// 这是「每条事实都能点回原话」的硬约束，不靠模型自觉。
pub fn parse(text: &str, total: usize) -> Result<Vec<Line>, String> {
    let start = text.find('{').ok_or("回答里没有 JSON 对象")?;
    let end = text.rfind('}').ok_or("回答里的 JSON 不完整")?;
    if end < start {
        return Err("回答里的 JSON 不完整".into());
    }
    let raw: Raw = serde_json::from_str(&text[start..=end])
        .map_err(|e| format!("回答不是合法的 JSON：{e}"))?;
    let mut out: Vec<Line> = Vec::new();
    for item in raw.lines {
        let text = item.text.split_whitespace().collect::<Vec<_>>().join(" ");
        let text: String = text.chars().take(MAX_LINE_CHARS).collect();
        let Some(src) = item.src else { continue };
        if text.is_empty() || src >= total {
            continue;
        }
        if out.iter().any(|x| x.text == text) {
            continue;
        }
        out.push(Line { text, src });
        if out.len() >= MAX_LINES {
            break;
        }
    }
    Ok(out)
}

/// 一行日记的正文（不含出处）。去重按它比，模型换个措辞也能认出是同一件事。
fn line_text(line: &str) -> &str {
    line.split(" ^s:").next().unwrap_or(line)
}

/// 把几行追加进某一天的日记，返回真正新增的行数。
///
/// 建文件时才写标题；同一天分几批整理时，后面的批次直接追加。已有的行不再写
/// （重试、断电后重跑都可能给出同样的内容）。
pub fn append_lines(
    dir: &Path,
    day: &str,
    records: &[Record],
    lines: &[Line],
) -> Result<usize, String> {
    let path = dir.join(format!("{day}.md"));
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let seen: Vec<&str> = existing
        .lines()
        .filter(|l| l.starts_with("- "))
        .map(line_text)
        .collect();
    let mut body = String::new();
    let mut added = 0;
    for l in lines {
        let Some(rec) = records.get(l.src) else {
            continue;
        };
        let text = format!(
            "- {time} {project}{text} ^s:{session}#{turn}",
            time = super::time_of(rec.ts),
            project = if rec.project.is_empty() {
                String::new()
            } else {
                format!("[{}] ", rec.project)
            },
            text = l.text,
            session = rec.session,
            turn = rec.turn,
        );
        if seen.iter().any(|s| line_text(&text) == *s) || body.contains(&text) {
            continue;
        }
        body.push_str(&text);
        body.push('\n');
        added += 1;
    }
    if added == 0 {
        return Ok(0);
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("建日记目录失败：{e}"))?;
    let mut out = String::new();
    if existing.is_empty() {
        out.push_str(&format!("# {day}\n\n"));
    } else if !existing.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&body);
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("打开日记失败：{e}"))?;
    f.write_all(out.as_bytes())
        .map_err(|e| format!("写日记失败：{e}"))?;
    Ok(added)
}

/// 整理某一天：读原料、问副模型、写日记、删掉已消费的记录。
///
/// 返回写了几行。模型给空、或这一天本来就没有原料，都返回 0 —— 不建空文件。
pub async fn flush_day(
    dir: &Path,
    provider: &dyn LlmProvider,
    model: &ModelInfo,
    day: &str,
) -> Result<usize, String> {
    let records: Vec<Record> = pending::load(dir)
        .into_iter()
        .filter(|r| r.day == day)
        .collect();
    if records.is_empty() {
        return Ok(0);
    }
    let mut written = 0;
    for (n, chunk) in records.chunks(CHUNK).enumerate() {
        let offset = n * CHUNK;
        // 一批失败就整天留着：下次重来，已经写进去的行靠去重挡住。
        let answer = ask_with(
            provider,
            model,
            SYSTEM,
            prompt(day, chunk, offset),
            MAX_TOKENS,
        )
        .await?;
        let lines = parse(&answer, records.len())?;
        if lines.is_empty() {
            continue;
        }
        written += append_lines(dir, day, &records, &lines)?;
    }
    pending::remove_day(dir, day)?;
    Ok(written)
}

/// 差点被同时触发两次（启动补写 + 下一天的第一轮）时的闸。
static FLUSH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// 把已经过去的每一天都补写掉。没有待整理的记录时不开模型。
pub async fn flush_due(
    dir: &Path,
    provider: &dyn LlmProvider,
    model: &ModelInfo,
    today: &str,
) -> usize {
    if pending::due_days(dir, today).is_empty() {
        return 0;
    }
    let _guard = FLUSH.lock().await;
    let mut total = 0;
    for day in pending::due_days(dir, today) {
        match flush_day(dir, provider, model, &day).await {
            Ok(n) => total += n,
            // 失败就把记录留着，下次启动再试。日记是锦上添花，不该让启动失败。
            Err(e) => tracing::warn!(day = %day, error = %e, "日记：整理失败，记录留着下次再试"),
        }
    }
    total
}

/// 日记整理用的模型：沿「助理记忆整理」场景的回落链挨个试。
///
/// 后台没有会话，最后一环「会话模型」用不上，跳过它。没有可用模型就静默返回 ——
/// 日记不该挡住应用启动。
pub(crate) fn helper(shell: &AppShell) -> Result<(Arc<dyn LlmProvider>, ModelInfo), String> {
    use crate::scene_models as sm;
    let config = shell.config.load_full();
    let app = crate::app_settings::AppSettings::load();
    let choice = sm::choice(sm::Scene::MemoryConsolidate, &config, &app, Some(shell));
    let cache = crate::catalog::read_cache().map_err(|e| e.to_string())?;
    let mut last = String::from("没有可用的模型");
    for link in sm::chain(sm::Scene::MemoryConsolidate, &choice, &config) {
        // 后台没有「发起调用的那条会话」，链尾的「会话模型」就落到主模型上。
        let r = match link.step {
            sm::Step::Session => config.agent.model.clone(),
            _ => match link.model {
                Some(r) => r,
                None => continue,
            },
        };
        match crate::catalog::resolve_provider(&config, &cache, &r, vec![]) {
            Ok(p) => return Ok((p.provider, p.model)),
            Err(e) => last = format!("模型 {r} 解析不出来：{e}"),
        }
    }
    Err(last)
}

/// 启动时补写：上次没来得及整理的日记，现在补上。
pub async fn catch_up(shell: Arc<AppShell>) {
    let today = super::day_of(crate::protocol::now_ms());
    let dir = super::dir();
    if !pending::due_days(&dir, &today).is_empty() {
        let Ok((provider, model)) = helper(&shell) else {
            tracing::info!("日记：没有可用的整理模型，待整理的记录先留着");
            return;
        };
        let n = flush_due(&dir, &*provider, &model, &today).await;
        if n > 0 {
            tracing::info!(lines = n, "日记：补写了上次没来得及整理的记录");
        }
    }
    // 日记写完之后顺手把新日记并进档案。没有新日记时它只读一次进度文件，不开模型。
    // 单独放在 `due` 判断外面：上一次可能日记写成了、整理却失败了，积压要在下次补上。
    crate::memory::consolidate::run_due(&shell).await;
}
