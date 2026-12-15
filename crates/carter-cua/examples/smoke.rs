//! 只读冒烟：列应用、读一棵树、截一张图。**不点、不打字。**
//!
//! `cargo run -p carter-cua --example smoke -- [窗口 id]`
//!
//! 不指定 id 时取列表里第一个有标题的窗口。真机上跑这个是为了确认
//! UI Automation 与 GDI 截图这条链在活的桌面里成立 —— 点击/输入属于会改变
//! 用户桌面状态的操作，不在这个例子里做。

use carter_cua::{Admission, Cua, Grant, GrantStore, driver};
use serde_json::json;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cua = Cua::new(
        driver::platform_driver(),
        GrantStore::in_memory(),
        Admission::image_capable(),
    );

    let caps = cua.capabilities();
    println!("平台: {:?}", caps.platform);
    println!(
        "无障碍树: {}  截图: {}",
        caps.app_level_accessibility, caps.screenshots
    );
    println!("动作: {}", caps.methods.join(", "));
    println!();

    let apps = cua.run("list_apps", json!({})).await?;
    let list = apps["apps"].as_array().cloned().unwrap_or_default();
    println!("可见窗口 {} 个", list.len());
    for app in list.iter().take(10) {
        println!(
            "  {} | {} | pid {} | {}",
            app["id"], app["name"], app["pid"], app["identity"]
        );
    }

    let target = std::env::args().nth(1).or_else(|| {
        list.iter()
            .find(|a| !a["name"].as_str().unwrap_or("").is_empty())
            .and_then(|a| a["id"].as_str())
            .map(str::to_string)
    });
    let Some(target) = target else {
        println!("\n没有可测的窗口");
        return Ok(());
    };
    println!("\n目标: {target}");
    cua.grant(&target, Grant::Allow)?;

    let windows = cua.run("get_windows", json!({ "app": target })).await?;
    println!("窗口: {}", windows);

    let tree = cua.run("get_tree", json!({ "app": target })).await?;
    let elements = tree["elements"].as_array().cloned().unwrap_or_default();
    println!(
        "无障碍元素 {} 个（truncated = {}）",
        elements.len(),
        tree["truncated"]
    );
    for el in elements.iter().take(12) {
        println!(
            "  {} | {:12} | {:24} | {:?}",
            el["id"].as_str().unwrap_or("-"),
            el["role"].as_str().unwrap_or("-"),
            el["name"]
                .as_str()
                .unwrap_or("")
                .chars()
                .take(24)
                .collect::<String>(),
            el["rect"],
        );
    }

    // 截图只在树空的时候才值得看：树能读到就说明 UIA 通了。
    match cua.run("screenshot", json!({ "app": target })).await {
        Ok(shot) => {
            let bytes = shot["image"].as_str().map(str::len).unwrap_or(0);
            println!(
                "\n截图 {}×{}，base64 {} 字节",
                shot["width"], shot["height"], bytes
            );
        }
        Err(e) => println!("\n截图失败: {e}"),
    }

    Ok(())
}
