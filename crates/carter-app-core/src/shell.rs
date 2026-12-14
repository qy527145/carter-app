//! 应用状态根。
//!
//! 一个 `Arc<AppShell>`，用 `manage` 交给 Tauri，也被会话任务共享。
//! 刻意不依赖 Tauri —— 这样核心逻辑能在没有 webview 的情况下测。

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use arc_swap::ArcSwap;
use dashmap::DashMap;
use tokio::sync::{broadcast, mpsc, oneshot};

use carter::agent::CancelToken;
use carter::config::Config;
use carter::provider::WireMessage;
use carter::registry::ModelInfo;

use crate::protocol::{AppEvent, AskQuestion, Command, PendingAsk, SessionEvent};

/// 一个等着作答的问题：回答的出口 + 问题本身（界面接回会话时要重新画表单）。
struct PendingEntry {
    /// 答案形状与问题一一对应：外层是问题，内层是这一问选中的标签。
    reply: oneshot::Sender<Vec<Vec<String>>>,
    questions: Vec<AskQuestion>,
}

/// 模型通过 `ask_user_question` 提的问题，等前端作答。
///
/// 工具那一侧正 await 在一个 oneshot 上。所以这里必须把发送端**存住** ——
/// 走的通道是「工具 → 会话任务 → 前端 → 会话任务 → 工具」，中间要跨过事件广播，
/// 而 oneshot 只能发一次，不能随着广播被克隆出去。
///
/// 问题本身也要存住：`ask_form` 事件不回放，界面此刻看着别的会话时它就被丢掉了。
/// 接回这条会话时只能从这里补（见 [`AskRegistry::current`]），否则这一轮再也答不上。
#[derive(Default)]
pub struct AskRegistry {
    pending: Mutex<HashMap<u64, PendingEntry>>,
}

impl AskRegistry {
    pub fn insert(
        &self,
        id: u64,
        questions: Vec<AskQuestion>,
        reply: oneshot::Sender<Vec<Vec<String>>>,
    ) {
        self.pending
            .lock()
            .unwrap()
            .insert(id, PendingEntry { reply, questions });
    }

    /// 作答。返回 `false` 表示该问题已失效（会话结束、或被重复作答）——
    /// 这不是错误，前端不必处理。
    pub fn answer(&self, id: u64, answers: Vec<Vec<String>>) -> bool {
        match self.pending.lock().unwrap().remove(&id) {
            Some(entry) => entry.reply.send(answers).is_ok(),
            None => false,
        }
    }

    /// 此刻还在等回答的那个问题（有多个时取最早的）。
    ///
    /// 工具被中断后不会回来摘自己那一条，但它的接收端已经放掉了 —— 据此顺手清掉，
    /// 不把一个已经没人等的问题重新摆给用户。
    pub fn current(&self) -> Option<PendingAsk> {
        let mut pending = self.pending.lock().unwrap();
        pending.retain(|_, entry| !entry.reply.is_closed());
        pending
            .iter()
            .min_by_key(|(id, _)| **id)
            .map(|(id, entry)| PendingAsk {
                id: *id,
                questions: entry.questions.clone(),
            })
    }

    /// 会话结束时把没答的问题全部丢弃，让工具那一侧立刻拿到 Err 返回，
    /// 而不是永远卡在 await 上。
    pub fn clear(&self) {
        self.pending.lock().unwrap().clear();
    }
}

