use crate::prelude::*;

// ---------------------------------------------------------------------------
// 应用信息
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub(crate) struct AppInfo {
    name: &'static str,
    version: &'static str,
    /// 默认工作目录（会话按目录分文件存）。
    default_cwd: String,
    /// 当前配置里的默认模型引用。
    default_model: String,
    /// 默认模型还不能拿来对话时缺什么（没配模型、没填密钥之类）；能用时是 `None`。
    setup_hint: Option<String>,
    /// 配置文件位置。设置页要把这条路径显示出来 —— 有些事只能去文件里做。
    config_path: String,
    /// 与 carter 命令行共享的数据根目录。
    ///
    /// 由后端给出而不是前端拿 home 拼：分隔符必须是当前平台的，前端硬编码
    /// `\` 或 `/` 会在另一套系统上显示成 `/Users/x\.carter` 这种混排。
    carter_home: String,
    /// 应用私有目录（报文抓包、界面设置）。
    app_home: String,
    config_exists: bool,
    models_cache_exists: bool,
    /// 界面设置随应用信息一起返回，省掉启动时的一次往返（否则主题会闪一下）。
    settings: AppSettings,
    /// models.dev 缓存是哪次、从哪拉的；从没记录过时是 `None`。
    models_meta: Option<catalog::CacheMeta>,
    /// 编进安装包的目录快照是哪天的。
    models_snapshot_date: &'static str,
}

#[tauri::command]
pub(crate) fn app_info(shell: State<'_, Arc<AppShell>>) -> AppInfo {
    let config = shell.config.load();
    let meta = catalog::cache_meta();
    let config_path = config_edit::config_path();
    AppInfo {
        name: "carter-app",
        version: env!("CARGO_PKG_VERSION"),
        default_cwd: default_cwd().to_string_lossy().to_string(),
        default_model: config.agent.model.clone(),
        setup_hint: config_edit::setup_hint(&config),
        config_path: config_path.to_string_lossy().to_string(),
        carter_home: carter::config::paths::carter_home()
            .to_string_lossy()
            .to_string(),
        app_home: carter_app_core::paths::app_home()
            .to_string_lossy()
            .to_string(),
        config_exists: config_path.exists(),
        models_cache_exists: carter::config::paths::models_cache_path().exists(),
        settings: AppSettings::load(),
        models_meta: meta,
        models_snapshot_date: catalog::builtin_snapshot_date(),
    }
}

/// 开发用：打开 WebView 的开发者工具。
///
/// 应用接管右键菜单之后，默认菜单里那个「检查元素」也没了。前端只在 dev 构建里
/// 挂这个入口（见 `src/components/ui/ContextMenu.tsx`）。
///
/// `WebviewWindow::open_devtools` 这个方法本身只在**开了 `devtools` feature**
/// 的构建里存在（debug 构建默认开，release 不开）。所以这里必须按
/// `debug_assertions` 分叉，否则 `tauri build` 会直接编译不过 —— 不是「调用
/// 没有效果」，而是整个 release 包构建失败。
#[tauri::command]
pub(crate) fn open_devtools(webview: tauri::WebviewWindow) -> Result<(), String> {
    #[cfg(debug_assertions)]
    {
        webview.open_devtools();
        Ok(())
    }
    #[cfg(not(debug_assertions))]
    {
        // 正式包里前端根本不会挂这个入口；真被调到也只回一句说明。
        let _ = webview;
        Err("正式包不提供开发者工具".into())
    }
}

// ---------------------------------------------------------------------------
// 界面设置
//
// 只有写入口 —— 读走 `app_info`，它把设置一起带回来（省掉启动时的一次往返，
// 否则主题会在首帧闪一下）。
// ---------------------------------------------------------------------------

#[tauri::command]
pub(crate) fn set_app_settings(settings: AppSettings) -> Result<(), String> {
    settings.save()
}

/// 系统当前检测到的代理地址。设置页拿它把「跟随系统代理」实际会连到哪里写出来。
#[tauri::command]
pub(crate) fn system_proxy() -> Option<String> {
    carter_app_core::proxy::system_proxy_url()
}

// ---------------------------------------------------------------------------
// 多窗口
// ---------------------------------------------------------------------------

/// 把一个会话在独立窗口里打开。
///
/// 主窗口与侧栏都按「单会话」设计；这里不是要变成多会话同时可见，而是给「一边跑
/// 长任务、一边开另一条对话查东西」留一条路 —— 新窗口只承载那一条会话，关掉即回。
///
/// 同一个会话重复点只把已有窗口提到前面，不开第二个：两个窗口同时驱动同一条
/// 会话会抢同一个 runner。
#[tauri::command]
pub(crate) fn open_session_window(
    app: tauri::AppHandle,
    session_id: String,
    title: Option<String>,
) -> Result<(), String> {
    let label = session_window_label(&session_id);
    if let Some(win) = app.get_webview_window(&label) {
        let _ = win.unminimize();
        let _ = win.set_focus();
        return Ok(());
    }
    let url = tauri::WebviewUrl::App(
        format!("index.html?session={}", percent_encode(&session_id)).into(),
    );
    tauri::WebviewWindowBuilder::new(&app, &label, url)
        .title(
            title
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| "Carter".into()),
        )
        .inner_size(1180.0, 780.0)
        .min_inner_size(900.0, 600.0)
        .build()
        .map_err(|e| format!("开新窗口失败：{e}"))?;
    Ok(())
}

/// 窗口 label 只允许 `[A-Za-z0-9-/:_]`；会话 id 里出现别的字符就换成 `_`。
fn session_window_label(session_id: &str) -> String {
    let safe: String = session_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '/') {
                c
            } else {
                '_'
            }
        })
        .collect();
    // 前缀固定：能力清单按 `session-*` 授权，别的窗口不该沾这条规则。
    format!("session-{safe}")
}

/// 会话 id 放进 URL 的查询参数：只保留不会改变 URL 结构的字符。
fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// 用户自定义样式表（`~/.carter-app/custom.css`）。没有就返回 `None`。
///
/// 这是界面的最小扩展点：只覆盖样式、不执行脚本，改坏了删掉文件就恢复原样。
#[tauri::command]
pub(crate) fn custom_css() -> Option<String> {
    std::fs::read_to_string(carter_app_core::paths::custom_css_path()).ok()
}
