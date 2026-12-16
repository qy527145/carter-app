//! 内置技能：教模型怎么读 / 改**本应用自己**的设置。
//!
//! ## 为什么这一个不随项目落盘
//!
//! `team/skills.rs` 里那几篇（carter-team / goal / task / board）讲的是某个仓库的
//! 团队约定，所以装进 `<项目>/.carter/skills/`，跟着 git 走。这一篇讲的是**应用本身**
//! ——配置文件在用户目录、与当前项目无关，所以在任何会话里都该看得到。落点是用户级
//! 技能根 `~/.carter/skills/`（见 `skills/mod.rs` 的模块头）。
//!
//! 因此它与 carter CLI **共用**同一个目录：CLI 的会话也会看到这篇。内容确实与 CLI
//! 无关，但代价只是系统提示里多一行技能名 —— 反过来，把它塞进项目级目录或另开一个
//! 只有本应用认的扫描根，就要在扫描逻辑里多一条「内置根」，而规则越特殊越容易漂。
//!
//! ## 为什么它要讲得这么细
//!
//! 用户会拿着设置页的**截图**来问「这里为什么不可用」「改完怎么没生效」。截图里只有
//! 中文界面名，没有键名，所以正文里每一项都同时给出：键名、可选值、默认值、在哪个
//! 页面、什么时候生效。模型要做的是把截图里的中文名对回键名，再用 `carter_settings`
//! 工具落地 —— 而不是去猜 `settings.json` 里应该叫什么。
//!
//! ## 只升级我们自己写的旧版
//!
//! 用户可能已经按自己的机器改过这一篇（加了自己公司的模型渠道说明之类）。所以正文里
//! 带一个版本标记，**只覆盖带标记且版本更旧的**；标记被删掉就当作「用户改过的」，
//! 一律不碰。与 `team/skills.rs` 同一套规矩。

use std::path::{Path, PathBuf};

/// 技能目录名，同时也是 `SKILL.md` frontmatter 里的 `name`。
pub const NAME: &str = "carter-settings";

/// 正文版本。改了 `CARTER_SETTINGS` 就 +1，否则已装好的旧版不会更新。
const VERSION: u32 = 1;

/// 用户级技能根：`~/.carter/skills`。
pub fn skills_root() -> PathBuf {
    carter::config::paths::skills_dir()
}

/// 这个技能落盘的位置：`~/.carter/skills/carter-settings/SKILL.md`。
pub fn skill_path() -> PathBuf {
    skills_root().join(NAME).join("SKILL.md")
}

/// 启动时装一遍。返回**这一次真的写了**的技能名（`None` = 已经是最新，或用户
/// 自己改过、不该覆盖）。
pub fn install() -> Result<Option<String>, String> {
    install_at(&skills_root())
}

/// [`install`] 的指定根版本（测试用）。
pub fn install_at(root: &Path) -> Result<Option<String>, String> {
    let dir = root.join(NAME);
    let file = dir.join("SKILL.md");
    match action_for(std::fs::read_to_string(&file).ok().as_deref()) {
        Action::Keep => Ok(None),
        Action::Create => {
            std::fs::create_dir_all(&dir).map_err(|e| format!("建 {} 失败：{e}", dir.display()))?;
            write(&file)?;
            Ok(Some(NAME.to_string()))
        }
        Action::Upgrade(from) => {
            write(&file)?;
            Ok(Some(format!("{NAME}（v{from} → v{VERSION}）")))
        }
    }
}

fn write(file: &Path) -> Result<(), String> {
    std::fs::write(file, CARTER_SETTINGS).map_err(|e| format!("写 {} 失败：{e}", file.display()))
}

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Create,
    Upgrade(u32),
    Keep,
}

/// 盘上这一份现在该怎么办。与 `team/skills.rs::skill_action` 同一条规则：
/// 没有 → 建；带标记且更旧 → 升级；标记被删（用户改过）→ 不动。
fn action_for(existing: Option<&str>) -> Action {
    let Some(text) = existing else {
        return Action::Create;
    };
    let version = text
        .lines()
        .take(8)
        .find_map(|l| l.trim().strip_prefix("<!-- carter-skill-version:"))
        .and_then(|v| v.trim_end_matches("-->").trim().parse::<u32>().ok());
    match version {
        Some(v) if v < VERSION => Action::Upgrade(v),
        Some(_) => Action::Keep,
        None => Action::Keep,
    }
}

// ---------------------------------------------------------------------------
// 技能正文
// ---------------------------------------------------------------------------

