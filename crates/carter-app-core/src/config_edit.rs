//! 在界面上改 `~/.carter/config.toml`。
//!
//! ## 为什么不能「读进来 → 改 → 全量写回」
//!
//! `carter::config::Config` 是 **Deserialize-only**（没有 `save` / `to_toml`），
//! 而 `Config::load()` 会先对**整份原始文本**做 `${ENV_VAR}` 插值再解析。
//! 于是「反序列化 → 改字段 → 序列化回去」这条路会把用户写的
//!
//! ```toml
//! api_key = "${ANTHROPIC_API_KEY}"
//! ```
//!
//! 换成插值后的**明文密钥**写进磁盘。这不是理论风险 —— 用户第一次在界面上
//! 点保存就会发生，而且没有任何提示。
//!
//! ## 做法
//!
//! 用 `toml_edit` 在**原始文本**上做定点修改：只碰用户真正改过的那几个键，
//! 注释、缩进、空行、本应用还不认识的未来字段，以及 `${VAR}` 字面量全部原样留下。
//!
//! ## 写坏了的兜底
//!
//! 写完立刻用 `Config::load()` 读一遍；读不回来就把原内容还原回去再报错。
//! 一份「本来能用」的配置不能被界面换成「起不来」的配置。

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, value};

/// TOML 裸键允许的字符集。渠道名与模型名会变成 `[providers.<名>]` 这样的表键，
/// 含空格或点号的键必须加引号才能表示 —— 与其在界面里做引号转义，不如直接挡住。
/// carter 的模型引用 `provider/model` 本来也是按 `/` 切的，名字里有怪字符迟早出事。
fn valid_key(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn check_key(kind: &str, name: &str) -> Result<(), String> {
    if valid_key(name) {
        return Ok(());
    }
    Err(format!(
        "{kind}名字 `{name}` 只能用字母、数字、`-`、`_`（它会变成配置里的表键）"
    ))
}

pub fn config_path() -> std::path::PathBuf {
    carter::config::paths::config_path()
}

/// 读原始配置文档。文件不存在时给一份空文档 —— 用户第一次配渠道时
/// `~/.carter/config.toml` 可能根本还没被建出来。
pub fn load_doc() -> Result<DocumentMut, String> {
    let path = config_path();
    match std::fs::read_to_string(&path) {
        Ok(raw) => raw
            .parse::<DocumentMut>()
            .map_err(|e| format!("解析 {} 失败：{e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(DocumentMut::new()),
        Err(e) => Err(format!("读 {} 失败：{e}", path.display())),
    }
}

/// 写回并热重载。失败时把原内容还原。
pub fn write_and_reload(doc: &DocumentMut) -> Result<carter::config::Config, String> {
    let path = config_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("建目录失败：{e}"))?;
    }

    let previous = std::fs::read_to_string(&path).ok();
    std::fs::write(&path, doc.to_string()).map_err(|e| format!("写配置失败：{e}"))?;
    tighten(&path);

    match carter::config::Config::load() {
        Ok(cfg) => Ok(cfg),
        Err(e) => {
            // 还原。原来的文件不存在（第一次创建）就把这份半成品删掉，
            // 否则用户会拿到一个「看着像配置、其实解析不了」的文件。
            match previous {
                Some(text) => {
                    let _ = std::fs::write(&path, text);
                    tighten(&path);
                }
                None => {
                    let _ = std::fs::remove_file(&path);
                }
            }
            Err(format!("这份配置 carter 读不了，已还原上一版：{e}"))
        }
    }
}

/// `config.toml` 里有 API Key：只给当前用户读写。
///
/// `fs::write` 新建文件用的是 0644（受 umask 影响），同一台机器上的其他账户
/// 能直接读走密钥。配置文件本来就该是 0600 —— 这里每次写都收紧一次。
///
/// 只改权限、不改内容；失败也不报错（只读文件系统上照样得能改配置）。
#[cfg(unix)]
fn tighten(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn tighten(_: &std::path::Path) {}

/// 启动时把已有配置的权限收紧一次。
///
/// 老版本写出来的文件是 0644；它不会被 [`write_and_reload`] 碰到，除非用户正好
/// 又改了一次配置。启动时补一遍，不用等下一次保存。
pub fn secure_existing() {
    tighten(&config_path());
}

// ---------------------------------------------------------------------------
// 表操作小工具
//
// 三态约定（贯穿本模块）：`None` = 不动那个键，`Some("")` = 删掉它，
// `Some(v)` = 设成 v。api_key 靠这个约定实现「用户没碰就绝不改写」。
// ---------------------------------------------------------------------------

fn child_table<'a>(parent: &'a mut Table, key: &str) -> Result<&'a mut Table, String> {
    let item = parent.entry(key).or_insert(Item::Table(Table::new()));
    item.as_table_mut()
        .ok_or_else(|| format!("配置里的 `{key}` 不是一个表段，界面改不了它"))
}

fn set_opt_str(t: &mut Table, key: &str, v: &Option<String>) {
    match v {
        Some(s) if !s.trim().is_empty() => {
            t.insert(key, value(s.as_str()));
        }
        Some(_) => {
            t.remove(key);
        }
        None => {}
    }
}

fn set_str_array(t: &mut Table, key: &str, vs: &[String]) {
    if vs.is_empty() {
        // 空列表就删键，而不是留一个 `server_tools = []`。
        t.remove(key);
        return;
    }
    let mut arr = Array::new();
    for v in vs {
        arr.push(v.as_str());
    }
    t.insert(key, value(arr));
}

fn set_str_map(t: &mut Table, key: &str, pairs: &[(String, String)]) {
    if pairs.is_empty() {
        t.remove(key);
        return;
    }
    let mut it = InlineTable::new();
    for (k, v) in pairs {
        it.insert(k, v.as_str().into());
    }
    t.insert(key, value(it));
}

// ---------------------------------------------------------------------------
// 草稿（前端 → 后端）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelDraft {
    /// 模型块名，也是 `provider/model` 里的后半截。
    pub name: String,
    /// models.dev 的查找 id，形如 `anthropic/claude-sonnet-4-5`。
    #[serde(default)]
    pub meta: String,
    #[serde(default)]
    pub api_name: Option<String>,
    /// `none` / `low` / `medium` / `high` / `xhigh` / `max`。留空则不写这个键。
    /// （carter 的 `ReasoningEffort::Budget(n)` 这种带参数的形态表达不了。）
    #[serde(default)]
    pub default_reasoning: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProviderDraft {
    pub name: String,
    /// 协议。可以是规范名，也可以是 carter 认的别名（`deepseek` / `ollama` …）。
    pub kind: String,
    /// **`None` = 保持原样。** 界面不会把已存的 key 回传给后端 ——
    /// 于是「不碰密钥」这个意图在协议层就是明确的，不靠界面自觉。
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub server_tools: Vec<String>,
    #[serde(default)]
    pub server_tool_max_uses: Option<u32>,
    /// 整表对齐：不在这个列表里的模型会被删掉。
    #[serde(default)]
    pub models: Vec<ModelDraft>,
    /// 编辑时的原渠道名。与 `name` 不同就是改名：整段表挪到新名字下（密钥、注释、
    /// 界面不认识的字段跟着走），再把指向它的 `渠道/模型` 引用一起改掉。
    #[serde(default)]
    pub rename_from: Option<String>,
    /// 这个渠道自己的代理：`inherit`（默认）| `system` | `direct` | `custom`。
    #[serde(default)]
    pub proxy_mode: String,
    /// 指定代理的地址。非 `custom` 模式下也照样留着 —— 来回切模式不该丢掉填过的地址。
    #[serde(default)]
    pub proxy_url: String,
}

/// `old/xxx` → `new/xxx`；不是这个渠道的引用原样返回 `None`。
pub fn renamed_ref(reference: &str, old: &str, new: &str) -> Option<String> {
    let (p, m) = reference.split_once('/')?;
    (p == old).then(|| format!("{new}/{m}"))
}

/// 把 `[providers.<old>]` 整段挪成 `[providers.<new>]`，并改写 `[agent]` 里指向它的引用。
fn rename_provider(doc: &mut DocumentMut, old: &str, new: &str) -> Result<(), String> {
    let providers = child_table(doc.as_table_mut(), "providers")?;
    if providers.contains_key(new) {
        return Err(format!("已有渠道 `{new}`，换一个名字"));
    }
    let item = providers
        .remove(old)
        .ok_or_else(|| format!("找不到渠道 `{old}`"))?;
    // 表段自带在文档里的位置，原样插回去，文件里它还在原来那个地方。
    providers.insert(new, item);

    if let Some(agent) = doc.get_mut("agent").and_then(|i| i.as_table_mut()) {
        for key in ["model", "fast_model"] {
            let next = agent
                .get(key)
                .and_then(|v| v.as_str())
                .and_then(|r| renamed_ref(r, old, new));
            if let Some(next) = next {
                agent.insert(key, value(next));
            }
        }
    }
    Ok(())
}

