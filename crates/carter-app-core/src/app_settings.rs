//! 应用私有的界面设置。
//!
//! 与 `carter::config::Config`（`~/.carter/config.toml`）分开存，因为这里的东西
//! **carter CLI 不认**。
//!
//! 最典型的是工具开关：carter 0.1.4 的 `ToolRegistry` 是「全部常开」，
//! `Config` 里也没有任何开关字段。本应用在装配工具池之后自己按这份名单过滤一遍，
//! 于是「关掉 bash」只对本应用生效。界面上必须把这句话说出来 —— 悄悄只做一半，
//! 用户以为 CLI 也关掉了，是比不提供这个功能更坏的结果。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::paths;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// `system` | `light` | `dark`。
    pub theme: String,
    /// 界面语言：`zh`（默认）| `en`。
    ///
    /// 只影响本应用的界面文案，不改模型提示词与会话内容 —— 换语言不该改变
    /// 已经发生过的事实。词典在前端（`src/lib/i18n.ts`），后端只存这个偏好。
    pub locale: String,
    /// 不注册给模型的本地工具名。空 = 全部启用。
    pub disabled_tools: Vec<String>,
    /// 侧栏宽度（像素）。
    pub sidebar_width: u32,
    /// 对话主区的呈现密度：`detailed`（默认）| `compact`。
    ///
    /// 只影响界面，不改变发给模型的东西 —— 精简模式下工具照常执行，只是中间过程
    /// 在对话里折成一条可展开的摘要。随时可切，来回切不碰历史。
    pub conversation_mode: String,
    /// 连续多轮只调工具、没有正文时，往下一次请求里补一句「说说进展」的提醒。
    /// 默认开。
    ///
    /// 关它的理由通常是模型而不是偏好：有的模型不支持同一条响应里既有正文又有
    /// 工具调用，收到这句只能二选一 —— 要么停下来先说完（任务被打断），要么干脆
    /// 无视。这两种结果都比没有提醒更糟，所以必须让用户能关掉。
    ///
    /// 关闭之后连**计数**也不做：不注入、不弹提示，行为与这个功能不存在时一致。
    pub progress_nudge: bool,
    /// 电脑操作：不再逐个询问，直接允许所有程序。
    ///
    /// 关着（默认）时，第一次碰某个程序会弹一次「允许吗」，答过就记住 —— 记的是
    /// 程序本身（可执行文件路径），不是窗口句柄。打开它等于一次放行所有程序，
    /// 而且**不写授权表**：关掉之后立刻恢复逐个询问的状态。
    pub cua_auto_approve: bool,
    /// 额外的技能扫描**父目录**（规范化后的绝对路径）。
    ///
    /// 技能从 `~/.carter/skills` 与这些目录**取并集**，本地优先。加进来的典型是
    /// Claude Code（`~/.claude/skills`）与 Codex（`~/.codex/skills`）的默认位置。
    ///
    /// 存**绝对路径**而不是 `~` 原文：展开发生在「加入」那一刻，之后这个字符串
    /// 就是纯粹的数据，不需要在读的每一处都记得展开一次（漏一处就是「路径明明对、
    /// 技能却不见了」）。
    pub skill_roots: Vec<String>,
    /// 按名字忽略的技能。**只作用于外部扫描路径**。
    ///
    /// 为什么不能拿它管本地技能：本地技能已经有自己的开关机制（目录在
    /// `skills/` 与 `skills.disabled/` 之间搬，文件管理器里看得见）。两套机制混在
    /// 一起，就会出现「文件明明在 `~/.carter/skills/pdf/`、技能却不加载」这种隐形
    /// 状态 —— 那正是 `skills/mod.rs` 模块头一直在骂的那类错误。
    ///
    /// 为什么需要它：外部技能目录属于别的工具（改不得、也删不得），而并集会把那边
    /// 的技能一次性全塞进每一轮请求的系统提示。想挑几个用，就只有「按名字忽略」
    /// 这一条路可走。
    pub ignored_skills: Vec<String>,
    /// 变更条清单额外忽略的规则，每条一个 glob，**相对会话 cwd**。
    ///
    /// 内置的 `.git` / `node_modules` / `target` 等固定规则不在这里 —— 那些是
    /// 绝大多数项目都成立的噪音，不该要求每个人手写一遍。这里只放「这个项目
    /// 特有的、不想看见的产物」。
    ///
    /// 写法与 `.gitignore` 类似：含 `/` 的按相对路径匹配（`dist/**`），
    /// 不含 `/` 的按任意层级的名字匹配（`*.log`、`__generated__`）。后向
    /// 兼容：旧文件没有这个字段时就是空列表。
    pub changes_ignore: Vec<String>,
    /// 变更条只统计 `write_file` / `edit_file` 动过的文件。默认关。
    ///
    /// 关着时清单以文件系统监听为准：bash、脚本、子进程的写入都算，代价是
    /// 分不出「谁改的」，只能标成「变更」。打开之后只用工具调用 —— 那些调用
    /// 明确说了是哪个文件、用哪个工具改的，标成「写入 / 修改」；子 agent 的调用
    /// 同样算（记录层一份，见 `changes::ToolEdits`）。适合工作目录里常有构建、
    /// 格式化等无关写入、又不想逐条写忽略规则的时候。
    pub changes_tools_only: bool,
    /// 全局昵称：第一次加入某个团队时预填的称呼（每个团队里仍可各自改）。
    ///
    /// 空 = 还没设过，加入时退回 git 的 `user.name`。存在应用设置而不是 git 配置里：
    /// git 的 `user.name` 进的是每一条提交，很多人那里写的是拼音或工号，不一定是
    /// 想在团队里被叫的名字。
    pub nickname: String,
    /// 从 GitHub 下载时允许走加速站（`gh-proxy.com` 等）。默认开 —— 关掉的话
    /// 连接器安装、团队同步、更新在连不上 GitHub 的网络里都会失败。
    pub github_accel: bool,
    /// 应用默认代理：`system` | `direct` | `custom`。见 `proxy` 模块。
    ///
    /// 默认 `system`：终端里或系统设置里已经配了代理的人，装完就能用 —— 这也是
    /// 浏览器等主流软件的口径。渠道、语音、朗读、文档识别、判定都可以各自覆盖。
    ///
    /// 字段级 `#[serde(default)]` 是有意的：老设置文件里没有这个键，读出来是空串，
    /// 由 [`AppSettings::normalize`] 从旧的 `http_proxy` 迁移。
    #[serde(default)]
    pub proxy_mode: String,
    /// 指定代理的地址（`proxy_mode = "custom"` 时）。省略协议按 `http://` 处理。
    pub proxy_url: String,
    /// 语音转写（OpenAI 兼容那条线）的代理：`inherit` | `system` | `direct` | `custom`。
    pub stt_proxy_mode: String,
    pub stt_proxy_url: String,
    /// 工具接口（朗读 / 文档识别 / DeepSeek 转写）的代理。
    pub tool_proxy_mode: String,
    pub tool_proxy_url: String,
    /// Jev 工单判定的代理。
    pub decision_proxy_mode: String,
    pub decision_proxy_url: String,
    /// 旧版本的单一代理输入框（空 = 直连）。
    ///
    /// 只用于读旧设置：加载时迁移进 `proxy_mode` / `proxy_url`，保存后不再写这个键。
    #[serde(default, skip_serializing)]
    pub http_proxy: String,
    /// models.dev 目录的额外源（多行，每行一个完整 URL）。会排在内置源之后试，
    /// 适合自建镜像；留空就是内置的那几个。
    pub model_sources: String,
    /// 启动后自动去 GitHub Release 查一次新版本（见 `update` 模块）。默认开。
    ///
    /// 关掉之后只剩「设置 → 关于 → 检查更新」这一个手动入口 —— 有些网络
    /// 环境里每次启动都查一遍既慢又多一次失败日志。
    pub auto_check_update: bool,
    /// 语音转文字的接口地址，OpenAI 兼容的 `POST …/audio/transcriptions`。
    ///
    /// 空 = 没开这个功能，输入框上不出现麦克风按钮。音频**只发给这个地址**，
    /// 不会经过本应用的任何中转 —— 界面上要把这句话写在配置旁边。
    pub stt_base_url: String,
    /// 转写用的模型名（如 `whisper-1`、`gpt-4o-mini-transcribe`）。
    pub stt_model: String,
    /// 转写接口的密钥。留空表示不需要（本地服务常常如此）。
    pub stt_api_key: String,
    /// 语音转文字走哪条线：`openai`（默认，OpenAI 兼容的 `…/audio/transcriptions`）
    /// 或 `deepseek`（官方 `…/v1/tools/asr`）。
    ///
    /// 选 `deepseek` 时上面三个 `stt_*` 字段不再使用，改读工具接口那块（见下）——
    /// 同一把 DeepSeek key 同时管转写、朗读、文档识别，没必要让人填两遍。
    pub stt_dialect: String,
    /// 工具接口（DeepSeek 的 `/v1/tools/*`）的地址。朗读、文档识别共用这一个入口，
    /// 语音转文字选 `deepseek` 时也用它。
    ///
    /// 与「渠道」分开存，不是重复配置：渠道描述的是**对话用的模型**（线协议 + 模型名），
    /// 而这三个端点没有模型名、路径也不在 `/v1/chat` 下；而且用户完全可能用第三方
    /// 网关跑 DeepSeek 对话，那种网关未必转发 `/v1/tools/*`。
    pub tool_api_base_url: String,
    /// 工具接口的密钥。三个能力共用一把；空 = 这三项都没开。
    pub tool_api_key: String,
    /// 朗读音色：`stella`（海星，女声）| `tide`（暗潮，男声）。
    pub tts_voice: String,
    /// 回答下面的「朗读」按钮是否出现。配了工具接口才生效。
    pub tts_enabled: bool,
    /// 输入框里的「文档」入口是否出现（PDF / Word / PPT / 图片先识别成文字再发）。
    /// 配了工具接口才生效。
    pub ocr_enabled: bool,
    /// Jev 决策模型的接口地址（`POST …/v1/decisions`）。空 = 没配，判定页会提示。
    ///
    /// 与语音转写同为「用户自己配的外部接口」：转弯写在页面上，不经过本应用中转。
    pub decision_base_url: String,
    /// Jev 的模型名。默认 `decision-model-preview`。
    pub decision_model: String,
    /// Jev 接口的密钥。留空表示不需要（本地服务常常如此）。
    pub decision_api_key: String,
    /// 用户自定义的快捷动作：命令面板里多出这几条，选中就把 `prompt` 填进输入框。
    ///
    /// 这是不给插件执行代码的那条扩展路径：一句话 + 一段提示词，用户能看懂、
    /// 能改，也不会因为装了个动作就把整台机器交出去。
    pub quick_actions: Vec<QuickAction>,
    /// 场景模型的覆盖：场景 id → `渠道/模型`。只放本应用独有的那几个场景
    /// （助理对话、压缩、标题、记忆候选、记忆整理），见 `scene_models` 模块。
    /// 缺省空 = 全部走回落链。
    pub scene_models: std::collections::BTreeMap<String, String>,
}

