//! App ↔ 前端 的 IPC 契约。
//!
//! 只有这一个文件定义跨进程边界的形状。Tauri 命令与事件都从这里取类型，
//! 前端 `src/lib/api.ts` 是它的 TypeScript 镜像 —— 两边必须同步改。
//!
//! ## 为什么事件按会话分包
//!
//! 多个会话可以同时跑（一个在等模型、另一个在等工具）。事件里带 `session_id`，
//! 前端按会话分桶渲染，不会把两个对话的增量混到一个气泡里。
//!
//! ## 工具事件为什么带完整参数与结果
//!
//! 一开始这里只有 `args_preview`（截断字符串）与 `summary`（结果第一行截断到
//! 120 字符）。那样的数据只够画一种卡片：名字 + 一行参数 + 一行结果 —— 于是界面上
//! 每个工具长得都一样。要做差异化呈现（bash 显示命令与输出、todo_write 显示清单、
//! edit_file 显示改动），就必须把**完整的参数 JSON 与结果正文**带过来。
//! 来源是 `tools/record.rs` 那层包装，不是 carter 的 `UiEvent`（它给的就是截断的）。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// epoch 毫秒。不引入日期库 —— 这里只需要一个单调可比的数。
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// 提问
// ---------------------------------------------------------------------------

/// 提问的数据类型就是 carter 的那份：`ask_user_question` 工具现在在 carter 里，
/// 前端 `types.ts` 里的 `AskQuestion` / `AskOption` 与它一一对应。
pub use carter::agent::{AskOption, AskQuestion};

/// 一个还在等回答的提问。界面接回正在跑的会话时用它补画表单。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingAsk {
    pub id: u64,
    pub questions: Vec<AskQuestion>,
}

// ---------------------------------------------------------------------------
// 前端 → 后端
// ---------------------------------------------------------------------------