pub fn save_provider(doc: &mut DocumentMut, d: &ProviderDraft) -> Result<(), String> {
    check_key("渠道", &d.name)?;
    if d.kind.trim().is_empty() {
        return Err("协议不能为空".into());
    }
    if let Some(old) = d.rename_from.as_deref().filter(|o| *o != d.name) {
        rename_provider(doc, old, &d.name)?;
    }

    let providers = child_table(doc.as_table_mut(), "providers")?;
    let p = child_table(providers, &d.name)?;

    p.insert("kind", value(d.kind.trim()));
    set_opt_str(p, "api_key", &d.api_key);
    set_opt_str(p, "base_url", &d.base_url);
    set_str_array(p, "server_tools", &d.server_tools);
    // 代理：`inherit` = 不写这两个键（跟随应用默认）。地址即使当前模式用不上
    // 也留着，用户来回切换时不用重新填。
    let mode = crate::proxy::Mode::parse(&d.proxy_mode);
    if mode == crate::proxy::Mode::Inherit {
        p.remove("proxy_mode");
        p.remove("proxy_url");
    } else {
        p.insert("proxy_mode", value(mode.as_str()));
        let url = d.proxy_url.trim();
        if url.is_empty() {
            p.remove("proxy_url");
        } else {
            p.insert("proxy_url", value(url));
        }
    }
    match d.server_tool_max_uses {
        Some(n) => {
            p.insert("server_tool_max_uses", value(i64::from(n)));
        }
        None => {
            p.remove("server_tool_max_uses");
        }
    }

    // 模型整表对齐。先算出要删的，再写入 —— `models` 的借用不能跨过写入。
    let stale: Vec<String> = match p.get("models") {
        // 渠道是刚建出来的：还没有 models 键，没有要删的。
        None => Vec::new(),
        Some(item) => {
            let models = item
                .as_table()
                .ok_or_else(|| "配置里的 models 不是一个表段".to_string())?;
            let wanted: std::collections::HashSet<&str> =
                d.models.iter().map(|m| m.name.as_str()).collect();
            models
                .iter()
                .map(|(k, _)| k.to_string())
                .filter(|k| !wanted.contains(k.as_str()))
                .collect()
        }
    };
    let models = child_table(p, "models")?;
    for k in &stale {
        models.remove(k);
    }
    for m in &d.models {
        check_key("模型", &m.name)?;
        if m.meta.trim().is_empty() {
            return Err(format!(
                "模型 `{}` 的 meta 不能为空（形如 anthropic/claude-sonnet-4-5）",
                m.name
            ));
        }
        let mt = child_table(models, &m.name)?;
        mt.insert("meta", value(m.meta.trim()));
        set_opt_str(mt, "api_name", &m.api_name);
        set_opt_str(mt, "default_reasoning", &m.default_reasoning);
    }
    // 默认模型还指不到任何模型（首次启动只有空的起步渠道）：指向这次保存的第一个，
    // 用户配好模型就能直接开聊，不用再去模型页点一次「设为默认」。
    if let Some(first) = d.models.first()
        && !default_model_exists(doc)
    {
        set_default_model(doc, &format!("{}/{}", d.name, first.name))?;
    }
    Ok(())
}

pub fn remove_provider(doc: &mut DocumentMut, name: &str) -> Result<(), String> {
    let Some(providers) = doc
        .as_table_mut()
        .get_mut("providers")
        .and_then(|i| i.as_table_mut())
    else {
        return Err("配置里没有 [providers] 段".into());
    };
    if providers.remove(name).is_none() {
        return Err(format!("找不到渠道 `{name}`"));
    }
    Ok(())
}

/// 默认模型（`agent.model`，形如 `渠道名/模型名`）。
pub fn set_default_model(doc: &mut DocumentMut, model_ref: &str) -> Result<(), String> {
    if !model_ref.contains('/') {
        return Err(format!("模型引用 `{model_ref}` 应为 `渠道/模型` 形式"));
    }
    child_table(doc.as_table_mut(), "agent")?.insert("model", value(model_ref));
    Ok(())
}

/// 副模型（`agent.fast_model`）：辅助场景（标题、记忆、助理等）默认指向的那个，见 `scene_models`。
///
/// `None` = 删掉这个键，回落主模型。**删键而不是写空串**：配置里留一句
/// `fast_model = ""` 会让读的人以为配了个空模型，而 carter 那边它是 `Option<String>`，
/// 空串是个"配了但没法解析"的坏值。
pub fn set_fast_model(doc: &mut DocumentMut, model_ref: Option<&str>) -> Result<(), String> {
    let agent = child_table(doc.as_table_mut(), "agent")?;
    match model_ref {
        Some(r) => {
            if !r.contains('/') {
                return Err(format!("模型引用 `{r}` 应为 `渠道/模型` 形式"));
            }
            agent.insert("fast_model", value(r));
        }
        None => {
            // 没有这个键时 remove 返回 false，那不是错误。
            agent.remove("fast_model");
        }
    }
    Ok(())
}

/// 自动压缩（`agent.compact_enabled` / `agent.compact_threshold_ratio`）。
///
/// 比例收在 0.3–0.95：再低几乎每轮都在压，再高压完也装不下下一轮的输出。
pub fn set_compaction(doc: &mut DocumentMut, enabled: bool, ratio: f64) -> Result<(), String> {
    if !(0.3..=0.95).contains(&ratio) {
        return Err(format!("压缩阈值 {ratio} 应在 0.3 到 0.95 之间"));
    }
    let agent = child_table(doc.as_table_mut(), "agent")?;
    agent.insert("compact_enabled", value(enabled));
    // 两位小数足够，也免得 0.7 写成 0.7000000000000001。
    agent.insert(
        "compact_threshold_ratio",
        value((ratio * 100.0).round() / 100.0),
    );
    Ok(())
}

/// 单次推理的最大输出 tokens（`agent.max_output_tokens`）。
///
/// 它同时是推理模型「思考 + 正文」的共用额度，所以下限给 1024 —— 再小
/// 思考就能把整份额度吃光，正文一个字不剩（标题生成那边踩过这个坑）。
/// 上限 1_000_000：再大只会把「思考吃光 / 被网关截断」这类失败拖得更久。
pub fn set_max_output_tokens(doc: &mut DocumentMut, tokens: u32) -> Result<(), String> {
    if !(1024..=1_000_000).contains(&tokens) {
        return Err(format!(
            "单次输出上限 {tokens} 应在 1024 到 1000000 tokens 之间"
        ));
    }
    child_table(doc.as_table_mut(), "agent")?.insert("max_output_tokens", value(tokens as i64));
    Ok(())
}

/// 前台 bash 命令的超时（`agent.bash_timeout_secs`）与超时后的处理（`agent.bash_on_timeout`）。
/// 写进 `config.toml` 而不是应用设置：carter CLI 也认这两项，两边行为一致。
pub fn set_bash_timeout(
    doc: &mut DocumentMut,
    secs: u64,
    on_timeout: carter::config::OnTimeout,
) -> Result<(), String> {
    if !(5..=3600).contains(&secs) {
        return Err(format!("超时 {secs}s 应在 5 到 3600 秒之间"));
    }
    let agent = child_table(doc.as_table_mut(), "agent")?;
    agent.insert("bash_timeout_secs", value(secs as i64));
    agent.insert("bash_on_timeout", value(on_timeout.as_str()));
    Ok(())
}

pub fn set_bash_timeout_reload(
    shell: &crate::shell::AppShell,
    secs: u64,
    on_timeout: carter::config::OnTimeout,
) -> Result<(), String> {
    let mut doc = load_doc()?;
    set_bash_timeout(&mut doc, secs, on_timeout)?;
    apply(shell, &doc)
}

pub fn set_skills_enabled(doc: &mut DocumentMut, enabled: bool) -> Result<(), String> {
    child_table(doc.as_table_mut(), "skills")?.insert("enabled", value(enabled));
    Ok(())
}

// ---------------------------------------------------------------------------
// MCP
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpDraft {
    pub name: String,
    pub enabled: bool,
    /// `stdio` | `http`。carter 的 `McpServerConfig` 没有 `Default`，
    /// 这个字段是必填的 —— 界面要挡住空值。
    pub transport: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: Vec<(String, String)>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
}

pub fn save_mcp_server(doc: &mut DocumentMut, d: &McpDraft) -> Result<(), String> {
    check_key("MCP server", &d.name)?;
    let is_stdio = match d.transport.as_str() {
        "stdio" => true,
        "http" => false,
        other => return Err(format!("未知的 transport `{other}`（只支持 stdio / http）")),
    };
    if is_stdio && d.command.as_deref().unwrap_or("").trim().is_empty() {
        return Err("stdio 必须填 command".into());
    }
    if !is_stdio && d.url.as_deref().unwrap_or("").trim().is_empty() {
        return Err("http 必须填 url".into());
    }

    let mcp = child_table(doc.as_table_mut(), "mcp")?;
    let servers = child_table(mcp, "servers")?;
    let s = child_table(servers, &d.name)?;

    s.insert("enabled", value(d.enabled));
    s.insert("transport", value(d.transport.as_str()));

    // 只写当前 transport 用得上的字段，另一个的键直接删掉。
    // 留着一个用不上的 url 会让人以为它生效 —— 表单里看到的就该是文件里的。
    if is_stdio {
        set_opt_str(s, "command", &d.command);
        set_str_array(s, "args", &d.args);
        set_str_map(s, "env", &d.env);
        s.remove("url");
        s.remove("headers");
    } else {
        set_opt_str(s, "url", &d.url);
        set_str_map(s, "headers", &d.headers);
        s.remove("command");
        s.remove("args");
        s.remove("env");
    }
    Ok(())
}

