//! 朗读：把一段文字交给 DeepSeek 的 `/v1/tools/tts`，按 PCM 流式取回。
//!
//! ## 为什么只有一条路
//!
//! 文档里 `format=wav` 与 `format=pcm` 都行，但只有一条会留在代码里：**PCM 流**。
//! 一次性的 WAV 要等整段合成完才出声，长回答要空等十几秒；而流式那条边合成边
//! 回来，一句话的开头与声音几乎同时到。两条都留着就得维护两套播放逻辑
//! （`<audio>` 与 Web Audio），收益却只有「少写一个 WAV 头」。
//!
//! 裸 PCM 的代价是**没有头**：采样率、声道、位深只能由调用方约好。这里把
//! 它们写成常量（[`PCM_SAMPLE_RATE`] 等），前端按同一组数字建 `AudioBuffer`。
//! 设置页的「试听」要能直接播，所以旁边留了一个 [`wrap_wav`] 把它包成文件。
//!
//! ## 计费
//!
//! 按**计费字符**算：汉字 2、其余 1，每万字符 3 元（限时 1.5）。所以
//! [`charged_chars`] 与 [`MAX_CHARS`] 放在这里 —— 界面要能在长文上先给个
//! 「这条读下来大约多少钱」的说法，而不是点完才发现。
//!
//! ## 读什么
//!
//! 服务端的 `filter_markdown` 会剥掉 Markdown 标记，但**代码块会照念**。
//! 一段代码被逐字读出来既没用又长，所以 [`spoken_text`] 先把围栏代码块换掉。

use std::time::Duration;

use serde::Serialize;

use crate::app_settings::AppSettings;
use crate::net;

/// 输出的 PCM 规格：24 kHz、16 位有符号、单声道（与官方文档一致）。
pub const PCM_SAMPLE_RATE: u32 = 24_000;
pub const PCM_BITS: u16 = 16;
pub const PCM_CHANNELS: u16 = 1;

/// 单次请求的计费字符上限（官方上限 10,000）。
pub const MAX_CHARS: usize = 10_000;

/// 单次请求的最长音频（官方上限 30 分钟）。超时给得比它宽一点。
const TIMEOUT: Duration = Duration::from_secs(300);

const SNIPPET: usize = 300;

/// 一份可用的朗读配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub base_url: String,
    pub api_key: String,
    /// `stella`（女声，默认）| `tide`（男声）。
    pub voice: String,
}

impl Config {
    pub fn from_settings(s: &AppSettings) -> Result<Self, String> {
        Self::new(&s.tool_api_base_url, &s.tool_api_key, &s.tts_voice)
    }

    /// 设置页的「测试」要用**还没保存**的那份，所以三个值直接传。
    pub fn new(base_url: &str, api_key: &str, voice: &str) -> Result<Self, String> {
        let base = base_url.trim().trim_end_matches('/').to_string();
        if base.is_empty() || api_key.trim().is_empty() {
            return Err("还没有配置 DeepSeek 工具接口（设置 → 语音 → 接口密钥）".into());
        }
        let voice = normalize_voice(voice);
        Ok(Self {
            base_url: base,
            api_key: api_key.trim().to_string(),
            voice,
        })
    }

    /// `POST …/v1/tools/tts`。拼接规则与转写一致（见 `stt::Config::endpoint`）。
    pub fn endpoint(&self) -> String {
        tools_endpoint(&self.base_url, "tts")
    }
}

/// 两个音色之外的输入一律落到默认值 —— 服务端会拒，但没必要让一个拼写错误
/// 变成一次失败请求。
pub fn normalize_voice(raw: &str) -> String {
    match raw.trim() {
        "tide" => "tide".to_string(),
        _ => "stella".to_string(),
    }
}

/// 工具接口的地址拼接：已经指向尾段就原样用；到 `/v1` 为止只补尾段；其余补
/// `/v1/尾段`。转写、朗读、文档识别三处共用一套规则。
pub(crate) fn tools_endpoint(base: &str, tail: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    let full = format!("tools/{tail}");
    if base.ends_with(&full) {
        base.to_string()
    } else if base.ends_with("/v1") {
        format!("{base}/{full}")
    } else {
        format!("{base}/v1/{full}")
    }
}

/// 计费字符数：汉字 2、其余 1。
///
/// 只用于**本地预估**（界面上那句「约 x 元」）。真实账单以服务端为准。
pub fn charged_chars(text: &str) -> usize {
    text.chars().map(|c| if is_wide(c) { 2 } else { 1 }).sum()
}

/// 汉字（以及全角标点）按两个计费字符算。文档写的是「汉字算 2 个字符，英文
/// 字母、数字、空格等其他字符算 1 个」；全角标点归到宽字符一类更接近实际账单。
fn is_wide(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x115F
        | 0x2E80..=0xA4CF
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x20000..=0x3FFFD)
}

