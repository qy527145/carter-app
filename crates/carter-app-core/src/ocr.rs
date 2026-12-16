//! 文档识别：把 PDF / Word / PPT / 图片交给 DeepSeek 的 `/v1/tools/ocr`，取回逐页文字。
//!
//! ## 为什么这是真需求
//!
//! DeepSeek 的对话模型是纯文本的：一份 PDF 拖进输入框，模型看不见。识别成文字
//! 之后它才进得了上下文 —— 这不是「多一个格式支持」，而是把一条本来接不上的路
//! 接通了。所以产出的是**可以直接拼进消息的文本**，而不是给界面看的结构化数据。
//!
//! ## 两种 purpose 只用一种
//!
//! `rich_layout_recognition` 会逐页返回 `<|ref|>` / `<|box|>` 标记与归一化坐标
//! （0–1000，原点左上），用来定位或裁图；`text_recognition` 给不带标记的纯文字。
//! 我们要的是「喂给模型」，坐标只会变成噪音，所以固定用 `text_recognition`。
//! 不含图片的 docx / pptx 走它还会直接抽文本、不跑逐页识别，更便宜。
//!
//! ## 两个坑
//!
//! 1. **识别开始后 HTTP 已经是 200，失败写在响应体里**：响应可能是
//!    `{"error": {...}}` 而不是识别结果。所以解析前必须先看 `error` ——
//!    只看状态码会把一次失败读成「0 页的空文档」。
//! 2. **服务端靠持续发换行符保活**：换行属于 JSON 的前导空白，整个响应体
//!    仍然能直接 `serde_json::from_str`，不需要自己拼。
//!
//! ## 大小
//!
//! 单文件 100 MiB / 1000 页；上传要在 120 秒内完成，从开始上传到拿到结果总共
//! 180 秒。客户端超时给到 200 秒，并在本地先挡掉明显超限的文件。

use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::app_settings::AppSettings;
use crate::net;
use crate::tts::tools_endpoint;

/// 服务端上限：100 MiB。
pub const MAX_BYTES: u64 = 100 * 1024 * 1024;
/// 服务端上限：1000 页。
pub const MAX_PAGES: usize = 1000;
/// 拼进消息的文本上限（字符）。再长就该让用户只挑需要的几页。
pub const MAX_MESSAGE_CHARS: usize = 120_000;

/// 从开始上传到返回结果总共 180 秒；留一点余量。
const TIMEOUT: Duration = Duration::from_secs(200);

const SNIPPET: usize = 300;

/// 识别目的。目前只有纯文本一种（见模块说明）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Text,
}

impl Purpose {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text_recognition",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Page {
    pub index: u32,
    pub text: String,
    /// `stop` 或 `length`。后者表示该页输出达到上限、内容不完整。
    pub finish_reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct OcrResult {
    pub id: String,
    pub page_count: u32,
    pub pages: Vec<Page>,
    /// 拼好的、可以直接放进消息的文本。
    pub text: String,
    /// 被截断了多少字符（0 = 完整）。
    pub truncated: usize,
}

impl OcrResult {
    /// 有没有哪一页因为输出上限被截断。界面上要提一句，否则用户会以为文件就这些内容。
    pub fn incomplete_pages(&self) -> usize {
        self.pages
            .iter()
            .filter(|p| p.finish_reason == "length")
            .count()
    }
}

/// 一份可用的识别配置。与朗读共用同一把 key。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub base_url: String,
    pub api_key: String,
}

impl Config {
    pub fn from_settings(s: &AppSettings) -> Result<Self, String> {
        Self::new(&s.tool_api_base_url, &s.tool_api_key)
    }

    pub fn new(base_url: &str, api_key: &str) -> Result<Self, String> {
        let base = base_url.trim().trim_end_matches('/').to_string();
        if base.is_empty() || api_key.trim().is_empty() {
            return Err("还没有配置 DeepSeek 工具接口（设置 → 语音 → 接口密钥）".into());
        }
        Ok(Self {
            base_url: base,
            api_key: api_key.trim().to_string(),
        })
    }

    pub fn endpoint(&self) -> String {
        tools_endpoint(&self.base_url, "ocr")
    }
}

