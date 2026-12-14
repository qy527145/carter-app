//! 待整理记录：一轮对话结束后先落一条这里，等这一天结束再压成日记。
//!
//! 为什么要先落一份而不是直接写日记：写日记要调一次副模型，而「这一轮能不能写、
//! 写成什么」需要一整天的视野（见 [`super`]）。先把原料存下来，判断推迟。应用在
//! 中途被关掉，这条记录也还在，下次启动补写。
//!
//! 存储是 `pending.jsonl`，一行一条，只追加。多个会话任务可能同时写，进程内用一把
//! 锁串行；跨进程（同时开两份应用）不是这个应用的场景，不处理。

use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// 一轮对话留下的原料。
///
/// 字段全部按「整理时还看得懂」来留：谁说的、在哪个项目、第几轮、什么时候。
/// `corrections` 是建议条（现在只提纠正）给的补充信息 —— 日记为主，它只帮忙
/// 把「用户其实在立规矩」的那几句标出来。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub session: String,
    /// 这条属于哪张工单。普通对话为空。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket: Option<u32>,
    /// 项目名（工作目录最后一段）。个人日记不分项目，但写清在哪儿做的不丢信息。
    #[serde(default)]
    pub project: String,
    /// 本地时区的日期。
    pub day: String,
    pub ts: u64,
    pub turn: u32,
    /// 用户亲口说的话（打出来的原文，不是 `@文件` 展开后的正文）。
    #[serde(default)]
    pub user: String,
    /// 助手这一轮的正文。
    #[serde(default)]
    pub reply: String,
    /// 建议条给出的纠正候选。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub corrections: Vec<String>,
}

impl Record {
    /// 有没有值得写进日记的东西。空记录（拒答、纯工具轮）不占位置。
    pub fn has_substance(&self) -> bool {
        !self.user.trim().is_empty()
            || !self.reply.trim().is_empty()
            || self.corrections.iter().any(|c| !c.trim().is_empty())
    }
}

/// 进程内的写锁。追加是一行 `write`，但多个会话任务会同时来。
static LOCK: Mutex<()> = Mutex::new(());

fn path(dir: &Path) -> std::path::PathBuf {
    dir.join("pending.jsonl")
}

/// 追加一条。空记录直接丢掉 —— 宁缺毋滥从入口就开始。
pub fn append(dir: &Path, rec: &Record) -> Result<(), String> {
    if !rec.has_substance() {
        return Ok(());
    }
    let line = serde_json::to_string(rec).map_err(|e| e.to_string())?;
    let _guard = LOCK.lock().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| format!("建日记目录失败：{e}"))?;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path(dir))
        .map_err(|e| format!("打开待整理记录失败：{e}"))?;
    writeln!(f, "{line}").map_err(|e| format!("写待整理记录失败：{e}"))
}

/// 读出全部记录。坏行跳过（写一半断电留下的残行不该让整份记录作废）。
pub fn load(dir: &Path) -> Vec<Record> {
    let Ok(text) = std::fs::read_to_string(path(dir)) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            if l.is_empty() {
                return None;
            }
            serde_json::from_str(l)
                .map_err(|e| tracing::warn!("待整理记录有一行读不出来，跳过：{e}"))
                .ok()
        })
        .collect()
}

/// 哪些天的原料已经可以整理了：严格早于今天。今天还在进行中，不切。
pub fn due_days(dir: &Path, today: &str) -> Vec<String> {
    let mut days: Vec<String> = load(dir)
        .into_iter()
        .map(|r| r.day)
        .filter(|d| !d.is_empty() && d.as_str() < today)
        .collect();
    days.sort();
    days.dedup();
    days
}

/// 把某一天的记录删掉（已经写进日记，或确认这一天没有值得记的东西）。
pub fn remove_day(dir: &Path, day: &str) -> Result<(), String> {
    let _guard = LOCK.lock().map_err(|e| e.to_string())?;
    let all = load(dir);
    let keep: Vec<Record> = all.into_iter().filter(|r| r.day != day).collect();
    replace(dir, &keep)
}

/// 整份重写。老文件在，内容不变时不动它（少一次无谓的磁盘写）。
fn replace(dir: &Path, records: &[Record]) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("建日记目录失败：{e}"))?;
    if records.is_empty() {
        match std::fs::remove_file(path(dir)) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(format!("清空待整理记录失败：{e}")),
        }
    }
    let mut body = String::new();
    for r in records {
        body.push_str(&serde_json::to_string(r).map_err(|e| e.to_string())?);
        body.push('\n');
    }
    let tmp = path(dir).with_extension("jsonl.tmp");
    std::fs::write(&tmp, body).map_err(|e| format!("写待整理记录失败：{e}"))?;
    std::fs::rename(&tmp, path(dir)).map_err(|e| format!("写待整理记录失败：{e}"))
}
