//! `assistant_push`：助理把一条资讯主动推给老板。
//!
//! 只在「选题会话」里挂（见 [`crate::assistant::push`]）。它做四件事，一次做完：
//! 记进状态（去重与限流靠它）、写进助理对话（老板读到的那一条，追问接在后面）、
//! 进工作流、发一条系统通知。
//!
//! ## 为什么是个工具，不是解析正文
//!
//! 与 `assistant_report` 同一个理由：**要不要推、推了什么**必须可判定。从一段话里
//! 捞标题靠不住 —— 模型会复述、会写「这条可能有用」。参数是结构化的，推没推得出来
//! 一目了然；没调用就是这一轮没有值得推的，运行时据此把时钟往前拨，不会十秒后再问一遍。
//!
//! ## 为什么要挡重复
//!
//! 提示词里已经给了「最近推过的」，但模型偶尔会漏看。真正的闸门放在这里：同一个
//! 标题（或包含关系）一天内出现第二次，直接拒绝，并告诉它为什么。

use std::sync::Arc;

use serde_json::{Value, json};

use carter::tools::{Tool, ToolResult};

use crate::assistant::push::{self, PushLink};
use crate::shell::AppShell;

/// 同一天里同一个标题最多推一次。超过就拒绝 —— 重复推送比不推更烦人。
const DEDUPE_WINDOW_MS: u64 = 24 * 60 * 60 * 1000;

pub struct AssistantPushTool {
    shell: Arc<AppShell>,
}

impl AssistantPushTool {
    pub fn new(shell: Arc<AppShell>) -> Self {
        Self { shell }
    }
}

fn text(args: &Value, key: &str) -> String {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_string()
}

fn parse(args: &Value) -> Result<(String, String, String, String, Vec<PushLink>), String> {
    let title = text(args, "title");
    if title.is_empty() {
        return Err("缺少 title：一行能抓住重点、但不夸张的标题".into());
    }
    let summary = text(args, "summary");
    if summary.is_empty() {
        return Err("缺少 summary：两三句话说清是什么、为什么现在值得知道".into());
    }
    let mut links = Vec::new();
    for l in args
        .get("links")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let url = l
            .get("url")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        if url.is_empty() {
            continue;
        }
        let title = l
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        links.push(PushLink {
            title: title.to_string(),
            url: url.to_string(),
        });
    }
    Ok((
        text(args, "topic"),
        title,
        summary,
        text(args, "why"),
        links,
    ))
}

#[async_trait::async_trait]
impl Tool for AssistantPushTool {
    fn name(&self) -> &str {
        "assistant_push"
    }

    fn description(&self) -> &str {
        "把一条资讯主动推给老板。只在真的高度匹配时调用；没有值得推的，就什么都不做。\n\
         推了之后它会出现在助理对话里，老板可以接着追问 —— 所以正文要写成「一条消息」，\
         不是一份报告。\n\
         * title：一行标题，能抓住重点但不夸张，不要标题党；\n\
         * summary：两三句话，说清是什么、为什么现在值得知道；\n\
         * why：**为什么推给他** —— 对上的是哪条偏好、哪件他在意的事。这一句是可信度的来源，\
           写不出具体理由就别推；\n\
         * links：原始来源，至少一条（标题 + URL）。老板核对时点得进去；\n\
         * topic：归到哪个主题，一句话。\n\
         同一个标题一天内推过一次会被拒绝 —— 别换个说法再推一遍。"
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "topic": { "type": "string", "description": "主题，比如「AI 编程工具」「你盯的那家公司」" },
                "title": { "type": "string", "description": "一行标题，抓重点不夸张" },
                "summary": { "type": "string", "description": "两三句话：是什么、为什么现在值得知道" },
                "why": { "type": "string", "description": "为什么推给他：对上的是哪条偏好或哪件事" },
                "links": {
                    "type": "array",
                    "description": "原始来源，至少一条",
                    "items": {
                        "type": "object",
                        "properties": {
                            "title": { "type": "string", "description": "来源标题" },
                            "url": { "type": "string", "description": "链接" }
                        },
                        "required": ["url"]
                    }
                }
            },
            "required": ["title", "summary", "why"]
        })
    }

    async fn execute(&self, args: Value) -> ToolResult {
        let (topic, title, summary, why, links) = match parse(&args) {
            Ok(v) => v,
            Err(e) => return ToolResult::err(format!("assistant_push: {e}")),
        };
        let now = crate::protocol::now_ms();
        let dup = self
            .shell
            .assistant
            .read(|s| s.pushed_recently(&title, now, DEDUPE_WINDOW_MS));
        if dup {
            return ToolResult::err(format!(
                "assistant_push: 「{title}」今天已经推过了，换一条，或者这轮就不推"
            ));
        }
        let item = push::new_item(topic, title.clone(), summary, why, links);
        let saved = self.shell.assistant.with(|s| s.remember_push(item.clone()));
        if let Err(e) = saved {
            return ToolResult::err(format!("assistant_push: 记录这条推送失败：{e}"));
        }
        crate::assistant::chat::push_item(&self.shell, &item);
        ToolResult::ok(format!("已推给老板：「{title}」。不需要再复述一遍。"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_push_needs_a_title_and_a_summary() {
        let err = parse(&json!({"title": "", "summary": "s", "why": "w"})).unwrap_err();
        assert!(err.contains("title"), "{err}");
        let err = parse(&json!({"title": "t", "summary": "", "why": "w"})).unwrap_err();
        assert!(err.contains("summary"), "{err}");
    }

    #[test]
    fn links_without_a_url_are_dropped() {
        let (_, _, _, _, links) = parse(&json!({
            "title": "t",
            "summary": "s",
            "why": "w",
            "links": [
                {"title": "没有链接"},
                {"title": "有链接", "url": " https://example.com "}
            ]
        }))
        .unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].url, "https://example.com");
    }
}
