//! 应用状态：会话列表 + 当前对话 + 一轮的实时增量。
//!
//! 用 zustand 而不是 Context：流式期间 `text_delta` 每几十毫秒来一次，每次都要改
//! 状态。Context 会把整棵树重渲染；zustand 的选择器订阅能把重渲染压到真正用到
//! 那段状态的那几个组件上。
//!
//! ## 为什么 text 与 thinking 是**并列的 item**，不是一个字段
//!
//! 模型会交错输出思考与正文（想一段、写一段、再想一段）。如果把它们塞进同一个
//! 字符串，界面上就只能二选一显示，或者把思考混进正文里。拆成按到达顺序排列的
//! item 列表，渲染层可以「思考折叠成 details、正文渲染成 markdown」，两者都保序。
//! `text_end` 到来时把当前 text item 标记 `closed`，下一个 `text_delta` 才会另起一条 ——
//! 这是让「正文 → 思考 → 正文」不会粘成一段的关键。
//!
//! ## 为什么主对话与侧边聊天共用一份 reducer
//!
//! 侧边聊天（`/btw`）是同时跑着的**另一条**对话，它的事件与主对话走同一条广播，
//! 只是 `session_id` 不同（见 `lib/events.ts`）。两条对话的事件词汇完全一样，
//! 所以状态形状与处理逻辑也应该是同一份：`Conv` + `reduceConv`。差别只在
//! 「放在哪儿」——主对话摊在 store 顶层（`turns` / `streaming` / …），侧边聊天挂在
//! `side` 上。
//!
//! 顶层那一份**刻意不顺带改成 `conv` 子对象**：那样要动五个组件的选择器，
//! 而收益只是对称好看一点。

import { create } from "zustand";

import type {
  AgentRun,
  AppInfo,
  AppSettings,
  AskQuestion,
  AssistantView,
  BackgroundAgentsView,
  BackgroundShellView,
  BlockView,
  ContextView,
  CreatedSession,
  CreatedSide,
  FeedItem,
  GoalView,
  LiveView,
  MemoryCandidate,
  MessageView,
  ReleaseInfo,
  SessionEvent,
  SessionRow,
  TodoView,
  ToolUsageView,
  TurnFiles,
  TurnPrompt,
  TurnTime,
  UsageView,
} from "./lib/api";
import { contextKey, type PromptContext } from "./lib/promptContext";

/** 助手轮里的一个片段。 */
export type Item =
  | { kind: "text"; text: string; closed: boolean }
  | { kind: "thinking"; text: string; hasSignature?: boolean }
  | {
      kind: "tool";
      callId: string;
      name: string;
      /** **完整的**参数对象。差异化渲染靠它（见 components/toolcards）。 */
      args: unknown;
      result?: { ok: boolean; content: string; elapsedMs: number };
      /**
       * 只有 `task` 工具有：它派出去的那几个子 agent 的实时状态。整表替换，见后端
       * `AgentProgress`。每个子 agent 自己的工具调用在 `Conv.agentTools[agents[i].id]`。
       */
      agents?: AgentRun[];
      /**
       * 命令还在跑时已经产出的输出（`tool_output` 增量拼起来）。结果到达后不再用，
       * 也不进历史。只保留末尾 {@link LIVE_OUTPUT_MAX} 个字符 —— 一条刷屏的构建
       * 不该把 store 撑大。
       */
      liveOutput?: string;
      /**
       * 这条调用属于哪条会话。卡片上的「中断命令 / 转后台」要按它回传 ——
       * 侧边聊天的卡片不能用主对话的 id 去查。
       *
       * 历史消息里没有（那些早就跑完了，也没有按钮可点）。
       */
      sessionId?: string;
    }
  | { kind: "server"; rawType: string; summary: string }
  | { kind: "image"; mediaType: string; hash: string | null }
  /** 说明文字。`cursor` = 上下文起点（压缩、开新一期），画成一条波浪分隔线。 */
  | { kind: "note"; text: string; cursor?: boolean }
  /**
   * 这一轮中途用户插的话。放在助手轮**里面**而不是单独一个用户轮：它不开新的一轮，
   * 拆开的话「重试」按相邻助手轮找这一轮的起点时只能找到后半段。
   */
  | { kind: "steer"; text: string };

export type Turn =
  // `turn` 是**这一轮提问**的序号（0 起）。用户气泡本身也要它 —— 回答下面的
  // 「重试 / 编辑」与提问下面的「编辑」都要指名改哪一轮。自动继续那几轮不是用户
  // 说的，没有气泡，也就没有这个号。
  | {
      role: "user";
      text: string;
      /**
       * 用户**打的原文**（`/命令`、`@文件` 展开之前）。「编辑」框用它回填。
       *
       * 实时那几轮来自 `turn_started.prompt`，历史那几轮来自后端按轮存的
       * `prompts`（见 `prompts.rs`）。没有它时（这份存档出现之前录下的会话）回填
       * 退回 `text` —— 历史里存的是展开后的正文，可能带着整份文件内容。
       */
      raw?: string;
      turn?: number;
      /** 自动继续注入的那句「继续」：不画成用户气泡，但历史里确实算一轮。 */
      auto?: boolean;
    }
  // `turn` 来自 `turn_started`，是「这条回答对应哪一轮请求」的钥匙 —— 报文面板
  // 靠它把助手消息筛到那次 API 调用。历史消息没有这个数（事件不回放），为 undefined。
  // `auto` = 这一轮是长任务目标自动推起来的（用户没说话），界面上画一条分隔而不是
  // 假装用户又发了一条。
  | { role: "assistant"; turn?: number; items: Item[]; auto?: boolean };

export type ToolItem = Extract<Item, { kind: "tool" }>;

/** 实时输出在界面上保留的末尾长度（字符）。 */
export const LIVE_OUTPUT_MAX = 16 * 1024;

/** 模型提问，等用户填完一次性提交。 */
export type PendingForm = { id: number; questions: AskQuestion[] };

/** 一次自动重试：第几次、共几次、什么时候发、上一次为什么没成。 */
export type RetryView = {
  attempt: number;
  max: number;
  /** 重发的时刻（本机 epoch 毫秒）。界面拿它倒计时；过了就是「正在重试」。 */
  at: number;
  error: string;
};

/**
 * 一条对话的全部状态。
 *
 * 主对话摊在 store 顶层，侧边聊天整包挂在 `side` 上 —— 两边用同一个 `reduceConv`。
 */
export type Conv = {
  turns: Turn[];
  streaming: boolean;
  usage: UsageView | null;
  cost: number;
  todos: TodoView[];
  pendingForm: PendingForm | null;
  notice: string | null;
  /** 长任务目标（`/goal`）。`null` = 这条对话没有目标。 */
  goal: GoalView | null;
  /**
   * 每一轮**实际改过**的文件（轮次号 → 相对 cwd 的路径）。
   *
   * 来源是后端的文件系统监听（见 core 的 `changes.rs`），不是解析工具参数。
   * 历史里那几轮随 `create_session` 带回，实时那几轮走 `files_changed` 事件。
   */
  changed: Record<number, string[]>;
  /**
   * 每一轮的**起止时刻**（轮次号 → 时刻），界面在消息旁边显示时间。
   *
   * 按轮存而不是按消息存：一次用户输入可能对应多条助手消息（工具往返各一条），
   * 它们的「答完」是同一个时刻。历史那几轮随 `create_session` 带回，实时那几轮
   * 走 `turn_started` / `turn_ended`。老会话没有这份数据 —— 查不到就不显示时间。
   */
  times: Record<number, TurnTime>;
  /** 变更条的统计起点：只汇总轮次号 ≥ 它的那些轮（用户点过「清空」）。 */
  changesSince: number;
  /**
   * 起点那一轮里要跳过的前几条 item：生成中途点「清空」时，这一轮之前的工具调用
   * 已经在列表里了，只按轮次号筛会把它们又算回来。空闲时清空恒为 0。
   */
  changesSkip: number;
  /** 上下文占用（输入框旁的百分比环）。`null` = 后端还没报过。 */
  context: ContextView | null;
  /** 正在压缩上下文（环换成转圈）。 */
  compacting: boolean;
  /** 模型请求出错、正在自动重试（「正在生成」那里换成重试提示）。`null` = 没在重试。 */
  retry: RetryView | null;
  /** 等用户确认的候选记忆（输入框上方那一条）。空 = 不显示。 */
  memorySuggestions: MemoryCandidate[];
  /**
   * 还在跑的后台命令（`bash` 的 `run_in_background`）。整表快照，空 = 都跑完了。
   *
   * 前台那一轮结束时它们可能还在跑，跑完会自动唤醒会话接着做 —— 输入框上方那条
   * 提醒就认这几位。
   */
  backgroundShells: BackgroundShellView[];
  /**
   * 还在后台跑的子 agent 组（`task` 的 `run_in_background`）。整表快照，空 = 都跑完了。
   * 与 `backgroundShells` 同一条提醒条。
   */
  backgroundAgents: BackgroundAgentsView[];
  /**
   * 子 agent 各自的工具调用，按子 agent id 分组（`tool_started.agent_id`）。
   *
   * **不进 `turns`**：子 agent 的几十次 bash 不是对话内容，是某张 `task` 卡片里
   * 某一行底下的过程；后台跑的那些组更是在这一轮结束之后还在往外吐事件，塞进
   * `turns` 会凭空长出一段没人说过话的助手轮。`task` 卡片与后台任务条按 id 来这里取。
   */
  agentTools: Record<string, ToolItem[]>;
};