/// 前端 → 后端。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    /// 提交一条用户消息。
    ///
    /// 会话正在跑时**不拒绝**：带编号（用户在输入框里发的）的作为插话，模型**下一次
    /// 请求**就带上（见 `steer.rs`），不必等这一轮跑完；没编号的（后台命令完成、助理
    /// 派活之类）和压缩期间到的照旧排队，这一轮跑完再作为新的一轮。这是「边看它干活
    /// 边补充要求」必须的能力 —— 输入框在生成期间锁死，用户就只能等它跑完（可能好几
    /// 分钟）才能说下一句。
    ///
    /// `text` 里可以带 `/命令`、`@文件`、`[img:...]` —— 展开在会话侧做，
    /// 见 `session/helpers.rs::expand_input`。
    SendPrompt {
        text: String,
        /// 前端给这条消息编的号。`turn_started` 会原样带回，界面据此把
        /// 「排队中」的那条挪进对话里 —— 没有它，界面只能猜哪条被接受了。
        #[serde(default)]
        id: Option<u64>,
        /// 插队：中断正在跑的这一轮，让这条消息作为新的一轮**下一个**执行。
        #[serde(default)]
        interject: bool,
    },
    /// 把已经排队的某条消息提到最前面，并中断当前轮（界面上那个「插队」按钮）。
    PromotePrompt { id: u64 },
    /// 撤回一条还没开始跑的消息（界面上排队条的「×」）。
    DropPrompt { id: u64 },
    /// 对**一条正在跑的**工具调用做操作（界面上 bash 卡片里那两颗按钮）。
    ///
    /// `call_id` 就是 `tool_started` 事件里那个 id。与 `Cancel` 的区别见
    /// `tools/control.rs` 的模块头：这里只动这一条命令，不动整轮。
    ToolAction {
        call_id: String,
        action: ToolActionKind,
    },
    /// 终止一条后台命令（界面上后台任务条里的「终止」）。与模型自己 `kill_shell` 不同：
    /// 模型并不知道，所以会收到一条「被用户终止」的通知（见 carter 的 `kill_by_user`）。
    KillShell { shell_id: String },
    /// 终止一组后台子 agent（界面上后台任务条里的「终止」）。同样会给模型一条
    /// 「被用户终止」的通知（见 carter 的 `BackgroundAgents::cancel_by_user`）。
    KillAgents { task_id: String },
    /// 中断当前轮。已经生成的内容保留。
    Cancel,
    /// 重跑某一轮用户输入（界面上回答下面的「重试」）。
    ///
    /// `turn` 是那一轮的序号，与 `turn_started` / 历史消息上那个数**同一个口径**。
    /// 会话先把历史回退到这一轮之前，再把它原样重跑一遍 —— 所以这一轮之后
    /// 的对话会一并丢掉。注意这只回滚**对话**，不动磁盘：已经改过的文件保持现状。
    Regenerate { turn: u32 },
    /// 就地重写第 `turn` 轮的最后一条回答（界面上回答下面的「重试」）。
    ///
    /// 与 `Regenerate` 不同，提问和这一轮前面的工具往返都留着，模型拿到的上下文与
    /// 它当初写这条回答时完全相同。之后的轮次同样会丢掉，磁盘同样不动。
    RetryReply { turn: u32 },
    /// 切换本会话使用的模型（`provider/model` 形式）。
    SetModel { model: String },
    /// 渠道改了名（设置页保存渠道时）：模型引用里的渠道名跟着换，模型本身不变。
    ///
    /// 后端内部发的（见 `session::follow_provider_rename`），前端不发，所以 `types.ts`
    /// 里没有对应项 —— 与 `Record` 一样。不复用 `SetModel`：那条会弹「模型已切换」
    /// 「这一轮结束后切换」，而用户只是改了个名字，对话本身什么都没换。
    ProviderRenamed { from: String, to: String },
    /// 回答 `ask_user_question` 提的问题。
    ///
    /// `answers` 与问题一一对应，每项是该问题选中的标签（或自由输入）。
    /// 空数组 = 这一问被跳过。
    AnswerForm { id: u64, answers: Vec<Vec<String>> },
    /// 长任务目标（`/goal`）的操作。状态转移规则见 `goal.rs::apply_action`。
    Goal { action: GoalCommand },
    /// 手动压缩上下文（`/compact`）。
    ///
    /// 与自动压缩走同一个函数，区别只在目标值：手动压缩把目标定成 0，于是一定会
    /// 走到摘要那一档（历史太短切不出中段时除外）。生成中收到会排队，这一轮跑完再压。
    Compact,
    /// 往历史里记一条消息，**不**跑模型（助理汇报用）。空闲时立刻落进历史；生成中
    /// 排在这一轮之后。界面照常收到一条带 `prompt` 的 `turn_started` + `idle`。
    ///
    /// 汇报每来一条就跑一轮的话，助理对话会被它们撑大，每一轮还带着整段上下文 ——
    /// 用户不在场时这一轮也没人看。改成只记一笔：用户下次开口时模型一并看到。
    ///
    /// `report` 是这段话属于哪张工单、那张工单的对话是哪条。由发起记录的那一侧按工单
    /// 本身填好，跟着这一轮存进 `timeline`（会话文件里放不下），界面据此把卡片绑到
    /// 工单上 —— **不从正文里解析**，正文怎么写只是给模型看的。
    Record {
        text: String,
        #[serde(default)]
        report: Option<crate::timeline::ReportTag>,
    },
    /// 清空底栏的变更条：从下一轮起重新统计（界面上变更条的「清空」）。
    ///
    /// 只动统计口径，不动磁盘上的文件。生成中收到会排队，这一轮跑完再清 ——
    /// 否则正在跑的这一轮算在起点前还是后说不清。
    ClearChanges,
    /// 助理对话：不等空闲、跨天这些条件，立刻结束这一期（界面上「开新一期」）。
    ///
    /// 与自动切期走同一个函数：原话进往期存档、整理纪要与记忆、历史从空开始。
    /// 之后模型只看得到纪要与记忆，原话还能在面板里翻、用 `assistant_recall` 查。
    /// 别的会话收到时什么都不做；生成中收到会排队，这一轮跑完再切。
    NewEpisode,
}

/// 单条工具调用的操作。见 `Command::ToolAction`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolActionKind {
    /// 杀掉这条命令，把「被中断」的结果回灌给模型，这一轮继续。
    Interrupt,
    /// 命令继续跑，工具立刻返回 `shell_id`，之后用 `bash_output` 读。
    Background,
}

