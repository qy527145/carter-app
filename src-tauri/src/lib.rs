//! Tauri 外壳：命令层 + 事件桥。
//!
//! 这一层刻意保持很薄 —— 每个命令做三件事：取参数、转给 `carter-app-core`、
//! 把错误转成字符串。真正的状态与编排在 `carter-app-core` 里，那里不依赖 Tauri，
//! 可以脱离 webview 测。

use std::path::PathBuf;

use tauri::{Emitter, Manager};

use carter_app_core::app_settings::AppSettings;
use carter_app_core::{AppEvent, AppShell};

/// 前端订阅的事件名。
///
/// 字符串字面量散落两边，改名会**静默**破坏订阅（前端不再收到任何事件，也不报错）。
/// 改这里就必须同步改 `src/lib/api.ts` 里的 `EVENT_NAME`。
const CARTER_EVENT: &str = "carter://event";

/// 全局快捷键截好了一张图，载荷是图片 token。
///
/// 与上面那条总线**分开**：总线上的东西是「会话/助理发生了什么」，界面收到都要
/// 更新某一份状态；而这条只是一次输入框操作，混进去会让 `AppEvent` 里多一个与
/// 会话无关的分支。同样要同步改 `src/lib/api.ts` 里的 `SHOT_EVENT`。
const SHOT_EVENT: &str = "carter://shot";

/// 截图快捷键的默认键位。换成别的键的唯一理由是撞车（很多 IDE 用 Ctrl+Alt+S），
/// 所以留了 `CARTER_SHOT_SHORTCUT` 可改，见 README 的环境变量表。
const SHOT_SHORTCUT_DEFAULT: &str = "Ctrl+Alt+Shift+S";

