//! 契约层的关卡顺序。用假驱动跑，不碰任何系统 API。

use async_trait::async_trait;
use carter_cua::ConsentGate;
use carter_cua::consent::{Grant, GrantStore};
use carter_cua::driver::CuaDriver;
use carter_cua::policy::{Admission, Cua};
use carter_cua::types::{ActionSpec, Capabilities, CuaError, CuaResult, ErrorCode, Platform};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// 一个按脚本书写的驱动。`calls` 记录它实际收到的参数 ——
/// 契约层改写了什么（元素 id → 序号），只能从这里看。
struct FakeDriver {
    caps: Capabilities,
    calls: Mutex<Vec<(String, Value)>>,
    /// get_tree 返回的元素。测试可以换掉它来模拟界面变化。
    tree: Mutex<Vec<Value>>,
}

impl FakeDriver {
    fn new() -> Self {
        Self {
            caps: Capabilities {
                platform: Platform::Windows,
                methods: [
                    "list_apps",
                    "get_tree",
                    "screenshot",
                    "invoke",
                    "set_value",
                    "release_inputs",
                ]
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
                app_level_accessibility: true,
                background_pointer: true,
                background_input: true,
                system_input: true,
                screenshots: true,
                coordinate_space: Some((1920, 1080)),
                keystroke_notation: "Ctrl+Shift+S".into(),
            },
            calls: Mutex::new(Vec::new()),
            tree: Mutex::new(
                (0..3)
                    .map(|i| json!({ "index": i, "role": "button", "name": format!("按钮 {i}") }))
                    .collect(),
            ),
        }
    }

    fn take_calls(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }

    fn set_tree(&self, tree: Vec<Value>) {
        *self.tree.lock().unwrap() = tree;
    }
}

#[async_trait]
impl CuaDriver for FakeDriver {
    fn capabilities(&self) -> Capabilities {
        self.caps.clone()
    }

    async fn dispatch(&self, action: &str, args: Value) -> CuaResult<Value> {
        self.calls
            .lock()
            .unwrap()
            .push((action.to_string(), args.clone()));
        Ok(match action {
            "list_apps" => json!({ "apps": [{ "id": "0x1", "name": "记事本", "pid": 42 }] }),
            "get_tree" => json!({ "elements": self.tree.lock().unwrap().clone() }),
            "screenshot" => json!({ "image": "iVBORw0KGgo=", "width": 800, "height": 600 }),
            "invoke" => json!({ "done": true, "index": args.get("element") }),
            "release_inputs" => json!({ "released": [] }),
            other => return Err(CuaError::unsupported(other)),
        })
    }
}

fn cua(driver: Arc<FakeDriver>, admission: Admission) -> Cua {
    Cua::new(driver, GrantStore::in_memory(), admission)
}

#[tokio::test]
async fn unapproved_app_is_denied_by_default() {
    let driver = Arc::new(FakeDriver::new());
    let c = cua(driver.clone(), Admission::image_capable());

    let err = c
        .run("get_tree", json!({ "app": "0x1" }))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::AppAccessDenied);
    // 关键：拒绝发生在驱动之前，驱动一次都不该被调到
    assert!(driver.take_calls().is_empty());
}

#[tokio::test]
async fn approved_app_reaches_the_driver() {
    let driver = Arc::new(FakeDriver::new());
    let c = cua(driver.clone(), Admission::image_capable());
    c.grant("0x1", Grant::Allow).unwrap();

    let out = c.run("get_tree", json!({ "app": "0x1" })).await.unwrap();
    assert_eq!(out["elements"].as_array().unwrap().len(), 3);
    assert_eq!(driver.take_calls().len(), 1);
}

#[tokio::test]
async fn element_actions_carry_the_element_identity_to_the_driver() {
    let driver = Arc::new(FakeDriver::new());
    driver.set_tree(vec![json!({
        "index": 0,
        "role": "button",
        "name": "列表视图",
        "rect": { "x": 899, "y": 191, "width": 41, "height": 36 },
    })]);
    let c = cua(driver.clone(), Admission::image_capable());
    c.grant("0x1", Grant::Allow).unwrap();

    let tree = c.run("get_tree", json!({ "app": "0x1" })).await.unwrap();
    let id = tree["elements"][0]["id"].as_str().unwrap().to_string();

    c.run("invoke", json!({ "app": "0x1", "element": id }))
        .await
        .unwrap();

    // 序号只是下标：驱动重走一遍时界面可能已经变了。role + rect 一起带过去，
    // 它才有办法发现对不上、并把真正的目标找回来。
    let calls = driver.take_calls();
    let (_, args) = calls.last().expect("invoke 应该到过驱动");
    assert_eq!(args["expect"]["role"], json!("button"));
    assert_eq!(args["expect"]["rect"]["x"], json!(899));
    assert_eq!(args["expect"]["rect"]["width"], json!(41));
}

