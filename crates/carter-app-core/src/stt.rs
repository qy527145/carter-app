//! 语音转文字：把一段录音发给用户 **自己配的** 语音接口。
//!
//! ## 两条线
//!
//! 默认是 OpenAI 兼容的 `POST {base}/v1/audio/transcriptions`（`model` +
//! `response_format=json`）；也可以切到 DeepSeek 官方的 `POST {base}/v1/tools/asr`
//! （只收 `file`，没有模型名，响应多两个字段）。两者的差别只在
//! [`Dialect`] 那一处分叉，**上层的切句、录音、追加草稿完全不动** ——
//! 「按停顿边说边转写」靠的是客户端切段，与服务端是否支持流式无关。
//!
//! ## 边界
//!
//! 音频只从这台机器直接发到配置里那个地址，本应用不做任何中转、不落盘（录音在
//! 内存里，转写完就丢）。所以这个功能的隐私边界等于「用户选的接口」——
//! 界面上要把这句话写在配置旁边。
//!
//! ## 形状
//!
//! 地址拼接与 OpenAI 客户端一致，三条规则（见 [`Config::endpoint`]）：已经指向
//! 尾段就原样用；以 `/v1` 结尾只补尾段；其余补 `/v1/尾段`。自建网关常常只给到
//! `/ai_key` 这种前缀，少补一层 `/v1` 就会打到前端的 SPA 兜底上，拿回一整张
//! HTML —— 所以响应不像转写结果时必须报错，而不是把网页正文当成听写内容。
//!
//! 响应按 OpenAI 的 `{"text": "…"}` 解析；DeepSeek 在同一个字段里给文本，
//! 只是多带 `request_id` / `duration_ms`，所以解析器共用一份。

use std::time::{Duration, Instant};

use base64::Engine as _;
use serde::{Deserialize, Serialize};

use crate::app_settings::AppSettings;

/// 转写的超时。一段几分钟的录音在慢网络下确实要等，但不该无限等。
const TIMEOUT: Duration = Duration::from_secs(180);

/// 上游普遍的上限是 25 MB。超了在本地就挡掉，省得传完才被拒。
const MAX_AUDIO: usize = 25 * 1024 * 1024;

/// DeepSeek 的转写上限：8 MiB、120 秒。同样在本地先挡 —— 一次几百 KB 的
/// 切句录音碰不到，但它保护的是「别处调进来的整段录音」这条路径。
const MAX_AUDIO_DEEPSEEK: usize = 8 * 1024 * 1024;
const MAX_SECS_DEEPSEEK: f64 = 120.0;

/// 错误正文截多长。有些网关会把整页 HTML 的错误页塞进正文。
const SNIPPET: usize = 300;

/// 一份可用的转写配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub base_url: String,
    /// OpenAI 兼容线的模型名。DeepSeek 线没有这个概念，这里是空串。
    pub model: String,
    pub api_key: String,
    pub dialect: Dialect,
}

/// 转写接口走哪条线。两者的差别只在「地址尾段」与「多带哪几个表单字段」。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    /// OpenAI 兼容：`POST …/v1/audio/transcriptions`，带 `model` 与 `response_format`。
    OpenAi,
    /// DeepSeek 官方：`POST …/v1/tools/asr`，只收 `file`。
    DeepSeek,
}

impl Dialect {
    /// 设置里存的值 → 方言。未知值一律按 OpenAI 兼容处理（那是历史行为）。
    pub fn from_setting(raw: &str) -> Self {
        match raw.trim() {
            "deepseek" => Self::DeepSeek,
            _ => Self::OpenAi,
        }
    }

    /// 界面上的短标签。测试结果里没有模型名可显示时就退回它。
    pub fn label(self) -> &'static str {
        match self {
            Self::OpenAi => "OpenAI 兼容",
            Self::DeepSeek => "DeepSeek ASR",
        }
    }
}

impl Config {
    /// 从应用设置里取。没配地址就是「这个功能没开」，界面据此不显示麦克风。
    pub fn from_settings(s: &AppSettings) -> Result<Self, String> {
        Self::from_parts(
            Dialect::from_setting(&s.stt_dialect),
            &s.stt_base_url,
            &s.stt_model,
            &s.stt_api_key,
            &s.tool_api_base_url,
            &s.tool_api_key,
        )
    }