/// 一个会话的句柄：往它的命令通道投递，就能驱动那边跑着的那份 `Thread`。
pub struct SessionHandle {
    pub id: String,
    pub cwd: PathBuf,
    /// 这条会话的**会话文件**路径（`~/.carter/projects/<项目>/<时间>-<id>.jsonl`）。
    ///
    /// 界面上的完整历史从它重放出来（见 `transcript.rs`）：模型那份历史会被压缩改写，
    /// 压缩之前的原话只在这个文件里。新会话还没写第一条消息时为空 —— 那时也没有
    /// 「压缩之前」可言，界面直接用内存里那份快照。
    pub path: ArcSwap<PathBuf>,
    /// 当前模型。`/model` 切换后会变，界面要能立刻反映。
    pub model: ArcSwap<ModelInfo>,
    pub asks: Arc<AskRegistry>,
    /// 父会话 id。只有侧边聊天（`/btw`）有 —— 它继承父会话的上下文，
    /// 父会话一关就该跟着走，否则抽屉里那条对话会孤悬着。
    pub parent_id: Option<String>,
    /// 这一份对话**到目前为止**的消息快照，由会话任务在每轮开始与结束时刷新。
    ///
    /// 侧边聊天靠它拿父会话的上下文。两条路都走不通所以只能这样：`session::load`
    /// 会给父会话文件挂上 `Recorder`（侧边的 append 会写进父文件里），而会话文件
    /// 是惰性建的 —— 一条还没发过消息的新会话根本没有文件。
    pub history: ArcSwap<Vec<WireMessage>>,
    /// 这条会话现在的 todo 列表（`UiEvent::TodoUpdated` 里那整表）。
    ///
    /// 与 `history` 同理：todo 事件只在变化时来、不回放，界面切走再回来时靠它
    /// 把底栏那条进度补回来 —— 不带的话，会话明明还在跑，待办却是空的。
    pub todos: std::sync::Arc<ArcSwap<Vec<carter::tools::TodoItem>>>,
    /// 正在跑的这一轮里已经发生的事（模型说到一半的话、调过的工具）。
    ///
    /// `history` 只在轮次边界上刷新，而 carter 的 `run_turn` 在一轮之内独占 `Thread`
    /// —— 主对话跑长任务时（正是最想开 `/btw` 的时候），光看 `history` 只能看到
    /// 「用户提了个要求」，看不到它已经干到哪了。这一份由事件转发任务边收边记，
    /// 补上这段空白。不在跑的时候它是空的。
    pub live: Arc<LiveLog>,
    /// 中断当前轮。会话任务用它来响应 `Command::Cancel`。
    pub cancel: CancelToken,
    /// 关闭整个会话（任务退出、MCP 回收）。与 `cancel` 分开是必须的：
    /// `cancel` 用完会 `reset()`（见 carter 的 `CancelToken`），拿它兼作关闭信号，
    /// 用户点一次「停止」就会把会话关掉。
    pub close: CancelToken,
    /// 会话任务**真的退出**了。
    ///
    /// 与 `close` 不是一回事：`close` 是「请求你退出」，`done` 是「已经退出了」。
    /// 关会话之后立刻按 id 重新打开同一条会话时，必须等旧任务把 `Thread` 与
    /// `Recorder` 放掉 —— 否则两个 runner 会往同一个会话文件里追加，历史从此错位
    /// （见 `AppShell::close_session`）。
    pub done: CancelToken,
    /// 这一刻是不是正在跑一轮（`turn_started` 到 `idle` 之间）。
    ///
    /// 界面接上一条在后台跑的会话时要知道该不该显示「生成中」—— 事件不回放，
    /// 错过的那条 `turn_started` 补不回来。
    pub busy: std::sync::atomic::AtomicBool,
    /// 界面此刻是不是连着它。换走时置 `false`，重新接上时置 `true` ——
    /// [`AppShell::detach_session`] 跑完一轮后据此决定还关不关。
    pub attached: std::sync::atomic::AtomicBool,
    /// 这份句柄背后是一条**用户按 id 打开**的会话（界面里的「点开」都是按 id）。
    ///
    /// 工具表在每一轮开始时装配，而用户可能中途换走：届时界面 `detach` 掉的是这份
    /// 句柄，`attached` 变成 `false`。装配时看它就知道这一轮**一开始**是用户在看的。
    /// 开工单执行会话（`assistant::runtime::start`）会把它清掉 —— 那条由助理驱动，
    /// 装配时没人看。
    pub user_resumed: std::sync::atomic::AtomicBool,
    /// 测试用：判断「空闲多久」时把现在往后拨这么多毫秒。生产路径上永远是 0。
    pub clock_skew_ms: std::sync::atomic::AtomicU64,
    /// 别的会话发来的信（见 `peers.rs`）。放在句柄上而不走命令通道：正在跑的那一轮
    /// 要在工具返回时就能取走它，命令通道那时是会话任务自己在读。
    pub inbox: Arc<crate::peers::Inbox>,
    /// 一轮进行中用户补的话，等下一次请求带走（见 `steer.rs`）。与 `inbox` 同理放在句柄上。
    pub steer: Arc<crate::steer::SteerQueue>,
    /// 这条会话的后台命令表（`bash` 的 `run_in_background`）。
    ///
    /// 放在句柄上而不是只放在会话任务里：界面切走再切回来时，要能立刻知道
    /// 「还有几条后台命令在跑」（`attach_session` 从这里取快照）。
    pub background: Arc<carter::tools::BackgroundShells>,
    /// 这条会话的后台子 agent 表（`task` 的 `run_in_background`）。与 `background` 同理
    /// 放在句柄上：界面接回时要立刻知道「还有几组在跑」。
    pub background_agents: Arc<carter::agent::BackgroundAgents>,
    /// 每张正在跑的 `task` 卡片上最近一次的子 agent 表（按 `call_id`）。
    ///
    /// 进度事件不回放：界面切走再接回时，那张卡片只剩 `live` 里一条没有结果的记录，
    /// 子 agent 的行要等下一次进度推过来才出现 —— 中间那张卡是空的、点不开。接回时
    /// 从这里补。与 `live` 一样在轮末清掉。
    pub agent_progress:
        std::sync::Mutex<std::collections::HashMap<String, Vec<crate::protocol::AgentRun>>>,
    /// 只有 crate 内能构造 —— 命令通道的持有者是会话运行器，不该由外部塞进来。
    pub(crate) cmd_tx: mpsc::UnboundedSender<Command>,
}

