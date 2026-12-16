//! 从渠道的上游要一份模型清单（`GET {base_url}/…/models`），再对到目录元数据上。
//!
//! 新建渠道时最烦的一步是「把上游有哪些模型敲一遍」。中转站（new-api / one-api）、
//! OpenRouter、各家官方的 OpenAI 兼容端点都有这个只读接口，问一遍就能拿到。
//!
//! ## 拉取那一半在 carter
//!
//! URL 怎么拼（`.../v1` 结尾不重复补、`/v4`、`/v1beta/openai` 都算版本段）、三种协议
//! 各自的鉴权头、各家返回的几种形状（Gemini 的 `models/` 前缀、裸数组、字符串数组）
//! 全都在 `carter::provider::models_api` —— CLI 的向导与 `/model` 用的是同一份。
//! 这里只留 app 独有的一步：**把拉回来的名字对到 models.dev 的元数据上**。
//!
//! ## 代理
//!
//! 请求由本模块自己发（`proxy` 参数），而不是转给 carter 的 `models_api`：
//! carter 那份用的是 reqwest 的默认行为（跟随系统代理），既不能用渠道自己的
//! 代理，也没法对「直连」渠道关掉系统代理。URL 拼接、鉴权头、返回形状那几条
//! 规则与 `carter::provider::models_api` **逐条对齐** —— 改那边时这边要一起看。

use std::time::Duration;

use crate::catalog::MetaMatch;

/// 与 carter 的模型列表接口同一个超时。
const TIMEOUT: Duration = Duration::from_secs(20);

/// 拉取 + 对元数据。界面只要一次往返。
#[derive(Debug, serde::Serialize)]
pub struct UpstreamModels {
    /// 实际请求的 URL（`base_url` 留空用了协议默认地址时，这里是那个默认地址）。
    pub url: String,
    /// 从 `base_url` 认出来的 models.dev 服务商（认不出是 `None`）。
    /// 匹配元数据时当提示用：同样叫 `grok-4.5`，xAI 名下和转售商名下是两个价。
    pub provider_hint: Option<String>,
    pub models: Vec<MetaMatch>,
}

/// 拉一次上游模型清单，顺手把每条都对到 models.dev 的元数据上。
///
/// `base_url` 留空时用协议的默认地址（与真正发聊天请求时同一个来源）—— 否则
/// 「填了密钥、类型选 DeepSeek、地址留空」这种最省事的配置会在这里报「没填 Base URL」。
/// `api_key` 必须已经做过 `${ENV}` 展开，调用方负责（见 `src-tauri` 里那条命令）。
pub async fn fetch_matched(
    kind: &str,
    base_url: &str,
    api_key: &str,
    proxy: &crate::proxy::Resolved,
) -> Result<UpstreamModels, String> {
    let provider = carter::provider::models_api::probe_provider(kind, base_url, api_key);
    let client_cfg = provider.to_client_config().map_err(|e| e.to_string())?;
    let url = models_url(&client_cfg.base_url);
    if url.is_empty() {
        return Err("还没填 Base URL —— 不知道去哪里问模型列表".into());
    }
    let key = client_cfg.api_key.clone();
    let client = proxy.client(TIMEOUT)?;
    let mut req = client
        .get(&url)
        .header("user-agent", concat!("carter/", env!("CARGO_PKG_VERSION")));
    if provider.protocol().as_str() == llm_adapt_core::ProtocolId::ANTHROPIC {
        req = req
            .header("x-api-key", &key)
            .header("anthropic-version", "2023-06-01");
    } else if !key.is_empty() {
        req = req.bearer_auth(&key);
    }
    let resp = req.send().await.map_err(|e| describe(&url, &e, proxy))?;
    let status = resp.status();
    if !status.is_success() {
        let code = status.as_u16();
        let body = resp.text().await.unwrap_or_default();
        // 正文只取一小截：网关 502 时常回一整页 HTML，全塞进错误里反而看不清。
        let snippet: String = body.trim().chars().take(200).collect();
        return Err(if snippet.is_empty() {
            format!("{}（HTTP {code}）：{url}", status_hint(code))
        } else {
            format!("{}（HTTP {code}）：{url} —— {snippet}", status_hint(code))
        });
    }
    let body = resp.text().await.map_err(|e| describe(&url, &e, proxy))?;
    let models = parse_models(&body).map_err(|e| format!("{url}：{e}"))?;

    // 认服务商要用**真正请求的地址**：`base_url` 留空时上面那份配置里也没有它，
    // 而协议默认地址一样能认出是哪一家。
    let provider_hint = crate::catalog::detect_provider(&url);
    let names: Vec<String> = models.into_iter().map(|m| m.id).collect();
    let models = crate::catalog::match_metas(&names, provider_hint.as_deref());
    Ok(UpstreamModels {
        url,
        provider_hint,
        models,
    })
}