/// `/goal` 的具体动作 —— 类型是 carter 的那份（状态转移规则在 `carter::goal::apply_action`）。
/// 解析在输入框那一侧做一次就够，后端只认结构化枚举。
pub use carter::goal::GoalCommand;

// ---------------------------------------------------------------------------
// 后端 → 前端
// ---------------------------------------------------------------------------

/// 后端 → 前端。统一走 `carter://event`。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AppEvent {
    /// 某个会话里发生的事。
    Session {
        session_id: String,
        event: SessionEvent,
    },
    /// `~/.carter/config.toml` 被界面改过并已热重载。
    ///
    /// 各设置页据此重拉数据 —— 改完渠道后「模型」页上的列表必须跟着变，
    /// 否则用户会看到一份自相矛盾的界面。
    ConfigChanged,
    /// `~/.carter-app/settings.json`（应用自己的界面设置）被改过。
    ///
    /// 生产者是 `carter_settings` 工具与它的 reload：模型在对话里改了主题、语言、
    /// 工具开关之后，界面必须立刻跟上，否则用户看到的是「它说改好了，界面没变」。
    /// 与 [`Self::ConfigChanged`] 分开：这个文件 carter CLI 不认，渠道 / 模型
    /// 列表也与它无关，没有理由让它带着几个设置页一起重拉。
    SettingsChanged,
    /// 与具体会话无关的失败（命令层出错等）。
    Error { message: String },
    /// 定时任务触发了。
    ///
    /// 界面收到之后要**刷新会话列表**（新开的那条对话立刻出现在侧栏里），但
    /// 不切过去 —— 用户可能正看着另一条对话，被强行拽走只会让人莫名。想知道
    /// 跑成什么样，点侧栏里那一条。
    ScheduleFired {
        schedule_id: String,
        name: String,
        /// 新开的会话。`None` = 连会话都没开出来（`error` 里有原因）。
        #[serde(default)]
        session_id: Option<String>,
        #[serde(default)]
        error: Option<String>,
    },
    /// 常驻助理的状态变了（轮询、决定、工单）。界面据此重拉面板与角标。
    ///
    /// 不带载荷：状态整份由 `get_assistant` 取。变化很碎（一次轮询就改好几处），
    /// 逐条推增量让界面自己拼，迟早拼出一份与盘上对不上的状态。
    AssistantChanged,
    /// 一张工单进入了要人处理的状态。外壳把它变成系统通知 —— 这是助理唯一主动
    /// 出声的地方。
    AssistantAlert {
        ticket_id: String,
        title: String,
        body: String,
    },
    /// 托盘菜单点了「助理」：界面打开助理对话。
    AssistantOpen,
    /// 秘书工作流新增了一条。工作台页面直接追加，不用整份重拉。
    AssistantFeed {
        item: crate::assistant::feed::FeedItem,
    },
    /// 一条助理的执行会话跑完了一轮。界面据此拉起（或刷新）常驻的助理对话。
    AssistantTurnEnded { session_id: String },
    /// 助理刚给一张工单开出了执行会话。
    ///
    /// 单独一条事件、而且**不等这一轮跑完**：派完工单，侧栏里那条对话就该立刻出现，
    /// 用户点得到。只靠 `AssistantChanged` 不够 —— 那个只重拉面板，不重拉会话列表。
    TicketSessionOpened { session_id: String },
    /// 一条会话给另一条发了信（见 `peers.rs`）。界面据此刷新侧栏（收信方可能刚被续接起来），
    /// 并在用户没看着收信方时提示一句。
    PeerMessage {
        from: String,
        to: String,
        preview: String,
    },
    /// IM 连接器（钉钉等）底层命令的一行输出。
    ///
    /// 安装要下载几十 MB、登录要等人扫码，静默几分钟用户只会以为按钮没反应。
    /// 每一行都推给界面，那个日志框同时是「正在干活」的证据和故障时的诊断材料。
    ConnectorOutput { vendor: String, line: String },
    /// 扫码登录的授权页地址（`dws auth login` 打在 stderr 里的那一条）。
    ///
    /// 单独一条事件，不从文本里再解析一遍：界面要拿它做实打实的「打开授权页」
    /// 按钮 —— 浏览器没被拉起来时，那是唯一的出路。
    ConnectorAuthUrl { vendor: String, url: String },
    /// 一个连接器动作（装 CLI / 装技能 / 登录 / 退出）结束了。
    ///
    /// 界面据此重拉整张卡片：只改一个字不如重算一遍状态可靠（成功与「其实没成功」
    /// 之间差的往往就是某一份本地文件）。
    ConnectorDone {
        vendor: String,
        ok: bool,
        #[serde(default)]
        message: Option<String>,
    },
}