/// 桌面应用没有「当前工作目录」这个概念 —— 进程的 cwd 取决于从哪启动的，
/// 用户不会预期会话记在 `/` 或 `C:\Windows\System32` 下。默认落在家目录。
/// 日志写进 `~/.carter-app/app.log`。
///
/// 桌面应用没有终端，不装订阅者的话 `tracing::warn!` 全都丢掉 —— 出了「会话被打断」
/// 「工单失败」这类问题，事后无据可查。只记 info 及以上，`CARTER_LOG` 可以改；
/// 每次启动超过 5 MB 就截掉重来，不做轮转。
fn init_logging() {
    use tracing_subscriber::EnvFilter;
    let path = carter_app_core::paths::app_home().join("app.log");
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let too_big = std::fs::metadata(&path).is_ok_and(|m| m.len() > 5 * 1024 * 1024);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(!too_big)
        .write(true)
        .truncate(too_big)
        .open(&path);
    let Ok(file) = file else { return };
    let filter = EnvFilter::try_from_env("CARTER_LOG")
        .unwrap_or_else(|_| EnvFilter::new("info,carter_app_core=info,carter=warn"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false)
        .with_writer(std::sync::Mutex::new(file))
        .try_init();
}

fn default_cwd() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// 截图快捷键。`CARTER_SHOT_SHORTCUT` 写坏了就退回默认键，**不能让应用起不来** ——
/// 一个可选的便利功能没配上，代价不该是整个程序打不开。
#[cfg(desktop)]
fn shot_shortcut() -> tauri_plugin_global_shortcut::Shortcut {
    use std::str::FromStr;
    let raw = std::env::var("CARTER_SHOT_SHORTCUT").unwrap_or_default();
    let raw = raw.trim();
    if !raw.is_empty()
        && let Ok(shortcut) = tauri_plugin_global_shortcut::Shortcut::from_str(raw)
    {
        return shortcut;
    }
    tauri_plugin_global_shortcut::Shortcut::from_str(SHOT_SHORTCUT_DEFAULT)
        .expect("默认截图快捷键写错了")
}

/// 藏起来等截图的那批窗口。`focused` 记着原来谁有焦点，截完还给谁。
pub(crate) struct HiddenWindows {
    windows: Vec<tauri::WebviewWindow>,
    focused: Option<tauri::WebviewWindow>,
}

/// 截图前把 Carter 的窗口全收起来。
///
/// 不只收发起截图的那一个：独立会话窗口、助理面板都可能摆在同一块屏幕上，
/// 它们一样会被截进去。返回的这批要交给 [`restore_after_capture`] 放回来。
pub(crate) fn hide_for_capture(app: &tauri::AppHandle) -> HiddenWindows {
    let mut hidden = HiddenWindows {
        windows: Vec::new(),
        focused: None,
    };
    for (_, window) in app.webview_windows() {
        if !window.is_visible().unwrap_or(false) {
            continue;
        }
        if window.is_focused().unwrap_or(false) {
            hidden.focused = Some(window.clone());
        }
        let _ = window.hide();
        hidden.windows.push(window);
    }
    hidden
}

/// 把 [`hide_for_capture`] 收起来的窗口放回去。成功、失败、用户取消都走这条 ——
/// 少走一次，用户点一下截图整个应用就从屏幕上消失了。
pub(crate) fn restore_after_capture(hidden: HiddenWindows) {
    for window in &hidden.windows {
        let _ = window.show();
    }
    if let Some(window) = hidden.focused {
        let _ = window.set_focus();
    }
}

/// 窗口从 `hide()` 到真的不在屏幕上，中间隔着一帧合成（Windows 上尤其明显）。
/// 立刻叫截图工具，会把这扇正在淡出的窗口一起截进去。
const HIDE_SETTLE: std::time::Duration = std::time::Duration::from_millis(180);

/// 全局快捷键截一张图，直接挂到输入框上。
///
/// 与输入框那个相机按钮是同一条路，差别只在结果没法顺着返回值带回去 ——
/// 没有哪个前端在 await 这次按键。所以走事件：图先存进图片库，token 推给主窗口，
/// 由输入框自己接住（见 `Composer` 里 `pendingShot` 那一段）。
///
/// **只发给主窗口**：屏幕上的独立会话窗口各有自己的一份前端 store，广播的话每条
/// 对话都会挂上同一张图。代价是焦点在独立窗口时图会落到主窗口 —— 快捷键截的本来
/// 就是「刚刚屏幕上那块」，落在主窗口是它可以接受的归属。
#[cfg(desktop)]
fn capture_to_composer(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let hidden = hide_for_capture(&app);
        if !hidden.windows.is_empty() {
            tokio::time::sleep(HIDE_SETTLE).await;
        }
        let shot =
            tokio::task::spawn_blocking(carter_app_core::screenshot::capture_region_data_url)
                .await
                .unwrap_or_else(|e| Err(format!("截图失败：{e}")));
        restore_after_capture(hidden);
        let outcome = match shot {
            // 用户按 Esc：他不是在要什么东西，不该弹一条提示。
            Err(e) if e.contains("取消") => return,
            Ok(data) => carter_app_core::images::save_image(&data, Some("png")),
            Err(e) => Err(e),
        };
        match outcome {
            Ok(token) => {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.emit(SHOT_EVENT, token);
                }
            }
            Err(e) => {
                let _ = app.emit(CARTER_EVENT, AppEvent::Error { message: e });
            }
        }
    });
}

/// 各命令文件共用的导入。命令散在 `commands/` 下十几个文件里，每个都重抄一遍
/// 这二十行 `use` 只会让「加一个依赖」要改十几处。
pub(crate) mod prelude {
    pub(crate) use std::path::{Path, PathBuf};
    pub(crate) use std::sync::{Arc, Mutex};

    pub(crate) use serde::Serialize;
    pub(crate) use tauri::{Emitter, Manager, State};

    pub(crate) use carter_app_core::app_settings::AppSettings;
    pub(crate) use carter_app_core::catalog;
    pub(crate) use carter_app_core::config_edit::{self, McpDraft, ProviderDraft};
    pub(crate) use carter_app_core::sessions::{self, ExportFormat};
    pub(crate) use carter_app_core::skills::{self, Scan, SkillDraft};
    pub(crate) use carter_app_core::{
        AppEvent, AppShell, Command, MessageView, ProviderDetail, SessionOptions, SessionRow,
    };

    pub(crate) use crate::default_cwd;
}

mod commands;
use commands::*;

