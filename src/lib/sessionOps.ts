// 会话的增删改开 —— 从 App.tsx 里抽出来，因为现在侧栏与「会话」设置页都要用，
// 而这两处各自实现一遍必然会走样（比如一处换了会话却忘了刷列表）。
//
// 直接操作 zustand store 而不是做成 hook：这些是「事件处理函数」而不是渲染逻辑，
// 不需要订阅。`useStore.getState()` 在任何地方都拿得到同一份状态。

import { type DeskView, useStore, withCurrent } from "../store";
import type { GoalCommand } from "./api";
import * as api from "./api";
import { landFlight } from "./flight";
import { tr } from "./i18nContext";
import { toastError, toastOk } from "./toast";

/**
 * 重拉会话列表。侧栏与设置页共用同一份。
 *
 * 拉的是**全部目录**的会话：侧栏按工作目录分组折叠，只展开当前那组 —— 换到别的
 * 项目后不用重拉就能看到那边，没在用的目录折起来也不占地方。
 *
 * 拉回来之后补一次 `withCurrent`，但只在当前会话**说过话**时：第一句刚发出去那一刻
 * 盘上可能还没有文件（carter 的 Recorder 惰性建文件）。一句没发的新对话不补 ——
 * 切走它就没了，列出来只会「出现了又消失」。
 *
 * 写进 store 会连带把 `sessionsNonce` +1 —— 「会话」设置页据此重拉它那份全量列表。
 */
export async function refreshSessions(): Promise<void> {
  try {
    const s = useStore.getState();
    const [list, busy] = await Promise.all([
      api.listSessions(true),
      // 顺手对一次账：错过的 `turn_started` / `idle`（界面刚启动、会话被关掉）在这里补齐。
      api.busySessions().catch(() => null),
    ]);
    if (busy) s.resetBusy(busy);
    // 补出来那一行要按**引用**写：会话列表里显示的模型一律是 `渠道/显示名`，
    // 用实际请求名（`claude-opus-5-5`）会与列表里其它行长得不一样。
    //
    // 当前会话已经在列表里时同样要把它那一行的模型对齐到 `modelRef`：切换模型是
    // 先 `model_changed` 立即改界面、后端再把新模型写进会话文件——重拉与写盘谁先
    // 谁后不确定，只信盘上那份的话有一半机会拿到旧模型。当前会话的 `modelRef`
    // 就是权威值。
    const withModel =
      s.sessionId !== null && s.modelRef
        ? list.map((r) => (r.id === s.sessionId ? { ...r, model: s.modelRef } : r))
        : list;
    s.setSessions(
      s.turns.length > 0
        ? withCurrent(withModel, { id: s.sessionId, model: s.modelRef, cwd: s.cwd })
        : withModel,
    );
  } catch (e) {
    toastError(e);
  }
}

/**
 * 重拉常驻助理的状态。面板与侧栏角标共用这一份。
 *
 * 短时间里会被连着叫好几次（一次轮询就改好几处）：同一时刻只发一个请求，期间
 * 再来的合并成「跑完再拉一次」，免得旧的响应后到、把新的盖掉。
 */
let assistantInflight: Promise<void> | null = null;
let assistantAgain = false;

export function refreshAssistant(): Promise<void> {
  if (assistantInflight) {
    assistantAgain = true;
    return assistantInflight;
  }
  assistantInflight = (async () => {
    try {
      do {
        assistantAgain = false;
        useStore.getState().setAssistant(await api.getAssistant());
      } while (assistantAgain);
    } catch {
      /* 拉不到就保持上一份；下一条事件还会再拉 */
    } finally {
      assistantInflight = null;
    }
  })();
  return assistantInflight;
}

/**
 * 「立即检查观察源」：把开着的来源挨个跑一次，跑完用一句话说清结果。
 *
 * 与设置页每行那个「立即检查」是同一个后端命令（`pollAssistantSource`）。放在
 * 这里是因为它还要挂在助理对话的顶栏上 —— 等消息是高频动作，不该每次都先钻进
 * 设置里点。
 *
 * 串行跑：一条命令可能要拉网络（GitHub、钉钉、CI），一起起只会让所有来源都变慢，
 * 出了错也看不出是哪条拖的。正在被定时检查占住的来源直接跳过 —— 那不是失败，
 * 再报一次错只会让人以为哪里坏了。
 */