/// 一个会话内的事件流。
///
/// 顺序即语义：前端按到达顺序把 `thinking_delta` / `text_delta` 攒进同一个
/// 助手气泡，`tool_started` 与 `tool_finished` 按 `call_id` 配对。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SessionEvent {
    /// 会话就绪（刚创建或刚续接）。历史不由事件回放，走 `create_session` 的返回值。
    Ready {
        session_id: String,
        /// 真正发给上游的模型名（`ModelInfo::api_name`）。
        model: String,
        /// 模型引用 `渠道/显示名`。界面上一律显示这一种写法 —— `api_name` 只是
        /// 请求里那串名字，光看它分不出用户配的哪个模型。
        #[serde(default)]
        model_ref: String,
        cwd: String,
        resumed: bool,
    },
    /// 当前模型变了（`/model` 切换）。与 `ready` 分开，是因为它不动会话的其余
    /// 身份（cwd、历史）；界面只需要换掉「当前模型」那一处显示。
    ModelChanged {
        /// 真正发给上游的模型名。
        model: String,
        /// `渠道/显示名`，见 [`SessionEvent::Ready`] 的说明。
        #[serde(default)]
        model_ref: String,
    },
    /// 一轮开始。
    ///
    /// `prompt_id` 只在这条用户消息**刚被接受**时出现（排队队列里拿出来的那一条）；
    /// 自动继续（`/goal`）推起来的一轮没有它——界面靠这个区分「用户说的」和
    /// 「系统推的」，不会把排队消息算到自动继续头上。
    TurnStarted {
        turn: u32,
        #[serde(default)]
        prompt_id: Option<u64>,
        /// 这条用户消息的**原文**（展开 `/命令`、`@文件` 之前）。
        ///
        /// 界面靠它画出用户气泡 —— 不能只靠 `prompt_id` 去自己的排队表里查：
        /// 界面可能刚重连、或者用户点「撤回」的动作晚了一拍，查不到就成了一条
        /// 没有用户发言的回答。有原文就总能画对。
        #[serde(default)]
        prompt: Option<String>,
        /// 这一轮被问的时刻（epoch 毫秒）。界面在用户气泡旁边显示它。
        ///
        /// 与落盘的那份（见 `timeline.rs`）同一个数：重连、重开会话之后显示的
        /// 时间要与当时看到的一致，不能按「界面收到事件的时刻」重新算一遍。
        #[serde(default)]
        started_at: u64,
        /// 这一轮是助理记进来的工单消息时，它属于哪张工单（见 `Command::Record`）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        report: Option<crate::timeline::ReportTag>,
    },
    /// 一轮进行中用户补的话，这一次请求就带给模型了（见 `steer.rs`）。
    ///
    /// 不开新的一轮：界面把它画成一条用户气泡，接在这一轮已经产出的东西后面，模型接下来的
    /// 话接在气泡下面。`prompt_id` 是发送时那个编号，界面据此把它从待发条里摘掉。
    PromptInjected { prompt_id: u64, prompt: String },
    /// 一轮跑完了（回答已经有了，或这一轮失败/被中断）。
    ///
    /// 与 `Idle` 分开：`Idle` 是「会话闲下来了」，一轮结束之后长任务目标可能立刻
    /// 又推起来下一轮，那时 `Idle` 在整条自动继续链走完之前根本不会发。而每条
    /// 回答完成后都要显示完成时刻，界面需要的是「这一轮到此为止」这个点。
    TurnEnded {
        turn: u32,
        /// 跑完的时刻（epoch 毫秒）。
        at: u64,
        /// 这一轮失败了（界面可以把它标成红的）。
        #[serde(default)]
        failed: bool,
        /// 用户中途按了停止。回答是不完整的，时间仍然要显示。
        #[serde(default)]
        cancelled: bool,
    },
    /// 历史被回退到第 `turn` 轮之前（用户点了「重试」）。
    ///
    /// 界面收到之后要把这一轮及之后的回答从列表里拿掉 —— 事件不回放，界面自己不删
    /// 就会与后台的历史对不上（刷新一次才「突然少了一截」）。这一轮的**用户气泡**
    /// 要留着：紧接着来的一条 `turn_started` 不带 `prompt`，不会再画一遍。
    ///
    /// 改写提问不走这里：它开一条新分支（见 `sessions::fork`），原会话一个字不动。
    TurnRetracted { turn: u32 },
    /// 历史被就地截短（回答上的「重试」），界面按这份历史整个重建。
    ///
    /// 不复用 `TurnRetracted`：那边切在用户气泡上，界面自己删得准；这里切在一轮
    /// 中间的某条助手消息上，而实时那一轮在界面上是一整块，分不出边界。
    HistoryReplaced {
        history: Vec<crate::view::MessageView>,
        prompts: Vec<crate::prompts::TurnPrompt>,
        changes: Vec<crate::changes::TurnFiles>,
        changes_since: u32,
        /// 每一轮的起止时刻，按重建后的轮次号（见 `timeline.rs`）。
        #[serde(default)]
        times: Vec<crate::timeline::TurnTime>,
    },
    /// 模型请求遇到暂时性错误（限流、5xx、断线、超时），`delay_ms` 之后自动重发 ——
    /// 第 `attempt` 次，共 `max` 次。重试由 carter 的 `run_turn` 做，这里只是转述。
    ///
    /// 收到这条时，**这一次请求**已经流出来的正文 / 思考作废（不进历史，重发后模型
    /// 从头再说）：界面要把这一轮末尾那几段撤掉，并在「正在生成」的位置说明在重试。
    /// 之后要么接着来增量（重试成了），要么再来一条 `Retrying`，要么 `Error`（放弃了）。
    Retrying {
        attempt: u32,
        max: u32,
        delay_ms: u64,
        /// 这次是为什么没成（单行）。
        error: String,
    },
    /// 思考增量。签名分片不会传到这里（对模型有用，对人没意义）。
    ThinkingDelta { text: String },
    /// 正文增量。
    TextDelta { text: String },
    /// 一段正文结束（换行/收尾），前端据此收束当前气泡。
    TextEnd,
    /// 工具调用即将执行。`args` 是**完整**的参数对象。
    ///
    /// `agent_id`：这次调用是哪个子 agent 敲的（与 `AgentProgress` 里那一行的 `id`
    /// 同一个）。主对话自己的调用为 `None`。界面靠它把子 agent 的卡片收进它那一行
    /// 底下，而不是与主对话的卡片平铺在一起。
    ToolStarted {
        call_id: String,
        name: String,
        args: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent_id: Option<String>,
    },
    /// 工具还在跑时的一段输出（增量）。目前只有 bash 发，约每 150ms 一批。
    ///
    /// 只给界面看，不进历史、不回放：结果到达时 `ToolFinished.content` 取代它。
    ToolOutput {
        call_id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent_id: Option<String>,
    },
    /// 工具执行结束。与 `ToolStarted` 按 `call_id` 配对。
    ///
    /// `content` 是工具回灌给模型的那段正文（可能被截断，截断处有明确标注）。
    ToolFinished {
        call_id: String,
        ok: bool,
        content: String,
        elapsed_ms: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent_id: Option<String>,
    },
    /// 这条会话里**已经跑完**的工具调用（整表快照，只随接回时带回）。
    ///
    /// 工具事件不回放：切走页面再回来时，那些卡片只剩历史里的 `tool_use`，结果
    /// 是空的 —— 看起来像还卡在那里。接回时把 `live` 里已经落定的那几条一并带上，
    /// 界面按 `call_id` 补进卡片。
    ///
    /// `result` 是截断过的展示文本（与 `ToolFinished.content` 同一口径）。
    ToolHistory { tools: Vec<ToolUsageView> },
    /// `task` 工具里各个子 agent 的进度（整表快照）。前台与后台的组都走这里。
    AgentProgress {
        call_id: String,
        agents: Vec<AgentRun>,
    },
    /// 后台子 agent 表变了（起一组 / 进度 / 全部结束 / 被终止）。
    ///
    /// 与 `BackgroundShells` 同一套：整表快照，只含**还在跑的**组。前台这一轮可能
    /// 早就结束了而它们还在跑，界面要在输入框上方留一条提醒。空数组 = 全跑完了。
    /// 一组自己跑完时这条之后还会跟着一轮完成通知（`AGENT_DONE_MARK` 开头的 user 消息）。
    BackgroundAgents { groups: Vec<BackgroundAgentsView> },
    /// todo 列表整表更新。用于底栏那条进度提示。
    TodoUpdated { todos: Vec<TodoView> },
    /// 后台命令表变了（启动 / 从前台转后台 / 自己结束 / 被 `kill_shell` 结束）。
    ///
    /// 整表快照，只含**还在跑的**那些。前台那一轮可能已经结束而命令还在跑
    /// （起服务、长构建、`tail -f`），界面要据此画一条「还有后台任务在跑」的
    /// 提醒 —— 增量在这件事上没用：漏掉一条「结束了」只会让提醒条一直挂着。
    ///
    /// 空数组 = 全跑完了。命令自己结束时这条之后还会跟着一轮完成通知
    /// （见 `tools::background`），界面会看到会话被唤醒接着做。
    BackgroundShells { shells: Vec<BackgroundShellView> },
    /// 长任务目标变了（设定 / 暂停 / 恢复 / 完成 / 清除）。`None` = 已经没有目标。
    ///
    /// 会话刚建好时也会发一次：界面据此画出目标条，否则重启后目标要等下一次变化
    /// 才冒出来。
    Goal { goal: Option<GoalView> },
    /// 模型在等用户回答问题。前端渲染成表单，用 `answer_form` 回。
    AskForm {
        id: u64,
        questions: Vec<AskQuestion>,
    },
    /// 这一轮**实际**改了哪些文件（相对会话 cwd，`/` 分隔）。
    ///
    /// `files` 来自轮首挂上、轮末收起的文件系统监听（见 `changes.rs`）—— 不是解析
    /// 工具参数，所以 `bash`、子进程、MCP 的写入都在里面。`tool_files` 是记录层报
    /// 上来的 `write_file` / `edit_file` 编辑（**含子 agent 的调用**），界面按它给
    /// 「写入 / 修改」标签，并在「只统计文件工具改过的」模式下只认这一份。
    /// 轮末发一次，界面汇总进底栏的变更条。
    FilesChanged {
        turn: u32,
        files: Vec<String>,
        #[serde(default)]
        tool_files: Vec<crate::changes::ToolFile>,
    },
    /// 变更条被清空，从第 `since` 轮起重新统计。
    ChangesCleared { since: u32 },
    /// 上下文占用（输入框旁那个百分比环）。会话就绪、每轮结束、换模型、压缩之后各发一次。
    Context(ContextView),
    /// 开始压缩上下文（界面上把百分比环换成转圈）。
    CompactStarted {
        /// `true` = 占用超过触发线自动压的；`false` = 用户点的 / 打的 `/compact`。
        auto: bool,
    },
    /// 上下文压缩完了，历史被整体替换。
    ///
    /// 界面要拿 `history` **重建整个对话列表**（与打开一条历史会话同一条路）：压缩把
    /// 中段换成了一条摘要，轮次号也跟着重排了 —— 只追加一个提示的话，界面上的「重试 /
    /// 编辑」会指向已经不存在的轮次。`prompts` / `changes` 是按新轮次号重排过的那两份。
    Compacted {
        history: Vec<crate::view::MessageView>,
        prompts: Vec<crate::prompts::TurnPrompt>,
        changes: Vec<crate::changes::TurnFiles>,
        /// 变更条的统计起点，按新轮次号重排过。
        changes_since: u32,
        /// 每一轮的起止时刻，按新轮次号重排过。
        #[serde(default)]
        times: Vec<crate::timeline::TurnTime>,
        /// 压缩前后的估算占用（只算历史消息）。
        before: u64,
        after: u64,
        /// 用上了哪一档摘要：`L3`（结构化）/ `L2`（要点）。
        tier: String,
        /// `true` = 占用超过触发线自动压的（含 carter 在一轮中途自己压的）。
        auto: bool,
    },
    /// 一轮的用量与成本。
    TurnUsage {
        usage: UsageView,
        cost: f64,
        model: String,
    },
    /// 提示（压缩日志、上游流内错误、`@文件` 展开情况等）。
    ///
    /// `level`：`"transient"` = 几秒后自己走的轻提示（toast）—— 换模型、
    /// 目标暂停/继续这类「操作已生效」的回执；缺省 = 要挂在对话顶部直到人
    /// 点掉的那种（渠道不支持服务端工具、上游报错这类）。
    Notice {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        level: Option<String>,
    },
    /// 助理对话刚结束了一期（见 `assistant/memory.rs`）：历史已清空，面板的记忆与
    /// 纪要要重拉。
    AssistantEpisode { number: u32 },
    /// 这一轮里有值得长期记住的东西，请用户确认（见 `memory_suggest.rs`）。
    /// 轮末异步到达，可能晚于 `idle`。确认走 `accept_memory` 命令，不经过会话。
    MemorySuggestion {
        candidates: Vec<crate::memory_suggest::MemoryCandidate>,
    },
    /// 会话标题自动生成好了（首轮之后）。前端据此刷新会话列表 ——
    /// 侧栏那一行与顶部标题都取自同一份列表，刷新一处两处都对。
    Title { title: String },
    /// 一轮结束，前端可以解除「正在生成」状态。
    Idle,
    /// 本轮失败。不致命：会话还在，可以继续发消息。
    Error { message: String },
}