const CARTER_SETTINGS: &str = r#"---
name: carter-settings
description: 用户要改 Carter 桌面应用（就是正在运行的这个宿主程序）自己的设置时读它：主题 / 语言 / 默认模型 / 渠道 / 代理 / 语音转写 / 朗读与文档识别 / 工具开关 / 技能扫描路径 / MCP / 场景模型。也用于用户贴来设置页截图问「这是什么、为什么不可用、能不能改」，或排查 401、连不上、没有可用模型、技能不出现这类配置问题。当前项目自己的配置文件不在这里。
---
<!-- carter-skill-version: 1 -->

# Carter 自己的设置

用户说的「Carter」就是**你正在运行的这个桌面应用**。它有两份配置文件，都在用户目录里：

| 文件 | 管什么 | 谁读它 |
| --- | --- | --- |
| `~/.carter-app/settings.json` | 界面与外部接口：主题、语言、工具开关、代理、语音 / 朗读 / 文档接口、场景模型… | 只有本应用。carter 命令行**不认** |
| `~/.carter/config.toml` | 引擎与模型：渠道（providers）、默认模型、agent 参数、MCP、hooks | 本应用**与** carter 命令行共用 |

先跑一次 `carter_settings` 的 `show`：它给的是**实际路径**（目录可能被
`CARTER_APP_HOME` / `CARTER_HOME` 环境变量改过）和两份文件的当前取值（密钥已打码），
比按 `~` 猜一遍可靠。

## 怎么改

1. **优先用 `carter_settings` 工具**，它按顶层键合并、校验类型与取值、原子写盘：
   - `set`：`values` 里只写要改的键，例如 `{"theme": "light"}`。其余键原样保留。
   - `reset`：`keys` 里的键恢复默认值。
   - `config_set`：按点分路径改 `config.toml` 的一个键，例如 `agent.model`、
     `providers.ws.base_url`、`mcp.servers.fs.enabled`；`value` 给 `null` 表示删掉这个键。
   - `reload`：磁盘上的文件被 `edit_file` / 编辑器改过之后，重读并热重载。
   - `show`：路径 + 当前全部取值 + 渠道与模型清单。
2. 只有在工具被用户关掉、或者要写工具不支持的结构（`[[hooks]]` 整段）时，才用
   `read_file` / `edit_file` 手改，并**严格遵守下面「硬规矩」**。
3. 改完把「改了哪几项」用一句话说清楚；不要罗列整份设置。

**顶层键是整体替换，不是逐项合并**：`disabled_tools`、`skill_roots`、`ignored_skills`、
`changes_ignore`、`quick_actions`、`scene_models` 这几项，`set` 时要把**完整的新值**
写进去（想加一项就先 `show` 拿到现值、加完再整体写回）。

## `settings.json` 全字段

### 外观（设置 → 应用 → 外观）

| 键 | 取值 | 默认 | 说明 |
| --- | --- | --- | --- |
| `theme` | `system` / `light` / `dark` | `dark` | 主题。`system` 跟随系统外观 |
| `locale` | `zh` / `en` | `zh` | 只换界面文案，不改会话内容 |
| `conversation_mode` | `detailed` / `compact` | `detailed` | 对话主区密度。`compact` 把中间过程折成一行，工具照常执行 |
| `progress_nudge` | 布尔 | `true` | 连续多轮只调工具时补一句「说说进展」。模型不支持正文与工具同一条响应时该关 |
| `sidebar_width` | 像素整数 | `260` | 侧栏宽度，拖宽即写 |
| `auto_check_update` | 布尔 | `true` | 启动后自动查一次 GitHub Release |

### 工具与能力

| 键 | 取值 | 默认 | 说明 |
| --- | --- | --- | --- |
| `disabled_tools` | 工具名数组 | `[]` | **本应用**不注册给模型的工具。空 = 全开。与 `config.toml` 的 `agent.disabled_tools`（CLI 共用）是两份开关，两份都生效 |
| `cua_auto_approve` | 布尔 | `false` | 电脑操作（`cua`）不再逐个询问程序。打开 = 一次放行所有程序，且不写授权表 |
| `skill_roots` | 绝对路径数组 | `[]` | 额外的技能扫描父目录（如 `~/.claude/skills`）。项目级与 `~/.carter/skills` 永远自动参与，不用写在这里 |
| `ignored_skills` | 技能名数组 | `[]` | 按名字忽略**外部**扫描根里的技能。本应用自己的技能靠目录启停（搬到 `skills.disabled/`），不走这里 |
| `changes_ignore` | glob 数组（相对会话 cwd） | `[]` | 变更条额外忽略的规则。含 `/` 按相对路径，不含 `/` 按任意层级名字匹配 |
| `changes_tools_only` | 布尔 | `false` | 只统计 `write_file` / `edit_file` 动过的文件；关着时以文件系统监听为准 |

