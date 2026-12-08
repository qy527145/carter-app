//! 结构化输出与「关思考」的渠道适配。
//!
//! 这两件事都只能贴着线协议做：
//!
//! * **结构化输出**由 IR 的 `ResponseFormat` 表达。三个协议各有一段编码器
//!   （`llm_adapt_core`）：Chat Completions 用 `response_format`，Responses 用
//!   `text.format`，Anthropic 用 `output_config.format`。调用方只需要给 schema。
//! * **关思考**没有统一的 IR 字段。`WireRequest.thinking` 表达的是「用多少思考」，
//!   不是「一点都不要」；Chat Completions 的编码器甚至不读它。所以只能把各家字段
//!   塞进 `extra`，由 [`SwitchOff`] 逐个试。
//!
//! ## 为什么逐个试
//!
//! Chat Completions 没有统一的关思考写法：DeepSeek / GLM / Kimi / 豆包认
//! `thinking: {"type":"disabled"}`，OpenAI / Gemini 兼容端点认
//! `reasoning_effort: "none"`，千问认 `enable_thinking: false`。严格的渠道会因为
//! 不认识的字段 400，所以第一轮把三种一起发，被拒再逐个单独试。
//!
//! Anthropic 认 `thinking: {"type":"disabled"}`；但 **Claude Opus 5.5 / Sonnet 5.5
//! 不允许关思考**（会 400），Fable 5 系列则始终开着。`SwitchOff` 在全部写法都被拒时
//! 不带字段重发一次 —— 那些模型本来就不接受这个参数，不该因此丢掉结果。
//!
//! ## 与结构化输出的先后
//!
//! 带 schema 的请求被拒时，400 分不清是「不认思考字段」还是「不认 schema」。
//! [`SwitchOff`] 不在这时挨个换写法，而是把拒绝直接交回去，由调用方决定降不降格式
//! （见 `assistant::eval::judge_call` 的三级降级）。否则一个两样都不认的严格渠道，
//! 要先陪着 schema 把每种写法试一遍、再陪着纯文本试一遍，一次判定打出近十个请求。

use std::sync::Arc;

use carter::provider::{ChatRequest, EventStream, LlmProvider};

/// 一组关思考字段：`(请求体里的键, JSON 字面量或普通字符串)`。
pub type SwitchFields = &'static [(&'static str, &'static str)];

pub const THINKING_DISABLED: &str = r#"{"type":"disabled"}"#;

pub const ANTHROPIC_STEPS: &[SwitchFields] = &[&[("thinking", THINKING_DISABLED)]];

pub const RESPONSES_STEPS: &[SwitchFields] = &[&[("reasoning", r#"{"effort":"none"}"#)]];

/// Chat Completions 各家的写法：`thinking`（DeepSeek、GLM、Kimi、豆包等）、
/// `reasoning_effort`（OpenAI、DeepSeek、Gemini 兼容端点等）、`enable_thinking`（千问）。
pub const CHAT_STEPS: &[SwitchFields] = &[
    &[
        ("thinking", THINKING_DISABLED),
        ("reasoning_effort", "none"),
        ("enable_thinking", "false"),
    ],
    &[("reasoning_effort", "none")],
    &[("thinking", THINKING_DISABLED)],
    &[("enable_thinking", "false")],
];

/// 这个渠道关思考的写法，按顺序试。
///
/// 协议由 carter 从 `kind` 解析（认别名、未知值归到 Chat Completions），这里不再维护
/// 一份映射，所以任何 `kind` 都有写法。
pub fn switch_steps(kind: &str) -> &'static [SwitchFields] {
    let config = carter::config::ProviderConfig {
        kind: kind.to_string(),
        ..Default::default()
    };
    match config.protocol().as_str() {
        llm_adapt_core::ProtocolId::ANTHROPIC => ANTHROPIC_STEPS,
        llm_adapt_core::ProtocolId::OPENAI_RESPONSES => RESPONSES_STEPS,
        _ => CHAT_STEPS,
    }
}

/// 给 provider 套一层：请求里带上「别思考」字段；渠道不认这种写法就换下一种，
/// 都不认才去掉字段把**同一个请求**原样发一次。
///
/// 判定与标题共用这一层。判定还额外要结构化输出，降级顺序在
/// `assistant::eval::judge_call` 里。
pub struct SwitchOff {
    inner: Arc<dyn LlmProvider>,
    steps: Vec<Vec<(&'static str, serde_json::Value)>>,
}

impl SwitchOff {
    pub fn new(inner: Arc<dyn LlmProvider>, steps: &[SwitchFields]) -> Self {
        let steps = steps
            .iter()
            .map(|fields| {
                fields
                    .iter()
                    .map(|(k, v)| {
                        // 值可能是 JSON 字面量（`{"type":"disabled"}`），也可能是普通字符串。
                        let value = serde_json::from_str(v)
                            .unwrap_or_else(|_| serde_json::Value::String(v.to_string()));
                        (*k, value)
                    })
                    .collect()
            })
            .collect();
        Self { inner, steps }
    }
}

#[async_trait::async_trait]
impl LlmProvider for SwitchOff {
    async fn stream(&self, req: ChatRequest) -> carter::Result<EventStream> {
        // 用 `extra` 而不是 IR 的 `thinking` 字段：IR 里那个是「用多少思考」，
        // 表达不了「一点都不要」，而且 chat completions 的编码器根本不读它。
        // `extra` 是原样并进请求体的通道 —— 这正是它存在的理由。
        // 带 schema 的请求被拒：先让调用方决定降不降格式，不在这里挨个换写法。
        let structured = req.wire.response_format != llm_adapt_core::ResponseFormat::Text;
        for fields in &self.steps {
            let mut with = req.clone();
            for (key, value) in fields {
                with.wire.extra.insert((*key).into(), value.clone());
            }
            match self.inner.stream(with).await {
                // 只有「请求本身不被接受」才值得换写法。空输出 / 超时 / 限流之类
                // 换了也没用，原样交回给上层的重试逻辑。
                Err(carter::CarterError::Llm(ref le)) if is_rejected(le) && !structured => {}
                other => return other,
            }
        }
        tracing::warn!(
            model = %req.wire.model,
            "渠道拒绝了所有关思考的写法，请求不带这些字段重发"
        );
        self.inner.stream(req).await
    }
}

/// 上游的拒绝是「请求体/参数不被接受」，而不是限流或网络问题。
pub fn is_rejected(err: &llm_adapt_core::LLMError) -> bool {
    use llm_adapt_core::LLMError;
    match err {
        LLMError::Validation { .. } | LLMError::Unsupported { .. } => true,
        LLMError::Provider { ctx, .. } => matches!(ctx.http_status, Some(400 | 422)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_protocol_gets_its_own_steps() {
        assert_eq!(switch_steps("anthropic"), ANTHROPIC_STEPS);
        assert_eq!(switch_steps("openai_responses"), RESPONSES_STEPS);
        assert_eq!(switch_steps("openai_chat"), CHAT_STEPS);
        // 别名与未知值都落到 Chat Completions：那里至少有三种写法可试。
        assert_eq!(switch_steps("deepseek"), CHAT_STEPS);
    }
}