export async function checkAssistantSources(): Promise<void> {
  const sources = (useStore.getState().assistant?.sources ?? []).filter((s) => s.enabled);
  if (sources.length === 0) {
    toastOk(tr("还没有开着的观察源", "No enabled sources yet"));
    return;
  }
  let fresh = 0;
  let skipped = 0;
  let failed = 0;
  for (const s of sources) {
    // 上一轮还没跑完（定时检查，或者刚点过一次）：不排队、也不报错。
    if (useStore.getState().assistant?.busy.includes(s.id)) {
      skipped += 1;
      continue;
    }
    try {
      fresh += await api.pollAssistantSource(s.id);
    } catch {
      failed += 1;
    }
  }
  await refreshAssistant();
  const done = sources.length - skipped;
  if (done === 0) {
    toastOk(tr(`${skipped} 个观察源正在检查中`, `${skipped} sources are already being checked`));
    return;
  }
  const parts = [
    tr(`检查了 ${done} 个观察源`, `Checked ${done} sources`),
    fresh > 0 ? tr(`${fresh} 条新事件`, `${fresh} new events`) : tr("没有新事件", "no new events"),
  ];
  if (skipped > 0) parts.push(tr(`${skipped} 个正在检查，跳过`, `${skipped} already running`));
  if (failed > 0) parts.push(tr(`${failed} 个没查成`, `${failed} failed`));
  const message = parts.join(tr("，", ", "));
  if (failed > 0) toastError(message);
  else toastOk(message);
}

/**
 * 换会话 = 关掉当前 + 新建/打开。
 *
 * 会话任务的存活跟着句柄走：不先关掉旧的，它会继续占着后台任务，
 * 而且旧的 `Recorder` 还攥着文件。
 *
 * `draft` 给了就**先**切过去、把话摆进输入框，再等会话开出来。团队页那张飞入的
 * 卡片落点就是输入框：等后端把会话建好（debug 下关旧会话与开新会话加起来大半秒）
 * 再摆，卡片就悬在半空不动，看起来就是「点下去卡一下」。
 */
async function replaceSession(
  args: {
    resume: boolean;
    resumeId?: string | null;
    cwd?: string | null;
  },
  opts?: { draft?: string },
) {
  const store = useStore.getState();
  const prev = store.sessionId;
  store.resetSession();
  const draft = opts?.draft;
  // 换会话这一段界面是空的（旧的历史已经清掉、新的还没到）：骨架屏靠这个标记出来
  // （见 `components/chat/list.tsx::LoadingThread`）。原先是只有带草稿时才置位。
  store.setOpening(true);
  if (draft !== undefined) store.setComposerDraft(draft);
  const early = draft !== undefined;
  // 关旧会话与新开并行：两条是不同 id、不同文件，互不影响。串着等，落在输入框上
  // 的卡片后面就会空等一次「关」—— debug 构建里那是三四百毫秒。
  const closing = closeUnlessChat(prev);
  try {
    const created = await api.createSession(args);
    // 按 id 打开时，后端找不到该 id 不会报错，而是**静默新建** —— 返回值会是
    // 另一个 id。据此提示，免得「点了个旧会话却得到一个空白会话」被当成成功。
    if (args.resumeId && created.session_id !== args.resumeId) {
      useStore
        .getState()
        .setNotice(
          tr("该会话已不存在，已新建会话", "That chat no longer exists; started a new one"),
        );
    }
    // 卡片已经摆进去了，新会话到的时候别再清一遍 —— 那会把刚落地的卡片抹掉。
    useStore.getState().beginSession(created, { keepComposer: early });
    // 侧栏列表不用等：它要把全部会话文件读一遍，而调用方（交给卡特的飞入卡片、分叉
    // 的草稿）都在等这里返回才往下走 —— 等着它，卡片就悬在半空停一下。
    void refreshSessions();
  } catch (e) {
    toastError(e);
    // 没开成：话不留到下一条会话里，飞着的卡片立刻收掉。
    // 骨架也要收 —— 否则它会一直摆在那儿，看起来像永远开不完。
    useStore.getState().setOpening(false);
    if (early) {
      const s = useStore.getState();
      s.setComposerContexts([]);
      landFlight(null);
    }
  } finally {
    // 换走这件事要在返回前做完：调用方拿到返回值就当旧会话已经收了。
    await closing;
  }
}