### 网络与代理（设置 → 应用 → 网络）

| 键 | 取值 | 默认 | 说明 |
| --- | --- | --- | --- |
| `proxy_mode` | `system` / `direct` / `custom` | `system` | 应用默认代理。渠道与各外部接口没单独设置时跟随它 |
| `proxy_url` | 地址 | 空 | `proxy_mode = "custom"` 时用。省略协议按 `http://` |
| `stt_proxy_mode` / `stt_proxy_url` | `inherit` / `system` / `direct` / `custom` | `inherit` | 语音转写那条线 |
| `tool_proxy_mode` / `tool_proxy_url` | 同上 | `inherit` | 朗读 / 文档识别 / DeepSeek 转写 |
| `decision_proxy_mode` / `decision_proxy_url` | 同上 | `inherit` | 工单判定（Jev） |
| `github_accel` | 布尔 | `true` | 从 GitHub 下载（连接器安装、更新）时走加速站 |
| `model_sources` | 多行文本，每行一个 URL | 空 | models.dev 目录的额外源，排在内置源之后试。空 = 用内置的几个 |

`inherit` 只存在于第二层（各接口），应用默认本身再「跟随自己」没有意义。

### 语音与文档（设置 → 能力 → 语音与文档）

| 键 | 取值 | 默认 | 说明 |
| --- | --- | --- | --- |
| `stt_base_url` | URL | 空 | 语音转文字接口（OpenAI 兼容的 `POST …/audio/transcriptions`）。**空 = 输入框上不出现麦克风** |
| `stt_model` | 模型名 | `whisper-1` | 转写模型 |
| `stt_api_key` | 字符串 | 空 | 转写密钥。空 = 不需要（本地服务常见） |
| `stt_dialect` | `openai` / `deepseek` | `openai` | 选 `deepseek` 时改走工具接口那三个端点 |
| `tool_api_base_url` | URL | `https://api.deepseek.com` | 工具接口（`/v1/tools/*`）。朗读、文档识别共用，`stt_dialect = deepseek` 时也用它 |
| `tool_api_key` | 字符串 | 空 | **空 = 朗读与文档识别都不出现**。它们看的是「地址 + 密钥都配了」 |
| `tts_voice` | `stella` / `tide` | `stella` | 朗读音色（女声 / 男声） |
| `tts_enabled` | 布尔 | `true` | 回答下的「朗读」按钮 |
| `ocr_enabled` | 布尔 | `true` | 输入框里的「文档」（PDF / Word / PPT / 图片先识别成文字） |

### 工单判定（设置 → 能力 → 工单判定）

| 键 | 取值 | 默认 | 说明 |
| --- | --- | --- | --- |
| `decision_base_url` | URL | 空 | Jev 决策模型接口（`POST …/v1/decisions`）。空 = 没配，页面会提示 |
| `decision_model` | 模型名 | `decision-model-preview` | |
| `decision_api_key` | 字符串 | 空 | 空 = 不需要（本地服务常见） |

### 场景模型（设置 → 接入 → 场景模型）

`scene_models` 是「场景 id → 取值」的表。取值可以是 `@main`（主模型）、`@fast`
（副模型）或具体的 `渠道/模型`。**只放本应用独有的场景**：

| 场景 id | 界面名 | 没设时的默认 |
| --- | --- | --- |
| `assistant_chat` | 助理对话 | `@fast` |
| `compact` | 上下文压缩 | `@main` |
| `title` | 会话标题 | `@fast` |
| `memory_suggest` | 记忆候选提取 | `@fast` |
| `memory_consolidate` | 助理记忆整理 | `@fast` |

其余场景不在这里：普通对话就是 `config.toml` 的 `agent.model`；工单执行 / 工单评估在
助理设置（`assistant.json`）的 `work_model` / `eval_model` 里。

### 其它

| 键 | 取值 | 默认 | 说明 |
| --- | --- | --- | --- |
| `nickname` | 字符串 | 空 | 全局昵称：加入团队时预填的称呼。空 = 用 git 的 `user.name` |
| `quick_actions` | `[{"title","prompt"}]` | `[]` | 命令面板里的自定义动作，选中就把 `prompt` 填进输入框 |

