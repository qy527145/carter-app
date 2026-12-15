//! Jev 决策模型：把一批新事件交给 `/v1/decisions`，拿回同一个决定。
//!
//! 工单判定有两个引擎（见 [`super::JudgeEngine`]）：
//!
//! * **大语言模型**：按「工单评估」场景的回落链挑一个模型，一次无工具的对话调用，
//!   回答里抠 JSON。
//! * **Jev 决策模型**：把同一段上下文交给 `POST {base}/v1/decisions`，由它直接回
//!   决定。适合「判定」已经被训成专用模型、比通用对话模型更省更稳的场景。
//!
//! ## 形状：它不写作文，只回答预设问题
//!
//! Jev 不是聊天模型。它不生成标题、任务说明或理由，只从给定的选项里选一个。所以
//! 请求体不是 `messages` / `response_format`，而是一组 `questions`：
//!
//! ```text
//! POST {base}/v1/decisions
//! Authorization: Bearer <key>        # 本地服务可省略
//! Content-Type: application/json
//!
//! {"model":"decision-model-preview",
//!  "input":"…规则、已有工单、新事件…",
//!  "questions":[
//!    {"type":"choice","name":"decision","instructions":"怎么处理？",
//!     "choices":[{"value":"accept","description":"开一张新工单"},
//!                {"value":"ignore","description":"忽略"}]},
//!    {"type":"choice","name":"rule","instructions":"命中哪条规则？",
//!     "choices":[{"value":"修 CI","description":"主干 CI 挂了就修"},
//!                {"value":"none","description":"都不匹配"}]}
//!  ]}
//!
//! → {"answers":[{"type":"choice","name":"decision","choice":"accept","confidence":0.82},
//!               {"type":"choice","name":"rule","choice":"修 CI","confidence":0.9}]}
//! ```
//!
//! `choice` 的 `choices` 必须是 `{value, description}` 对象数组 —— 传字符串数组会被
//! 网关的 schema 校验挡成 `Invalid request payload`。答案里 `choice` 回的是 `value`。
//!
//! 由选择题拼回一个 [`Raw`] 是这里的事：接单时标题取命中的规则名，任务说明由规则
//! 与事件拼成，理由写明「Jev 判成什么、置信度多少」。这不是偷懒 —— Jev 的能力边界
//! 就是不生成文字；硬让它写一段，只会拿回一个被截断或编造的回答。
//!
//! 两条引擎最终都输出**同一个** [`Raw`]，之后都走 [`super::eval::validate`]：决定
//! 能不能执行由应用校验，不因为换了引擎就放宽。

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::eval::{self, Raw};
use super::{Rule, Settings, State};
use crate::app_settings::AppSettings;

/// 判定一次最多等多久。判定卡住时运行时会把事件记成「判断失败」，下一轮再来。
const TIMEOUT: Duration = Duration::from_secs(60);

/// 错误正文截多长。网关有时会把整页 HTML 塞回来。
const SNIPPET: usize = 300;

/// 默认模型名。Jev 的预览版就叫这个；用户可以在设置里改。
pub const DEFAULT_MODEL: &str = "decision-model-preview";

/// 决定的取值。与 `eval::Raw.decision` 一致，也直接作为选项的 `value`。
const ACCEPT: &str = "accept";
const ATTACH: &str = "attach";
/// 同一条消息的重报：观察源换了文本 / 字段又报了一遍，不要再开单。
const DUPLICATE: &str = "duplicate";
const IGNORE: &str = "ignore";
/// 「不送进工单」「没有命中规则」的选项值。
const NONE: &str = "none";

/// 已有工单最多列几张给 Jev 选（与评估提示词的上限一致）。
const MAX_TICKET_CHOICES: usize = 20;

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

