//! 代理：三层设置合成「这一次请求实际走哪条线」。
//!
//! ## 为什么需要这一层
//!
//! 对话请求走的是 llm_adapt 的客户端，而它是**显式禁掉系统代理**的：配置里没有
//! `proxy` 就 `.no_proxy()`。所以「系统里开了 Clash」对渠道请求完全没有作用 ——
//! 墙外的官方端点、只有代理才通的中转站，在应用里就是连不上。这里把代理变成
//! 应用能表达的东西，并且按层级合成：
//!
//! ```text
//! 应用默认（设置 → 网络）      system | direct | custom
//!    ▲ 没单独设置时跟随它
//! 渠道 / 语音 / 朗读与文档 / 判定   inherit | system | direct | custom
//! ```
//!
//! `inherit` 只存在于第二层 —— 应用默认本身再「跟随自己」没有意义，解析时落到
//! `system`。
//!
//! ## 「跟随系统代理」实际是什么
//!
//! reqwest 开了 `system-proxy` 特性，客户端不设代理时会自动读系统设置；但对话
//! 链路要的是一个**地址**（`ClientConfig.proxy`），拿不到地址就等于直连。所以这里
//! 自己探测一遍：环境变量（各平台都认）→ macOS 的 `scutil --proxy` → Windows 的
//! 注册表。探测结果缓存 30 秒，用户中途开关代理工具不用重启应用。
//!
//! 探测到的只有 HTTP/HTTPS 代理。PAC 脚本与 SOCKS-only 的系统设置不展开 ——
//! 前者要实现一个脚本解释器，后者在「系统里只开了 SOCKS」时给出一个错误地址
//! 比直连更糟。这两种情况按「没检测到」处理，界面上会写明实际是直连。

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// 每个代理位置在设置文件里存的字符串。
pub const INHERIT: &str = "inherit";
pub const SYSTEM: &str = "system";
pub const DIRECT: &str = "direct";
pub const CUSTOM: &str = "custom";

/// 代理模式。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    /// 跟随上一级（应用默认）。应用默认自己不该是它。
    #[default]
    Inherit,
    /// 跟随系统 / 环境变量里的代理。
    System,
    /// 直连，连系统代理也不看。
    Direct,
    /// 用户填的地址。
    Custom,
}

impl Mode {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "system" => Self::System,
            "direct" | "none" | "off" => Self::Direct,
            "custom" => Self::Custom,
            // 空串、`inherit`、以及将来才认识的值：都按「跟随上一级」处理。
            _ => Self::Inherit,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Inherit => INHERIT,
            Self::System => SYSTEM,
            Self::Direct => DIRECT,
            Self::Custom => CUSTOM,
        }
    }
}

/// 一个代理位置的原始设置（存进 `settings.json` 或 `config.toml` 的那两个键）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Setting {
    pub mode: Mode,
    /// `custom` 时才有意义。别的模式下也原样留着 —— 用户来回切换模式时，
    /// 填过的地址不该被抹掉。
    pub url: String,
}

impl Setting {
    pub fn from_raw(mode: &str, url: &str) -> Self {
        Self {
            mode: Mode::parse(mode),
            url: url.trim().to_string(),
        }
    }

    pub fn is_inherit(&self) -> bool {
        self.mode == Mode::Inherit
    }

    /// 应用默认那一层：`inherit` 没有上一级可跟，落成「跟随系统代理」。
    pub fn global(&self) -> Self {
        if self.is_inherit() {
            Self {
                mode: Mode::System,
                url: self.url.clone(),
            }
        } else {
            self.clone()
        }
    }

    /// 应用默认这一层单独解析出来的结果。
    pub fn resolved(&self) -> Resolved {
        resolve(&Self::default(), self)
    }
}

/// 合成之后实际要用的代理。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Resolved {
    /// 跟随系统代理。真正用的时候还要探测一次地址（[`Resolved::url`]）。
    #[default]
    System,
    /// 直连。
    Direct,
    /// 指定地址。
    Custom(String),
}