`http_proxy` 是老版本的单一代理输入框，读的时候会迁移进 `proxy_mode` / `proxy_url`，
**写回时不再写这个键**；不要手动加它。

## `config.toml` 关键段

### 渠道 `[providers.<名>]`

```toml
[providers.ws]
kind = "anthropic"            # 线协议别名，见下
base_url = "https://…/v1/"    # 省略 = 该 kind 的官方端点
api_key = "${ANTHROPIC_API_KEY}"   # 支持 ${ENV} 展开；也可以写明文

  [providers.ws.models.sonnet]     # 块名就是「模型名」，引用写成 ws/sonnet
  meta = "anthropic/claude-sonnet-4-5"   # models.dev 的 provider/model
  api_name = "claude-sonnet-4-6"          # 实际下发的模型名，省略 = meta 的 model_id
```

`kind` 的可用名（都是别名，最终归一到三种线协议）：

- Anthropic Messages：`anthropic` / `anthropic_v2` / `anthropic_messages` / `messages`
- OpenAI Chat Completions：`openai` / `openai_compat` / `custom` / `deepseek` / `groq` /
  `ollama` / `xai` / `openrouter` / `gemini`
- OpenAI Responses：`openai_responses` / `responses`

认不出的名字**必须自带 `base_url`**，否则启动报错 —— 猜错会把密钥发到没打算用的域名。
Chat Completions 没有服务端工具的对应物，在那里写 `server_tools` 会被报出来并忽略。

渠道上还能写：`server_tools`（服务端工具名数组）、`server_tool_max_uses`、
`server_tool_specs`（原样下发的声明对象，更新版本的工具名时用）、
`stream_timeout_secs`（读空闲超时，默认 300）、`request_timeout_secs`（非流式总超时，默认 600）。

### agent `[agent]`

| 键 | 默认 | 说明 |
| --- | --- | --- |
| `model` | `sonnet` | 默认模型，`渠道/模型` 形式。普通对话的新会话用它 |
| `fast_model` | 无 | 副模型：标题、记忆、压缩等辅助场景的回落目标。省略 = 回落主模型 |
| `max_turns` | `50` | 单轮最多几轮工具循环 |
| `max_output_tokens` | `32000` | 单次推理最大输出 |
| `compact_enabled` | `true` | 自动上下文压缩 |
| `compact_threshold_ratio` | `0.75` | 真实 input tokens 超过 `context_window × ratio` 时压缩（界面限制 0.3–0.95） |
| `subagent_max_depth` | 3 | 子 agent 链最大深度 |
| `max_retries` | `5` | 限流 / 5xx / 断线 / 超时的自动重发次数，0 = 不重试 |
| `retry_backoff_ms` | `1000` | 首次重试前等待，之后翻倍，单次不超过 30 秒 |
| `bash_timeout_secs` | `120` | 前台命令超时 |
| `bash_on_timeout` | `background` | 超时后：`background` 转后台继续跑 / `kill` 结束整棵进程树 |
| `system_prompt_file` | 无 | 自定义人设文件。省略时回落 `~/.carter/system.md` |
| `disabled_tools` | `[]` | 不注册的工具名。**与 CLI 共用**，本应用界面上的开关在 `settings.json` |

### 其它段

- `[reasoning]`：`effort`（`none` / `low` / `medium` / `high` / `xhigh` / `max`）、
  `show_thinking`（流式渲染思考，默认 true）。
- `[skills]`：`enabled`（默认 true）。关了之后 `~/.carter/skills` 与项目级技能都不加载，
  连 `skill` 工具也不注册。
- `[mcp.servers.<名>]`：`enabled`（默认 true，false = 配置留着但不连）、`transport`
  （`stdio` / `http`）；stdio 用 `command` + `args` + `env`，http 用 `url` + `headers`。
- `[env]`：启动时设置的环境变量（如 `http_proxy`）。
- `[debug]`：`log_requests`（把 LLM 请求 / 响应写到 `~/.carter/debug/llm_log/`）、
  `llm_log_dir`。
- `[[hooks]]`：生命周期钩子（`event` / `command` / `timeout_secs` / `match` / `enabled`）。
  这一段是**数组表**，`config_set` 写不进去；要改就用 `edit_file` 定点改，然后 `reload`。

## 硬规矩

1. **不要整份重写 `settings.json`。** 它解析失败时应用会**静默**回落默认值 ——
   用户那边就是「所有设置忽然恢复出厂」，而你不会收到任何错误。用 `set`。
   确实要手改：先 `read_file` 全文，只改一个键，其余一个字符都不要动。