impl SessionHandle {
    pub(crate) fn new(
        id: String,
        cwd: PathBuf,
        model: ModelInfo,
        parent_id: Option<String>,
        cmd_tx: mpsc::UnboundedSender<Command>,
    ) -> Arc<Self> {
        Arc::new(Self {
            id,
            cwd,
            // 会话文件路径由建会话那一路填（`session::start` 手里有 `SessionEntry`）。
            path: ArcSwap::from_pointee(PathBuf::new()),
            model: ArcSwap::from_pointee(model),
            asks: Arc::new(AskRegistry::default()),
            parent_id,
            history: ArcSwap::from_pointee(Vec::<WireMessage>::new()),
            todos: std::sync::Arc::new(ArcSwap::from_pointee(Vec::new())),
            live: Arc::new(LiveLog::default()),
            cancel: CancelToken::new(),
            close: CancelToken::new(),
            done: CancelToken::new(),
            busy: std::sync::atomic::AtomicBool::new(false),
            attached: std::sync::atomic::AtomicBool::new(false),
            user_resumed: std::sync::atomic::AtomicBool::new(false),
            clock_skew_ms: std::sync::atomic::AtomicU64::new(0),
            inbox: Arc::default(),
            steer: Arc::default(),
            background: carter::tools::BackgroundShells::new(),
            background_agents: carter::agent::BackgroundAgents::new(),
            agent_progress: std::sync::Mutex::new(std::collections::HashMap::new()),
            cmd_tx,
        })
    }

    /// 投递一条命令。返回 `false` 表示会话任务已经结束。
    pub fn send(&self, cmd: Command) -> bool {
        self.cmd_tx.send(cmd).is_ok()
    }

    /// 刷新历史快照（只有会话任务会调）。
    ///
    /// 同时清空 `live`：快照里已经有的东西，不该再在「进行中」里出现一遍。
    pub fn publish_history(&self, messages: &[WireMessage]) {
        self.history.store(Arc::new(messages.to_vec()));
        self.live.clear();
        self.agent_progress.lock().unwrap().clear();
    }

    /// 接回时用：正在跑的 `task` 卡片各自最近一次的子 agent 表。
    pub fn agent_progress_snapshot(&self) -> Vec<crate::protocol::AgentProgressView> {
        let mut out: Vec<_> = self
            .agent_progress
            .lock()
            .unwrap()
            .iter()
            .map(|(call_id, agents)| crate::protocol::AgentProgressView {
                call_id: call_id.clone(),
                agents: agents.clone(),
            })
            .collect();
        out.sort_by(|a, b| a.call_id.cmp(&b.call_id));
        out
    }
}

/// 进行中那一轮的一条记录，见 [`SessionHandle::live`]。
#[derive(Debug, Clone, PartialEq)]
pub enum LiveItem {
    /// 模型的正文（流式增量拼起来的）。
    Text(String),
    /// 这一轮中途用户插的话（原文，见 `steer.rs`）。
    User(String),
    Tool {
        call_id: String,
        name: String,
        args: String,
        /// `None` = 还在跑。
        result: Option<String>,
        /// 哪个子 agent 敲的（见 `SessionEvent::ToolStarted::agent_id`）。主对话为 `None`。
        agent_id: Option<String>,
    },
}

/// 进行中那一轮的记录。
///
/// 由**生产方**同步写入（`TxSink` 收文本增量、`Recorded` 包装层记工具），而不是由
/// 事件转发任务写：转发是异步的，它落后半拍收到的事件会在 `publish_history` 清空
/// 之后才写进来，于是同一段内容在快照与「进行中」里各出现一遍。
#[derive(Debug, Default)]
pub struct LiveLog(Mutex<Vec<LiveItem>>);

impl LiveLog {
    pub fn snapshot(&self) -> Vec<LiveItem> {
        self.0.lock().unwrap().clone()
    }

    pub fn clear(&self) {
        self.0.lock().unwrap().clear();
    }

    /// 记一段流式正文。连续的增量并进同一条，免得一个字一条。
    pub fn text(&self, delta: &str) {
        let mut live = self.0.lock().unwrap();
        match live.last_mut() {
            Some(LiveItem::Text(t)) => t.push_str(delta),
            _ => live.push(LiveItem::Text(delta.to_string())),
        }
    }

    /// 撤掉末尾那几段正文：它们属于一次没成、马上要重发的请求（见
    /// `SessionEvent::Retrying`）。一次请求的正文都排在它的工具调用之前，所以
    /// 末尾连续的正文就是这一次的；再往前的工具、插话不动。
    pub fn retract_text(&self) {
        let mut live = self.0.lock().unwrap();
        while matches!(live.last(), Some(LiveItem::Text(_))) {
            live.pop();
        }
    }

    /// 记一条插话。之后的正文另起一段，不接在插话前面那段后头。
    pub fn user(&self, text: &str) {
        self.0
            .lock()
            .unwrap()
            .push(LiveItem::User(text.to_string()));
    }