/**
 * 打开常驻的助理对话，切到对话视图。
 *
 * 它是一条固定 id 的真实会话，所以直接复用主对话视图：已经是当前这条时只切回去，
 * 不重开（重开会把正在流式输出的那一轮丢掉）。其余与 `replaceSession` 一样先关掉
 * 当前会话再开。
 */
export async function openAssistantChat(draft?: string): Promise<void> {
  const store = useStore.getState();
  store.setView("chat");
  if (store.sessionId === ASSISTANT_CHAT_ID) {
    // 已经在助理对话里：把话摆进去就够了。会话是活的，输入框会自己取走。
    if (draft !== undefined) store.setComposerDraft(draft);
    return;
  }
  const prev = store.sessionId;
  cwdBeforeChat = store.cwd;
  store.resetSession();
  // 草稿先摆进去，会话后到 —— 与「交给卡特」同一条路径：飞进来的卡片要立刻有落点，
  // 不能悬在半空等后端把会话开出来。骨架屏也靠这个标记（见 `list.tsx::LoadingThread`）。
  store.setOpening(true);
  if (draft !== undefined) store.setComposerDraft(draft);
  await closeUnlessChat(prev);
  try {
    const created = await api.openAssistantChat();
    useStore.getState().beginSession(created, { keepComposer: draft !== undefined });
    await refreshSessions();
  } catch (e) {
    toastError(e);
    const s = useStore.getState();
    s.setOpening(false);
    if (draft !== undefined) landFlight(null);
  }
}

/**
 * 打开卡特助理页，并翻到「秘书在工作」那一栏。`ticket` 给了就连那张工单的来龙去脉一起展开。
 *
 * 工作台不是另一个菜单页面 —— 它是助理页的另一面。老板从对话里的卡片点过来，
 * 看完再翻回去，位置和预期都在原地。
 */
export async function openAssistantDesk(ticket?: string | null): Promise<void> {
  await openDesk("feed", ticket);
}

/** 打开工单列表（「看 X 在做什么」→「工单」）。给了 `ticket` 就把那张的详情一起展开。 */
export async function openTicketBoard(ticket?: string | null): Promise<void> {
  await openDesk("tickets", ticket);
}

/** 打开接单判定（「看 X 在做什么」→「判定」）。 */
export async function openDecisionList(): Promise<void> {
  await openDesk("decisions");
}

async function openDesk(view: DeskView, ticket?: string | null): Promise<void> {
  const store = useStore.getState();
  store.setAssistantTab("desk");
  store.setDeskView(view);
  if (ticket !== undefined) store.setDeskTicket(ticket);
  await openAssistantChat();
}

/**
 * 翻回「和秘书说话」那一栏，没有这条对话就开出来。
 *
 * 所有「去跟秘书说」的入口都走它 —— 只调 `openAssistantChat` 的话，刚才翻到
 * 工作台的人会被留在工作台上，点了「和秘书说话」却还在看瀑布。
 */
export async function openSecretaryChat(): Promise<void> {
  useStore.getState().setAssistantTab("chat");
  await openAssistantChat();
}

/**
 * 带着一段话进助理对话：切到「和秘书说话」那一栏，把话摆进输入框。
 *
 * 观察源模板走这里 —— 模板是一段写给卡特的话（让它先跑命令、把真实输出摆出来），
 * 不是一条可以直接存下的命令。飞入动画由调用方负责。
 */
export async function openSecretaryChatWithDraft(draft: string): Promise<void> {
  useStore.getState().setAssistantTab("chat");
  await openAssistantChat(draft);
}

/** 助理对话的固定会话 id，与后端 `assistant::CHAT_SESSION_ID` 一致。 */
export const ASSISTANT_CHAT_ID = "assistant";

/** 进助理对话之前所在的目录。助理对话住在家目录，从它「新对话」不该被带过去。 */
let cwdBeforeChat = "";

/**
 * 换走旧会话。助理对话不动：它要一直在后台，汇报才有地方送。
 *
 * 别的会话交给后端 `detach`：空闲就关，正在跑一轮就让它跑完再关 —— 切过去看一眼
 * 别的对话，不该把这边正在跑的命令杀掉。会话可能已经自己结束了，失败不算错。
 */
async function closeUnlessChat(id: string | null): Promise<void> {
  if (!id || id === ASSISTANT_CHAT_ID) return;
  try {
    await api.detachSession(id);
  } catch {
    /* 已经自己结束了 */
  }
}

