import {
  Activity,
  ArrowDown,
  ArrowUpRight,
  Bot,
  ChevronDown,
  ChevronUp,
  Eraser,
  Megaphone,
  MessageSquare,
  Pencil,
  Radar,
  RefreshCw,
  Settings2,
} from "lucide-react";
import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import {
  getAssistantEpisode,
  newAssistantEpisode,
  saveAssistantSettings,
  sendAssistantBriefing,
} from "../../lib/api";
import { indexAt, sampleIndexes, stepBack, stepForward } from "../../lib/chatRail";
import { fullTime } from "../../lib/format";
import { useT } from "../../lib/i18n";
import { displayName, modelTitle, useModelCatalog } from "../../lib/modelLabel";
import { useSecretaryName } from "../../lib/secretaryName";
import {
  ASSISTANT_CHAT_ID,
  checkAssistantSources,
  fork,
  regenerate,
  retryReply,
} from "../../lib/sessionOps";
import { openSettings } from "../../lib/settingsTab";
import { toastError, toastOk } from "../../lib/toast";
import { historyToTurns, type Turn, useStore } from "../../store";
import { DutyLamp } from "../../views/assistant/bits";
import { IconButton } from "../ui/Button";
import { ConfirmDialog } from "../ui/Panel";
import { CursorLine } from "./fragments";
import { isUserPrompt, promptLabel, TurnList } from "./turns";

// ---------------------------------------------------------------------------
// 列表 + 贴底滚动
// ---------------------------------------------------------------------------

const SETTLE_MS = 1500;

/**
 * 每条会话上次停在**哪儿**：离底部多远，以及那时视口最上面那一轮**下面**还剩几轮。
 *
 * 不存 `scrollTop`：屏幕外那几轮按估算高度占位，同一个位置换个时机量出来的像素
 * 值就不一样。离底部的距离只取决于下面那几轮 —— 它们都露过脸，
 * `contain-intrinsic-size: auto` 记着真实高度，所以这个数换个时机量还是同一处。
 *
 * `fromEnd` 是给窗口化用的：回来时窗口得先够到那一轮，否则列表短了一截，人只能
 * 停在新窗口的顶上。
 *
 * 只在本次运行里有效：重启后从头开始贴底，跟聊天软件一致。
 */
type Place = { gap: number; fromEnd: number };
const scrollMemory = new Map<string, Place | "bottom">();
const AT_BOTTOM = 48;

// ---------------------------------------------------------------------------
// 「我的消息」：右侧刻度轨 + 上一条 / 下一条
// ---------------------------------------------------------------------------

/** 一条用户自己说的话。`label` 只用于悬停提示。 */
type PromptMark = { turn: number; label: string };

/** 视口顶线，带上几像素余量：贴在顶上的那一句算「正在读它」。 */
const RAIL_LINE = 12;

/** 刻度轨最多画几道。再多就成了噪声（一道不到 6px 高）—— 精确的定位交给下面那对箭头。 */
const RAIL_TICKS = 20;

/**
 * 量一遍「我的消息」现在各自离视口顶多远（只量已挂载的那些）。
 *
 * **同号取最后一处**：助理对话里往期原话是另一份 `TurnList`，画在本期上面、轮次号
 * 与本期重叠 —— 按第一处取会跳到上一期的同一轮去。窗口化的列表下面那截还没画出来，
 * 没挂载的轮次这里量不到，由刻度轨按数据跳（见 `jumpToPrompt`）。
 */
function promptTops(box: HTMLElement, prompts: PromptMark[]): { turn: number; top: number }[] {
  const base = box.getBoundingClientRect().top;
  const tops = new Map<number, number>();
  for (const n of box.querySelectorAll<HTMLElement>("[data-turn]")) {
    const k = Number(n.dataset.turn);
    if (Number.isFinite(k)) tops.set(k, n.getBoundingClientRect().top - base);
  }
  return prompts.flatMap((p) => {
    const top = tops.get(p.turn);
    return top === undefined ? [] : [{ turn: p.turn, top }];
  });
}

/**
 * 右侧的刻度轨：这条会话里我说过的每一句，各占一道。
 *
 * 长对话里人回头找的几乎总是**自己说过的话** —— 模型那几千字只是在解释它。轨做成
 * 「地图」而不是「跳上一条的按钮」：一眼能看出自己离上一次开口有多远，点哪一道就
 * 去哪儿。太密就抽稀（见 `sampleIndexes`），首尾必留。
 */
