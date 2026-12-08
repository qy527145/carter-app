//! Jev 决策模型：把一批新事件交给 `/v1/decisions`，拿回同一个决定。
//!
//! 工单判定有两个引擎（见 [`super::JudgeEngine`]）：
//!
//! * **大语言模型**：按「工单评估」场景的回落链挑一个模型，一次无工具的对话调用，
//!   回答里抠 JSON。
//! * **Jev 决策模型**：把同一段提示词交给 `POST {base}/v1/decisions`，由它直接回
//!   决定。适合「判定」已经被训成专用模型、比通用对话模型更省更稳的场景。
//!
//! 两条路输出的是**同一个** [`Raw`]，之后都走 [`super::eval::validate`] —— 决定
//! 能不能执行由应用校验，不因为换了引擎就放宽。接口形状：
//!
//! ```text
//! POST {base}/v1/decisions
//! Authorization: Bearer <key>        # 本地服务可省略
//! Content-Type: application/json
//!
//! {"model":"decision-model-preview","input":"…提示词…",
//!  "response_format":{"type":"json_object"}}
//!
//! → {"decision":"accept","rule":"…","title":"…","task":"…","reason":"…"}
//! ```
//!
//! 响应解析刻意做得宽：顶层就是决定、包在 `result` / `data` 里、或者像对话接口那样
//! 把 JSON 放在 `output_text` / `text` / `content` / `choices[0].message.content`
//! 里，都认。自建服务不必为了接这个功能改自己的返回格式。

use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Value, json};

use super::eval::{self, Raw};
use crate::app_settings::AppSettings;

/// 判定一次最多等多久。判定卡住时运行时会把事件记成「判断失败」，下一轮再来。
const TIMEOUT: Duration = Duration::from_secs(60);

/// 错误正文截多长。网关有时会把整页 HTML 塞回来。
const SNIPPET: usize = 300;

/// 默认模型名。Jev 的预览版就叫这个；用户可以在设置里改。
pub const DEFAULT_MODEL: &str = "decision-model-preview";

/// 一份可用的 Jev 配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
}

impl Config {
    /// 从应用设置里取。没配地址就是「这个引擎没开」，判定会带着一句能照着改的话失败。
    pub fn from_settings(s: &AppSettings) -> Result<Self, String> {
        Self::new(&s.decision_base_url, &s.decision_model, &s.decision_api_key)
    }

    /// 直接用三个值构造：设置页的「测试」按钮要能测**还没保存**的那份配置。
    pub fn new(base_url: &str, model: &str, api_key: &str) -> Result<Self, String> {
        let base = base_url.trim().trim_end_matches('/').to_string();
        if base.is_empty() {
            return Err("还没有配置 Jev 决策模型（设置 → 工单判定）".into());
        }
        let model = if model.trim().is_empty() {
            DEFAULT_MODEL.to_string()
        } else {
            model.trim().to_string()
        };
        Ok(Self {
            base_url: base,
            model,
            api_key: api_key.trim().to_string(),
        })
    }

    /// 真正要 POST 的地址。
    ///
    /// 与语音转写同一种拼法：已经指向 `/decisions` 就原样用；填到 `/v1` 为止只补
    /// 尾段；只给域名或网关前缀时补 `/v1/decisions`。少补一层 `/v1` 会打到前端的
    /// SPA 兜底上，拿回一整张 HTML —— 所以响应不像决定时必须报错，而不是把网页
    /// 正文当成理由。
    pub fn endpoint(&self) -> String {
        let base = self.base_url.trim().trim_end_matches('/');
        if base.ends_with("/decisions") {
            base.to_string()
        } else if base.ends_with("/v1") {
            format!("{base}/decisions")
        } else {
            format!("{base}/v1/decisions")
        }
    }
}

