use std::sync::atomic::{AtomicBool, Ordering};

use base64::Engine as _;

use crate::prelude::*;

// ---------------------------------------------------------------------------
// 语音合成与文档识别（DeepSeek 的 `/v1/tools/*`）
//
// 三个能力共用一把 key、一个地址（见 core 的 `app_settings::tools_ready`）：
//
//   * 转写 → `input::transcribe_audio`（它在 `stt.rs` 里同时支持两条线）
//   * 朗读 → 本文件：流式 PCM，边合成边发事件，前端按 Web Audio 排着播
//   * 识别 → 本文件：选一个文件，后端读盘直传，回来的文字拼进消息
//
// 朗读走事件而不是返回值：一段十几秒的回答，等整段合成完再交回去就失去了
// 「边合成边播」的意义。命令本身仍然 await 到结束，返回值只带最终统计。
// ---------------------------------------------------------------------------

/// 前端订阅的朗读事件。改这里必须同步改 `src/lib/api/input.ts` 的 `SPEAK_EVENT`。
pub(crate) const SPEAK_EVENT: &str = "carter://tts";

/// 正在进行的朗读的取消开关。同一时间只允许一次 —— 界面上也只有一个按钮。
#[derive(Default)]
pub(crate) struct TtsState {
    cancel: Mutex<Option<Arc<AtomicBool>>>,
}

/// 正在进行的**流式会话**，按前端给的 id 存放。
///
/// 与 [`TtsState`] 分开：那一个是「一整段文字一次性送进去」的取消开关，这一个是
/// 「边生成边送文字」的长连接。两者互斥地使用，但语义不同，混成一张表就会让
/// 「取消一段」和「结束一段」变成同一个动作。
///
/// 用 `Arc` 而不是裸 `Mutex`：后台任务结束时要把自己从表里摘掉，而
/// `State<'_>` 借不进 `'static` 的闭包里。
pub(crate) type TtsSessions =
    Arc<Mutex<std::collections::HashMap<String, carter_app_core::tts::Session>>>;

/// 一条朗读事件。`kind` 决定前端怎么处理：
///
/// * `start` 开一段新的播放，`sample_rate` 让前端按同一组数字建 `AudioBuffer`；
/// * `chunk` 是裸 PCM 的 base64（24 kHz / 16 位 / 单声道）；
/// * `done` 收尾；`error` 说清为什么没读成。
#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SpeakEvent {
    Start {
        id: String,
        sample_rate: u32,
    },
    Chunk {
        id: String,
        pcm: String,
    },
    Done {
        id: String,
        bytes: usize,
        secs: f64,
        chars: usize,
    },
    Error {
        id: String,
        message: String,
    },
}

fn emit(app: &tauri::AppHandle, ev: SpeakEvent) {
    // 窗口关掉之后 emit 会失败：那是正常情况，不上报。
    let _ = app.emit(SPEAK_EVENT, ev);
}

/// 朗读一段文字。边合成边把 PCM 推给界面。
///
/// `id` 由前端生成，同一段文字的多个事件靠它对上；点「停止」时前端只 play
/// 自己还在等的那一条。
#[tauri::command]
pub(crate) async fn speak_text(
    app: tauri::AppHandle,
    state: State<'_, TtsState>,
    text: String,
    id: String,
) -> Result<(), String> {
    let settings = AppSettings::load();
    if !settings.tts_ready() {
        let message = "朗读没有开启（设置 → 语音 → 接口密钥）".to_string();
        emit(
            &app,
            SpeakEvent::Error {
                id,
                message: message.clone(),
            },
        );
        return Err(message);
    }

    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut slot) = state.cancel.lock() {
        // 上一次还在跑就先让它停：两个声音叠在一起没有意义。
        if let Some(prev) = slot.replace(cancel.clone()) {
            prev.store(true, Ordering::SeqCst);
        }
    }

    emit(
        &app,
        SpeakEvent::Start {
            id: id.clone(),
            sample_rate: carter_app_core::tts::PCM_SAMPLE_RATE,
        },
    );

    let cfg = match carter_app_core::tts::Config::from_settings(&settings) {
        Ok(c) => c,
        Err(e) => {
            emit(
                &app,
                SpeakEvent::Error {
                    id,
                    message: e.clone(),
                },
            );
            return Err(e);
        }
    };

    let emit_app = app.clone();
    let emit_id = id.clone();
    let flag = cancel.clone();
    let result = carter_app_core::tts::stream(&cfg, &text, move |chunk| {
        if flag.load(Ordering::Relaxed) {
            return false;
        }
        emit(
            &emit_app,
            SpeakEvent::Chunk {
                id: emit_id.clone(),
                pcm: base64::engine::general_purpose::STANDARD.encode(chunk),
            },
        );
        true
    })
    .await;

    // 只清自己的那个开关：期间可能已经有新的一次朗读接管了槽位。
    if let Ok(mut slot) = state.cancel.lock()
        && slot.as_ref().is_some_and(|f| Arc::ptr_eq(f, &cancel))
    {
        *slot = None;
    }

    match result {
        Ok(done) => {
            emit(
                &app,
                SpeakEvent::Done {
                    id,
                    bytes: done.bytes,
                    secs: done.secs,
                    chars: done.chars,
                },
            );
            Ok(())
        }
        Err(e) => {
            emit(
                &app,
                SpeakEvent::Error {
                    id,
                    message: e.clone(),
                },
            );
            Err(e)
        }
    }
}

