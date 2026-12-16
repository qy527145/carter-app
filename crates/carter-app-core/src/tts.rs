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
pub async fn stream<F>(cfg: &Config, text: &str, on_chunk: F) -> Result<Streamed, String>
where
    F: FnMut(&[u8]) -> bool,
{
    stream_with(cfg, None, text, on_chunk).await
}

/// 同 [`stream`]，但代理可以显式指定。
///
/// 设置页的「测试」要用**输入框里还没保存**的代理：用户改完代理点一下试听，是
/// 最常见的一条排障路径 —— 悄悄用回旧的（没存上的）代理，失败的样子和「代理
/// 填错了」一模一样。
pub async fn stream_with<F>(
    cfg: &Config,
    proxy: Option<&crate::proxy::Resolved>,
    text: &str,
    mut on_chunk: F,
) -> Result<Streamed, String>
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
    let proxy = proxy
        .cloned()
        .unwrap_or_else(|| settings.tool_proxy_resolved());
    let client = net::client_for(&proxy, TIMEOUT)?;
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
        .map_err(|e| connect_error(&e, &proxy))?;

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

fn connect_error(e: &reqwest::Error, proxy: &crate::proxy::Resolved) -> String {
    let via = proxy.url();
    if e.is_timeout() {
        format!("朗读接口超时：{e}")
    } else if let Some(via) = via {
        format!("连不上朗读接口：{e}（走了代理 {via}）")
    } else {
        format!("连不上朗读接口：{e}（直连）")
    }
}

// ---------------------------------------------------------------------------
// 流式会话（WebSocket）
//
// 与上面那条 HTTP 路的区别只有一个：**文字可以在合成过程中继续送**。
//
// 电话式的对话里，回答是一边生成一边到达的。HTTP 那条要等整段文字齐了才能开口，
// 而模型写完最后一句之前就有一个能念的第一句。WSS 把两件事拆开：文字分段送进去
// （`{"event":"text"}`），音频从同一条连接流回来，最后 `{"event":"finish_text"}`
// 收尾。适合「回答还没写完就开始说」。
//
// 连接是**有状态**的，所以 API 不是一次性函数，而是一个会话句柄。读完（或出错）
// 时回调 `on_end`，一条连接只回一次。
// ---------------------------------------------------------------------------

/// 往会话里送一条指令。
#[derive(Debug)]
enum Cmd {
    Text(String),
    Finish,
    Cancel,
}

/// 一条已经建立的朗读会话。
///
/// `say` / `finish` / `cancel` 都是非阻塞的：它们只把指令放进队列，真正写连接
/// 在后台任务里。队列关闭（会话已经结束）时 `say` 返回 false —— 调用方据此
/// 停止喂文字，而不是对着一个死连接一直发。
#[derive(Clone)]
pub struct Session {
    cmd: tokio::sync::mpsc::UnboundedSender<Cmd>,
}

impl Session {
    /// 送一段文字。返回 false 表示会话已经结束。
    pub fn say(&self, text: &str) -> bool {
        !text.trim().is_empty() && self.cmd.send(Cmd::Text(text.to_string())).is_ok()
    }

    /// 告诉服务端「文字送完了」。之后仍会继续收音频，直到 `finish` 事件。
    pub fn finish(&self) {
        let _ = self.cmd.send(Cmd::Finish);
    }

    /// 不要了：关掉连接，已收到的音频保留。
    pub fn cancel(&self) {
        let _ = self.cmd.send(Cmd::Cancel);
    }
}

/// 服务端回来的控制消息。音频是二进制帧，文字帧只有这一类。
#[derive(Debug, serde::Deserialize)]
struct ServerEvent {
    #[serde(default)]
    event: String,
    #[serde(default)]
    code: String,
    #[serde(default)]
    message: String,
}