/**
 * 一条已经发给后端、但还没轮到它跑的消息。
 *
 * 它**不是**对话内容，所以不进 `turns`：后端真正开始处理它时会发
 * `turn_started { prompt_id }`，那时才把气泡插进对话里。提前插会让正在流式输出的
 * 那一轮被这笔用户消息截断成两段（助手轮是按「末尾」累积的）。
 */
export type QueuedPrompt = {
  id: number;
  text: string;
  /**
   * 发出时后端正空闲，不用等任何东西：`turn_started` 马上就到。
   *
   * 这种不算「排队」，不进排队条，直接在对话里画成用户气泡（否则每次发消息排队条
   * 都会闪一下）。但仍然留在 `queued` 里 —— 会话已死时的重新投递认的是这张表。
   * 投递失败时摘掉这个标记，消息回到排队条，用户还能看见、能撤回。
   */
  direct?: boolean;
};

/** 侧边聊天：一份 `Conv` + 它是谁（事件按 session_id 路由，见 `lib/events.ts`）。 */
export type SideConv = Conv & {
  sessionId: string;
  /** 真正发给上游的模型名（事件里带的就是它）。 */
  model: string;
  /** 模型引用 `渠道/块名`。界面上的模型标签用它 —— 见 `lib/modelLabel.ts`。 */
  modelRef: string;
  cwd: string;
  /** 从主对话继承下来的上下文（折叠着显示，默认不展开）。 */
  inheritedTurns: Turn[];
};

/** 「看 X 在做什么」的三个视角：工作记录 / 工单 / 接单判定。 */
export type DeskView = "feed" | "tickets" | "decisions";

type Store = Conv & {
  // 会话
  sessionId: string | null;
  /** 真正发给上游的模型名。 */
  model: string;
  /** 模型引用 `渠道/块名`，界面上的模型标签用这一种写法（见 `lib/modelLabel.ts`）。 */
  modelRef: string;
  cwd: string;
  /** 侧边聊天（`/btw`）。同时只开一个，`null` = 没开。 */
  side: SideConv | null;
  // 报文面板：open 控制显示，turn 是「只看这一轮」的筛选（null = 全部）。
  inspectorOpen: boolean;
  inspectorTurn: number | null;
  // 侧栏 / 底栏用
  sessions: SessionRow[];
  /**
   * 此刻正在跑一轮的会话 id（不论是不是当前打开的那条）。
   *
   * 侧栏靠它给每条在跑的会话亮「生成中」的点 —— 只看 `streaming` 的话，切走之后
   * 那条还在后台跑的会话就没了标记。由 `turn_started` / `idle` 事件维护，启动与
   * 刷新列表时再向后端对一次账（`busy_sessions`）。
   */
  busy: Record<string, true>;
  appInfo: AppInfo | null;
  /**
   * 启动后自动检查查到的新版本（`null` = 没有 / 还没查）。
   *
   * 不常驻成一个页面，只是给侧栏或底栏一个「有新版」的标记：用户点进去到
   * 「关于」页才看详情。手动点「检查更新」**不**写这里 —— 那是用户在那一页
   * 主动问的，答案直接显示在按钮旁边，不该再往别处挂一个标记。
   */
  updateAvailable: ReleaseInfo | null;
  /** 界面设置（主题、工具开关、侧栏宽度）。carter CLI 不读它。 */
  settings: AppSettings | null;
  /**
   * 配置被改过几次。设置页把它放进 useEffect 的依赖里，就能在
   * 「改完渠道 → 模型页跟着刷新」这类联动上自动重拉数据。
   */
  configNonce: number;
  /** 主区显示哪个视图。默认对话。 */
  view: "chat" | "settings" | "assistant" | "team";
  /**
   * 「目标与任务」页正在看的项目目录。空 = 还没选。
   *
   * 刻意**不**直接用 `cwd`：那是当前对话的目录，切到助理对话（住在家目录）时它就
   * 成了 `~`，团队页跟着变成「家目录的团队」。这里只在打开**项目**对话时跟过去，
   * 用户也可以在团队页里自己换，两边互不牵连。
   */
  teamCwd: string;
  setTeamCwd: (cwd: string) => void;
  /**
   * 会话列表被改过几次（新建 / 改名 / fork / 删除）。
   *
   * 侧栏与「会话」设置页各有一份列表（都跨项目，设置页另有全文搜索），改完一边
   * 要让另一边也跟着更新。两边都把 `refreshSessions` 作为唯一的写入口，那里把它 +1。
   */
  sessionsNonce: number;
  /**
   * 已发出、还没开始跑的消息（后端排队中的那些）。
   *
   * 「生成中还能继续打字」靠它：发出去就进这里，`turn_started` 带着 `prompt_id`
   * 回来时挪进 `turns`。换会话、重建会话都会清空。
   */
  queued: QueuedPrompt[];
  /**
   * 要塞进底部输入框的一段文字（提问上的「分叉」：新会话里把那句话摆好等用户改）。
   * 输入框取走后清回 `null`。
   */
  composerDraft: string | null;
  /**
   * 会话正在新建 / 切换，还没接上。
   *
   * 「交给卡特」现在先切到对话页、把卡片摆进输入框，再等后端把会话开出来 ——
   * 飞入的卡片要立刻有落点，不能悬在半空等后端。这段空窗里输入框既不是「未就绪」
   * （用户在等的是自己要的那条会话），也不是「能发」：单独标一下，占位文案才说得对。
   */
  opening: boolean;
  /**
   * 输入框里正摆着的上下文卡片。
   *
   * 它由输入框**自己**读，而不是「塞一个值进去、再被取走」：待办条上的勾选状态
   * 就是这份列表本身（见下面的 `toggleComposerContext`）。两份状态各记一遍的话，
   * 勾选与「真的摆进输入框」之间就隔着一个确认按钮 —— 勾了还要再点一次，
   * 而人以为勾选本身就是加入。
   */
  composerContexts: PromptContext[];

  setAppInfo: (i: AppInfo) => void;
  setUpdateAvailable: (r: ReleaseInfo | null) => void;
  setSettings: (s: AppSettings) => void;
  bumpConfig: () => void;
  setSessions: (s: SessionRow[]) => void;
  /** 标记某条会话在跑 / 闲下来了。 */
  setBusy: (id: string, busy: boolean) => void;
  /** 用后端给的整表覆盖（对账）。 */
  resetBusy: (ids: string[]) => void;
  /**
   * 把某条会话的 `updated_at` 记成现在（它刚被写过）。不碰 `sessionsNonce`。
   *
   * 列表里还没有这一行（新会话的第一句）时补一行出来 —— 新对话从这一刻起才算存在。
   */
  touchSession: (id: string) => void;
  beginSession: (c: CreatedSession, opts?: { keepComposer?: boolean }) => void;
  resetSession: () => void;
  setOpening: (opening: boolean) => void;
  addUserTurn: (text: string) => void;
  applyEvent: (e: SessionEvent) => void;
  /** 记下一条已发出、等后端开始处理的消息。 */
  enqueuePrompt: (p: QueuedPrompt) => void;
  /** 从排队里拿掉（被撤回、或已经开始跑了）。 */
  removeQueuedPrompt: (id: number) => void;
  /** 会话重建之后把排队原样放回去（顺序不变）。 */
  restoreQueued: (list: QueuedPrompt[]) => void;
  /** 后端明确失败时的兜底：别让界面永远停在「正在生成」。 */
  clearStreaming: () => void;
  setNotice: (m: string | null) => void;
  /** 记忆建议条上处理完一条（记住或忽略），把它从条上拿掉。 */
  dropMemorySuggestion: (content: string) => void;
  clearPendingForm: () => void;
  openInspector: (turn?: number | null) => void;
  closeInspector: () => void;
  setInspectorTurn: (turn: number | null) => void;
  setView: (v: "chat" | "settings" | "assistant" | "team") => void;
  /** 常驻助理的状态（面板与侧栏角标共用一份，`assistant_changed` 时重拉）。 */
  assistant: AssistantView | null;
  setAssistant: (a: AssistantView) => void;
  /**
   * 秘书工作流（工作台的瀑布消息，旧的在前）。打开工作台时拉一次，之后靠
   * `assistant_feed` 事件追加；往上翻时在前面补。
   */
  feed: FeedItem[];
  setFeed: (items: FeedItem[]) => void;
  appendFeed: (item: FeedItem) => void;
  prependFeed: (items: FeedItem[]) => void;
  /** 工作台上正在看哪张工单的对话（右侧抽屉）。null = 没开。 */
  /**
   * 卡特助理页的两栏：和秘书说话（老板视角）/ 秘书在工作（工作台）。
   *
   * 两个视角共用一页，顶部用一颗药丸切换。拆成两个菜单页面时，老板得在两处之间
   * 来回找；合成一页之后，「它现在在干什么」是对话旁边的一个动作。
   */
  assistantTab: "chat" | "desk";
  setAssistantTab: (v: "chat" | "desk") => void;
  /** 「看 X 在做什么」里的三个视角：工作记录（瀑布）/ 工单 / 接单判定。 */
  deskView: DeskView;
  setDeskView: (v: DeskView) => void;
  deskTicket: string | null;
  setDeskTicket: (id: string | null) => void;
  /**
   * 请求对话视图把某一轮滚进视野并闪一下（见 `sessionOps.jumpToTurn`）。落位后清掉。
   *
   * `id` 是这次请求的身份，不是轮次号：连着两次都跳到同一轮时，只按 `turn` 去重
   * 会把第二次当成「已经跳过了」直接吞掉 —— 那正是「偶尔跳不过去」的由来。
   */
  focusTurn: { sessionId: string; turn: number; id: number } | null;
  requestTurnFocus: (sessionId: string, turn: number) => void;
  clearTurnFocus: () => void;
  setComposerDraft: (text: string | null) => void;
  /** 整体替换输入框里的卡片（分叉草稿带进来的、发送后清空）。 */
  setComposerContexts: (contexts: PromptContext[]) => void;
  /** 有就撤掉、没有就摆上 —— 待办条的勾选直接走这一条。 */
  toggleComposerContext: (card: PromptContext) => void;
  // 侧边聊天
  beginSide: (c: CreatedSide) => void;
  closeSide: () => void;
  addSideUserTurn: (text: string) => void;
  applySideEvent: (e: SessionEvent) => void;
  setSideNotice: (m: string | null) => void;
};