/// 一次判定需要的上下文：拼 `input`、生成选项、把答案拼回 [`Raw`]，都从这里取。
pub struct Context<'a> {
    pub settings: &'a Settings,
    pub state: &'a State,
    /// 来源 id：给候选排序用（同一观察源的工单更可能是这件事的后续）。
    pub source_id: &'a str,
    pub source_name: &'a str,
    pub events: &'a [String],
}

/// 一次判定。成功返回原样的决定，失败返回一句能照着改的话。
pub async fn call(cfg: &Config, ctx: &Context<'_>) -> Result<Raw, String> {
    let settings = AppSettings::load();
    let body = request_body(cfg, ctx);
    let (status, reply) = post(&settings, cfg, &body).await?;
    if !status.is_success() {
        return Err(format!(
            "{}（{}）",
            explain(status.as_u16(), &reply),
            cfg.endpoint()
        ));
    }
    parse_reply(&reply, ctx)
}

/// 一次「测试」的结果。失败也带回来，界面上要能显示**实际打到的地址**。
#[derive(Debug, Clone, Serialize)]
pub struct TestOutcome {
    pub endpoint: String,
    pub model: String,
    pub latency_ms: u64,
    /// 接口可用：HTTP 2xx，且响应里能解析出一个决定。
    pub ok: bool,
    /// 模型给的决定（`accept` / `attach` / `ignore`）。失败时为空。
    pub decision: String,
    /// 由答案拼出来的理由（Jev 本身不写理由）。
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

    // 一条毫无歧义的规则 + 一行事件：测试测的是地址 / 密钥 / 模型名，不是判定质量。
    let settings = smoke_settings();
    let state = State::default();
    let events = vec!["smoke-test: 判定链路自检".to_string()];
    let ctx = Context {
        settings: &settings,
        state: &state,
        source_id: "src_1",
        source_name: "连接测试",
        events: &events,
    };