/**
 * 切到一条会话里**某一轮**的位置（助理卡片上的「跳转」用）。
 *
 * 换会话走 [`openSession`]；落位交给对话视图：`focusTurn` 存成「还没跳」，
 * `MessageList` 把这一轮画出来之后滚过去、闪一下，然后把请求消掉（见
 * `ChatView` 的 `TouchFocus`）—— 不留在 store 里，免得之后每次重渲染都再跳一次。
 *
 * `turn` 可以不给：那条会话还没有这一轮的记录时（汇报在往期存档里、工单刚派出去
 * 还没跑），就只是打开它。给一个不存在的轮次号等于什么都不做，人会觉得按钮坏了。
 */
export function jumpToTurn(sessionId: string, turn?: number): void {
  if (turn !== undefined) useStore.getState().requestTurnFocus(sessionId, turn);
  openSession(sessionId);
}

/**
 * 新建会话并切到对话视图。
 *
 * 沿用**当前会话的工作目录**：在某个项目里聊着、点「新对话」，本意是在同一个项目里
 * 另起一条，而不是被扔回家目录。还没有当前会话（启动失败、刚删掉当前这条）时传空，
 * 后端退回默认目录。
 */
export function newSession(): void {
  const store = useStore.getState();
  store.setView("chat");
  const cwd = store.sessionId === ASSISTANT_CHAT_ID ? cwdBeforeChat : store.cwd;
  void replaceSession({ resume: false, cwd: cwd || null });
}

/**
 * 打开一条历史会话。
 *
 * 点的就是**当前这条**时只切回对话视图，不重开：在设置页里点高亮那一行，
 * 本意是「回去接着聊」，而 `replaceSession` 会把它关掉再从盘上重读 ——
 * 正在流式输出的那一轮、排队中的消息就都没了。
 */
export function openSession(id: string): void {
  const store = useStore.getState();
  store.setView("chat");
  if (id === store.sessionId) return;
  // 从「会话」页点到助理对话：走它自己的入口接上，不关掉重开。
  if (id === ASSISTANT_CHAT_ID) {
    void openAssistantChat();
    return;
  }
  void replaceSession({ resume: false, resumeId: id });
}

/**
 * 在独立窗口里打开一条会话。当前窗口不动 —— 这是「另开一个看」，不是「换过去」。
 */
export async function openInWindow(id: string, title?: string | null): Promise<void> {
  try {
    await api.openSessionWindow(id, title ?? null);
  } catch (e) {
    toastError(e);
  }
}

export async function rename(id: string, title: string): Promise<void> {
  try {
    await api.renameSession(id, title);
    await refreshSessions();
  } catch (e) {
    toastError(e);
  }
}

/**
 * 从第 `keepBefore` 轮之前分叉出一条新会话并打开它。
 *
 * carter 的 `fork` 会写出一个**自包含**的新文件（种子历史 + `forked_from` 血缘），
 * 所以这里只要把新 id 打开即可，不用管历史怎么搬。
 *
 * 两处入口，落点不同：
 * - 回答上的「分叉」传 `turn + 1`：带着这条回答接着往别的方向聊；
 * - 提问上的「分叉」传 `turn` 并带上 `draft`（那句话的原文）：新会话停在这句之前，
 *   原话摆进输入框 —— 改一改再发，或者原样再问一遍。
 *
 * 不传 `keepBefore` 就是整条复制。
 */
export async function fork(id: string, keepBefore?: number, draft?: string): Promise<void> {
  try {
    const newId = await api.forkSession(id, keepBefore);
    await refreshSessions();
    useStore.getState().setView("chat");
    await replaceSession({ resume: false, resumeId: newId });
    if (draft !== undefined) useStore.getState().setComposerDraft(draft);
    toastOk(
      keepBefore === undefined
        ? tr("已 fork 出一条新会话", "Forked into a new chat")
        : draft !== undefined
          ? tr(
              "已分叉出一条新会话，原话已放进输入框",
              "Forked into a new chat; the original text is in the composer",
            )
          : tr(
              `已从第 ${keepBefore} 轮分叉出一条新会话`,
              `Forked into a new chat from turn ${keepBefore}`,
            ),
    );
  } catch (e) {
    toastError(e);
  }
}