// ---------------------------------------------------------------------------
// 纯函数：turns 的增量更新。全部返回新数组/新对象，保证 zustand 能看出变化。
// ---------------------------------------------------------------------------

/**
 * 取末尾的助手轮；末尾不是助手轮就新开一个空的。
 *
 * 新开的那条**沿用前一句提问的轮次号**：走到这里说明 `turn_started` 没赶上 ——
 * 接回一条正在跑的会话时这一轮还什么都没产出（`withLive` 没东西可画），或一轮中途
 * 历史被整个换掉。回答属于谁只能从提问上认；不带号的话，界面认不出它就是正在跑的
 * 那一轮，「正在生成」的圆点、过程行的转圈、完成时刻与报文入口会一起消失。
 */
function withAssistant(turns: Turn[], fn: (items: Item[]) => Item[]): Turn[] {
  const last = turns[turns.length - 1];
  if (last && last.role === "assistant") {
    // 带上 turn 与 auto，否则每次增量都会把「这条回答属于哪一轮」丢掉。
    return [
      ...turns.slice(0, -1),
      { role: "assistant", turn: last.turn, auto: last.auto, items: fn(last.items) },
    ];
  }
  return [...turns, { role: "assistant", turn: last?.turn, items: fn([]) }];
}

/**
 * 第 `turn` 轮回答在列表里的起点（下标）；没有就是 -1。
 *
 * 一次用户输入可能对应**多条**助手轮（工具往返各一条，见 `historyToTurns`），
 * 所以要从后往前找第一条 `turn` 相同的助手轮 —— 它们总是连在一起。
 */
function lastAssistantIndexOfTurn(turns: Turn[], turn: number): number {
  for (let i = turns.length - 1; i >= 0; i--) {
    const t = turns[i];
    if (t.role === "assistant" && t.turn === turn) {
      let j = i;
      while (j > 0) {
        const prev = turns[j - 1];
        if (prev.role !== "assistant" || prev.turn !== turn) break;
        j -= 1;
      }
      return j;
    }
  }
  return -1;
}

/** 往末尾的 text item 追加；它已 closed 或不存在就新起一条。 */
function appendText(items: Item[], text: string): Item[] {
  const last = items[items.length - 1];
  if (last && last.kind === "text" && !last.closed) {
    return [...items.slice(0, -1), { ...last, text: last.text + text }];
  }
  return [...items, { kind: "text", text, closed: false }];
}

/** 思考增量：与 text 分开攒，互不吞并。 */
function appendThinking(items: Item[], text: string): Item[] {
  const last = items[items.length - 1];
  if (last && last.kind === "thinking") {
    return [...items.slice(0, -1), { ...last, text: last.text + text }];
  }
  return [...items, { kind: "thinking", text }];
}

/** 收束末尾的 text item，让后续增量另起一条。 */
function closeText(items: Item[]): Item[] {
  const last = items[items.length - 1];
  if (last && last.kind === "text" && !last.closed) {
    return [...items.slice(0, -1), { ...last, closed: true }];
  }
  return items;
}

/**
 * 撤掉最后一条回答末尾的正文 / 思考：它们属于一次没成、马上要重发的请求。
 *
 * 一次请求的块顺序是「思考 → 正文 → 工具调用」，工具卡片要等这次请求收完才出现，
 * 所以末尾连续的正文与思考就是这一次的；再往前的工具卡、插话是之前的请求留下的，不动。
 */
function retractPartial(turns: Turn[]): Turn[] {
  const last = turns[turns.length - 1];
  if (last?.role !== "assistant") return turns;
  let end = last.items.length;
  while (
    end > 0 &&
    (last.items[end - 1].kind === "text" || last.items[end - 1].kind === "thinking")
  )
    end--;
  if (end === last.items.length) return turns;
  return [...turns.slice(0, -1), { ...last, items: last.items.slice(0, end) }];
}

/**
 * 按 `call_id` 回填工具结果。
 *
 * 不从末尾盲取「最后一个没结果的工具卡片」：并发工具调用时结果可能乱序到达
 * （尤其服务端工具），只有 id 配对才可信。
 */
function fillToolResult(
  turns: Turn[],
  callId: string,
  result: { ok: boolean; content: string; elapsedMs: number },
): Turn[] {
  for (let i = turns.length - 1; i >= 0; i--) {
    const t = turns[i];
    if (t.role !== "assistant") continue;
    const j = t.items.findIndex((it) => it.kind === "tool" && it.callId === callId);
    if (j >= 0) {
      const items = t.items.slice();
      const tool = items[j] as Extract<Item, { kind: "tool" }>;
      items[j] = { ...tool, result };
      const next = turns.slice();
      next[i] = { role: "assistant", turn: t.turn, auto: t.auto, items };
      return next;
    }
  }
  return turns;
}