/// 一条自定义快捷动作。`title` 显示在命令面板里，`prompt` 填进输入框。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickAction {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub prompt: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            locale: "zh".into(),
            disabled_tools: Vec::new(),
            sidebar_width: 260,
            conversation_mode: "detailed".into(),
            progress_nudge: true,
            cua_auto_approve: false,
            skill_roots: Vec::new(),
            ignored_skills: Vec::new(),
            changes_ignore: Vec::new(),
            changes_tools_only: false,
            nickname: String::new(),
            github_accel: true,
            proxy_mode: crate::proxy::SYSTEM.into(),
            proxy_url: String::new(),
            stt_proxy_mode: crate::proxy::INHERIT.into(),
            stt_proxy_url: String::new(),
            tool_proxy_mode: crate::proxy::INHERIT.into(),
            tool_proxy_url: String::new(),
            decision_proxy_mode: crate::proxy::INHERIT.into(),
            decision_proxy_url: String::new(),
            http_proxy: String::new(),
            model_sources: String::new(),
            auto_check_update: true,
            stt_base_url: String::new(),
            stt_model: "whisper-1".into(),
            stt_api_key: String::new(),
            stt_dialect: "openai".into(),
            // 地址先填好：新用户只需要粘一把 key，剩下三项就能用。
            tool_api_base_url: "https://api.deepseek.com".into(),
            tool_api_key: String::new(),
            tts_voice: "stella".into(),
            tts_enabled: true,
            ocr_enabled: true,
            decision_base_url: String::new(),
            decision_model: crate::assistant::decision::DEFAULT_MODEL.into(),
            decision_api_key: String::new(),
            quick_actions: Vec::new(),
            scene_models: Default::default(),
        }
    }
}

