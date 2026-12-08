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
//! `POST {base}/audio/transcriptions`，`multipart/form-data`：
//! `file`（音频字节）+ `model`。`base` 已经带 `/audio/transcriptions` 时原样用，
//! 方便用户直接粘完整地址。响应按 OpenAI 的 `{"text": "…"}` 解析；个别自建服务
//! 直接回纯文本，也认。

use std::time::Duration;

use base64::Engine as _;
use serde::Deserialize;

use crate::app_settings::AppSettings;

/// 转写的超时。一段几分钟的录音在慢网络下确实要等，但不该无限等。
const TIMEOUT: Duration = Duration::from_secs(180);

/// 上游普遍的上限是 25 MB。超了在本地就挡掉，省得传完才被拒。
const MAX_AUDIO: usize = 25 * 1024 * 1024;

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
        let base = s.stt_base_url.trim().trim_end_matches('/').to_string();
        if base.is_empty() {
            return Err("还没有配置语音转文字接口（设置 → 语音）".into());
        }
        let model = if s.stt_model.trim().is_empty() {
            "whisper-1".to_string()
        } else {
            s.stt_model.trim().to_string()
        };
        Ok(Self {
            base_url: base,
            model,
            api_key: s.stt_api_key.trim().to_string(),
        })
    }

    /// 真正要 POST 的地址。
    pub fn endpoint(&self) -> String {
        if self.base_url.ends_with("/audio/transcriptions") {
            self.base_url.clone()
        } else {
            format!("{}/audio/transcriptions", self.base_url)
        }
    }
}

/// 转写一段音频（裸 base64）。返回文字，空字符串表示「听不出内容」。
pub async fn transcribe(audio_b64: &str, mime: &str) -> Result<String, String> {
    let settings = AppSettings::load();
    let cfg = Config::from_settings(&settings)?;
    let bytes = decode_audio(audio_b64)?;
    if bytes.len() > MAX_AUDIO {
        return Err(format!(
            "录音太大（{:.1} MB），接口通常只收 25 MB 以内",
            bytes.len() as f64 / 1024.0 / 1024.0
        ));
    }
    let ext = extension_for(mime);
    let part = reqwest::multipart::Part::bytes(bytes)
        .file_name(format!("audio.{ext}"))
        .mime_str(mime)
        .map_err(|e| format!("音频类型不对：{e}"))?;
    let form = reqwest::multipart::Form::new()
        .part("file", part)
        .text("model", cfg.model.clone());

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
    let resp = req
        .send()
        .await
        .map_err(|e| format!("连不上转写接口：{e}"))?;
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        let snippet: String = body.chars().take(300).collect();
        return Err(format!(
            "转写接口返回 {status}：{}",
            if snippet.trim().is_empty() {
                "没有正文".into()
            } else {
                snippet
            }
        ));
    }
    Ok(parse_text(&body))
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

/// 响应正文 → 文本。JSON 走 `text` 字段；不是 JSON 就当纯文本。
fn parse_text(body: &str) -> String {
    #[derive(Deserialize)]
    struct Out {
        #[serde(default)]
        text: String,
    }
    match serde_json::from_str::<Out>(body) {
        Ok(out) => out.text.trim().to_string(),
        Err(_) => body.trim().to_string(),
    }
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
    fn no_base_url_means_the_feature_is_off() {
        assert!(Config::from_settings(&settings("  ")).is_err());
    }

    #[test]
    fn the_response_is_read_as_json_or_plain_text() {
        assert_eq!(parse_text(r#"{"text":" 你好 "}"#), "你好");
        assert_eq!(parse_text("纯文本结果\n"), "纯文本结果");
        assert_eq!(parse_text(r#"{"text":""}"#), "");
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
    }
}