/** 按 `call_id` 换掉那张 task 卡上的子 agent 表。找不到就原样返回（不新开轮次）。 */
function updateAgents(turns: Turn[], callId: string, agents: AgentRun[]): Turn[] {
  for (let i = turns.length - 1; i >= 0; i--) {
    const t = turns[i];
    if (t.role !== "assistant") continue;
    const j = t.items.findIndex((it) => it.kind === "tool" && it.callId === callId);
    if (j >= 0) {
      const items = t.items.slice();
      items[j] = { ...(items[j] as ToolItem), agents };
      const next = turns.slice();
      next[i] = { ...t, items };
      return next;
    }
  }
  return turns;
}

/** 子 agent 的一次调用进它自己那一格。整表换新对象，zustand 才看得出变化。 */
function appendAgentTool(
  map: Record<string, ToolItem[]>,
  agentId: string,
  item: ToolItem,
): Record<string, ToolItem[]> {
  return { ...map, [agentId]: [...(map[agentId] ?? []), item] };
}

/** 按 `call_id` 改子 agent 那一格里的某一条。找不到就原样返回（不换对象）。 */
function mapAgentTool(
  map: Record<string, ToolItem[]>,
  agentId: string,
  callId: string,
  fn: (it: ToolItem) => ToolItem,
): Record<string, ToolItem[]> {
  const list = map[agentId];
  if (!list) return map;
  const j = list.findIndex((it) => it.callId === callId);
  if (j < 0) return map;
  const next = list.slice();
  next[j] = fn(list[j]);
  return { ...map, [agentId]: next };
}

/**
 * 事件 → 一条对话状态的增量。主对话与侧边聊天共用这一份。
 *
 * `sessionId` 只用于给新出现的工具卡片打上归属（见 `Item` 的 tool 变体）。
 */
export function reduceConv(c: Conv, e: SessionEvent, sessionId?: string): Partial<Conv> {
  switch (e.type) {
    case "turn_started": {
      const last = c.turns[c.turns.length - 1];
      // 开始时刻：重跑同一轮时以这一遍为准，上一遍的完成时刻一起清掉（与后端
      // `timeline::started` 同一个口径）。老后端不带这个字段 —— 那时不动，界面不显示。
      const times =
        e.started_at != null
          ? {
              ...c.times,
              [e.turn]: {
                turn: e.turn,
                started_at: e.started_at,
                ended_at: null,
                report: e.report ?? null,
              },
            }
          : c.times;
      // 末尾已经是**同号**的助手轮 → 重复事件，或就地重试接着这一轮往下写，复用。
      if (last && last.role === "assistant" && last.turn === e.turn) {
        return { streaming: true, turns: c.turns, times };
      }
      // 末尾是**另一个**助手轮 → 用户没说这句话，是长任务目标在推着模型走
      // （自动继续）。另起一条并标明，别让它跟上一轮粘成一大坨 ——
      // 粘在一起就分不清哪一段是模型自己停下来的。
      if (last && last.role === "assistant") {
        return {
          streaming: true,
          times,
          turns: [...c.turns, { role: "assistant", turn: e.turn, items: [], auto: true }],
        };
      }
      return {
        streaming: true,
        times,
        turns: [...c.turns, { role: "assistant", turn: e.turn, items: [] }],
      };
    }
    case "prompt_injected":
      return {
        turns: withAssistant(c.turns, (items) => [
          ...closeText(items),
          { kind: "steer", text: e.prompt },
        ]),
      };
    case "retrying":
      return {
        turns: retractPartial(c.turns),
        retry: { attempt: e.attempt, max: e.max, at: Date.now() + e.delay_ms, error: e.error },
      };
    // 又有东西流出来了 = 重试成了，提示收掉。
    case "text_delta":
      return {
        turns: withAssistant(c.turns, (items) => appendText(items, e.text)),
        retry: null,
      };
    case "thinking_delta":
      return {
        turns: withAssistant(c.turns, (items) => appendThinking(items, e.text)),
        retry: null,
      };
    case "text_end":
      return { turns: withAssistant(c.turns, closeText) };
    case "tool_started": {
      const item: ToolItem = {
        kind: "tool",
        callId: e.call_id,
        name: e.name,
        args: e.args,
        sessionId,
      };
      // 子 agent 敲的：收进它自己那一格，不进对话（见 `Conv.agentTools`）。
      if (e.agent_id) {
        return { agentTools: appendAgentTool(c.agentTools, e.agent_id, item) };
      }
      return {
        turns: withAssistant(c.turns, (items) => [...closeText(items), item]),
        retry: null,
      };
    }
    case "tool_finished": {
      const result = { ok: e.ok, content: e.content, elapsedMs: e.elapsed_ms };
      if (e.agent_id) {
        return {
          agentTools: mapAgentTool(c.agentTools, e.agent_id, e.call_id, (it) => ({
            ...it,
            result,
          })),
        };
      }
      return { turns: fillToolResult(c.turns, e.call_id, result) };
    }
    case "tool_output": {
      const grow = (it: ToolItem): ToolItem => {
        if (it.result) return it;
        const out = (it.liveOutput ?? "") + e.text;
        return {
          ...it,
          liveOutput: out.length > LIVE_OUTPUT_MAX ? out.slice(-LIVE_OUTPUT_MAX) : out,
        };
      };
      if (e.agent_id) {
        return { agentTools: mapAgentTool(c.agentTools, e.agent_id, e.call_id, grow) };
      }
      return {
        turns: withAssistant(c.turns, (items) =>
          items.map((it) => (it.kind === "tool" && it.callId === e.call_id ? grow(it) : it)),
        ),
      };
    }
    case "agent_progress":
      // 按 `call_id` 找那张 task 卡，**不**只看末尾的助手轮：后台组在这一轮结束、
      // 用户又说了话之后还在推进度，`withAssistant` 会在用户气泡后面凭空长出一条
      // 空的助手轮。后台任务条上那一组也同步换成这份 —— 后端的表快照只在起 / 收时发，
      // 每一步的动态走的是这条事件。
      return {
        turns: updateAgents(c.turns, e.call_id, e.agents),
        backgroundAgents: c.backgroundAgents.map((g) =>
          g.id === e.call_id ? { ...g, agents: e.agents } : g,
        ),
      };
    case "todo_updated":
      return { todos: e.todos };
    case "background_shells":
      return { backgroundShells: e.shells };
    case "background_agents":
      return { backgroundAgents: e.groups };
    case "ask_form":
      return { pendingForm: { id: e.id, questions: e.questions } };
    case "files_changed":
      // 轮末一次性到达。空清单后端就不发了，这里只负责合并。
      return { changed: { ...c.changed, [e.turn]: e.files } };
    case "changes_cleared": {
      // 起点之前的记录后端已经丢了，这里一起丢，免得两边对不上。
      const changed: Record<number, string[]> = {};
      for (const [k, v] of Object.entries(c.changed)) {
        if (Number(k) >= e.since) changed[Number(k)] = v;
      }
      // 生成中途清空：起点就是正在跑的这一轮，已经画出来的那些 item 不算。
      const changesSkip = c.turns.reduce(
        (n, t) => (t.role === "assistant" && t.turn === e.since ? n + t.items.length : n),
        0,
      );
      return { changed, changesSince: e.since, changesSkip };
    }
    case "turn_retracted": {
      // 重试：把这一轮的回答及之后的轮次从列表里拿掉，只留那条用户气泡。
      //
      // 后端回退历史时保留了这一轮的用户消息（重跑要它），而紧接着的
      // `turn_started` 不带 `prompt`，不会再画一遍 —— 所以这里**不能**连用户气泡
      // 一起删，否则重跑时界面上那句话就没了。
      const i = lastAssistantIndexOfTurn(c.turns, e.turn);
      const turns = i < 0 ? c.turns : c.turns.slice(0, i);
      // 被回退掉的那几轮的变更清单也要一起丢掉，否则它们会挂在已经不存在的回答下面。
      const changed: Record<number, string[]> = {};
      for (const [k, v] of Object.entries(c.changed)) {
        if (Number(k) < e.turn) changed[Number(k)] = v;
      }
      // 起点落在被回退掉的那段里就跟着退（与后端 `changes::retract` 一致），
      // 否则重跑出来的轮次全被当成「清空之前」。
      return {
        turns,
        changed,
        changesSince: Math.min(c.changesSince, e.turn),
        changesSkip: e.turn <= c.changesSince ? 0 : c.changesSkip,
      };
    }
    case "history_replaced":
      // 就地重试：截断点在一轮中间，按后端给的历史整个重建。
      return {
        turns: historyToTurns(e.history, e.prompts),
        changed: changedRecord(e.changes),
        changesSince: e.changes_since,
        changesSkip: 0,
        times: timesRecord(e.times),
      };
    case "turn_usage":
      // 底栏要的是**整条对话**的累计账，不是这一轮：每来一轮就往已有的数上加。
      // 口径与后端 `usage.rs` 一致（重试重跑的那一遍确实花掉了，跟着一起算）。
      return { usage: addUsage(c.usage, e.usage), cost: c.cost + e.cost };
    case "goal":
      return { goal: e.goal };
    case "turn_ended":
      // 这一轮答完了：记下完成时刻。**不**收生成态 —— 长任务目标会紧接着推起
      // 下一轮，那时 `turn_started` 又把 `streaming` 打开；真正收口的是 `idle`。
      return {
        retry: null,
        times: {
          ...c.times,
          [e.turn]: {
            // 只有收尾没有开头（界面中途接上来的老会话）时，宁可让开始时刻
            // 缺省成 0，也不要凭空编一个 —— 界面上会退成只显示完成时刻。
            ...c.times[e.turn],
            turn: e.turn,
            started_at: c.times[e.turn]?.started_at ?? 0,
            ended_at: e.at,
          },
        },
      };
    case "idle":
      // 一轮收尾：解除生成态，并清掉可能还悬着的提问（模型已不再等）。
      return { streaming: false, pendingForm: null, compacting: false, retry: null };
    case "context": {
      // 压缩收尾时后端总会补发一次占用 —— 摘要没生成出来时没有 `compacted`，
      // 转圈靠这里收。
      //
      // `breakdown` 只有装配过工具的那一路才带（就绪 / 每轮结束 / 压缩之后）；
      // 上游每回报一次 usage 的这条只更新 `used`。缺省时沿用上一次那份，
      // 否则面板会在每轮中途突然变空。
      const { type: _, ...context } = e;
      const breakdown = context.breakdown ?? c.context?.breakdown ?? null;
      return { context: { ...context, breakdown }, compacting: false };
    }
    case "compact_started":
      return { compacting: true };
    case "compacted": {
      // 历史被整体替换：与打开一条历史会话同一条路重建。正在跑的那一轮（一轮中途
      // 被 carter 自己压过）已经整个在新历史里了，所以不用拼接，直接换掉。
      //
      // 摘要那条消息由 `historyToTurns` 标出来（续接时同样要认得出），这里只补一句
      // 前后对比放进提示条。
      const what = e.auto ? "上下文接近上限，已自动压缩" : "上下文已压缩";
      return {
        turns: historyToTurns(e.history, e.prompts),
        changed: changedRecord(e.changes),
        changesSince: e.changes_since,
        changesSkip: 0,
        times: timesRecord(e.times),
        compacting: false,
        notice: `${what}（${e.tier} 摘要）：历史约 ${e.before.toLocaleString()} → ${e.after.toLocaleString()} tokens`,
      };
    }
    case "notice":
      return { notice: e.message };
    // 面板的记忆与纪要由事件层去重拉（见 `lib/events.ts`），对话这边不用动。
    case "assistant_episode":
      return {};
    case "memory_suggestion":
      // 上一批还没处理完又来一批：合在一起，内容相同的只留一条。
      return {
        memorySuggestions: [
          ...c.memorySuggestions,
          ...e.candidates.filter((n) => !c.memorySuggestions.some((o) => o.content === n.content)),
        ],
      };
    case "title":
      // 标题不是对话内容，是会话列表里那一行的属性 —— 由事件层去重拉列表
      // （见 `lib/events.ts`）。这里什么都不用改。
      return {};
    case "error":
      // 重试用完了还是不行（或者根本不值得重试）：提示收掉，错误交给提示条。
      return { notice: e.message, retry: null };
    case "ready":
      // 模型与工作目录在 `ready` 里，但它们属于「会话是谁」而不是「对话内容」，
      // 由调用方处理（见 `applyEvent` / `beginSide`）。
      return {};
    case "model_changed":
      // 同上：模型属于「会话是谁」，由 `applyEvent` 落进 store 顶层。
      return {};
  }
}