impl AppSettings {
    pub fn path() -> PathBuf {
        paths::settings_path()
    }

    /// 读设置。文件不存在、或内容坏了，都回落默认值而不是报错 ——
    /// 一份坏掉的界面配置不该让应用起不来。
    pub fn load() -> Self {
        Self::load_from(&Self::path())
    }

    /// 指定路径读取。测试用 —— 否则每个测试都要改进程级环境变量，
    /// 而并行跑测试时那是共享状态，会互相打架。
    pub fn load_from(path: &std::path::Path) -> Self {
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        Self::from_json(&raw)
    }

    /// 解析 + 迁移。`{}` 与老文件都从同一条路进来，保证「缺什么补什么」只有一份规则。
    fn from_json(raw: &str) -> Self {
        let mut s: Self = serde_json::from_str(raw).unwrap_or_default();
        s.normalize();
        s
    }

    /// 老设置文件迁移。
    ///
    /// 0.4 之前只有一个 `http_proxy` 输入框（空 = 直连）。读出来时若新字段还是空的，
    /// 就把它当成「指定代理」；没有它就落成「跟随系统代理」—— 那是新版的默认口径。
    fn normalize(&mut self) {
        if self.proxy_mode.trim().is_empty() {
            let old = self.http_proxy.trim().to_string();
            self.proxy_mode = if old.is_empty() {
                crate::proxy::SYSTEM.into()
            } else {
                crate::proxy::CUSTOM.into()
            };
            if !old.is_empty() && self.proxy_url.trim().is_empty() {
                self.proxy_url = old;
            }
        }
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_to(&Self::path())
    }

