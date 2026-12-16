//! `carter_settings`：让模型读 / 改**本应用自己**的设置。
//!
//! ## 为什么不只给一个 skill、教模型去读写那两个文件
//!
//! 文件是同一份文件，但「改文件」这件事在这里有两个静默失败的坑：
//!
//! * `~/.carter-app/settings.json` 解析失败时 `AppSettings::load_from` **回落默认值**
//!   （一份坏掉的界面设置不该让应用起不来）。模型手写整份 JSON 少一个逗号，用户
//!   那边就是「所有设置忽然恢复出厂」，而模型只会说「改好了」。
//! * `~/.carter/config.toml` 的 `api_key = "${KEY}"` 是**字面量**，`Config::load`
//!   才做插值。整份重写会把环境变量引用换成明文密钥写回磁盘（见 `config_edit`
//!   模块头）。定点写一个键则完全不会碰到别的行。
//!
//! 所以这里给的是**定点、带校验**的两条路：`set` 只合并给出的键并校验类型与枚举
//! 取值；`config_set` 走 `toml_edit` 只动一个键。skill（`carter-settings`）讲的是
//! 每一项是什么意思、在界面哪里、什么时候生效 —— 工具负责把改动安全地落地。
//!
//! ## 为什么 show 里的密钥是打码的
//!
//! 工具结果会进会话记录（`transcript` 将来可能被导出、被别的会话读到）。用户自己
//! 的 key 留在自己的配置里就够了，没必要在对话里再抄一份。打码之后模型仍能判断
//! 「配没配」—— 那正是排查问题时唯一需要的信息。

use std::sync::Arc;

use serde_json::{Value, json};

use carter::tools::{Tool, ToolResult};

use crate::app_settings::AppSettings;
use crate::protocol::AppEvent;
use crate::shell::AppShell;

pub struct SettingsTool {
    shell: Arc<AppShell>,
}

impl SettingsTool {
    pub fn new(shell: Arc<AppShell>) -> Self {
        Self { shell }
    }

    fn show(&self) -> Result<String, String> {
        let settings = AppSettings::load();
        let mut view = serde_json::to_value(&settings).map_err(|e| e.to_string())?;
        mask_secrets(&mut view);

        let config = self.shell.config.load();
        let mut providers: Vec<Value> = config
            .providers
            .iter()
            .map(|(name, p)| {
                let mut models: Vec<String> = p.models.keys().cloned().collect();
                models.sort();
                json!({
                    "name": name,
                    "kind": p.kind,
                    "base_url": p.base_url,
                    "api_key_set": p.api_key.as_deref().is_some_and(|k| !k.trim().is_empty()),
                    "models": models,
                })
            })
            .collect();
        providers.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));

        let config_view = json!({
            "path": crate::config_edit::config_path().to_string_lossy(),
            "model": config.agent.model,
            "fast_model": config.agent.fast_model,
            "skills_enabled": config.skills.enabled,
            "bash": {
                "timeout_secs": config.agent.bash_timeout_secs,
                "on_timeout": config.agent.bash_on_timeout.as_str(),
            },
            "compaction": {
                "enabled": config.agent.compact_enabled,
                "threshold_ratio": config.agent.compact_threshold_ratio,
            },
            "max_output_tokens": config.agent.max_output_tokens,
            "providers": providers,
            "mcp_servers": config.mcp.servers.keys().cloned().collect::<Vec<_>>(),
        });

        let out = json!({
            "settings_path": AppSettings::path().to_string_lossy(),
            "app_home": crate::paths::app_home().to_string_lossy(),
            "settings": view,
            "config": config_view,
            "note": "密钥一律打码成 ***，那不是真值，不要原样写回。",
        });
        serde_json::to_string_pretty(&out).map_err(|e| e.to_string())
    }

    fn set(&self, args: &Value) -> Result<String, String> {
        let values = args
            .get("values")
            .cloned()
            .ok_or("set 需要 values（要改的那几个键）")?;
        let mut settings = AppSettings::load();
        let changed = settings.patch(values)?;
        if changed.is_empty() {
            return Ok("没有变化：给出的值与现在一样。".into());
        }
        settings.save()?;
        self.shell.emit(AppEvent::SettingsChanged);
        Ok(format!(
            "已保存并生效（下一条消息起按新设置装配）：{}。文件：{}",
            changed.join("、"),
            AppSettings::path().to_string_lossy()
        ))
    }

    fn reset(&self, args: &Value) -> Result<String, String> {
        let keys: Vec<String> = args
            .get("keys")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        if keys.is_empty() {
            return Err("reset 需要 keys：要恢复默认的键名数组".into());
        }
        let mut settings = AppSettings::load();
        let changed = settings.reset(&keys)?;
        if changed.is_empty() {
            return Ok("没有变化：这些键本来就是默认值。".into());
        }
        settings.save()?;
        self.shell.emit(AppEvent::SettingsChanged);
        Ok(format!("已恢复默认：{}", changed.join("、")))
    }

    fn config_set(&self, args: &Value) -> Result<String, String> {
        let path = args
            .get("path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or("config_set 需要 path，例如 `agent.model`")?;
        if !args.as_object().is_some_and(|o| o.contains_key("value")) {
            return Err("config_set 需要 value；想删掉这个键就写 null".into());
        }
        let value = args.get("value").cloned().unwrap_or(Value::Null);

        let mut doc = crate::config_edit::load_doc()?;
        crate::config_edit::set_raw_value(&mut doc, path, value.clone())?;
        // 写盘 + 校验 + 热重载。校验不过会把原内容还原（见 `write_and_reload`），
        // 所以一次写错不会把用户弄成「应用起不来」。
        crate::config_edit::apply_doc(&self.shell, &doc)?;
        Ok(match value {
            Value::Null => format!("已删除 `{path}` 并热重载。"),
            v => format!("已写入 `{path}` = {v} 并热重载。"),
        })
    }

    fn reload(&self) -> Result<String, String> {
        // 先重读 config.toml：它读不回来时**不**发事件、也不动设置，免得界面上
        // 出现「一半新一半旧」。文件本身坏了是另一回事，下一轮模型会看到报错。
        crate::config_edit::reload_config(&self.shell)?;
        self.shell.emit(AppEvent::SettingsChanged);
        Ok("已从磁盘重读 settings.json 与 config.toml。".into())
    }
}