/**
 * 历史里的工具参数是**紧凑 JSON 字符串**（保留模型原样的分片拼接结果）。
 * 卡片需要对象才能按字段取值，所以这里解析一次；解析不了就原样留着字符串，
 * 让兜底卡片把它显示出来 —— 坏数据不该让整条消息渲染不出来。
 */
function parseArgs(raw: string): unknown {
  if (!raw.trim()) return null;
  try {
    return JSON.parse(raw);
  } catch {
    return raw;
  }
}

// ---------------------------------------------------------------------------
// 历史 → turns（供 create_session 返回的 history 使用）
// ---------------------------------------------------------------------------

function blockToItem(b: BlockView): Item | null {
  switch (b.kind) {
    case "text":
      return { kind: "text", text: b.text, closed: true };
    case "thinking":
      return { kind: "thinking", text: b.text, hasSignature: b.has_signature };
    case "tool_call":
      return { kind: "tool", callId: b.id, name: b.name, args: parseArgs(b.args) };
    case "server_activity":
      return { kind: "server", rawType: b.raw_type, summary: b.summary };
    case "image":
      return { kind: "image", mediaType: b.media_type, hash: b.hash };
    // 工具结果的归属由所在 user 消息处理，这里不单独成项。
    case "tool_result":
      return null;
  }
}

function blockText(blocks: BlockView[]): string {
  return blocks
    .filter((b): b is Extract<BlockView, { kind: "text" }> => b.kind === "text")
    .map((b) => b.text)
    .join("\n")
    .trim();
}

/**
 * 长任务目标自动继续时，后端往历史里追加的那条用户消息的开头。
 *
 * 与 `crates/carter-app-core/src/goal.rs::CONTINUE_PROMPT` 逐字对应 —— 那边改了
 * 这里必须跟着改（否则回看历史时会冒出一个像是用户自己发的、莫名其妙的方块）。
 */
const AUTO_CONTINUE_PREFIX = "（自动继续）";

/**
 * 上下文压缩后，carter 换进历史的那条摘要消息的开头（`【历史摘要·L3】`）。
 *
 * 与 carter 的 `agent/context.rs::compact` 逐字对应。认出来是为了在它前面挂一句
 * 说明 —— 否则它看上去就像模型某一轮莫名其妙地自己写了一大段总结。
 */
const SUMMARY_PREFIX = "【历史摘要·";

/** 插话正文的第一行。与后端 `steer::STEER_HEAD` 逐字对应。 */
const STEER_HEAD = "【插话】用户在这一轮进行中补充的话（不是工具输出）：";

/**
 * 历史消息 → UI 的轮次。
 *
 * 底座把「多条 tool_result」合成**一条 user 消息**（Anthropic 的规范形态），
 * 所以 user 消息里可能夹着工具结果块 —— 那些要回填到前面助手轮的工具卡片上，
 * 而不是渲染成一个右对齐的用户气泡。
 *
 * `prompts` 是后端按轮存下的**用户原文**（`/命令`、`@文件` 展开之前）。历史里
 * 那一段是展开后的正文，直接拿来回填「编辑」框等于把整份文件摊进去 —— 查得到
 * 原文就挂在 `raw` 上，查不到时「编辑」退回气泡里显示的那段（见 `UserTurn`）。
 */