/// 列表接口的 URL。与 `carter::provider::models_api` 的 `models_url` 同一套规则：
///
/// `base_url` 末尾已经是版本段（`/v1`、`/v4`、`/v1beta/openai`）就直接接 `/models`；
/// 否则补 `/v1/models`。少补一次或多补一次都会得到 404，而 404 在日志里和
/// 「路径写错」长得一模一样。
fn models_url(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return String::new();
    }
    let last = base.rsplit('/').next().unwrap_or(base);
    let versioned = last.len() >= 2
        && last.starts_with('v')
        && last[1..].chars().next().is_some_and(|c| c.is_ascii_digit());
    if versioned || last == "openai" {
        format!("{base}/models")
    } else {
        format!("{base}/v1/models")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RemoteModel {
    id: String,
}

/// 解析各家端点实际返回的形状。与 carter 那份同一个判据：
/// `{"data":[…]}` / `{"models":[…]}` / 裸数组，条目可能是对象或字符串；
/// Gemini 的 `models/` 前缀要剥掉。一条都认不出时报错，而不是返回空表 ——
/// 空表会被上层渲染成「端点没有模型」，和「没看懂响应」是两件事。
fn parse_models(body: &str) -> Result<Vec<RemoteModel>, String> {
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("响应不是合法 JSON：{e}"))?;

    let mut out: Vec<RemoteModel> = Vec::new();
    let mut push = |raw: &str| {
        let id = raw.strip_prefix("models/").unwrap_or(raw).trim();
        if id.is_empty() || out.iter().any(|m| m.id == id) {
            return;
        }
        out.push(RemoteModel { id: id.to_string() });
    };

    let items = v
        .get("data")
        .and_then(|d| d.as_array())
        .or_else(|| v.get("models").and_then(|d| d.as_array()))
        .or_else(|| v.as_array());
    let Some(items) = items else {
        return Err("认不出上游返回的模型列表格式（既没有 data 也没有 models 数组）".into());
    };
    for item in items {
        match item {
            serde_json::Value::String(s) => push(s),
            serde_json::Value::Object(o) => {
                let id = o
                    .get("id")
                    .and_then(|s| s.as_str())
                    .or_else(|| o.get("name").and_then(|s| s.as_str()));
                if let Some(id) = id {
                    push(id);
                }
            }
            _ => {}
        }
    }
    if out.is_empty() {
        return Err("上游返回了模型列表，但里面没有任何模型名".into());
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

fn status_hint(code: u16) -> &'static str {
    match code {
        401 | 403 => "密钥不对，或这个渠道不接受拉列表",
        404 => "这个地址下没有 /models —— 检查 Base URL 是否多写/少写了版本段",
        429 => "被限流了，稍等再试",
        _ => "上游拒绝了这次请求",
    }
}

fn describe(url: &str, e: &reqwest::Error, proxy: &crate::proxy::Resolved) -> String {
    let via = proxy
        .url()
        .map(|p| format!("（走了代理 {p}）"))
        .unwrap_or_default();
    if e.is_timeout() {
        format!("GET {url} 超时{via}（检查 base_url 是否可达，或是否需要代理）")
    } else if e.is_connect() {
        format!("连不上上游{via}：{e}")
    } else {
        format!("GET {url}: {e}")
    }
}

#[cfg(test)]
mod tests {
    /// 认服务商要用实际请求的 URL —— 用户留空 `base_url` 时只有它知道打到了哪。
    /// 这条守的是 `fetch_matched` 里那个 `&fetched.url`。
    #[test]
    fn the_provider_is_detected_from_the_requested_url() {
        assert_eq!(
            crate::catalog::detect_provider("https://api.anthropic.com/v1/models"),
            Some("anthropic".to_string())
        );
        assert_eq!(
            crate::catalog::detect_provider("http://localhost:11434/v1/models"),
            None
        );
    }

    /// `probe_provider` 要接受「只有 kind 和密钥、地址留空」这种最省事的配置，
    /// 并让 carter 落回协议默认地址 —— 否则新建渠道第一步就报「没填 Base URL」。
    #[tokio::test]
    async fn an_empty_base_url_falls_back_to_the_protocol_default() {
        let p = carter::provider::models_api::probe_provider("deepseek", "", "");
        let base = p.to_client_config().map(|c| c.base_url).unwrap_or_default();
        assert!(
            base.contains("deepseek.com"),
            "应落回协议默认地址，实际是 `{base}`"
        );
    }
}
