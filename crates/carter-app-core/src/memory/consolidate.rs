//! 整理器：读日记，改写档案。
//!
//! 一次只处理「上次整理之后」的几天日记。输入是日记原文（带出处）与已有档案，
//! 输出是每个领域文件的完整正文。模型只负责合并、去重、改写；能不能收由这里
//! 决定 —— 每一行必须带出处锚点，没有的丢掉，这是「每条事实都点得回原话」的
//! 硬约束。
//!
//! 写之前留旧版（`memory/.versions/`），内容没变就不动文件。整理失败不推进
//! `last_day`，下次启动重来。

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Deserialize;

use carter::provider::LlmProvider;
use carter::registry::ModelInfo;

use crate::assistant::eval::ask_with;
use crate::shell::AppShell;

use super::{FileChange, Summary, clean_line, fact_lines, read_file, save_state, write_file};

/// 一次最多读几天的日记。积压太多时分几轮，别把一整年的原话塞进一次请求。
const MAX_DAYS: usize = 14;
/// 给模型的日记正文上限（字符）。按天均分，超出的截掉。
const MAX_DIARY_CHARS: usize = 16_000;
/// 一个文件最多留几行。再多也不会被完整读完，只会稀释密度。
const MAX_LINES: usize = 80;
/// 副模型的输出额度。
const MAX_TOKENS: u32 = 2000;

const SYSTEM: &str = "\
你在整理一个人的个人档案。输入是最近的日记（按天一份，每条带出处）和已有的档案文件。\
把新日记里值得长期保留的东西合并进档案 —— 这不是写总结，是维护一份以后每次对话都要照着做的底稿。

四个文件各管一件事：
- profile.md 画像：他是谁 —— 角色、技术栈、长期方向。写可核对的描述，不写评价。
- preferences.md 偏好：怎么跟他协作 —— 表达方式、工具链、提交与测试习惯、什么时候别打扰。
- feedback.md 纠正：他被纠正过、或者他纠正过你的做法，错在哪、以后怎么做。
- work.md 手头的事：在做什么、定了什么、放弃了什么。项目用 [名字] 标出来。

规矩：
- 只写日记里真正出现过的事；每条必须从日记行里复制至少一个出处锚点（形如 ^s:abc#3）。\
  合并几条时把锚点都带上。
- 已有的条目默认保留；只有被新日记推翻、或明显过时才改写或删掉。
- 合并重复；一条一行，尽量短，不超过 80 个字。
- 不写一次性的任务细节（某次命令的参数、临时路径）、不写猜测、不写密钥凭据；\
  不写「用户希望……」这种转述口吻，写成事实。
- 每个文件输出**完整正文**（不含标题）。没有内容就给空数组。没有提到的文件保持原样。