/// 一次判定。成功返回原样的决定，失败返回一句能照着改的话。
pub async fn call(cfg: &Config, prompt: &str) -> Result<Raw, String> {
    let settings = AppSettings::load();
    let (status, body) = post(cfg, &settings, prompt).await?;
    if !status.is_success() {
        return Err(format!(
            "{}（{}）",
            explain(status.as_u16(), &body),
            cfg.endpoint()
        ));
    }
    parse_reply(&body)
}

/// 一次「测试」的结果。失败也带回来，界面上要能显示**实际打到的地址**。
#[derive(Debug, Clone, Serialize)]
pub struct TestOutcome {
    pub endpoint: String,
    pub model: String,
    pub latency_ms: u64,
    /// 接口可用：HTTP 2xx，且响应里能抠出一个决定。
    pub ok: bool,
    /// 模型给的决定（`accept` / `attach` / `ignore`）。失败时为空。
    pub decision: String,
    /// 模型给的理由。
    pub reason: String,
    /// 失败时一句能照着改的话；成功时为 `None`。
    pub error: Option<String>,
}

/// 测一段配置是否可用：拿一段最小的示例事件走一遍完整请求。
///
/// 用示例而不是「当前观察源的第一个事件」：测试按钮应该在任何时候都能点，哪怕
/// 还没建观察源；判定质量由真实的接单流程回答。
pub async fn test(cfg: Result<Config, String>) -> TestOutcome {
    let started = Instant::now();
    let mut out = TestOutcome {
        endpoint: String::new(),
        model: String::new(),
        latency_ms: 0,
        ok: false,
        decision: String::new(),
        reason: String::new(),
        error: None,
    };
    let cfg = match cfg {
        Ok(c) => c,
        Err(e) => {
            out.error = Some(e);
            return out;
        }
    };
    out.endpoint = cfg.endpoint();
    out.model = cfg.model.clone();

    let settings = AppSettings::load();
    match post(&cfg, &settings, SAMPLE_PROMPT).await {
        Ok((status, body)) => {
            out.latency_ms = started.elapsed().as_millis() as u64;
            if !status.is_success() {
                out.error = Some(explain(status.as_u16(), &body));
            } else {
                match parse_reply(&body) {
                    Ok(raw) => {
                        out.ok = true;
                        out.decision = raw.decision.trim().to_string();
                        out.reason = raw.reason.unwrap_or_default();
                    }
                    Err(e) => out.error = Some(e),
                }
            }
        }
        Err(e) => {
            out.latency_ms = started.elapsed().as_millis() as u64;
            out.error = Some(e);
        }
    }
    out
}

/// 测试用的最小提示词：一条规则、一张没有的工单、一行事件。
///
/// 规则故意写得毫无歧义（事件里出现 `smoke-test` 就接单），这样「回了 ignore」也
/// 能说明链路是通的 —— 测试测的是地址 / 密钥 / 模型名，不是判定质量。
const SAMPLE_PROMPT: &str = "\
## 启用的接单规则

- 连接自检：事件里出现 smoke-test 就接单，标题写「连接自检」，任务写「回一句收到」。

## 已有工单

（没有）

## 新事件（来源：连接测试）

- smoke-test: 判定链路自检";

/// 发一次请求，返回状态码与正文。
///
/// HTTP 错误状态**不算**这里的失败 —— 怎么解读是调用方的事（判定要转成一句
/// 给用户看的话，测试要把细节带回去）。
async fn post(
    cfg: &Config,
    settings: &AppSettings,
    prompt: &str,
) -> Result<(reqwest::StatusCode, String), String> {
    let mut builder = reqwest::Client::builder().timeout(TIMEOUT);
    builder = if settings.http_proxy.trim().is_empty() {
        builder.no_proxy()
    } else {
        builder.proxy(
            reqwest::Proxy::all(settings.http_proxy.trim())
                .map_err(|e| format!("代理地址不对：{e}"))?,
        )
    };
    let client = builder
        .build()
        .map_err(|e| format!("建 HTTP 客户端失败：{e}"))?;

    let body = json!({
        "model": cfg.model,
        "input": prompt,
        "response_format": { "type": "json_object" },
    });
    let mut req = client.post(cfg.endpoint()).json(&body);
    if !cfg.api_key.is_empty() {
        req = req.bearer_auth(&cfg.api_key);
    }
    let resp = req.send().await.map_err(|e| {
        let via = settings.http_proxy.trim();
        if e.is_timeout() {
            format!("决策模型超时：{e}")
        } else if via.is_empty() {
            format!("连不上决策模型：{e}")
        } else {
            format!("连不上决策模型：{e}（走了代理 {via}）")
        }
    })?;
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    Ok((status, body))
}