#[tokio::test]
async fn element_ids_carry_a_generation_and_stale_ones_are_refused() {
    let driver = Arc::new(FakeDriver::new());
    let c = cua(driver.clone(), Admission::image_capable());
    c.grant("0x1", Grant::Allow).unwrap();

    let first = c.run("get_tree", json!({ "app": "0x1" })).await.unwrap();
    let old_id = first["elements"][1]["id"].as_str().unwrap().to_string();
    assert!(old_id.ends_with(":1"));

    // 再读一次树 → 上一代全部作废
    let second = c.run("get_tree", json!({ "app": "0x1" })).await.unwrap();
    assert_ne!(
        old_id,
        second["elements"][1]["id"].as_str().unwrap(),
        "新一代的 id 必须不同"
    );

    let err = c
        .run("invoke", json!({ "app": "0x1", "element": old_id }))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::ElementStale);
}

#[tokio::test]
async fn fresh_element_id_is_rewritten_to_an_index_for_the_driver() {
    let driver = Arc::new(FakeDriver::new());
    let c = cua(driver.clone(), Admission::image_capable());
    c.grant("0x1", Grant::Allow).unwrap();

    let tree = c.run("get_tree", json!({ "app": "0x1" })).await.unwrap();
    let id = tree["elements"][2]["id"].as_str().unwrap().to_string();
    driver.take_calls();

    c.run("invoke", json!({ "app": "0x1", "element": id }))
        .await
        .unwrap();

    let calls = driver.take_calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "invoke");
    // 驱动看到的必须是序号，不是 "<gen>:<index>"
    assert_eq!(calls[0].1["element"], json!(2));
}

#[tokio::test]
async fn text_only_admission_refuses_screenshots() {
    let driver = Arc::new(FakeDriver::new());
    let c = cua(driver.clone(), Admission::text_only());
    c.grant("0x1", Grant::Allow).unwrap();

    let err = c
        .run("screenshot", json!({ "app": "0x1" }))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::ModelDoesNotSupportImages);
    assert_eq!(
        err.to_model_string().split(':').next().unwrap(),
        "MODEL_DOES_NOT_SUPPORT_IMAGES"
    );
}

#[tokio::test]
async fn image_capable_admission_lets_the_screenshot_through() {
    let driver = Arc::new(FakeDriver::new());
    let c = cua(driver.clone(), Admission::image_capable());
    c.grant("0x1", Grant::Allow).unwrap();

    let out = c.run("screenshot", json!({ "app": "0x1" })).await.unwrap();
    assert_eq!(out["width"], 800);
}

#[tokio::test]
async fn unknown_and_unsupported_actions_never_reach_the_driver() {
    let driver = Arc::new(FakeDriver::new());
    let c = cua(driver.clone(), Admission::image_capable());

    assert_eq!(
        c.run("teleport", json!({})).await.unwrap_err().code,
        ErrorCode::Unsupported
    );
    // click 在目录里，但这个驱动没声明支持
    assert_eq!(
        c.run("click", json!({ "app": "0x1", "x": 1, "y": 2 }))
            .await
            .unwrap_err()
            .code,
        ErrorCode::Unsupported
    );
    assert!(driver.take_calls().is_empty());
}

#[tokio::test]
async fn actions_are_filtered_by_capabilities() {
    let driver = Arc::new(FakeDriver::new());
    let c = cua(driver, Admission::image_capable());
    let names: Vec<&str> = c.actions().iter().map(|a: &ActionSpec| a.name).collect();
    assert!(names.contains(&"invoke"));
    assert!(!names.contains(&"click"));
    assert!(!names.contains(&"activate"));
}

#[tokio::test]
async fn non_object_arguments_are_rejected_before_anything_runs() {
    let driver = Arc::new(FakeDriver::new());
    let c = cua(driver.clone(), Admission::image_capable());
    assert_eq!(
        c.run("list_apps", json!("oops")).await.unwrap_err().code,
        ErrorCode::InvalidArgs
    );
    assert!(driver.take_calls().is_empty());
}

// ---------------------------------------------------------------------------
// 用到时问
// ---------------------------------------------------------------------------

