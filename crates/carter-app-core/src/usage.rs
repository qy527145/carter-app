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

/// 记下一轮的用量。每轮 `turn_usage` 到一次就调一次，往已有的数上加。
pub fn record(session_id: &str, usage: &UsageView, cost: f64) -> Result<(), String> {
    if ephemeral(session_id) {
        return Ok(());
    }
    add_to(&file_for(session_id), usage, cost)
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
}