impl Resolved {
    /// 这次请求实际要用的代理地址。`None` = 直连。
    ///
    /// `System` 会去读系统设置（30 秒缓存）；读不到就是 `None`。
    pub fn url(&self) -> Option<String> {
        match self {
            Self::System => system_proxy_url(),
            Self::Direct => None,
            Self::Custom(url) => Some(url.clone()),
        }
    }

    /// 给界面看的一句话：「系统代理 http://127.0.0.1:7890」「直连」「127.0.0.1:7897」。
    pub fn describe(&self) -> String {
        match self {
            Self::System => match system_proxy_url() {
                Some(url) => format!("系统代理 {url}"),
                None => "系统代理（没检测到，实际直连）".into(),
            },
            Self::Direct => "直连".into(),
            Self::Custom(url) => url.clone(),
        }
    }

    /// 套到 reqwest 的客户端上。
    ///
    /// `System` 刻意**不动** builder：reqwest 自己会读系统设置（`system-proxy`
    /// 特性），比我们探测得更全（比如 Windows 的按协议分表）。探测只用来给界面
    /// 显示、以及给对话链路补一个地址。
    pub fn apply(&self, builder: reqwest::ClientBuilder) -> Result<reqwest::ClientBuilder, String> {
        match self {
            Self::System => Ok(builder),
            Self::Direct => Ok(builder.no_proxy()),
            Self::Custom(url) => {
                let proxy =
                    reqwest::Proxy::all(url).map_err(|e| format!("代理地址不对（{url}）：{e}"))?;
                Ok(builder.proxy(proxy))
            }
        }
    }

    /// 套到对话链路的客户端配置上。
    ///
    /// llm_adapt 在 `proxy = None` 时会 `.no_proxy()`，所以「跟随系统代理」必须
    /// 先把地址探出来；探不到就保持 `None`（等效直连，也是它原本的行为）。
    pub fn apply_llm(&self, cfg: &mut llm_adapt_core::ClientConfig) {
        cfg.proxy = self.url().map(|url| llm_adapt_core::ProxyConfig { url });
    }

    /// 建一个带这次代理设置的 reqwest 客户端。语音、朗读、文档识别、判定共用。
    pub fn client(&self, timeout: Duration) -> Result<reqwest::Client, String> {
        self.apply(reqwest::Client::builder().timeout(timeout))?
            .build()
            .map_err(|e| format!("建 HTTP 客户端失败：{e}"))
    }
}

/// 合成：`local` 是渠道 / 某个接口自己的设置，`global` 是应用默认。
///
/// 选了「指定代理」却没填地址时按**直连**处理 —— 与其让 reqwest 拿空串报一个
/// 看不懂的错，不如让这次请求直连；界面上会把空着的那一栏标出来。
pub fn resolve(local: &Setting, global: &Setting) -> Resolved {
    let global = global.global();
    let pick = if local.is_inherit() { &global } else { local };
    match pick.mode {
        Mode::Custom => {
            let url = normalize_url(&pick.url);
            if url.is_empty() {
                Resolved::Direct
            } else {
                Resolved::Custom(url)
            }
        }
        Mode::Direct => Resolved::Direct,
        // 上面 `global()` 已经消掉了顶层可能出现的 inherit。
        Mode::System | Mode::Inherit => Resolved::System,
    }
}

/// 补协议：用户习惯只填 `127.0.0.1:7897`（浏览器扩展那种写法）。
pub fn normalize_url(raw: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() {
        return String::new();
    }
    if raw.contains("://") {
        raw.to_string()
    } else {
        format!("http://{raw}")
    }
}

// ---------------------------------------------------------------------------
// 系统代理探测
// ---------------------------------------------------------------------------

const PROBE_TTL: Duration = Duration::from_secs(30);

struct Cached {
    at: Instant,
    url: Option<String>,
}

fn cache() -> &'static Mutex<Option<Cached>> {
    static CACHE: OnceLock<Mutex<Option<Cached>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

/// 系统代理地址（`http://host:port`）。`None` = 没设置。
pub fn system_proxy_url() -> Option<String> {
    let now = Instant::now();
    if let Ok(cached) = cache().lock()
        && let Some(entry) = cached.as_ref()
        && now.duration_since(entry.at) < PROBE_TTL
    {
        return entry.url.clone();
    }
    let url = detect_system_proxy();
    if let Ok(mut cached) = cache().lock() {
        *cached = Some(Cached {
            at: now,
            url: url.clone(),
        });
    }
    url
}

