//! 个人档案：整理出来的领域文件，以及手动触发整理。

use crate::prelude::*;

use carter_app_core::memory;

#[tauri::command]
pub(crate) fn memory_files() -> Vec<memory::MemoryFile> {
    memory::list()
}

#[tauri::command]
pub(crate) fn memory_file_read(name: String) -> Option<String> {
    memory::read_file(&name)
}

#[tauri::command]
pub(crate) fn memory_progress() -> memory::State {
    memory::load_state()
}

/// 手动整理一次：把还没读过的日记并进档案。没有新日记时返回空账。
#[tauri::command]
pub(crate) async fn memory_consolidate(
    shell: State<'_, Arc<AppShell>>,
) -> Result<memory::Summary, String> {
    memory::consolidate::run(shell.inner()).await
}

/// 从历史对话与本机数据建立第一版档案：开一条会话去做，返回会话 id。
///
/// 不再走一次隐藏的单轮调用 —— 那个要求模型一口气回完整 JSON，遇到推理型模型
/// 只会得到「模型没有给出回答」。会话里它可以用 `memory_archive` 分文件读写。
#[tauri::command]
pub(crate) fn memory_bootstrap(shell: State<'_, Arc<AppShell>>) -> Result<String, String> {
    memory::bootstrap::start_chat(shell.inner())
}