/// 识别一个磁盘上的文件。界面上「选一个文档」走这条 —— 字节由后端自己读，
/// 不经过前端 IPC（100 MB 的 base64 足以把 webview 卡住）。
pub async fn recognize_path(path: &Path, purpose: Purpose) -> Result<OcrResult, String> {
    let meta = tokio::fs::metadata(path)
        .await
        .map_err(|e| format!("读不到这个文件：{e}"))?;
    if !meta.is_file() {
        return Err("这不是一个文件".into());
    }
    if meta.len() > MAX_BYTES {
        return Err(format!(
            "文件 {:.0} MB，识别接口最多收 100 MB",
            meta.len() as f64 / 1024.0 / 1024.0
        ));
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "document".to_string());
    let bytes = tokio::fs::read(path)
        .await
        .map_err(|e| format!("读文件失败：{e}"))?;
    recognize_bytes(&name, bytes, purpose).await
}

/// 识别一份已经在内存里的文件。
pub async fn recognize_bytes(
    file_name: &str,
    bytes: Vec<u8>,
    purpose: Purpose,
) -> Result<OcrResult, String> {
    let settings = AppSettings::load();
    let cfg = Config::from_settings(&settings)?;
    if bytes.is_empty() {
        return Err("文件是空的".into());
    }
    if bytes.len() as u64 > MAX_BYTES {
        return Err(format!(
            "文件 {:.0} MB，识别接口最多收 100 MB",
            bytes.len() as f64 / 1024.0 / 1024.0
        ));
    }

    let client = net::client_for(&settings.tool_proxy_resolved(), TIMEOUT)?;
    let part = reqwest::multipart::Part::bytes(bytes)
        .file_name(sanitize_file_name(file_name))
        // 服务端按文件内容判断格式，mime 只是形式；给一个中性值即可。
        .mime_str("application/octet-stream")
        .map_err(|e| format!("文件类型不对：{e}"))?;
    let form = reqwest::multipart::Form::new()
        .part("file", part)
        .text("purpose", purpose.as_str());

    let resp = client
        .post(cfg.endpoint())
        .bearer_auth(&cfg.api_key)
        .multipart(form)
        .send()
        .await
        .map_err(|e| connect_error(&e, &settings))?;

    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(explain(status.as_u16(), &body));
    }
    parse(&body)
}

/// 响应正文 → 结果。**200 也可能失败**（识别开始后出错会回 error 对象）。
fn parse(body: &str) -> Result<OcrResult, String> {
    #[derive(Deserialize)]
    struct Raw {
        #[serde(default)]
        id: String,
        #[serde(default)]
        page_count: u32,
        #[serde(default)]
        pages: Vec<RawPage>,
        #[serde(default)]
        error: Option<RawError>,
    }
    #[derive(Deserialize)]
    struct RawPage {
        #[serde(default)]
        index: u32,
        #[serde(default)]
        text: String,
        #[serde(default)]
        finish_reason: String,
    }
    #[derive(Deserialize)]
    struct RawError {
        #[serde(default)]
        message: String,
        #[serde(default)]
        code: String,
    }

    let raw: Raw = serde_json::from_str(body).map_err(|e| {
        let head: String = body.trim().chars().take(120).collect();
        format!("识别接口返回的不是 JSON（{e}）：{head}")
    })?;
    if let Some(err) = raw.error {
        let code = if err.code.is_empty() {
            String::new()
        } else {
            format!("（{}）", err.code)
        };
        return Err(format!("识别失败{code}：{}", err.message.trim()));
    }
    if raw.pages.is_empty() && raw.page_count == 0 {
        return Err("这份文件没有识别出任何文字".into());
    }

    let pages: Vec<Page> = raw
        .pages
        .into_iter()
        .map(|p| Page {
            index: p.index,
            text: p.text,
            finish_reason: p.finish_reason,
        })
        .collect();

    let (text, truncated) = join_pages(&pages);
    Ok(OcrResult {
        id: raw.id,
        // 以实际页数为准：文档说 `page_count == pages.len()`，对不上时相信拿到的东西。
        page_count: if raw.page_count == pages.len() as u32 {
            raw.page_count
        } else {
            pages.len() as u32
        },
        pages,
        text,
        truncated,
    })
}