/**
 * 删除一条会话。不可恢复 —— 调用方必须先确认。
 *
 * 删掉的正好是当前打开的会话时，界面里也得关掉它，否则界面还停在一条已经不存在的
 * 对话上，继续发消息会重建出一个同名新会话，看起来像「删了没生效」。
 */
export async function remove(id: string): Promise<void> {
  const store = useStore.getState();
  try {
    await api.deleteSession(id);
    if (id === store.sessionId) {
      try {
        await api.closeSession(id);
      } catch {
        /* 会话可能已经自己结束了 */
      }
      useStore.getState().resetSession();
      useStore
        .getState()
        .setNotice(
          tr(
            "当前会话已删除，请点「新对话」继续。",
            "This chat was deleted; start a new chat to continue.",
          ),
        );
    }
    await refreshSessions();
  } catch (e) {
    toastError(e);
  }
}

/**
 * 删除某个目录（项目）下的全部会话。不可恢复 —— 调用方必须先确认。
 *
 * 当前打开的会话在这个目录里时，与删单条一样把界面上的它也关掉。
 */
export async function removeProject(cwd: string): Promise<void> {
  const store = useStore.getState();
  try {
    const n = await api.deleteProject(cwd);
    if (store.cwd === cwd && store.sessionId) {
      // 后端已经关掉了它，这里只收拾界面。
      useStore.getState().resetSession();
      useStore
        .getState()
        .setNotice(
          tr(
            "当前会话所在的项目已删除，请点「新对话」继续。",
            "This chat's project was deleted; start a new chat to continue.",
          ),
        );
    }
    await refreshSessions();
    toastOk(tr(`已删除 ${n} 条会话`, `Deleted ${n} chats`));
  } catch (e) {
    toastError(e);
    // 删到一半失败时列表已经变了，照样刷新。
    await refreshSessions();
  }
}

/** 导出到下载目录，成功后把路径告诉用户 —— 否则他得自己去猜文件在哪。 */
export async function export_(id: string, format: "markdown" | "json" | "html"): Promise<void> {
  try {
    const path = await api.exportSession(id, format);
    toastOk(tr(`已导出到 ${path}`, `Exported to ${path}`));
  } catch (e) {
    toastError(e);
  }
}

/**
 * 在指定目录里新开一个会话。
 *
 * 换工作目录必然是**新会话**，不是就地切换：carter 的会话按 `projects/<cwd 的键>/`
 * 分文件存，换目录在磁盘上就是另一条对话。把这件事说清楚，别让用户以为只是换了个标签。
 */
export async function startInDirectory(cwd: string): Promise<void> {
  const store = useStore.getState();
  const prev = store.sessionId;
  try {
    const created = await api.createSession({ cwd, resume: false });
    // 新会话建好之后再关旧的：万一新建失败，用户手上还留着原来那条对话。
    await closeUnlessChat(prev);
    store.beginSession(created);
    await refreshSessions();
    toastOk(tr(`已在 ${cwd} 新开会话`, `New chat opened in ${cwd}`));
  } catch (e) {
    toastError(e);
  }
}

/**
 * 在某个项目里开一条新对话，把 `draft` 放进输入框（而不是直接发出：从看板上点出来的话，
 * 用户多半还想补两句）。
 *
 * 团队页的「交给卡特」都走这里。一件新活要有自己干净的上下文 —— 接到最近那条上，
 * 模型会被不相干的历史带偏，标题也对不上，这件事之后还很难在侧栏里找回来。
 * 当前已经停在这个项目的空对话上就直接用，不多开一条。
 */
export async function startProjectChat(cwd: string, draft: string): Promise<void> {
  const store = useStore.getState();
  store.setView("chat");
  const idle = !store.streaming && store.queued.length === 0 && store.turns.length === 0;
  if (store.sessionId && store.sessionId !== ASSISTANT_CHAT_ID && store.cwd === cwd && idle) {
    store.setComposerDraft(draft);
    return;
  }
  // 草稿交给 `replaceSession` 先摆进去：卡片落在输入框上不该等后端。
  await replaceSession({ resume: false, cwd }, { draft });
}

/**
 * 回到某个项目的对话：接上那个项目**最近的一条**会话，没有就新开一条。
 *
 * 团队页「去对话」走这里 —— 本意是「回去接着聊」，而不是回到刚才那条
 * （可能是助理、可能是别的项目的）对话。
 */
