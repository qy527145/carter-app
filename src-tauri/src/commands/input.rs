use crate::prelude::*;

// ---------------------------------------------------------------------------
// 输入框：斜杠命令、@ 文件、图片
// ---------------------------------------------------------------------------

/// `/` 菜单的命令列表：本应用真能执行的内置命令 + 用户自定义命令。
#[tauri::command]
pub(crate) fn list_commands(cwd: Option<String>) -> Vec<carter_app_core::CommandRow> {
    carter_app_core::input::list(&cwd.map(PathBuf::from).unwrap_or_else(default_cwd))
}

/// `@` 菜单的文件/目录列表（相对工作目录的路径，目录带尾随 `/`）。
///
/// `async` 不是为了 await，而是让它跑在异步线程池上：不带 `/` 的查询会
/// 遍历整棵目录树，同步命令会在主线程上做，一敲 `@` 就能把界面卡住。
#[tauri::command]
pub(crate) async fn list_files(
    cwd: Option<String>,
    query: String,
    limit: Option<usize>,
) -> Vec<String> {
    carter_app_core::input::list_files(
        &cwd.map(PathBuf::from).unwrap_or_else(default_cwd),
        &query,
        limit.unwrap_or(50),
    )
}

/// 把粘贴进来的图片存进 carter 的图片库，返回可插进消息文本的 `[img:...]` 引用。
#[tauri::command]
pub(crate) fn save_image(data: String, ext: Option<String>) -> Result<String, String> {
    carter_app_core::images::save_image(&data, ext.as_deref())
}

/// 把一条图片引用读成 data URL 供界面显示。读不到返回 null（文件被清理过等）。
///
/// 与 [`preview_file`] 同理走 `spawn_blocking`：对话正文里每张图都会调它，同步跑在
/// 主线程上会把界面卡住。
#[tauri::command]
pub(crate) async fn read_image(token: String) -> Option<String> {
    tokio::task::spawn_blocking(move || carter_app_core::images::read_image(&token))
        .await
        .ok()
        .flatten()
}

/// 语音转文字：把一段录音发给用户配置的 OpenAI 兼容接口（见 core 的 `stt.rs`）。
///
/// 音频只发到那个地址，本应用不中转、不落盘；接口没配时返回一句能照着做的错误。
#[tauri::command]
pub(crate) async fn transcribe_audio(
    audio: String,
    mime: Option<String>,
) -> Result<String, String> {
    carter_app_core::stt::transcribe(&audio, mime.as_deref().unwrap_or("audio/webm")).await
}

/// 测一段**还没保存**的转写配置：内置真人语音走一遍完整请求，把结果带回去。
///
/// 参数直接来自设置页的输入框，不读 `AppSettings` —— 测试按钮的意义就在于
/// 「先试再存」。HTTP 错误不算 reject：界面要同时显示实际打到的地址与延迟。
///
/// `dialect` 为 `deepseek` 时改用工具接口那一对值（同一把 key 管着转写、朗读、
/// 文档识别），`base_url` / `model` / `api_key` 三个参数因此可能为空。
#[tauri::command]
pub(crate) async fn test_stt(
    base_url: String,
    model: String,
    api_key: String,
    dialect: Option<String>,
    tool_base_url: Option<String>,
    tool_api_key: Option<String>,
    draft: Option<TestProxyDraft>,
) -> carter_app_core::stt::TestOutcome {
    let dialect = carter_app_core::stt::Dialect::from_setting(dialect.as_deref().unwrap_or(""));
    carter_app_core::stt::test(
        carter_app_core::stt::Config::from_parts(
            dialect,
            &base_url,
            &model,
            &api_key,
            tool_base_url.as_deref().unwrap_or(""),
            tool_api_key.as_deref().unwrap_or(""),
        ),
        draft.and_then(TestProxyDraft::resolve),
    )
    .await
}

/// 「测试」按钮用的代理草稿：来自输入框里还没保存的那份。
/// 没传就回落到已保存的默认代理（`None`）。
#[derive(serde::Deserialize)]
pub(crate) struct TestProxyDraft {
    mode: Option<String>,
    url: Option<String>,
}

impl TestProxyDraft {
    pub(crate) fn resolve(self) -> Option<carter_app_core::proxy::Resolved> {
        let mode = self.mode?;
        let settings = carter_app_core::app_settings::AppSettings::load();
        let local =
            carter_app_core::proxy::Setting::from_raw(&mode, self.url.as_deref().unwrap_or(""));
        Some(carter_app_core::proxy::resolve(
            &local,
            &settings.proxy_setting(),
        ))
    }
}