    match post(&AppSettings::load(), &cfg, &request_body(&cfg, &ctx)).await {
        Ok((status, body)) => {
            out.latency_ms = started.elapsed().as_millis() as u64;
            if !status.is_success() {
                out.error = Some(explain(status.as_u16(), &body));
            } else {
                match parse_reply(&body, &ctx) {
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

fn smoke_settings() -> Settings {
    Settings {
        rules: vec![Rule {
            id: "smoke".into(),
            name: "连接自检".into(),
            instruction: "事件里出现 smoke-test 就接单。".into(),
            enabled: true,
        }],
        ..Default::default()
    }
}

/// 请求体：`input` 是被判的内容，`questions` 是要它回答的选择题。
fn request_body(cfg: &Config, ctx: &Context<'_>) -> Value {
    json!({
        "model": cfg.model,
        // 规则、已有工单与事件原文。Jev 的 input 是「事实」，问题在 questions 里。
        "input": eval::prompt(ctx.settings, ctx.state, ctx.source_id, ctx.source_name, ctx.events),
        "questions": questions(ctx),
    })
}

/// 把工单判定拆成 Jev 能回答的选择题。
///
/// 三题，最多三题：怎么处理 → 送进哪张工单 → 命中哪条规则。后两题只在候选存在时
/// 才问；`attach` 与 `accept` 的目标都必须能从选项里指出来，否则由 [`raw_from_answers`]
/// 降成忽略，而不是让应用去猜。
fn questions(ctx: &Context<'_>) -> Vec<Value> {
    let live = eval::live_tickets(ctx.state);
    let recent = eval::recent_tickets(ctx.state);
    let mut decisions = vec![
        json!({
            "value": ACCEPT,
            "description": "开一张新工单：事件是规则说的事，方向已定，值得替用户去做",
        }),
        json!({
            "value": IGNORE,
            "description": "忽略：不相关、拿不准，或不该由助理做",
        }),
    ];
    if !live.is_empty() {
        decisions.insert(
            1,
            json!({
                "value": ATTACH,
                "description": "送进已有工单：事件明确是某张在途工单的后续",
            }),
        );
    }
    if !recent.is_empty() {
        // 放在最前：这是最容易犯的错 —— 同一件事换个文本再报一遍，又开一张单。
        decisions.insert(
            0,
            json!({
                "value": DUPLICATE,
                "description": "重复：这批事件是「最近处理过的事件」里某一条的重报，不要再开单",
            }),
        );
    }

    let mut out = vec![json!({
        "type": "choice",
        "name": "decision",
        "instructions": "这批新事件应该怎么处理？先看「最近处理过的事件」：跟其中某一条是同一个人、\
                        同一句话、同一个时间点的重报，就选「重复」，不要再开单。不是重复的话，\
                        再确认三件事：事件针对的确实是规则说的那种对象；确实需要有人去做一件具体的事；\
                        要做的方向已经确定。拿不准就选「忽略」。一批事件最多开一张工单。",
        "choices": decisions,
    })];

    if !recent.is_empty() {
        let mut choices = vec![json!({
            "value": NONE,
            "description": "不是重复",
        })];
        choices.extend(recent.iter().take(MAX_TICKET_CHOICES).map(|t| {
            json!({
                "value": format!("#{}", t.number),
                "description": format!(
                    "{}（{}）开单事件：{}",
                    t.title,
                    t.status.label(),
                    t.events.first().map(String::as_str).unwrap_or("")
                ),
            })
        }));
        out.push(json!({
            "type": "choice",
            "name": "duplicate_of",
            "instructions": "这批事件是某张已有工单的重报吗？是就选那张工单（哪怕观察源这次吐的\
                            会话名、正文等字段缺了或变了）；不是就选「不是重复」。",
            "choices": choices,
        }));
    }

    if !live.is_empty() {
        let mut choices = vec![json!({
            "value": NONE,
            "description": "不送进已有工单",
        })];
        choices.extend(live.iter().take(MAX_TICKET_CHOICES).map(|t| {
            json!({
                "value": format!("#{}", t.number),
                "description": format!(
                    "{}（{}，来源：{}）",
                    t.title,
                    t.status.label(),
                    t.source_name
                ),
            })
        }));
        out.push(json!({
            "type": "choice",
            "name": "ticket",
            "instructions": "如果要把事件送进已有工单，是哪一张？只有同一 PR、同一问题、\
                            或那张工单的明确后续才选它；只是主题相近就选「不送进已有工单」。",
            "choices": choices,
        }));
    }

    let rules: Vec<&Rule> = ctx.settings.enabled_rules().collect();
    if !rules.is_empty() {
        let mut choices: Vec<Value> = rules
            .iter()
            .take(200)
            .map(|r| {
                json!({
                    "value": r.name.trim(),
                    "description": r.instruction.trim(),
                })
            })
            .collect();
        choices.push(json!({
            "value": NONE,
            "description": "都不匹配",
        }));
        out.push(json!({
            "type": "choice",
            "name": "rule",
            "instructions": "如果开新工单，命中哪一条接单规则？必须恰好一条规则覆盖它；\
                            都不匹配就选「都不匹配」。",
            "choices": choices,
        }));
    }

    out
}

/// 发一次请求，返回状态码与正文。
///
/// HTTP 错误状态**不算**这里的失败 —— 怎么解读是调用方的事（判定要转成一句
/// 给用户看的话，测试要把细节带回去）。
async fn post(
    settings: &AppSettings,
    cfg: &Config,
    body: &Value,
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

    let mut req = client.post(cfg.endpoint()).json(body);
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

/// 一条答案。Jev 只回类型化的结果，`choice` 是选中的 `value`。
#[derive(Debug, Default, Deserialize)]
struct Answer {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    choice: Option<Value>,
    #[serde(default)]
    confidence: Option<f64>,
}

impl Answer {
    /// 选中的值。文档说 `choice` 是 string / boolean；两种都认，数字也顺手收下。
    fn choice_text(&self) -> Option<String> {
        match self.choice.as_ref()? {
            Value::String(s) => {
                let t = s.trim();
                (!t.is_empty()).then(|| t.to_string())
            }
            Value::Bool(b) => Some(b.to_string()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    }
}

/// 把响应正文解析成一个决定。
///
/// 首选 `answers`（Jev 的真实形状）；也认顶层直接给决定、或把 JSON 放在文本字段里的
/// 兼容服务 —— 自建网关有时会包一层。
pub fn parse_reply(body: &str, ctx: &Context<'_>) -> Result<Raw, String> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Err("决策模型没有返回内容".into());
    }
    if looks_like_html(trimmed) {
        return Err(web_page_hint());
    }
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        if let Some(msg) = upstream_error(&v) {
            return Err(msg);
        }
        if let Some(answers) = answers_in(&v) {
            let mut raw = raw_from_answers(&answers, ctx);
            // 选择题路径：`reason` 是给审计看的，别让它变成工单的「起因」。
            raw.judged_by_jev = true;
            return Ok(raw);
        }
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

/// `answers` 可能是数组（文档形状），也可能是按问题名索引的对象（部分网关）。
fn answers_in(v: &Value) -> Option<Vec<Answer>> {
    match v.get("answers")? {
        Value::Array(items) => {
            let out: Vec<Answer> = items
                .iter()
                .filter_map(|x| serde_json::from_value(x.clone()).ok())
                .collect();
            (!out.is_empty()).then_some(out)
        }
        Value::Object(map) => {
            let mut out = Vec::new();
            for (name, val) in map {
                if let Ok(mut a) = serde_json::from_value::<Answer>(val.clone()) {
                    if a.name.is_none() {
                        a.name = Some(name.clone());
                    }
                    out.push(a);
                }
            }
            (!out.is_empty()).then_some(out)
        }
        _ => None,
    }
}

/// 把选择题的答案拼回一个决定。
///
/// 接单时标题取规则名、任务说明由规则与事件拼成、理由写明判成了什么与置信度 ——
/// 这些都是**确定的**信息，不需要 Jev 生成文字。指不出规则或工单时降成忽略，
/// 交给 `eval::validate` 之前就把说不通的答案拦掉。
fn raw_from_answers(answers: &[Answer], ctx: &Context<'_>) -> Raw {
    let pick = |name: &str| answers.iter().find(|a| a.name.as_deref() == Some(name));
    let choice = |name: &str| pick(name).and_then(Answer::choice_text);
    let conf = |name: &str| {
        pick(name)
            .and_then(|a| a.confidence)
            .map(|c| format!("，置信度 {:.0}%", (c * 100.0).clamp(0.0, 100.0)))
            .unwrap_or_default()
    };
    let decision = choice("decision").unwrap_or_default().to_ascii_lowercase();
    let events = ctx.events.join("\n");

    match decision.as_str() {
        ACCEPT => {
            let rule = choice("rule")
                .filter(|r| r != NONE)
                .and_then(|name| ctx.settings.find_rule(&name).cloned());
            let Some(rule) = rule else {
                return Raw {
                    decision: IGNORE.into(),
                    reason: Some(format!(
                        "Jev 判为接单，但没有命中一条启用的规则{}",
                        conf("decision")
                    )),
                    ..Default::default()
                };
            };
            // 标题取事件摘要，不取规则名：Jev 是选择题模型，给不出自由文本，但
            // 「这件事是什么」本来就写在事件里。用规则名当标题，同一条规则接的
            // 每张单都叫同一个名字。
            let title = events
                .lines()
                .next()
                .and_then(crate::assistant::headline_from_event)
                .unwrap_or_else(|| rule.name.clone());
            Raw {
                decision: ACCEPT.into(),
                rule: Some(rule.name.clone()),
                title: Some(title),
                task: Some(format!(
                    "按规则「{}」处理：{}\n\n要处理的事件：\n{events}",
                    rule.name, rule.instruction
                )),
                reason: Some(format!(
                    "Jev 判为接单，命中规则「{}」{}",
                    rule.name,
                    conf("decision")
                )),
                ticket: None,
                judged_by_jev: true,
            }
        }
        ATTACH => {
            let Some(ticket) = choice("ticket").filter(|t| t != NONE) else {
                return Raw {
                    decision: IGNORE.into(),
                    reason: Some(format!(
                        "Jev 判为送进已有工单，但没有指名哪一张{}",
                        conf("decision")
                    )),
                    ..Default::default()
                };
            };
            Raw {
                decision: ATTACH.into(),
                ticket: Some(ticket.clone()),
                task: Some(format!("跟这张工单相关的新事件：\n{events}")),
                reason: Some(format!("Jev 判为送进已有工单 {ticket}{}", conf("decision"))),
                ..Default::default()
            }
        }
        DUPLICATE => {
            let Some(ticket) = choice("duplicate_of").filter(|t| t != NONE) else {
                return Raw {
                    decision: IGNORE.into(),
                    reason: Some(format!(
                        "Jev 判为重复上报，但没有指名是哪一张工单{}",
                        conf("decision")
                    )),
                    ..Default::default()
                };
            };
            Raw {
                decision: DUPLICATE.into(),
                ticket: Some(ticket.clone()),
                reason: Some(format!(
                    "Jev 判为重复上报（{ticket}），不再开单{}",
                    conf("decision")
                )),
                ..Default::default()
            }
        }
        other => {
            let reason = if other.is_empty() {
                "Jev 没有给出决定（answers 里没有 decision）".to_string()
            } else {
                format!("Jev 判为忽略{}", conf("decision"))
            };
            Raw {
                decision: IGNORE.into(),
                reason: Some(reason),
                ..Default::default()
            }
        }
    }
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
    for key in [
        "output_text",
        "text",
        "content",
        "output",
        "message",
        "choices",
    ] {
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

/// 网关把上游的校验错误包在 `error.message` 里。直接读它，比让人在一整串
/// `routing_info` 里找那句话有用得多。
fn upstream_error(v: &Value) -> Option<String> {
    v.pointer("/error/message")
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// 把 HTTP 错误翻成一句能照着改的话。
fn explain(code: u16, body: &str) -> String {
    let message = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| upstream_error(&v))
        .unwrap_or_else(|| concise(body));
    let tail = if message.is_empty() {
        String::new()
    } else {
        format!("：{message}")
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

    fn settings() -> Settings {
        Settings {
            rules: vec![
                Rule {
                    id: "r1".into(),
                    name: "修 CI".into(),
                    instruction: "主干 CI 挂了就修".into(),
                    enabled: true,
                },
                Rule {
                    id: "r2".into(),
                    name: "停用的".into(),
                    instruction: "x".into(),
                    enabled: false,
                },
            ],
            ..Default::default()
        }
    }

    fn events() -> Vec<String> {
        vec!["CI failed on main".into()]
    }

    fn check(body: &str) -> Result<Raw, String> {
        let s = settings();
        let st = State::default();
        let ev = events();
        parse_reply(
            body,
            &Context {
                settings: &s,
                state: &st,
                source_id: "src_1",
                source_name: "CI",
                events: &ev,
            },
        )
    }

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
    fn questions_use_the_object_choice_shape() {
        // 网关的 schema 只收 `{value, description}`；传字符串数组会被挡成
        // `Invalid request payload`。这个测试把真实形状钉住。
        let s = settings();
        let st = State::default();
        let ev = events();
        let ctx = Context {
            settings: &s,
            state: &st,
            source_id: "src_1",
            source_name: "CI",
            events: &ev,
        };
        let body = request_body(&Config::new("http://x", "m", "").unwrap(), &ctx);

        assert!(body.get("response_format").is_none(), "Jev 没有这个参数");
        assert!(body["input"].as_str().unwrap().contains("修 CI"));
        let qs = body["questions"].as_array().unwrap();
        let decision = qs
            .iter()
            .find(|q| q["name"] == "decision")
            .expect("必须有 decision 题");
        assert_eq!(decision["type"], "choice");
        assert_eq!(decision["choices"][0]["value"], ACCEPT);
        assert!(
            decision["choices"][0].get("description").is_some(),
            "选项要带 description"
        );
        // 没有在途工单时不该问 ticket。
        assert!(!qs.iter().any(|q| q["name"] == "ticket"));
    }

    #[test]
    fn an_accept_answer_gets_a_derived_title_and_task() {
        let raw = check(
            r#"{"answers":[
                {"type":"choice","name":"decision","choice":"accept","confidence":0.82},
                {"type":"choice","name":"rule","choice":"修 CI","confidence":0.9}
            ]}"#,
        )
        .unwrap();
        assert_eq!(raw.decision, "accept");
        assert_eq!(raw.rule.as_deref(), Some("修 CI"));
        // 标题取事件摘要，不取规则名 —— 否则同一条规则接的每张单都叫同一个名字。
        assert_eq!(raw.title.as_deref(), Some("CI failed on main"));
        assert_ne!(raw.title.as_deref(), raw.rule.as_deref());
        assert!(raw.task.unwrap().contains("CI failed on main"));
        assert!(raw.reason.unwrap().contains("置信度"));
    }

    #[test]
    fn an_accept_without_a_rule_is_dropped_to_ignore() {
        let raw = check(
            r#"{"answers":[
                {"type":"choice","name":"decision","choice":"accept"},
                {"type":"choice","name":"rule","choice":"none"}
            ]}"#,
        )
        .unwrap();
        assert_eq!(raw.decision, "ignore");
        assert!(raw.reason.unwrap().contains("没有命中"));
    }

    #[test]
    fn an_attach_answer_keeps_the_ticket_key() {
        let mut st = State::default();
        let id = st.open_ticket(
            &crate::assistant::tests::source(),
            "修 CI",
            "修主干 CI",
            "x",
            events(),
        );
        let number = st.ticket(&id).unwrap().number;
        let s = settings();
        let ev = events();
        let ctx = Context {
            settings: &s,
            state: &st,
            source_id: "src_1",
            source_name: "CI",
            events: &ev,
        };
        let raw = parse_reply(
            &format!(
                r##"{{"answers":[
                    {{"type":"choice","name":"decision","choice":"attach"}},
                    {{"type":"choice","name":"ticket","choice":"#{number}"}}
                ]}}"##
            ),
            &ctx,
        )
        .unwrap();
        assert_eq!(raw.decision, "attach");
        assert_eq!(raw.ticket, Some(format!("#{number}")));
        assert!(raw.task.unwrap().contains("CI failed on main"));
    }

    /// 同一条消息的重报：Jev 选「重复」并指出那张单，才按重复处理。
    #[test]
    fn a_duplicate_answer_needs_the_ticket_it_repeats() {
        let mut st = State::default();
        let id = st.open_ticket(
            &crate::assistant::tests::source(),
            "修 CI",
            "修主干 CI",
            "x",
            events(),
        );
        let number = st.ticket(&id).unwrap().number;
        let s = settings();
        let ev = events();
        let ctx = Context {
            settings: &s,
            state: &st,
            source_id: "src_1",
            source_name: "CI",
            events: &ev,
        };
        let qs = questions(&ctx);
        let decision = qs.iter().find(|q| q["name"] == "decision").unwrap();
        assert!(
            decision["choices"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["value"] == DUPLICATE),
            "有最近处理过的工单时，「重复」要作为选项：{decision}"
        );

        let raw = parse_reply(
            &format!(
                r##"{{"answers":[
                    {{"type":"choice","name":"decision","choice":"duplicate"}},
                    {{"type":"choice","name":"duplicate_of","choice":"#{number}"}}
                ]}}"##
            ),
            &ctx,
        )
        .unwrap();
        assert_eq!(raw.decision, "duplicate");
        assert_eq!(raw.ticket, Some(format!("#{number}")));

        // 说不出是哪一张就不算重复，降成忽略。
        let vague = parse_reply(
            r#"{"answers":[{"type":"choice","name":"decision","choice":"duplicate"}]}"#,
            &ctx,
        )
        .unwrap();
        assert_eq!(vague.decision, "ignore");
    }

    #[test]
    fn an_object_keyed_answers_map_is_understood() {
        let raw = check(
            r#"{"answers":{"decision":{"type":"choice","choice":"ignore","confidence":0.7}}}"#,
        )
        .unwrap();
        assert_eq!(raw.decision, "ignore");
    }

    #[test]
    fn a_top_level_decision_is_read_directly() {
        let raw = check(
            r#"{"decision":"accept","rule":"修 CI","title":"修 CI","task":"修好","reason":"主干挂了"}"#,
        )
        .unwrap();
        assert_eq!(raw.decision, "accept");
        assert_eq!(raw.rule.as_deref(), Some("修 CI"));
    }

    #[test]
    fn a_wrapped_decision_is_found() {
        let raw = check(r#"{"result":{"decision":"ignore","reason":"不是规则说的事"}}"#).unwrap();
        assert_eq!(raw.decision, "ignore");
    }

    #[test]
    fn text_wrappers_are_understood() {
        // OpenAI Responses 风格。
        let raw = check(
            r##"{"output_text":"{\"decision\":\"attach\",\"ticket\":\"#3\",\"task\":\"跟进\"}"}"##,
        )
        .unwrap();
        assert_eq!(raw.decision, "attach");

        // 对话接口风格。
        let raw = check(
            r#"{"choices":[{"message":{"content":"{\"decision\":\"ignore\",\"reason\":\"不相关\"}"}}]}"#,
        )
        .unwrap();
        assert_eq!(raw.decision, "ignore");
    }

    #[test]
    fn plain_json_is_read_even_without_a_json_content_type() {
        let raw =
            check("说明在先 {\"decision\":\"ignore\",\"reason\":\"拿不准\"} 说明在后").unwrap();
        assert_eq!(raw.decision, "ignore");
    }

    #[test]
    fn a_web_page_is_an_address_error_not_a_decision() {
        let err = check("<!doctype html><html><body>SPA</body></html>").unwrap_err();
        assert!(err.contains("返回的是网页"));
    }

    #[test]
    fn an_upstream_error_message_is_surfaced() {
        let err = check(
            r#"{"is_bifrost_error":false,"status_code":400,
                "error":{"message":"questions are required for decision"}}"#,
        )
        .unwrap_err();
        assert_eq!(err, "questions are required for decision");
    }

    #[test]
    fn a_json_without_a_decision_says_so() {
        let err = check(r#"{"status":"ok"}"#).unwrap_err();
        assert!(err.contains("里面没有决定"));
    }

    #[test]
    fn old_assistant_settings_default_to_the_llm_engine() {
        // 升级前写下的 assistant.json 没有 `judge_engine`：读出来必须还是大语言模型，
        // 不能因为多了一个字段就把已有助理切去一个它没配过的接口。
        let s: crate::assistant::Settings = serde_json::from_str(r#"{"rules":[]}"#).unwrap();
        assert_eq!(s.judge_engine, crate::assistant::JudgeEngine::Llm);

        let s: crate::assistant::Settings =
            serde_json::from_str(r#"{"judge_engine":"jev"}"#).unwrap();
        assert_eq!(s.judge_engine, crate::assistant::JudgeEngine::Jev);
    }
}