export async function openProjectChat(cwd: string): Promise<void> {
  const store = useStore.getState();
  store.setView("chat");
  if (store.sessionId !== ASSISTANT_CHAT_ID && store.cwd === cwd && store.sessionId) return;
  const latest = store.sessions
    .filter((s) => s.cwd === cwd && s.id !== ASSISTANT_CHAT_ID)
    .sort((a, b) => b.updated_at - a.updated_at)[0];
  if (latest) await replaceSession({ resume: false, resumeId: latest.id });
  else await startInDirectory(cwd);
}

// ---------------------------------------------------------------------------
// 长任务目标（/goal）
// ---------------------------------------------------------------------------

/**
 * 投递一个 `/goal` 动作。
 *
 * **不走 `send`**：目标不是发给模型的内容，它由会话任务自己处理（改状态、落盘、
 * 再决定要不要自动继续）。走 `send` 的话它会变成一条用户消息进历史。
 */
export function goal(sessionId: string, action: GoalCommand): void {
  api.sendCommand(sessionId, { type: "goal", action }).catch((e) => {
    // 会话已经结束这类失败要说出来 —— 静默失败会让用户以为目标设上了。
    toastError(e);
  });
}

// ---------------------------------------------------------------------------
// 侧边聊天（/btw）
// ---------------------------------------------------------------------------

/**
 * 开一个侧边聊天，可选地立刻问第一句。
 *
 * 后端起的是一条**不落盘**的会话（继承当前对话的历史作为参考，关掉即丢），
 * 事件按 `session_id` 分到 `side` 上（见 `lib/events.ts`）。
 *
 * 已经开着的话就把话发给它 —— 抽屉只有一个，重开一个会把手上那条对话丢掉。
 */
export async function openSideChat(text?: string): Promise<void> {
  const store = useStore.getState();
  const parent = store.sessionId;
  if (!parent) {
    toastError(
      tr(
        "会话还没就绪 —— 点「新对话」开一条再试",
        "Chat not ready — start a new chat and try again",
      ),
    );
    return;
  }
  const ask = text?.trim();
  const existing = store.side;
  if (existing) {
    if (ask) {
      useStore.getState().addSideUserTurn(ask);
      await send(existing.sessionId, ask);
    }
    return;
  }
  try {
    const side = await api.createSideSession(parent);
    // 先落地再发消息：事件按 session_id 路由，`side` 还是 null 的话，
    // 这一轮的增量会被当成「别人的会话」丢掉。
    useStore.getState().beginSide(side);
    if (ask) {
      useStore.getState().addSideUserTurn(ask);
      await send(side.session_id, ask);
    }
  } catch (e) {
    toastError(e);
  }
}

/** 关掉侧边聊天。后端那条会话不落盘，关掉之后连痕迹都不该留。 */
export async function closeSideChat(): Promise<void> {
  const side = useStore.getState().side;
  useStore.getState().closeSide();
  if (!side) return;
  try {
    await api.closeSession(side.sessionId);
  } catch {
    /* 已经自己结束了 */
  }
}

/**
 * 往会话投递一条命令。发消息的路径只有这一处，方便统一处理「会话已死」。
 *
 * 会话任务已经退出时（窗口重开、任务 panic、上一轮被强制中断），这里**不是**
 * 弹一句错误了事：按历史把会话重建出来，再把排队里的消息重新投一遍。用户看到
 * 的只是「消息发出去了」—— 而不是「发进黑洞、界面从此对不上」。
 */
export async function send(
  sessionId: string,
  text: string,
  opts: { id?: number | null; interject?: boolean } = {},
): Promise<void> {
  try {
    await api.sendCommand(sessionId, {
      type: "send_prompt",
      text,
      id: opts.id ?? null,
      interject: opts.interject ?? false,
    });
  } catch {
    // 恢复成功就当没发生（消息已经重新投出去了）；失败才往上抛，
    // 由调用方把原因显示出来。
    const err = await recoverSession(sessionId);
    if (err) throw new Error(err);
  }
}

export async function cancel(sessionId: string): Promise<void> {
  await api.sendCommand(sessionId, { type: "cancel" });
}

/**
 * 重跑某一轮（界面上回答下面的「重试」）。
 *
 * 后端把历史回退到这一轮之前再原样重发，**之后那几轮会一并丢掉** —— 界面上的确认
 * 由调用方先问过。这里不套 `send` 的自动恢复：重建出来的会话任务并不记得「刚才
 * 要回退到第几轮」，硬投一遍只会得到一句看不懂的失败。
 */
