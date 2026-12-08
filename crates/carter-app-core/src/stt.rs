//! 语音转文字：把一段录音发给用户 **自己配的** OpenAI 兼容接口。
//!
//! ## 边界
//!
//! 音频只从这台机器直接发到配置里那个地址，本应用不做任何中转、不落盘（录音在
//! 内存里，转写完就丢）。所以这个功能的隐私边界等于「用户选的接口」——
//! 界面上要把这句话写在配置旁边。
//!
//! ## 形状
//!
//! `POST {base}/v1/audio/transcriptions`，`multipart/form-data`：
//! `file`（音频字节）+ `model` + `response_format=json`。
//!
//! 地址拼接与 OpenAI 客户端一致，三条规则（见 [`Config::endpoint`]）：已经指向
//! `/audio/transcriptions` 就原样用；以 `/v1` 结尾只补尾段；其余补
//! `/v1/audio/transcriptions`。自建网关常常只给到 `/ai_key` 这种前缀，少补一层
//! `/v1` 就会打到前端的 SPA 兜底上，拿回一整张 HTML —— 所以响应不像转写结果时
//! 必须报错，而不是把网页正文当成听写内容。
//!
//! 响应按 OpenAI 的 `{"text": "…"}` 解析；个别自建服务直接回纯文本，也认。

use std::time::{Duration, Instant};

use base64::Engine as _;
use serde::{Deserialize, Serialize};

use crate::app_settings::AppSettings;

/// 转写的超时。一段几分钟的录音在慢网络下确实要等，但不该无限等。
const TIMEOUT: Duration = Duration::from_secs(180);

/// 上游普遍的上限是 25 MB。超了在本地就挡掉，省得传完才被拒。
const MAX_AUDIO: usize = 25 * 1024 * 1024;

/// 错误正文截多长。有些网关会把整页 HTML 的错误页塞进正文。
const SNIPPET: usize = 300;

/// 一份可用的转写配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
}

impl Config {
    /// 从应用设置里取。没配地址就是「这个功能没开」，界面据此不显示麦克风。
    pub fn from_settings(s: &AppSettings) -> Result<Self, String> {
        Self::new(&s.stt_base_url, &s.stt_model, &s.stt_api_key)
    }