export function historyToTurns(history: MessageView[], prompts: TurnPrompt[] = []): Turn[] {
  const rawOf = new Map(prompts.map((p) => [p.turn, p.text]));
  let turns: Turn[] = [];
  // 上一条用户消息是「自动继续」的注入 → 接下来的助手轮是目标模式推起来的。
  let pendingAuto = false;
  for (const msg of history) {
    if (msg.role === "user") {
      for (const b of msg.blocks) {
        if (b.kind === "tool_result") {
          // 历史里没有耗时（事件不回放），给 0 —— 卡片会跳过 0 的展示。
          turns = fillToolResult(turns, b.tool_use_id, {
            ok: !b.is_error,
            content: b.text,
            elapsedMs: 0,
          });
        }
      }
      const text = blockText(msg.blocks);
      if (!text) continue;
      // 自动继续那条是应用注入的，不是用户打的字 —— 不画成用户气泡，
      // 只在下一轮上打一个记号（见 `AssistantTurn` 里那条分隔线）。
      if (text.startsWith(AUTO_CONTINUE_PREFIX)) {
        pendingAuto = true;
        continue;
      }
      if (text.startsWith(STEER_HEAD)) {
        // 同一轮的相邻助手轮渲染时会并成一块（`mergeAssistantRuns`），气泡就落在中间。
        turns.push({
          role: "assistant",
          turn: msg.turn,
          auto: pendingAuto || undefined,
          items: [{ kind: "steer", text: text.slice(STEER_HEAD.length).trim() }],
        });
        pendingAuto = false;
        continue;
      }
      turns.push({
        role: "user",
        text,
        turn: msg.turn,
        raw: msg.turn !== undefined ? rawOf.get(msg.turn) : undefined,
      });
      continue;
    }
    if (msg.role === "system") {
      const text = blockText(msg.blocks);
      if (text) turns.push({ role: "assistant", items: [{ kind: "note", text }] });
      continue;
    }
    const items = msg.blocks.map(blockToItem).filter((x): x is Item => x !== null);
    const first = items[0];
    if (first?.kind === "text" && first.text.startsWith(SUMMARY_PREFIX)) {
      items.unshift({
        kind: "note",
        cursor: true,
        text: "较早的对话已压缩成下面这段摘要，模型从这里看起",
      });
    }
    if (items.length) {
      // `turn` 由后端算好（见 `view.rs`）—— 界面上「这条回答对应哪次请求」全靠它，
      // 少了它历史里的每条回答都没有「查看报文」入口。
      turns.push({ role: "assistant", items, turn: msg.turn, auto: pendingAuto || undefined });
      pendingAuto = false;
    }
  }
  return turns;
}

/**
 * 接上一条正在跑的会话时，把进行中那一轮已经产出的东西接在历史后面。
 *
 * 历史快照只在轮次边界刷新，正在跑的这一轮在里面只有用户那句话；没有这一步，
 * 接上之后要等下一个增量才会冒出一段没头没尾的回答，前面跑过的命令也看不见。
 * 工具卡片用的 `callId` 与事件里的是同一个号，后续的 `tool_finished` 能对上。
 */
function withLive(
  turns: Turn[],
  live: LiveView[],
): { turns: Turn[]; agentTools: Record<string, ToolItem[]> } {
  const agentTools: Record<string, ToolItem[]> = {};
  if (live.length === 0) return { turns, agentTools };
  // 最后一段正文可能还在写：不收束，后续增量才会接在同一段里。
  const items: Item[] = [];
  live.forEach((x, i) => {
    if (x.kind === "text") {
      items.push({ kind: "text", text: x.text, closed: i < live.length - 1 });
      return;
    }
    if (x.kind === "user") {
      items.push({ kind: "steer", text: x.text });
      return;
    }
    const tool: ToolItem = {
      kind: "tool",
      callId: x.call_id,
      name: x.name,
      args: parseArgs(x.args),
      result: x.result === null ? undefined : { ok: true, content: x.result, elapsedMs: 0 },
    };
    // 子 agent 敲的进它自己那一格，与实时事件走的是同一条规矩。
    if (x.agent_id) {
      const list = agentTools[x.agent_id] ?? [];
      list.push(tool);
      agentTools[x.agent_id] = list;
    } else {
      items.push(tool);
    }
  });
  // 只有子 agent 的调用（后台组在轮末之后还在跑）时不开助手轮：那会在用户气泡后面
  // 凭空长出一条空的回答。
  if (items.length === 0) return { turns, agentTools };
  const last = turns[turns.length - 1];
  return { turns: [...turns, { role: "assistant", turn: last?.turn, items }], agentTools };
}

/**
 * 打开 / 接回一条会话时的对话内容：历史 + 进行中那一轮 + 已跑完的工具结果 +
 * 正在跑的 task 卡片上的子 agent 行。
 */
function openedConversation(c: CreatedSession): {
  turns: Turn[];
  agentTools: Record<string, ToolItem[]>;
  usage: UsageView | null;
  cost: number;
} {
  const restored = restoreFinished(
    withLive(historyToTurns(c.history, c.prompts), c.live ?? []),
    c.finished_tools ?? [],
  );
  // 进度事件不回放：把每张正在跑的 task 卡上的子 agent 行补回来，否则接回那一刻
  // 卡片是空的，要等下一次进度推过来才点得开。
  const turns = (c.agent_progress ?? []).reduce(
    (t, p) => updateAgents(t, p.call_id, p.agents),
    restored.turns,
  );
  // 用量同样是事件不回放的那一类：后端按会话落了一份累计账，接回时一并带回，
  // 否则一切换对话底栏就归零（见 core 的 `usage.rs`）。一条还没跑过的零账不摆出来。
  const usage = c.usage && hasUsage(c.usage) ? c.usage : null;
  return { turns, agentTools: restored.agentTools, usage, cost: c.usage?.cost ?? 0 };
}

/** 累计账里有没有实际用量（全零 = 这条会话还没跑过一轮）。 */
function hasUsage(u: UsageView): boolean {
  return (
    u.input_tokens > 0 ||
    u.output_tokens > 0 ||
    u.thinking_tokens > 0 ||
    u.cache_read_tokens > 0 ||
    u.cache_write_tokens > 0
  );
}

/** 把一轮的用量加到累计账上（底栏那条统计）。 */
function addUsage(prev: UsageView | null, add: UsageView): UsageView {
  if (!prev) return add;
  return {
    input_tokens: prev.input_tokens + add.input_tokens,
    output_tokens: prev.output_tokens + add.output_tokens,
    thinking_tokens: prev.thinking_tokens + add.thinking_tokens,
    cache_read_tokens: prev.cache_read_tokens + add.cache_read_tokens,
    cache_write_tokens: prev.cache_write_tokens + add.cache_write_tokens,
  };
}

/**
 * 接回一条正在跑的会话时，把**已经跑完**那几条工具的结果补进 `live` 画出来的卡片。
 *
 * 历史快照在轮末才刷新，切回来这一刻这一轮还没结束：`withLive` 用 `live` 画出的
 * 那几张卡里，有的已经跑完（`live` 里带结果），有的还悬着。悬着的若其实早就结束
 * 了（事件在界面不在这条会话上时发过了），按 `call_id` 用 `finished_tools` 补上，
 * 顺序不变。
 */
function restoreFinished(
  conv: { turns: Turn[]; agentTools: Record<string, ToolItem[]> },
  done: ToolUsageView[],
): { turns: Turn[]; agentTools: Record<string, ToolItem[]> } {
  if (done.length === 0) return conv;
  const byId = new Map(done.map((d) => [d.call_id, d]));
  const fill = <T extends Item>(it: T): T => {
    if (it.kind !== "tool" || it.result !== undefined) return it;
    const d = byId.get(it.callId);
    if (!d) return it;
    return { ...it, result: { ok: d.ok, content: d.result, elapsedMs: d.elapsed_ms } };
  };
  const turns = conv.turns.map((t) => {
    if (t.role !== "assistant") return t;
    const items = t.items.map(fill);
    return items.some((it, i) => it !== t.items[i]) ? { ...t, items } : t;
  });
  const agentTools: Record<string, ToolItem[]> = {};
  for (const [id, list] of Object.entries(conv.agentTools)) agentTools[id] = list.map(fill);
  return { turns, agentTools };
}