/// 上下文占用。
///
/// `used` 以**最近一次主对话请求**上游回报的 usage 为准：完整输入（未命中 + 缓存读写）
/// 加这次的输出 —— 输出会进历史，下一次请求就要带上它。每次主对话请求收到 usage
/// 就刷新一次（见 `session/sinks.rs::ContextTap`），压缩 / 摘要请求不算。
///
/// 还没有回报时（刚打开、刚压缩完、刚回退）才退回估算：历史 + 系统提示 + 工具声明，
/// 按模型的 tokenizer 数。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextView {
    pub used: u64,
    /// 模型的上下文窗口（`ModelInfo::context_window`）。0 = 不知道。
    pub window: u64,
    /// 自动压缩的触发线（`window × agent.compact_threshold_ratio`）。
    pub threshold: u64,
    /// 自动压缩开着没有（`agent.compact_enabled`）。
    pub auto: bool,
    /// 「系统提示 + 工具声明」按来源拆开的固定部分。
    ///
    /// 消息与空闲不在这里：它们是 `used` 与 `window` 的函数，前端现算才能跟百分比环
    /// 永远一致。上游每回报一次 usage 都会发一次 `context`，那时只有 `used` 变了，
    /// 拆好的固定部分照用；所以这一项缺省时前端要保留上一次的值（见 `store.ts`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breakdown: Option<ContextBreakdown>,
}