/// 多页拼成一段可读文本：每页一个小标题，页之间空一行，超过上限就截断并注明。
fn join_pages(pages: &[Page]) -> (String, usize) {
    let mut out = String::new();
    let mut total = 0usize;
    let mut truncated = 0usize;
    for p in pages {
        let head = format!("【第 {} 页】\n", p.index + 1);
        let body = p.text.trim();
        if body.is_empty() {
            continue;
        }
        let piece_len = head.chars().count() + body.chars().count() + 2;
        if total + piece_len > MAX_MESSAGE_CHARS {
            truncated += piece_len;
            // 还能塞多少就塞多少，别整页丢掉。
            let room = MAX_MESSAGE_CHARS.saturating_sub(total);
            if room > head.chars().count() + 64 {
                out.push_str(&head);
                let keep: String = body
                    .chars()
                    .take(room - head.chars().count() - 64)
                    .collect();
                out.push_str(&keep);
                out.push_str("\n…");
            }
            break;
        }
        out.push_str(&head);
        out.push_str(body);
        out.push_str("\n\n");
        total += piece_len;
    }
    if truncated > 0 {
        out.push_str(&format!(
            "（余下内容超过 {MAX_MESSAGE_CHARS} 字已省略。需要的话把文件拆小，或只挑几页再识别。）"
        ));
    }
    (out.trim_end().to_string(), truncated)
}

/// 文件名会被带进 multipart 的 `filename=`，去掉会破坏头的字符。
fn sanitize_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '"' | '\\' | '\r' | '\n') {
                '_'
            } else {
                c
            }
        })
        .collect();
    if cleaned.trim().is_empty() {
        "document".to_string()
    } else {
        cleaned
    }
}

fn connect_error(e: &reqwest::Error, settings: &AppSettings) -> String {
    let via = settings.tool_proxy_resolved().url();
    if e.is_timeout() {
        format!("识别超时：{e}")
    } else if let Some(via) = via {
        format!("连不上识别接口：{e}（走了代理 {via}）")
    } else {
        format!("连不上识别接口：{e}（直连）")
    }
}

/// HTTP 错误 → 一句能照着改的话。文档里给的那几条原话都保留在正文里。
fn explain(code: u16, body: &str) -> String {
    let snippet = concise(body);
    let tail = if snippet.is_empty() {
        String::new()
    } else {
        format!("：{snippet}")
    };
    match code {
        400 => format!(
            "文件无法处理（HTTP 400）{tail}。受密码保护的文件要先去掉密码；\
             格式不支持的话换成 PDF 或图片再试"
        ),
        401 | 403 => format!("密钥不对或没有权限（HTTP {code}）{tail}"),
        402 => format!("账户余额不足（HTTP 402）{tail}"),
        404 => format!(
            "这个地址没有识别接口（HTTP 404）{tail}。DeepSeek 的地址是 \
             https://api.deepseek.com，路径自动补成 /v1/tools/ocr"
        ),
        408 => format!("上传太慢，超过了 120 秒（HTTP 408）{tail}。换个小一点的文件，或检查网络"),
        413 => format!("文件太大，最多 100 MB（HTTP 413）{tail}"),
        429 => format!("同时进行的识别太多，等一个跑完再试（HTTP 429）{tail}"),
        503 => format!("识别服务繁忙，稍后再试（HTTP 503）{tail}"),
        504 => format!("识别超时（HTTP 504）{tail}。上千页的文件容易超，拆开再来"),
        _ => format!("识别接口返回 HTTP {code}{tail}"),
    }
}