    /// 直接用三个值构造：设置页的「测试」按钮要能测**还没保存**的那份配置。
    pub fn new(base_url: &str, model: &str, api_key: &str) -> Result<Self, String> {
        let base = base_url.trim().trim_end_matches('/').to_string();
        if base.is_empty() {
            return Err("还没有配置语音转文字接口（设置 → 语音）".into());
        }
        let model = if model.trim().is_empty() {
            "whisper-1".to_string()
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
    /// 写成 `/v1/audio/transcriptions` 而不是 `/audio/transcriptions`：OpenAI
    /// 兼容服务（含只给到域名或网关前缀的自建服务）都把转写挂在 `/v1` 下。
    /// 用户直接粘了完整地址时不再拼一遍；粘到 `/v1` 为止时只补尾段。
    pub fn endpoint(&self) -> String {
        let base = self.base_url.trim().trim_end_matches('/');
        if base.ends_with("/audio/transcriptions") {
            base.to_string()
        } else if base.ends_with("/v1") {
            format!("{base}/audio/transcriptions")
        } else {
            format!("{base}/v1/audio/transcriptions")
        }
    }
}

/// 转写一段音频（裸 base64）。返回文字，空字符串表示「听不出内容」。
pub async fn transcribe(audio_b64: &str, mime: &str) -> Result<String, String> {
    let settings = AppSettings::load();
    let cfg = Config::from_settings(&settings)?;
    let bytes = decode_audio(audio_b64)?;
    if bytes.is_empty() {
        return Err("这段录音是空的，再说一次试试".into());
    }
    if bytes.len() > MAX_AUDIO {
        return Err(format!(
            "录音太大（{:.1} MB），接口通常只收 25 MB 以内",
            bytes.len() as f64 / 1024.0 / 1024.0
        ));
    }
    let (status, body) = post(&cfg, &settings, bytes, mime).await?;
    if !status.is_success() {
        return Err(explain(status.as_u16(), &body));
    }
    parse_text(&body).ok_or_else(web_page_hint)
}

/// 一次「测试」的结果。失败也带回来，界面上要能显示**实际打到的地址**。
#[derive(Debug, Clone, Serialize)]
pub struct TestOutcome {
    pub endpoint: String,
    pub model: String,
    pub latency_ms: u64,
    /// 接口可用（HTTP 2xx 且响应像转写结果）。
    pub ok: bool,
    /// 转写回来的文字。提示音样本通常识别为空，所以空字符串不代表失败。
    pub text: String,
    /// 失败时一句能照着改的话；成功时为 `None`。
    pub error: Option<String>,
}

/// 测一段配置是否可用：用内置的提示音走一遍完整请求。
///
/// 不发真录音。测试按钮要验证的是「地址 / 密钥 / 模型名能不能走通」，
/// 这件事不该依赖麦克风权限 —— 用户正卡在配置上，先让他把麦克风也修好
/// 才能测转写，顺序是反的。识别质量由输入框上那个麦克风自己回答。
pub async fn test(cfg: Result<Config, String>) -> TestOutcome {
    let started = Instant::now();
    let mut out = TestOutcome {
        endpoint: String::new(),
        model: String::new(),
        latency_ms: 0,
        ok: false,
        text: String::new(),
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
    let bytes = sample_wav();
    match post(&cfg, &settings, bytes, "audio/wav").await {
        Ok((status, body)) => {
            out.latency_ms = started.elapsed().as_millis() as u64;
            if !status.is_success() {
                out.error = Some(explain(status.as_u16(), &body));
            } else if looks_like_html(&body) {
                out.error = Some(web_page_hint());
            } else {
                out.ok = true;
                out.text = parse_text(&body).unwrap_or_default();
            }
        }
        Err(e) => {
            out.latency_ms = started.elapsed().as_millis() as u64;
            out.error = Some(e);
        }
    }
    out
}

/// 发一次请求，返回状态码与正文。HTTP 错误状态**不算**这里的失败 ——
/// 怎么解读是调用方的事（转写给用户看一句话，测试要把细节带回去）。
async fn post(
    cfg: &Config,
    settings: &AppSettings,
    bytes: Vec<u8>,
    mime: &str,
) -> Result<(reqwest::StatusCode, String), String> {
    let ext = extension_for(mime);
    let part = reqwest::multipart::Part::bytes(bytes)
        .file_name(format!("audio.{ext}"))
        .mime_str(mime)
        .map_err(|e| format!("音频类型不对：{e}"))?;
    let form = reqwest::multipart::Form::new()
        .part("file", part)
        .text("model", cfg.model.clone())
        // OpenAI 的默认值就是 json；个别网关只有显式带上才按 JSON 回。
        .text("response_format", "json");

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

    let mut req = client.post(cfg.endpoint()).multipart(form);
    if !cfg.api_key.is_empty() {
        req = req.bearer_auth(&cfg.api_key);
    }
    let resp = req.send().await.map_err(|e| {
        let via = settings.http_proxy.trim();
        if e.is_timeout() {
            format!("转写接口超时：{e}")
        } else if via.is_empty() {
            format!("连不上转写接口：{e}")
        } else {
            // 内网服务被代理转发后连不上，是这个功能最常见的坑。
            format!("连不上转写接口：{e}（走了代理 {via}）")
        }
    })?;
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    Ok((status, body))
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
            "这个地址没有转写接口（HTTP 404）{tail}。OpenAI 兼容服务一般是 \
             …/v1/audio/transcriptions；确认地址指向的是模型服务，而不是网页或管理后台"
        ),
        413 => "录音太大，接口不收（HTTP 413）".into(),
        429 => format!("接口限流或额度用完了（HTTP 429）{tail}"),
        500..=599 => format!("转写服务出错（HTTP {code}）{tail}"),
        _ => format!("转写接口返回 HTTP {code}{tail}"),
    }
}

/// 200 但回的是网页：地址填成了前端页面（自建网关的 SPA 兜底会这样）。
fn web_page_hint() -> String {
    "这个地址返回的是网页，不是转写结果。检查接口地址是不是只填到了网关前缀\
     （OpenAI 兼容服务通常是 …/v1）"
        .into()
}

fn decode_audio(b64: &str) -> Result<Vec<u8>, String> {
    // 前端可能传 data URL（`data:audio/webm;base64,…`），两种都认。
    let raw = b64.split_once("base64,").map_or(b64, |(_, rest)| rest);
    base64::engine::general_purpose::STANDARD
        .decode(raw.trim())
        .map_err(|e| format!("音频数据解不开：{e}"))
}

fn extension_for(mime: &str) -> &'static str {
    match mime.split(';').next().unwrap_or(mime).trim() {
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" => "m4a",
        "audio/mpeg" => "mp3",
        "audio/ogg" => "ogg",
        "audio/wav" | "audio/x-wav" => "wav",
        _ => "webm",
    }
}