    pub fn tool_started(
        &self,
        call_id: &str,
        name: &str,
        args: &serde_json::Value,
        agent_id: Option<&str>,
    ) {
        self.0.lock().unwrap().push(LiveItem::Tool {
            call_id: call_id.to_string(),
            name: name.to_string(),
            args: args.to_string(),
            result: None,
            agent_id: agent_id.map(str::to_string),
        });
    }

    /// 这一轮已经跑完的工具：`(call_id, 名字, 参数, 完整结果)`。界面接上时用来补卡片。
    pub fn finished_tools(&self) -> Vec<(String, String, String, String)> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|i| match i {
                LiveItem::Tool {
                    call_id,
                    name,
                    args,
                    result: Some(result),
                    ..
                } => Some((call_id.clone(), name.clone(), args.clone(), result.clone())),
                _ => None,
            })
            .collect()
    }

    /// 已跑完的那些，成没成功按回灌给模型的那段正文判（失败带 `ERROR: ` 前缀，
    /// 见 carter 的 `ToolResult::to_model_string`）。
    pub fn finished_calls(&self) -> Vec<crate::protocol::ToolUsageView> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|i| match i {
                LiveItem::Tool {
                    call_id,
                    name,
                    args: _,
                    result: Some(result),
                    ..
                } => Some(crate::protocol::ToolUsageView {
                    call_id: call_id.clone(),
                    name: name.clone(),
                    ok: !result.starts_with("ERROR: "),
                    result: crate::tools::record::cap(result),
                    elapsed_ms: 0,
                }),
                _ => None,
            })
            .collect()
    }

    pub fn tool_finished(&self, call_id: &str, content: &str) {
        let mut live = self.0.lock().unwrap();
        for item in live.iter_mut().rev() {
            if let LiveItem::Tool {
                call_id: id,
                result,
                ..
            } = item
                && id == call_id
            {
                *result = Some(content.to_string());
                return;
            }
        }
    }
}

/// 全部会话 + 事件总线 + 配置。
pub struct AppShell {
    /// 热重载的配置快照。读方永远拿到一致的一份，不会被写方撕裂。
    pub config: ArcSwap<Config>,
    /// 原始报文仓库。放在这里而不是会话里：抓包是按会话分文件的，
    /// 但存储本身与哪个会话无关，界面要能独立地查它。
    pub capture: Arc<crate::capture::CaptureStore>,
    /// 定时任务表。与配置分开：它由后台调度器自己写（`next_at` 每次触发都变），
    /// 不该混进那份「界面改动 → 热重载 → 广播 `config_changed`」的流程里。
    pub schedules: Arc<crate::schedules::ScheduleStore>,
    /// 常驻助理的状态。理由同 `schedules`：由后台循环自己写，不进配置热重载那条路。
    pub assistant: Arc<crate::assistant::AssistantStore>,
    /// 跨会话消息：信的编号、收信时被唤起的会话（见 `peers.rs`）。
    pub peers: crate::peers::PeerHub,
    pub sessions: DashMap<String, Arc<SessionHandle>>,
    /// 已经发出关闭信号、但任务还没退出的会话 id。
    ///
    /// 不能只靠 `sessions` 判断：关闭的第一步就是把它从注册表里拿掉（否则新的命令
    /// 会被投进一条正在死的会话），而任务可能还要几百毫秒才真正放开会话文件。
    /// 这段时间里按 id 重开同一条会话会造出第二个写者（见 `close_session`）。
    closing: Mutex<HashSet<String>>,
    events: broadcast::Sender<AppEvent>,
}

impl AppShell {
    pub fn new(config: Config) -> Arc<Self> {
        // 容量给足：事件是「发完即忘」的，慢订阅者宁可丢历史也不要阻塞生产者。
        let (events, _) = broadcast::channel(1024);
        Arc::new(Self {
            config: ArcSwap::from_pointee(config),
            capture: Arc::new(crate::capture::CaptureStore::open(
                crate::capture::CaptureStore::default_root(),
            )),
            schedules: crate::schedules::ScheduleStore::open_default(),
            assistant: crate::assistant::AssistantStore::open_default(),
            peers: Default::default(),
            sessions: DashMap::new(),
            closing: Mutex::new(HashSet::new()),
            events,
        })
    }

    /// 换一份抓包目录（测试用：不往用户的 `~/.carter-app/captures` 里写）。
    #[cfg(test)]
    pub(crate) fn with_capture(mut self, root: std::path::PathBuf) -> Self {
        self.capture = Arc::new(crate::capture::CaptureStore::open(root));
        self
    }

    /// 换一份助理状态（测试用：不碰用户的 `assistant.json`）。
    #[cfg(test)]
    pub(crate) fn with_assistant(mut self, store: Arc<crate::assistant::AssistantStore>) -> Self {
        self.assistant = store;
        self
    }

    pub fn subscribe(&self) -> broadcast::Receiver<AppEvent> {
        self.events.subscribe()
    }