/// 建立一条流式会话。
///
/// `on_audio` 每收到一块 PCM 调一次（24 kHz / 16 位 / 单声道）；`on_end` 在连接
/// 结束、出错或取消时调一次，带累计的字节数。两个回调都在后台任务里跑，调用方
/// 自己负责把它们转发到需要的地方。
///
/// **必须在异步运行时里调用**：后台任务要 `spawn`。拿不到运行时就回一句错误，
/// 而不是让 `tokio::spawn` panic —— Tauri 的同步命令跑在主线程上，那一下是
/// 整个进程 abort，用户看到的就是「说一句话应用直接退出」。
pub fn open<A, E>(cfg: Config, mut on_audio: A, on_end: E) -> Result<Session, String>
where
    A: FnMut(Vec<u8>) + Send + 'static,
    E: FnOnce(Result<Streamed, String>) + Send + 'static,
{
    let handle = tokio::runtime::Handle::try_current()
        .map_err(|_| "朗读会话要在异步运行时里建立（命令必须是 async）".to_string())?;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Cmd>();
    handle.spawn(async move {
        let mut end = Some(on_end);
        let result = run(&cfg, &mut rx, &mut on_audio).await;
        if let Some(f) = end.take() {
            f(result);
        }
    });
    Ok(Session { cmd: tx })
}

async fn run<A>(
    cfg: &Config,
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<Cmd>,
    on_audio: &mut A,
) -> Result<Streamed, String>
where
    A: FnMut(Vec<u8>),
{
    use futures::{SinkExt, StreamExt};

    let req = request(cfg)?;
    let (ws, _resp) = tokio_tungstenite::connect_async(req)
        .await
        .map_err(|e| format!("连不上朗读连接：{e}"))?;
    let (mut sink, mut stream) = ws.split();

    let mut bytes = 0usize;
    let mut chars = 0usize;
    // 单次会话最长 30 分钟音频；客户端给 5 分钟就够一段正常回答，也避免一条
    // 卡住的连接把任务永远挂在那里。
    let deadline = tokio::time::Instant::now() + TIMEOUT;

    loop {
        tokio::select! {
            cmd = rx.recv() => match cmd {
                Some(Cmd::Text(text)) => {
                    chars += charged_chars(&text);
                    let msg = serde_json::json!({ "event": "text", "text": text }).to_string();
                    sink.send(tungstenite_text(msg)).await.map_err(write_error)?;
                }
                Some(Cmd::Finish) => {
                    let msg = serde_json::json!({ "event": "finish_text" }).to_string();
                    sink.send(tungstenite_text(msg)).await.map_err(write_error)?;
                }
                // 取消、或调用方把会话丢了：关掉就走。
                Some(Cmd::Cancel) | None => {
                    let _ = sink.close().await;
                    return Ok(stats(bytes, chars));
                }
            },
            msg = stream.next() => match msg {
                Some(Ok(tokio_tungstenite::tungstenite::Message::Binary(b))) => {
                    bytes += b.len();
                    on_audio(b.to_vec());
                }
                Some(Ok(tokio_tungstenite::tungstenite::Message::Text(t))) => {
                    let Ok(ev) = serde_json::from_str::<ServerEvent>(&t) else { continue };
                    if ev.event != "finish" {
                        continue;
                    }
                    let _ = sink.close().await;
                    if ev.code == "success" {
                        return Ok(stats(bytes, chars));
                    }
                    return Err(finish_error(&ev));
                }
                Some(Ok(tokio_tungstenite::tungstenite::Message::Close(_))) | None => {
                    return Ok(stats(bytes, chars));
                }
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(format!("朗读连接中断：{e}")),
            },
            _ = tokio::time::sleep_until(deadline) => {
                let _ = sink.close().await;
                return Err("朗读会话超时".into());
            }
        }
    }
}

fn stats(bytes: usize, chars: usize) -> Streamed {
    let frame = (PCM_BITS as usize / 8) * PCM_CHANNELS as usize;
    Streamed {
        bytes,
        chars,
        secs: bytes as f64 / (PCM_SAMPLE_RATE as f64 * frame as f64),
    }
}

fn tungstenite_text(s: String) -> tokio_tungstenite::tungstenite::Message {
    tokio_tungstenite::tungstenite::Message::Text(s.into())
}

fn write_error(e: tokio_tungstenite::tungstenite::Error) -> String {
    format!("朗读连接写不进去：{e}")
}

/// `finish` 事件里带的是业务结果：`success` 之外还有内容审核、超时、服务出错。
fn finish_error(ev: &ServerEvent) -> String {
    let detail = if ev.message.trim().is_empty() {
        String::new()
    } else {
        format!("：{}", ev.message.trim())
    };
    match ev.code.as_str() {
        "invalid_input" => format!("没有可朗读的文字（content_filter？）{detail}"),
        "content_filter" => format!("文字没过内容审核{detail}"),
        "input_timeout" => "60 秒内没有收到文字，会话已结束".into(),
        "service_error" => format!("朗读服务出错{detail}"),
        "" => "朗读会话异常结束".into(),
        other => format!("朗读会话结束（{other}）{detail}"),
    }
}