/// 上下文里「每轮都要带、但不属于历史」的那部分，按来源拆开。
///
/// 数都是本地按模型 tokenizer 估的。上游回报的 `used` 才是准的，面板把差额并进
/// 「消息」一行 —— 于是每一行的口径仍然是「这一行占了窗口多少」。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextBreakdown {
    /// 固定类目，按显示顺序排列（系统提示 / 技能 / 记忆文件 / 长期记忆 / 工具 / MCP 工具）。
    pub parts: Vec<ContextPart>,
    /// 记忆文件逐份的 token（`CARTER.md` / `AGENTS.md` / 全局 facts 等）。
    pub memory_files: Vec<ContextItem>,
    /// 技能目录逐条的 token。
    pub skills: Vec<ContextItem>,
}

/// 固定类目的一行。`id` 是稳定标识，前端按它取色 —— 颜色跟着类目走，不跟着排序走。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextPart {
    pub id: String,
    pub label: String,
    pub tokens: u64,
}

/// 明细列表里的一行（一份记忆文件、一条技能）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextItem {
    pub label: String,
    pub tokens: u64,
}

/// `task` 工具里一个子 agent 的当前状态。整表随 [`SessionEvent::AgentProgress`] 下发。
/// 字段与 carter 的 `AgentRun` 一一对应；前端 `types.ts` 里的 `AgentRun` 也是这份。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentRun {
    /// 这个子 agent 的 id。它自己的工具调用在 `tool_started.agent_id` 里带的就是它。
    pub id: String,
    pub description: String,
    pub status: String,
    pub steps: u32,
    pub tool: Option<String>,
    pub text: String,
}

