//! **会接管鼠标键盘的**冒烟：起一个记事本 → 激活 → 点进去 → 打字 → 用 UIA
//! 把文字读回来比对 → 关掉。
//!
//! `cargo run -p carter-cua --example input`
//!
//! 跑之前把手从键盘上拿开。全程约五秒，结束时会把记事本进程杀掉（不会弹保存
//! 对话框）。
//!
//! 为什么先 `activate` 再点击：万一点击落空，焦点仍然在记事本上，打出来的字
//! 还在记事本里，不会漏到别的窗口。

use std::time::Duration;

use carter_cua::{Admission, Cua, Grant, GrantStore, driver};
use serde_json::{Value, json};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cua = Cua::new(
        driver::platform_driver(),
        GrantStore::in_memory(),
        Admission::image_capable(),
    );

    println!("起记事本…");
    let mut child = std::process::Command::new("notepad.exe").spawn()?;

    let target = wait_for_notepad(&cua).await?;
    println!("目标窗口: {target}");
    cua.grant(&target, Grant::Allow)?;

    let windows = cua.run("get_windows", json!({ "app": target })).await?;
    let rect = &windows["windows"][0]["rect"];
    let width = rect["width"].as_i64().unwrap_or(0);
    let height = rect["height"].as_i64().unwrap_or(0);
    println!("窗口 {width}×{height}");

    // 提到前台，再把指针点到窗口中间。
    cua.run("activate", json!({ "app": target })).await?;
    tokio::time::sleep(Duration::from_millis(300)).await;

    let clicked = cua
        .run(
            "click",
            json!({ "app": target, "x": width / 2, "y": height / 2 }),
        )
        .await?;
    println!("点击: {clicked}");
    tokio::time::sleep(Duration::from_millis(150)).await;

    let line1 = "carter-cua 冒烟 A";
    let line2 = "B";
    println!("打字: {line1}");
    cua.run("type_text", json!({ "app": target, "text": line1 }))
        .await?;
    println!("按键: Enter");
    cua.run("press_key", json!({ "app": target, "key": "Enter" }))
        .await?;
    cua.run("type_text", json!({ "app": target, "text": line2 }))
        .await?;

    tokio::time::sleep(Duration::from_millis(400)).await;

    // 读回来比对：UIA 的 Value 模式直接给当前文本，不用截图去 OCR。
    let tree = cua.run("get_tree", json!({ "app": target })).await?;
    let text = tree["elements"]
        .as_array()
        .and_then(|els| {
            els.iter()
                .find_map(|el| el["value"].as_str().filter(|v| !v.is_empty()))
        })
        .unwrap_or("")
        .to_string();

    println!("\n读回:\n---\n{text}\n---");

    let ok = text.contains("carter-cua") && text.contains(line2);
    println!("比对结果: {}", if ok { "通过" } else { "不一致" });

    // 杀掉进程，避免留一个未保存的记事本在后面弹保存框。
    let _ = child.kill();
    let _ = child.wait();

    if ok {
        Ok(())
    } else {
        Err("输入链路读回来的文字与预期不符".into())
    }
}

/// 记事本可能是 UWP 转发的进程，pid 对不上，所以按标题认。
async fn wait_for_notepad(cua: &Cua) -> Result<String, Box<dyn std::error::Error>> {
    for _ in 0..50 {
        let apps = cua.run("list_apps", json!({})).await?;
        if let Some(app) = apps["apps"].as_array().and_then(|list| {
            list.iter()
                .find(|a| {
                    let name = a["name"].as_str().unwrap_or("");
                    name.contains("记事本") || name.contains("Notepad")
                })
                .and_then(|a: &Value| a["id"].as_str())
                .map(str::to_string)
        }) {
            return Ok(app);
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    Err("十秒内没等到记事本窗口".into())
}