2. **不要整份重写 `config.toml`。** `api_key = "${KEY}"` 是**字面量**，`Config::load`
   才做插值 —— 整份重写会把环境变量引用换成插值后的**明文密钥**写回磁盘。
   用 `config_set` 或 `edit_file` 定点改。
3. **不要把 `${ENV}` 展开成明文**，也不要在回复里复述任何密钥。`show` 里的 `***`
   是打码，不是真值，别原样写回。
4. **不要改用户没要求的东西。** 一次一小步：改一项、看一眼结果、再改下一项。
5. 写值之前先确认它在「可选值」里；报错会列出可用的名字，照着改。
6. 配置写坏时用 `reload` 会得到明确报错（写 `config_set` 时还会自动还原），
   不要靠重启应用碰运气。

## 设置页地图（用户贴截图时用）

| 分组 → 页面 | 管的东西 |
| --- | --- |
| 接入 → 渠道 | `config.toml` 的 `[providers.*]`：kind、base_url、api_key、模型清单 |
| 接入 → 模型 | `agent.model` / `agent.fast_model` 与每个渠道的模型 |
| 接入 → 场景模型 | `settings.json` 的 `scene_models` + 助理设置的 work / eval 模型 |
| 接入 → 连接器 | IM 连接器（lark / 钉钉等）的安装与登录**状态**。不是配置文件字段，是围绕 CLI 的探测 |
| 接入 → MCP | `config.toml` 的 `[mcp.servers.*]` |
| 能力 → 助理 | 助理设置（`assistant.json`）：观察源、接单规则、同时跑几张、工作约定、两个模型 |
| 能力 → 工具 | `settings.json` 的 `disabled_tools` + `cua_auto_approve`（按程序授权也在这一页） |
| 能力 → 技能 | `skill_roots` / `ignored_skills` + 各技能目录的启停 |
| 能力 → 定时任务 | `schedules.json`（`schedule` 工具与界面同写一份） |
| 能力 → 工单判定 | `decision_base_url` / `decision_model` / `decision_api_key` / `decision_proxy_*` |
| 能力 → 语音与文档 | `stt_*` / `tool_api_*` / `tts_*` / `ocr_enabled` |
| 记录 → 变更 | `changes_ignore` / `changes_tools_only` |
| 记录 → 其它页 | 会话、记忆、日记、档案、报文、用量：**数据视图**，不是设置 |
| 应用 → 扩展 | `quick_actions` |
| 应用 → 网络 | `proxy_*` / 各接口代理 / `github_accel` / `model_sources` |
| 应用 → 外观 | `theme` / `locale` / `conversation_mode` / `progress_nudge` / `sidebar_width` / `auto_check_update` |
| 应用 → 关于 | 版本、更新、数据目录、日志位置 |

截图上出现的中文名 → 键名的对应就看上表和前面的字段表。用户说「这里灰的 / 不可用」
通常是因为前置条件没配（密钥空、地址空、`[skills].enabled = false`），见下一节。

## 什么时候生效

- `settings.json`：大部分项在**下一条消息**开始时重新读（会话每轮开头刷新设置），
  所以改完不用重启应用。主题、语言、侧栏这类界面项立刻跟着界面刷新。
  工具开关、技能扫描路径影响的是**下一轮的工具池**。
- `config.toml`：`config_set` / `reload` 写回后立刻热重载；已经在跑的会话在下一轮
  开头换成新配置。**默认模型只影响新会话**，已有会话接着用它自己的模型。
- `[skills].enabled`：下一轮起生效。
- 一般**不需要重启应用**。真的要求重启时，如实告诉用户是哪一个设置要求重启。

## 排查清单

- **「没有可用模型 / 请先配置模型」**：`show` 看 `providers` 是否为空、`agent.model`
  是否指向一个存在的 `渠道/模型`、该渠道 `api_key_set` 是否为真。空配置的首次安装
  只会有一个空起步渠道，模型与密钥要用户自己填。
- **401 / 403**：`api_key` 错、过期、或与 `kind` 不匹配（把 Anthropic key 配在
  OpenAI 兼容渠道上）。也可能是中转站要求额外 `headers` 或不同的 `base_url`（末尾
  `/v1` 与 `/v1/` 的差别在这类网关上很常见）。
- **连不上 / 超时**：先看 `proxy_mode`（`system` 在终端里配了代理、桌面应用未必读得到
  同一份），再看 `base_url` 是否可达。`direct` 是「连系统代理也不看」。