impl From<carter::agent::AgentRun> for AgentRun {
    fn from(a: carter::agent::AgentRun) -> Self {
        Self {
            id: a.id,
            description: a.description,
            status: a.status,
            steps: a.steps,
            tool: a.tool,
            text: a.text,
        }
    }
}

/// 一张正在跑的 `task` 卡片上最近一次的子 agent 表（接回会话时随快照带回）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentProgressView {
    pub call_id: String,
    pub agents: Vec<AgentRun>,
}

/// 一组还在后台跑的子 agent（见 [`SessionEvent::BackgroundAgents`]）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackgroundAgentsView {
    /// `task_id`（`task` 工具返回给模型的那个；也是这组卡片的 `call_id`）。
    pub id: String,
    /// 开始的时刻（epoch 毫秒）。
    pub started_at: u64,
    /// 这组里每个子 agent 的当前状态。
    pub agents: Vec<AgentRun>,
}

impl From<carter::agent::RunningAgent> for BackgroundAgentsView {
    fn from(g: carter::agent::RunningAgent) -> Self {
        Self {
            id: g.id,
            started_at: g.started_at,
            agents: g.agents.into_iter().map(Into::into).collect(),
        }
    }
}

/// carter 的后台子 agent 表给的快照 → 界面视图。
pub fn background_agent_views(
    groups: Vec<carter::agent::RunningAgent>,
) -> Vec<BackgroundAgentsView> {
    groups.into_iter().map(Into::into).collect()
}