pub fn remove_mcp_server(doc: &mut DocumentMut, name: &str) -> Result<(), String> {
    let Some(servers) = doc
        .as_table_mut()
        .get_mut("mcp")
        .and_then(|i| i.as_table_mut())
        .and_then(|m| m.get_mut("servers"))
        .and_then(|i| i.as_table_mut())
    else {
        return Err("配置里没有 [mcp.servers] 段".into());
    };
    if servers.remove(name).is_none() {
        return Err(format!("找不到 MCP server `{name}`"));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 写回 + 热重载
//
// 外壳层只调这几个函数，不碰 `DocumentMut` —— 它不该认识 TOML 编辑这套东西。
// ---------------------------------------------------------------------------

/// 写盘 → 换掉内存里的配置 → 广播 → 顺手补模型目录。
///
/// **调用方的命令必须是 `async fn`**：补目录那一步要 `tokio::spawn`，而同步的
/// `#[tauri::command]` 跑在主线程上、没有 reactor —— 从那里调会 panic，release
/// 又是 `panic = "abort"`，用户看到的就是「改完模型应用闪退」。真漏了也不会
/// 崩（见 `models_sync::spawn_for_models_sync` 的兜底），但那次补全就悄悄没跑。
fn apply(shell: &crate::shell::AppShell, doc: &DocumentMut) -> Result<(), String> {
    let before = model_refs(shell);
    let config = write_and_reload(doc)?;
    let changed = before != model_refs_of(&config);
    shell.config.store(std::sync::Arc::new(config));
    crate::models_sync::spawn_for_models_sync(shell);
    shell.emit(crate::protocol::AppEvent::ConfigChanged);
    if changed {
        follow_scene_models(shell);
    }
    Ok(())
}

/// 主模型 / 副模型的引用。只有这两个真的变了才去动常驻会话 —— 改超时、改 MCP
/// 之类的配置不该把助理对话手动选的模型重置回场景模型。
fn model_refs(shell: &crate::shell::AppShell) -> (String, Option<String>) {
    let config = shell.config.load_full();
    model_refs_of(&config)
}

fn model_refs_of(config: &carter::config::Config) -> (String, Option<String>) {
    (
        config.agent.model.clone(),
        config
            .agent
            .fast_model
            .clone()
            .filter(|r| !r.trim().is_empty()),
    )
}

/// 主模型 / 副模型变了之后，让常驻的助理会话（助理对话、值守、选题）跟着换。
///
/// 这些会话的模型在开会话时解析好、记在句柄上，配置热重载碰不到 —— 不同步的话，
/// 用户改了副模型，值守会一直拿旧模型调接口（见 `scene_models::switch_assistant_chat`）。
/// 顺带解除值守的失败退避：换模型通常就是为了让它恢复。
fn follow_scene_models(shell: &crate::shell::AppShell) {
    let app = crate::app_settings::AppSettings::load();
    crate::scene_models::switch_assistant_chat(shell, &app);
}

/// 写回一份调用方改过的文档（`carter_settings` 工具的 `config_set` 走这里）。
///
/// 与界面上那几个 `*_reload` 是**同一条路**：`write_and_reload` 会先校验、
/// 失败时把原内容还原。定向写一个键不会碰别处的注释与 `${ENV}` 字面量 ——
/// 前提是调用方走 [`set_raw_value`]，而不是自己拼新文本。
pub fn apply_doc(shell: &crate::shell::AppShell, doc: &DocumentMut) -> Result<(), String> {
    apply(shell, doc)
}

/// 磁盘上的 `config.toml` 被外部（模型用 `edit_file`、用户用编辑器）改过之后重读。
///
/// 只重读、不写：文件里已经是什么就是什么，读不回来（语法错）就报错并**保持**
/// 内存里原来那份 —— 一份能用的配置不能被一次手滑换掉。这种情况下文件本身仍是
/// 坏的，界面上会立刻显示错误，用户/模型照着改回来再调一次。
pub fn reload_config(shell: &crate::shell::AppShell) -> Result<(), String> {
    let before = model_refs(shell);
    let config = carter::config::Config::load().map_err(|e| format!("配置读不回来：{e}"))?;
    let changed = before != model_refs_of(&config);
    shell.config.store(std::sync::Arc::new(config));
    crate::models_sync::spawn_for_models_sync(shell);
    shell.emit(crate::protocol::AppEvent::ConfigChanged);
    if changed {
        follow_scene_models(shell);
    }
    Ok(())
}

/// 按点分路径改一个键：`agent.model`、`providers.ws.base_url`、
/// `mcp.servers.fs.enabled`……
///
/// 这是给模型用的**定点**写法：只碰这一个键，注释、缩进、`${ENV}` 字面量、
/// 本应用还不认识的未来字段全部原样留下。整份重写会把 `api_key = "${KEY}"`
/// 变成 `load()` 插值后的明文密钥（见模块头的说明），那条路不能走。
///
/// `json` 为 `null` = 删掉这个键（回落到默认值）。中间的表不存在时会建出来。
pub fn set_raw_value(
    doc: &mut DocumentMut,
    dotted: &str,
    json: serde_json::Value,
) -> Result<(), String> {
    let segs: Vec<&str> = dotted.split('.').filter(|s| !s.trim().is_empty()).collect();
    if segs.is_empty() {
        return Err("路径不能为空，例如 `agent.model`".into());
    }
    set_path_value(doc.as_table_mut(), &segs, json)
}

fn set_path_value(table: &mut Table, segs: &[&str], json: serde_json::Value) -> Result<(), String> {
    let seg = segs[0].trim();
    if segs.len() == 1 {
        return match json {
            // 删键而不是写空串：`key = ""` 在 carter 那边往往是个坏值，而
            // `Option` 字段的「没配」就是键不存在。
            serde_json::Value::Null => {
                table.remove(seg);
                Ok(())
            }
            v => {
                let mut next = json_to_toml(v)?;
                // 换值时把原来那一项的前后缀（`=` 两侧的空格、行尾注释）搬过来。
                // 直接 insert 会用默认装饰，`model = "x"   # 默认模型` 的注释就没了。
                if let Some(old) = table.get(seg).and_then(Item::as_value) {
                    *next.decor_mut() = old.decor().clone();
                }
                table.insert(seg, Item::Value(next));
                Ok(())
            }
        };
    }
    let item = table.entry(seg).or_insert(Item::Table(Table::new()));
    // `[hooks]` 那种数组表（`[[hooks]]`）与内联表都不往里走：结构不一样，
    // 硬写只会写出读不回来的东西。让调用方整段改或直接编辑文件。
    let Some(next) = item.as_table_mut() else {
        return Err(format!(
            "`{seg}` 不是一个表段（可能是数组或普通值），不能按路径往里写"
        ));
    };
    set_path_value(next, &segs[1..], json)
}

/// JSON → TOML 值。对象写成内联表（`env = { TOKEN = "x" }`），数组逐项转换。
fn json_to_toml(v: serde_json::Value) -> Result<toml_edit::Value, String> {
    Ok(match v {
        serde_json::Value::Null => return Err("null 只能用来删键".into()),
        serde_json::Value::Bool(b) => b.into(),
        serde_json::Value::String(s) => s.into(),
        serde_json::Value::Number(n) => match (n.as_i64(), n.as_f64()) {
            (Some(i), _) => i.into(),
            (None, Some(f)) => f.into(),
            _ => return Err(format!("数字 {n} 超出范围")),
        },
        serde_json::Value::Array(items) => {
            let mut arr = Array::new();
            for item in items {
                arr.push(json_to_toml(item)?);
            }
            toml_edit::Value::Array(arr)
        }
        serde_json::Value::Object(map) => {
            let mut inline = InlineTable::new();
            for (k, item) in map {
                if item.is_null() {
                    continue;
                }
                inline.insert(&k, json_to_toml(item)?);
            }
            toml_edit::Value::InlineTable(inline)
        }
    })
}

/// 保存一个渠道并热重载。返回写回后的原始详情。
pub fn save_provider_reload(
    shell: &crate::shell::AppShell,
    d: &ProviderDraft,
) -> Result<ProviderDetail, String> {
    // meta 写错要在保存时就说，而不是等到开会话才报「缓存中找不到」。
    crate::catalog::check_metas(d.models.iter().map(|m| m.meta.as_str()))?;
    let mut doc = load_doc()?;
    save_provider(&mut doc, d)?;
    apply(shell, &doc)?;
    // 配置已经写成功了，下面这些跟着改名的引用失败只记一笔，不回滚。
    if let Some(old) = d.rename_from.as_deref().filter(|o| *o != d.name) {
        follow_rename(shell, old, &d.name);
    }
    provider_detail(&d.name)
}

/// 渠道改名之后，配置文件之外存着 `渠道/模型` 引用的地方一起改。
///
/// `[agent]` 里的主模型、副模型在 [`rename_provider`] 里已经随文档改过；这里是另外
/// 几份各自落盘的，不跟着改的话改完名字它们就指向一个不存在的渠道：
///
/// * 开着的会话 —— 对话中途改名，标签不更新、`/btw` 打不开（见 `session::follow_provider_rename`）；
/// * 定时任务 —— 到点开不出会话；
/// * 场景模型（`settings.json`）与助理的工单执行 / 评估模型 —— 回落链会悄悄跳过它们，
///   用户在设置页选好的模型就这么不生效了，也没有任何提示。
fn follow_rename(shell: &crate::shell::AppShell, old: &str, new: &str) {
    crate::session::follow_provider_rename(shell, old, new);

    for mut s in shell.schedules.list() {
        if let Some(next) = s.model.as_deref().and_then(|r| renamed_ref(r, old, new)) {
            s.model = Some(next);
            if let Err(e) = shell.schedules.upsert(s) {
                tracing::warn!("渠道改名后更新定时任务失败：{e}");
            }
        }
    }

    let mut app = crate::app_settings::AppSettings::load();
    if rename_refs(app.scene_models.values_mut(), old, new) {
        match app.save() {
            // 界面上的设置是整份覆盖写回的：不让它重拉，下一次改主题就把这里改好的绑定盖回去。
            Ok(()) => shell.emit(crate::protocol::AppEvent::SettingsChanged),
            Err(e) => tracing::warn!("渠道改名后更新场景模型失败：{e}"),
        }
    }

    let touched = shell.assistant.read(|s| {
        [&s.settings.work_model, &s.settings.eval_model]
            .into_iter()
            .flatten()
            .any(|r| renamed_ref(r, old, new).is_some())
    });
    if touched {
        let saved = shell.assistant.with(|s| {
            let settings = &mut s.settings;
            rename_refs(
                [&mut settings.work_model, &mut settings.eval_model]
                    .into_iter()
                    .flatten(),
                old,
                new,
            );
        });
        match saved {
            Ok(()) => shell.emit(crate::protocol::AppEvent::AssistantChanged),
            Err(e) => tracing::warn!("渠道改名后更新助理模型失败：{e}"),
        }
    }
}

/// 就地把一组引用里属于 `old` 渠道的改成 `new`。返回有没有改到。
fn rename_refs<'a>(refs: impl IntoIterator<Item = &'a mut String>, old: &str, new: &str) -> bool {
    let mut changed = false;
    for r in refs {
        if let Some(next) = renamed_ref(r, old, new) {
            *r = next;
            changed = true;
        }
    }
    changed
}

pub fn remove_provider_reload(shell: &crate::shell::AppShell, name: &str) -> Result<(), String> {
    let mut doc = load_doc()?;
    remove_provider(&mut doc, name)?;
    apply(shell, &doc)
}

pub fn set_default_model_reload(
    shell: &crate::shell::AppShell,
    model_ref: &str,
) -> Result<(), String> {
    let mut doc = load_doc()?;
    set_default_model(&mut doc, model_ref)?;
    apply(shell, &doc)
}

pub fn set_fast_model_reload(
    shell: &crate::shell::AppShell,
    model_ref: Option<&str>,
) -> Result<(), String> {
    let mut doc = load_doc()?;
    set_fast_model(&mut doc, model_ref)?;
    apply(shell, &doc)
}

pub fn set_max_output_tokens_reload(
    shell: &crate::shell::AppShell,
    tokens: u32,
) -> Result<(), String> {
    let mut doc = load_doc()?;
    set_max_output_tokens(&mut doc, tokens)?;
    apply(shell, &doc)
}

pub fn set_compaction_reload(
    shell: &crate::shell::AppShell,
    enabled: bool,
    ratio: f64,
) -> Result<(), String> {
    let mut doc = load_doc()?;
    set_compaction(&mut doc, enabled, ratio)?;
    apply(shell, &doc)
}

pub fn set_skills_enabled_reload(
    shell: &crate::shell::AppShell,
    enabled: bool,
) -> Result<(), String> {
    let mut doc = load_doc()?;
    set_skills_enabled(&mut doc, enabled)?;
    apply(shell, &doc)
}

pub fn save_mcp_server_reload(shell: &crate::shell::AppShell, d: &McpDraft) -> Result<(), String> {
    let mut doc = load_doc()?;
    save_mcp_server(&mut doc, d)?;
    apply(shell, &doc)
}

pub fn remove_mcp_server_reload(shell: &crate::shell::AppShell, name: &str) -> Result<(), String> {
    let mut doc = load_doc()?;
    remove_mcp_server(&mut doc, name)?;
    apply(shell, &doc)
}

// ---------------------------------------------------------------------------
// 首次启动：一个渠道都没有时，给一份起得来的配置
// ---------------------------------------------------------------------------

/// 起步渠道的名字。
const STARTER_PROVIDER: &str = "default";

/// 配置里一个渠道都没有时，建一个**空的**起步渠道。返回这次是不是建了。
///
/// 没有 `config.toml` 时 carter 退回内置默认 `agent.model = "sonnet"` —— 不带渠道名，
/// 怎么都解析不了，用户第一眼看到的就是「格式应为 provider/model」的报错，却不知道
/// 该去哪里配。起步渠道给设置页一个现成的位置：点开它填地址、密钥、模型就能用。
///
/// 只写协议，不写地址、密钥、模型，也不设默认模型 —— 这些都不该替用户猜。缺什么由
/// [`setup_hint`] 说出来，界面据此提示去设置里配；第一次保存带模型的渠道时，默认
/// 模型自动指过去（见 [`save_provider`]）。
///
/// 已经有渠道就一个字都不动 —— 哪怕默认模型写错了，那也是用户自己的配置。
pub fn ensure_starter() -> Result<bool, String> {
    let mut doc = load_doc()?;
    let has_providers = doc
        .get("providers")
        .and_then(|i| i.as_table_like())
        .is_some_and(|t| !t.is_empty());
    if has_providers {
        return Ok(false);
    }
    save_provider(
        &mut doc,
        &ProviderDraft {
            name: STARTER_PROVIDER.into(),
            kind: "openai_chat".into(),
            ..Default::default()
        },
    )?;
    write_and_reload(&doc)?;
    tracing::info!("配置里没有任何渠道，已建好空的起步渠道");
    Ok(true)
}

/// 默认模型（`agent.model`）指得到文档里的一个渠道。判据与 [`model_configured`] 一致。
fn default_model_exists(doc: &DocumentMut) -> bool {
    let Some(reference) = doc
        .get("agent")
        .and_then(|a| a.get("model"))
        .and_then(|v| v.as_str())
    else {
        return false;
    };
    let Some((p, _)) = reference.split_once('/') else {
        return false;
    };
    doc.get("providers").and_then(|t| t.get(p)).is_some()
}

/// 模型引用指得到一个配置里的渠道。
///
/// 指不到的时候开会话必然失败，而 carter 给的报错（「格式应为 provider/model」）
/// 对没配过模型的人毫无帮助 —— 调用方据此换成「去设置里配」，或者干脆不开。
///
/// 只看渠道、不看 `[providers.X.models.Y]`：目录里没有的本地模型不写模型段也能开
/// （见 `catalog::resolve_provider`），这里不能比它更严。
pub fn model_configured(config: &carter::config::Config, reference: &str) -> bool {
    reference
        .split_once('/')
        .is_some_and(|(p, _)| config.providers.contains_key(p))
}

/// 默认模型现在能不能拿来对话；不能的话一句话说清缺什么。界面据此挂「去设置」的提示条。
///
/// 只查不联网就知道的：默认模型指不指得到渠道、密钥填没填。密钥对不对，发出去才知道。
pub fn setup_hint(config: &carter::config::Config) -> Option<String> {
    let reference = config.agent.model.as_str();
    let Some((provider, _)) = reference.split_once('/') else {
        // 首次启动只有空的起步渠道时，`agent.model` 还是 carter 的内置默认 `sonnet`。
        return Some(if config.providers.values().all(|p| p.models.is_empty()) {
            "还没有配置任何模型".into()
        } else {
            "还没有设置默认模型".into()
        });
    };
    let Some(p) = config.providers.get(provider) else {
        return Some(format!(
            "默认模型 `{reference}` 所在的渠道 `{provider}` 不存在"
        ));
    };
    let key = p.api_key.as_deref().unwrap_or_default().trim();
    // 插值找不到环境变量时原样留下 `${VAR}` —— 那等于没填。
    let missing = key.is_empty() || key.starts_with("${");
    if missing && !is_local(p) {
        return Some(format!("渠道 `{provider}` 还没有填 API Key"));
    }
    None
}

/// 本地端点（Ollama 之类）不用密钥。
fn is_local(p: &carter::config::ProviderConfig) -> bool {
    let base = p.to_client_config().map(|c| c.base_url).unwrap_or_default();
    ["://localhost", "://127.0.0.1", "://[::1]"]
        .iter()
        .any(|h| base.contains(h))
}

// ---------------------------------------------------------------------------
// 读原始值（给编辑弹窗用）
//
// 刻意读**原始文本**而不是 `Config`：`Config::load()` 已经把 `${ENV}` 插值掉了，
// 拿它回填表单会让界面显示真实密钥，而且一保存就把 `${VAR}` 覆盖成明文。
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct RawFile {
    #[serde(default)]
    providers: HashMap<String, RawProvider>,
}

#[derive(Debug, Deserialize)]
struct RawProvider {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    api_key: Option<String>,
    #[serde(default)]
    base_url: Option<String>,
    #[serde(default)]
    server_tools: Vec<String>,
    #[serde(default)]
    server_tool_max_uses: Option<u32>,
    #[serde(default)]
    models: BTreeMap<String, RawModel>,
    /// 这个渠道自己的代理。carter 不认识这两个键（它的 `ProviderConfig` 会忽略
    /// 多余字段），但它们是**渠道配置的一部分**：改名时整段跟着搬、删渠道一起没，
    /// 不需要应用设置里再维护一份名字 → 代理的名单。
    #[serde(default)]
    proxy_mode: Option<String>,
    #[serde(default)]
    proxy_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawModel {
    #[serde(default)]
    meta: String,
    #[serde(default)]
    api_name: Option<String>,
    /// **原样的 TOML 值**，不是转成字符串的。
    ///
    /// `default_reasoning` 除了 `"medium"` 这类裸字符串，还能写成
    /// `{ budget = 1024 }`（carter 的 `ReasoningEffort::Budget(n)`）。把它读成
    /// `String` 会让后者要么丢、要么被摊平成一个既写不回去、又看着像合法的字符串。
    /// 界面见到非字符串的值就只展示、不改写。
    #[serde(default)]
    default_reasoning: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelDetail {
    pub name: String,
    pub meta: String,
    pub api_name: Option<String>,
    /// 字符串（`"medium"`）或表（`{ budget = 1024 }`），原样给前端。
    pub default_reasoning: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProviderDetail {
    pub name: String,
    pub kind: String,
    /// 原样返回，可能还是 `${ANTHROPIC_API_KEY}` 这种引用。
    pub api_key: String,
    pub has_api_key: bool,
    pub base_url: String,
    pub server_tools: Vec<String>,
    pub server_tool_max_uses: Option<u32>,
    pub models: Vec<ModelDetail>,
    /// `inherit`（默认，跟随应用默认）| `system` | `direct` | `custom`。
    pub proxy_mode: String,
    pub proxy_url: String,
}

/// 把读出来的 `default_reasoning` 原值转成可写回的草稿值。
///
/// 字符串原样带回；表（`{ budget = 1024 }`）界面表达不了，返回 `None` ——
/// 那是「不动这个键」的意思，于是这种写法既不会丢、也不会被改写成别的东西。
pub fn reasoning_to_draft(v: &Option<serde_json::Value>) -> Option<String> {
    match v {
        Some(serde_json::Value::String(s)) => Some(s.clone()),
        _ => None,
    }
}

/// 每个模型在配置里写的 `default_reasoning` 原值，键是 `(渠道名, 模型名)`。
///
/// 模型列表要用它把 `{ budget = 1024 }` 这类表达式原样显示出来 ——
/// `ModelInfo` 里那个字段已经被解析成 `ReasoningEffort`，反推不回原始写法。
pub fn raw_default_reasoning() -> std::collections::HashMap<(String, String), serde_json::Value> {
    let Ok(doc) = load_doc() else {
        return Default::default();
    };
    let Ok(file) = toml_edit::de::from_str::<RawFile>(&doc.to_string()) else {
        return Default::default();
    };
    let mut out = std::collections::HashMap::new();
    for (pname, p) in &file.providers {
        for (mname, m) in &p.models {
            if let Some(v) = &m.default_reasoning {
                out.insert((pname.clone(), mname.clone()), v.clone());
            }
        }
    }
    out
}

/// 取某个渠道的**原始**配置（含 `${VAR}` 字面量）。
pub fn provider_detail(name: &str) -> Result<ProviderDetail, String> {
    let doc = load_doc()?;
    let file: RawFile =
        toml_edit::de::from_str(&doc.to_string()).map_err(|e| format!("解析配置失败：{e}"))?;
    let p = file
        .providers
        .get(name)
        .ok_or_else(|| format!("找不到渠道 `{name}`"))?;

    let raw_key = p.api_key.clone().unwrap_or_default();
    Ok(ProviderDetail {
        name: name.to_string(),
        kind: p.kind.clone(),
        has_api_key: !raw_key.is_empty(),
        api_key: raw_key,
        base_url: p.base_url.clone().unwrap_or_default(),
        server_tools: p.server_tools.clone(),
        server_tool_max_uses: p.server_tool_max_uses,
        proxy_mode: p
            .proxy_mode
            .clone()
            .unwrap_or_else(|| crate::proxy::INHERIT.to_string()),
        proxy_url: p.proxy_url.clone().unwrap_or_default(),
        models: p
            .models
            .iter()
            .map(|(k, m)| ModelDetail {
                name: k.clone(),
                meta: m.meta.clone(),
                api_name: m.api_name.clone(),
                default_reasoning: m.default_reasoning.clone(),
            })
            .collect(),
    })
}

// ---------------------------------------------------------------------------
// 渠道代理
// ---------------------------------------------------------------------------

/// 每个渠道自己设的代理，按渠道名索引。没设的渠道不在表里（= 跟随应用默认）。
///
/// `resolve_provider` 每次开会话、换模型、压缩时都要问一次，所以按文件的
/// (修改时间, 长度) 缓存一份；配置一改下一趟就是新的。
pub fn provider_proxies() -> HashMap<String, crate::proxy::Setting> {
    let path = config_path();
    let Ok(meta) = std::fs::metadata(&path) else {
        return HashMap::new();
    };
    let stamp = (
        meta.modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0),
        meta.len(),
    );
    if let Ok(cache) = proxy_cache().lock()
        && let Some(cached) = cache.as_ref()
        && cached.stamp == stamp
    {
        return cached.map.clone();
    }

    let map = read_provider_proxies();
    if let Ok(mut cache) = proxy_cache().lock() {
        *cache = Some(ProxyCache {
            stamp,
            map: map.clone(),
        });
    }
    map
}

struct ProxyCache {
    stamp: (u64, u64),
    map: HashMap<String, crate::proxy::Setting>,
}

fn proxy_cache() -> &'static std::sync::Mutex<Option<ProxyCache>> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Option<ProxyCache>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(None))
}

fn read_provider_proxies() -> HashMap<String, crate::proxy::Setting> {
    let Ok(doc) = load_doc() else {
        return HashMap::new();
    };
    parse_provider_proxies(&doc.to_string())
}

/// 配置原文 → 各渠道的代理。纯函数：缓存那层只负责判断「文件变了没有」。
fn parse_provider_proxies(raw: &str) -> HashMap<String, crate::proxy::Setting> {
    let Ok(file) = toml_edit::de::from_str::<RawFile>(raw) else {
        return HashMap::new();
    };
    file.providers
        .iter()
        .filter_map(|(name, p)| {
            let setting = crate::proxy::Setting::from_raw(
                p.proxy_mode.as_deref().unwrap_or(""),
                p.proxy_url.as_deref().unwrap_or(""),
            );
            (!setting.is_inherit()).then(|| (name.clone(), setting))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 配置里有密钥：写完之后权限必须是 0600（新建文件默认是 0644）。
    #[cfg(unix)]
    #[test]
    fn the_config_file_is_only_readable_by_its_owner() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!(
            "carter-perm-{}-{}.toml",
            std::process::id(),
            crate::protocol::now_ms()
        ));
        std::fs::write(&path, "x = 1\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        tighten(&path);
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "配置里可能有明文密钥");
        let _ = std::fs::remove_file(&path);
    }

    /// 一份「典型」的用户配置：带注释、带 `${ENV}` 引用、带本应用不认识的字段。
    const SAMPLE: &str = r#"# 我的配置
[agent]
model = "ws/sonnet"   # 默认模型

[providers.ws]
# 密钥走环境变量，别写死在这里
api_key = "${ANTHROPIC_API_KEY}"
kind = "anthropic"
server_tools = ["web_search"]

  [providers.ws.models.sonnet]
  meta = "anthropic/claude-sonnet-4-5"
  api_name = "claude-sonnet-4-6"

[future_section]
whatever = true
"#;

    fn doc() -> DocumentMut {
        SAMPLE.parse().unwrap()
    }

    /// **这是本模块最重要的一条测试。**
    ///
    /// 保存渠道时如果用户没碰 API Key（`api_key: None`），文件里那个
    /// `${ANTHROPIC_API_KEY}` 必须原样留着。一旦这里退化成明文，
    /// 用户点一次保存密钥就落到磁盘上了，而且不会有任何提示。
    #[test]
    fn saving_without_touching_api_key_keeps_the_env_reference() {
        let mut d = doc();
        let draft = ProviderDraft {
            name: "ws".into(),
            kind: "anthropic".into(),
            api_key: None, // 界面没碰密钥
            base_url: Some("https://example.test".into()),
            server_tools: vec!["web_search".into()],
            server_tool_max_uses: None,
            models: vec![ModelDraft {
                name: "sonnet".into(),
                meta: "anthropic/claude-sonnet-4-5".into(),
                api_name: Some("claude-sonnet-4-6".into()),
                default_reasoning: None,
            }],
            ..Default::default()
        };
        save_provider(&mut d, &draft).unwrap();
        let out = d.to_string();

        assert!(
            out.contains(r#"api_key = "${ANTHROPIC_API_KEY}""#),
            "环境变量引用被改写了：\n{out}"
        );
        assert!(!out.contains("sk-"), "核心里不该出现任何明文密钥");
        assert!(out.contains("https://example.test"), "改过的字段要写进去");
    }

    /// 改名：整段挪过去（密钥引用、模型、不认识的字段都在），默认模型的引用跟着改，
    /// 旧名字不再留着；撞上已有渠道要拒绝，而不是把它覆盖掉。
    #[test]
    fn renaming_a_provider_moves_the_table_and_rewrites_references() {
        let mut d = doc();
        let draft = ProviderDraft {
            name: "proxy".into(),
            kind: "anthropic".into(),
            server_tools: vec!["web_search".into()],
            models: vec![ModelDraft {
                name: "sonnet".into(),
                meta: "anthropic/claude-sonnet-4-5".into(),
                api_name: Some("claude-sonnet-4-6".into()),
                default_reasoning: None,
            }],
            rename_from: Some("ws".into()),
            ..Default::default()
        };
        save_provider(&mut d, &draft).unwrap();
        let out = d.to_string();
        assert!(!out.contains("[providers.ws]"), "旧名字应当消失：\n{out}");
        assert!(
            out.contains(r#"api_key = "${ANTHROPIC_API_KEY}""#),
            "密钥要跟着走：\n{out}"
        );
        assert!(out.contains("[providers.proxy.models.sonnet]"), "{out}");
        assert!(
            out.contains(r#"model = "proxy/sonnet""#),
            "默认模型引用要改：\n{out}"
        );

        let mut d = doc();
        save_provider(
            &mut d,
            &ProviderDraft {
                name: "other".into(),
                kind: "anthropic".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let clash = ProviderDraft {
            name: "other".into(),
            ..draft
        };
        assert!(save_provider(&mut d, &clash).is_err());
        assert!(
            d.to_string().contains("[providers.ws]"),
            "拒绝时原渠道不能动"
        );
    }

    /// 自动压缩：两个键写进 `[agent]`，越界的比例挡在外面。
    #[test]
    fn compaction_settings_are_written_and_range_checked() {
        let mut d = doc();
        set_compaction(&mut d, false, 0.8).unwrap();
        let out = d.to_string();
        assert!(out.contains("compact_enabled = false"), "{out}");
        assert!(out.contains("compact_threshold_ratio = 0.8"), "{out}");
        assert!(out.contains(r#"model = "ws/sonnet""#), "{out}");
        assert!(set_compaction(&mut d, true, 0.1).is_err());
        assert!(set_compaction(&mut d, true, 1.0).is_err());
    }

    /// 单次输出上限：写进 `[agent]`、不动别的键，越界挡在外面。
    #[test]
    fn max_output_tokens_is_written_and_range_checked() {
        let mut d = doc();
        set_max_output_tokens(&mut d, 32_000).unwrap();
        let out = d.to_string();
        assert!(out.contains("max_output_tokens = 32000"), "{out}");
        assert!(out.contains(r#"model = "ws/sonnet""#), "{out}");
        assert!(set_max_output_tokens(&mut d, 1023).is_err());
        assert!(set_max_output_tokens(&mut d, 1_000_001).is_err());
    }

    /// 副模型：写进去、清掉，而且两件事都不动别的键。
    #[test]
    fn fast_model_is_written_and_cleared_without_touching_the_main_model() {
        let mut d = doc();
        set_fast_model(&mut d, Some("local/haiku")).unwrap();
        let out = d.to_string();
        assert!(out.contains(r#"fast_model = "local/haiku""#), "{out}");
        // 主模型那行以及它的行尾注释都要原样留着。
        assert!(out.contains(r#"model = "ws/sonnet"   # 默认模型"#), "{out}");

        // 清除 = 删键，不是写空串（空串在 carter 那边是个"配了但没法解析"的坏值）。
        set_fast_model(&mut d, None).unwrap();
        let out = d.to_string();
        assert!(!out.contains("fast_model"), "{out}");
        assert!(out.contains(r#"model = "ws/sonnet""#), "{out}");

        // 引用要带渠道名 —— 与主模型同一个校验，写错了要当场说。
        assert!(set_fast_model(&mut d, Some("sonnet")).is_err());
    }

    /// 注释、空行与本应用不认识的段都要留住 —— 用户在文件里手写的东西
    /// 不该因为点了一次界面就消失。
    #[test]
    fn comments_and_unknown_sections_survive_a_save() {
        let mut d = doc();
        let draft = ProviderDraft {
            name: "ws".into(),
            kind: "anthropic".into(),
            api_key: None,
            base_url: None,
            server_tools: vec![],
            server_tool_max_uses: None,
            models: vec![ModelDraft {
                name: "sonnet".into(),
                meta: "anthropic/claude-sonnet-4-5".into(),
                api_name: None,
                default_reasoning: None,
            }],
            ..Default::default()
        };
        save_provider(&mut d, &draft).unwrap();
        let out = d.to_string();

        assert!(out.contains("# 我的配置"), "顶部注释没了：\n{out}");
        assert!(out.contains("# 密钥走环境变量"), "字段注释没了：\n{out}");
        assert!(out.contains("[future_section]"), "未知段没了：\n{out}");
        assert!(out.contains("# 默认模型"), "行尾注释没了：\n{out}");
    }

    #[test]
    fn empty_lists_and_options_remove_their_keys() {
        let mut d = doc();
        let draft = ProviderDraft {
            name: "ws".into(),
            kind: "anthropic".into(),
            api_key: Some(String::new()), // 显式清空
            base_url: None,
            server_tools: vec![], // 清空
            server_tool_max_uses: None,
            models: vec![ModelDraft {
                name: "sonnet".into(),
                meta: "anthropic/claude-sonnet-4-5".into(),
                api_name: Some(String::new()), // 清空
                default_reasoning: None,
            }],
            ..Default::default()
        };
        save_provider(&mut d, &draft).unwrap();
        let out = d.to_string();

        assert!(!out.contains("api_key"), "清空的键该被删掉：\n{out}");
        assert!(
            !out.contains("server_tools"),
            "空数组该删键而不是写 []：\n{out}"
        );
        assert!(
            !out.contains("api_name"),
            "清空的 api_name 该被删掉：\n{out}"
        );
    }

    /// 新增一个渠道时，`[providers.<名>]` 与 `models` 表都要现建出来。
    #[test]
    fn a_brand_new_provider_creates_its_tables() {
        let mut d = DocumentMut::new();
        let draft = ProviderDraft {
            name: "ds".into(),
            kind: "deepseek".into(),
            api_key: Some("${DEEPSEEK_API_KEY}".into()),
            base_url: None,
            server_tools: vec![],
            server_tool_max_uses: None,
            models: vec![ModelDraft {
                name: "chat".into(),
                meta: "deepseek/deepseek-chat".into(),
                api_name: None,
                default_reasoning: None,
            }],
            ..Default::default()
        };
        save_provider(&mut d, &draft).unwrap();

        let back = provider_detail_from(&d, "ds");
        assert_eq!(back.kind, "deepseek");
        assert_eq!(back.models.len(), 1);
        assert_eq!(back.models[0].meta, "deepseek/deepseek-chat");
        // api_name 留空 → 不写这个键，carter 会回落到块名。
        assert_eq!(back.models[0].api_name, None);
    }

    /// 从草稿里去掉的模型，文件里也要跟着消失（界面上「删掉这一行」要真的生效）。
    #[test]
    fn models_removed_in_the_form_are_removed_from_the_file() {
        let mut d = doc();
        let draft = ProviderDraft {
            name: "ws".into(),
            kind: "anthropic".into(),
            api_key: None,
            base_url: None,
            server_tools: vec![],
            server_tool_max_uses: None,
            models: vec![ModelDraft {
                name: "haiku".into(),
                meta: "anthropic/claude-haiku-4-5".into(),
                api_name: None,
                default_reasoning: None,
            }],
            ..Default::default()
        };
        save_provider(&mut d, &draft).unwrap();
        let back = provider_detail_from(&d, "ws");
        assert_eq!(back.models.len(), 1);
        assert_eq!(back.models[0].name, "haiku");
    }

    #[test]
    fn names_that_would_need_quoting_are_rejected() {
        let mut d = DocumentMut::new();
        let draft = ProviderDraft {
            name: "my provider".into(),
            kind: "anthropic".into(),
            api_key: None,
            base_url: None,
            server_tools: vec![],
            server_tool_max_uses: None,
            models: vec![],
            ..Default::default()
        };
        let err = save_provider(&mut d, &draft).unwrap_err();
        assert!(
            err.contains("只能用字母"),
            "错误信息要说清规则，实际：{err}"
        );
    }

    #[test]
    fn mcp_stdio_and_http_write_only_their_own_fields() {
        let mut d = DocumentMut::new();
        save_mcp_server(
            &mut d,
            &McpDraft {
                name: "fs".into(),
                enabled: true,
                transport: "stdio".into(),
                command: Some("npx".into()),
                args: vec!["-y".into(), "server-filesystem".into()],
                env: vec![("TOKEN".into(), "t".into())],
                url: Some("http://stale".into()),
                headers: vec![],
            },
        )
        .unwrap();
        let out = d.to_string();
        assert!(out.contains("command = \"npx\""));
        assert!(out.contains("TOKEN"), "env 要写成内联表");
        assert!(!out.contains("stale"), "stdio 不该带上 url");

        // 换成 http：stdio 的三个键要消失。
        save_mcp_server(
            &mut d,
            &McpDraft {
                name: "fs".into(),
                enabled: true,
                transport: "http".into(),
                command: Some("npx".into()),
                args: vec!["-y".into()],
                env: vec![],
                url: Some("https://mcp.test/sse".into()),
                headers: vec![("x-k".into(), "v".into())],
            },
        )
        .unwrap();
        let out = d.to_string();
        assert!(out.contains("https://mcp.test/sse"));
        assert!(!out.contains("command"), "http 不该留着 command：\n{out}");
        assert!(!out.contains("args"), "http 不该留着 args：\n{out}");
    }

    #[test]
    fn mcp_requires_the_mandatory_field_for_each_transport() {
        let mut d = DocumentMut::new();
        let base = McpDraft {
            name: "x".into(),
            enabled: true,
            transport: "stdio".into(),
            command: None,
            args: vec![],
            env: vec![],
            url: None,
            headers: vec![],
        };
        assert!(
            save_mcp_server(&mut d, &base)
                .unwrap_err()
                .contains("command")
        );

        let http = McpDraft {
            transport: "http".into(),
            ..base.clone()
        };
        assert!(save_mcp_server(&mut d, &http).unwrap_err().contains("url"));
    }

    #[test]
    fn bash_timeout_is_written_and_validated() {
        use carter::config::OnTimeout;
        let mut d = doc();
        set_bash_timeout(&mut d, 300, OnTimeout::Kill).unwrap();
        let out = d.to_string();
        // 键名与取值必须是 carter 认的那一套（`OnTimeout` 是 snake_case）。
        assert!(out.contains("bash_timeout_secs = 300"), "{out}");
        assert!(out.contains("bash_on_timeout = \"kill\""), "{out}");
        assert!(set_bash_timeout(&mut d, 1, OnTimeout::Kill).is_err());
    }

    #[test]
    fn default_model_requires_a_provider_slash_model_reference() {
        let mut d = DocumentMut::new();
        assert!(set_default_model(&mut d, "sonnet").is_err());
        set_default_model(&mut d, "ws/sonnet").unwrap();
        assert!(d.to_string().contains(r#"model = "ws/sonnet""#));
    }

    // -----------------------------------------------------------------------
    // 落盘路径
    //
    // 下面两条会改 `CARTER_HOME` —— 那是**进程级**的，而 cargo 并行跑测试。
    // 用**全 crate 共用**的那把锁（见 `paths::ENV_LOCK`）把这类测试串起来。
    // -----------------------------------------------------------------------

    /// 在临时 `CARTER_HOME` 下跑一段涉及真实配置文件的操作。
    fn with_temp_home<T>(tag: &str, f: impl FnOnce() -> T) -> T {
        let _guard = crate::paths::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("carter-app-cfg-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: 只有本模块的顺序化测试会改这两个变量。
        unsafe { std::env::set_var("CARTER_HOME", &dir) };
        let out = f();
        unsafe { std::env::remove_var("CARTER_HOME") };
        let _ = std::fs::remove_dir_all(dir);
        out
    }

    /// 渠道改名会连带改 `settings.json` / `assistant.json` / `schedules.json`，
    /// 这几份都住在 `CARTER_APP_HOME` 下 —— 不放临时目录的话会碰用户真实的数据。
    fn with_temp_homes<T>(tag: &str, f: impl FnOnce() -> T) -> T {
        let _guard = crate::paths::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let root =
            std::env::temp_dir().join(format!("carter-app-homes-{tag}-{}", std::process::id()));
        let home = root.join("carter");
        let app = root.join("app");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&app).unwrap();
        let prev_home = std::env::var_os("CARTER_HOME");
        let prev_app = std::env::var_os("CARTER_APP_HOME");
        // SAFETY: 与其它改进程级环境变量的测试共用 `paths::ENV_LOCK`。
        unsafe {
            std::env::set_var("CARTER_HOME", &home);
            std::env::set_var("CARTER_APP_HOME", &app);
        }
        let out = f();
        match prev_home {
            Some(v) => unsafe { std::env::set_var("CARTER_HOME", v) },
            None => unsafe { std::env::remove_var("CARTER_HOME") },
        }
        match prev_app {
            Some(v) => unsafe { std::env::set_var("CARTER_APP_HOME", v) },
            None => unsafe { std::env::remove_var("CARTER_APP_HOME") },
        }
        let _ = std::fs::remove_dir_all(&root);
        out
    }

    /// 改渠道名之后，配置文件之外存着 `渠道/模型` 引用的地方要一起改：
    /// 场景模型（`settings.json`）、助理的工单执行 / 评估模型、定时任务。
    /// 不改的话它们悄悄指向一个已经不存在的渠道 —— 回落链跳过、到点开不出会话。
    #[test]
    fn renaming_a_provider_follows_refs_outside_the_config_file() {
        with_temp_homes("rename-follow", || {
            let shell = crate::shell::AppShell::new(carter::config::Config::default());

            let mut app = crate::app_settings::AppSettings::default();
            app.scene_models.insert("title".into(), "ws/haiku".into());
            app.scene_models
                .insert("compact".into(), "other/opus".into());
            app.save().unwrap();

            shell
                .assistant
                .with(|s| {
                    s.settings.work_model = Some("ws/opus".into());
                    s.settings.eval_model = Some("other/opus".into());
                })
                .unwrap();

            let sched = crate::schedules::Schedule::new(
                "晨报",
                "总结一下",
                crate::schedules::ScheduleKind::Interval { every_minutes: 60 },
                ".",
                Some("ws/haiku".into()),
            )
            .unwrap();
            shell.schedules.upsert(sched).unwrap();

            follow_rename(&shell, "ws", "relay");

            let app = crate::app_settings::AppSettings::load();
            assert_eq!(
                app.scene_models.get("title").map(String::as_str),
                Some("relay/haiku")
            );
            assert_eq!(
                app.scene_models.get("compact").map(String::as_str),
                Some("other/opus"),
                "别的渠道的引用不动"
            );
            let (work, eval) = shell
                .assistant
                .read(|s| (s.settings.work_model.clone(), s.settings.eval_model.clone()));
            assert_eq!(work.as_deref(), Some("relay/opus"));
            assert_eq!(eval.as_deref(), Some("other/opus"));
            let rows = shell.schedules.list();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].model.as_deref(), Some("relay/haiku"));
        });
    }

    /// 首次启动（没有 config.toml）：建一个空的起步渠道，什么都不替用户猜；
    /// 第一次保存带模型的渠道时默认模型自动指过去，之后不再改它。
    #[test]
    fn a_fresh_install_gets_an_empty_starter_provider() {
        with_temp_home("starter", || {
            assert!(ensure_starter().unwrap(), "没有配置时应当建起步渠道");
            let cfg = carter::config::Config::load().unwrap();
            let p = cfg.providers.get(STARTER_PROVIDER).expect("起步渠道");
            assert!(p.models.is_empty() && p.api_key.is_none() && p.base_url.is_none());
            assert!(!model_configured(&cfg, &cfg.agent.model), "还不能开会话");
            assert_eq!(setup_hint(&cfg).as_deref(), Some("还没有配置任何模型"));

            // 已经有渠道就不再动。
            assert!(!ensure_starter().unwrap());

            // 用户在起步渠道里配好模型：默认模型自动指过去。
            let mut doc = load_doc().unwrap();
            let draft = |name: &str, model: &str| ProviderDraft {
                name: name.into(),
                kind: "anthropic".into(),
                api_key: Some("sk".into()),
                models: vec![ModelDraft {
                    name: model.into(),
                    meta: "anthropic/claude-sonnet-4-5".into(),
                    api_name: None,
                    default_reasoning: None,
                }],
                rename_from: Some(STARTER_PROVIDER.into()),
                ..Default::default()
            };
            save_provider(&mut doc, &draft("ws", "sonnet")).unwrap();
            let cfg = write_and_reload(&doc).unwrap();
            assert_eq!(cfg.agent.model, "ws/sonnet");
            assert!(model_configured(&cfg, &cfg.agent.model));
            assert_eq!(setup_hint(&cfg), None);

            // 默认模型已经指得到渠道：再加一个渠道不抢默认。
            let mut other = draft("other", "opus");
            other.rename_from = None;
            save_provider(&mut doc, &other).unwrap();
            let cfg = write_and_reload(&doc).unwrap();
            assert_eq!(cfg.agent.model, "ws/sonnet");
        });
    }

    #[test]
    fn setup_hint_names_what_is_missing() {
        let parse = |s: &str| -> carter::config::Config { toml_edit::de::from_str(s).unwrap() };
        assert!(setup_hint(&carter::config::Config::default()).is_some());
        assert!(
            setup_hint(&parse("[agent]\nmodel = \"ws/x\"\n"))
                .unwrap()
                .contains("`ws` 不存在")
        );
        let with_key = parse(
            "[agent]\nmodel = \"ws/x\"\n[providers.ws]\nkind = \"anthropic\"\napi_key = \"sk\"\n",
        );
        assert_eq!(setup_hint(&with_key), None);
        let unresolved = parse(
            "[agent]\nmodel = \"ws/x\"\n[providers.ws]\nkind = \"anthropic\"\napi_key = \"${NOPE_NOT_SET}\"\n",
        );
        assert!(
            setup_hint(&unresolved).is_some(),
            "没插值成功的 ${{VAR}} 等于没填"
        );
        let local = parse(
            "[agent]\nmodel = \"o/x\"\n[providers.o]\nkind = \"openai_chat\"\nbase_url = \"http://localhost:11434/v1\"\n",
        );
        assert_eq!(setup_hint(&local), None, "本地端点不用密钥");
    }

    /// 写回 → `Config::load()` 必须能读回来。这是「界面改的配置对 carter 有效」
    /// 的最终判据 —— 只把 TOML 写对还不够，得是 carter 认的那个形状。
    #[test]
    fn a_saved_config_is_readable_by_carter() {
        with_temp_home("roundtrip", || {
            let mut doc = DocumentMut::new();
            save_provider(
                &mut doc,
                &ProviderDraft {
                    name: "ws".into(),
                    kind: "anthropic".into(),
                    api_key: Some("${MY_KEY}".into()),
                    base_url: None,
                    server_tools: vec!["web_search".into()],
                    server_tool_max_uses: Some(5),
                    models: vec![ModelDraft {
                        name: "sonnet".into(),
                        meta: "anthropic/claude-sonnet-4-5".into(),
                        api_name: Some("claude-sonnet-4-6".into()),
                        default_reasoning: Some("medium".into()),
                    }],
                    ..Default::default()
                },
            )
            .unwrap();
            set_default_model(&mut doc, "ws/sonnet").unwrap();
            set_skills_enabled(&mut doc, true).unwrap();

            let cfg = write_and_reload(&doc).expect("写回的配置 carter 应当读得回来");

            let p = cfg.providers.get("ws").expect("渠道应当读回来");
            assert_eq!(p.kind, "anthropic");
            assert_eq!(p.base_url, None);
            assert_eq!(p.server_tools, vec!["web_search".to_string()]);
            assert_eq!(p.server_tool_max_uses, Some(5));
            let m = p.models.get("sonnet").expect("模型应当读回来");
            assert_eq!(m.meta, "anthropic/claude-sonnet-4-5");
            assert_eq!(m.api_name.as_deref(), Some("claude-sonnet-4-6"));
            assert_eq!(cfg.agent.model, "ws/sonnet");
            assert!(cfg.skills.enabled);
        });
    }

    /// **写坏了的兜底。** 构造一份 TOML 合法、但 carter 解析不了的文档：
    /// 写盘之后必须还原成上一版，而不是把用户原本能用的配置留在半坏状态。
    #[test]
    fn a_config_that_carter_cannot_parse_is_rolled_back() {
        with_temp_home("rollback", || {
            let path = config_path();
            std::fs::write(
                &path,
                "GOOD = 1
",
            )
            .unwrap();

            // TOML 层面完全合法，但 `agent.model` 要的是字符串。
            let mut bad = DocumentMut::new();
            bad["agent"] = toml_edit::Item::Table(toml_edit::Table::new());
            bad["agent"]["model"] = value(123_i64);

            let err = write_and_reload(&bad).unwrap_err();
            assert!(
                err.contains("已还原"),
                "错误信息要说清做了什么，实际：{err}"
            );

            let after = std::fs::read_to_string(&path).unwrap();
            assert_eq!(
                after,
                "GOOD = 1
",
                "原内容必须原样回来"
            );
        });
    }

    /// 渠道代理跟着 `[providers.X]` 走：写进去、读得回、改名跟着搬、切回
    /// 「跟随默认」时两个键都要消失（否则配置文件里会剩一个不再生效的地址）。
    #[test]
    fn provider_proxy_round_trips_and_survives_a_rename() {
        let mut doc = DocumentMut::new();
        let draft = ProviderDraft {
            name: "relay".into(),
            kind: "openai_chat".into(),
            api_key: Some("sk-x".into()),
            base_url: Some("https://relay.example/v1".into()),
            models: vec![ModelDraft {
                name: "m".into(),
                meta: "openai/gpt-4o".into(),
                api_name: None,
                default_reasoning: None,
            }],
            proxy_mode: "custom".into(),
            proxy_url: " 127.0.0.1:7897 ".into(),
            ..Default::default()
        };
        save_provider(&mut doc, &draft).unwrap();

        let proxies = parse_provider_proxies(&doc.to_string());
        let p = proxies.get("relay").expect("代理应写进配置");
        assert_eq!(p.mode, crate::proxy::Mode::Custom);
        assert_eq!(p.url, "127.0.0.1:7897", "地址要去掉两边的空白");

        let detail = provider_detail_from(&doc, "relay");
        assert_eq!(detail.proxy_mode, "custom");
        assert_eq!(detail.proxy_url, "127.0.0.1:7897");

        // 改名：整段表挪过去，代理跟着走。
        let renamed = ProviderDraft {
            name: "relay2".into(),
            rename_from: Some("relay".into()),
            ..draft.clone()
        };
        save_provider(&mut doc, &renamed).unwrap();
        let proxies = parse_provider_proxies(&doc.to_string());
        assert!(!proxies.contains_key("relay"), "旧名字下不该残留");
        assert_eq!(
            proxies.get("relay2").map(|p| p.url.as_str()),
            Some("127.0.0.1:7897")
        );

        // 切回「跟随默认」：两个键都删掉，表里也不再出现这个渠道。
        let inherited = ProviderDraft {
            name: "relay2".into(),
            rename_from: None,
            proxy_mode: "inherit".into(),
            ..renamed
        };
        save_provider(&mut doc, &inherited).unwrap();
        assert!(parse_provider_proxies(&doc.to_string()).is_empty());
        let raw = doc.to_string();
        assert!(!raw.contains("proxy_mode") && !raw.contains("proxy_url"));
    }

    /// 非 `custom` 模式下地址照样留着：用户来回切模式不该丢掉填过的地址。
    #[test]
    fn a_thrown_switch_keeps_the_typed_address() {
        let mut doc = DocumentMut::new();
        let draft = ProviderDraft {
            name: "a".into(),
            kind: "openai_chat".into(),
            models: vec![ModelDraft {
                name: "m".into(),
                meta: "openai/gpt-4o".into(),
                api_name: None,
                default_reasoning: None,
            }],
            proxy_mode: "system".into(),
            proxy_url: "127.0.0.1:7897".into(),
            ..Default::default()
        };
        save_provider(&mut doc, &draft).unwrap();
        let p = parse_provider_proxies(&doc.to_string());
        assert_eq!(p.get("a").map(|p| p.url.as_str()), Some("127.0.0.1:7897"));
    }

    /// 按点分路径改一个键：只动那一行，注释与 `${ENV}` 字面量原样留着。
    #[test]
    fn set_raw_value_touches_only_that_key() {
        let mut d = doc();
        set_raw_value(&mut d, "agent.model", serde_json::json!("proxy/sonnet")).unwrap();
        let out = d.to_string();
        assert!(out.contains(r#"model = "proxy/sonnet""#), "{out}");
        // 定点改只换值：同一行的注释不能丢。
        assert!(out.contains("# 默认模型"), "{out}");
        // 渠道里的 `${ENV}` 是字面量，不能被展开成明文。
        assert!(out.contains(r#"api_key = "${ANTHROPIC_API_KEY}""#), "{out}");
    }

    /// 中间的表不存在时建出来；`null` 是删键，不是写空值。
    #[test]
    fn set_raw_value_creates_and_deletes() {
        let mut d = doc();
        set_raw_value(
            &mut d,
            "providers.ws.models.haiku.meta",
            serde_json::json!("anthropic/claude-haiku-4-5"),
        )
        .unwrap();
        let out = d.to_string();
        assert!(out.contains("[providers.ws.models.haiku]"), "{out}");
        assert!(
            out.contains(r#"meta = "anthropic/claude-haiku-4-5""#),
            "{out}"
        );

        set_raw_value(&mut d, "providers.ws.models.haiku", serde_json::Value::Null).unwrap();
        let out = d.to_string();
        assert!(!out.contains("haiku"), "{out}");
    }

    /// 各种 JSON 值都写得进去：布尔、数字、数组、对象（内联表）。
    #[test]
    fn set_raw_value_writes_each_json_type() {
        let mut d = doc();
        set_raw_value(&mut d, "agent.compact_enabled", serde_json::json!(false)).unwrap();
        set_raw_value(&mut d, "agent.max_output_tokens", serde_json::json!(64_000)).unwrap();
        set_raw_value(
            &mut d,
            "providers.ws.server_tools",
            serde_json::json!(["web_search"]),
        )
        .unwrap();
        set_raw_value(
            &mut d,
            "mcp.servers.fs.env",
            serde_json::json!({ "TOKEN": "x" }),
        )
        .unwrap();
        let out = d.to_string();
        assert!(out.contains("compact_enabled = false"), "{out}");
        assert!(out.contains("max_output_tokens = 64000"), "{out}");
        assert!(out.contains(r#"server_tools = ["web_search"]"#), "{out}");
        assert!(out.contains("TOKEN"), "{out}");
    }

    /// 往标量里按路径走要报错，而不是写出读不回来的东西。
    #[test]
    fn set_raw_value_refuses_to_walk_into_a_scalar() {
        let mut d = doc();
        let err = set_raw_value(&mut d, "agent.model.deeper", serde_json::json!(1)).unwrap_err();
        assert!(err.contains("model"), "{err}");
        assert!(
            d.to_string().contains(r#"model = "ws/sonnet""#),
            "拒绝时原值不动"
        );
    }

    // 测试辅助：不落盘的 provider_detail。
    fn provider_detail_from(d: &DocumentMut, name: &str) -> ProviderDetail {
        let file: RawFile = toml_edit::de::from_str(&d.to_string()).unwrap();
        let p = file.providers.get(name).unwrap();
        let raw_key = p.api_key.clone().unwrap_or_default();
        ProviderDetail {
            name: name.into(),
            kind: p.kind.clone(),
            has_api_key: !raw_key.is_empty(),
            api_key: raw_key,
            base_url: p.base_url.clone().unwrap_or_default(),
            server_tools: p.server_tools.clone(),
            server_tool_max_uses: p.server_tool_max_uses,
            proxy_mode: p
                .proxy_mode
                .clone()
                .unwrap_or_else(|| crate::proxy::INHERIT.to_string()),
            proxy_url: p.proxy_url.clone().unwrap_or_default(),
            models: p
                .models
                .iter()
                .map(|(k, m)| ModelDetail {
                    name: k.clone(),
                    meta: m.meta.clone(),
                    api_name: m.api_name.clone(),
                    default_reasoning: m.default_reasoning.clone(),
                })
                .collect(),
        }
    }
}