function UserRail({
  prompts,
  current,
  onJump,
}: {
  prompts: PromptMark[];
  /** 视口顶线上那句的轮次号。没有就是还没量过。 */
  current: number | null;
  onJump: (turn: number) => void;
}) {
  const t = useT();
  const ticks = useMemo(() => sampleIndexes(prompts.length, RAIL_TICKS), [prompts.length]);
  // 少于三句时不画：两道刻度还不如直接滚一下。
  if (prompts.length < 3) return null;
  let active = -1;
  if (current !== null) {
    for (let i = 0; i < ticks.length; i++) {
      if (prompts[ticks[i]].turn <= current) active = i;
    }
  }
  return (
    <div
      role="group"
      aria-label={t("chat.railTip")}
      className="pointer-events-none absolute bottom-24 right-1.5 top-16 z-10 hidden flex-col items-end justify-center gap-[2px] md:flex"
    >
      {ticks.map((i, k) => (
        // 刻度本身只有 3px 高，点击区要撑到 10px —— 不然得对着一条线瞄准。
        <button
          key={prompts[i].turn}
          type="button"
          onClick={() => onJump(prompts[i].turn)}
          title={prompts[i].label || t("chat.railTip")}
          aria-label={t("chat.railTip")}
          aria-current={k === active ? "true" : undefined}
          className="group/tick pointer-events-auto flex h-2.5 w-4 items-center justify-end"
        >
          <span
            className={`h-[3px] rounded-full transition-[width,background-color] duration-150 ease-[var(--ease-out)] ${
              k === active
                ? "w-4 bg-ink/55"
                : "w-2.5 bg-ink/20 group-hover/tick:w-4 group-hover/tick:bg-ink/45"
            }`}
          />
        </button>
      ))}
    </div>
  );
}

