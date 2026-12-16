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

/// 单次 `cua` 结果正文的上限。树在契约层已经压到 24KB，这里再兜一层 ——
/// 某个驱动塞回来的异常大字段不该把整个上下文挤掉。
const MAX_RESULT_CHARS: usize = 32_768;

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
         推荐顺序：list_apps 拿应用 id → get_tree 读控件树 → invoke/set_value。\n\
         list_apps 一次就够，应用 id 没变就别重复列。\n\
         \n\
         省上下文的做法：\n\
         1. 第一次 get_tree 用默认的 max_elements（200）。之后再读一律带\n\
            show_diff: true —— 只回变化/新增的元素，没变的元素 id 继续可用。\n\
         2. 返回里 truncated 为 true 且确实缺控件，再调大 max_elements 重读一次；\n\
            不要连续整树重读。\n\
         3. screenshot 会占用图片 token，只在读不出树时用（Electron 一类应用）。\n\
            截完看一次就够，别在每次操作后都截。\n\
         \n\
         两条硬规则：\n\
         1. 元素 id（形如 12:3）只对**最近一次** get_tree 有效。整树重读会让上一代\n\
            id 全部作废；show_diff 则不会。界面有变化就重新读，不要拿旧 id 试。\n\
         2. 能用 invoke / set_value / focus / scroll_into_view 就别用 click / type_text。\n\
            前者不挪鼠标、不抢焦点，而且**实测有效**：目标应用留在后台时，invoke 能\n\
            按下它的按钮（Finder 的视图真的换了），set_value 能改写它的输入框（搜索框\n\
            的值真的变了），焦点始终不在它身上。后者会真的接管用户的键盘鼠标。\n\
            写字优先 set_value。只有控件不暴露可写的 AXValue 时，才退回 type_text ——\n\
            那是唯一会把字打进用户正在用的窗口里的动作。\n\
            invoke 默认按 AXPress，别的动作（confirm / show_menu / increment 等）\n\
            用 ax_action 参数指定 —— 注意不是 action，那个字段是用来选要执行哪个\n\
            工具动作的。选中列表行用 ax_action: \"select\" —— 它写的是 AXSelected\n\
            属性和容器的 AXSelectedRows：并非所有控件都买账（Finder 的大纲行就\n\
            不吃这一套），写不进去会直接报错，别把它当成一定会成功。\n\
            focus 只决定输入落到哪个控件，**不会**把应用提到前台——它的返回里有\n\
            frontmost 字段，为 false 说明这时打字还落不下去。真要往具体控件里写字，\n\
            顺序是 activate → focus → type_text，或者干脆只用 set_value。\n\
         3. 只有控件树里根本没有目标（画布、游戏、Electron 自绘区域）时，才用坐标\n\
            click / drag / scroll。这些动作默认接管真实鼠标，并把目标应用提到前台；\n\
            传 mode: \"background\" 可以不动光标、不切前台，但实测在 macOS 的标准\n\
            AppKit 应用里点了等于没点（事件进得了队列，应用不处理），而且没有回执。\n\
         \n\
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
            Ok(value) => match render_result(&action, value) {
                Ok(text) => ToolResult::ok(cap_result(text)),
                Err(e) => ToolResult::err(e),
            },
            Err(e) => ToolResult::err(cap_result(e.to_model_string())),
        }
    }
}

/// 驱动结果 → 交给模型的正文字符串。
///
/// 截图是唯一需要特殊处理的：驱动返回的 `image` 是一整张 PNG 的 base64（一张
/// 1166×848 的图约 600KB，直接塞进上下文就是十几万 token，一次就把窗口撑满）。
/// 这里把它写进 carter 的图片库，只留 `[img:<hash>.png]` 引用 —— provider 边界
/// 认这个 token，会展开成真正的图片块。
fn render_result(action: &str, value: Value) -> Result<String, String> {
    if action == "screenshot" && value.get("image").is_some() {
        return render_screenshot(value);
    }
    Ok(value.to_string())
}

