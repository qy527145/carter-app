//! 一条会话**累计**的用量与成本 —— 只服务界面（底栏那条统计），一个会话一个文件。
//!
//! ## 为什么要单独存
//!
//! 底栏要显示这次对话一共用了多少 token、花了多少钱。这个数只能靠
//! `turn_usage` 事件累加：事件不回放，用户切走后那条会话的统计就没了 ——
//! 切回来时界面只能拿到 `create_session` 返回值里的历史，而那里面没有用量
//! （carter 的会话文件只记消息，不记 `usage`）。
//!
//! 也不能写进 carter 的会话文件：`RecordKind` 是封闭枚举，多一种记录类型会让整条
//! 会话**打不开**（见 `goal.rs` 模块头的同一段说明）。所以按会话 id 另存一份。
//!
//! ## 口径
//!
//! 每次收到一轮的 `turn_usage` 就加一笔：那一轮的用量是整轮多次模型请求的合计
//! （carter 的 `run_turn` 自己累加），这里只负责跨轮求和。重试会把同一轮再跑一遍，
//! 上一遍确实花掉了，跟着一起算 —— 这就是真实账。
//!
//! 压缩、摘要请求走的是另一条 sink，不进这里；子 agent 有自己的用量的出口，
//! 也不进主对话这份。
//!
//! 助理对话换期时历史整体清空，这份统计跟着清掉（见 `session/runner.rs`）——
//! 新的一期从零开始算。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::paths;
use crate::protocol::UsageView;

/// 一条会话的累计用量（IPC 用）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionUsage {
    /// 未命中缓存的输入。
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub thinking_tokens: u64,
    /// 缓存读 / 写单列 —— 底栏一直是这样分开显示的（命中率决定成本）。
    #[serde(default)]
    pub cache_read_tokens: u64,
    #[serde(default)]
    pub cache_write_tokens: u64,
    /// 累计成本（USD）。按每一轮当时的模型单价算好再加，模型换过也不会串。
    #[serde(default)]
    pub cost: f64,
}

impl SessionUsage {
    /// 加上一轮的用量与成本。
    pub fn add(&mut self, usage: &UsageView, cost: f64) {
        self.input_tokens += u64::from(usage.input_tokens);
        self.output_tokens += u64::from(usage.output_tokens);
        self.thinking_tokens += u64::from(usage.thinking_tokens);
        self.cache_read_tokens += u64::from(usage.cache_read_tokens);
        self.cache_write_tokens += u64::from(usage.cache_write_tokens);
        self.cost += cost;
    }
}

/// 会话 id → 文件名。与 `changes.rs::file_for` 同一条白名单：拼路径的地方不信任输入。
fn file_for(session_id: &str) -> PathBuf {
    let safe: String = session_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    paths::usage_dir().join(format!("{safe}.json"))
}

/// 读一条会话的累计用量。文件不存在或坏了就是零。
pub fn load(session_id: &str) -> SessionUsage {
    load_from(&file_for(session_id))
}

fn load_from(path: &Path) -> SessionUsage {
    read(path)
}

/// 记下一轮的用量，并往明细账里记一笔。每轮 `turn_usage` 到一次就调一次。
///
/// 累计文件只服务底栏那条统计；明细账（[`summary`]）才有时间与模型，
/// 「这一周花了多少、都花在哪个模型上」靠它算。
pub fn record(session_id: &str, model: &str, usage: &UsageView, cost: f64) -> Result<(), String> {
    if ephemeral(session_id) {
        return Ok(());
    }
    add_to(&file_for(session_id), usage, cost)?;
    log_turn(session_id, model, usage, cost);
    Ok(())
}

/// 侧边聊天（`/btw`）不落盘：它关掉即丢、不会被重新打开，界面上的统计只靠事件就够。
/// 给它写文件只会在目录里留下一堆永远没人读、也没人删的 `side-…` 文件。
fn ephemeral(session_id: &str) -> bool {
    session_id.starts_with(crate::side::SIDE_PREFIX)
}

fn add_to(path: &Path, usage: &UsageView, cost: f64) -> Result<(), String> {
    let mut stored = read(path);
    stored.add(usage, cost);
    write(path, &stored)
}

/// 会话被删、或助理对话换期时一并清掉。
pub fn remove(session_id: &str) -> bool {
    std::fs::remove_file(file_for(session_id)).is_ok()
}