/// 把响应正文解析成一个决定。
///
/// 判断顺序：顶层就是决定 → 常见包装里的文本 → 整段正文当 JSON 抠。
pub fn parse_reply(body: &str) -> Result<Raw, String> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Err("决策模型没有返回内容".into());
    }
    if looks_like_html(trimmed) {
        return Err(web_page_hint());
    }
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        if let Some(raw) = raw_in(&v) {
            return Ok(raw);
        }
        if let Some(text) = reply_text(&v) {
            return eval::parse(&text)
                .map_err(|e| format!("{e}（决策模型原话：{}）", concise(&text)));
        }
        return Err(format!(
            "决策模型返回了 JSON，但里面没有决定：{}",
            concise(trimmed)
        ));
    }
    eval::parse(trimmed).map_err(|e| format!("{e}（决策模型原话：{}）", concise(trimmed)))
}

/// 在 JSON 里找「本身就是决定」的那一层。顶层与常见的包装字段都看。
fn raw_in(v: &Value) -> Option<Raw> {
    if v.get("decision").is_some() {
        return serde_json::from_value::<Raw>(v.clone()).ok();
    }
    for key in ["result", "data", "response"] {
        if let Some(inner) = v.get(key)
            && let Some(raw) = raw_in(inner)
        {
            return Some(raw);
        }
    }
    None
}

/// 从对话式返回里把正文掏出来。
fn reply_text(v: &Value) -> Option<String> {
    for key in ["output_text", "text", "content", "output", "message", "choices"] {
        if let Some(t) = text_in(&v[key]) {
            return Some(t);
        }
    }
    None
}

/// 在一棵 JSON 子树里找文本：字符串直接用；数组逐项拼；对象看几个固定字段。
fn text_in(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        Value::Array(items) => {
            let mut out = String::new();
            for item in items {
                if let Some(t) = text_in(item) {
                    out.push_str(&t);
                    out.push('\n');
                }
            }
            (!out.trim().is_empty()).then_some(out)
        }
        Value::Object(map) => {
            for key in ["text", "content", "output_text", "message"] {
                if let Some(t) = map.get(key).and_then(text_in) {
                    return Some(t);
                }
            }
            None
        }
        _ => None,
    }
}

/// 把 HTTP 错误翻成一句能照着改的话。
fn explain(code: u16, body: &str) -> String {
    let snippet = concise(body);
    let tail = if snippet.is_empty() {
        String::new()
    } else {
        format!("：{snippet}")
    };
    match code {
        401 | 403 => format!("密钥不对或没有权限（HTTP {code}）{tail}"),
        404 => format!(
            "这个地址没有决策接口（HTTP 404）{tail}。Jev 一般挂在 …/v1/decisions；\
             确认地址指向的是模型服务，而不是网页或管理后台"
        ),
        422 => format!("决策模型不接受这份请求（HTTP 422）{tail}"),
        429 => format!("接口限流或额度用完了（HTTP 429）{tail}"),
        500..=599 => format!("决策服务出错（HTTP {code}）{tail}"),
        _ => format!("决策接口返回 HTTP {code}{tail}"),
    }
}

/// 200 但回的是网页：地址填成了前端页面（自建网关的 SPA 兜底会这样）。
fn web_page_hint() -> String {
    "这个地址返回的是网页，不是判定结果。检查接口地址是不是只填到了网关前缀\
     （Jev 一般挂在 …/v1/decisions）"
        .into()
}