    /// 原子写盘：先写同目录的临时文件再改名。
    ///
    /// 直接 `write` 的话，写到一半崩溃 / 断电会留下**半份 JSON**，而
    /// [`Self::load_from`] 遇到解析失败是**静默回落默认值**的 —— 用户那边就是
    /// 「所有设置忽然变回出厂状态」。临时文件与目标同目录，改名在同一个文件系统里
    /// 是原子的，盘上要么是旧文件、要么是完整的新文件。
    pub fn save_to(&self, path: &std::path::Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("建目录失败：{e}"))?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json).map_err(|e| format!("写 {} 失败：{e}", tmp.display()))?;
        std::fs::rename(&tmp, path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("写 {} 失败：{e}", path.display())
        })
    }

    /// 只改给出的一部分键，其余原样保留；返回真正变了的键名（按给出顺序）。
    ///
    /// 这条路径是给**模型**用的（`carter_settings` 工具）。为什么不让它直接改文件：
    ///
    /// * [`Self::load_from`] 解析失败时回落默认值是静默的，一个手滑的 JSON 语法
    ///   错误就会让用户所有设置「看起来被重置」，而模型那边只会说「改好了」。
    /// * 手写整份 JSON 时漏掉一个键，`serde(default)` 会把它补成默认值 —— 同样是
    ///   静默的。只合并顶层键、其余从盘上读到的现值出发，漏写不会发生。
    /// * 类型错误（`"theme": true`）在对话框里没人会去核对，必须在这里挡住。
    ///
    /// 任何一步失败都**不碰原文件**：`self` 只在全部校验通过之后才被覆盖。
    pub fn patch(&mut self, patch: serde_json::Value) -> Result<Vec<String>, String> {
        let serde_json::Value::Object(given) = patch else {
            return Err("patch 必须是一个 JSON 对象，例如 {\"theme\":\"light\"}".into());
        };
        let known = self.known_keys();
        let mut unknown: Vec<&str> = given
            .keys()
            .filter(|k| !known.iter().any(|n| n == *k))
            .map(String::as_str)
            .collect();
        if !unknown.is_empty() {
            unknown.sort_unstable();
            return Err(format!(
                "不认识的设置项：{}。一次一小步，键名照 settings.json 里的写。",
                unknown.join("、")
            ));
        }

        let mut current = serde_json::to_value(&*self).map_err(|e| e.to_string())?;
        let map = current
            .as_object_mut()
            .ok_or_else(|| "设置本身不是 JSON 对象".to_string())?;
        let mut changed = Vec::new();
        for (key, value) in given {
            if map.get(&key) == Some(&value) {
                continue;
            }
            map.insert(key.clone(), value);
            changed.push(key);
        }
        if changed.is_empty() {
            return Ok(changed);
        }

        let next: Self =
            serde_json::from_value(current).map_err(|e| format!("设置的取值不对：{e}"))?;
        next.validate(&changed)?;
        *self = next;
        Ok(changed)
    }

    /// 把若干项恢复成默认值，返回真正变了的键名。
    pub fn reset(&mut self, keys: &[String]) -> Result<Vec<String>, String> {
        let defaults = serde_json::to_value(Self::default()).map_err(|e| e.to_string())?;
        let known = self.known_keys();
        let mut patch = serde_json::Map::new();
        for key in keys {
            if !known.iter().any(|n| n == key) {
                return Err(format!("不认识的设置项：{key}"));
            }
            let value = defaults
                .get(key)
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            patch.insert(key.clone(), value);
        }
        self.patch(serde_json::Value::Object(patch))
    }

    /// 当前这份设置认识哪些键 —— 由序列化自己给出，不手抄一份名单。
    fn known_keys(&self) -> Vec<String> {
        serde_json::to_value(Self::default())
            .ok()
            .and_then(|v| v.as_object().map(|m| m.keys().cloned().collect()))
            .unwrap_or_default()
    }

    /// 语义校验：类型对了但值不合法（`"theme": "purple"`）同样要挡住。
    ///
    /// 只看**这一次改过**的键。整份设置一起校验的话，盘上某个旧字段取值不合法
    /// （手改过、或来自更早的版本）会把「改主题」这种无关的请求也一起挡掉。
    ///
    /// 这一层只拒绝**运行期会出错的**取值。留空、留旧值都不拦 —— 设置文件允许
    /// 「还没配」，只有拼错的枚举与格式不对的引用才是错误。
    fn validate(&self, changed: &[String]) -> Result<(), String> {
        use crate::proxy;
        let touched = |key: &str| changed.iter().any(|c| c == key);
        if touched("theme") {
            one_of("theme", &self.theme, &["system", "light", "dark"])?;
        }
        if touched("locale") {
            one_of("locale", &self.locale, &["zh", "en"])?;
        }
        if touched("conversation_mode") {
            one_of(
                "conversation_mode",
                &self.conversation_mode,
                &["detailed", "compact"],
            )?;
        }
        if touched("proxy_mode") {
            one_of(
                "proxy_mode",
                &self.proxy_mode,
                &[proxy::SYSTEM, proxy::DIRECT, proxy::CUSTOM],
            )?;
        }
        for key in ["stt_proxy_mode", "tool_proxy_mode", "decision_proxy_mode"] {
            if !touched(key) {
                continue;
            }
            let value = match key {
                "stt_proxy_mode" => &self.stt_proxy_mode,
                "tool_proxy_mode" => &self.tool_proxy_mode,
                _ => &self.decision_proxy_mode,
            };
            one_of(
                key,
                value,
                &[proxy::INHERIT, proxy::SYSTEM, proxy::DIRECT, proxy::CUSTOM],
            )?;
        }
        if touched("stt_dialect") {
            one_of("stt_dialect", &self.stt_dialect, &["openai", "deepseek"])?;
        }
        if touched("tts_voice") {
            one_of("tts_voice", &self.tts_voice, &["stella", "tide"])?;
        }
        if touched("scene_models") {
            for (scene, model) in &self.scene_models {
                if crate::scene_models::Scene::from_id(scene).is_none() {
                    return Err(format!(
                        "`scene_models` 里没有 `{scene}` 这个场景（可用：{}）",
                        crate::scene_models::Scene::ALL
                            .iter()
                            .map(|s| s.id())
                            .collect::<Vec<_>>()
                            .join("、")
                    ));
                }
                if !model.trim().is_empty()
                    && !matches!(model.as_str(), "@main" | "@fast")
                    && !model.contains('/')
                {
                    return Err(format!(
                        "`scene_models.{scene}` 要写 `渠道/模型`（如 `ws/sonnet`）、`@main` 或 `@fast`，现在是 `{model}`"
                    ));
                }
            }
        }
        Ok(())
    }

    /// 某个工具是否启用。
    pub fn tool_enabled(&self, name: &str) -> bool {
        !self.disabled_tools.iter().any(|d| d == name)
    }

    /// 工具接口配好了没有（地址与密钥都在）。
    ///
    /// 这是朗读与文档识别的总开关：**没配就连入口都不出现**，比给一个点下去
    /// 只会报错的按钮好。
    pub fn tools_ready(&self) -> bool {
        !self.tool_api_base_url.trim().is_empty() && !self.tool_api_key.trim().is_empty()
    }

    /// 朗读可用：工具接口配好，且这一项没被单独关掉。
    pub fn tts_ready(&self) -> bool {
        self.tts_enabled && self.tools_ready()
    }

    /// 文档识别可用。
    pub fn ocr_ready(&self) -> bool {
        self.ocr_enabled && self.tools_ready()
    }

    /// 用户在设置里选的网络偏好。
    pub fn net_prefs(&self) -> crate::net::NetPrefs {
        crate::net::NetPrefs::from_parts(self.github_accel, self.proxy_resolved())
    }

    /// 应用默认代理（已把「跟随上一级」归一成「跟随系统代理」）。
    pub fn proxy_setting(&self) -> crate::proxy::Setting {
        crate::proxy::Setting::from_raw(&self.proxy_mode, &self.proxy_url).global()
    }

    /// 应用默认代理合成之后的结果。渠道没单独设置时就用它。
    pub fn proxy_resolved(&self) -> crate::proxy::Resolved {
        self.proxy_setting().resolved()
    }

    /// 语音转写（OpenAI 兼容那条线）自己的代理设置。
    ///
    /// 选 DeepSeek 方言时不看它 —— 那是工具接口那一条，见 [`Self::tool_proxy_setting`]。
    pub fn stt_proxy_setting(&self) -> crate::proxy::Setting {
        crate::proxy::Setting::from_raw(&self.stt_proxy_mode, &self.stt_proxy_url)
    }

    /// 工具接口（朗读 / 文档识别 / DeepSeek 转写）自己的代理设置。
    pub fn tool_proxy_setting(&self) -> crate::proxy::Setting {
        crate::proxy::Setting::from_raw(&self.tool_proxy_mode, &self.tool_proxy_url)
    }

    /// 工具接口实际用的代理。
    pub fn tool_proxy_resolved(&self) -> crate::proxy::Resolved {
        crate::proxy::resolve(&self.tool_proxy_setting(), &self.proxy_setting())
    }

    /// Jev 工单判定自己的代理设置 / 实际用的代理。
    pub fn decision_proxy_setting(&self) -> crate::proxy::Setting {
        crate::proxy::Setting::from_raw(&self.decision_proxy_mode, &self.decision_proxy_url)
    }

    pub fn decision_proxy_resolved(&self) -> crate::proxy::Resolved {
        crate::proxy::resolve(&self.decision_proxy_setting(), &self.proxy_setting())
    }

    /// 完全离线的开关（排障 / 内网部署用）：`CARTER_NO_NETWORK=1` 时不主动去外网
    /// 拉目录，只用缓存或内置快照。默认值 = 允许联网。
    pub fn network_ok(&self) -> bool {
        !matches!(
            std::env::var("CARTER_NO_NETWORK").as_deref(),
            Ok("1" | "true" | "on" | "yes")
        )
    }

    /// models.dev 的候选源：内置的（官方接口 + 镜像），再追加用户自己填的。
    ///
    /// 用户填的在**后面**：他写的有可能是自建镜像，比内置的慢或过期，但它
    /// 进了列表就说明他希望被用到 —— 内置的那几条全失败时它就是兜底。
    pub fn model_source_urls(&self) -> Vec<String> {
        let mut out: Vec<String> = crate::net::MODEL_SOURCES
            .iter()
            .map(|s| s.to_string())
            .collect();
        for line in self.model_sources.lines() {
            let url = line.trim();
            if !url.is_empty() && !out.iter().any(|u| u == url) {
                out.push(url.to_string());
            }
        }
        out
    }

    /// 额外的技能扫描根，按加入顺序（= 优先级）。
    pub fn skill_root_paths(&self) -> Vec<PathBuf> {
        self.skill_roots.iter().map(PathBuf::from).collect()
    }

    /// 这个（外部）技能名是否被忽略。
    ///
    /// 大小写敏感：技能名来自 SKILL.md 的 frontmatter，是作者写定的标识，不是路径。
    pub fn skill_ignored(&self, name: &str) -> bool {
        self.ignored_skills.iter().any(|n| n == name)
    }

    /// 记下 / 撤销「忽略这个外部技能名」。返回是否真的改动了。
    ///
    /// 用 `retain` + `push` 而不是 toggle：调用方传来的是**目标状态**，重复调用
    /// （界面重复点、并发写）必须是幂等的。
    pub fn set_skill_ignored(&mut self, name: &str, ignored: bool) -> bool {
        let had = self.skill_ignored(name);
        if ignored == had {
            return false;
        }
        if ignored {
            self.ignored_skills.push(name.to_string());
        } else {
            self.ignored_skills.retain(|n| n != name);
        }
        true
    }
}