/// 把设置里的密钥字段打码。空值保持空 —— 「配没配」是排查时要看的信息。
fn mask_secrets(view: &mut Value) {
    const SECRETS: &[&str] = &["stt_api_key", "tool_api_key", "decision_api_key"];
    let Some(map) = view.as_object_mut() else {
        return;
    };
    for key in SECRETS {
        if let Some(Value::String(s)) = map.get_mut(*key)
            && !s.trim().is_empty()
        {
            *s = "***".into();
        }
    }
}

const DESCRIPTION: &str = "\
读写 Carter 桌面应用（你正在运行的这个宿主程序）**自己的**设置。用户说「把主题换成浅色」\
「默认模型换成 ws/sonnet」「关掉 bash 工具」「代理改成 127.0.0.1:7897」「语音接口配一下」，\
或者贴来一张设置页的截图问「这里为什么这样」时用它。

两个文件：
- `~/.carter-app/settings.json`：界面与外部接口设置（主题、语言、工具开关、代理、语音…）
- `~/.carter/config.toml`：与 carter 共用的引擎配置（渠道 / 模型 / agent 参数 / MCP / hooks）

action：
- `show`：两个文件的路径、当前全部设置（密钥已打码）、渠道与模型清单。改之前先看一眼。
- `set`：只改 values 里给出的键，其余原样保留；键名或取值不合法会报错且一个键都不落地。
- `reset`：把 keys 里的键恢复成默认值。
- `config_set`：按点分路径改 config.toml 的一个键（如 `agent.model`、\
`providers.ws.base_url`、`mcp.servers.fs.enabled`）；value 为 null = 删掉这个键。
- `reload`：磁盘上的文件被你用 `edit_file` 改过之后，重读并热重载。

完整字段说明、界面位置与生效时机见技能 `carter-settings`（skill 工具可加载）。\
改完在回复里用一句话说清改了哪几项。";

#[async_trait::async_trait]
impl Tool for SettingsTool {
    fn name(&self) -> &str {
        "carter_settings"
    }

    fn description(&self) -> &str {
        DESCRIPTION
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["show", "set", "reset", "config_set", "reload"],
                    "description": "要做什么。见工具说明"
                },
                "values": {
                    "type": "object",
                    "description": "set：只写要改的键，如 {\"theme\": \"light\"}。键名照 settings.json"
                },
                "keys": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "reset：要恢复默认的键名，如 [\"theme\", \"proxy_mode\"]"
                },
                "path": {
                    "type": "string",
                    "description": "config_set：config.toml 里的点分路径，如 agent.model"
                },
                "value": {
                    "description": "config_set：新的值（字符串 / 数字 / 布尔 / 数组 / 对象）；null = 删掉这个键"
                }
            },
            "required": ["action"]
        })
    }

    async fn execute(&self, args: Value) -> ToolResult {
        let action = args
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let out = match action.as_str() {
            "show" => self.show(),
            "set" => self.set(&args),
            "reset" => self.reset(&args),
            "config_set" => self.config_set(&args),
            "reload" => self.reload(),
            other => Err(format!(
                "carter_settings: 不认识的 action `{other}`（可用 show / set / reset / config_set / reload）"
            )),
        };
        match out {
            Ok(text) => ToolResult::ok(text),
            Err(e) => ToolResult::err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 打码只动有值的密钥；空值留着 —— 「没配」本身就是要传达的信息。
    #[test]
    fn secrets_are_masked_but_empties_stay() {
        let mut v = json!({
            "stt_api_key": "sk-123",
            "tool_api_key": "",
            "theme": "dark",
        });
        mask_secrets(&mut v);
        assert_eq!(v["stt_api_key"], "***");
        assert_eq!(v["tool_api_key"], "");
        assert_eq!(v["theme"], "dark");
    }
}