export function regenerate(sessionId: string, turn: number): void {
  api.sendCommand(sessionId, { type: "regenerate", turn }).catch(toastError);
}

/**
 * 就地重试一条回答（回答下面的「重试」）。
 *
 * 与 [`regenerate`] 不同：提问与这一轮前面的工具往返都留着，只把最后那条回答
 * 拿掉、用同一份上下文再请求一次。之后的轮次同样丢掉 —— 确认由调用方先问过。
 */
export function retryReply(sessionId: string, turn: number): void {
  api.sendCommand(sessionId, { type: "retry_reply", turn }).catch(toastError);
}

/**
 * 手动压缩上下文（`/compact`、点百分比环）。
 *
 * 生成中也可以发：后端把它排在这一轮之后。不套 `send` 的自动恢复 —— 会话任务都没了的话，
 * 重建出来的那条会话本来就是刚读进来的，没有什么可压的。
 */
export function compact(sessionId: string): void {
  api.sendCommand(sessionId, { type: "compact" }).catch(toastError);
}

/**
 * 清空变更条（底栏那条「变更了 N 个文件」的清空按钮）：从下一轮起重新统计。
 *
 * 只动统计口径，磁盘上的文件不动。界面等后端的 `changes_cleared` 再收起来 ——
 * 起点是后端按它那边的轮次号定的。
 */
export function clearChanges(sessionId: string): void {
  api.sendCommand(sessionId, { type: "clear_changes" }).catch(toastError);
}

/** 把一条排队中的消息提到队首，并中断当前轮。 */
export function promote(sessionId: string, id: number): void {
  api.sendCommand(sessionId, { type: "promote_prompt", id }).catch(toastError);
}

/** 撤回一条还没开始跑的消息。后端删不掉（可能已经开始跑了）就只清界面。 */
export function dropQueued(sessionId: string, id: number): void {
  api
    .sendCommand(sessionId, { type: "drop_prompt", id })
    .then(() => useStore.getState().removeQueuedPrompt(id))
    .catch((e) => {
      useStore.getState().removeQueuedPrompt(id);
      toastError(e);
    });
}

/** 同一时刻只跑一次恢复：两条消息连着失败时，别各自重建一条会话。 */
let recovering: Promise<string | null> | null = null;

/**
 * 会话任务没了之后的重建。
 *
 * 做法是「按 id 续接 → 历史从盘上重读 → 把还没开始跑的消息按原顺序重新投递」。
 * 历史从盘上重读这一步顺带完成两件事：界面回到与磁盘一致的版本；后端在加载时
 * 会修复上一轮中断留下的断口（见 core 的 `history.rs`）。
 */
async function recoverSession(sessionId: string): Promise<string | null> {
  if (recovering) return recovering;
  recovering = (async () => {
    try {
      const created = await api.createSession({ resume: false, resumeId: sessionId });
      // 快照要在 beginSession **之前**、createSession **之后**取：
      // 前者会清空排队，后者那几百毫秒里用户可能又按了发送。
      const snapshot = useStore.getState().queued;
      const s = useStore.getState();
      s.beginSession(created);
      s.restoreQueued(snapshot);
      for (const q of snapshot) {
        await api.sendCommand(created.session_id, {
          type: "send_prompt",
          text: q.text,
          id: q.id,
          interject: false,
        });
      }
      s.setNotice(
        tr(
          "会话任务已退出，已按历史重建，排队中的消息重新投递了。",
          "The chat task exited; it was rebuilt from history and queued messages were re-sent.",
        ),
      );
      return null;
    } catch (e) {
      // 排队**不清**：那些消息还在用户眼前（排队条里），下一次发送会再触发一次
      // 恢复并把它们一起投出去。悄悄丢掉用户刚打的字比失败本身更糟。
      const s = useStore.getState();
      s.clearStreaming();
      // 不会有 `turn_started` 来接走了：直发的那条也退回排队条，别让气泡一直转下去。
      s.restoreQueued(s.queued.map((q) => ({ ...q, direct: false })));
      return tr(
        `会话已结束，自动重建也失败了：${e}`,
        `The chat ended and automatic rebuild also failed: ${e}`,
      );
    } finally {
      recovering = null;
    }
  })();
  return recovering;
}