fn concise(body: &str) -> String {
    let flat: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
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

    fn page(index: u32, text: &str, reason: &str) -> Page {
        Page {
            index,
            text: text.into(),
            finish_reason: reason.into(),
        }
    }

    #[test]
    fn the_endpoint_uses_the_tools_path() {
        let c = Config::new("https://api.deepseek.com", "sk").unwrap();
        assert_eq!(c.endpoint(), "https://api.deepseek.com/v1/tools/ocr");
        let c = Config::new("http://gw/v1", "sk").unwrap();
        assert_eq!(c.endpoint(), "http://gw/v1/tools/ocr");
        let c = Config::new("http://gw/v1/tools/ocr", "sk").unwrap();
        assert_eq!(c.endpoint(), "http://gw/v1/tools/ocr");
    }

    #[test]
    fn a_missing_key_means_the_feature_is_off() {
        assert!(Config::new("https://api.deepseek.com", "").is_err());
        assert!(Config::new("", "sk").is_err());
    }

    #[test]
    fn pages_are_joined_with_page_numbers() {
        let r = parse(
            r#"{"id":"ocr-1","object":"ocr.result","created":1,"purpose":"text_recognition",
                "page_count":2,
                "pages":[{"index":0,"text":"第一页正文","finish_reason":"stop"},
                         {"index":1,"text":"第二页正文","finish_reason":"stop"}],
                "usage":{"input_tokens":10,"output_tokens":2,"total_tokens":12}}"#,
        )
        .unwrap();
        assert_eq!(r.page_count, 2);
        assert!(r.text.contains("【第 1 页】\n第一页正文"), "{}", r.text);
        assert!(r.text.contains("【第 2 页】\n第二页正文"), "{}", r.text);
        assert_eq!(r.truncated, 0);
        assert_eq!(r.incomplete_pages(), 0);
    }

    /// **200 也可能失败**：识别开始后出错，响应体是 error 对象而不是结果。
    /// 只看状态码会把它读成「0 页的空文档」。
    #[test]
    fn an_error_inside_a_200_response_is_not_an_empty_document() {
        let e = parse(
            r#"{"error":{"message":"OCR did not finish in time","type":"gateway_timeout_error","code":"gateway_timeout_error"}}"#,
        )
        .unwrap_err();
        assert!(e.contains("识别失败"), "{e}");
        assert!(e.contains("did not finish"), "{e}");
        assert!(e.contains("gateway_timeout_error"), "{e}");
    }

    /// 密码保护 / 超过页数这类原话要原样带到界面上 —— 用户照着就能改。
    #[test]
    fn the_service_wording_is_preserved() {
        let e = parse(
            r#"{"error":{"message":"The file is password-protected and cannot be processed. Remove the password and upload it again.","code":""}}"#,
        )
        .unwrap_err();
        assert!(e.contains("password-protected"), "{e}");
    }

    #[test]
    fn a_length_page_is_reported_as_incomplete() {
        let r = parse(
            r#"{"id":"x","page_count":1,"pages":[{"index":0,"text":"半截","finish_reason":"length"}]}"#,
        )
        .unwrap();
        assert_eq!(r.incomplete_pages(), 1);
    }

    #[test]
    fn page_count_falls_back_to_the_real_list_when_they_disagree() {
        let r = parse(r#"{"id":"x","page_count":9,"pages":[{"index":0,"text":"a"}]}"#).unwrap();
        assert_eq!(r.page_count, 1, "按真正拿到的页数算");
    }

    #[test]
    fn a_file_with_no_text_is_an_error() {
        assert!(parse(r#"{"id":"x","page_count":0,"pages":[]}"#).is_err());
        // 全是空字符串的页也算没识别出东西。
        let r = parse(r#"{"id":"x","page_count":1,"pages":[{"index":0,"text":"  "}]}"#).unwrap();
        assert!(r.text.is_empty());
    }

    /// 天量页数的文档不能把一整条消息撑爆；截断要留下可读的说明。
    #[test]
    fn a_huge_document_is_truncated_with_a_note() {
        let huge = "字".repeat(MAX_MESSAGE_CHARS);
        let pages = vec![page(0, &huge, "stop"), page(1, "后面的内容", "stop")];
        let (text, truncated) = join_pages(&pages);
        assert!(text.chars().count() <= MAX_MESSAGE_CHARS + 200);
        assert!(truncated > 0);
        assert!(
            text.contains("已省略"),
            "{}",
            &text[text.len().saturating_sub(80)..]
        );
        assert!(!text.contains("后面的内容"));
    }

    #[test]
    fn empty_pages_are_skipped() {
        let pages = vec![page(0, "有字", "stop"), page(1, "   ", "stop")];
        let (text, _) = join_pages(&pages);
        assert!(text.contains("第 1 页"));
        assert!(!text.contains("第 2 页"));
    }

    #[test]
    fn file_names_are_safe_for_multipart_headers() {
        assert_eq!(sanitize_file_name("a\"b\\c.txt"), "a_b_c.txt");
        assert_eq!(sanitize_file_name("   "), "document");
        assert_eq!(sanitize_file_name("合同\n.pdf"), "合同_.pdf");
    }

    #[test]
    fn http_errors_say_what_to_change() {
        assert!(explain(413, "").contains("100 MB"));
        assert!(explain(429, "").contains("同时进行的识别"));
        assert!(explain(408, "").contains("120 秒"));
        assert!(explain(402, "").contains("余额"));
        assert!(explain(504, "").contains("拆开"));
        // 正文压成一行、截断，不整页塞进错误里。
        let long = "x".repeat(SNIPPET + 20);
        assert!(concise(&long).ends_with('…'));
    }
}