fn read(path: &Path) -> SessionUsage {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<SessionUsage>(&raw).ok())
        .unwrap_or_default()
}

fn write(path: &Path, stored: &SessionUsage) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("建目录失败：{e}"))?;
    }
    let json = serde_json::to_string(stored).map_err(|e| e.to_string())?;
    // 先写临时文件再改名：中途断电不能留下半截 JSON（与 `goal.rs::save_to` 同理）。
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json).map_err(|e| format!("写 {} 失败：{e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("改名到 {} 失败：{e}", path.display()))
}

// ---------------------------------------------------------------------------
// 明细账：按天 / 按模型
// ---------------------------------------------------------------------------

/// 明细账文件名（在 `usage/` 下）。
const LOG_NAME: &str = "log.jsonl";

/// 明细账保留多久。累计文件按会话存、删会话就没了；明细账是唯一的长期账本。
const LOG_KEEP_DAYS: u64 = 120;

/// 超过这个大小就顺手清一遍。一行不到 200 字节，4 MB 够记几万轮。
const LOG_MAX_BYTES: u64 = 4 * 1024 * 1024;

/// 明细账里的一轮。字段名短一点：这个文件会一路往后追加。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    at: u64,
    #[serde(default)]
    session: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    input: u64,
    #[serde(default)]
    output: u64,
    #[serde(default)]
    thinking: u64,
    #[serde(default)]
    read: u64,
    #[serde(default)]
    write: u64,
    #[serde(default)]
    cost: f64,
}

impl Entry {
    /// 总 token 数。思考 token 已经含在 `output` 里（Anthropic 的 `output_tokens`、
    /// OpenAI 的 `completion_tokens` 都是这个口径），再加一遍会把思考算两次。
    fn tokens(&self) -> u64 {
        self.input + self.output + self.read + self.write
    }
}

/// 一天的花费。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DayCost {
    /// `2026-12-08`（本地时区）。
    pub day: String,
    pub cost: f64,
    pub tokens: u64,
}

/// 一个模型在这些天里的花费。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelCost {
    pub model: String,
    pub cost: f64,
    pub tokens: u64,
    pub turns: u64,
}

/// 用量页要的全部数字。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct UsageSummary {
    /// 最近 `days` 天，从早到晚，缺的天补零 —— 画柱状图时不该有空洞。
    pub days: Vec<DayCost>,
    /// 同期按模型聚合，花得多的在前。
    pub models: Vec<ModelCost>,
    /// 合计只算窗口内，与图上那几根柱子对得上。
    pub total_cost: f64,
    pub total_tokens: u64,
    pub turns: u64,
    /// 窗口内有记账的会话数。
    pub sessions: u32,
}

fn log_path() -> PathBuf {
    paths::usage_dir().join(LOG_NAME)
}

/// 追加一笔。写不进去只记日志，不打断这一轮 —— 账本丢了不该让对话失败。
fn log_turn(session_id: &str, model: &str, usage: &UsageView, cost: f64) {
    let entry = Entry {
        at: crate::protocol::now_ms(),
        session: session_id.to_string(),
        model: model.to_string(),
        input: u64::from(usage.input_tokens),
        output: u64::from(usage.output_tokens),
        thinking: u64::from(usage.thinking_tokens),
        read: u64::from(usage.cache_read_tokens),
        write: u64::from(usage.cache_write_tokens),
        cost,
    };
    if let Err(e) = append(&log_path(), &entry) {
        tracing::warn!(error = %e, "用量明细写不进 log.jsonl，这一轮只留在累计账里");
    }
}

fn append(path: &Path, entry: &Entry) -> Result<(), String> {
    use std::io::Write as _;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("建目录失败：{e}"))?;
    }
    let mut line = serde_json::to_string(entry).map_err(|e| e.to_string())?;
    line.push('\n');
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| format!("打开 {} 失败：{e}", path.display()))?;
    file.write_all(line.as_bytes())
        .map_err(|e| format!("写 {} 失败：{e}", path.display()))?;

    if file.metadata().map(|m| m.len()).unwrap_or(0) > LOG_MAX_BYTES {
        // 追加时不读不写整份文件，只在超过上限时顺手清一次。
        let keep_from = entry.at.saturating_sub(LOG_KEEP_DAYS * 86_400_000);
        let kept: Vec<String> = read_entries(path)
            .into_iter()
            .filter(|e| e.at >= keep_from)
            .filter_map(|e| serde_json::to_string(&e).ok())
            .collect();
        let mut body = kept.join("\n");
        if !body.is_empty() {
            body.push('\n');
        }
        let tmp = path.with_extension("jsonl.tmp");
        std::fs::write(&tmp, body).map_err(|e| format!("写 {} 失败：{e}", tmp.display()))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("改名到 {} 失败：{e}", path.display()))?;
    }
    Ok(())
}