    /// 五个原始值 → 配置。设置页的「测试」要用**还没保存**的那份，所以拆出来。
    ///
    /// 选 DeepSeek 时 `stt_base_url` / `model` / `api_key` 完全不看，改读工具接口
    /// 那一份：同一把 key 管着转写、朗读、文档识别，界面上也只让它填一次。
    #[allow(clippy::too_many_arguments)]
    pub fn from_parts(
        dialect: Dialect,
        stt_base_url: &str,
        stt_model: &str,
        stt_api_key: &str,
        tool_base_url: &str,
        tool_api_key: &str,
    ) -> Result<Self, String> {
        match dialect {
            Dialect::OpenAi => Self::new(stt_base_url, stt_model, stt_api_key),
            Dialect::DeepSeek => Self::deepseek(tool_base_url, tool_api_key),
        }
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
            dialect: Dialect::OpenAi,
        })
    }

    /// DeepSeek 官方的转写入口。地址留空与 key 留空都算「没开」。
    pub fn deepseek(base_url: &str, api_key: &str) -> Result<Self, String> {
        let base = base_url.trim().trim_end_matches('/').to_string();
        let api_key = api_key.trim().to_string();
        if base.is_empty() || api_key.is_empty() {
            return Err("还没有配置 DeepSeek 工具接口（设置 → 语音 → 接口密钥）".into());
        }
        Ok(Self {
            base_url: base,
            model: String::new(),
            api_key,
            dialect: Dialect::DeepSeek,
        })
    }

    /// 真正要 POST 的地址。
    ///
    /// OpenAI 兼容线写成 `/v1/audio/transcriptions` 而不是 `/audio/transcriptions`：
    /// OpenAI 兼容服务（含只给到域名或网关前缀的自建服务）都把转写挂在 `/v1` 下。
    /// 用户直接粘了完整地址时不再拼一遍；粘到 `/v1` 为止时只补尾段。
    ///
    /// DeepSeek 线同理，尾段是 `tools/asr`（官方文档里写作 `/v1/tools/asr`）。
    pub fn endpoint(&self) -> String {
        let base = self.base_url.trim().trim_end_matches('/');
        let tail = match self.dialect {
            Dialect::OpenAi => "audio/transcriptions",
            Dialect::DeepSeek => "tools/asr",
        };
        if base.ends_with(tail) {
            base.to_string()
        } else if base.ends_with("/v1") {
            format!("{base}/{tail}")
        } else {
            format!("{base}/v1/{tail}")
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
    check_deepseek_input(&cfg, &bytes, mime)?;
    let proxy = resolved_proxy(&settings, cfg.dialect);
    let (status, body) = post(&cfg, &proxy, bytes, mime).await?;
    if !status.is_success() {
        return Err(explain(status.as_u16(), &body));
    }
    parse_text(&body).ok_or_else(web_page_hint)
}

/// DeepSeek 线的两项本地预检：格式与时长。
///
/// 它只收 16 位 PCM WAV 或 Ogg Opus（按文件内容判断，不看扩展名），且单段
/// 不超过 120 秒。前端产出的本来就是 16 kHz / 16 位 WAV，这两条碰不到；
/// 挡的是「别处调 `transcribe_audio` 传了 webm」这种情况 —— 与其传完等 400，
/// 不如在这里说清是哪个格式不行。
fn check_deepseek_input(cfg: &Config, bytes: &[u8], mime: &str) -> Result<(), String> {
    if cfg.dialect != Dialect::DeepSeek {
        return Ok(());
    }
    let mime = mime.split(';').next().unwrap_or(mime).trim();
    let supported = matches!(
        mime,
        "audio/wav" | "audio/x-wav" | "audio/ogg" | "audio/opus" | "application/ogg"
    );
    if !supported {
        return Err(format!(
            "DeepSeek 的转写接口只收 16 位 PCM WAV 或 Ogg Opus，这次收到的是 {mime}"
        ));
    }
    if let Some(secs) = wav_duration_secs(bytes)
        && secs > MAX_SECS_DEEPSEEK
    {
        return Err(format!(
            "这段录音 {secs:.0} 秒，DeepSeek 一次最多收 120 秒。说完一句就停一下，会边录边转。"
        ));
    }
    if bytes.len() > MAX_AUDIO_DEEPSEEK {
        return Err(format!(
            "录音太大（{:.1} MB），DeepSeek 的上限是 8 MB",
            bytes.len() as f64 / 1024.0 / 1024.0
        ));
    }
    Ok(())
}

/// WAV 里 `data` 块的时长（秒）。不是 WAV、或头坏掉时返回 `None`。
///
/// 只读 RIFF 的块表，不做任何解码 —— 目的是在发请求前判断「这段是不是太长」，
/// 而不是播放。解析失败就当未知，交给服务端判断，不因此拒发。
fn wav_duration_secs(bytes: &[u8]) -> Option<f64> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut byte_rate: Option<u32> = None;
    let mut data_len: Option<u32> = None;
    let mut at = 12usize;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let len = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().ok()?) as usize;
        let body = at + 8;
        match id {
            b"fmt " if len >= 16 && body + 12 <= bytes.len() => {
                byte_rate = Some(u32::from_le_bytes(
                    bytes[body + 8..body + 12].try_into().ok()?,
                ));
            }
            b"data" => {
                // 有的流式 WAV 把长度写成 0 或 0xFFFFFFFF，此时按剩余字节算。
                data_len = Some(if len == 0 || len == u32::MAX as usize {
                    bytes.len().saturating_sub(body) as u32
                } else {
                    len.min(bytes.len().saturating_sub(body)) as u32
                });
            }
            _ => {}
        }
        // 块要按 2 字节对齐；`data` 之后通常就没有我们关心的块了。
        let advance = len + (len & 1);
        if advance == 0 {
            break;
        }
        at = body.checked_add(advance)?;
    }
    let rate = byte_rate.filter(|r| *r > 0)?;
    let len = data_len?;
    Some(f64::from(len) / f64::from(rate))
}

