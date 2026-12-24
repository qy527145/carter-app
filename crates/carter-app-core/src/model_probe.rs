//! 模型连通性测试：给某个 `provider/model` 发一条最小的对话请求，看它能不能回。
//!
//! 「模型」页上几十条模型，属性（上下文、定价、能力）都是本地目录里查出来的，
//! 不代表**这条渠道此刻真的能用**：key 过期、地址填错、上游下架了这个模型名，
//! 在那一栏上都看不出来 —— 直到新对话里第一句话发出去才炸。
//!
//! 所以这里按真实会话的方式装配 provider（同样的密钥展开、代理、线协议），
//! 只发一句最短的「回复 OK」：能收到响应就是可用，同时记下首包到流结束的耗时。
//! 请求**不带工具、不带系统提示**，也不挂抓包钩子 —— 它不属于任何会话。
//!
//! ## 为什么不去逐个试「关思考」写法
//!
//! 和起标题不同（见 [`crate::title`]），测试的目的就是看**按现在的配置发出去**
//! 会不会被拒。改写请求去迎合渠道，测出来的「可用」和真正对话时不是一回事；
//! 推理模型就算把 512 个 token 全花在思考上、正文为空，只要流正常结束、没有错误，
//! 也说明这条链路是通的。
//!
//! ## 超时
//!
//! 有的网关连不上时会挂很久，界面不能一直转圈。整次往返（建连 + 读完流）共用
//! [`PROBE_TIMEOUT`]，超时按失败报回去。

use std::time::{Duration, Instant};

use futures::StreamExt;
use serde::Serialize;

use carter::config::Config;
use carter::provider::{
    ChatRequest, LlmProvider, RequestMeta, RequestPurpose, StreamChunk, WireMessage, WireRequest,
};
use carter::registry::ModelInfo;

/// 整次往返的上限。
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(30);

/// 测试请求的正文。要求极短回答，省 token 也省等待。
pub const PROBE_PROMPT: &str = "Reply with the single word OK.";

/// 测试请求的 `max_tokens`。给推理模型留出思考的余量，不然可能被思考吃光。
pub const PROBE_MAX_TOKENS: u32 = 512;

/// 回传的正文最多留这么多**字符**（界面展示用，真正回复通常就几个字）。
const REPLY_MAX_CHARS: usize = 500;

/// 一次测试的结果。`ok = false` 时看 `error`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelProbe {
    pub ok: bool,
    /// 从发出请求到响应流结束的毫秒数（解析模型失败时为 0）。
    pub latency_ms: u64,
    /// 模型回复的正文（已去首尾空白、截断）。正文为空时为 `None`。
    pub reply: Option<String>,
    pub error: Option<String>,
}

impl ModelProbe {
    fn fail(error: impl Into<String>, latency_ms: u64) -> Self {
        Self {
            ok: false,
            latency_ms,
            reply: None,
            error: Some(error.into()),
        }
    }
}

/// 按模型引用测一次：`provider/model`。
///
/// 解析失败（meta 写错、渠道没配、缓存不在）也作为 `ok = false` 的结果返回 ——
/// 界面把原因直接挂在该模型卡片上，与其他失败一视同仁。
pub async fn probe(config: &Config, cache_json: &str, model_ref: &str) -> ModelProbe {
    let resolved = match crate::catalog::resolve_provider(config, cache_json, model_ref, Vec::new())
    {
        Ok(r) => r,
        Err(e) => return ModelProbe::fail(e.to_string(), 0),
    };
    probe_provider(resolved.provider.as_ref(), &resolved.model).await
}

/// 已经装配好 provider 的版本（测试用，也方便以后别处复用）。
pub async fn probe_provider(provider: &dyn LlmProvider, model: &ModelInfo) -> ModelProbe {
    let started = Instant::now();
    let elapsed = || started.elapsed().as_millis() as u64;
    match tokio::time::timeout(PROBE_TIMEOUT, one_shot(provider, model)).await {
        Ok(Ok(reply)) => ModelProbe {
            ok: true,
            latency_ms: elapsed(),
            reply,
            error: None,
        },
        Ok(Err(e)) => ModelProbe::fail(e, elapsed()),
        Err(_) => ModelProbe::fail(
            format!("请求超时（{} 秒内没有完成）", PROBE_TIMEOUT.as_secs()),
            elapsed(),
        ),
    }
}

