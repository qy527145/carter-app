//! `cua` 工具：把 [`carter_cua`] 的动作表包成一个 action 分发的工具。
//!
//! ## 为什么是一个工具而不是十几个
//!
//! 和 `team` 工具同一个理由：动作之间有先后关系（先 `list_apps`、再 `get_tree`、
//! 再 `invoke`），拆成十几个平级工具只会让模型在每一步都重新权衡该调哪个，而
//! 这些动作本来就属于同一件事。参数 schema 也由 `action_schema` 拼出来，动作表
//! 变了 schema 自动跟着变 —— 两边不需要手工同步。
//!
//! ## 子 agent 拿不到
//!
//! 挂在工具池**快照之后**：几个子 agent 各自接管桌面，等于几只手抢同一套鼠标
//! 键盘，而且谁也说不清某个点击是谁点的。子 agent 要用桌面能力，把结果交回来
//! 由主对话决定。

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use carter::agent::{AskOption, AskQuestion, UiEvent};
use carter::registry::{Capability, ModelInfo};
use carter::tools::{Tool, ToolResult};
use carter_cua::{Admission, ConsentGate, Cua, GrantStore, action_schema, driver};
use serde_json::{Map, Value, json};
use tokio::sync::{mpsc, oneshot};

use crate::paths;

const NAME: &str = "cua";

const ALLOW: &str = "允许";
const DENY: &str = "拒绝";

static NEXT_ASK: AtomicU64 = AtomicU64::new(1);

/// 「允许 `Code.exe` 被操作吗？」
///
/// 走 carter 的 `UiEvent::AskUser`，前端弹的就是现有那个提问表单 —— 不另造一套
/// 确认框。答「允许」之后会写进授权表，同一个程序下次不再问。
struct AskGate {
    tx: mpsc::UnboundedSender<UiEvent>,
}

#[async_trait]
impl ConsentGate for AskGate {
    async fn ask(&self, identity: &str, name: &str) -> bool {
        let (reply, rx) = oneshot::channel::<Vec<Vec<String>>>();
        let question = AskQuestion {
            question: format!("允许「{name}」被操作吗？\n{identity}"),
            header: Some("电脑操作".to_string()),
            multi_select: false,
            options: vec![
                AskOption {
                    label: ALLOW.to_string(),
                    description: Some("记下来，以后不再询问这个程序".to_string()),
                },
                AskOption {
                    label: DENY.to_string(),
                    description: Some("这一次拒绝".to_string()),
                },
            ],
        };
        let event = UiEvent::AskUser {
            id: NEXT_ASK.fetch_add(1, Ordering::SeqCst),
            questions: vec![question],
            response_tx: Arc::new(std::sync::Mutex::new(Some(reply))),
        };
        if self.tx.send(event).is_err() {
            return false;
        }
        // 通道断掉、用户关掉窗口 —— 都按拒绝处理。
        match rx.await {
            Ok(answers) => answers
                .first()
                .and_then(|a| a.first())
                .is_some_and(|s| s == ALLOW),
            Err(_) => false,
        }
    }
}

pub struct CuaTool {
    cua: Arc<Cua>,
}

impl CuaTool {
    /// 按当前模型能不能读图决定截图准入。
    ///
    /// 不能读图的模型拿到 `screenshot` 会直接吃 `MODEL_DOES_NOT_SUPPORT_IMAGES`，
    /// 而不是拿到一张被丢弃的图 —— 后者会让模型以为"看过了"。
    /// `ask_tx` 有值就「用到时问」，没有就退回设置页预批。
    /// `auto_approve` 打开时既不问也不落盘。
    pub fn new(
        model: &ModelInfo,
        ask_tx: Option<mpsc::UnboundedSender<UiEvent>>,
        auto_approve: bool,
    ) -> Self {
        let grants = GrantStore::open(paths::app_home().join("cua-grants.json"));
        let admission = if model.supports(&Capability::Vision) {
            Admission::image_capable()
        } else {
            Admission::text_only()
        };
        let mut cua =
            Cua::new(driver::platform_driver(), grants, admission).with_auto_approve(auto_approve);
        if let Some(tx) = ask_tx {
            cua = cua.with_gate(Arc::new(AskGate { tx }));
        }
        Self { cua: Arc::new(cua) }
    }

    /// 只用来在设置页列出说明与参数。
    ///
    /// 截图准入不影响描述与 schema，所以给 `image_capable`；授权表用内存里那份 ——
    /// 这个实例永远不会真的派发动作。
    pub fn for_display() -> Self {
        Self {
            cua: Arc::new(Cua::new(
                driver::platform_driver(),
                GrantStore::in_memory(),
                Admission::image_capable(),
            )),
        }
    }
}