struct YesGate;
struct NoGate;

#[async_trait]
impl ConsentGate for YesGate {
    async fn ask(&self, _identity: &str, _name: &str) -> bool {
        true
    }
}

#[async_trait]
impl ConsentGate for NoGate {
    async fn ask(&self, _identity: &str, _name: &str) -> bool {
        false
    }
}

#[tokio::test]
async fn gate_allows_the_action_and_remembers_the_answer() {
    let driver = Arc::new(FakeDriver::new());
    let c = Cua::new(driver, GrantStore::in_memory(), Admission::image_capable())
        .with_gate(Arc::new(YesGate));

    // 没有任何预批，靠 gate 放行
    let out = c.run("get_tree", json!({ "app": "0x1" })).await.unwrap();
    assert_eq!(out["elements"].as_array().unwrap().len(), 3);

    // 答过就要记住 —— 下次不该再问
    assert!(c.is_allowed("0x1"));
}

#[tokio::test]
async fn gate_denial_is_a_plain_access_denied() {
    let driver = Arc::new(FakeDriver::new());
    let c = Cua::new(driver, GrantStore::in_memory(), Admission::image_capable())
        .with_gate(Arc::new(NoGate));

    let err = c
        .run("get_tree", json!({ "app": "0x1" }))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::AppAccessDenied);
    // 拒绝不落盘：用户只是想拒绝这一次
    assert!(!c.is_allowed("0x1"));
}

#[tokio::test]
async fn auto_approve_skips_both_the_gate_and_the_ledger() {
    let driver = Arc::new(FakeDriver::new());
    let c = Cua::new(driver, GrantStore::in_memory(), Admission::image_capable())
        .with_gate(Arc::new(NoGate))
        .with_auto_approve(true);

    c.run("get_tree", json!({ "app": "0x1" })).await.unwrap();
    // 「一律允许」不该在授权表里留下用户没点过的记录
    assert!(!c.is_allowed("0x1"));
}

#[tokio::test]
async fn without_a_gate_an_ungranted_app_is_still_denied() {
    let driver = Arc::new(FakeDriver::new());
    let c = Cua::new(driver, GrantStore::in_memory(), Admission::image_capable());
    assert_eq!(
        c.run("get_tree", json!({ "app": "0x1" }))
            .await
            .unwrap_err()
            .code,
        ErrorCode::AppAccessDenied
    );
}

// ---------------------------------------------------------------------------
// 读树的上下文成本：瘦身、默认参数、差分
// ---------------------------------------------------------------------------

#[tokio::test]
async fn tree_results_are_compacted_and_traversal_defaults_are_fixed() {
    let driver = Arc::new(FakeDriver::new());
    driver.set_tree(vec![json!({
        "index": 0,
        "role": "button",
        "name": "保存",
        "identifier": "",
        "value": "",
        "enabled": true,
        "focused": false,
        "rect": { "x": 1, "y": 2, "width": 3, "height": 4 }
    })]);
    let c = cua(driver.clone(), Admission::image_capable());
    c.grant("0x1", Grant::Allow).unwrap();

    let out = c.run("get_tree", json!({ "app": "0x1" })).await.unwrap();
    let el = &out["elements"][0];
    // 空字段和默认值不占上下文；序号由数组下标表达。
    assert!(el.get("index").is_none());
    assert!(el.get("identifier").is_none());
    assert!(el.get("value").is_none());
    assert!(el.get("enabled").is_none());
    assert!(el.get("focused").is_none());
    assert_eq!(el["name"], json!("保存"));

    // 默认参数在契约层定死，驱动收到的必须是同一组 —— 差分要靠它判断下标是否可比。
    let calls = driver.take_calls();
    let args = &calls[0].1;
    assert_eq!(args["max_elements"], json!(200));
    assert_eq!(args["max_depth"], json!(8));
    assert!(
        args.get("show_diff").is_none(),
        "show_diff 是契约层语义，不外传"
    );
    assert_eq!(out["diff"], json!(false));
}