/// 文件预览：点击变更条里的一行时打开。
///
/// 读的是**现在磁盘上的内容**，不是历史快照 —— 预览要回答的是「它现在什么样」。
/// 返回的是可渲染的形状（文本 / 图片 data URL / 二进制 / 消失 / 读失败），
/// 前端不需要自己判断文件类型。
///
/// `async` + `spawn_blocking`：对话正文里的图片也走这一条（见 `src/components/Media.tsx`），
/// 而一张图要读盘 + base64（可以到十几 MB）。同步命令跑在主线程上，几张图就能把整个
/// 界面卡住。
#[tauri::command]
pub(crate) async fn preview_file(
    cwd: Option<String>,
    path: String,
) -> carter_app_core::FilePreview {
    let cwd = cwd.map(PathBuf::from).unwrap_or_else(default_cwd);
    let fallback = path.clone();
    tokio::task::spawn_blocking(move || carter_app_core::preview::preview(&cwd, &path))
        .await
        .unwrap_or_else(|e| carter_app_core::FilePreview::Error {
            path: fallback,
            message: format!("读取中断：{e}"),
        })
}

/// 变更条的固定忽略名单，给设置页展示用。
///
/// 从核心拿，不在前端抄一份 —— 抄的那份迟早和真实行为对不上，而「界面上写着会
/// 忽略、实际上没忽略」比不显示更糟（与工具页同一个道理）。
#[derive(serde::Serialize)]
pub(crate) struct ChangeRules {
    dirs: Vec<String>,
    files: Vec<String>,
}

#[tauri::command]
pub(crate) fn change_rules() -> ChangeRules {
    ChangeRules {
        dirs: carter_app_core::changes::builtin_ignored_dirs()
            .iter()
            .map(|s| s.to_string())
            .collect(),
        files: carter_app_core::changes::builtin_ignored_files()
            .iter()
            .map(|s| s.to_string())
            .collect(),
    }
}

/// 某个文件从第 `since` 轮起累计的 diff：点开预览时按需算（见 core 的 `changes.rs`）。
///
/// 只有 cwd 在 git 仓库里、且那几轮记下了基线时才有结果；其余情况返回
/// `unavailable` 与一句人话原因。`spawn_blocking`：要起 git 进程，别占着
/// async 的工作线程。
#[tauri::command]
pub(crate) async fn file_diff(
    session_id: String,
    since: u32,
    cwd: String,
    path: String,
) -> carter_app_core::FileDiff {
    let fallback = path.clone();
    tokio::task::spawn_blocking(move || {
        carter_app_core::changes::diff_for(&session_id, since, std::path::Path::new(&cwd), &path)
    })
    .await
    .unwrap_or_else(|_| carter_app_core::FileDiff::Unavailable {
        path: fallback,
        reason: "计算 diff 失败".into(),
    })
}

/// 把一个文件恢复到本轮开始之前（见 core 的 `changes::revert_file`）。
///
/// `spawn_blocking`：要起 git 进程并写文件。失败的原因原样返回 —— 「没有基线」
/// 与「路径越界」是用户要能看懂的两句不同的话。
#[tauri::command]
pub(crate) async fn revert_file(
    session_id: String,
    since: u32,
    cwd: String,
    path: String,
) -> Result<carter_app_core::RevertOutcome, String> {
    tokio::task::spawn_blocking(move || {
        carter_app_core::changes::revert_file(&session_id, since, std::path::Path::new(&cwd), &path)
    })
    .await
    .map_err(|e| format!("撤回失败：{e}"))?
}

/// 区域截图：调系统自带的截图工具，返回一张 `data:image/png;base64,…`。
///
/// 选区交互交给系统工具（见 core 的 `screenshot.rs`）：行为与用户平时截图一致，
/// 也不用自己画一层全屏遮罩。用户取消时返回一句人话，界面直接提示即可。
///
/// **截之前先把 Carter 收起来**：截的是整块屏幕，自己的窗口盖在上面就白截了。
/// 用户常常正是想让 Carter 让开、好截它背后的东西。截完（含取消、失败）放回来。
#[tauri::command]
pub(crate) async fn capture_region(webview: tauri::WebviewWindow) -> Result<String, String> {
    let hidden = crate::hide_for_capture(&webview.app_handle().clone());
    if !hidden.windows.is_empty() {
        tokio::time::sleep(crate::HIDE_SETTLE).await;
    }
    // 不能用 `?`：失败也要先把窗口放回来，否则用户点一下截图，应用就没了。
    let shot = tokio::task::spawn_blocking(carter_app_core::screenshot::capture_region_data_url)
        .await
        .unwrap_or_else(|e| Err(format!("截图失败：{e}")));
    crate::restore_after_capture(hidden);
    shot
}
