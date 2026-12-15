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
    /// get_tree 返回几个元素。
    elements: usize,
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
                background_input: true,
                system_input: true,
                screenshots: true,
                coordinate_space: Some((1920, 1080)),
                keystroke_notation: "Ctrl+Shift+S".into(),
            },
            calls: Mutex::new(Vec::new()),
            elements: 3,
        }
    }

    fn take_calls(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut *self.calls.lock().unwrap())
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
            "get_tree" => json!({
                "elements": (0..self.elements)
                    .map(|i| json!({ "index": i, "role": "button" }))
                    .collect::<Vec<_>>()
            }),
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