// ---------------------------------------------------------------------------
// store
// ---------------------------------------------------------------------------

/**
 * 让列表里一定有「当前这条会话」。
 *
 * carter 的会话文件是**惰性创建**的（`Recorder` 等到第一条消息才建文件），所以第一句
 * 刚发出去时它可能还没落盘、不在 `list_sessions` 的结果里。
 *
 * 只给**说过话**的会话补：一句没发的新对话切走就没了（盘上没有文件），提前列出来
 * 只会让它「出现了又消失」。补的这行标题显示「新对话」，等第一条消息写下去之后，
 * 下一次刷新自然会用磁盘上那份把它换掉 —— 那时通常也已经有自动标题了。
 */
export function withCurrent(
  list: SessionRow[],
  cur: { id: string | null; model: string; cwd: string },
): SessionRow[] {
  if (!cur.id || list.some((s) => s.id === cur.id)) return list;
  return [
    {
      id: cur.id,
      // 与顶部标题一致地显示成「新对话」（真名由第一轮的自动标题补上）。
      title: "新对话",
      model: cur.model,
      cwd: cur.cwd,
      created_at: Date.now(),
      forked_from: null,
      updated_at: Date.now(),
      bytes: 0,
      // 刚开的会话，目录刚被后端校验过。
      cwd_exists: true,
    },
    ...list,
  ];
}

/** 「跳到某一轮」的请求号。单调递增，只用来区分两次请求，不落盘。 */
let focusSeq = 0;
const nextFocusId = () => ++focusSeq;

const emptyConversation: Conv = {
  turns: [],
  streaming: false,
  usage: null,
  cost: 0,
  todos: [],
  pendingForm: null,
  notice: null,
  goal: null,
  changed: {},
  changesSince: 0,
  changesSkip: 0,
  times: {},
  context: null,
  compacting: false,
  retry: null,
  memorySuggestions: [],
  backgroundShells: [],
  backgroundAgents: [],
  agentTools: {},
};

/** 主对话那部分状态（`Conv` 的字段藏在 store 里，还原出来给 reducer 用）。 */
function convOf(s: Conv): Conv {
  return {
    turns: s.turns,
    streaming: s.streaming,
    usage: s.usage,
    cost: s.cost,
    todos: s.todos,
    pendingForm: s.pendingForm,
    notice: s.notice,
    goal: s.goal,
    changed: s.changed,
    changesSince: s.changesSince,
    changesSkip: s.changesSkip,
    times: s.times,
    context: s.context,
    compacting: s.compacting,
    retry: s.retry,
    memorySuggestions: s.memorySuggestions,
    backgroundShells: s.backgroundShells,
    backgroundAgents: s.backgroundAgents,
    agentTools: s.agentTools,
  };
}

/** 历史里的按轮清单 → 界面用的映射。 */
function changedRecord(list: TurnFiles[]): Record<number, string[]> {
  const out: Record<number, string[]> = {};
  for (const t of list) out[t.turn] = t.files;
  return out;
}

/** 历史里的按轮时刻 → 界面用的映射（见 `Conv.times`）。 */
function timesRecord(list: TurnTime[] | undefined): Record<number, TurnTime> {
  const out: Record<number, TurnTime> = {};
  for (const t of list ?? []) out[t.turn] = t;
  return out;
}

/** 团队页上次看的项目。重启后接着看同一个，不必先绕去开一条那个项目的对话。 */
const TEAM_CWD_KEY = "carter.team.project";

function readTeamCwd(): string {
  try {
    return localStorage.getItem(TEAM_CWD_KEY) ?? "";
  } catch {
    return "";
  }
}

function rememberTeamCwd(cwd: string): string {
  try {
    localStorage.setItem(TEAM_CWD_KEY, cwd);
  } catch {
    // 存不进去只是下次启动要重选一次项目。
  }
  return cwd;
}

