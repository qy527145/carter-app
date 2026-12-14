//! 个人日记：列表、正文、待整理概览、手动整理。
//!
//! 自动整理只在「这一天过去之后」发生（跨天或下次启动）；这里的 `diary_write` 是
//! 用户主动点「现在整理」，连今天也一起整理。

use crate::prelude::*;

use carter_app_core::diary;

#[tauri::command]
pub(crate) fn diary_list() -> Vec<diary::DiaryDay> {
    diary::list()
}

#[tauri::command]
pub(crate) fn diary_read(day: String) -> Option<String> {
    diary::read_day(&day)
}

#[tauri::command]
pub(crate) fn diary_pending() -> diary::PendingView {
    diary::pending_view()
}

#[tauri::command]
pub(crate) async fn diary_write(
    shell: State<'_, Arc<AppShell>>,
    day: Option<String>,
) -> Result<usize, String> {
    diary::write_now(shell.inner(), day).await
}