fn render_screenshot(mut value: Value) -> Result<String, String> {
    let Some(image) = value
        .get("image")
        .and_then(Value::as_str)
        .map(str::to_owned)
    else {
        return Err("IMAGE_SAVE_FAILED: 截图结果里的 image 不是 base64 字符串".into());
    };
    let token = crate::images::save_image(&image, Some("png"))
        .map_err(|e| format!("IMAGE_SAVE_FAILED: 截图没有返回给模型（{e}）"))?;
    // base64 已经落盘，留在结果里只会白白占上下文。
    if let Value::Object(m) = &mut value {
        m.remove("image");
    }
    Ok(format!("{token}\n{value}"))
}

/// 任何结果正文的硬上限。按字符边界截断，别切坏 UTF-8。
fn cap_result(mut content: String) -> String {
    if content.len() <= MAX_RESULT_CHARS {
        return content;
    }
    let mut end = MAX_RESULT_CHARS;
    while !content.is_char_boundary(end) {
        end -= 1;
    }
    let omitted = content.len() - end;
    content.truncate(end);
    content.push_str(&format!("\n…[结果过长，已截断 {omitted} 字符]"));
    content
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

    /// 截图是上下文里最贵的一项：一张 1166×848 的 PNG 约 600KB base64，
    /// 直接回给模型就是十几万 token。存进图片库、只回引用，才是能用的形态。
    #[test]
    fn screenshot_base64_is_stored_as_an_image_reference() {
        let _g = crate::paths::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("carter-app-cua-shot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: 串行化在 ENV_LOCK 上；本测试结束就删掉。
        unsafe { std::env::set_var("CARTER_HOME", &dir) };

        // 1x1 透明 PNG，与 images.rs 的测试用同一张。
        let png: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00,
            0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD.encode(png);

        let out = render_result(
            "screenshot",
            json!({
                "image": b64.clone(),
                "width": 1,
                "height": 1,
                "format": "png",
                "target": { "x": 0, "y": 0, "width": 1, "height": 1 }
            }),
        )
        .unwrap();

        assert!(out.starts_with("[img:"), "结果应以图片引用开头：{out}");
        assert!(!out.contains(&b64), "base64 不能再进上下文");
        assert!(out.len() < 400, "结果应当很小：{out}");
        assert!(out.contains("\"width\":1"), "截图元信息还在：{out}");

        unsafe { std::env::remove_var("CARTER_HOME") };
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn oversized_results_are_capped_on_a_char_boundary() {
        let out = cap_result("汉".repeat(MAX_RESULT_CHARS));
        assert!(out.contains("已截断"), "{out}");
        assert!(out.len() <= MAX_RESULT_CHARS + 64);
        // 截断点没把多字节字符切成两半。
        assert!(out.is_char_boundary(out.len()));
    }

    /// 扁平表里每个动作的字段被压平到同一层，同名会互相覆盖。`invoke` 原本也叫
    /// `action`，而那正是分发字段 —— 压平后 `action` 只剩枚举，AX 动作名永远
    /// 传不进去（实测 `invoke(action: "select")` 只会被分发层拒掉）。
    #[test]
    fn the_flat_schema_keeps_the_dispatch_field_and_the_ax_action_apart() {
        let schema = tool().parameters();
        let props = schema["properties"].as_object().expect("properties");
        let dispatch = props["action"]["enum"]
            .as_array()
            .expect("action 是分发枚举");
        assert!(dispatch.iter().any(|v| v == "invoke"), "{dispatch:?}");
        assert!(
            !dispatch.iter().any(|v| v == "press"),
            "AX 动作名不该混进分发枚举: {dispatch:?}"
        );

        let ax = props["ax_action"]["enum"]
            .as_array()
            .expect("ax_action 枚举");
        assert!(ax.iter().any(|v| v == "select"), "{ax:?}");
        assert!(ax.iter().any(|v| v == "press"), "{ax:?}");
    }
}