fn read_entries(path: &Path) -> Vec<Entry> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    raw.lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// 最近 `days` 天的账：按天、按模型。
///
/// 天按**本地时区**切 —— 「今天花了多少」问的是本地的一天，不是 UTC 的。
pub fn summary(days: u32, now: u64) -> UsageSummary {
    let days = days.max(1);
    let entries = read_entries(&log_path());
    let Some(today) = local_day(now) else {
        return UsageSummary::default();
    };
    let span = i64::from(days) - 1;
    let start = today - chrono::Days::new(span.unsigned_abs());

    let mut by_day: std::collections::BTreeMap<chrono::NaiveDate, (f64, u64)> =
        std::collections::BTreeMap::new();
    let mut by_model: std::collections::HashMap<String, ModelCost> =
        std::collections::HashMap::new();
    let mut sessions = std::collections::HashSet::new();
    for e in entries {
        let Some(date) = local_day(e.at) else {
            continue;
        };
        if date < start || date > today {
            continue;
        }
        let bucket = by_day.entry(date).or_default();
        bucket.0 += e.cost;
        bucket.1 += e.tokens();
        let name = if e.model.is_empty() {
            "未知模型".to_string()
        } else {
            e.model.clone()
        };
        let row = by_model.entry(name.clone()).or_insert(ModelCost {
            model: name,
            cost: 0.0,
            tokens: 0,
            turns: 0,
        });
        row.cost += e.cost;
        row.tokens += e.tokens();
        row.turns += 1;
        if !e.session.is_empty() {
            sessions.insert(e.session);
        }
    }

    let mut out = UsageSummary::default();
    let mut date = start;
    while date <= today {
        let (cost, tokens) = by_day.get(&date).copied().unwrap_or((0.0, 0));
        out.days.push(DayCost {
            day: date.format("%Y-%m-%d").to_string(),
            cost,
            tokens,
        });
        out.total_cost += cost;
        out.total_tokens += tokens;
        date += chrono::TimeDelta::days(1);
    }
    out.models = by_model.into_values().collect();
    // 花得多的在前；持平时按名字排，结果才稳定。
    out.models.sort_by(|a, b| {
        b.cost
            .total_cmp(&a.cost)
            .then_with(|| a.model.cmp(&b.model))
    });
    out.turns = out.models.iter().map(|m| m.turns).sum();
    out.sessions = sessions.len() as u32;
    out
}