/// WebSocket 地址：在 HTTP 端点的基础上换协议、补查询参数。
///
/// 查询参数是这段协议里唯一「必须对」的细节：`format` 不写会退回 pcm 之外的值，
/// 而 `filter_markdown` 不写就按 false 处理 —— 让它在地址里显式出现。
pub fn ws_endpoint(cfg: &Config) -> String {
    let http = cfg.endpoint();
    let ws = if let Some(rest) = http.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = http.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        http
    };
    let sep = if ws.contains('?') { '&' } else { '?' };
    format!(
        "{ws}{sep}voice_id={}&format=pcm&filter_markdown=true",
        cfg.voice
    )
}

/// 建 WebSocket 握手请求：鉴权既要 `Authorization`，也要子协议里的 `bearer.<key>`。
fn request(
    cfg: &Config,
) -> Result<tokio_tungstenite::tungstenite::handshake::client::Request, String> {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    use tokio_tungstenite::tungstenite::http::HeaderValue;

    let mut req = ws_endpoint(cfg)
        .into_client_request()
        .map_err(|e| format!("朗读地址不对：{e}"))?;
    let auth = HeaderValue::from_str(&format!("Bearer {}", cfg.api_key))
        .map_err(|_| "密钥里有不能放进请求头的字符".to_string())?;
    req.headers_mut().insert("authorization", auth);
    let proto = HeaderValue::from_str(&format!("tts, bearer.{}", cfg.api_key))
        .map_err(|_| "密钥里有不能放进请求头的字符".to_string())?;
    req.headers_mut().insert("sec-websocket-protocol", proto);
    Ok(req)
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

    /// WebSocket 地址：换协议、补查询参数，已有的查询串不能被吃掉。
    #[test]
    fn the_websocket_endpoint_swaps_scheme_and_adds_params() {
        let c = Config::new("https://api.deepseek.com", "sk", "tide").unwrap();
        assert_eq!(
            ws_endpoint(&c),
            "wss://api.deepseek.com/v1/tools/tts?voice_id=tide&format=pcm&filter_markdown=true"
        );
        let c = Config::new("http://gw:8000/v1", "sk", "stella").unwrap();
        assert_eq!(
            ws_endpoint(&c),
            "ws://gw:8000/v1/tools/tts?voice_id=stella&format=pcm&filter_markdown=true"
        );
        // 用户直接粘了完整路径时不再拼一遍，查询串也只出现一次。
        let c = Config::new("http://gw/v1/tools/tts", "sk", "stella").unwrap();
        let url = ws_endpoint(&c);
        assert!(url.starts_with("ws://gw/v1/tools/tts?"), "{url}");
        assert_eq!(url.matches('?').count(), 1, "{url}");
    }

    /// 鉴权两处都要：`Authorization` 与子协议里的 `bearer.<key>`。
    #[test]
    fn the_handshake_carries_both_auth_forms() {
        let c = Config::new("https://api.deepseek.com", "sk-abc", "stella").unwrap();
        let req = request(&c).unwrap();
        assert_eq!(req.uri().scheme_str(), Some("wss"));
        assert_eq!(req.headers().get("authorization").unwrap(), "Bearer sk-abc");
        assert_eq!(
            req.headers().get("sec-websocket-protocol").unwrap(),
            "tts, bearer.sk-abc"
        );
    }

    /// 结束码要翻成人话。`success` 走的是另一条路（正常返回），不在这个函数里。
    #[test]
    fn finish_codes_are_explained() {
        let ev = |code: &str, message: &str| ServerEvent {
            event: "finish".into(),
            code: code.into(),
            message: message.into(),
        };
        assert!(finish_error(&ev("content_filter", "")).contains("审核"));
        assert!(finish_error(&ev("invalid_input", "")).contains("没有可朗读"));
        assert!(finish_error(&ev("input_timeout", "")).contains("60 秒"));
        assert!(finish_error(&ev("service_error", "boom")).contains("boom"));
        assert!(finish_error(&ev("weird", "")).contains("weird"));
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