export const useStore = create<Store>((set) => ({
  sessionId: null,
  model: "",
  modelRef: "",
  cwd: "",
  ...emptyConversation,
  side: null,
  // 报文面板：换会话时一起收起来（`emptyConversation` 里没有它们 —— 它们不是
  // 对话内容，是「界面上开着哪块面板」）。
  inspectorOpen: false,
  inspectorTurn: null,
  sessions: [],
  busy: {},
  appInfo: null,
  updateAvailable: null,
  settings: null,
  configNonce: 0,
  view: "chat",
  teamCwd: readTeamCwd(),
  assistant: null,
  feed: [],
  assistantTab: "chat",
  deskView: "feed",
  deskTicket: null,
  focusTurn: null,
  queued: [],
  sessionsNonce: 0,
  composerDraft: null,
  opening: false,
  composerContexts: [],

  // 应用信息里带着设置，一起落地 —— 分开拉会让主题在首帧闪一下。
  setAppInfo: (i) => set({ appInfo: i, settings: i.settings }),

  setSettings: (settings) => set({ settings }),

  setUpdateAvailable: (updateAvailable) => set({ updateAvailable }),

  bumpConfig: () => set((s) => ({ configNonce: s.configNonce + 1 })),

  setSessions: (sessions) => set((s) => ({ sessions, sessionsNonce: s.sessionsNonce + 1 })),

  setBusy: (id, busy) =>
    set((s) => {
      if (busy === id in s.busy) return s;
      const next = { ...s.busy };
      if (busy) next[id] = true;
      else delete next[id];
      return { busy: next };
    }),

  resetBusy: (ids) => set({ busy: Object.fromEntries(ids.map((id) => [id, true as const])) }),

  touchSession: (id) =>
    set((s) => {
      const list = withCurrent(
        s.sessions.map((r) => (r.id === id ? { ...r, updated_at: Date.now() } : r)),
        { id, model: s.modelRef, cwd: s.cwd },
      );
      // 列表按 `updated_at` 倒序排（后端的口径）：只改时间不重排的话，这条会话要等到
      // 下一次重拉列表才会浮上去 —— 而它此刻正是在用的那条，应该当场到顶。
      return { sessions: [...list].sort((a, b) => b.updated_at - a.updated_at) };
    }),

  beginSession: (c, opts) =>
    set((s) => ({
      // 团队页跟着「项目」对话走：助理对话（固定 id `assistant`）与家目录下的对话都
      // 不算项目，跟过去只会把团队页带到 `~`。
      ...(c.session_id !== "assistant" && c.cwd && c.cwd !== s.appInfo?.default_cwd
        ? { teamCwd: rememberTeamCwd(c.cwd) }
        : {}),
      sessionId: c.session_id,
      model: c.model,
      modelRef: c.model_ref ?? c.model,
      cwd: c.cwd,
      ...emptyConversation,
      opening: false,
      // 换/重建会话时排队清空：那些消息属于原来那条会话任务，
      // 留着它们会让界面显示一批永远不会开始跑的「排队中」。
      queued: [],
      // 输入框里的上下文卡片同样要清：它们指向**上一个**项目 / 团队目录里的任务，
      // 带到新对话里就是一句「接着做 t-abc」，而新会话根本不知道那是谁。
      //
      // `keepComposer` 是给「交给卡特」留的：卡片已经先落进输入框了（见
      // `startProjectChat`），会话后到，这时再清一次就把刚落地的卡片抹掉了。
      ...(opts?.keepComposer ? {} : { composerContexts: [] }),
      goal: c.goal,
      ...openedConversation(c),
      // 上面那份里已经带着累计用量与成本（`usage` / `cost`），切回来接着往上加。
      // 接上的是正在跑的会话：错过的 `turn_started` 补不回来，按后端说的来。
      streaming: c.running ?? false,
      // 同理：切走时错过的提问也补不回来。不摆出表单，那一轮就永远等着。
      pendingForm: c.pending_ask ?? null,
      // 待办不在历史里：它由 `todo_updated` 整表推过来，事件不回放。切走再接上时
      // 靠这里把底栏那条进度补回来，否则会话明明还在干活，列表却是空的。
      todos: c.todos ?? [],
      // 后台命令同理：接上的这条会话可能还有命令在跑（提醒条要立刻出现）。
      backgroundShells: c.background_shells ?? [],
      backgroundAgents: c.background_agents ?? [],
      changed: changedRecord(c.changes),
      changesSince: c.changes_since ?? 0,
      times: timesRecord(c.times),
      // 这里**不**补当前会话那一行：续接的会话本来就在列表里；新开的会话在发出第一句
      // 之前盘上没有文件，补进去的那行一切走就会消失 —— 等 `turn_started` 时再补
      //（见 `touchSession`）。
    })),

  // 换会话时侧边聊天一起收掉：它继承的是**上一条**主对话的上下文，
  // 留着它只会让人以为它还在跟着当前这条对话。
  //
  // 报文面板同样要收起来：它开着的时候选中的是**上一条**会话的报文，留着它，
  // 面板会拿那个 id 去新会话里查 —— 查不到，于是弹一句「该报文已不存在」，
  // 而用户只是开了个新对话。
  resetSession: () =>
    set({
      sessionId: null,
      ...emptyConversation,
      queued: [],
      composerContexts: [],
      side: null,
      inspectorOpen: false,
      inspectorTurn: null,
      opening: false,
    }),

  setOpening: (opening) => set({ opening }),
  // 用户消息在本地先落一条：事件流里没有「用户发言」事件，唯一的来源就是提交动作。
  addUserTurn: (text) => set((s) => ({ turns: [...s.turns, { role: "user", text }] })),

  setNotice: (notice) => set({ notice }),

  dropMemorySuggestion: (content) =>
    set((s) => ({
      memorySuggestions: s.memorySuggestions.filter((c) => c.content !== content),
    })),

  clearPendingForm: () => set({ pendingForm: null }),

  openInspector: (turn = null) => set({ inspectorOpen: true, inspectorTurn: turn }),
  closeInspector: () => set({ inspectorOpen: false }),
  setInspectorTurn: (turn) => set({ inspectorTurn: turn }),
  setView: (view) => set({ view }),
  setTeamCwd: (teamCwd) => set({ teamCwd: rememberTeamCwd(teamCwd) }),
  setAssistant: (assistant) => set({ assistant }),
  setFeed: (feed) => set({ feed }),
  appendFeed: (item) =>
    set((st) =>
      st.feed.some((x) => x.id === item.id) ? st : { feed: [...st.feed, item].slice(-2000) },
    ),
  prependFeed: (items) =>
    set((st) => {
      const seen = new Set(st.feed.map((x) => x.id));
      return { feed: [...items.filter((x) => !seen.has(x.id)), ...st.feed] };
    }),
  setAssistantTab: (assistantTab) => set({ assistantTab }),
  setDeskView: (deskView) => set({ deskView }),
  setDeskTicket: (deskTicket) => set({ deskTicket }),
  // 每次请求换一个新 id —— 见 `focusTurn` 的说明。
  requestTurnFocus: (sessionId, turn) => set({ focusTurn: { sessionId, turn, id: nextFocusId() } }),
  clearTurnFocus: () => set({ focusTurn: null }),
  setComposerDraft: (composerDraft) => set({ composerDraft }),
  setComposerContexts: (contexts) => set({ composerContexts: contexts }),
  toggleComposerContext: (card) =>
    set((s) => {
      const key = contextKey(card);
      const hit = s.composerContexts.findIndex((c) => contextKey(c) === key);
      // 撤掉时保持其余卡片的先后：那个顺序是用户表达的意思。
      return {
        composerContexts:
          hit >= 0 ? s.composerContexts.filter((_, i) => i !== hit) : [...s.composerContexts, card],
      };
    }),

  applyEvent: (e) =>
    set((s) => {
      // `ready` 带着「会话是谁」，由这里接住；其余交给共用的 reducer。
      if (e.type === "ready") {
        return { model: e.model, modelRef: e.model_ref ?? e.model, cwd: e.cwd };
      }
      // 换模型只动顶层那个「当前模型」标签，不碰对话内容。
      if (e.type === "model_changed") {
        return { model: e.model, modelRef: e.model_ref ?? e.model };
      }
      if (e.type === "turn_started" && (e.prompt_id != null || e.prompt != null)) {
        const q = e.prompt_id != null ? s.queued.find((x) => x.id === e.prompt_id) : undefined;
        const queued =
          e.prompt_id != null ? s.queued.filter((x) => x.id !== e.prompt_id) : s.queued;
        // 轮到这条消息了：先把用户气泡插进去，再按 reducer 开助手轮。
        // 顺序很重要 —— 反过来的话回答会压在用户那句话上面。
        //
        // 文本优先取排队表里的那份（它与用户点发送时看到的一模一样），
        // 表里没有就退回后端带回来的原文：界面重连过、或「撤回」晚了一拍时，
        // 靠它仍然能画出用户那句话。
        const text = q?.text ?? e.prompt ?? null;
        // 用户气泡也带上轮次号（提问下面的「编辑」要靠它指名改哪一轮），以及
        // **用户打的原文**（编辑框回填要用它，不是展开后的正文）。
        //
        // 但**重跑/编辑**那一轮的气泡已经在界面上了（`turn_retracted` 交代过），
        // 这时不能再插一条 —— 判据是「最后一条已经是同一轮的用户轮」。
        const last = s.turns[s.turns.length - 1];
        const reuse = last?.role === "user" && last.turn === e.turn;
        const conv =
          text != null && !reuse
            ? {
                ...convOf(s),
                turns: [
                  ...s.turns,
                  {
                    role: "user" as const,
                    text,
                    raw: e.prompt ?? undefined,
                    turn: e.turn,
                  },
                ],
              }
            : convOf(s);
        return { ...reduceConv(conv, e, s.sessionId ?? undefined), queued };
      }
      if (e.type === "prompt_injected") {
        return {
          ...reduceConv(convOf(s), e, s.sessionId ?? undefined),
          queued: s.queued.filter((x) => x.id !== e.prompt_id),
        };
      }
      // `turn_usage` 只带实际请求名（carter 的 `emit_usage` 手上只有它），
      // **不覆盖** `modelRef`：那会让「渠道/显示名」在每轮结束时退回成裸名字。
      if (e.type === "turn_usage") {
        return { ...reduceConv(convOf(s), e, s.sessionId ?? undefined), model: e.model };
      }
      return reduceConv(convOf(s), e, s.sessionId ?? undefined);
    }),

  enqueuePrompt: (p) =>
    set((s) => (s.queued.some((x) => x.id === p.id) ? {} : { queued: [...s.queued, p] })),

  removeQueuedPrompt: (id) =>
    set((s) =>
      s.queued.some((x) => x.id === id) ? { queued: s.queued.filter((x) => x.id !== id) } : {},
    ),

  restoreQueued: (list) => set({ queued: list }),

  clearStreaming: () => set({ streaming: false }),

  // --- 侧边聊天 -------------------------------------------------------------

  beginSide: (c) =>
    set({
      side: {
        sessionId: c.session_id,
        model: c.model,
        modelRef: c.model_ref ?? c.model,
        cwd: c.cwd,
        ...emptyConversation,
        inheritedTurns: historyToTurns(c.inherited),
      },
    }),

  closeSide: () => set({ side: null }),

  addSideUserTurn: (text) =>
    set((s) =>
      s.side ? { side: { ...s.side, turns: [...s.side.turns, { role: "user", text }] } } : {},
    ),

  applySideEvent: (e) =>
    set((s) => {
      if (!s.side) return {};
      if (e.type === "ready") {
        return {
          side: {
            ...s.side,
            model: e.model,
            modelRef: e.model_ref ?? e.model,
            cwd: e.cwd,
          },
        };
      }
      if (e.type === "model_changed") {
        return {
          side: {
            ...s.side,
            model: e.model,
            modelRef: e.model_ref ?? e.model,
          },
        };
      }
      const next: SideConv = {
        ...s.side,
        ...reduceConv(s.side, e, s.side.sessionId),
      };
      if (e.type === "turn_usage") next.model = e.model;
      return { side: next };
    }),

  setSideNotice: (notice) => set((s) => (s.side ? { side: { ...s.side, notice } } : {})),
}));
