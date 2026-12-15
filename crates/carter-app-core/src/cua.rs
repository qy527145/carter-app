//! 界面侧要用的 computer use 操作：平台能力、窗口清单、授权表。
//!
//! 业务逻辑放在这里，`src-tauri` 只做取参数与转调（见 AGENTS.md 第 1 条）。
//!
//! ## 授权为什么必须是界面上的事
//!
//! 契约层默认拒绝：没有记录的应用一律 `APP_ACCESS_DENIED`。这条规则只有在
//! **用户能看见并点同意**的时候才成立 —— 否则模型每次都会撞墙，用户只能去手改
//! JSON。所以这个模块存在的意义就是给设置页提供「有哪些窗口 / 哪些已授权」。

use carter_cua::{Admission, Cua, Grant, GrantStore, driver};
use serde::Serialize;

use crate::paths;

#[derive(Debug, Serialize)]
pub struct Status {
    /// 当前平台有没有真正能用的驱动。false 时工具池里根本不会出现 `cua`。
    pub supported: bool,
    pub platform: String,
    /// 支持的动作名。界面据此说明「这台机器能做到什么」。
    pub methods: Vec<String>,
    pub app_level_accessibility: bool,
    pub system_input: bool,
    /// 授权表的位置。没有记录的应用需要在这里面才会被放行。
    pub grants_path: String,
    /// 不能用时的一句原因（NullDriver 把「缺什么」写在这里）。
    pub reason: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct App {
    /// 窗口句柄。**只用来此刻定位这个窗口**，不要拿来当授权的键。
    pub id: String,
    /// 稳定身份（可执行文件路径 / bundle id）。授权按它记账。
    pub identity: String,
    pub name: String,
    pub pid: u32,
}

#[derive(Debug, Serialize)]
pub struct GrantRow {
    pub app: String,
    pub allow: bool,
}

pub fn grants_path() -> std::path::PathBuf {
    paths::app_home().join("cua-grants.json")
}

pub fn status() -> Status {
    let caps = driver::platform_driver().capabilities();
    let supported = !caps.methods.is_empty();
    Status {
        supported,
        // 不能用的时候，NullDriver 把「缺什么」写在 keystroke_notation 里 ——
        // 那句是给用户照着做的，直接摆到界面上比一句 "unsupported" 有用。
        reason: (!supported).then(|| caps.keystroke_notation.clone()),
        platform: format!("{:?}", caps.platform),
        methods: caps.methods,
        app_level_accessibility: caps.app_level_accessibility,
        system_input: caps.system_input,
        grants_path: grants_path().to_string_lossy().to_string(),
    }
}

/// 界面用的那份门面。截图准入给 `text_only` —— 列窗口不需要图，
/// 也就不会因为当前模型不支持视觉而在设置页里报一个看不懂的错。
fn cua() -> Cua {
    Cua::new(
        driver::platform_driver(),
        GrantStore::open(grants_path()),
        Admission::text_only(),
    )
}

/// 当前能看到的窗口。设置页拿它给用户勾选。
pub async fn apps() -> Result<Vec<App>, String> {
    let out = cua()
        .run("list_apps", serde_json::json!({}))
        .await
        .map_err(|e| e.to_model_string())?;
    Ok(out["apps"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|a| App {
                    id: a["id"].as_str().unwrap_or_default().to_string(),
                    identity: a["identity"].as_str().unwrap_or_default().to_string(),
                    name: a["name"].as_str().unwrap_or_default().to_string(),
                    pid: a["pid"].as_u64().unwrap_or(0) as u32,
                })
                .collect()
        })
        .unwrap_or_default())
}

/// 已保存的授权。没有记录的应用不在这个表里（默认拒绝）。
pub fn grants() -> Vec<GrantRow> {
    GrantStore::open(grants_path())
        .list()
        .into_iter()
        .map(|(app, grant)| GrantRow {
            app,
            allow: grant == Grant::Allow,
        })
        .collect()
}

pub fn set_grant(app: &str, allow: bool) -> Result<(), String> {
    let mut store = GrantStore::open(grants_path());
    store
        .set(app, if allow { Grant::Allow } else { Grant::Deny })
        .map_err(|e| e.to_model_string())
}

pub fn revoke(app: &str) -> Result<(), String> {
    let mut store = GrantStore::open(grants_path());
    store.revoke(app).map_err(|e| e.to_model_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_never_panics_on_any_platform() {
        let s = status();
        // Windows 上必须有动作；其它平台允许是空的，但字段要齐。
        assert_eq!(s.supported, !s.methods.is_empty());
        assert!(!s.platform.is_empty());
    }

    #[test]
    fn grants_round_trip_through_the_file() {
        // 用临时目录，别动用户真实的授权表。
        let tmp = std::env::temp_dir().join(format!("carter-cua-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let path = tmp.join("grants.json");

        let mut store = GrantStore::open(&path);
        store.set("1234", Grant::Allow).unwrap();
        let rows: Vec<GrantRow> = GrantStore::open(&path)
            .list()
            .into_iter()
            .map(|(app, grant)| GrantRow {
                app,
                allow: grant == Grant::Allow,
            })
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].app, "1234");
        assert!(rows[0].allow);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