fn detect_system_proxy() -> Option<String> {
    if let Some(url) = env_proxy() {
        return Some(url);
    }
    #[cfg(target_os = "macos")]
    if let Some(url) = macos_proxy() {
        return Some(url);
    }
    #[cfg(windows)]
    if let Some(url) = windows_proxy() {
        return Some(url);
    }
    None
}

/// 环境变量。顺序按「谁最可能指的是 HTTPS 出口」排：很多工具只设 `ALL_PROXY`，
/// 而 `ALL_PROXY` 常是 SOCKS —— SOCKS 地址同样能用（reqwest 打开了 socks 特性）。
fn env_proxy() -> Option<String> {
    for key in [
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
        "HTTP_PROXY",
        "http_proxy",
    ] {
        if let Ok(value) = std::env::var(key) {
            let value = normalize_url(&value);
            if !value.is_empty() {
                return Some(value);
            }
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn macos_proxy() -> Option<String> {
    let out = crate::platform::command("/usr/sbin/scutil")
        .arg("--proxy")
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| parse_scutil(&String::from_utf8_lossy(&out.stdout)))
        .flatten()
}

/// `scutil --proxy` 的输出 → `http://host:port`。HTTPS 优先于 HTTP。
///
/// 输出形如：
/// ```text
/// <dictionary> {
///   HTTPSEnable : 1
///   HTTPSPort : 7897
///   HTTPSProxy : 127.0.0.1
/// }
/// ```
/// 纯函数，测试里不需要真的跑 scutil。
pub fn parse_scutil(output: &str) -> Option<String> {
    let field = |name: &str| {
        output.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            (key.trim() == name).then(|| value.trim().to_string())
        })
    };
    // HTTPS 优先于 HTTP，两者都没有再看 SOCKS（系统里只开了 SOCKS 的配置并不少见，
    // 而 reqwest 的 socks 特性是开着的，`socks5://` 照样能用）。
    for (enable, proxy, port, scheme) in [
        ("HTTPSEnable", "HTTPSProxy", "HTTPSPort", "http"),
        ("HTTPEnable", "HTTPProxy", "HTTPPort", "http"),
        ("SOCKSEnable", "SOCKSProxy", "SOCKSPort", "socks5"),
    ] {
        if field(enable).as_deref() != Some("1") {
            continue;
        }
        let (Some(host), Some(port)) = (field(proxy), field(port)) else {
            continue;
        };
        if !host.is_empty() {
            return Some(format!("{scheme}://{host}:{port}"));
        }
    }
    None
}

#[cfg(windows)]
fn windows_proxy() -> Option<String> {
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings";
    let query = |name: &str| -> Option<String> {
        let out = crate::platform::command("reg")
            .args(["query", key, "/v", name])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        text.lines()
            .find(|line| line.contains(name))
            .and_then(|line| line.split_whitespace().last())
            .map(str::to_string)
    };
    if query("ProxyEnable").as_deref() != Some("0x1") {
        return None;
    }
    parse_windows_server(&query("ProxyServer")?)
}