fn looks_like_html(body: &str) -> bool {
    let head = body.trim_start().to_ascii_lowercase();
    head.starts_with("<!doctype") || head.starts_with("<html")
}

/// 错误正文压成一行：去标签、折叠空白、截断。
fn concise(body: &str) -> String {
    let text = if looks_like_html(body) {
        "（返回的是网页）".to_string()
    } else {
        body.to_string()
    };
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= SNIPPET {
        flat
    } else {
        let cut: String = flat.chars().take(SNIPPET).collect();
        format!("{cut}…")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_endpoint_is_built_once() {
        let c = Config::new("https://api.example.com/v1/", "", "").unwrap();
        assert_eq!(c.endpoint(), "https://api.example.com/v1/decisions");
        assert_eq!(c.model, DEFAULT_MODEL, "没填模型时用预览模型");

        // 用户直接粘完整地址时不再拼一遍。
        let c = Config::new("http://127.0.0.1:8000/v1/decisions", "m", "").unwrap();
        assert_eq!(c.endpoint(), "http://127.0.0.1:8000/v1/decisions");

        // 自建网关只给到前缀：补 /v1/decisions，而不是打到 SPA 兜底。
        let c = Config::new("http://192.168.1.10/ai_key", "m", "").unwrap();
        assert_eq!(c.endpoint(), "http://192.168.1.10/ai_key/v1/decisions");
    }

    #[test]
    fn a_missing_address_is_a_configuration_error() {
        let err = Config::new("  ", "", "").unwrap_err();
        assert!(err.contains("还没有配置"));
    }

    #[test]
    fn a_top_level_decision_is_read_directly() {
        let raw = parse_reply(
            r#"{"decision":"accept","rule":"修 CI","title":"修 CI","task":"修好","reason":"主干挂了"}"#,
        )
        .unwrap();
        assert_eq!(raw.decision, "accept");
        assert_eq!(raw.rule.as_deref(), Some("修 CI"));
    }

    #[test]
    fn a_wrapped_decision_is_found() {
        let raw = parse_reply(
            r#"{"result":{"decision":"ignore","reason":"不是规则说的事"}}"#,
        )
        .unwrap();
        assert_eq!(raw.decision, "ignore");
    }

    #[test]
    fn text_wrappers_are_understood() {
        // OpenAI Responses 风格。
        let raw = parse_reply(
            r#"{"output_text":"{\"decision\":\"attach\",\"ticket\":\"#3\",\"task\":\"跟进\"}"}"#,
        )
        .unwrap();
        assert_eq!(raw.decision, "attach");

        // 对话接口风格。
        let raw = parse_reply(
            r#"{"choices":[{"message":{"content":"{\"decision\":\"ignore\",\"reason\":\"不相关\"}"}}]}"#,
        )
        .unwrap();
        assert_eq!(raw.decision, "ignore");

        // output 数组 + content 数组。
        let raw = parse_reply(
            r#"{"output":[{"content":[{"type":"output_text","text":"{\"decision\":\"accept\"}"}]}]}"#,
        )
        .unwrap();
        assert_eq!(raw.decision, "accept");
    }

    #[test]
    fn plain_json_is_read_even_without_a_json_content_type() {
        let raw = parse_reply("说明在先 {\"decision\":\"ignore\",\"reason\":\"拿不准\"} 说明在后")
            .unwrap();
        assert_eq!(raw.decision, "ignore");
    }

    #[test]
    fn a_web_page_is_an_address_error_not_a_decision() {
        let err = parse_reply("<!doctype html><html><body>SPA</body></html>").unwrap_err();
        assert!(err.contains("返回的是网页"));
    }

    #[test]
    fn a_json_without_a_decision_says_so() {
        let err = parse_reply(r#"{"status":"ok"}"#).unwrap_err();
        assert!(err.contains("里面没有决定"));
    }
}