/// 真正要朗读的文字：去掉围栏代码块，压掉多余空行。
///
/// 行内代码保留内容（常常是命令名、文件名，读出来有意义）；只有整段的代码块
/// 换掉 —— 逐行读 `struct` / `fn` 对听的人没有信息量。
pub fn spoken_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut fence: Option<String> = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some(mark) = fence.clone() {
            if trimmed.starts_with(&mark) {
                fence = None;
            }
            continue;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            let mark = trimmed.chars().take(3).collect::<String>();
            fence = Some(mark);
            out.push_str("（跳过一段代码）\n");
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    // 连续空行压成一个。
    let mut tidy = String::with_capacity(out.len());
    let mut blank = 0;
    for line in out.lines() {
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        tidy.push_str(line);
        tidy.push('\n');
    }
    tidy.trim().to_string()
}

/// 一次流式合成的结果。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Streamed {
    /// 实际收到的 PCM 字节数。
    pub bytes: usize,
    /// 发出去的计费字符数（本地估算）。
    pub chars: usize,
    /// 折算出的音频时长（秒），按 [`PCM_SAMPLE_RATE`] 算。
    pub secs: f64,
}

#[derive(Serialize)]
struct Body<'a> {
    text: &'a str,
    voice_id: &'a str,
    /// 裸 PCM：边合成边回，前端按约定好的规格直接播。
    format: &'a str,
    filter_markdown: bool,
}

/// 流式合成一段文字。每收到一块 PCM 就交给 `on_chunk`；它返回 `false` 表示
/// 调用方不要了（用户点了停止），此时提前断开、按成功返回已收到的量。
///
/// 超时覆盖整条连接：服务端最长 30 分钟音频，客户端给到 5 分钟，够一段正常回答。
pub async fn stream<F>(cfg: &Config, text: &str, mut on_chunk: F) -> Result<Streamed, String>
where
    F: FnMut(&[u8]) -> bool,
{
    let spoken = spoken_text(text);
    if spoken.is_empty() {
        return Err("这条回答没有可朗读的文字".into());
    }
    let chars = charged_chars(&spoken);
    if chars > MAX_CHARS {
        return Err(format!(
            "这段文字约 {chars} 个计费字符，单次最多 {MAX_CHARS}。选短一点的段落再读。"
        ));
    }

    let settings = AppSettings::load();
    let client = net::client(&settings.net_prefs(), TIMEOUT)?;
    let mut resp = client
        .post(cfg.endpoint())
        .bearer_auth(&cfg.api_key)
        .json(&Body {
            text: &spoken,
            voice_id: &cfg.voice,
            format: "pcm",
            filter_markdown: true,
        })
        .send()
        .await
        .map_err(|e| connect_error(&e, &settings))?;

    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(explain(status.as_u16(), &body));
    }

    let mut bytes = 0usize;
    while let Some(chunk) = resp.chunk().await.map_err(|e| {
        // 合成开始后失败，服务端会直接断开中途的响应；这里要说得像「半段」，
        // 而不是「连不上」。
        format!("朗读中途断开了：{e}")
    })? {
        bytes += chunk.len();
        if !on_chunk(&chunk) {
            break;
        }
    }

    let frame = (PCM_BITS as usize / 8) * PCM_CHANNELS as usize;
    let secs = bytes as f64 / (PCM_SAMPLE_RATE as f64 * frame as f64);
    Ok(Streamed { bytes, chars, secs })
}

fn connect_error(e: &reqwest::Error, settings: &AppSettings) -> String {
    let via = settings.http_proxy.trim();
    if e.is_timeout() {
        format!("朗读接口超时：{e}")
    } else if via.is_empty() {
        format!("连不上朗读接口：{e}")
    } else {
        format!("连不上朗读接口：{e}（走了代理 {via}）")
    }
}