只回一个 JSON 对象，不要代码块、不要解释：
{\"files\": {\"profile.md\": [\"… ^s:abc#3\"], \"preferences.md\": [], \"feedback.md\": [], \"work.md\": []}}";

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Raw {
    files: BTreeMap<String, Vec<String>>,
}

/// 上次整理之后还没读过、且有日记的日子，旧的在前。
pub fn days_since(last_day: &str) -> Vec<String> {
    days_since_in(crate::diary::days(), last_day)
}

/// 纯函数版本：测试不碰真实目录。
pub(super) fn days_since_in(days: Vec<String>, last_day: &str) -> Vec<String> {
    // `crate::diary::days()` 新的在前；整理要按时间顺序读。
    let mut days: Vec<String> = days.into_iter().filter(|d| d.as_str() > last_day).collect();
    days.reverse();
    days.truncate(MAX_DAYS);
    days
}

/// 拼给模型的用户消息。每份日记按天均分额度，超出的截掉。
pub fn prompt(days: &[String], existing: &BTreeMap<&'static str, String>) -> String {
    let mut s = String::from("## 已有档案\n\n");
    for d in super::DOMAINS {
        s.push_str(&format!("### {}（{}）\n", d.title, d.file));
        let text = existing.get(d.file).map(String::as_str).unwrap_or("");
        let lines = fact_lines(text);
        if lines.is_empty() {
            s.push_str("（空）\n");
        } else {
            for l in lines {
                s.push_str("- ");
                s.push_str(&l);
                s.push('\n');
            }
        }
        s.push('\n');
    }

    s.push_str("## 新日记\n\n");
    if days.is_empty() {
        s.push_str("（没有）\n");
    }
    let per = MAX_DIARY_CHARS / days.len().max(1);
    for day in days {
        s.push_str(&format!("### {day}\n"));
        let text = crate::diary::read_day(day).unwrap_or_default();
        let text: String = text.chars().take(per).collect();
        s.push_str(text.trim_end());
        if !text.ends_with('\n') {
            s.push('\n');
        }
        s.push('\n');
    }
    s.push_str("只回 JSON。\n");
    s
}

/// 解析模型的回答。不认识的文件的丢掉；每行过 [`clean_line`]（没锚点、太长的丢掉）。
///
/// 返回（要改写的文件 → 事实正文，丢弃行数）。
pub fn parse(text: &str) -> Result<(BTreeMap<String, Vec<String>>, usize), String> {
    let start = text.find('{').ok_or("回答里没有 JSON 对象")?;
    let end = text.rfind('}').ok_or("回答里的 JSON 不完整")?;
    if end < start {
        return Err("回答里的 JSON 不完整".into());
    }
    let raw: Raw = serde_json::from_str(&text[start..=end])
        .map_err(|e| format!("回答不是合法的 JSON：{e}"))?;
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut dropped = 0;
    for (name, items) in raw.files {
        if super::domain_of(&name).is_none() {
            dropped += items.len();
            continue;
        }
        let mut lines: Vec<String> = Vec::new();
        for item in items {
            match clean_line(&item) {
                Some(line) => {
                    // 同一件事换个锚点写两遍也只留一条。
                    if lines.iter().any(|l| same_fact(l, &line)) {
                        dropped += 1;
                    } else {
                        lines.push(line);
                    }
                }
                None => dropped += 1,
            }
        }
        if lines.len() > MAX_LINES {
            dropped += lines.len() - MAX_LINES;
            lines.truncate(MAX_LINES);
        }
        out.insert(name, lines);
    }
    Ok((out, dropped))
}

/// 比「是不是同一件事」时先去掉锚点：同一句话从不同日记来，锚点不同。
fn same_fact(a: &str, b: &str) -> bool {
    super::strip_anchors(a) == super::strip_anchors(b)
}

/// 整理一次：读还没读过的日记，改写档案。
///
/// `manual` 为真时把已有的日记也重新整理一遍？—— 不做。整理是增量维护，重跑
/// 会把人工改过的行冲掉，而且没有新日记时没有任何可提炼的东西。手动触发与自动
/// 触发走同一条路，区别只在「谁来叫醒它」。
pub async fn run(shell: &Arc<AppShell>) -> Result<Summary, String> {
    let state = super::load_state();
    let days = days_since(&state.last_day);
    if days.is_empty() {
        return Ok(Summary::default());
    }
    let (provider, model): (Arc<dyn LlmProvider>, ModelInfo) =
        crate::diary::distill::helper(shell)?;
    let existing: BTreeMap<&'static str, String> = super::DOMAINS
        .iter()
        .map(|d| (d.file, read_file(d.file).unwrap_or_default()))
        .collect();
    let answer = ask_with(
        &*provider,
        &model,
        SYSTEM,
        prompt(&days, &existing),
        MAX_TOKENS,
    )
    .await?;
    let (files, dropped) = parse(&answer)?;

    let mut summary = Summary {
        days: days.clone(),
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
    // 写到这一步才推进进度：中途失败下次重来。
    let last = days.last().cloned().unwrap_or_default();
    if !last.is_empty() {
        save_state(&super::State { last_day: last })?;
    }
    Ok(summary)
}

/// 启动 / 跨天时叫一次：没有新日记就不开模型。
/// 整理会话的固定 id：自动与手动都发到这一条里。
///
/// 用固定 id 而不是每次新开：整理是连续的事，模型看得到上一轮做了什么（尤其是
/// 「上一轮没整理完」）。会话本身是普通的对话，可以在侧栏里打开、追问、纠正。
pub const SESSION_ID: &str = "memory-curator";
pub const SESSION_TITLE: &str = "记忆整理";

/// 手动整理：把还没读过的日记交给整理会话。返回会话 id；没有新日记返回 `None`。
pub fn open(shell: &Arc<AppShell>) -> Result<Option<String>, String> {
    let state = super::load_state();
    let days = days_since(&state.last_day);
    if days.is_empty() {
        return Ok(None);
    }
    send(shell, &days)?;
    Ok(Some(SESSION_ID.to_string()))
}

/// 自动触发：有新日记就把任务书投进整理会话。
///
/// 不再走一次隐藏的单轮 JSON 调用 —— 整理要读几天的日记、合并四个文件，一条
/// 会话可以分文件写、写错了自己重试，也看得见。
pub async fn run_due(shell: &Arc<AppShell>) {
    let state = super::load_state();
    let days = days_since(&state.last_day);
    if days.is_empty() {
        return;
    }
    if let Err(e) = send(shell, &days) {
        tracing::warn!(error = %e, "档案：整理会话没起来，下次再试");
    }
}

fn send(shell: &Arc<AppShell>, days: &[String]) -> Result<(), String> {
    // 上一轮还在整理：别把同一批日记再塞一遍。等它跑完，下一次启动 / 跨天再补。
    if shell.busy_sessions().iter().any(|id| id == SESSION_ID) {
        return Ok(());
    }
    let prompt = task_text(days);
    crate::session::start_task(
        shell.clone(),
        SESSION_ID,
        SESSION_TITLE,
        crate::paths::app_home(),
        prompt,
    )?;
    Ok(())
}

/// 整理任务书：读哪几天的日记、写哪四个文件、最后怎么标记进度。
pub fn task_text(days: &[String]) -> String {
    let last = days.last().cloned().unwrap_or_default();
    let mut s = String::from(
        "【整理记忆】把下面这几天的新日记并进个人档案。\n\n\
         ## 步骤\n\
         1. 用 memory_archive read 读四个文件，已有内容默认保留。\n\
         2. 用 read 打开下面的日记原文（每行带 ^s: 出处）。\n\
         3. 合并重复、淘汰被推翻的；每条事实必须从日记行复制至少一个 ^s: 锚点。\n\
         4. 用 memory_archive write 写出每个文件的**完整正文**（不含标题）。\n\
         5. 四个文件都写完后，调用 memory_archive mark，last_day 填 ",
    );
    s.push_str(&format!("{last}。\n\n"));
    s.push_str(
        "## 文件口径\n\
         - profile.md 画像：我是谁 —— 角色、技术栈、常用项目、长期方向。\n\
         - preferences.md 偏好：怎么跟我协作 —— 表达方式、工具链、提交与测试习惯。\n\
         - feedback.md 纠正：我被纠正过、或我纠正过你的做法，以后怎么改。\n\
         - work.md 手头的事：在做什么、定了什么、放弃了什么；项目用 [名字] 标出来。\n\n\
         只在真的有事可记时写；这几天没有值得进档案的东西，就直接 mark，不要硬凑。\n\n\
         ## 要整理的日记\n\n",
    );
    for d in days {
        s.push_str(&format!("- {d}：{}\n", crate::diary::day_path(d).display()));
    }
    s
}