fn local_day(ms: u64) -> Option<chrono::NaiveDate> {
    use chrono::TimeZone as _;
    let local = chrono::Local
        .timestamp_millis_opt(i64::try_from(ms).ok()?)
        .single()?;
    Some(local.date_naive())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "carter-usage-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn usage(input: u32, output: u32, read: u32, write: u32) -> UsageView {
        UsageView {
            input_tokens: input,
            output_tokens: output,
            thinking_tokens: 0,
            cache_read_tokens: read,
            cache_write_tokens: write,
        }
    }

    #[test]
    fn accumulates_each_turn() {
        let dir = tmp_dir("add");
        let path = dir.join("s.json");
        add_to(&path, &usage(100, 10, 1000, 20), 0.001).unwrap();
        add_to(&path, &usage(50, 5, 500, 10), 0.002).unwrap();
        let total = load_from(&path);
        assert_eq!(
            total,
            SessionUsage {
                input_tokens: 150,
                output_tokens: 15,
                thinking_tokens: 0,
                cache_read_tokens: 1500,
                cache_write_tokens: 30,
                cost: 0.003,
            }
        );
        // 没有文件 = 零。
        assert_eq!(load_from(&dir.join("nope.json")), SessionUsage::default());
        // 坏文件 = 零，不炸。
        std::fs::write(&path, "{nope").unwrap();
        assert_eq!(load_from(&path), SessionUsage::default());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn cost_keeps_fractional_cents() {
        let dir = tmp_dir("cost");
        let path = dir.join("s.json");
        for _ in 0..1000 {
            add_to(&path, &usage(1, 1, 0, 0), 0.0001).unwrap();
        }
        assert!((load_from(&path).cost - 0.1).abs() < 1e-9);
        std::fs::remove_dir_all(&dir).ok();
    }

    fn entry(at: u64, model: &str, session: &str, cost: f64) -> Entry {
        Entry {
            at,
            session: session.into(),
            model: model.into(),
            input: 100,
            output: 10,
            thinking: 0,
            read: 0,
            write: 0,
            cost,
        }
    }

    /// 思考 token 含在 output 里，不能再加一遍。
    #[test]
    fn thinking_tokens_are_not_counted_twice() {
        let mut e = entry(0, "m", "s", 0.0);
        e.output = 10;
        e.thinking = 7;
        assert_eq!(
            e.tokens(),
            110,
            "input 100 + output 10，thinking 7 已含在 output 里"
        );
    }

    /// 明细账按天补齐、按模型聚合；窗口之外的旧账不算。
    #[test]
    fn the_summary_fills_missing_days_and_ranks_models() {
        let _g = crate::paths::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let home = tmp_dir("summaryhome");
        let prev = std::env::var_os("CARTER_APP_HOME");
        // SAFETY: 与其它改进程级环境变量的测试共用 paths::ENV_LOCK。
        unsafe { std::env::set_var("CARTER_APP_HOME", &home) };

        let out = {
            let now = crate::protocol::now_ms();
            let path = log_path();
            append(&path, &entry(now, "claude-opus-5-5", "a", 0.5)).unwrap();
            append(&path, &entry(now, "claude-opus-5-5", "b", 0.25)).unwrap();
            append(&path, &entry(now, "sonnet", "a", 0.1)).unwrap();
            // 窗口外：不该出现在近 3 天里。
            append(&path, &entry(now - 40 * 86_400_000, "old", "c", 9.0)).unwrap();
            // 坏行不炸。
            std::fs::write(
                &path,
                format!(
                    "{}{}",
                    std::fs::read_to_string(&path).unwrap(),
                    "{not json\n"
                ),
            )
            .unwrap();

            let s = summary(3, now);
            let wide = summary(60, now);
            (s, wide)
        };

        match prev {
            Some(v) => unsafe { std::env::set_var("CARTER_APP_HOME", v) },
            None => unsafe { std::env::remove_var("CARTER_APP_HOME") },
        }
        let _ = std::fs::remove_dir_all(&home);

        let (s, wide) = out;
        assert_eq!(s.days.len(), 3, "缺的天要补齐");
        assert!((s.total_cost - 0.85).abs() < 1e-9, "{:?}", s.total_cost);
        assert_eq!(s.days.last().unwrap().tokens, 330, "今天三轮，每轮 110");
        assert_eq!(s.models[0].model, "claude-opus-5-5");
        assert_eq!(s.models[0].turns, 2);
        assert_eq!(s.sessions, 2);
        // 窗口放大之后旧账才算进来。
        assert!((wide.total_cost - 9.85).abs() < 1e-9);
        assert!(wide.models.iter().any(|m| m.model == "old"));
    }

    /// 明细账超过上限时按保留期清理，正常追加不受影响。
    #[test]
    fn the_log_is_pruned_when_it_grows_too_large() {
        let dir = tmp_dir("prune");
        let path = dir.join("log.jsonl");
        let now = crate::protocol::now_ms();
        append(&path, &entry(now - 200 * 86_400_000, "old", "a", 1.0)).unwrap();
        append(&path, &entry(now, "new", "a", 2.0)).unwrap();
        // 人工把它撑到上限以上，再追加一笔触发清理。
        let mut body = std::fs::read_to_string(&path).unwrap();
        while body.len() < LOG_MAX_BYTES as usize {
            body.push_str(
                &serde_json::to_string(&entry(now - 200 * 86_400_000, "old", "a", 1.0)).unwrap(),
            );
            body.push('\n');
        }
        std::fs::write(&path, body).unwrap();
        append(&path, &entry(now, "new", "a", 3.0)).unwrap();

        let kept = read_entries(&path);
        assert!(
            kept.iter()
                .all(|e| e.at >= now - LOG_KEEP_DAYS * 86_400_000),
            "过期的账要被清掉"
        );
        assert!(kept.iter().any(|e| e.cost == 3.0), "刚追加的那笔要留下");
        std::fs::remove_dir_all(&dir).ok();
    }
}