fn looks_like_html(body: &str) -> bool {
    let head = body.trim_start().to_ascii_lowercase();
    head.starts_with("<!doctype") || head.starts_with("<html")
}

/// 响应正文 → 文本。JSON 走 `text` 字段；不是 JSON 就当纯文本。
/// 网页（HTML）返回 `None`：那是填错了地址，不是听写内容。
fn parse_text(body: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Out {
        #[serde(default)]
        text: String,
    }
    if let Ok(out) = serde_json::from_str::<Out>(body) {
        return Some(out.text.trim().to_string());
    }
    if looks_like_html(body) {
        return None;
    }
    Some(body.trim().to_string())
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

/// 测试用的样本：0.6 秒 440 Hz 提示音，16 kHz 单声道 PCM16。
///
/// 从 0 起振、结尾淡出，避免爆音被某些编码器当成异常输入。
pub fn sample_wav() -> Vec<u8> {
    const RATE: u32 = 16_000;
    const SECS: f32 = 0.6;
    let n = (RATE as f32 * SECS) as u32;
    let mut pcm = Vec::with_capacity(n as usize * 2);
    for i in 0..n {
        let t = i as f32 / RATE as f32;
        let fade = (i as f32 / 400.0).min(1.0) * ((n - i) as f32 / 800.0).min(1.0);
        let v = (2.0 * std::f32::consts::PI * 440.0 * t).sin() * 0.25 * fade;
        pcm.extend_from_slice(&((v * i16::MAX as f32) as i16).to_le_bytes());
    }
    let data_len = pcm.len() as u32;
    let mut out = Vec::with_capacity(44 + pcm.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // fmt 块大小
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // 单声道
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes()); // 每秒字节数
    out.extend_from_slice(&2u16.to_le_bytes()); // 块对齐
    out.extend_from_slice(&16u16.to_le_bytes()); // 位深
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(&pcm);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(base: &str) -> AppSettings {
        AppSettings {
            stt_base_url: base.into(),
            ..AppSettings::default()
        }
    }

    #[test]
    fn the_endpoint_is_built_once() {
        let c = Config::from_settings(&settings("https://api.openai.com/v1/")).unwrap();
        assert_eq!(
            c.endpoint(),
            "https://api.openai.com/v1/audio/transcriptions"
        );
        // 用户直接粘完整地址时不再拼一遍。
        let c =
            Config::from_settings(&settings("http://localhost:8080/audio/transcriptions")).unwrap();
        assert_eq!(c.endpoint(), "http://localhost:8080/audio/transcriptions");
        assert_eq!(c.model, "whisper-1", "没填模型时用 whisper-1");
    }

    #[test]
    fn a_bare_host_gets_the_v1_prefix() {
        // 自建网关只给到前缀（`http://host/ai_key`）时的真实形状：旧的拼法会打到
        // 前端的 SPA 兜底，拿回一整张 HTML。
        let c = Config::from_settings(&settings("http://192.168.145.16/ai_key")).unwrap();
        assert_eq!(
            c.endpoint(),
            "http://192.168.145.16/ai_key/v1/audio/transcriptions"
        );
        let c = Config::from_settings(&settings("https://api.example.com")).unwrap();
        assert_eq!(
            c.endpoint(),
            "https://api.example.com/v1/audio/transcriptions"
        );
    }

    #[test]
    fn no_base_url_means_the_feature_is_off() {
        assert!(Config::from_settings(&settings("  ")).is_err());
        assert!(Config::new("", "", "").is_err());
    }

    #[test]
    fn the_test_uses_the_unsaved_values() {
        let c = Config::new("http://h:8000/", " qwen-audio-3.1-asr-flash ", " k ").unwrap();
        assert_eq!(c.model, "qwen-audio-3.1-asr-flash");
        assert_eq!(c.api_key, "k");
        assert_eq!(c.endpoint(), "http://h:8000/v1/audio/transcriptions");
    }

    #[test]
    fn the_response_is_read_as_json_or_plain_text() {
        assert_eq!(parse_text(r#"{"text":" 你好 "}"#).as_deref(), Some("你好"));
        assert_eq!(parse_text("纯文本结果\n").as_deref(), Some("纯文本结果"));
        assert_eq!(parse_text(r#"{"text":""}"#).as_deref(), Some(""));
    }

    #[test]
    fn a_web_page_is_not_a_transcript() {
        // 网关的 SPA 兜底：任何不认识的路径都回 200 + 首页。
        let page = "<!doctype html><html lang=\"zh-CN\"><head><title>Keyflow</title></head></html>";
        assert_eq!(parse_text(page), None);
        assert!(looks_like_html(page));
        assert!(parse_text("<html>oops</html>").is_none());
        assert_eq!(
            parse_text("<s>不是网页</s>").as_deref(),
            Some("<s>不是网页</s>")
        );
    }

    #[test]
    fn http_errors_are_turned_into_instructions() {
        let s = explain(404, r#"{"error":{"message":"resource not found (404)"}}"#);
        assert!(s.contains("没有转写接口"), "{s}");
        assert!(s.contains("resource not found"), "{s}");
        assert!(explain(401, "").contains("密钥不对"));
        assert!(explain(413, "").contains("太大"));
        assert!(explain(429, "").contains("限流"));
        assert!(explain(503, "down").contains("服务出错"));
        // 网页正文不整页塞进错误里。
        assert_eq!(
            concise("<!doctype html><html>...</html>"),
            "（返回的是网页）"
        );
        let long = "x".repeat(SNIPPET + 50);
        assert!(concise(&long).ends_with('…'));
    }

    #[test]
    fn audio_can_come_as_raw_base64_or_a_data_url() {
        let bytes = b"abc";
        let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        assert_eq!(decode_audio(&b64).unwrap(), bytes);
        assert_eq!(
            decode_audio(&format!("data:audio/webm;base64,{b64}")).unwrap(),
            bytes
        );
        assert!(decode_audio("not base64!").is_err());
    }

    #[test]
    fn the_file_extension_follows_the_mime_type() {
        assert_eq!(extension_for("audio/webm;codecs=opus"), "webm");
        assert_eq!(extension_for("audio/mp4"), "m4a");
        assert_eq!(extension_for("audio/mpeg"), "mp3");
        assert_eq!(extension_for("audio/wav"), "wav");
    }

    #[test]
    fn the_sample_is_a_playable_wav() {
        let wav = sample_wav();
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(wav.len(), 44 + 16_000 * 2 * 6 / 10);
        // 头里声明的长度与真实长度对得上，服务端才不会当成截断文件。
        let riff_len = u32::from_le_bytes([wav[4], wav[5], wav[6], wav[7]]) as usize;
        assert_eq!(riff_len, wav.len() - 8);
    }
}