#[async_trait]
impl Tool for CuaTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        "操作本机桌面：看窗口、读控件树、点击、打字、截图。一次一个动作，用 action 选。\n\
         \n\
         推荐顺序：list_apps 拿窗口 id → get_tree 读控件树 → invoke/set_value。\n\
         \n\
         两条硬规则：\n\
         1. 元素 id（形如 12:3）只对**最近一次** get_tree 有效。读一次树，上一代的\n\
            id 全部作废；界面有变化就重新 get_tree，不要拿旧 id 试。\n\
         2. 能用 invoke / set_value 就别用 click / type_text。前者不挪鼠标、不抢\n\
            焦点；后者会真的接管用户的键盘鼠标。\n\
         \n\
         screenshot 只在读不出树的时候用（Electron 一类应用），并且要求当前模型能读图。\n\
         某个应用第一次操作前会被拒绝（APP_ACCESS_DENIED），那是默认拒绝，不是故障。"
    }

    /// 由各动作的 schema 拼成一张扁平表 —— 动作表变了这里自动跟着变。
    fn parameters(&self) -> Value {
        let mut props = Map::new();
        let mut actions = Vec::new();
        for spec in self.cua.actions() {
            actions.push(Value::from(spec.name));
            let Some(schema) = action_schema(spec.name) else {
                continue;
            };
            if let Some(fields) = schema.get("properties").and_then(Value::as_object) {
                for (k, v) in fields {
                    props.insert(k.clone(), v.clone());
                }
            }
        }
        props.insert(
            "action".into(),
            json!({
                "type": "string",
                "enum": actions,
                "description": "要做的动作",
            }),
        );
        json!({
            "type": "object",
            "properties": props,
            "required": ["action"],
        })
    }

    async fn execute(&self, args: Value) -> ToolResult {
        let Some(action) = args
            .get("action")
            .and_then(Value::as_str)
            .map(str::to_owned)
        else {
            return ToolResult::err("INVALID_ARGS: 缺少 action");
        };
        // `action` 是分发用的，不该跟着进驱动 —— 驱动的参数表里没有这个字段。
        let mut rest = args;
        if let Value::Object(m) = &mut rest {
            m.remove("action");
        }
        match self.cua.run(&action, rest).await {
            Ok(value) => ToolResult::ok(value.to_string()),
            Err(e) => ToolResult::err(e.to_model_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool() -> CuaTool {
        // 模型信息只影响截图准入，这里给一个最小可用的。
        let model: ModelInfo = serde_json::from_value(json!({
            "provider": "deepseek",
            "api_name": "deepseek-flash",
            "context_window": 128000,
            "max_output_tokens": 8192,
            "tokenizer": "deepseek",
            "capabilities": ["tools", "vision"],
            "pricing": { "input": 0.0, "output": 0.0 },
        }))
        .expect("最小 ModelInfo");
        CuaTool::new(&model, None, false)
    }

    /// 设置页的开关列表读的是 `list_tools`，它只看 `status().supported`。
    /// 这两件事任何一件不成立，`cua` 就会从工具管理里消失 —— 之前已经漏过一次。
    #[test]
    #[cfg(any(windows, target_os = "macos"))]
    fn the_tool_is_advertised_where_the_driver_works() {
        assert!(crate::cua::status().supported, "桌面平台上必须有真驱动");
        assert_eq!(CuaTool::for_display().name(), "cua");
    }

    #[test]
    fn schema_covers_every_advertised_action() {
        let tool = tool();
        let params = tool.parameters();
        let actions = params["properties"]["action"]["enum"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert!(!actions.is_empty(), "Windows 上应该至少有一个动作");
        // 每个动作用到的字段都得在扁平表里，否则模型写的参数会被驱动当成缺失。
        for name in actions.iter().filter_map(Value::as_str) {
            let schema = action_schema(name).expect("动作必须有 schema");
            if let Some(fields) = schema.get("properties").and_then(Value::as_object) {
                for key in fields.keys() {
                    assert!(
                        params["properties"].get(key).is_some(),
                        "动作 {name} 的字段 {key} 没出现在工具参数表里"
                    );
                }
            }
        }
    }

    #[tokio::test]
    async fn missing_action_is_rejected_without_touching_the_desktop() {
        let out = tool().execute(json!({ "app": "1", "x": 1, "y": 2 })).await;
        assert!(!out.ok);
        assert!(out.content.starts_with("INVALID_ARGS"));
    }

    #[tokio::test]
    async fn unknown_action_is_unsupported() {
        let out = tool().execute(json!({ "action": "teleport" })).await;
        assert!(!out.ok);
        assert!(out.content.starts_with("UNSUPPORTED"));
    }
}