/// 枚举型字段的取值检查。报错里直接列出可选值 —— 模型的下一步就是照它重写一遍。
fn one_of(key: &str, value: &str, allowed: &[&str]) -> Result<(), String> {
    if allowed.contains(&value) {
        return Ok(());
    }
    Err(format!(
        "`{key}` 只能是 {} 之一，现在是 `{value}`",
        allowed.join(" / ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 每个测试用自己的临时目录，不碰进程级环境变量 ——
    /// cargo 并行跑测试，共享一个 `CARTER_APP_HOME` 会互相覆盖。
    fn tmp_path(tag: &str) -> PathBuf {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        std::env::temp_dir()
            .join(format!(
                "carter-app-settings-{tag}-{}-{n}",
                std::process::id()
            ))
            .join("settings.json")
    }

    /// `serde(default)` 让**缺字段**的老设置文件也能读进来（新增设置项时不会
    /// 让用户的旧文件变成「坏文件」而回落默认值、把已有关掉）。
    #[test]
    fn missing_fields_fall_back_per_field_not_wholesale() {
        let s: AppSettings = serde_json::from_str(r#"{"theme":"light"}"#).unwrap();
        assert_eq!(s.theme, "light");
        assert_eq!(s.sidebar_width, 260, "没写的字段取默认值");
        assert_eq!(
            s.conversation_mode, "detailed",
            "新增的呈现密度字段要能缺省"
        );
        assert!(s.disabled_tools.is_empty());
        assert!(s.skill_roots.is_empty(), "新增的扫描路径字段要能缺省");
        assert!(s.ignored_skills.is_empty());
        assert!(s.progress_nudge, "老设置文件里没有这条，默认开");
    }

    /// 忽略名单按**目标状态**写，重复调用幂等 —— 界面重复点、或者别的页面
    /// 并发写的时候，不能把同一个名字塞进去两次。
    #[test]
    fn ignoring_a_skill_is_idempotent_and_reversible() {
        let mut s = AppSettings::default();
        assert!(s.set_skill_ignored("pdf", true));
        assert!(!s.set_skill_ignored("pdf", true), "第二次不该算改动");
        assert_eq!(s.ignored_skills, vec!["pdf".to_string()]);
        assert!(s.skill_ignored("pdf"));

        assert!(s.set_skill_ignored("pdf", false));
        assert!(!s.set_skill_ignored("pdf", false));
        assert!(!s.skill_ignored("pdf"));
        assert!(s.ignored_skills.is_empty());
    }

    #[test]
    fn skill_root_paths_keeps_the_configured_order() {
        let s = AppSettings {
            skill_roots: vec!["C:\\a".into(), "C:\\b".into()],
            ..Default::default()
        };
        assert_eq!(
            s.skill_root_paths(),
            vec![PathBuf::from("C:\\a"), PathBuf::from("C:\\b")],
            "顺序就是优先级，不能被重排"
        );
    }

    #[test]
    fn tool_enabled_is_the_negation_of_the_disabled_list() {
        let s = AppSettings {
            disabled_tools: vec!["bash".into(), "write_file".into()],
            ..Default::default()
        };
        assert!(!s.tool_enabled("bash"));
        assert!(!s.tool_enabled("write_file"));
        assert!(s.tool_enabled("read_file"));
    }

    /// 三个工具能力共用一把 key：**没有 key 就整块关掉**（按钮不出现），
    /// 有 key 时各自还能被单独关。
    #[test]
    fn tool_capabilities_need_a_key_and_respect_their_own_switch() {
        let mut s = AppSettings::default();
        // 地址默认已经填好，但没 key —— 三项都不该亮。
        assert!(!s.tools_ready());
        assert!(!s.tts_ready());
        assert!(!s.ocr_ready());

        s.tool_api_key = "sk-ds".into();
        assert!(s.tools_ready());
        assert!(s.tts_ready());
        assert!(s.ocr_ready());

        s.tts_enabled = false;
        assert!(!s.tts_ready(), "关掉朗读不该连带关掉文档识别");
        assert!(s.ocr_ready());

        // 地址被清空时 key 也不足以点亮。
        s.tool_api_base_url = "  ".into();
        assert!(!s.tools_ready());
        assert!(!s.ocr_ready());
    }

    #[test]
    fn save_then_load_round_trips() {
        let path = tmp_path("roundtrip");
        let s = AppSettings {
            theme: "light".into(),
            disabled_tools: vec!["bash".into()],
            sidebar_width: 300,
            conversation_mode: "compact".into(),
            progress_nudge: false,
            cua_auto_approve: true,
            skill_roots: vec!["C:\\scans\\claude".into()],
            ignored_skills: vec!["pdf".into()],
            changes_ignore: vec!["*.snap".into()],
            changes_tools_only: true,
            nickname: "徐侨".into(),
            github_accel: false,
            proxy_mode: "custom".into(),
            proxy_url: "http://127.0.0.1:7897".into(),
            stt_proxy_mode: "direct".into(),
            stt_proxy_url: String::new(),
            tool_proxy_mode: "inherit".into(),
            tool_proxy_url: String::new(),
            decision_proxy_mode: "custom".into(),
            decision_proxy_url: "socks5://127.0.0.1:1080".into(),
            http_proxy: String::new(),
            model_sources: "https://mirror.example/models.json\n\n  \nhttps://models.dev/api.json"
                .into(),
            auto_check_update: false,
            scene_models: [("title".to_string(), "p/haiku".to_string())].into(),
            locale: "en".into(),
            stt_base_url: "http://127.0.0.1:8080/v1".into(),
            stt_model: "whisper-1".into(),
            stt_api_key: "sk-test".into(),
            stt_dialect: "deepseek".into(),
            tool_api_base_url: "https://api.deepseek.com".into(),
            tool_api_key: "sk-ds".into(),
            tts_voice: "tide".into(),
            tts_enabled: false,
            ocr_enabled: true,
            decision_base_url: "http://127.0.0.1:8090/v1".into(),
            decision_model: "decision-model-preview".into(),
            decision_api_key: "sk-jev".into(),
            quick_actions: vec![QuickAction {
                title: "审一遍改动".into(),
                prompt: "看我这一轮的改动".into(),
            }],
        };
        s.save_to(&path).unwrap();

        let back = AppSettings::load_from(&path);
        assert_eq!(back.theme, "light");
        assert_eq!(
            back.scene_models.get("title").map(String::as_str),
            Some("p/haiku")
        );
        assert_eq!(back.disabled_tools, vec!["bash".to_string()]);
        assert_eq!(back.sidebar_width, 300);
        assert_eq!(back.conversation_mode, "compact");
        assert_eq!(back.skill_roots, vec!["C:\\scans\\claude".to_string()]);
        assert!(back.skill_ignored("pdf"));
        assert_eq!(back.changes_ignore, vec!["*.snap".to_string()]);
        assert!(back.changes_tools_only, "只统计文件工具这一项要能存回来");
        assert_eq!(back.nickname, "徐侨");
        assert!(!back.github_accel);
        assert_eq!(back.proxy_mode, "custom");
        assert_eq!(back.proxy_url, "http://127.0.0.1:7897");
        assert_eq!(back.stt_proxy_mode, "direct");
        assert_eq!(back.decision_proxy_mode, "custom");
        assert_eq!(back.decision_proxy_url, "socks5://127.0.0.1:1080");
        assert!(!back.auto_check_update);
        assert_eq!(back.stt_dialect, "deepseek");
        assert_eq!(back.tool_api_base_url, "https://api.deepseek.com");
        assert_eq!(back.tool_api_key, "sk-ds");
        assert_eq!(back.tts_voice, "tide");
        assert!(!back.tts_enabled, "单独关掉的朗读要能存回来");
        assert!(back.ocr_enabled);
        // 同一行重复的内置源不该出现两次；空行忽略。
        let sources = back.model_source_urls();
        assert_eq!(
            sources
                .iter()
                .filter(|u| *u == "https://models.dev/api.json")
                .count(),
            1
        );
        assert!(sources.contains(&"https://mirror.example/models.json".to_string()));
        assert_eq!(
            sources.last().unwrap(),
            "https://mirror.example/models.json"
        );

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// 老设置文件里没有网络那几项：要能缺省成「自动更新开、加速开、跟随系统代理」。
    #[test]
    fn network_defaults_are_on_and_follow_the_system() {
        let s = AppSettings::from_json("{}");
        assert!(s.github_accel);
        assert!(s.auto_check_update);
        assert!(s.http_proxy.is_empty());
        assert_eq!(s.proxy_mode, crate::proxy::SYSTEM);
        let prefs = s.net_prefs();
        assert!(prefs.accel);
        assert_eq!(prefs.proxy, crate::proxy::Resolved::System);
        assert_eq!(s.model_source_urls(), crate::net::MODEL_SOURCES.to_vec());
    }

    /// 只有旧版 `http_proxy` 的设置文件：迁移成「指定代理」，而不是被系统代理顶掉。
    #[test]
    fn the_old_single_proxy_field_migrates_to_custom() {
        let s = AppSettings::from_json(r#"{"http_proxy":"127.0.0.1:7897"}"#);
        assert_eq!(s.proxy_mode, crate::proxy::CUSTOM);
        assert_eq!(s.proxy_url, "127.0.0.1:7897");
        assert_eq!(
            s.proxy_resolved(),
            crate::proxy::Resolved::Custom("http://127.0.0.1:7897".into())
        );
        // 旧键不再写回：下一次保存后它就消失了。
        let json = serde_json::to_string(&s).unwrap();
        assert!(!json.contains("http_proxy"));
    }

    #[test]
    fn a_missing_file_yields_defaults() {
        let path = tmp_path("missing");
        let s = AppSettings::load_from(&path);
        assert_eq!(s.theme, "dark");
        assert!(s.disabled_tools.is_empty());
    }

    #[test]
    fn a_corrupt_file_falls_back_to_defaults() {
        let path = tmp_path("corrupt");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{ this is not json").unwrap();

        assert_eq!(
            AppSettings::load_from(&path).theme,
            "dark",
            "坏文件回落默认值，而不是 panic"
        );

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// 只改给出的键：其余原样留着。模型改一项设置时，别的东西一概不该动。
    #[test]
    fn a_patch_touches_only_the_given_keys() {
        let mut s = AppSettings {
            proxy_mode: crate::proxy::CUSTOM.into(),
            proxy_url: "http://127.0.0.1:7897".into(),
            tool_api_key: "sk-keep".into(),
            ..Default::default()
        };

        let changed = s.patch(serde_json::json!({"theme": "light"})).unwrap();
        assert_eq!(changed, vec!["theme".to_string()]);
        assert_eq!(s.theme, "light");
        assert_eq!(s.proxy_mode, crate::proxy::CUSTOM);
        assert_eq!(s.proxy_url, "http://127.0.0.1:7897");
        assert_eq!(s.tool_api_key, "sk-keep");
    }

    /// 键名拼错要报出来，而且整份设置原样不动。静默忽略会让模型以为改成功了。
    #[test]
    fn a_patch_with_an_unknown_key_is_rejected_and_changes_nothing() {
        let mut s = AppSettings::default();
        let err = s
            .patch(serde_json::json!({"theme": "light", "tema": "x"}))
            .unwrap_err();
        assert!(err.contains("tema"), "{err}");
        assert_eq!(s.theme, "dark", "失败时一个键都不该落地");
    }

    /// 类型错、枚举值拼错都要挡住：前者反序列化就失败，后者会一路写进盘里，
    /// 再被前端当成未知值静默忽略。
    #[test]
    fn a_patch_of_the_wrong_type_or_value_is_rejected() {
        let mut s = AppSettings::default();
        assert!(
            s.patch(serde_json::json!({"theme": 1}))
                .unwrap_err()
                .contains("取值")
        );
        let err = s.patch(serde_json::json!({"theme": "purple"})).unwrap_err();
        assert!(err.contains("system"), "报错要列出可选值：{err}");
        assert_eq!(s.theme, "dark");
    }

    /// 场景模型的取值要能对上是哪个场景、值是不是 `渠道/模型`。
    #[test]
    fn a_patch_of_scene_models_is_checked() {
        let mut s = AppSettings::default();
        assert!(
            s.patch(serde_json::json!({"scene_models": {"nope": "@fast"}}))
                .is_err()
        );
        assert!(
            s.patch(serde_json::json!({"scene_models": {"title": "no-slash"}}))
                .is_err()
        );
        s.patch(serde_json::json!({"scene_models": {"title": "ws/haiku"}}))
            .unwrap();
        assert_eq!(
            s.scene_models.get("title").map(String::as_str),
            Some("ws/haiku")
        );
    }

    #[test]
    fn reset_restores_one_key_to_its_default() {
        let mut s = AppSettings::default();
        s.patch(serde_json::json!({"theme": "light", "nickname": "徐侨"}))
            .unwrap();

        let changed = s.reset(&["theme".to_string()]).unwrap();
        assert_eq!(changed, vec!["theme".to_string()]);
        assert_eq!(s.theme, "dark");
        assert_eq!(s.nickname, "徐侨", "没点名的键不受影响");
        assert!(s.reset(&["nope".to_string()]).is_err());
    }

    /// 原子写的副产品：落完盘不该留下临时文件。
    #[test]
    fn save_leaves_no_temporary_file_behind() {
        let path = tmp_path("atomic");
        AppSettings::default().save_to(&path).unwrap();
        assert!(path.is_file());
        assert!(!path.with_extension("json.tmp").exists());

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