export function MessageList() {
  const t = useT();
  const stored = useStore((s) => s.turns);
  const times = useStore((s) => s.times);
  const generating = useStore((s) => s.streaming);
  const retry = useStore((s) => s.retry);
  const awaitingUser = useStore((s) => s.pendingForm !== null);
  // 直发的那条先画成气泡（见 `QueuedPrompt.direct`）。`turn_started` 到了换成真的
  // 那条，两者下标相同，React 就地复用，看不出替换。
  const direct = useStore((s) => s.queued.find((q) => q.direct));
  const turns = useMemo<Turn[]>(
    () => (direct ? [...stored, { role: "user", text: direct.text }] : stored),
    [stored, direct],
  );
  const streaming = generating || direct !== undefined;
  const cwd = useStore((s) => s.cwd);
  const sessionId = useStore((s) => s.sessionId);
  // 会话正在开（关旧的 + 开新的这一段）：界面先摆骨架，别留一片空白。
  const opening = useStore((s) => s.opening);
  // 回到上次位置时窗口得先够到那一轮：列表只挂最近一批（见 `turns.tsx::TurnList`），
  // 记忆里的那一轮没被挂出来就滚不过去。
  const remembered = sessionId ? scrollMemory.get(sessionId) : undefined;
  const initialFromEnd = remembered && remembered !== "bottom" ? remembered.fromEnd : undefined;
  const hasEpisodes = useStore((s) => (s.assistant?.episodes.length ?? 0) > 0);
  const scrollRef = useRef<HTMLDivElement>(null);
  // 用户往上翻时不要把他拽回底部 —— 只在「本来就在底部」时跟随。
  const stick = useRef(true);
  // 离底部够远时浮出「回到最新」—— 翻回去看了一眼，不该靠拖滚动条找回来。
  const [away, setAway] = useState(false);
  const contentRef = useRef<HTMLDivElement>(null);
  // 刚进一条会话后的「落定期」：内容还在陆续变高，要一路贴着底部。
  const settleUntil = useRef(0);
  // 这几帧里滚动条是我们自己在推（见 `scrollToBottom`）：那时离底部还远，
  // 不能拿它当成「用户翻上去了」，否则第一帧就把跟随关掉了。
  const chasing = useRef(false);
  const chaseRaf = useRef(0);
  // 正在还原到「离底部多远」。往期原话是异步画上来的，上面一长高人就往下漂 ——
  // 落定期里每长一次就按这个数再校一次。
  const restoreGap = useRef<number | null>(null);
  // 上面那次校准自己动了滚动条：这时的 scroll 事件不算用户意图。
  const applying = useRef(false);
  // 量「停在哪一轮」的延时器（见 `savePlace`）。
  const placeTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  // 「我的消息」：自己说过的每一句（秘书汇报这类 user 轮不算，见 `isUserPrompt`）。
  const prompts = useMemo<PromptMark[]>(
    () =>
      turns.filter(isUserPrompt).map((x) => ({ turn: x.turn as number, label: promptLabel(x) })),
    [turns],
  );
  // 刻度轨的高亮与那对箭头的可用状态。量 DOM 要读布局，滚动时每帧量一次太贵，
  // 停稳了再量（见下面的防抖）。
  const [rail, setRail] = useState<{ turn: number | null; prev: boolean; next: boolean }>({
    turn: null,
    prev: false,
    next: false,
  });
  const railTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const measureRail = () => {
    const box = scrollRef.current;
    if (!box) return;
    const list = promptTops(box, prompts);
    const tops = list.map((x) => x.top);
    const at = indexAt(tops, RAIL_LINE);
    setRail({
      turn: at >= 0 ? list[at].turn : null,
      prev: stepBack(tops, RAIL_LINE) !== null,
      next: stepForward(tops, RAIL_LINE) !== null,
    });
  };

  /**
   * 跳到某一轮我的消息。
   *
   * 走 `requestTurnFocus`：窗口化的列表只挂了最近一批，很靠前的那一轮得先让
   * `TurnList` 把窗口撑过去才找得到元素。撑开是下一帧的事，所以这里自己再等几帧
   * 补一次落位 —— 元素一出现就滚过去。
   */
  const jumpToPrompt = (turn: number) => {
    stick.current = false;
    if (sessionId) useStore.getState().requestTurnFocus(sessionId, turn);
    let frames = 0;
    const tick = () => {
      const nodes = scrollRef.current?.querySelectorAll<HTMLElement>(`[data-turn="${turn}"]`);
      // 取最后一处：往期原话那份 `TurnList` 也带 `data-turn`，且轮次号与本期重叠。
      const el = nodes && nodes.length > 0 ? nodes[nodes.length - 1] : null;
      if (el) {
        el.scrollIntoView({ block: "center", behavior: "smooth" });
        flashTurn(el);
        // 平滑滚动跑完再量一次高亮；期间 `onScroll` 在追底时会被跳过。
        setTimeout(measureRail, 320);
        return;
      }
      if (++frames < 90) requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  };

  /** 上一条 / 下一条我的消息。落点由 `stepBack` / `stepForward` 决定。 */
  const stepPrompt = (dir: -1 | 1) => {
    const box = scrollRef.current;
    if (!box) return;
    const list = promptTops(box, prompts);
    const tops = list.map((x) => x.top);
    const at = dir < 0 ? stepBack(tops, RAIL_LINE) : stepForward(tops, RAIL_LINE);
    if (at !== null) jumpToPrompt(list[at].turn);
  };
  // 快捷键要读最新的 `prompts`，但监听器只该挂一次。
  const stepRef = useRef(stepPrompt);
  stepRef.current = stepPrompt;

  // ⌘↑ / ⌘↓ 在「我的消息」之间走。输入框里不抢：那两下是文本光标的操作。
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.metaKey || e.ctrlKey) || e.altKey || e.shiftKey) return;
      if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
      const el = e.target as HTMLElement | null;
      if (el?.closest?.('input, textarea, [contenteditable="true"]')) return;
      e.preventDefault();
      stepRef.current(e.key === "ArrowUp" ? -1 : 1);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // 我的消息多了一条、或者换了会话，就重量一次。
  //
  // 依赖写 `prompts.length` 而不是 `turns`：流式期间 `turns` 每来一帧增量就换一个新
  // 数组，跟着量一遍等于每帧读一次布局。多一条消息才需要重算。
  // 再补一次延时量：刚进会话那一下还在滚到底、往期原话也在陆续画上来，第一次量不准。
  // biome-ignore lint/correctness/useExhaustiveDependencies: 量的是 DOM，`measureRail` 每次渲染都是新的，进依赖会死循环
  useEffect(() => {
    measureRail();
    const timer = setTimeout(() => measureRail(), 400);
    return () => clearTimeout(timer);
  }, [prompts.length, sessionId]);

  /**
   * 量一下视口最上面那一轮，记下它**下面**还有几轮。
   *
   * 窗口化之后只挂了一部分轮次，光有「离底部多远」不够 —— 回来时窗口得先够到
   * 那一轮，否则列表短了一截，人只能停在新窗口的顶上。
   */
  const savePlace = (id: string) => {
    const el = scrollRef.current;
    if (!el) return;
    const gap = el.scrollHeight - el.scrollTop - el.clientHeight;
    if (gap < AT_BOTTOM) {
      scrollMemory.set(id, "bottom");
      return;
    }
    const nodes = el.querySelectorAll<HTMLElement>("[data-turn]");
    const top = el.getBoundingClientRect().top;
    let first = -1;
    for (let i = 0; i < nodes.length; i++) {
      if (nodes[i].getBoundingClientRect().bottom > top) {
        first = i;
        break;
      }
    }
    scrollMemory.set(id, { gap, fromEnd: first < 0 ? nodes.length : nodes.length - 1 - first });
  };

  // 把控制权还给用户：滚轮 / 触摸一动就停，还原也就不再管他了。
  const stopChase = () => {
    chasing.current = false;
    restoreGap.current = null;
    if (chaseRaf.current) cancelAnimationFrame(chaseRaf.current);
    chaseRaf.current = 0;
  };

  /** 摆到「离底部 gap」的位置。 */
  const holdGap = (gap: number) => {
    const el = scrollRef.current;
    if (!el) return;
    applying.current = true;
    el.scrollTop = Math.max(0, el.scrollHeight - el.clientHeight - gap);
    requestAnimationFrame(() => {
      applying.current = false;
    });
  };

  /**
   * 一路滚到底。
   *
   * 每一轮外面套着 `content-visibility: auto`（见 `turns.tsx` 的说明）：屏幕外那几轮
   * 先按 `contain-intrinsic-size` 的估算高度占位，真滚过去才排出真实高度。所以
   * `scrollTop = scrollHeight` 一次落到的只是「此刻以为的」底部 —— 底下那几轮一撑开，
   * 滚动条又在半路。这里落一次之后连着追几帧，追到 gap 归零为止。
   */
  const scrollToBottom = (smooth = false) => {
    const el = scrollRef.current;
    if (!el) return;
    stick.current = true;
    chasing.current = true;
    restoreGap.current = null;
    if (chaseRaf.current) cancelAnimationFrame(chaseRaf.current);
    if (smooth) el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
    else el.scrollTop = el.scrollHeight;
    // 平滑动画跑之前不插手；跑完了（连着两帧没动）还差一截，后面的帧就直接落。
    let direct = !smooth;
    let frames = 0;
    let idle = 0;
    let last = el.scrollTop;
    const tick = () => {
      chaseRaf.current = 0;
      if (!chasing.current || !stick.current) return;
      const gap = el.scrollHeight - el.scrollTop - el.clientHeight;
      if (gap <= 1 || frames > 120) {
        chasing.current = false;
        setAway(gap > 400);
        return;
      }
      if (!direct) {
        idle = el.scrollTop === last ? idle + 1 : 0;
        last = el.scrollTop;
        if (idle < 2) {
          chaseRaf.current = requestAnimationFrame(tick);
          return;
        }
        direct = true;
      }
      el.scrollTop = el.scrollHeight;
      frames += 1;
      chaseRaf.current = requestAnimationFrame(tick);
    };
    chaseRaf.current = requestAnimationFrame(tick);
  };

  // biome-ignore lint/correctness/useExhaustiveDependencies: 卸载时停掉追底的那一帧；`stopChase` 只碰 ref
  useEffect(() => stopChase, []);

  // biome-ignore lint/correctness/useExhaustiveDependencies: 贴底跟随只看 turns / streaming 这两下变化，正文不直接读它们
  useEffect(() => {
    if (stick.current && !chasing.current) scrollToBottom();
  }, [turns, streaming]);

  // 换会话：回到这条会话上次停的地方。上次就在底部（或者没来过）才落到底部 ——
  // 人滚上去是为了看某段历史，切个页面回来就被拽回底部，等于白翻。
  // 换页（`App` 里 `key={view}`）会把这个列表整个重挂一遍，所以回到对话页走的也是这条。
  // biome-ignore lint/correctness/useExhaustiveDependencies: 只在换会话时落一次；其余几个都只碰 ref
  useEffect(() => {
    settleUntil.current = performance.now() + SETTLE_MS;
    const memo = sessionId ? scrollMemory.get(sessionId) : undefined;
    if (memo && memo !== "bottom" && memo.gap >= AT_BOTTOM) {
      stick.current = false;
      restoreGap.current = memo.gap;
      setAway(memo.gap > 400);
      holdGap(memo.gap);
    } else {
      restoreGap.current = null;
      setAway(false);
      scrollToBottom();
    }
    if (sessionId && !window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      contentRef.current?.animate(
        [
          { opacity: 0, transform: "translateY(6px)" },
          { opacity: 1, transform: "none" },
        ],
        { duration: 240, easing: "cubic-bezier(0.23, 1, 0.32, 1)" },
      );
    }
  }, [sessionId]);

  // 助理对话的往期原话、图片都是后来才长出来的，且画在本期**上面**：只在换会话那一刻
  // 滚一次，内容一长出来就又停在中间了。只在落定期内跟随 —— 平时用户展开一张工具卡片，
  // 不该被拽去底部。
  // biome-ignore lint/correctness/useExhaustiveDependencies: 观察器只挂在挂载时那一个容器上；`scrollToBottom` 只碰 ref
  useEffect(() => {
    const content = contentRef.current;
    if (!content) return;
    const ro = new ResizeObserver(() => {
      if (performance.now() > settleUntil.current) return;
      if (restoreGap.current !== null) holdGap(restoreGap.current);
      else if (stick.current && !chasing.current) scrollToBottom();
    });
    ro.observe(content);
    return () => ro.disconnect();
  }, []);

  const onScroll = () => {
    const el = scrollRef.current;
    if (!el) return;
    // 自己推的那几帧不算用户的意图：中间帧离底部还远，但那不代表他想往下翻。
    if (chasing.current || applying.current) return;
    const gap = el.scrollHeight - el.scrollTop - el.clientHeight;
    // 记下这条会话停在哪 —— 换会话、换页回来还坐在这儿。
    if (sessionId) {
      restoreGap.current = null;
      if (gap < AT_BOTTOM) {
        scrollMemory.set(sessionId, "bottom");
      } else {
        // `fromEnd` 要量 DOM，滚一下量一次太贵：先沿用上一次的，停稳了再量。
        const prev = scrollMemory.get(sessionId);
        scrollMemory.set(sessionId, {
          gap,
          fromEnd: prev && prev !== "bottom" ? prev.fromEnd : 0,
        });
        clearTimeout(placeTimer.current);
        placeTimer.current = setTimeout(() => savePlace(sessionId), 140);
      }
    }
    stick.current = gap < AT_BOTTOM;
    setAway(gap > 400);
    // 刻度轨的高亮跟着滚动走，但停稳再量：滚动中每帧读一遍布局会把滚动本身拖卡。
    clearTimeout(railTimer.current);
    railTimer.current = setTimeout(measureRail, 120);
  };

  const toBottom = () => scrollToBottom(true);

  return (
    <div className="relative flex min-h-0 flex-1 flex-col">
      {/* 「跳到某一轮」的落点。放在滚动容器**同一层**：它要动这块滚动条，
          也得能压住「贴底跟随」（见组件里的说明）。 */}
      <TouchFocus stick={stick} />
      <div
        ref={scrollRef}
        onScroll={onScroll}
        // 追底的那几帧用户一动滚轮就让他接管，别跟他抢。
        onWheel={stopChase}
        onTouchStart={stopChase}
        className="min-h-0 flex-1 overflow-y-auto px-4 py-6 [overflow-anchor:none]"
      >
        <div ref={contentRef} className="mx-auto max-w-3xl">
          {sessionId === ASSISTANT_CHAT_ID && (
            <PastEpisodes
              onGrow={() => {
                settleUntil.current = performance.now() + SETTLE_MS;
              }}
            />
          )}
          {turns.length === 0 ? (
            // 换会话的空档：先摆骨架。画空状态不行 —— 每次切换都先闪一下欢迎页；
            // 什么都不画也不行 —— 那半秒看着像点坏了。
            opening ? (
              <LoadingThread />
            ) : sessionId === null ? null : sessionId === ASSISTANT_CHAT_ID ? (
              hasEpisodes ? null : (
                <AssistantEmptyState />
              )
            ) : (
              <EmptyState />
            )
          ) : (
            <TurnList
              // 换会话就重挂：窗口（挂了最近几轮）与「回到上次位置」都得从这一条会话重来。
              key={sessionId ?? "none"}
              turns={turns}
              times={times}
              streaming={streaming}
              retry={retry}
              awaitingUser={awaitingUser}
              cwd={cwd}
              // 窗口化只开在这一份上：助理页的往期原话是另一份 `TurnList`，它本来就少。
              windowed
              initialFromEnd={initialFromEnd}
              // 重试与分叉都作用在**这条会话**上 —— 侧边聊天那份 TurnList 一概不传。
              onRetry={
                sessionId
                  ? (turn, reply) =>
                      reply ? retryReply(sessionId, turn) : regenerate(sessionId, turn)
                  : undefined
              }
              onFork={sessionId ? (keep, draft) => void fork(sessionId, keep, draft) : undefined}
            />
          )}
        </div>
      </div>
      {/* 「回到最新」：贴着输入框上沿居中浮着。生成中且不在底部时带一个点 ——
          告诉人下面还在出字。不用时淡出并让出点击。 */}
      <button
        onClick={toBottom}
        tabIndex={away ? 0 : -1}
        aria-hidden={!away}
        title={t("chat.backToLatest")}
        className={`carter-press absolute bottom-3 left-1/2 z-10 flex -translate-x-1/2 items-center gap-1.5 rounded-full bg-elevated px-3 py-1.5 text-xs text-dim shadow-lift ring-1 ring-edge transition-[opacity,translate] duration-200 ease-[var(--ease-out)] hover:text-ink ${
          away ? "translate-y-0 opacity-100" : "pointer-events-none translate-y-2 opacity-0"
        }`}
      >
        {streaming && <span className="size-1.5 animate-pulse rounded-full bg-tone-blue" />}
        <ArrowDown size={12} />
        {t("chat.backToLatest")}
      </button>
      {/* 「我的消息」刻度轨：一眼看出自己上次开口离现在有多远，点一下就到。 */}
      <UserRail prompts={prompts} current={rail.turn} onJump={jumpToPrompt} />
      {/* 上一条 / 下一条我的消息。回答很长时，这两下比拖着滚动条摸回去快得多。
          没有可去的那一头就淡出并让出点击（不卸载：否则另一半会上下跳一格）。 */}
      {prompts.length > 1 && (
        <div className="absolute bottom-3 right-3 z-10 flex flex-col gap-1">
          {(
            [
              {
                dir: -1 as const,
                on: rail.prev,
                icon: <ChevronUp size={13} />,
                tip: "chat.prevMine",
              },
              {
                dir: 1 as const,
                on: rail.next,
                icon: <ChevronDown size={13} />,
                tip: "chat.nextMine",
              },
            ] as const
          ).map((b) => (
            <button
              key={b.tip}
              type="button"
              onClick={() => stepPrompt(b.dir)}
              tabIndex={b.on ? 0 : -1}
              aria-hidden={!b.on}
              title={t(b.tip)}
              aria-label={t(b.tip)}
              className={`carter-press flex size-7 items-center justify-center rounded-full bg-elevated text-dim shadow-soft ring-1 ring-edge transition-[opacity,translate] duration-200 ease-[var(--ease-out)] hover:text-ink ${
                b.on ? "opacity-100" : "pointer-events-none translate-y-1 opacity-0"
              }`}
            >
              {b.icon}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

/**
 * 打开会话时的骨架。
 *
 * 以前这段是纯白：代码里刻意不画空状态（免得每次切换都闪一下欢迎页），代价是从一条
 * 长会话切到另一条时中间有半秒左右什么都不显示，看着像点坏了。骨架把这段时间填上 ——
 * 几块和真实消息同宽的灰条，整片一起呼吸。
 *
 * 只动透明度（`carter-skeleton`）和一次 4px 落定（`carter-enter`）：不碰宽高就不触发
 * 重排，也就不会把正在并行加载的历史拖慢。`prefers-reduced-motion` 时停在静帧。
 */
function LoadingThread() {
  const rows = [
    { width: "w-40", right: true },
    { width: "w-4/5", right: false },
    { width: "w-full", right: false },
    { width: "w-32", right: true },
    { width: "w-11/12", right: false },
    { width: "w-2/3", right: false },
  ] as const;
  return (
    <div className="carter-enter flex flex-col gap-6 py-2" role="status" aria-live="polite">
      {rows.map((r) => (
        <div key={r.width + String(r.right)} className={r.right ? "flex justify-end" : "flex"}>
          <div className={`carter-skeleton h-4 ${r.width} rounded-full bg-ink/[0.07]`} />
        </div>
      ))}
    </div>
  );
}

/** 开场给的几句例子：键是词典条目，点一下把整句摆进输入框。 */
const ASSISTANT_EXAMPLE_KEYS = [
  "assistant.example.ci",
  "assistant.example.pr",
  "assistant.example.watching",
];

/** 一开始带出最近几期的原话；更早的点「再往前看」。 */
const EPISODES_SHOWN = 2;

/**
 * 助理对话的往期原话，画在本期上面，每期末尾一条波浪线（游标）。
 *
 * 切期之后模型只看得到纪要与记忆，但人还要能往回翻 —— 原话在往期存档里，
 * 这里只读地画出来，不给重试、分叉这些改历史的入口。
 */
function PastEpisodes({ onGrow }: { onGrow: () => void }) {
  const t = useT();
  const episodes = useStore((s) => s.assistant?.episodes) ?? [];
  const [shown, setShown] = useState(EPISODES_SHOWN);
  const [loaded, setLoaded] = useState<Record<number, Turn[]>>({});
  const visible = episodes.slice(-shown);
  const missing = visible.filter((e) => !(e.number in loaded)).map((e) => e.number);
  const key = missing.join(",");

  // biome-ignore lint/correctness/useExhaustiveDependencies: 只在「缺哪几期」变化时拉一次；missing 每次渲染都是新数组，进依赖会反复重拉
  useEffect(() => {
    if (!key) return;
    let alive = true;
    Promise.all(
      missing.map((n) =>
        getAssistantEpisode(n)
          .then((h) => [n, historyToTurns(h)] as const)
          .catch(() => [n, [] as Turn[]] as const),
      ),
    ).then((got) => {
      if (!alive) return;
      setLoaded((p) => ({ ...p, ...Object.fromEntries(got) }));
      onGrow();
    });
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);

  if (episodes.length === 0) return null;
  return (
    <div className="mb-6 flex flex-col gap-6">
      {episodes.length > shown && (
        <button
          onClick={() => setShown((n) => n + EPISODES_SHOWN)}
          className="self-center rounded-md px-2 py-1 text-xs text-dim hover:bg-ink/5 hover:text-ink"
        >
          {t("chat.episodes.more", { n: episodes.length - shown })}
        </button>
      )}
      {visible.map((e) => (
        <div key={e.number} className="flex flex-col gap-6">
          {loaded[e.number]?.length ? (
            <div className="opacity-70">
              <TurnList turns={loaded[e.number]} streaming={false} showPayload={false} />
            </div>
          ) : null}
          <CursorLine
            label={t("chat.episodes.cursor", { n: e.number, summary: e.summary.split("\n")[0] })}
            title={`${fullTime(e.started_at)} ~ ${fullTime(e.ended_at)}\n${e.summary}`}
          />
        </div>
      ))}
    </div>
  );
}

/** 助理对话的开场：说清它是什么，给几句能直接发的话。点一下填进输入框。 */
function AssistantEmptyState() {
  const t = useT();
  const setDraft = useStore((s) => s.setComposerDraft);
  const name = useSecretaryName();
  return (
    <div className="flex flex-col items-center px-2 py-16 text-center">
      <div className="mb-4 flex size-12 items-center justify-center rounded-2xl bg-tone-blue/10 text-tone-blue ring-1 ring-tone-blue/15">
        <Radar size={24} />
      </div>
      <div className="mb-1 text-[20px] font-semibold tracking-tight">
        {t("assistant.empty.title", { name })}
      </div>
      <div className="mb-6 max-w-md text-[13px] leading-relaxed text-dim">
        {t("assistant.empty.body", { name })}
      </div>
      <div className="w-full max-w-md">
        <div className="mb-1.5 text-left text-[11px] font-medium text-dim">
          {t("assistant.empty.examples")}
        </div>
        <div className="flex flex-col gap-1.5">
          {ASSISTANT_EXAMPLE_KEYS.map((k) => (
            <button
              key={k}
              onClick={() => setDraft(t(k))}
              className="group flex items-center gap-2 rounded-lg border border-edge bg-card px-3 py-2 text-left text-[13px] text-dim transition-colors hover:border-edge-strong hover:text-ink"
            >
              <span className="min-w-0 flex-1">{t(k)}</span>
              <ArrowUpRight
                size={12}
                className="shrink-0 text-dim/50 transition-colors group-hover:text-ink"
              />
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}

/**
 * 顶部条：左边是「谁在跟你说话」，中间是药丸切换（和秘书说话 / 秘书在做什么），
 * 右边是这一刻能做的事。
 *
 * 两栏共用这一条 —— 换栏时标题、角标、动作都在原地，只有下面的内容换掉。
 * 之前工作台是一个独立菜单页，老板想知道「它到底在干嘛」得先离开对话再走回去，
 * 一来一回就把对话里的上下文丢了。
 */
export function AssistantHeader() {
  const t = useT();
  const a = useStore((s) => s.assistant);
  const name = useSecretaryName();
  const tab = useStore((s) => s.assistantTab);
  const [confirmNew, setConfirmNew] = useState(false);
  const [checking, setChecking] = useState(false);
  const [pausing, setPausing] = useState(false);
  const running =
    a?.tickets.filter((t) => ["working", "verifying", "rework"].includes(t.status)).length ?? 0;
  const queued = a?.tickets.filter((t) => t.status === "queued").length ?? 0;
  const asks = a?.escalations?.filter((e) => e.status === "open").length ?? 0;
  const paused = a?.settings.paused ?? false;
  const togglePaused = () => {
    if (!a || pausing) return;
    setPausing(true);
    saveAssistantSettings({ ...a.settings, paused: !a.settings.paused })
      .catch(toastError)
      .finally(() => setPausing(false));
  };
  // 改名就地做：点名字变输入框，回车 / 失焦保存，Esc 撤销。名字旁边那一小块
  // 本来就是「你是谁」，把改它的动作放在同一点上，比去设置页里找一个输入框顺。
  const [renaming, setRenaming] = useState(false);
  const [draftName, setDraftName] = useState("");
  const [savingName, setSavingName] = useState(false);
  const nameCancelled = useRef(false);
  const cancelRename = () => {
    nameCancelled.current = true;
    setRenaming(false);
  };
  const commitName = () => {
    if (!renaming) return;
    setRenaming(false);
    if (nameCancelled.current) {
      nameCancelled.current = false;
      return;
    }
    const next = draftName.trim();
    if (!a || !next || next === a.settings.name) return;
    setSavingName(true);
    saveAssistantSettings({ ...a.settings, name: next })
      .catch(toastError)
      .finally(() => setSavingName(false));
  };
  return (
    <div className="flex h-11 shrink-0 items-center gap-3 border-b border-edge px-4">
      <span className="flex size-6 shrink-0 items-center justify-center rounded-md bg-tone-blue/10 text-tone-blue">
        <Radar size={15} />
      </span>
      <div className="min-w-0 shrink-0">
        <div className="flex items-center gap-2">
          {renaming ? (
            <input
              autoFocus
              value={draftName}
              maxLength={12}
              disabled={savingName}
              aria-label={t("assistant.role")}
              onChange={(e) => setDraftName(e.target.value)}
              onBlur={commitName}
              onKeyDown={(e) => {
                if (e.key === "Enter") e.currentTarget.blur();
                if (e.key === "Escape") {
                  cancelRename();
                  e.currentTarget.blur();
                }
              }}
              className="carter-field w-28 rounded-md border border-edge-strong bg-elevated px-1.5 py-0.5 text-[13px] font-semibold tracking-tight outline-none"
            />
          ) : (
            <button
              type="button"
              title={t("assistant.renameTip")}
              onClick={() => {
                setDraftName(name);
                setRenaming(true);
              }}
              className="group/name -mx-1 flex items-center gap-1 rounded-md px-1 py-0.5 hover:bg-ink/[0.045]"
            >
              <span className="text-[13px] font-semibold leading-tight text-ink">{name}</span>
              <Pencil
                size={10}
                className="text-dim opacity-0 transition-opacity group-hover/name:opacity-100"
              />
            </button>
          )}
          <span className="text-[10px] text-dim">{t("assistant.role")}</span>
          {/* 状态就是开关：不再是齿轮旁边一枚让人猜的暂停图标。 */}
          <DutyLamp paused={paused} busy={!a || pausing} onToggle={togglePaused} />
        </div>
        <div className="truncate text-[11px] leading-tight text-dim">
          {asks > 0
            ? t("assistant.asks", { n: asks })
            : running > 0
              ? t("assistant.working", { n: running }) +
                (queued > 0 ? t("assistant.queued", { n: queued }) : "")
              : t("assistant.idle")}
        </div>
      </div>
      <AssistantTabs />
      <div className="ml-auto flex shrink-0 items-center gap-1">
        {tab === "desk" ? (
          <IconButton
            title={t("assistant.reportTip", { name })}
            aria-label={t("assistant.reportNow")}
            onClick={() =>
              sendAssistantBriefing()
                .then((sent) =>
                  toastOk(sent ? t("assistant.reported") : t("assistant.nothingToReport")),
                )
                .catch(toastError)
            }
          >
            <Megaphone size={15} />
          </IconButton>
        ) : (
          <IconButton
            title={t("assistant.newEpisodeTip")}
            aria-label={t("assistant.newEpisode")}
            onClick={() => setConfirmNew(true)}
          >
            <Eraser size={15} />
          </IconButton>
        )}
        {/* 等消息是每天点得最多的一下：开着的观察源一起跑一次，不用先进设置。
            两栏都在这一条上，看工作台时也能顺手催一下。 */}
        <IconButton
          title={t("assistant.checkNowTip")}
          aria-label={t("assistant.checkNow")}
          disabled={checking}
          onClick={() => {
            setChecking(true);
            checkAssistantSources().finally(() => setChecking(false));
          }}
        >
          <RefreshCw size={15} className={checking ? "animate-spin" : undefined} />
        </IconButton>
        <IconButton
          title={t("assistant.settings", { name })}
          aria-label={t("assistant.settings", { name })}
          onClick={() => openSettings("assistant")}
        >
          <Settings2 size={15} />
        </IconButton>
      </div>
      {confirmNew && (
        <ConfirmDialog
          title={t("assistant.newEpisodeTitle")}
          confirmLabel={t("assistant.newEpisode")}
          message={t("assistant.newEpisodeMessage", { name })}
          onCancel={() => setConfirmNew(false)}
          onConfirm={() => {
            setConfirmNew(false);
            newAssistantEpisode().catch(toastError);
          }}
        />
      )}
    </div>
  );
}

/** 药丸切换：老板视角 ↔ 秘书视角。数字跟在这一栏上，切过去就知道该看什么。 */
function AssistantTabs() {
  const t = useT();
  const name = useSecretaryName();
  const tab = useStore((s) => s.assistantTab);
  const setTab = useStore((s) => s.setAssistantTab);
  const a = useStore((s) => s.assistant);
  const unread = useStore((s) => s.secretaryUnread);
  const running =
    a?.tickets.filter((t) => ["working", "verifying", "rework"].includes(t.status)).length ?? 0;
  const asks = a?.escalations?.filter((e) => e.status === "open").length ?? 0;
  const item = (id: "chat" | "desk", icon: ReactNode, label: string, badge?: ReactNode) => (
    <button
      key={id}
      type="button"
      role="tab"
      aria-selected={tab === id}
      onClick={() => setTab(id)}
      className={`carter-press flex items-center gap-1.5 rounded-full px-3 py-1 text-[12px] transition-colors ${
        tab === id ? "bg-elevated font-medium text-ink shadow-soft" : "text-dim hover:text-ink"
      }`}
    >
      {icon}
      {label}
      {badge}
    </button>
  );
  return (
    <div
      role="tablist"
      aria-label={t("assistant.switchView")}
      className="ml-1 flex shrink-0 items-center gap-0.5 rounded-full bg-ink/[0.045] p-0.5"
    >
      {item(
        "chat",
        <MessageSquare size={12} />,
        t("assistant.talkTo", { name }),
        asks > 0 ? (
          <span className="min-w-4 rounded-full bg-tone-orange px-1 text-center text-[10px] font-medium leading-4 text-white">
            {asks}
          </span>
        ) : (
          // 工作台这一栏开着的时候，新消息正好落在看不见的另一面 —— 就挂在这里。
          unread > 0 && (
            <span
              title={t("sidebar.newMessages", { n: unread })}
              className="min-w-4 rounded-full bg-tone-blue px-1 text-center text-[10px] font-medium leading-4 text-white"
            >
              {unread}
            </span>
          )
        ),
      )}
      {item(
        "desk",
        <Activity size={12} />,
        t("assistant.watch", { name }),
        running > 0 && (
          <span className="flex items-center gap-1 text-[10px] tabular-nums text-dim">
            <span className="size-1.5 animate-pulse rounded-full bg-tone-blue" />
            {running}
          </span>
        ),
      )}
    </div>
  );
}

function EmptyState() {
  const t = useT();
  const modelRef = useStore((s) => s.modelRef);
  const models = useModelCatalog();
  return (
    <div className="flex flex-col items-center justify-center py-20 text-center">
      <div className="mb-5 flex size-11 items-center justify-center rounded-xl bg-ink text-[var(--accent-contrast)]">
        <Bot size={22} />
      </div>
      <div className="mb-1.5 text-[22px] font-semibold tracking-tight">{t("chat.emptyTitle")}</div>
      <div className="text-sm text-dim">
        {modelRef ? (
          <>
            {t("chat.currentModel")}{" "}
            {/* 悬停给出实际请求名与 meta —— 与输入框下方那处同一个写法。 */}
            <span className="mono text-ink" title={modelTitle(modelRef, models)}>
              {displayName(modelRef, models)}
            </span>
          </>
        ) : (
          t("chat.emptyHint")
        )}
      </div>
    </div>
  );
}

/** 跳到某一轮之后闪一下：告诉人「就是这一条」，不然一跳过去只剩满屏正文。 */
function flashTurn(el: HTMLElement) {
  el.animate(
    [
      { boxShadow: "inset 0 0 0 2px color-mix(in oklab, var(--accent) 45%, transparent)" },
      { boxShadow: "inset 0 0 0 2px transparent" },
    ],
    { duration: 1400, easing: "ease-out" },
  );
}

function TouchFocus({ stick }: { stick: React.RefObject<boolean> }) {
  const focus = useStore((s) => s.focusTurn);
  const sessionId = useStore((s) => s.sessionId);
  const turns = useStore((s) => s.turns);
  const clear = useStore((s) => s.clearTurnFocus);
  // 已经落位过的**请求** id。同一请求只跳一次，之后的重渲染不再动滚动条。
  const done = useRef<number | null>(null);
  // 请求到达的时刻：超过 DEADLINE 还找不到那一轮就放弃。
  const since = useRef(0);
  // biome-ignore lint/correctness/useExhaustiveDependencies: 这里要的正是「turns 一变就再试一次」—— 那一轮是随历史异步画出来的，effect 本身不读它
  useEffect(() => {
    if (!focus || focus.sessionId !== sessionId) return;
    if (done.current === focus.id) return;
    if (since.current === 0) since.current = performance.now();
    const el = document.querySelector<HTMLElement>(`[data-turn="${focus.turn}"]`);
    if (!el) {
      if (performance.now() - since.current > 10_000) {
        since.current = 0;
        clear();
      }
      return;
    }
    done.current = focus.id;
    since.current = 0;
    // 别让贴底逻辑把刚跳过去的位置抢回去。
    stick.current = false;
    el.scrollIntoView({ block: "center", behavior: "smooth" });
    flashTurn(el);
    clear();
  }, [focus, sessionId, turns, clear, stick]);
  return null;
}
