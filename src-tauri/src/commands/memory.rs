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