#[tokio::test]
async fn show_diff_returns_only_changed_elements_and_keeps_unchanged_ids_valid() {
    let driver = Arc::new(FakeDriver::new());
    let c = cua(driver.clone(), Admission::image_capable());
    c.grant("0x1", Grant::Allow).unwrap();

    let first = c.run("get_tree", json!({ "app": "0x1" })).await.unwrap();
    let stable_id = first["elements"][0]["id"].as_str().unwrap().to_string();
    let generation = first["generation"].clone();

    driver.set_tree(vec![
        json!({ "index": 0, "role": "button", "name": "按钮 0" }),
        json!({ "index": 1, "role": "button", "name": "按钮 1（改名）" }),
        json!({ "index": 2, "role": "button", "name": "按钮 2" }),
        json!({ "index": 3, "role": "button", "name": "新按钮" }),
    ]);

    let diff = c
        .run("get_tree", json!({ "app": "0x1", "show_diff": true }))
        .await
        .unwrap();
    assert_eq!(diff["diff"], json!(true));
    assert_eq!(diff["unchanged"], json!(2));
    assert_eq!(diff["changed"], json!(1));
    assert_eq!(diff["added"], json!(1));
    assert_eq!(diff["generation"], generation, "顺序没变就沿用上一代");
    let changed = diff["elements"].as_array().unwrap();
    assert_eq!(changed.len(), 2);
    assert_eq!(changed[0]["name"], json!("按钮 1（改名）"));
    assert_eq!(changed[1]["name"], json!("新按钮"));

    // 关键：未变化的元素没出现在差分里，但它的旧 id 仍然能直接用来操作。
    c.run("invoke", json!({ "app": "0x1", "element": stable_id }))
        .await
        .unwrap();
}

#[tokio::test]
async fn role_shift_forces_a_full_tree_and_invalidates_old_ids() {
    let driver = Arc::new(FakeDriver::new());
    let c = cua(driver.clone(), Admission::image_capable());
    c.grant("0x1", Grant::Allow).unwrap();

    let first = c.run("get_tree", json!({ "app": "0x1" })).await.unwrap();
    let old_id = first["elements"][1]["id"].as_str().unwrap().to_string();

    driver.set_tree(vec![
        json!({ "index": 0, "role": "button", "name": "按钮 0" }),
        // 第 1 个位置从 button 变成了输入框 —— 说明结构变了，下标不再对应同一批控件。
        json!({ "index": 1, "role": "text_field", "name": "搜索" }),
        json!({ "index": 2, "role": "button", "name": "按钮 2" }),
    ]);

    let out = c
        .run("get_tree", json!({ "app": "0x1", "show_diff": true }))
        .await
        .unwrap();
    assert_eq!(out["diff"], json!(false));
    assert_eq!(out["elements"].as_array().unwrap().len(), 3);
    assert_ne!(out["elements"][1]["id"], json!(old_id));

    let err = c
        .run("invoke", json!({ "app": "0x1", "element": old_id }))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::ElementStale);
}

#[tokio::test]
async fn changing_max_elements_invalidates_the_diff_baseline() {
    let driver = Arc::new(FakeDriver::new());
    let c = cua(driver.clone(), Admission::image_capable());
    c.grant("0x1", Grant::Allow).unwrap();

    let first = c
        .run("get_tree", json!({ "app": "0x1", "max_elements": 10 }))
        .await
        .unwrap();
    let old_id = first["elements"][0]["id"].as_str().unwrap().to_string();

    // 遍历参数变了，驱动重走时的下标和上一代不是一回事，必须完整重读。
    let out = c
        .run(
            "get_tree",
            json!({ "app": "0x1", "max_elements": 20, "show_diff": true }),
        )
        .await
        .unwrap();
    assert_eq!(out["diff"], json!(false));
    // 光有 `diff: false` 分不清「没变化」和「基线没法用」，原因要一并交出去。
    assert!(
        out["diff_reason"]
            .as_str()
            .unwrap()
            .contains("遍历参数和上一代不同"),
        "降级成全量时必须说明原因: {out}"
    );
    assert_ne!(out["elements"][0]["id"], json!(old_id));

    let err = c
        .run("invoke", json!({ "app": "0x1", "element": old_id }))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::ElementStale);
}

#[tokio::test]
async fn first_diff_read_still_returns_the_full_tree() {
    let driver = Arc::new(FakeDriver::new());
    let c = cua(driver, Admission::image_capable());
    c.grant("0x1", Grant::Allow).unwrap();

    // 没有基线时 show_diff 只能回完整树，但要明确告诉模型这是完整树。
    let out = c
        .run("get_tree", json!({ "app": "0x1", "show_diff": true }))
        .await
        .unwrap();
    assert_eq!(out["diff"], json!(false));
    assert_eq!(out["diff_reason"], json!("还没有基线，这一代从头读"));
    assert_eq!(out["elements"].as_array().unwrap().len(), 3);
}
