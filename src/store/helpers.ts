// 会话状态的纯函数：把事件折进一轮、把历史摊成轮、把工具结果补进卡片。
//
// 它们不碰 zustand，只吃数据、吐数据 —— 单独放一处，`store.ts` 剩下的是
// 「哪些状态、怎么存」。类型从 `../store` 只做 `import type`，不产生运行时环。

import type {
  AgentRun,
  BlockView,
  MessageView,
  SessionEvent,
  TurnFiles,
  TurnPrompt,
  TurnTime,
  UsageView,
} from "../lib/api";
import { tr } from "../lib/i18nContext";
import type { Conv, Item, ToolItem, Turn, TurnChanges } from "../store";

/** 单条工具输出在界面上最多保留的字符数 —— 一条刷屏的构建日志不该把对话卡死。 */
export const LIVE_OUTPUT_MAX = 16 * 1024;

export function withAssistant(turns: Turn[], fn: (items: Item[]) => Item[]): Turn[] {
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
export function lastAssistantIndexOfTurn(turns: Turn[], turn: number): number {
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
export function appendText(items: Item[], text: string): Item[] {
  const last = items[items.length - 1];
  if (last && last.kind === "text" && !last.closed) {
    return [...items.slice(0, -1), { ...last, text: last.text + text }];
  }
  return [...items, { kind: "text", text, closed: false }];
}

/** 思考增量：与 text 分开攒，互不吞并。 */
export function appendThinking(items: Item[], text: string): Item[] {
  const last = items[items.length - 1];
  if (last && last.kind === "thinking") {
    return [...items.slice(0, -1), { ...last, text: last.text + text }];
  }
  return [...items, { kind: "thinking", text }];
}

/** 收束末尾的 text item，让后续增量另起一条。 */
export function closeText(items: Item[]): Item[] {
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
export function retractPartial(turns: Turn[]): Turn[] {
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
export function fillToolResult(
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
export function updateAgents(turns: Turn[], callId: string, agents: AgentRun[]): Turn[] {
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
export function appendAgentTool(
  map: Record<string, ToolItem[]>,
  agentId: string,
  item: ToolItem,
): Record<string, ToolItem[]> {
  return { ...map, [agentId]: [...(map[agentId] ?? []), item] };
}

/** 按 `call_id` 改子 agent 那一格里的某一条。找不到就原样返回（不换对象）。 */
export function mapAgentTool(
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
      // 轮末一次性到达。两个清单都是空的时后端就不发了，这里只负责合并。
      return {
        changed: {
          ...c.changed,
          [e.turn]: { files: e.files, tool_files: e.tool_files ?? [] },
        },
      };
    case "changes_cleared": {
      // 起点之前的记录后端已经丢了，这里一起丢，免得两边对不上。
      const changed: Record<number, TurnChanges> = {};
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
      const changed: Record<number, TurnChanges> = {};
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
      const what = e.auto
        ? tr("上下文接近上限，已自动压缩", "Context near limit; auto-compacted")
        : tr("上下文已压缩", "Context compacted");
      return {
        turns: historyToTurns(e.history, e.prompts),
        changed: changedRecord(e.changes),
        changesSince: e.changes_since,
        changesSkip: 0,
        times: timesRecord(e.times),
        compacting: false,
        notice: tr(
          `${what}（${e.tier} 摘要）：历史约 ${e.before.toLocaleString()} → ${e.after.toLocaleString()} tokens`,
          `${what} (${e.tier} summary): history about ${e.before.toLocaleString()} → ${e.after.toLocaleString()} tokens`,
        ),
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
export function parseArgs(raw: string): unknown {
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

export function blockToItem(b: BlockView): Item | null {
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

export function blockText(blocks: BlockView[]): string {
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
export const AUTO_CONTINUE_PREFIX = "（自动继续）";

/**
 * 上下文压缩后，carter 换进历史的那条摘要消息的开头（`【历史摘要·L3】`）。
 *
 * 与 carter 的 `agent/context.rs::compact` 逐字对应。认出来是为了在它前面挂一句
 * 说明 —— 否则它看上去就像模型某一轮莫名其妙地自己写了一大段总结。
 */
export const SUMMARY_PREFIX = "【历史摘要·";

/** 插话正文的第一行。与后端 `steer::STEER_HEAD` 逐字对应。 */
export const STEER_HEAD = "【插话】用户在这一轮进行中补充的话（不是工具输出）：";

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
  const turns: Turn[] = [];
  // 工具调用的落点：`call_id → (轮下标, item 下标)`。
  //
  // 一次扫完再回填，不再每条结果都 `turns.slice()` 一遍 —— 那是一千条结果 ×
  // 一千个元素的拷贝，打开一条长会话时它和 markdown 解析各占一半时间。
  const calls = new Map<string, [number, number]>();
  const results: { id: string; ok: boolean; content: string }[] = [];
  // 上一条用户消息是「自动继续」的注入 → 接下来的助手轮是目标模式推起来的。
  let pendingAuto = false;
  for (const msg of history) {
    if (msg.role === "user") {
      for (const b of msg.blocks) {
        if (b.kind === "tool_result") {
          // 历史里没有耗时（事件不回放），给 0 —— 卡片会跳过 0 的展示。
          results.push({ id: b.tool_use_id, ok: !b.is_error, content: b.text });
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
        text: tr(
          "较早的对话已压缩成下面这段摘要，模型从这里看起",
          "Earlier turns were compacted into the summary below; the model reads from here",
        ),
      });
    }
    if (items.length) {
      // `turn` 由后端算好（见 `view.rs`）—— 界面上「这条回答对应哪次请求」全靠它，
      // 少了它历史里的每条回答都没有「查看报文」入口。
      const at = turns.length;
      turns.push({ role: "assistant", items, turn: msg.turn, auto: pendingAuto || undefined });
      pendingAuto = false;
      items.forEach((it, j) => {
        if (it.kind === "tool") calls.set(it.callId, [at, j]);
      });
    }
  }
  // 回填工具结果。同一个 `call_id` 出现多次时**最后一条**算数（交错写入留下的旧
  // 副本通常在真结果前面），与原先逐条覆盖的行为一致。
  for (const r of results) {
    const at = calls.get(r.id);
    if (!at) continue;
    const t = turns[at[0]];
    if (t.role !== "assistant") continue;
    const tool = t.items[at[1]] as Extract<Item, { kind: "tool" }>;
    t.items[at[1]] = { ...tool, result: { ok: r.ok, content: r.content, elapsedMs: 0 } };
  }
  return turns;
}
export function addUsage(prev: UsageView | null, add: UsageView): UsageView {
  if (!prev) return add;
  return {
    input_tokens: prev.input_tokens + add.input_tokens,
    output_tokens: prev.output_tokens + add.output_tokens,
    thinking_tokens: prev.thinking_tokens + add.thinking_tokens,
    cache_read_tokens: prev.cache_read_tokens + add.cache_read_tokens,
    cache_write_tokens: prev.cache_write_tokens + add.cache_write_tokens,
  };
}
export function changedRecord(list: TurnFiles[]): Record<number, TurnChanges> {
  const out: Record<number, TurnChanges> = {};
  for (const t of list) {
    out[t.turn] = { files: t.files, tool_files: t.tool_files ?? [] };
  }
  return out;
}
export function timesRecord(list: TurnTime[] | undefined): Record<number, TurnTime> {
  const out: Record<number, TurnTime> = {};
  for (const t of list ?? []) out[t.turn] = t;
  return out;
}