/// 停止正在进行的朗读。没有在跑时什么也不做。
#[tauri::command]
pub(crate) fn stop_tts(state: State<'_, TtsState>) {
    if let Ok(slot) = state.cancel.lock()
        && let Some(flag) = slot.as_ref()
    {
        flag.store(true, Ordering::SeqCst);
    }
}

// ---------------------------------------------------------------------------
// 流式会话（WebSocket）
//
// 四个命令对应一段朗读的四个动作：开、送一句、说完了、不要了。文字**可以**
// 在回答还没写完时一段段送进来 —— 这是它区别于 `speak_text` 的全部意义。
//
// 音频仍然走 `carter://tts` 的 `chunk` 事件，前端不需要区分这两条路。
// ---------------------------------------------------------------------------

/// 开一段流式朗读。`id` 由前端给，之后用同一个 id 送文字。
///
/// **必须是 async 命令**：`tts::open` 要在 Tokio 运行时里 spawn 后台任务。
/// 同步命令跑在主线程上，那里没有 reactor，`tokio::spawn` 会 panic 并且是
/// 进程级 abort —— 表现就是「说一句话应用直接退出」。
///
/// 连接是异步建立的：这里立刻返回，连不上会以 `error` 事件的形式回来。这样
/// 界面能先画出「正在说」的状态，而不是卡在一个没有反馈的等待上。
#[tauri::command]
pub(crate) async fn tts_open(
    app: tauri::AppHandle,
    state: State<'_, TtsSessions>,
    id: String,
) -> Result<(), String> {
    let settings = AppSettings::load();
    if !settings.tts_ready() {
        return Err("朗读没有开启（设置 → 语音 → 接口密钥）".into());
    }
    let cfg = carter_app_core::tts::Config::from_settings(&settings)?;

    emit(
        &app,
        SpeakEvent::Start {
            id: id.clone(),
            sample_rate: carter_app_core::tts::PCM_SAMPLE_RATE,
        },
    );

    let sessions = state.inner().clone();
    let audio_app = app.clone();
    let audio_id = id.clone();
    let end_app = app.clone();
    let end_id = id.clone();
    let session = carter_app_core::tts::open(
        cfg,
        move |pcm| {
            emit(
                &audio_app,
                SpeakEvent::Chunk {
                    id: audio_id.clone(),
                    pcm: base64::engine::general_purpose::STANDARD.encode(pcm),
                },
            );
        },
        move |result| {
            match result {
                Ok(done) => emit(
                    &end_app,
                    SpeakEvent::Done {
                        id: end_id.clone(),
                        bytes: done.bytes,
                        secs: done.secs,
                        chars: done.chars,
                    },
                ),
                Err(message) => emit(
                    &end_app,
                    SpeakEvent::Error {
                        id: end_id.clone(),
                        message,
                    },
                ),
            }
            if let Ok(mut map) = sessions.lock() {
                map.remove(&end_id);
            }
        },
    )?;

    if let Ok(mut map) = state.inner().lock() {
        // 同 id 的旧会话先取消：重复点「朗读」不该让两段声音叠在一起。
        if let Some(old) = map.insert(id, session) {
            old.cancel();
        }
    }
    Ok(())
}