/// 一次「测试」的结果。失败也带回来，界面上要能显示**实际打到的地址**。
#[derive(Debug, Clone, Serialize)]
pub struct TestOutcome {
    pub endpoint: String,
    pub model: String,
    /// 走的是哪条线。DeepSeek 线没有模型名，界面显示它代替 `model`。
    pub dialect: String,
    pub latency_ms: u64,
    /// 接口可用（HTTP 2xx 且响应像转写结果）。
    pub ok: bool,
    /// 样本里说的那句话。界面拿它对照 `text`，用户一眼就能判断是「真的认出来」
    /// 还是「随便回了个东西」。
    pub sample_text: String,
    /// 服务转写回来的文字。
    pub text: String,
    /// 失败时一句能照着改的话；成功时为 `None`。
    pub error: Option<String>,
}

/// 测一段配置是否可用：用内置的一句真人语音走一遍完整请求。
///
/// 不依赖麦克风：测试按钮要验证的是「地址 / 密钥 / 模型名能不能走通」，用户
/// 正卡在配置上时不该先被权限问题挡一道。识别质量由输入框上那个麦克风自己
/// 回答 —— 但样本是真人语音，认出 `sample_text` 就已经说明这条路是通的。
pub async fn test(
    cfg: Result<Config, String>,
    proxy: Option<crate::proxy::Resolved>,
) -> TestOutcome {
    let started = Instant::now();
    let mut out = TestOutcome {
        endpoint: String::new(),
        model: String::new(),
        dialect: String::new(),
        latency_ms: 0,
        ok: false,
        sample_text: SAMPLE_TEXT.to_string(),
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
    out.dialect = cfg.dialect.label().to_string();

    let settings = AppSettings::load();
    let proxy = proxy.unwrap_or_else(|| resolved_proxy(&settings, cfg.dialect));
    let bytes = sample_wav();
    match post(&cfg, &proxy, bytes, "audio/wav").await {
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

/// 转写实际走哪个代理：DeepSeek 那条走的是工具接口，OpenAI 兼容那条有自己的设置。
fn resolved_proxy(settings: &AppSettings, dialect: Dialect) -> crate::proxy::Resolved {
    let base = match dialect {
        Dialect::DeepSeek => settings.tool_proxy_setting(),
        Dialect::OpenAi => settings.stt_proxy_setting(),
    };
    crate::proxy::resolve(&base, &settings.proxy_setting())
}

/// 发一次请求，返回状态码与正文。HTTP 错误状态**不算**这里的失败 ——
/// 怎么解读是调用方的事（转写给用户看一句话，测试要把细节带回去）。
async fn post(
    cfg: &Config,
    proxy: &crate::proxy::Resolved,
    bytes: Vec<u8>,
    mime: &str,
) -> Result<(reqwest::StatusCode, String), String> {
    let ext = extension_for(mime);
    let part = reqwest::multipart::Part::bytes(bytes)
        .file_name(format!("audio.{ext}"))
        .mime_str(mime)
        .map_err(|e| format!("音频类型不对：{e}"))?;
    let mut form = reqwest::multipart::Form::new().part("file", part);
    if cfg.dialect == Dialect::OpenAi {
        form = form
            .text("model", cfg.model.clone())
            // OpenAI 的默认值就是 json；个别网关只有显式带上才按 JSON 回。
            .text("response_format", "json");
    }
    // DeepSeek 的 `/v1/tools/asr` 只认 `file`：多塞字段虽然未必报错，但文档里
    // 写明没有模型名与 response_format，带上就是照抄 OpenAI 的旧形状。

    let client = proxy.client(TIMEOUT)?;

    let mut req = client.post(cfg.endpoint()).multipart(form);
    if !cfg.api_key.is_empty() {
        req = req.bearer_auth(&cfg.api_key);
    }
    let resp = req.send().await.map_err(|e| {
        let via = proxy.url();
        if e.is_timeout() {
            format!("转写接口超时：{e}")
        } else if let Some(via) = via {
            // 内网服务被代理转发后连不上，是这个功能最常见的坑。
            format!("连不上转写接口：{e}（走了代理 {via}）")
        } else {
            format!("连不上转写接口：{e}（直连）")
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

/// 测试样本说的那句话。与 [`SAMPLE_WAV`] 是同一段录音，改一个就要换另一个。
pub const SAMPLE_TEXT: &str = "你好，这是一段语音转写测试。";

/// 测试样本：一句真人语音，16 kHz 单声道 PCM16 WAV（约 3 秒，100 KB）。
///
/// **必须是真人语音，不能是提示音或静音。** 这不是洁癖：网关（Bifrost）对
/// 没有人声的音频会把它交给一个坏掉的主源，回 `404 resource not found`，
/// 看上去像「地址配错了」——第一版测试按钮就是这么误报的。用真语音，
/// 成功时的 200 与写回的文字才是对配置的真实回答。
///
/// 用仓库里的静态文件而不是运行时合成：合成本身就要先有一个能用的语音服务，
/// 而这段样本存在的意义正是「还没有能用的服务时」把配置测通。
pub const SAMPLE_WAV: &[u8] = include_bytes!("../assets/stt-sample.wav");

/// 每次请求要一份可变的拷贝（`multipart` 会接管所有权）。
pub fn sample_wav() -> Vec<u8> {
    SAMPLE_WAV.to_vec()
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

    /// DeepSeek 线：地址看工具接口那一份、尾段是 `tools/asr`，`model` 为空。
    #[test]
    fn the_deepseek_dialect_uses_the_tools_endpoint() {
        let s = AppSettings {
            stt_dialect: "deepseek".into(),
            // 故意填上 OpenAI 那三个字段：选了 deepseek 就不该看它们。
            stt_base_url: "http://should-not-be-used/v1".into(),
            stt_model: "whisper-1".into(),
            stt_api_key: "sk-openai".into(),
            tool_api_base_url: "https://api.deepseek.com".into(),
            tool_api_key: "sk-ds".into(),
            ..AppSettings::default()
        };
        let c = Config::from_settings(&s).unwrap();
        assert_eq!(c.dialect, Dialect::DeepSeek);
        assert_eq!(c.endpoint(), "https://api.deepseek.com/v1/tools/asr");
        assert!(c.model.is_empty(), "DeepSeek 的转写没有模型名");
        assert_eq!(c.api_key, "sk-ds", "用的是工具接口那把 key");

        // 只到 /v1 为止时补尾段。
        let c = Config::deepseek("https://api.deepseek.com/v1", "k").unwrap();
        assert_eq!(c.endpoint(), "https://api.deepseek.com/v1/tools/asr");
        // 已经粘了完整路径时原样用。
        let c = Config::deepseek("http://gw/tools/asr", "k").unwrap();
        assert_eq!(c.endpoint(), "http://gw/tools/asr");
    }

    /// 没 key 就是没配：不能因为地址默认填好了就以为能用。
    #[test]
    fn the_deepseek_dialect_needs_a_key() {
        assert!(Config::deepseek("https://api.deepseek.com", "  ").is_err());
        assert!(Config::deepseek("", "sk").is_err());
        let s = AppSettings {
            stt_dialect: "deepseek".into(),
            ..AppSettings::default()
        };
        assert!(Config::from_settings(&s).is_err());
    }

    /// 未知值按 OpenAI 兼容处理 —— 老设置文件里没有这个字段，不能因此变成「没配」。
    #[test]
    fn an_unknown_dialect_falls_back_to_openai() {
        assert_eq!(Dialect::from_setting(""), Dialect::OpenAi);
        assert_eq!(Dialect::from_setting("openai"), Dialect::OpenAi);
        assert_eq!(Dialect::from_setting("deepseek"), Dialect::DeepSeek);
        assert_eq!(Dialect::from_setting(" DeepSeek "), Dialect::OpenAi);
    }

    /// DeepSeek 只收 WAV / Ogg Opus：别的格式在本地就说清，别传完等 400。
    #[test]
    fn the_deepseek_dialect_rejects_other_audio_formats() {
        let cfg = Config::deepseek("https://api.deepseek.com", "k").unwrap();
        let wav = sample_wav();
        assert!(check_deepseek_input(&cfg, &wav, "audio/wav").is_ok());
        assert!(check_deepseek_input(&cfg, &wav, "audio/ogg").is_ok());

        let e = check_deepseek_input(&cfg, &wav, "audio/webm").unwrap_err();
        assert!(e.contains("PCM WAV"), "{e}");

        // OpenAI 线不挑格式，同一份检查直接放行。
        let openai = Config::new("http://h/v1", "whisper-1", "").unwrap();
        assert!(check_deepseek_input(&openai, &wav, "audio/webm").is_ok());
    }

    /// 时长从 WAV 头里读，不依赖样本之外的任何东西。
    #[test]
    fn the_wav_duration_is_read_from_the_header() {
        let wav = sample_wav();
        let secs = wav_duration_secs(&wav).expect("样本是可解析的 WAV");
        // 16 kHz 16 位单声道 → 32 KB/s；样本约 3 秒。
        assert!((2.0..6.0).contains(&secs), "读出来是 {secs} 秒");
        // 不是 WAV 时不给结论（交给服务端判断，而不是误拒）。
        assert_eq!(wav_duration_secs(b"not a wav at all"), None);
        assert_eq!(wav_duration_secs(&wav[..10]), None);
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
        // 16 kHz 单声道 PCM16：头里声明的长度与真实长度必须对得上，
        // 服务端才不会当成截断文件。
        let riff_len = u32::from_le_bytes([wav[4], wav[5], wav[6], wav[7]]) as usize;
        assert_eq!(riff_len, wav.len() - 8);
        assert_eq!(u16::from_le_bytes([wav[22], wav[23]]), 1, "单声道");
        assert_eq!(
            u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]),
            16_000,
            "16 kHz"
        );
        // 测试按钮会失败在「样本没人声」上，所以样本必须够长、够像一句话。
        assert!(wav.len() > 32_000, "至少要一秒的人声");
        assert!(!SAMPLE_TEXT.trim().is_empty());
    }
}