// ---------------------------------------------------------------------------
// 共用
// ---------------------------------------------------------------------------

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // 从当前目录向上找 `.env`：`tauri dev` / `cargo run` 都能找到仓库根那份。
    // 发给用户的安装包不读它，所以里面的每个变量都必须在代码里有默认值。
    #[cfg(debug_assertions)]
    let _ = dotenvy::dotenv();

    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default();

    #[cfg(desktop)]
    {
        use tauri_plugin_window_state::StateFlags;
        // 快捷键只解析一次：处理函数每按一次都会跑，别在里面重读环境变量。
        let shot_key = shot_shortcut();
        // 单实例必须最先注册：重复启动时唤起已有窗口（它可能正藏在托盘里），
        // 而不是再起一个进程 —— 两个助理同时盯观察源会重复接单。
        //
        // 只在 release 里开：它按 identifier 判重，开着的话装好的 Carter 一在跑，
        // `bun run dev` 起来的调试版就会去唤起它然后自己退出。
        #[cfg(not(debug_assertions))]
        {
            builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
                show_main(app);
            }));
        }
        builder = builder
            // 记住位置、尺寸、最大化。**不记可见性**：关窗只是藏进托盘，
            // 记住了的话从托盘退出后下次启动窗口就是隐藏的。
            .plugin(
                tauri_plugin_window_state::Builder::new()
                    .with_state_flags(StateFlags::all() - StateFlags::VISIBLE)
                    .build(),
            )
            // 截图快捷键：在哪儿都按得着 —— 用户往往正在看别的窗口，想让 Carter
            // 让开好截它背后那块。键位在 `setup` 里注册（这里注册失败会让整个
            // 应用起不来，而一个被别的程序占掉的快捷键不该有这种代价）。
            .plugin(
                tauri_plugin_global_shortcut::Builder::new()
                    .with_handler(move |app, pressed, event| {
                        if *pressed == shot_key
                            && event.state() == tauri_plugin_global_shortcut::ShortcutState::Pressed
                        {
                            capture_to_composer(app.clone());
                        }
                    })
                    .build(),
            );
    }

    builder
        .plugin(tauri_plugin_opener::init())
        // 选工作目录 / 选文件用。原生选择器比自己拿 list_files 拼一个强得多。
        .plugin(tauri_plugin_dialog::init())
        // 助理只在工单要人处理时出声，走的就是系统通知。
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            init_logging();
            // 截图快捷键单独注册，而不是挂在插件 Builder 上：注册失败（被别的程序
            // 占了）只该记一条日志。挂在 Builder 上会变成插件初始化失败，整个应用
            // 起不来 —— 输入框里那个相机按钮本来就能干同样的事。
            #[cfg(desktop)]
            {
                use tauri_plugin_global_shortcut::GlobalShortcutExt as _;
                let shortcut = shot_shortcut();
                if let Err(e) = app.global_shortcut().register(shortcut) {
                    tracing::warn!(error = %e, "截图快捷键注册失败，可能被别的程序占用了");
                }
            }
            // 一个渠道都没有（首次安装）时先建一个空的起步渠道，给设置页一个现成的位置；
            // 还缺的模型、密钥由界面提示去设置里配。
            if let Err(e) = carter_app_core::config_edit::ensure_starter() {
                tracing::warn!(error = %e, "建起步渠道失败");
            }
            // 配置里有 API Key：老版本留下的 0644 权限顺手收紧到 0600。
            carter_app_core::config_edit::secure_existing();
            // 内置技能 `carter-settings`：教模型把用户口述 / 截图里的设置诉求落到
            // `~/.carter-app/settings.json` 与 `~/.carter/config.toml`。装进用户级
            // 技能根，任意项目的会话都看得到；用户改过的那一份不覆盖。
            match carter_app_core::skills::install_host_skill() {
                Ok(Some(name)) => tracing::info!(skill = %name, "已写入内置技能"),
                Ok(None) => {}
                Err(e) => tracing::warn!(error = %e, "写入内置技能失败"),
            }
            // 配置在启动时读一次。之后每次界面写回都会热重载（`apply_config`）。
            let config = carter::config::Config::load()?;
            let shell = AppShell::new(config);
            app.manage(shell.clone());
            app.manage(DownloadState::default());
            // 朗读的取消开关。同一时间只跑一段，界面上的按钮也只有一个状态。
            app.manage(TtsState::default());
            // 流式朗读会话表（WebSocket）。与上面那个开关分开：一个是「一次性
            // 读完一整段」的取消位，一个是「边生成边送文字」的长连接。
            app.manage(TtsSessions::default());

            // GUI 进程拿不到 shell 启动文件里写的 PATH（见 `platform::ensure_user_paths` 的
            // 说明）。官方 CLI 的安装脚本把二进制放进 `~/.local/bin`，不补这一步的话
            // 「终端里能用、应用里说没装」。
            carter_app_core::platform::ensure_user_paths();

            // 定时任务的后台调度。**和窗口无关**：窗口最小化、切走都不影响它，
            // 到点照常开一条新会话。
            //
            // 用 `tauri::async_runtime::spawn` 而不是核心里的 `spawn_scheduler`：
            // `setup` 跑在主线程上，那里没有 tokio reactor，`tokio::spawn` 会直接
            // panic（启动即崩）。Tauri 自己带一个 runtime，这就是把任务送进去的正路。
            tauri::async_runtime::spawn(carter_app_core::schedules::run_scheduler(shell.clone()));

            // 常驻助理：轮询观察源、评估、开工。同样和窗口无关。
            tauri::async_runtime::spawn(carter_app_core::assistant::runtime::run(shell.clone()));

            // 抓包是只追加的，启动时按「保留 14 天 / 总量 2 GiB」清一次。
            // 放到阻塞线程里：几千个文件删起来不该占着异步运行时。
            let capture = shell.capture.clone();
            tauri::async_runtime::spawn_blocking(move || {
                capture.prune(
                    carter_app_core::capture::CaptureStore::KEEP_DAYS,
                    carter_app_core::capture::CaptureStore::MAX_BYTES,
                );
            });

            // 旧版本建出来的团队观察源要在开跑之前换掉：它们的命令是裸
            // `git pull --ff-only`（只拉不推），节奏也还是旧的。
            carter_app_core::team::init::migrate_sources(&shell);
            if let Err(e) = setup_tray(app) {
                eprintln!("托盘建不起来：{e}");
            }

            // 事件总线 → webview。一条长驻任务，AppShell 的广播接收端跟着它。
            let handle = app.handle().clone();
            let mut rx = shell.subscribe();
            let bus_shell = shell.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    match rx.recv().await {
                        Ok(ev) => {
                            on_assistant_event(&handle, &bus_shell, &ev);
                            let _ = handle.emit(CARTER_EVENT, &ev);
                        }
                        // 慢订阅者被追上时广播会报 Lagged —— 丢的是历史事件，
                        // 后续照常，不该退出循环。
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                            let _ = handle.emit(
                                CARTER_EVENT,
                                &AppEvent::Error {
                                    message: format!("事件积压，丢弃了 {n} 条"),
                                },
                            );
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            });
            // 启动时把托盘标题对齐一次（上次退出时可能还有等人处理的工单）。
            shell.emit(AppEvent::AssistantChanged);

            // 启动后顺手查一次新版本。延后一会儿再查：启动那一瞬要建窗口、
            // 起助理、读配置，抢网络没有意义。查不到（断网、加速站都挂）就
            // 静默算了 —— 用户没在做「检查更新」，不该看到一条报错。
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                if !AppSettings::load().auto_check_update {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_secs(8)).await;
                let settings = AppSettings::load();
                if let Ok(info) =
                    carter_app_core::update::check(env!("CARGO_PKG_VERSION"), &settings).await
                    && !info.asset_name.is_empty()
                {
                    let _ = handle.emit(UPDATE_AVAILABLE, &info);
                }
            });
            Ok(())
        })
        // 关窗 = 收到托盘里，不退出：助理要接着盯观察源。真要退出走托盘菜单的「退出」。
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && window.label() == "main"
            {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            // 应用信息与设置
            app_info,
            open_devtools,
            open_session_window,
            custom_css,
            set_app_settings,
            system_proxy,
            // 自更新
            check_update,
            apply_update,
            cancel_update_download,
            restart_app,
            // 会话
            create_session,
            detach_session,
            open_assistant_chat,
            create_side_session,
            send_command,
            accept_memory,
            close_session,
            list_sessions,
            busy_sessions,
            rename_session,
            fork_session,
            delete_session,
            delete_project,
            search_sessions,
            export_session,
            usage_summary,
            // 渠道 / 模型 / 协议
            list_channels,
            get_provider_detail,
            check_server_tools,
            save_provider,
            delete_provider,
            save_model,
            delete_model,
            list_models,
            test_model,
            set_default_model,
            set_fast_model,
            scene_models,
            set_scene_model,
            get_bash_timeout,
            set_bash_timeout,
            get_compaction,
            set_compaction,
            get_max_output_tokens,
            set_max_output_tokens,
            // 团队目录
            team_status,
            team_health,
            team_repair,
            team_initialize,
            team_overview,
            team_board_html,
            team_my_tasks,
            team_commit,
            team_sync,
            team_set_remote,
            team_people,
            team_join,
            team_rename_me,
            team_act,
            team_inbox,
            // 定时任务
            list_schedules,
            save_schedule,
            delete_schedule,
            toggle_schedule,
            run_schedule,
            // 常驻助理
            get_assistant,
            save_assistant_settings,
            test_decision_model,
            save_assistant_memory,
            get_assistant_episode,
            // 个人日记
            diary_list,
            diary_read,
            diary_pending,
            diary_write,
            // 个人档案
            memory_files,
            memory_file_read,
            memory_progress,
            memory_consolidate,
            memory_bootstrap,
            save_assistant_source,
            delete_assistant_source,
            poll_assistant_source,
            test_assistant_command,
            assistant_ticket_action,
            answer_assistant_escalation,
            save_assistant_policy,
            add_assistant_window,
            close_assistant_window,
            get_assistant_ledger,
            get_assistant_feed,
            send_assistant_briefing,
            push_assistant_now,
            approve_assistant_decision,
            dismiss_assistant_decision,
            new_assistant_episode,
            reassess_assistant_decision,
            refresh_model_catalog,
            list_catalog_models,
            recommended_catalog_models,
            search_catalog_models,
            lookup_metas,
            match_model_metas,
            list_provider_templates,
            detect_catalog_provider,
            fetch_upstream_models,
            // 工具
            list_tools,
            // 电脑操作
            cua_status,
            list_cua_apps,
            list_cua_grants,
            request_cua_permission,
            set_cua_grant,
            revoke_cua_grant,
            // 技能
            list_skills,
            read_skill,
            save_skill,
            toggle_skill,
            delete_skill,
            set_skills_enabled,
            add_skill_root,
            remove_skill_root,
            // IM 连接器
            list_connectors,
            install_connector_cli,
            install_connector_skill,
            login_connector,
            cancel_connector_login,
            logout_connector,
            configure_connector_app,
            add_mail_account,
            remove_mail_account,
            // MCP
            list_mcp_servers,
            save_mcp_server,
            delete_mcp_server,
            // 输入框
            list_commands,
            list_files,
            save_image,
            read_image,
            transcribe_audio,
            test_stt,
            // 朗读与文档识别（DeepSeek 的 /v1/tools/*）
            speak_text,
            stop_tts,
            // 流式朗读会话：开、送句、收尾、取消
            tts_open,
            tts_say,
            tts_finish,
            tts_cancel,
            test_tts,
            ocr_document,
            capture_region,
            preview_file,
            file_diff,
            revert_file,
            change_rules,
            // 报文检视
            list_exchanges,
            get_exchange,
            inspect_exchange,
            capture_usage,
            clear_captures,
        ])
        .build(tauri::generate_context!())
        .expect("error while running tauri application")
        .run(|app, event| {
            // macOS 上点 Dock 图标：窗口藏着的话叫回来。
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                show_main(app);
            }
            let _ = (app, event);
        });
}