    pub fn emit(&self, ev: AppEvent) {
        // 没有订阅者时 send 会 Err —— 那是正常情况（窗口还没建好），忽略。
        let _ = self.events.send(ev);
    }

    pub fn session(&self, id: &str) -> Option<Arc<SessionHandle>> {
        self.sessions.get(id).map(|s| s.clone())
    }

    /// 此刻正在跑一轮的会话 id（不含侧边聊天）。
    ///
    /// 侧栏要给每条在跑的会话一个「生成中」的点，不只是当前打开的那条。平时靠
    /// `turn_started` / `idle` 事件维护；界面刚启动、或错过了事件时用它对一次账。
    pub fn busy_sessions(&self) -> Vec<String> {
        use std::sync::atomic::Ordering::SeqCst;
        self.sessions
            .iter()
            .filter(|h| h.parent_id.is_none() && h.busy.load(SeqCst))
            .map(|h| h.id.clone())
            .collect()
    }

    /// 让某个会话回答模型的问题。
    pub fn answer_ask(&self, session_id: &str, id: u64, answers: Vec<Vec<String>>) -> bool {
        match self.session(session_id) {
            Some(h) => h.asks.answer(id, answers),
            None => false,
        }
    }

    /// 往某个会话投递命令。
    pub fn send(&self, session_id: &str, cmd: Command) -> bool {
        match self.session(session_id) {
            Some(h) => h.send(cmd),
            None => false,
        }
    }

