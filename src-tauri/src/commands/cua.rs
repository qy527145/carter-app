// ---------------------------------------------------------------------------
// 电脑操作（computer use）
//
// 只是转调 `carter_app_core::cua` —— 平台探测、窗口枚举、授权表都在那边。
// 这个文件存在的理由只有两个：把错误转成字符串，以及让前端能 invoke 到。
// ---------------------------------------------------------------------------

#[tauri::command]
pub(crate) fn cua_status() -> carter_app_core::cua::Status {
    carter_app_core::cua::status()
}

#[tauri::command]
pub(crate) async fn list_cua_apps() -> Result<Vec<carter_app_core::cua::App>, String> {
    carter_app_core::cua::apps().await
}

#[tauri::command]
pub(crate) fn list_cua_grants() -> Vec<carter_app_core::cua::GrantRow> {
    carter_app_core::cua::grants()
}

#[tauri::command]
pub(crate) fn request_cua_permission(
    kind: String,
) -> Result<Vec<carter_app_core::cua::Permission>, String> {
    carter_app_core::cua::request_permission(&kind)
}

#[tauri::command]
pub(crate) fn set_cua_grant(app: String, allow: bool) -> Result<(), String> {
    carter_app_core::cua::set_grant(&app, allow)
}

#[tauri::command]
pub(crate) fn revoke_cua_grant(app: String) -> Result<(), String> {
    carter_app_core::cua::revoke(&app)
}