async fn one_shot(provider: &dyn LlmProvider, model: &ModelInfo) -> Result<Option<String>, String> {
    let mut wire = WireRequest::new(model.api_name.clone());
    wire.messages = vec![WireMessage::user_text(PROBE_PROMPT)];
    wire.max_tokens = Some(PROBE_MAX_TOKENS.min(model.max_output_tokens.max(1)));
    wire.meta = RequestMeta {
        purpose: RequestPurpose::MainTurn,
        ..Default::default()
    };
    let req = ChatRequest {
        protocol: None,
        wire,
    };

    let mut stream = provider.stream(req).await.map_err(|e| e.to_string())?;
    let mut text = String::new();
    let mut responded = false;
    while let Some(ev) = stream.next().await {
        match ev.map_err(|e| e.to_string())? {
            StreamChunk::TextDelta { text: t, .. } => {
                responded = true;
                text.push_str(&t);
            }
            StreamChunk::Error { error } => return Err(error),
            // 其余事件（思考、工具调用分片、用量、结束）都说明上游确实回了东西。
            StreamChunk::MessageStart { .. }
            | StreamChunk::BlockStart { .. }
            | StreamChunk::ThinkingDelta { .. }
            | StreamChunk::ToolCallDelta { .. }
            | StreamChunk::BlockStop { .. }
            | StreamChunk::Usage { .. }
            | StreamChunk::Finish { .. } => responded = true,
        }
    }
    if !responded {
        return Err("上游没有返回任何内容".into());
    }
    let reply = text.trim();
    Ok((!reply.is_empty()).then(|| truncate(reply, REPLY_MAX_CHARS)))
}

fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use carter::provider::EventStream;
    use std::sync::Mutex;

    fn model() -> ModelInfo {
        serde_json::from_str(
            r#"{"provider":"p","api_name":"real-model","context_window":1000,
                "max_output_tokens":100,"tokenizer":"t",
                "pricing":{"input":0.0,"output":0.0}}"#,
        )
        .expect("ModelInfo 的 JSON 形状")
    }

    type Reply = Box<dyn Fn() -> Vec<carter::Result<StreamChunk>> + Send + Sync>;

    struct Fake {
        reply: Reply,
        last: Mutex<Option<ChatRequest>>,
    }

    impl Fake {
        fn new(
            reply: impl Fn() -> Vec<carter::Result<StreamChunk>> + Send + Sync + 'static,
        ) -> Self {
            Self {
                reply: Box::new(reply),
                last: Mutex::new(None),
            }
        }
    }

    #[async_trait::async_trait]
    impl LlmProvider for Fake {
        async fn stream(&self, req: ChatRequest) -> carter::Result<EventStream> {
            *self.last.lock().unwrap() = Some(req);
            let chunks = (self.reply)();
            Ok(Box::pin(futures::stream::iter(chunks)))
        }
    }

    #[tokio::test]
    async fn a_text_reply_is_ok_and_carries_the_reply_and_request_shape() {
        let fake = Fake::new(|| {
            vec![
                Ok(StreamChunk::TextDelta {
                    index: 0,
                    text: "OK".into(),
                }),
                Ok(StreamChunk::Finish {
                    reason: llm_adapt_core::FinishReason::Stop,
                }),
            ]
        });
        let out = probe_provider(&fake, &model()).await;
        assert!(out.ok, "{out:?}");
        assert_eq!(out.reply.as_deref(), Some("OK"));
        assert!(out.error.is_none());
        let req = fake.last.lock().unwrap().clone().expect("发过一次请求");
        assert_eq!(req.wire.model, "real-model");
        assert_eq!(req.wire.max_tokens, Some(100));
        assert_eq!(req.wire.messages.len(), 1);
        assert!(req.wire.tools.is_empty());
    }

    #[tokio::test]
    async fn a_provider_error_is_reported() {
        struct Failing;
        #[async_trait::async_trait]
        impl LlmProvider for Failing {
            async fn stream(&self, _req: ChatRequest) -> carter::Result<EventStream> {
                Err(carter::CarterError::Provider("401 invalid key".into()))
            }
        }
        let out = probe_provider(&Failing, &model()).await;
        assert!(!out.ok);
        assert!(out.error.unwrap().contains("401 invalid key"));
        assert!(out.reply.is_none());
    }

    #[tokio::test]
    async fn an_in_stream_error_chunk_fails_the_probe() {
        let fake = Fake::new(|| {
            vec![
                Ok(StreamChunk::TextDelta {
                    index: 0,
                    text: "partial".into(),
                }),
                Ok(StreamChunk::Error {
                    error: "overloaded".into(),
                }),
            ]
        });
        let out = probe_provider(&fake, &model()).await;
        assert!(!out.ok);
        assert_eq!(out.error.as_deref(), Some("overloaded"));
    }

    #[tokio::test]
    async fn an_empty_stream_is_a_failure() {
        let fake = Fake::new(Vec::new);
        let out = probe_provider(&fake, &model()).await;
        assert!(!out.ok);
        assert!(out.error.is_some());
    }

    #[tokio::test]
    async fn a_thinking_only_reply_still_counts_as_available() {
        let fake = Fake::new(|| {
            vec![Ok(StreamChunk::ThinkingDelta {
                index: 0,
                text: "hmm".into(),
                signature_delta: None,
            })]
        });
        let out = probe_provider(&fake, &model()).await;
        assert!(out.ok);
        assert!(out.reply.is_none());
    }

    #[test]
    fn truncates_by_characters_not_bytes() {
        assert_eq!(truncate("你好世界", 2), "你好…");
        assert_eq!(truncate("OK", 2), "OK");
    }
}