/// 一条已经跑完的工具调用（见 [`SessionEvent::ToolHistory`]）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolUsageView {
    pub call_id: String,
    pub name: String,
    pub ok: bool,
    pub result: String,
    pub elapsed_ms: u64,
}

/// 一条还在跑的后台命令（见 [`SessionEvent::BackgroundShells`]）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackgroundShellView {
    /// `shell_id`（`bash` 返回的那个）。
    pub id: String,
    /// 起它时的命令行原文。界面截断显示，完整内容留在 `title` 里。
    pub command: String,
    /// 开始的时刻（epoch 毫秒）。界面据此显示「已运行多久」。
    pub started_at: u64,
    /// 怎么进的后台：`model`（模型起的）| `user`（用户按了转后台）| `timeout`（超时自动转）。
    pub origin: String,
}

impl From<carter::tools::RunningShell> for BackgroundShellView {
    fn from(s: carter::tools::RunningShell) -> Self {
        use carter::tools::Origin;
        Self {
            id: s.id,
            command: s.command,
            started_at: s.started_at,
            origin: match s.origin {
                Origin::Model => "model",
                Origin::User => "user",
                Origin::Timeout => "timeout",
            }
            .to_string(),
        }
    }
}

/// carter 的后台表给的快照 → 界面视图。
pub fn background_views(shells: Vec<carter::tools::RunningShell>) -> Vec<BackgroundShellView> {
    shells.into_iter().map(Into::into).collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TodoView {
    pub content: String,
    pub active_form: String,
    /// `pending` | `in_progress` | `completed`
    pub status: String,
}

/// 长任务目标的界面视图 —— carter 的那份，前端 `types.ts` 里的 `GoalView` 与它一一对应。
pub use carter::goal::GoalView;

/// 用量视图。
///
/// 字段名与底座保持一致（`input_tokens` 是**未命中缓存**的输入），
/// 因为界面要显示 cache 命中情况，改名会让人对不上账。
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct UsageView {
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub thinking_tokens: u32,
    pub cache_read_tokens: u32,
    pub cache_write_tokens: u32,
}

impl From<&llm_adapt_core::Usage> for UsageView {
    fn from(u: &llm_adapt_core::Usage) -> Self {
        Self {
            input_tokens: u.input_tokens,
            output_tokens: u.output_tokens,
            thinking_tokens: u.thinking_tokens,
            cache_read_tokens: u.cache.read_tokens,
            cache_write_tokens: u.cache.write.total,
        }
    }
}