/// Windows 的 `ProxyServer` 值：`127.0.0.1:7897` 或 `http=…;https=…`。
///
/// 与 [`parse_scutil`] 一样是纯函数 —— 这条分支在我们的开发机上跑不到，
/// 只能靠测试守住形状。
pub fn parse_windows_server(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if !raw.contains('=') {
        return Some(normalize_url(raw));
    }
    let pick = |scheme: &str| {
        raw.split(';').find_map(|part| {
            let (key, value) = part.split_once('=')?;
            key.trim()
                .eq_ignore_ascii_case(scheme)
                .then(|| value.trim().to_string())
                .filter(|value| !value.is_empty())
        })
    };
    // HTTPS → HTTP → SOCKS。最后一项补 `socks5://`：Windows 的这张表只写地址，
    // 协议由键名表达。
    if let Some(value) = pick("https").or_else(|| pick("http")) {
        return Some(normalize_url(&value));
    }
    pick("socks").map(|value| {
        if value.contains("://") {
            value
        } else {
            format!("socks5://{value}")
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inherit_follows_the_app_default() {
        let global = Setting::from_raw("custom", "127.0.0.1:7897");
        let local = Setting::default();
        assert_eq!(
            resolve(&local, &global),
            Resolved::Custom("http://127.0.0.1:7897".into())
        );
    }

    #[test]
    fn a_local_choice_beats_the_default() {
        let global = Setting::from_raw("custom", "http://127.0.0.1:7897");
        let direct = Setting::from_raw("direct", "");
        assert_eq!(resolve(&direct, &global), Resolved::Direct);
        let own = Setting::from_raw("custom", "socks5://127.0.0.1:1080");
        assert_eq!(
            resolve(&own, &global),
            Resolved::Custom("socks5://127.0.0.1:1080".into())
        );
    }

    #[test]
    fn an_app_default_of_inherit_means_system() {
        assert_eq!(Setting::default().global().mode, Mode::System);
        assert_eq!(
            resolve(&Setting::default(), &Setting::default()),
            Resolved::System
        );
    }

    #[test]
    fn custom_without_an_address_falls_back_to_direct() {
        let local = Setting::from_raw("custom", "   ");
        assert_eq!(resolve(&local, &Setting::default()), Resolved::Direct);
    }

    #[test]
    fn a_bare_host_gets_the_http_scheme() {
        assert_eq!(normalize_url(" 127.0.0.1:7897 "), "http://127.0.0.1:7897");
        assert_eq!(
            normalize_url("socks5h://127.0.0.1:1080"),
            "socks5h://127.0.0.1:1080"
        );
        assert_eq!(normalize_url(""), "");
    }

    #[test]
    fn unknown_modes_are_treated_as_inherit() {
        assert_eq!(Mode::parse(""), Mode::Inherit);
        assert_eq!(Mode::parse("whatever"), Mode::Inherit);
        assert_eq!(Mode::parse(" DIRECT "), Mode::Direct);
        assert_eq!(Setting::from_raw("off", "").mode, Mode::Direct);
    }

    #[test]
    fn scutil_prefers_https_and_ignores_disabled_entries() {
        let out = r#"<dictionary> {
  HTTPEnable : 0
  HTTPPort : 8888
  HTTPProxy : 10.0.0.1
  HTTPSEnable : 1
  HTTPSPort : 7897
  HTTPSProxy : 127.0.0.1
}"#;
        assert_eq!(parse_scutil(out).as_deref(), Some("http://127.0.0.1:7897"));
        assert_eq!(parse_scutil("<dictionary> {\n}"), None);
    }

    /// 系统里只开了 SOCKS 也要能用：reqwest 的 socks 特性是开着的，没必要退成直连。
    #[test]
    fn scutil_falls_back_to_a_socks_only_setting() {
        let out = r#"<dictionary> {
  SOCKSEnable : 1
  SOCKSPort : 1080
  SOCKSProxy : 127.0.0.1
}"#;
        assert_eq!(
            parse_scutil(out).as_deref(),
            Some("socks5://127.0.0.1:1080")
        );
    }

    #[test]
    fn windows_proxy_values_are_understood_in_both_shapes() {
        assert_eq!(
            parse_windows_server("127.0.0.1:7897").as_deref(),
            Some("http://127.0.0.1:7897")
        );
        assert_eq!(
            parse_windows_server("http=10.0.0.2:8080;https=10.0.0.2:8443").as_deref(),
            Some("http://10.0.0.2:8443")
        );
        assert_eq!(parse_windows_server("  "), None);
        // 只开了 SOCKS 的系统设置也认，并补上协议头。
        assert_eq!(
            parse_windows_server("socks=127.0.0.1:1080").as_deref(),
            Some("socks5://127.0.0.1:1080")
        );
    }

    #[test]
    fn describe_tells_the_user_what_actually_happens() {
        assert_eq!(Resolved::Direct.describe(), "直连");
        assert_eq!(
            Resolved::Custom("http://127.0.0.1:7897".into()).describe(),
            "http://127.0.0.1:7897"
        );
    }
}