/// 送一句文字进去。返回 false 表示这段会话已经结束（连不上、或被取消了）。
#[tauri::command]
pub(crate) fn tts_say(state: State<'_, TtsSessions>, id: String, text: String) -> bool {
    let Ok(map) = state.inner().lock() else {
        return false;
    };
    map.get(&id).is_some_and(|s| s.say(&text))
}

/// 文字送完了。之后仍会继续收音频，直到服务端发 `finish`。
#[tauri::command]
pub(crate) fn tts_finish(state: State<'_, TtsSessions>, id: String) {
    if let Ok(map) = state.inner().lock()
        && let Some(s) = map.get(&id)
    {
        s.finish();
    }
}

/// 不要了：关连接。已经收到的音频保留，前端自己决定播完还是立刻掐掉。
#[tauri::command]
pub(crate) fn tts_cancel(state: State<'_, TtsSessions>, id: String) {
    let session = state.inner().lock().ok().and_then(|mut m| m.remove(&id));
    if let Some(s) = session {
        s.cancel();
    }
}

/// 一次朗读配置的测试结果。
///
/// 与转写的测试同一个道理：测的是**输入框里还没保存**的那份配置。成功时把
/// 合成回来的音频包成 WAV data URL 一并带回，界面上就能直接试听这个音色。
#[derive(Serialize)]
pub(crate) struct TtsTestOutcome {
    pub endpoint: String,
    pub latency_ms: u64,
    pub ok: bool,
    pub bytes: usize,
    pub secs: f64,
    pub chars: usize,
    pub data_url: Option<String>,
    pub error: Option<String>,
}

/// 测试用的一句话。与界面上的提示一致；改一处就要改另一处。
const TTS_SAMPLE: &str = "你好，这是一段语音合成测试。";

#[tauri::command]
pub(crate) async fn test_tts(
    base_url: String,
    api_key: String,
    voice: String,
    draft_proxy: Option<super::input::TestProxyDraft>,
) -> TtsTestOutcome {
    let started = std::time::Instant::now();
    let mut out = TtsTestOutcome {
        endpoint: String::new(),
        latency_ms: 0,
        ok: false,
        bytes: 0,
        secs: 0.0,
        chars: 0,
        data_url: None,
        error: None,
    };
    let cfg = match carter_app_core::tts::Config::new(&base_url, &api_key, &voice) {
        Ok(c) => c,
        Err(e) => {
            out.error = Some(e);
            return out;
        }
    };
    out.endpoint = cfg.endpoint();

    // 代理用输入框里那份（没传就按已保存的设置）。
    let proxy = draft_proxy.and_then(super::input::TestProxyDraft::resolve);
    let mut pcm: Vec<u8> = Vec::new();
    let result = carter_app_core::tts::stream_with(&cfg, proxy.as_ref(), TTS_SAMPLE, |chunk| {
        pcm.extend_from_slice(chunk);
        true
    })
    .await;
    out.latency_ms = started.elapsed().as_millis() as u64;
    match result {
        Ok(done) => {
            out.ok = true;
            out.bytes = done.bytes;
            out.secs = done.secs;
            out.chars = done.chars;
            let wav = carter_app_core::tts::wrap_wav(&pcm, carter_app_core::tts::PCM_SAMPLE_RATE);
            out.data_url = Some(format!(
                "data:audio/wav;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(wav)
            ));
        }
        Err(e) => out.error = Some(e),
    }
    out
}

/// 识别一个文件：PDF / Word / PPT / 图片 → 逐页文字。
///
/// 字节由后端从 `path` 直接读，不经过前端 IPC —— 100 MB 的 base64 足以把
/// webview 卡住，而这条路径本来就在同一台机器上。
#[tauri::command]
pub(crate) async fn ocr_document(path: String) -> Result<carter_app_core::ocr::OcrResult, String> {
    let settings = AppSettings::load();
    if !settings.ocr_ready() {
        return Err("文档识别没有开启（设置 → 语音 → 接口密钥）".into());
    }
    carter_app_core::ocr::recognize_path(
        std::path::Path::new(&path),
        carter_app_core::ocr::Purpose::Text,
    )
    .await
}