- **模型列表里找不到某个模型**：模型目录是 models.dev 的快照 + 缓存；自建渠道用
  `meta` 指向一个已知条目、`api_name` 写真实模型名，或者加 `model_sources` 镜像。
- **技能没出现**：`[skills].enabled`；目录名与 frontmatter 的 `name` 不一致；文件不是
  `<根>/<名字>/SKILL.md`；被 `ignored_skills` 忽略；被项目级同名技能遮蔽
  （项目优先）。停用的技能在 `skills.disabled/` 里。
- **工具不见了**：两份开关都要看 —— `settings.json` 的 `disabled_tools` 与
  `config.toml` 的 `agent.disabled_tools`。
- **麦克风按钮不出现**：`stt_base_url` 为空，或 `stt_dialect = deepseek` 时
  `tool_api_*` 没配。
- **朗读 / 文档入口不出现**：`tool_api_base_url` 与 `tool_api_key` 必须都有值
  （这是总开关），再看 `tts_enabled` / `ocr_enabled`。
- **MCP 连不上**：stdio 看 `command` 是否在 PATH 上、`args` 与 `env`；http 看 `url`
  与 `headers`。临时排障把 `enabled = false`，别删整段。
- **应用起不来 / 配置疑似坏了**：`config.toml` 语法错；看 `~/.carter-app/app.log`。

## 数据与日志在哪

- 设置：`~/.carter-app/settings.json`、`~/.carter/config.toml`
- 日志：`~/.carter-app/app.log`
- 助理 / 定时任务：`~/.carter-app/assistant.json`、`~/.carter-app/schedules.json`
- 会话记录：`~/.carter/projects/<项目>/…`（与 CLI 共用）
- 长期记忆与日记：`~/.carter-app/memory/`、`~/.carter-app/diary/`
- 技能：`~/.carter/skills/`（用户级）、`<项目>/.carter/skills/`（项目级）

## 回复方式

- 一两句话：改了哪几项、从什么改成什么、什么时候生效。
- 用户问的是截图里的某一项时，**同时给出界面名和文件键名**（如「工具页的『电脑操作
  免确认』= `cua_auto_approve`」），这样下次他自己也能找到。
- 用户的诉求没说清楚（比如「让模型快点」可能是换模型、也可能是调推理强度），先
  `show` 看一眼现状，再问一句，别一次改一片。
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!(
            "carter-host-skill-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// 第一次是建，第二次什么都不写 —— 每次启动都覆写会把用户改过的内容冲掉。
    #[test]
    fn installing_is_idempotent() {
        let root = tmp_dir("install");
        let first = install_at(&root).unwrap();
        assert_eq!(first.as_deref(), Some(NAME));

        let path = root.join(NAME).join("SKILL.md");
        assert!(path.is_file());
        let second = install_at(&root).unwrap();
        assert_eq!(second, None);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 用户把版本标记删掉（改成了自己的版本）：不再覆盖。
    #[test]
    fn a_user_edited_copy_is_left_alone() {
        let root = tmp_dir("edited");
        let dir = root.join(NAME);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("SKILL.md"), "# 我自己写的\n").unwrap();

        assert_eq!(install_at(&root).unwrap(), None);
        let text = std::fs::read_to_string(dir.join("SKILL.md")).unwrap();
        assert_eq!(text, "# 我自己写的\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 旧版本（带更小的版本号）要升级。
    #[test]
    fn an_older_version_is_upgraded() {
        let root = tmp_dir("upgrade");
        let dir = root.join(NAME);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("SKILL.md"),
            "---\nname: carter-settings\n---\n<!-- carter-skill-version: 0 -->\n旧内容\n",
        )
        .unwrap();

        let written = install_at(&root).unwrap();
        assert!(written.unwrap().contains("v0"));
        let text = std::fs::read_to_string(dir.join("SKILL.md")).unwrap();
        assert!(text.contains("carter_settings"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 正文里的关键事实：给模型看的工具名、两个文件路径、版本标记都在。
    #[test]
    fn the_body_states_the_tool_and_both_paths() {
        assert!(CARTER_SETTINGS.contains("<!-- carter-skill-version:"));
        assert!(CARTER_SETTINGS.contains("carter_settings"));
        assert!(CARTER_SETTINGS.contains("~/.carter-app/settings.json"));
        assert!(CARTER_SETTINGS.contains("~/.carter/config.toml"));
    }
}
