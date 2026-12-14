//! 个人档案：按领域分目录的 Markdown，以及手动触发整理 / 初始化。

use crate::prelude::*;

use carter_app_core::memory;

#[tauri::command]
pub(crate) fn memory_files() -> Vec<memory::MemoryDomain> {
    memory::list()
}

/// 读某个领域目录下的一篇文章。`dir` 是领域目录名，`file` 是该目录里的文件名。
#[tauri::command]
pub(crate) fn memory_file_read(dir: String, file: String) -> Result<String, String> {
    memory::read_doc(&dir, &file)
}

#[tauri::command]
pub(crate) fn memory_progress() -> memory::State {
    memory::load_state()
}

/// 手动整理一次：把还没读过的日记交给「记忆整理」会话。没有新日记时返回 `None`。
///
/// 与初始化一样是一条真实会话：能分文件写、写错了自己重试。自动触发也发到同一条。
#[tauri::command]
pub(crate) async fn memory_consolidate(
    shell: State<'_, Arc<AppShell>>,
) -> Result<Option<String>, String> {
    memory::consolidate::open(shell.inner())
}

/// 从历史对话与本机数据建立第一版档案：开一条会话去做，返回会话 id。
///
/// 会话里它用通用的 `read_file` / `write_file` / `bash` 直接写 Markdown —— 记忆不
/// 再有自己的专用工具。
///
/// **必须是 `async fn`**：`start_session` 要 tokio runtime，Tauri 的同步命令
/// 不在 runtime 里跑（见 `session::start_session` 开头的检查）。
#[tauri::command]
pub(crate) async fn memory_bootstrap(shell: State<'_, Arc<AppShell>>) -> Result<String, String> {
    memory::bootstrap::start_chat(shell.inner())
}