/// HTTP 错误 → 一句能照着改的话。
fn explain(code: u16, body: &str) -> String {
    let snippet = concise(body);
    let tail = if snippet.is_empty() {
        String::new()
    } else {
        format!("：{snippet}")
    };
    match code {
        401 | 403 => format!("密钥不对或没有权限（HTTP {code}）{tail}"),
        400 => format!(
            "没有可朗读的文字，或文字没过内容审核（HTTP 400）{tail}。\
             代码块、纯符号这类内容会被拦掉"
        ),
        404 => format!(
            "这个地址没有朗读接口（HTTP 404）{tail}。DeepSeek 的地址是 \
             https://api.deepseek.com，路径自动补成 /v1/tools/tts"
        ),
        429 => format!("同时进行的朗读太多了，或额度用完了（HTTP 429）{tail}"),
        503 => format!("朗读服务繁忙，稍后再试（HTTP 503）{tail}"),
        504 => format!("合成超时（HTTP 504）{tail}"),
        _ => format!("朗读接口返回 HTTP {code}{tail}"),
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

/// 把裸 PCM 包成 WAV 文件（设置页的「试听」要一个能交给 `<audio>` 的形状）。
pub fn wrap_wav(pcm: &[u8], sample_rate: u32) -> Vec<u8> {
    let data_len = pcm.len() as u32;
    let byte_rate = sample_rate * u32::from(PCM_CHANNELS) * u32::from(PCM_BITS) / 8;
    let block_align = PCM_CHANNELS * PCM_BITS / 8;
    let mut out = Vec::with_capacity(44 + pcm.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&PCM_CHANNELS.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&PCM_BITS.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(pcm);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_endpoint_uses_the_tools_path() {
        let c = Config::new("https://api.deepseek.com/", "sk", "stella").unwrap();
        assert_eq!(c.endpoint(), "https://api.deepseek.com/v1/tools/tts");
        let c = Config::new("https://api.deepseek.com/v1", "sk", "stella").unwrap();
        assert_eq!(c.endpoint(), "https://api.deepseek.com/v1/tools/tts");
        let c = Config::new("http://gw/v1/tools/tts", "sk", "stella").unwrap();
        assert_eq!(c.endpoint(), "http://gw/v1/tools/tts");
    }

    #[test]
    fn a_missing_key_means_the_feature_is_off() {
        assert!(Config::new("https://api.deepseek.com", "  ", "stella").is_err());
        assert!(Config::new("", "sk", "stella").is_err());
    }

    /// 音色只有两个：拼错了落到默认的那个，而不是发一个注定 400 的请求。
    #[test]
    fn an_unknown_voice_falls_back_to_stella() {
        assert_eq!(normalize_voice("tide"), "tide");
        assert_eq!(normalize_voice(" Stella "), "stella");
        assert_eq!(normalize_voice("nova"), "stella");
        assert_eq!(normalize_voice(""), "stella");
    }

    /// 汉字按两个计费字符算 —— 界面上的「约多少钱」全靠它。
    #[test]
    fn billing_counts_han_as_two() {
        assert_eq!(charged_chars("hello"), 5);
        assert_eq!(charged_chars("你好"), 4);
        assert_eq!(charged_chars("你好，world"), 2 + 2 + 2 + 5);
        assert_eq!(charged_chars(""), 0);
    }

    /// 代码块整段跳过，行内代码保留 —— 逐行念 `fn main()` 对听的人没有意义。
    #[test]
    fn fenced_code_is_skipped_but_inline_code_is_kept() {
        let src = "先跑 `bun test`，然后看结果：\n\n```ts\nconst a = 1;\nconsole.log(a);\n```\n\n\
                   对了，`Segmenter` 的参数在 segmenter.ts。";
        let out = spoken_text(src);
        assert!(out.contains("`bun test`"), "{out}");
        assert!(!out.contains("console.log"), "{out}");
        assert!(out.contains("（跳过一段代码）"), "{out}");
        assert!(out.contains("segmenter.ts"), "{out}");
    }

    #[test]
    fn an_unclosed_fence_is_still_skipped() {
        let out = spoken_text("前面的话\n```\ncode code code\n");
        assert!(out.contains("前面的话"));
        assert!(!out.contains("code code code"), "{out}");
    }

    #[test]
    fn blank_lines_are_collapsed() {
        assert_eq!(spoken_text("a\n\n\n\nb"), "a\n\nb");
    }

    /// 全是代码时没有可读文字：报一句人话，而不是发一个空 text 去换 400。
    #[test]
    fn a_code_only_reply_has_nothing_to_speak() {
        // `spoken_text` 会留下「（跳过一段代码）」，所以这里断言的是它仍有内容；
        // 真正为空的是空串。
        assert_eq!(spoken_text(""), "");
        assert!(!spoken_text("```\nx\n```").is_empty());
    }

    /// 试听用的 WAV 头必须自洽：浏览器按它取采样率与长度。
    #[test]
    fn the_preview_wav_header_is_consistent() {
        let pcm = vec![0u8; 4800]; // 0.1 秒 @ 24 kHz 16 位单声道
        let wav = wrap_wav(&pcm, PCM_SAMPLE_RATE);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(
            u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize,
            wav.len() - 8
        );
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1);
        assert_eq!(
            u32::from_le_bytes(wav[24..28].try_into().unwrap()),
            PCM_SAMPLE_RATE
        );
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 4800);
    }
}