    /// 关闭某个会话：通知它退出、丢掉待答问题、移出注册表。
    ///
    /// **光从注册表里移除是不够的。** 会话任务自己攥着一个 `Arc<SessionHandle>`
    /// （它要往里面读 `model`、写 `asks`），那个 `Arc` 又持有 `cmd_tx` 的发送端 ——
    /// 于是 `cmd_rx.recv()` 永远不会返回 `None`，任务永远等在那儿，`mcp_mgr.shutdown()`
    /// 也就永远走不到。表现是「关掉的会话其实还在后台活着」。所以这里显式 `close.set()`
    /// （任务的主循环在等它），再 `cancel.set()` 让正在跑的那一轮立刻断流。
    ///
    /// 侧边聊天（`/btw`）是挂在主会话上的，一起关掉。
    ///
    /// **会等任务真的退出**（最多 5 秒），不只是发个通知。原因是一个真实踩过的
    /// 坑：用户在一条 `bash` 跑了很久的会话上点「新对话」，旧的 runner 还卡在
    /// 工具里；这时马上按 id 重开同一条会话，就会有**两个** `Thread`（各带一个
    /// `Recorder`）往同一个文件追加，模型看的历史与界面上显示的对不上，而且
    /// `tool_use` / `tool_result` 会被别的消息隔开 —— 那之后每一次请求都失败。
    ///
    /// 工具现在都响应取消（见 `tools/bash.rs`、`tools/ask_user.rs`），正常情况下
    /// 几十毫秒就退出了。5 秒是给「不认识的工具」（MCP）留的兜底。
    pub async fn close_session(&self, id: &str) -> bool {
        let handles = self.close_tree(id);
        if handles.is_empty() {
            return false;
        }
        let ids: Vec<String> = handles.iter().map(|h| h.id.clone()).collect();
        // 并行等：主会话与侧边聊天各 5 秒串起来就是 10 秒，界面会明显卡一下。
        // 总时限仍是 5 秒。
        let waited = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            futures::future::join_all(handles.iter().map(|h| h.done.cancelled())),
        )
        .await;
        if waited.is_err() {
            tracing::warn!(
                session = id,
                "关闭会话：5 秒内没有退出，重开会被拒绝直到它退出"
            );
        }
        // 超时**不**清标记：旧 runner 还攥着会话文件，这时按 id 重开就是两个写者 ——
        // 历史交错，`tool_result` 与它的 `tool_use` 被隔开，之后每次请求都 400。
        // 标记由 runner 退出时自己摘（`mark_closed`），这期间 `start_session` 会拒绝，
        // 界面上是一句「还在收尾，请稍后再打开」。
        let _ = ids;
        true
    }

    /// 界面换走了这条会话：空闲就关掉；正在跑一轮就让它跑完，跑完自己关。
    ///
    /// 换会话本来是「关掉旧的」—— 关会话要先让工具停下，用户只是切过去看一眼别的
    /// 对话，正在跑的 bash 却被杀了。这一轮跑完之后才关，用户切回来时它还在（接上，
    /// 见 `session::attach_session`）。
    ///
    /// 助理在跑的工单会话不归界面管，由助理自己收（`runtime::on_idle`）。
    pub async fn detach_session(self: &Arc<Self>, id: &str) {
        use std::sync::atomic::Ordering::SeqCst;
        let Some(handle) = self.session(id) else {
            return;
        };
        handle.attached.store(false, SeqCst);
        if self.assistant.is_worker(id) {
            return;
        }
        // 先订阅再看 busy：反过来的话，看完到订阅之间来的那条 Idle 会漏掉。
        let mut rx = self.subscribe();
        if !handle.busy.load(SeqCst) {
            self.close_session(id).await;
            return;
        }
        let shell = self.clone();
        let id = id.to_string();
        tokio::spawn(async move {
            loop {
                let check = match rx.recv().await {
                    Ok(AppEvent::Session {
                        session_id,
                        event: SessionEvent::Idle,
                    }) => session_id == id,
                    Ok(_) => false,
                    // 积压时 Idle 可能被挤掉了：照样核对一次。
                    Err(broadcast::error::RecvError::Lagged(_)) => true,
                    Err(broadcast::error::RecvError::Closed) => return,
                };
                if handle.done.is_cancelled() {
                    return;
                }
                if !check || handle.busy.load(SeqCst) {
                    continue;
                }
                // 跑完了。界面又接上了它、或它已经被换成新任务，就不归这里管。
                let same = shell.session(&id).is_some_and(|h| Arc::ptr_eq(&h, &handle));
                if same && !handle.attached.load(SeqCst) {
                    shell.close_session(&id).await;
                }
                return;
            }
        });
    }

    /// 这条会话是不是正在关闭（已经发了信号，任务还没退出）。
    ///
    /// `start_session` 用它挡住「同一个会话文件被两个 runner 写」。
    pub fn is_closing(&self, id: &str) -> bool {
        self.closing.lock().unwrap().contains(id)
    }

    /// 会话任务退出了，把它从「正在关闭」里摘掉。
    ///
    /// 由 runner 在最后自己调，而不是交给 `close_session`：那个等待有 5 秒上限，
    /// 超时之后任务才真正退出的话，标记得在这里被清掉。
    pub(crate) fn mark_closed(&self, id: &str) {
        self.closing.lock().unwrap().remove(id);
    }

    /// 发关闭信号、移出注册表，返回要等的句柄。**不 await** —— 递归里用不了。
    fn close_tree(&self, id: &str) -> Vec<Arc<SessionHandle>> {
        // 先收集再关：`iter()` 期间握着分片锁，直接在里面 remove 是自找麻烦。
        let children: Vec<String> = self
            .sessions
            .iter()
            .filter(|e| e.value().parent_id.as_deref() == Some(id))
            .map(|e| e.key().clone())
            .collect();
        let mut out = Vec::new();
        for child in children {
            out.extend(self.close_tree(&child));
        }
        if let Some((_, handle)) = self.sessions.remove(id) {
            tracing::info!(
                session = id,
                busy = handle.busy.load(std::sync::atomic::Ordering::SeqCst),
                "关闭会话"
            );
            handle.close.set();
            handle.cancel.set();
            handle.asks.clear();
            self.closing.lock().unwrap().insert(id.to_string());
            out.push(handle);
        }
        out
    }

    /// 当前活着的会话 id。
    pub fn session_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.sessions.iter().map(|e| e.key().clone()).collect();
        ids.sort();
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::SessionEvent;

    fn shell() -> Arc<AppShell> {
        AppShell::new(Config::default())
    }

    /// 重试时只撤这次请求说到一半的正文；之前的工具调用与插话是别的请求留下的。
    #[test]
    fn retract_text_drops_only_the_trailing_text() {
        let live = LiveLog::default();
        live.text("我先看看");
        live.tool_started("c1", "bash", &serde_json::json!({}), None);
        live.text("结果");
        live.text("是");
        live.text("\n");
        live.retract_text();
        let left = live.snapshot();
        assert_eq!(left.len(), 2, "{left:?}");
        assert!(matches!(left[0], LiveItem::Text(ref t) if t == "我先看看"));
        assert!(matches!(left[1], LiveItem::Tool { .. }));
        // 末尾不是正文时什么都不动。
        live.retract_text();
        assert_eq!(live.snapshot().len(), 2);
    }

    #[tokio::test]
    async fn events_reach_subscribers() {
        let shell = shell();
        let mut rx = shell.subscribe();
        shell.emit(AppEvent::Session {
            session_id: "s1".into(),
            event: SessionEvent::Idle,
        });
        match rx.recv().await.unwrap() {
            AppEvent::Session { session_id, event } => {
                assert_eq!(session_id, "s1");
                assert!(matches!(event, SessionEvent::Idle));
            }
            other => panic!("期望 Session，得到 {other:?}"),
        }
    }

    /// 没有订阅者时 emit 不该 panic —— 窗口还没建好就会走到这条路径。
    #[test]
    fn emitting_without_subscribers_is_harmless() {
        shell().emit(AppEvent::Error {
            message: "x".into(),
        });
    }

    #[tokio::test]
    async fn answering_an_unknown_question_is_false_not_an_error() {
        // 会话结束、或用户重复点击时会走到这条路径 —— 它不是错误。
        let shell = shell();
        assert!(!shell.answer_ask("s1", 42, vec![vec!["x".into()]]));
    }

    #[tokio::test]
    async fn ask_registry_routes_the_answer_to_the_question_asker() {
        let asks = AskRegistry::default();
        let (tx, rx) = oneshot::channel();
        asks.insert(7, Vec::new(), tx);
        // 两个问题，第一个多选。
        let answers = vec![
            vec!["a".to_string(), "b".to_string()],
            vec!["c".to_string()],
        ];
        assert!(asks.answer(7, answers.clone()));
        assert_eq!(rx.await.unwrap(), answers, "答案要按问题分组原样送到");
        // 只能答一次。
        assert!(!asks.answer(7, vec![vec!["又答一次".into()]]));
    }

    /// 会话结束时未作答的问题要立刻失效，让工具那侧拿到 Err 返回 ——
    /// 否则它会永远卡在 await 上。
    #[tokio::test]
    async fn clearing_pending_questions_drops_the_senders() {
        let asks = AskRegistry::default();
        let (tx, rx) = oneshot::channel();
        asks.insert(1, Vec::new(), tx);
        asks.clear();
        assert!(rx.await.is_err(), "发送端被丢弃时接收端应立刻得到 Err");
        assert!(!asks.answer(1, vec![vec!["太晚了".into()]]));
    }

    fn question(text: &str) -> AskQuestion {
        AskQuestion {
            question: text.into(),
            header: None,
            multi_select: false,
            options: Vec::new(),
        }
    }

    /// 界面看着别的会话时 `ask_form` 事件被丢掉了：接回来要能取到那个问题，
    /// 而且取一次不能把它消费掉 —— 用户可能再切走一次，答完才算完。
    #[tokio::test]
    async fn a_waiting_question_can_be_read_back_until_it_is_answered() {
        let asks = AskRegistry::default();
        assert!(asks.current().is_none());

        let (late_tx, _late_rx) = oneshot::channel();
        let (early_tx, early_rx) = oneshot::channel();
        asks.insert(9, vec![question("后问的")], late_tx);
        asks.insert(3, vec![question("先问的")], early_tx);

        assert_eq!(asks.current().unwrap().id, 3, "多个问题时先摆最早的");
        let again = asks.current().unwrap();
        assert_eq!(again.id, 3);
        assert_eq!(again.questions[0].question, "先问的");

        assert!(asks.answer(3, vec![vec!["好".into()]]));
        assert_eq!(early_rx.await.unwrap(), vec![vec!["好".to_string()]]);
        assert_eq!(asks.current().unwrap().id, 9, "答完轮到下一个");
    }

    /// 工具被中断后接收端没了：这个问题不该再摆出来，答了也送不到。
    #[tokio::test]
    async fn a_question_nobody_waits_for_is_not_shown_again() {
        let asks = AskRegistry::default();
        let (tx, rx) = oneshot::channel();
        asks.insert(1, vec![question("被中断的")], tx);
        drop(rx);
        assert!(asks.current().is_none());
    }

    #[tokio::test]
    async fn closing_an_unknown_session_is_false_not_an_error() {
        assert!(!shell().close_session("nope").await);
    }

    /// 拿不到 provider 的小测试用模型。`ModelInfo` 只实现了 `Deserialize`，
    /// 所以从 JSON 造一份最省。
    fn model() -> ModelInfo {
        serde_json::from_str(
            r#"{"provider":"p","api_name":"m","context_window":1000,
                "max_output_tokens":100,"tokenizer":"t",
                "pricing":{"input":0.0,"output":0.0}}"#,
        )
        .unwrap()
    }

    fn add(shell: &Arc<AppShell>, id: &str, parent: Option<&str>) -> Arc<SessionHandle> {
        let (tx, _rx) = mpsc::unbounded_channel();
        let h = SessionHandle::new(
            id.to_string(),
            PathBuf::from("."),
            model(),
            parent.map(str::to_string),
            tx,
        );
        shell.sessions.insert(id.to_string(), h.clone());
        h
    }

    /// 侧栏的「生成中」点：列出所有在跑的主会话，侧边聊天不算。
    #[test]
    fn busy_sessions_lists_running_top_level_sessions() {
        use std::sync::atomic::Ordering::SeqCst;
        let shell = shell();
        add(&shell, "idle", None);
        add(&shell, "run", None).busy.store(true, SeqCst);
        add(&shell, "side", Some("run")).busy.store(true, SeqCst);
        assert_eq!(shell.busy_sessions(), vec!["run".to_string()]);
    }

    /// 换走一条正在跑的会话：不关、不打断；这一轮跑完才关。
    #[tokio::test]
    async fn detaching_a_busy_session_waits_for_its_turn_to_end() {
        use std::sync::atomic::Ordering::SeqCst;
        let shell = shell();
        let h = add(&shell, "b1", None);
        h.busy.store(true, SeqCst);
        shell.detach_session("b1").await;
        assert!(!h.cancel.is_cancelled(), "正在跑的那一轮不能被打断");
        assert!(shell.session("b1").is_some());

        // 这一轮跑完。没有真的 runner，`done` 自己置位，免得关会话等满 5 秒。
        h.busy.store(false, SeqCst);
        let done = h.clone();
        tokio::spawn(async move {
            done.close.cancelled().await;
            done.done.set();
        });
        shell.emit(AppEvent::Session {
            session_id: "b1".into(),
            event: SessionEvent::Idle,
        });
        for _ in 0..50 {
            if shell.session("b1").is_none() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert!(shell.session("b1").is_none(), "跑完之后要关掉");
    }

    /// 换走之后又切回来：这一轮跑完时它正被看着，不能关。
    #[tokio::test]
    async fn a_session_reattached_before_its_turn_ends_stays_open() {
        use std::sync::atomic::Ordering::SeqCst;
        let shell = shell();
        let h = add(&shell, "b2", None);
        h.busy.store(true, SeqCst);
        shell.detach_session("b2").await;
        h.attached.store(true, SeqCst);
        h.busy.store(false, SeqCst);
        shell.emit(AppEvent::Session {
            session_id: "b2".into(),
            event: SessionEvent::Idle,
        });
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert!(shell.session("b2").is_some());
        assert!(!h.close.is_cancelled());
    }

    /// 空闲的会话换走就关，和以前一样。
    #[tokio::test]
    async fn detaching_an_idle_session_closes_it() {
        let shell = shell();
        let h = add(&shell, "b3", None);
        let done = h.clone();
        tokio::spawn(async move {
            done.close.cancelled().await;
            done.done.set();
        });
        shell.detach_session("b3").await;
        assert!(shell.session("b3").is_none());
        assert!(h.close.is_cancelled());
    }

    /// 关会话等超时之后，旧任务还没退出时这条会话不能被重开 —— 否则两个 runner 写同一个文件。
    /// 真等满 5 秒（没有 test-util 不能暂停时钟）。
    #[tokio::test]
    async fn a_session_that_outlives_the_close_timeout_stays_marked_closing() {
        let shell = shell();
        let _h = add(&shell, "slow", None);
        shell.close_session("slow").await;
        assert!(shell.is_closing("slow"), "旧 runner 还没退出，标记要留着");
        shell.mark_closed("slow");
        assert!(!shell.is_closing("slow"));
    }

    /// 关闭必须是**显式通知**，不能只从注册表里拿掉。
    ///
    /// 这条守的是一个真实存在的死结：会话任务自己攥着一个 `Arc<SessionHandle>`，
    /// 而它持有命令通道的发送端 —— 只 remove 的话 `cmd_rx.recv()` 永远不返回 `None`，
    /// 任务（连同 MCP 子进程）永远不退出。`/btw` 的「关掉即丢」正是靠这里成立。
    #[tokio::test]
    async fn closing_a_session_signals_its_task_instead_of_just_forgetting_it() {
        let shell = shell();
        let h = add(&shell, "m1", None);
        assert!(!h.close.is_cancelled(), "刚建好时是活的");
        // 这个测试里没有真的会话任务，`done` 永远不会置位 —— 关会话会在 5 秒
        // 兜底之后返回。为了不让测试等 5 秒，这里自己把它置位。
        let done = h.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            done.done.set();
        });

        assert!(shell.close_session("m1").await);
        assert!(h.close.is_cancelled(), "任务得知道要退出");
        assert!(h.cancel.is_cancelled(), "正在跑的那一轮要立刻断流");
    }

    /// 关会话必须等任务**真的退出**：旧 runner 还攥着 `Recorder` 的时候把同一个
    /// 会话 id 再打开，就会有两个写者往同一个文件追加。
    #[tokio::test]
    async fn closing_waits_for_the_runner_to_actually_stop() {
        let shell = shell();
        let h = add(&shell, "m1", None);
        let done = h.clone();
        let started = std::time::Instant::now();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(120)).await;
            done.done.set();
        });
        shell.close_session("m1").await;
        assert!(
            started.elapsed() >= std::time::Duration::from_millis(100),
            "关会话不能只发信号就返回"
        );
        assert!(h.done.is_cancelled());
    }

    /// 侧边聊天继承的是主会话的上下文，主会话都没了，它留着没有意义。
    #[tokio::test]
    async fn closing_a_session_takes_its_side_conversations_with_it() {
        let shell = shell();
        let main = add(&shell, "m1", None);
        let side = add(&shell, "side-1", Some("m1"));
        let other = add(&shell, "m2", None);
        for h in [&main, &side] {
            let h = h.clone();
            tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                h.done.set();
            });
        }

        shell.close_session("m1").await;

        assert!(side.close.is_cancelled(), "侧边要跟着关");
        assert!(main.close.is_cancelled(), "主会话自己当然也要关");
        assert!(shell.session("side-1").is_none());
        assert!(shell.session("m1").is_none());
        assert!(!other.close.is_cancelled(), "别人的会话不能被误伤");
        assert!(shell.session("m2").is_some());
    }
}
