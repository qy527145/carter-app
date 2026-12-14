//! `memory_archive`：读写个人档案的四份 Markdown。
//!
//! 给「建立个人档案」那条会话用：它要先把历史对话压成事实，再写进档案。走这个
//! 工具而不是直接 `write` 文件，是为了守住两条约束 —— 每行必须带出处锚点（没锚点
//! 的行直接丢），改写前留旧版（见 `memory::write_file`）。

use serde_json::{Value, json};

use carter::tools::{Tool, ToolResult};

use crate::memory;

pub struct ArchiveTool;

const DESCRIPTION: &str = "\
读写个人档案：四份 Markdown（profile.md 画像 / preferences.md 偏好 / feedback.md 纠正 / \
work.md 手头的事），每行一条事实，必须以出处锚点结尾。

- list：看四个文件各有多少条、第一条预览。
- read：读某个文件的完整正文。
- write：用**完整正文**覆盖某个文件；lines 是字符串数组，每条不带“- ”前缀，\
  必须以 ^m:<来源> 或 ^s:<会话>#<轮次> 结尾。系统数据写 ^m:system，历史对话写 \
  ^m:<那个会话的 id>。没有出处的行会被丢弃，并在回执里告诉你丢了几条。
- mark：整理结束后记下进度：last_day=YYYY-MM-DD。下次从这里之后接着整理。";

#[async_trait::async_trait]
impl Tool for ArchiveTool {
    fn name(&self) -> &str {
        "memory_archive"
    }

    fn description(&self) -> &str {
        DESCRIPTION
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["list", "read", "write", "mark"],
                    "description": "list / read / write / mark"
                },
                "file": {
                    "type": "string",
                    "enum": ["profile.md", "preferences.md", "feedback.md", "work.md"],
                    "description": "read / write 必填"
                },
                "lines": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "write 必填：文件的完整正文，每条一条事实，不带“- ”前缀"
                },
                "last_day": {
                    "type": "string",
                    "description": "mark 必填：整理进度，YYYY-MM-DD"
                }
            },
            "required": ["action"]
        })
    }

    async fn execute(&self, args: Value) -> ToolResult {
        let action = args.get("action").and_then(Value::as_str).unwrap_or("");
        match action {
            "list" => match serde_json::to_string_pretty(&memory::list()) {
                Ok(s) => ToolResult::ok(s),
                Err(e) => ToolResult::err(format!("memory_archive: 列表失败：{e}")),
            },
            "read" => {
                let Some(name) = args.get("file").and_then(Value::as_str) else {
                    return ToolResult::err("memory_archive: read 需要 file");
                };
                if memory::domain_of(name).is_none() {
                    return ToolResult::err(format!(
                        "memory_archive: 不认识的文件 {name}，只能是 profile.md / preferences.md / \
                         feedback.md / work.md"
                    ));
                }
                match memory::read_file(name) {
                    Some(text) if !text.trim().is_empty() => ToolResult::ok(text),
                    _ => ToolResult::ok("（空）"),
                }
            }
            "write" => {
                let Some(name) = args.get("file").and_then(Value::as_str) else {
                    return ToolResult::err("memory_archive: write 需要 file");
                };
                let raw: Vec<String> = match args.get("lines") {
                    Some(Value::Array(a)) => a
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect(),
                    // 模型偶尔会把整篇塞成一个字符串；按行拆开也收。
                    Some(Value::String(s)) => s.lines().map(str::to_string).collect(),
                    _ => Vec::new(),
                };
                if raw.is_empty() {
                    return ToolResult::err("memory_archive: write 需要 lines");
                }
                let mut lines: Vec<String> = Vec::new();
                let mut dropped = 0;
                for l in raw {
                    match memory::clean_line(&l) {
                        Some(x) => {
                            if !lines
                                .iter()
                                .any(|y| memory::strip_anchors(y) == memory::strip_anchors(&x))
                            {
                                lines.push(x);
                            } else {
                                dropped += 1;
                            }
                        }
                        None => dropped += 1,
                    }
                }
                if lines.is_empty() {
                    return ToolResult::err(
                        "memory_archive: 没有可写的行 —— 每条事实必须以 ^m: 或 ^s: 出处结尾",
                    );
                }
                match memory::write_file(name, &lines) {
                    Ok(n) => ToolResult::ok(format!(
                        "写入 {name}：{n} 条{}",
                        if dropped > 0 {
                            format!("，丢弃 {dropped} 条（没出处 / 太长 / 重复）")
                        } else {
                            String::new()
                        }
                    )),
                    Err(e) => ToolResult::err(format!("memory_archive: 写盘失败：{e}")),
                }
            }
            "mark" => {
                let day = args
                    .get("last_day")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                let b = day.as_bytes();
                let ok = b.len() == 10
                    && b[4] == b'-'
                    && b[7] == b'-'
                    && day.chars().all(|c| c.is_ascii_digit() || c == '-');
                if !ok {
                    return ToolResult::err("memory_archive: mark 需要 last_day=YYYY-MM-DD");
                }
                let mut state = memory::load_state();
                if day > state.last_day.as_str() {
                    state.last_day = day.to_string();
                    if let Err(e) = memory::save_state(&state) {
                        return ToolResult::err(format!("memory_archive: 记进度失败：{e}"));
                    }
                }
                ToolResult::ok(format!("整理进度已记到 {day}"))
            }
            _ => ToolResult::err("memory_archive: action 只支持 list / read / write / mark"),
        }
    }
}
