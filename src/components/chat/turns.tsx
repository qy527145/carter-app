import {
  Check,
  ChevronRight,
  Copy,
  CornerUpLeft,
  GitBranch,
  Megaphone,
  MessageSquare,
  MessagesSquare,
  Quote,
  Radar,
  RotateCcw,
  RotateCw,
  ScanSearch,
  Square,
  Target,
  Terminal,
  Users,
  Volume2,
} from "lucide-react";
import {
  memo,
  type ReactNode,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { TurnTime } from "../../lib/api";
import { copyText } from "../../lib/clipboard";
import { useConversationMode } from "../../lib/conversationMode";
import { fmtDuration, fullTime, msgTime } from "../../lib/format";
import { useT } from "../../lib/i18n";
import { parseContexts, stripContextTags } from "../../lib/promptContext";
import { parseQuotes, quotePreview, stripQuoteTags } from "../../lib/quote";
import { ASSISTANT_CHAT_ID, jumpToTurn, openSession } from "../../lib/sessionOps";
import { TOAST_MS } from "../../lib/toast";
import { speak, useSpeak } from "../../lib/voice/speak";
import { type Item, type RetryView, type Turn, useStore } from "../../store";
import { MessageImages } from "../Composer";
import { ContextChips } from "../ContextChip";
import { ReadingModal } from "../ReadingModal";
import {
  hasSelection,
  type MenuEntry,
  selectionIn,
  selectionText,
  useContextMenu,
} from "../ui/ContextMenu";
import { ConfirmDialog } from "../ui/Panel";
import { QuoteBlock } from "../ui/Quote";
import { assistantActionSlots, forkTarget, mergeAssistantRuns } from "./changes";
import { CollapsibleBody } from "./collapsible";
import { type AssistantTurnT, ItemView, ProcessGroup, segmentsOf } from "./fragments";
import { useMessageMenu, useSpeakReady } from "./messageMenu";
import {
  BriefingTurn,
  CompletionTurn,
  EscalationTurn,
  escalationIdOf,
  isBriefing,
  LegacyReportTurn,
  PUSH_MARK,
  PushTurn,
} from "./secretary";

// ---------------------------------------------------------------------------
// 轮次
// ---------------------------------------------------------------------------

/**
 * 「请求出错，正在自动重试」。占的是「正在生成」那个位置：用户要知道的是「它没停，
 * 也没卡死，只是上游出了岔子、过几秒会再发一次」—— 不说的话，半截回答凭空消失、
 * 圆点又跳了十几秒，看起来就是坏了。
 */
function RetryHint({ retry }: { retry: RetryView }) {
  const t = useT();
  const left = () => Math.max(0, Math.ceil((retry.at - Date.now()) / 1000));
  const [secs, setSecs] = useState(left);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `left` 只读 retry.at，换了一次重试才需要重新起表
  useEffect(() => {
    setSecs(left());
    const timer = setInterval(() => setSecs(left()), 250);
    return () => clearInterval(timer);
  }, [retry.at]);
  return (
    <div role="status" className="flex min-h-5 min-w-0 items-center gap-2 text-sm text-dim">
      <RotateCw size={13} className="shrink-0 animate-spin text-tone-orange" />
      <span className="shrink-0 tabular-nums">
        {t("turn.retryHint", {
          when: secs > 0 ? t("turn.retryIn", { s: secs }) : t("turn.retrying"),
          attempt: retry.attempt,
          max: retry.max,
        })}
      </span>
      {retry.error && (
        <span className="min-w-0 truncate text-[11px]" title={retry.error}>
          {retry.error}
        </span>
      )}
    </div>
  );
}

/** 「还在跑」的跳动圆点。还什么都没出来时（`label`）多带一句字。在自动重试就换成重试提示。 */
function GeneratingHint({
  label = false,
  retry = null,
}: {
  label?: boolean;
  retry?: RetryView | null;
}) {
  const t = useT();
  if (retry) return <RetryHint retry={retry} />;
  return (
    <div className="flex h-5 items-center gap-2 text-sm text-dim" aria-label={t("turn.generating")}>
      <span className="carter-dots">
        <span />
        <span />
        <span />
      </span>
      {label && t("turn.generatingEllipsis")}
    </div>
  );
}

/**
 * 气泡下面那一行小按钮（复制 / 重试 / 报文）。
 *
 * 悬停才浮出来：静止时它不该跟正文抢注意力；但**始终占着位置**（`opacity-0`
 * 而不是不渲染），否则鼠标移上去的一瞬间整段对话会跳一下。
 * `focus-within` 让键盘也能把它叫出来 —— 透明不等于按不到。
 */
function ActionChip({
  icon,
  label,
  title,
  onClick,
}: {
  icon: React.ReactNode;
  label: string;
  title?: string;
  onClick: () => void;
}) {
  return (
    <button
      onClick={onClick}
      title={title ?? label}
      className="carter-press inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] text-dim hover:bg-ink/5 hover:text-ink"
    >
      {icon}
      {label}
    </button>
  );
}

/** 操作行的共同外壳：悬停/聚焦时出现。 */
const ACTION_ROW =
  "flex flex-wrap items-center gap-1 opacity-0 transition-opacity duration-150 group-hover/msg:opacity-100 focus-within:opacity-100";

/**
 * 消息旁边那一小段时间。**常显**，不跟操作行一起悬停才出来 —— 翻一段长对话时
 * 要一眼看出「这两句隔了多久」，每条都去悬停一下就没法用了。
 *
 * `at` 缺省或为 0（老会话没有时刻记录）时什么都不画，不占位。
 */
function MsgTime({ at, extra }: { at?: number | null; extra?: string }) {
  if (!at) return null;
  const label = msgTime(at);
  if (!label) return null;
  return (
    <time
      dateTime={new Date(at).toISOString()}
      title={fullTime(at)}
      className="shrink-0 select-none text-[11px] tabular-nums text-dim"
    >
      {label}
      {extra && <span className="ml-1">· {extra}</span>}
    </time>
  );
}

function AssistantTurn({
  turn: t,
  time,
  isLast,
  liveTurn,
  streaming,
  retry,
  awaitingUser,
  showPayload,
  cwd,
  onRetry,
  retryAsks,
  onFork,
}: {
  turn: AssistantTurnT;
  /** 这一轮的起止时刻。回答末尾显示答完的时刻与用时。 */
  time?: TurnTime;
  isLast: boolean;
  /** 会话还在跑**这**一轮（不只是「有东西在跑」）：过程分组靠它显示「正在 …」，
   *  也靠它保住末尾的「正在生成」—— 切页面回来时重建的那几轮不再谎报还在跑。 */
  liveTurn: boolean;
  streaming: boolean;
  /** 模型请求正在自动重试（见 `Conv.retry`）。 */
  retry?: RetryView | null;
  awaitingUser: boolean;
  showPayload: boolean;
  /** 预览文件时用来解析相对路径。 */
  cwd: string;
  /** 重跑这一轮。不给就不画「重试」（侧边聊天、继承来的上下文）。 */
  onRetry?: () => void;
  /** 重试会顺带丢掉后面几轮对话 —— 点之前要先问一句。 */
  retryAsks?: boolean;
  /** 从这一轮之后的对话分叉出一条新会话。 */
  onFork?: () => void;
}) {
  const tr = useT();
  const openInspector = useStore((s) => s.openInspector);
  const quoteToComposer = useStore((s) => s.quoteToComposer);
  const mode = useConversationMode();
  const menu = useContextMenu();
  const items = t.items;
  // 「复制」就地变对勾，2.5 秒后复位（与文件预览弹窗同一个节奏）。
  const [copied, setCopied] = useState(false);
  const [confirmingRetry, setConfirmingRetry] = useState(false);

  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), TOAST_MS);
    return () => clearTimeout(timer);
  }, [copied]);

  // 复制的是**正文**：思考与工具输出属于过程，不是用户想带走的那段话。
  const answer = items
    .filter((i): i is Extract<Item, { kind: "text" }> => i.kind === "text")
    .map((i) => i.text)
    .join("\n\n")
    .trim();

  // 重试 = 就地重写这条回答（提问与前面的工具往返都留着）。流式期间整排重试都由
  // `TurnList` 收掉（见那边的注释），这里只认「有没有回调」。
  const canRetry = onRetry !== undefined;
  // 一条动作都没有时整行不渲染：纯工具输出的回答末尾不该留一条看不见的空白。
  const showPayloadChip = showPayload && t.turn !== undefined;
  const actions = !!answer || canRetry || showPayloadChip || onFork !== undefined;
  // 答完的时刻 + 用时。还在写的那一轮不显示（时刻还没定）；只有收尾没有开头的
  // （`started_at` 为 0）只显示时刻，不瞎算用时。
  const done = streaming && isLast ? null : (time?.ended_at ?? null);
  const took =
    done && time?.started_at && done >= time.started_at
      ? tr("turn.took", { d: fmtDuration(done - time.started_at) })
      : undefined;

  // 朗读：配了工具接口才出现。与输入框上的麦克风同一条规矩 —— 没配就不显示，
  // 而不是给一个点下去只会报错的按钮。
  const speakReady = useSpeakReady();
  // 每条回答一个稳定 id：按钮靠它认「现在读的是不是我」。`useId` 在组件重渲染
  // 之间不变，也不依赖轮次号（侧边聊天、历史消息里轮次号不一定有）。
  const speakId = useId();
  const voiced = useSpeak(speakId);
  const speaking = voiced.status !== "idle";
  // 选中的一段单独一个播放 id：读一段与读全文是两个动作。共用一个的话，读着
  // 选中那段时回答下面的按钮会显示成「停止朗读」，点下去却是换读全文。
  const pickedSpeakId = `${speakId}:pick`;
  const pickedVoiced = useSpeak(pickedSpeakId);
  const pickedSpeaking = pickedVoiced.status !== "idle";

  const doCopy = async () => {
    // 成功才打勾；失败时 copyText 自己会 toast。
    if (await copyText(answer, null)) setCopied(true);
  };

  const onContextMenu = (e: React.MouseEvent) => {
    const picked = selectionIn(e.currentTarget) ? selectionText() : null;
    // 有选中文字、但选在别处：让系统菜单出来（用户要的多半是「复制选中的这一段」）。
    if (!picked && hasSelection()) return;
    const entries: MenuEntry[] = [];
    if (answer) {
      entries.push({
        label: tr("turn.copyAnswer"),
        icon: <Copy size={12} />,
        onSelect: () => void copyText(answer),
      });
      // 选中了字就不在这里再给一条全文朗读：同一份菜单里两个「朗读」读的东西
      // 不一样，是在让人选错。那一段的朗读在下面选中那一组里。
      if (speakReady && !picked) {
        entries.push({
          label: speaking ? tr("turn.stopSpeaking") : tr("turn.speak"),
          icon: <Volume2 size={12} />,
          onSelect: () => void speak(speakId, answer),
        });
      }
    }
    if (canRetry) {
      entries.push({
        label: tr("turn.regenerate"),
        icon: <RotateCcw size={12} />,
        onSelect: () => (retryAsks ? setConfirmingRetry(true) : onRetry?.()),
      });
    }
    if (onFork) {
      entries.push({
        label: tr("turn.forkFromHere"),
        icon: <GitBranch size={12} />,
        onSelect: onFork,
      });
    }
    if (showPayload && t.turn !== undefined) {
      entries.push({
        label: tr("turn.viewTurnCaptures"),
        icon: <ScanSearch size={12} />,
        onSelect: () => openInspector(t.turn ?? null),
      });
    }
    if (entries.length === 0 && !picked) return;
    e.preventDefault();
    // 选中的一段在最前面：这一刻右键的意图就是它。分隔线之后才是整轮的常规动作。
    const pickedEntries: MenuEntry[] = picked
      ? [
          {
            label: tr("turn.quoteSelection"),
            icon: <Quote size={12} />,
            onSelect: () => quoteToComposer(picked),
          },
          {
            label: tr("turn.copySelection"),
            icon: <Copy size={12} />,
            onSelect: () => void copyText(picked),
          },
        ]
      : [];
    // 「朗读」读的是圈出来的那几句，不是整条回答 —— 圈字本身就是在说「读这几句」。
    if (picked && speakReady) {
      pickedEntries.push({
        label: pickedSpeaking ? tr("turn.stopSpeaking") : tr("turn.speakSelection"),
        icon: <Volume2 size={12} />,
        onSelect: () => void speak(pickedSpeakId, picked),
      });
    }
    menu.open(
      { x: e.clientX, y: e.clientY },
      picked
        ? [...pickedEntries, ...(entries.length > 0 ? (["separator"] as const) : []), ...entries]
        : entries,
    );
  };

  // 精简模式只在渲染这一层换一种切法（见 `segmentsOf`），数据与动作都不变。
  const segs = mode === "compact" ? segmentsOf(items) : null;

  return (
    <div className="group/msg min-w-0 space-y-2" onContextMenu={onContextMenu}>
      {/* 自动继续的轮次：用户没说话，是长任务目标推起来的。画一条分隔说明来历 ——
          不标的话，界面上会看起来像模型自己莫名其妙又说了很长一段。 */}
      {t.auto && (
        <div className="flex items-center gap-2 text-[11px] text-dim">
          <span className="h-px flex-1 bg-edge" />
          <span className="inline-flex items-center gap-1">
            <Target size={11} />
            {tr("turn.autoContinue")}
          </span>
          <span className="h-px flex-1 bg-edge" />
        </div>
      )}
      {segs
        ? segs.map((seg, i) => {
            const last = i === segs.length - 1;
            if (seg.kind === "process") {
              return (
                // biome-ignore lint/suspicious/noArrayIndexKey: 分段按事件流顺序生成，没有独立 id
                <ProcessGroup key={i} items={seg.items} cwd={cwd} liveTurn={liveTurn} />
              );
            }
            // 「正在写」只算正在生成的那一段正文，与详细模式的判断口径一致。
            return (
              <ItemView
                // biome-ignore lint/suspicious/noArrayIndexKey: 同上，正文段可能文字完全相同
                key={i}
                item={seg.item}
                cwd={cwd}
                isLast={last}
                liveTurn={liveTurn}
                writing={streaming && isLast && last && seg.kind === "text"}
              />
            );
          })
        : items.map((item, i) => (
            <ItemView
              // biome-ignore lint/suspicious/noArrayIndexKey: 条目按事件流顺序生成，没有独立 id
              key={i}
              item={item}
              cwd={cwd}
              isLast={i === items.length - 1}
              liveTurn={liveTurn}
              writing={streaming && isLast && i === items.length - 1 && item.kind === "text"}
            />
          ))}
      {/* 挂在整轮末尾，不挂在某一段正文后面：思考、跑工具的时候最后一项不是正文，
          挂在正文上这几段就看不出还在跑。等用户回答提问时不算在跑。 */}
      {streaming && isLast && liveTurn && !awaitingUser && (
        <GeneratingHint label={items.length === 0} retry={retry} />
      )}
      {/* 回答下面那一行小动作。悬停才浮出来，但一直占着位置 —— 否则鼠标移上来
          的一瞬间整段对话会跳一下。一条动作都没有时整行不渲染（纯工具输出的回答
          不该在末尾留一条空白）。 */}
      {(actions || done) && (
        <div className="flex items-center gap-2">
          {/* 时间常显，在操作行**前面**：操作行静止时是透明的，时间不该跟着隐身。 */}
          <MsgTime at={done} extra={took} />
          {actions && (
            <div className={ACTION_ROW}>
              {answer && (
                <ActionChip
                  icon={
                    copied ? (
                      <Check size={12} className="carter-pop text-[var(--ok)]" />
                    ) : (
                      <Copy size={12} />
                    )
                  }
                  label={copied ? tr("common.copied") : tr("common.copy")}
                  onClick={() => void doCopy()}
                />
              )}
              {answer && speakReady && (
                <ActionChip
                  icon={
                    speaking ? <Square size={10} className="carter-pop" /> : <Volume2 size={12} />
                  }
                  label={speaking ? tr("turn.stopSpeaking") : tr("turn.speak")}
                  title={speaking ? tr("turn.stopSpeakingTip") : tr("turn.speakTip")}
                  onClick={() => void speak(speakId, answer)}
                />
              )}
              {canRetry && (
                <ActionChip
                  icon={<RotateCcw size={12} />}
                  label={tr("turn.retry")}
                  title={retryAsks ? tr("turn.regenerateAsks") : tr("turn.regenerateTip")}
                  onClick={() => (retryAsks ? setConfirmingRetry(true) : onRetry?.())}
                />
              )}
              {onFork && (
                <ActionChip
                  icon={<GitBranch size={12} />}
                  label={tr("turn.fork")}
                  title={tr("turn.forkTip")}
                  onClick={onFork}
                />
              )}
              {/* 把这条回答对回产生它的那次 API 请求。轮次号对**历史消息**也成立
              （后端按同样口径算好，见 `view.rs`），所以切走再回来入口还在。
              侧边聊天不给（`showPayload=false`）：它不落盘、不抓包，按主对话的轮次号
              去开主对话的报文只会指错地方。 */}
              {showPayloadChip && (
                <ActionChip
                  icon={<ScanSearch size={12} />}
                  label={tr("turn.captures")}
                  title={tr("turn.capturesTip", { n: t.turn ?? "" })}
                  onClick={() => openInspector(t.turn ?? null)}
                />
              )}
            </div>
          )}
        </div>
      )}
      {confirmingRetry && (
        <ConfirmDialog
          title={tr("turn.regenerateTitle")}
          message={tr("turn.regenerateMessage")}
          confirmLabel={tr("turn.regenerate")}
          onCancel={() => setConfirmingRetry(false)}
          onConfirm={() => {
            setConfirmingRetry(false);
            onRetry?.();
          }}
        />
      )}
    </div>
  );
}

function UserTurn({
  turn,
  time,
  onRetry,
  retryAsks,
  onFork,
}: {
  turn: Extract<Turn, { role: "user" }>;
  /** 这一轮的起止时刻。气泡下方显示发问的时刻。 */
  time?: TurnTime;
  /** 把这句话原样再问一遍（这一轮的回答及之后的对话丢掉）。 */
  onRetry?: () => void;
  /** 重试会顺带丢掉后面几轮对话 —— 点之前要先问一句。 */
  retryAsks?: boolean;
  /** 从这句话之前分叉出一条新会话，原话摆进输入框。 */
  onFork?: () => void;
}) {
  const t = useT();
  const menu = useContextMenu();
  const quoteToComposer = useStore((s) => s.quoteToComposer);
  const { contexts, rest } = useMemo(() => parseContexts(turn.text), [turn.text]);
  // 引文与正文分开：引文是用户从上面圈出来的一段，正文才是他这轮要说的话。
  const { quotes, rest: body } = useMemo(() => parseQuotes(rest), [rest]);
  // 与回答那边同一套反馈：就地变对勾，2.5 秒后复位。
  const [copied, setCopied] = useState(false);
  const [confirmingRetry, setConfirmingRetry] = useState(false);

  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), TOAST_MS);
    return () => clearTimeout(timer);
  }, [copied]);

  const retry = () => (retryAsks ? setConfirmingRetry(true) : onRetry?.());

  // 引用之后把选区收掉：留着那一截高亮，看起来像「还选中着、随时会再引一次」，
  // 而光标已经去了输入框。
  // 引用之后不去动选区：那一截该一直是亮的 —— 高亮一面是「引的就是这几句」的
  // 凭据，另一面人还可能接着引下一段。焦点挪到输入框时浏览器自己会收起它。
  const quotePicked = (picked: string) => quoteToComposer(picked);

  // 这条会话是不是某张工单的执行会话：按会话 id 认（工单上记着它的执行会话），
  // 不读任务书里写了什么。
  const sessionId = useStore((s) => s.sessionId);
  const ticket = useStore((s) =>
    sessionId ? (s.assistant?.tickets.find((t) => t.session_id === sessionId) ?? null) : null,
  );

  // 朗读也给自己发的那条：想听一遍「我刚才是不是这么写的」很常见。与回答那边
  // 同一套 id 分法 —— 整条一个、选中一段一个，标签才不会串。
  const speakReady = useSpeakReady();
  const speakId = useId();
  const speaking = useSpeak(speakId).status !== "idle";
  const pickedSpeakId = `${speakId}:pick`;
  const pickedSpeaking = useSpeak(pickedSpeakId).status !== "idle";
  // 「我说了什么」：上下文与引用标签剥掉，剩下的话与复制出去的一致。
  const said = stripQuoteTags(stripContextTags(turn.text)).trim();

  const menuEntries = (hasPicked: boolean): MenuEntry[] => {
    const entries: MenuEntry[] = [
      {
        label: t("turn.copyMessage"),
        icon: <Copy size={12} />,
        onSelect: () => void copyText(said),
      },
    ];
    // 选中了字就只读那一段（下面选中那一组），不在这里再给一条全文朗读。
    if (speakReady && !hasPicked && said) {
      entries.push({
        label: speaking ? t("turn.stopSpeaking") : t("turn.speak"),
        icon: <Volume2 size={12} />,
        onSelect: () => void speak(speakId, said),
      });
    }
    if (onRetry) {
      entries.push({ label: t("turn.reask"), icon: <RotateCcw size={12} />, onSelect: retry });
    }
    if (onFork) {
      entries.push({
        label: t("turn.forkFromHere"),
        icon: <GitBranch size={12} />,
        onSelect: onFork,
      });
    }
    // 这条会话是助理派出去的工单：给它一个入口跳回助理对话 —— 落在那张工单最近
    // 一条汇报上，而不是让用户在一长串汇报里自己翻。
    if (ticket !== null) {
      entries.push({
        label: t("turn.seeReportInAssistant"),
        icon: <CornerUpLeft size={12} />,
        onSelect: () => {
          const reportTurn = useStore.getState().assistant?.report_turns?.[ticket.id];
          // 没有那条汇报的轮次（还没有汇报、或汇报在往期存档里）时就只是回到
          // 助理对话：给个 0 等于跳到一个不存在的轮次，人会觉得按钮坏了。
          jumpToTurn(ASSISTANT_CHAT_ID, reportTurn);
        },
      });
    }
    return entries;
  };

  return (
    <div
      className="group/msg flex flex-col items-end"
      onContextMenu={(e) => {
        // 选中了这一条里的字：菜单换成「引用 / 复制选中」，不交给系统。
        // 因为这里最想要的动作是「引用这段再追问」，系统菜单给不了。
        const picked = selectionIn(e.currentTarget) ? selectionText() : null;
        if (!picked) {
          if (hasSelection()) return;
          e.preventDefault();
          menu.open({ x: e.clientX, y: e.clientY }, menuEntries(false));
          return;
        }
        e.preventDefault();
        const pickedEntries: MenuEntry[] = [
          {
            label: t("turn.quoteSelection"),
            icon: <Quote size={12} />,
            onSelect: () => quotePicked(picked),
          },
          {
            label: t("turn.copySelection"),
            icon: <Copy size={12} />,
            onSelect: () => void copyText(picked),
          },
        ];
        // 圈了字就是在说「读这几句」，与回答那边同一个口径。
        if (speakReady) {
          pickedEntries.push({
            label: pickedSpeaking ? t("turn.stopSpeaking") : t("turn.speakSelection"),
            icon: <Volume2 size={12} />,
            onSelect: () => void speak(pickedSpeakId, picked),
          });
        }
        menu.open({ x: e.clientX, y: e.clientY }, [
          ...pickedEntries,
          "separator",
          ...menuEntries(true),
        ]);
      }}
    >
      {/* 粘贴的图片在会话里存的是 `[img:...]` 引用 token，回看时要渲染回图。
          纯文本消息走 MessageImages 的文本分支，行为与直接输出一致。 */}
      <div className="max-w-[75%] break-words rounded-2xl bg-bubble px-3.5 py-2 text-sm leading-relaxed text-ink">
        {contexts.length > 0 && (
          <div className={body ? "mb-1.5" : ""}>
            <ContextChips contexts={contexts} />
          </div>
        )}
        {quotes.length > 0 && (
          <div className={body ? "mb-1.5" : ""}>
            {quotes.map((q, i) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: 引文按圈选先后排列，同一段话可以引两次
              <QuoteBlock key={i} text={q} />
            ))}
          </div>
        )}
        <CollapsibleBody estimate={body.length > 600}>
          <MessageImages text={body} />
        </CollapsibleBody>
      </div>
      <div className="mt-1 flex items-center justify-end gap-2">
        <div className={`${ACTION_ROW} justify-end`}>
          <ActionChip
            icon={
              copied ? (
                <Check size={12} className="carter-pop text-[var(--ok)]" />
              ) : (
                <Copy size={12} />
              )
            }
            label={copied ? t("common.copied") : t("common.copy")}
            onClick={async () => {
              if (await copyText(stripQuoteTags(stripContextTags(turn.text)), null))
                setCopied(true);
            }}
          />
          {onRetry && (
            <ActionChip
              icon={<RotateCcw size={12} />}
              label={t("turn.retry")}
              title={retryAsks ? t("turn.reaskAsks") : t("turn.reaskTip")}
              onClick={retry}
            />
          )}
          {onFork && (
            <ActionChip
              icon={<GitBranch size={12} />}
              label={t("turn.fork")}
              title={t("turn.forkQuestionTip")}
              onClick={onFork}
            />
          )}
        </div>
        {/* 时间常显，放在操作行**外面**：操作行静止时是透明的。 */}
        <MsgTime at={time?.started_at} />
      </div>
      {confirmingRetry && (
        <ConfirmDialog
          title={t("turn.reaskTitle")}
          message={t("turn.reaskMessage")}
          confirmLabel={t("turn.reask")}
          onCancel={() => setConfirmingRetry(false)}
          onConfirm={() => {
            setConfirmingRetry(false);
            onRetry?.();
          }}
        />
      )}
    </div>
  );
}

/** 与后端 `assistant::REPORT_MARK` / `EVENT_MARK` 逐字对应。 */
const REPORT_MARK = "【助理汇报】";
const EVENT_MARK = "【新事件】";

/**
 * 助理送进来的一条消息：汇报（进助理对话）或观察源的新事件（进工单会话）。
 * 第一行是标题，后面是正文。靠左 —— 不是用户在说话。
 *
 * 这张卡属于哪张工单、能不能回答，**只看 `tag`** —— 后端记这条时按工单本身填好、
 * 跟着这一轮存下来的归属（见 core 的 `timeline::ReportTag`）。正文与标题只拿来显示，
 * 不从里面解析任何东西：那是给模型看的文字，写法随时会变，也可能带着外部内容。
 */
function ReportTurn({ mark, text }: { mark: string; text: string }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const rest = text.slice(mark.length);
  const cut = rest.indexOf("\n");
  const title = cut < 0 ? rest : rest.slice(0, cut);
  const body = cut < 0 ? "" : rest.slice(cut + 1).trim();
  const event = mark === EVENT_MARK;
  // 右键作用在这张卡说的话上：标题 + 正文，标记（【助理汇报】）不算内容。
  const onMenu = useMessageMenu(rest);
  return (
    <div onContextMenu={onMenu} className="rounded-xl border border-edge bg-card px-3.5 py-2.5">
      <div className="flex items-center gap-1.5 text-xs font-medium text-tone-blue">
        {event ? (
          <Radar size={12} className="shrink-0" />
        ) : (
          <Megaphone size={12} className="shrink-0" />
        )}
        <span className="min-w-0 flex-1 truncate">{title}</span>
        {/* 汇报正文可能是好几段的长文，卡片里只留开头，完整内容进阅读弹窗。
            新事件照旧就地展开 —— 它通常就是一句话。 */}
        {!event && body && (
          <button
            type="button"
            onClick={() => setOpen(true)}
            className="flex shrink-0 items-center gap-0.5 rounded px-1 py-0.5 font-normal text-dim transition-colors hover:bg-ink/5 hover:text-ink"
          >
            {t("sec.seeDetail")}
            <ChevronRight size={11} />
          </button>
        )}
      </div>
      {body &&
        (event ? (
          <div className="mt-1 whitespace-pre-wrap break-words text-sm text-ink">{body}</div>
        ) : (
          <div className="mt-1 line-clamp-2 whitespace-pre-wrap break-words text-sm leading-relaxed text-ink/80">
            {body}
          </div>
        ))}
      {open && <ReadingModal title={title} onClose={() => setOpen(false)} text={body} />}
    </div>
  );
}

/** 与后端 `tools::background::DONE_MARK` 逐字对应。 */
const DONE_MARK = "【后台命令】";
/** 与后端 `agent::subagent::AGENT_DONE_MARK` 逐字对应。 */
const AGENT_DONE_MARK = "【子 agent】";

/**
 * 后台的东西结束时系统送进来的通知：第一行是「id · 已结束（退出码 N）」/
 * 「id · N 个子 agent 已全部结束」/「id · 已被用户终止」，后面是给模型看的说明与
 * 输出（或结论）。不是用户说的话，画成一张可展开的卡片。
 */
function BackgroundDoneTurn({ text, kind }: { text: string; kind: "shell" | "agents" }) {
  const t = useT();
  const mark = kind === "shell" ? DONE_MARK : AGENT_DONE_MARK;
  const rest = text.slice(mark.length);
  const cut = rest.indexOf("\n");
  const title = cut < 0 ? rest : rest.slice(0, cut);
  const body = cut < 0 ? "" : rest.slice(cut + 1).trim();
  // 用户终止的不算失败：那是你自己按的，标红只会吓人。
  const stopped = title.includes("被用户终止");
  const failed = !stopped && kind === "shell" && !/退出码 0）/.test(title);
  return (
    <details className="group rounded-xl border border-edge bg-card px-3.5 py-2.5">
      <summary
        className={`flex cursor-pointer list-none items-center gap-1.5 text-xs font-medium ${
          stopped ? "text-dim" : failed ? "text-danger" : "text-ok"
        }`}
      >
        {kind === "shell" ? (
          <Terminal size={12} className="shrink-0" />
        ) : (
          <Users size={12} className="shrink-0" />
        )}
        <span className="truncate">
          {kind === "shell" ? t("turn.bgShell") : t("turn.bgSubagent")} {title}
        </span>
        <ChevronRight size={12} className="shrink-0 transition-transform group-open:rotate-90" />
      </summary>
      {body && (
        <pre className="mt-1.5 max-h-80 overflow-auto whitespace-pre-wrap break-words font-mono text-xs text-dim">
          {body}
        </pre>
      )}
    </details>
  );
}

/** 与后端 `peers::PEER_MARK` 逐字对应。 */
const PEER_MARK = "【跨会话】";

/**
 * 另一条会话发来的信（或回执）：第一行是「来自 xxx · m3」，后面是给模型看的说明与
 * `<来信>` 正文。界面只摊开正文，那段说明折在「原文」里。
 *
 * 每封信右上角有一个「打开对方会话」—— 与工单汇报卡上那个是同一个动作。它按
 * `<来信 session="…">` 里那个 id 跳，不按地址：地址（`carter-app-79d8`）会重名、
 * 改名之后就不认识了。
 */
function PeerTurn({ text }: { text: string }) {
  const t = useT();
  const rest = text.slice(PEER_MARK.length);
  const cut = rest.indexOf("\n");
  const title = cut < 0 ? rest : rest.slice(0, cut);
  const letters = [...text.matchAll(/<(来信|回执)([^>]*)>\n([\s\S]*?)\n<\/\1>/g)].map((m) => ({
    receipt: m[1] === "回执",
    from: /from="([^"]*)"/.exec(m[2])?.[1] ?? "",
    session: /session="([^"]*)"/.exec(m[2])?.[1] ?? "",
    body: m[3],
  }));
  return (
    <div className="rounded-xl border border-edge bg-card px-3.5 py-2.5">
      <div className="flex items-center gap-1.5 text-xs font-medium text-tone-blue">
        <MessagesSquare size={12} className="shrink-0" />
        <span className="truncate">{t("turn.peerTitle", { title })}</span>
      </div>
      {letters.map((l, i) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: 跨会话来信按出现位置排列，同一封信可能重复
        <div key={i} className="mt-1.5">
          <div className="flex items-center gap-2">
            {letters.length > 1 && <span className="text-xs text-dim">{l.from}</span>}
            {l.session && (
              <button
                type="button"
                onClick={() => openSession(l.session)}
                className="ml-auto flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 text-[11px] text-dim hover:bg-ink/5 hover:text-ink"
              >
                <MessageSquare size={11} />
                {t("turn.openPeerChat", { name: l.from || t("turn.peerOther") })}
              </button>
            )}
          </div>
          <div
            className={`whitespace-pre-wrap break-words text-sm ${l.receipt ? "text-dim" : "text-ink"}`}
          >
            {l.body}
          </div>
        </div>
      ))}
      <details className="group mt-1.5">
        <summary className="flex cursor-pointer list-none items-center gap-1 text-xs text-dim">
          <ChevronRight size={11} className="shrink-0 transition-transform group-open:rotate-90" />
          {t("turn.rawSeenByModel")}
        </summary>
        <pre className="mt-1 max-h-80 overflow-auto whitespace-pre-wrap break-words font-mono text-xs text-dim">
          {text}
        </pre>
      </details>
    </div>
  );
}

type TurnViewProps = {
  turn: Turn;
  time?: TurnTime;
  isLast: boolean;
  /** 会话正在跑的就是这一轮（见 `TurnList` 的 `liveTurn`）。 */
  liveTurn: boolean;
  streaming: boolean;
  retry?: RetryView | null;
  awaitingUser: boolean;
  showPayload: boolean;
  cwd: string;
  onRetry?: () => void;
  retryAsks?: boolean;
  onFork?: () => void;
};

function TurnViewImpl({
  turn,
  time,
  isLast,
  liveTurn,
  streaming,
  retry,
  awaitingUser,
  showPayload,
  cwd,
  onRetry,
  retryAsks,
  onFork,
}: TurnViewProps) {
  // 包一层带上这一轮的编号：助理面板上卡片里的「跳转」按它找过来（见 `jumpToTurn`）。
  //
  // `content-visibility: auto` 让浏览器跳过屏幕外那几轮的布局与绘制；配合
  // `contain-intrinsic-size: auto …` 记住上一次的真实高度，滚动条不会跳。
  // 长会话里这比「每一轮都参与重排」便宜得多，且不像虚拟列表那样要接管滚动。
  const wrap = (node: ReactNode) => (
    <div
      data-turn={turn.turn}
      className="scroll-mt-6 [contain-intrinsic-size:auto_240px] [content-visibility:auto]"
    >
      {node}
    </div>
  );
  if (turn.role === "user") {
    // 秘书的定期简报。
    if (isBriefing(turn.text)) return wrap(<BriefingTurn text={turn.text} />);
    // 助理主动推的一条资讯：一条消息，不是工单汇报 —— 追问就是普通对话。
    if (turn.text.startsWith(PUSH_MARK)) return wrap(<PushTurn text={turn.text} />);
    // 秘书记进来的东西：不是老板说的话，不画成用户气泡，也不给重试 / 分叉。
    if (turn.text.startsWith(REPORT_MARK)) {
      // 请示：秘书在问老板。答复交给秘书，不直接碰工单。
      const esc = escalationIdOf(turn.text);
      if (esc) {
        const rest = turn.text.slice(REPORT_MARK.length);
        const cut = rest.indexOf("\n");
        return wrap(<EscalationTurn id={esc} fallback={cut < 0 ? rest : rest.slice(cut + 1)} />);
      }
      // 「本来会接」的提议还走老卡片（它是请老板批准开工，没有绑工单）。
      const tag = turn.turn !== undefined ? time?.report : undefined;
      if (!tag) return wrap(<ReportTurn mark={REPORT_MARK} text={turn.text} />);
      // 一件事做完了：一段汇总 + 「看详情」。老板默认只看结论。
      if (tag.done) {
        return wrap(<CompletionTurn text={turn.text} ticketId={tag.ticket_id} />);
      }
      // 老版本留在历史里的工单汇报 / 派单 / 来信：只读地放着。老板不直接回工单。
      const rest = turn.text.slice(REPORT_MARK.length);
      const cut = rest.indexOf("\n");
      return wrap(
        <LegacyReportTurn
          title={cut < 0 ? rest : rest.slice(0, cut)}
          body={cut < 0 ? "" : rest.slice(cut + 1).trim()}
        />,
      );
    }
    if (turn.text.startsWith(EVENT_MARK))
      return wrap(<ReportTurn mark={EVENT_MARK} text={turn.text} />);
    if (turn.text.startsWith(DONE_MARK))
      return wrap(<BackgroundDoneTurn text={turn.text} kind="shell" />);
    if (turn.text.startsWith(AGENT_DONE_MARK))
      return wrap(<BackgroundDoneTurn text={turn.text} kind="agents" />);
    if (turn.text.startsWith(PEER_MARK)) return wrap(<PeerTurn text={turn.text} />);
    return wrap(
      <UserTurn turn={turn} time={time} onRetry={onRetry} retryAsks={retryAsks} onFork={onFork} />,
    );
  }
  return wrap(
    <AssistantTurn
      turn={turn}
      time={time}
      isLast={isLast}
      liveTurn={liveTurn}
      streaming={streaming}
      retry={retry}
      awaitingUser={awaitingUser}
      showPayload={showPayload}
      cwd={cwd}
      onRetry={onRetry}
      retryAsks={retryAsks}
      onFork={onFork}
    />,
  );
}

/**
 * 一轮对话的重渲染闸门。
 *
 * 流式期间 `text_delta` 每几十毫秒来一次，而 store 只替换**最后一条**助手轮
 * 的对象、前面几百轮的对象引用不变（见 `store.ts::withAssistant`）。默认的浅比较
 * 会被每轮现造的 `onRetry` / `onFork` 闭包打断，所以这里显式只比「看得见的东西」：
 * 回调的**有无**参与比较（决定按钮出不出），回调本身不比 —— 它们的语义完全由
 * `turn` 与 `streaming` 决定，而那两样变了就会重渲染。
 */
function sameTurn(a: TurnViewProps, b: TurnViewProps) {
  return (
    a.turn === b.turn &&
    a.time === b.time &&
    a.isLast === b.isLast &&
    a.liveTurn === b.liveTurn &&
    a.streaming === b.streaming &&
    a.retry === b.retry &&
    a.awaitingUser === b.awaitingUser &&
    a.showPayload === b.showPayload &&
    a.cwd === b.cwd &&
    a.retryAsks === b.retryAsks &&
    (a.onRetry !== undefined) === (b.onRetry !== undefined) &&
    (a.onFork !== undefined) === (b.onFork !== undefined)
  );
}

const TurnView = memo(TurnViewImpl, sameTurn);

/**
 * 这一轮是不是「用户自己说的话」。
 *
 * 秘书汇报、定期简报、后台通知、跨会话来信也都是 user 轮 —— 后端以用户身份把它们
 * 写进会话，模型下一轮要看到它们。但它们不是老板打的字，所以不进「我的消息」刻度轨，
 * 也不算「上一条我的消息」。
 */
export function isUserPrompt(turn: Turn): boolean {
  if (turn.role !== "user" || turn.turn === undefined) return false;
  const s = turn.text;
  return !(
    isBriefing(s) ||
    s.startsWith(PUSH_MARK) ||
    s.startsWith(REPORT_MARK) ||
    s.startsWith(EVENT_MARK) ||
    s.startsWith(DONE_MARK) ||
    s.startsWith(AGENT_DONE_MARK) ||
    s.startsWith(PEER_MARK)
  );
}

/**
 * 刻度轨的悬停提示：去掉上下文卡片与引用标记后的第一行。
 *
 * 标签里的正文可能有几万字（一份文档），原样塞进 `title` 会把提示撑成一面墙；
 * 压成一行才是「这是哪一句」。
 */
export function promptLabel(turn: Turn): string {
  if (turn.role !== "user") return "";
  const { rest } = parseContexts(turn.text);
  return quotePreview(rest, 48);
}

/** 首屏挂多少轮、往上翻一次补多少轮。 */
const INITIAL_TURNS = 24;
const STEP_TURNS = 24;
/** 回到上次位置时多给几轮余量：合并后的轮次比原始的少，窗口宁可多开几轮。 */
const WINDOW_PAD = 8;

/** 元素所在的那个滚动容器（往上找第一个 `overflow-y` 是 auto / scroll 的祖先）。 */
function scrollBoxOf(el: Element): HTMLElement | null {
  for (let p = el.parentElement; p; p = p.parentElement) {
    const oy = getComputedStyle(p).overflowY;
    if (oy === "auto" || oy === "scroll") return p as HTMLElement;
  }
  return null;
}

/**
 * 一段对话的正文。**纯展示**（turns 从参数来，不读 store）—— 主对话与侧边聊天
 * 共用这一份：两边的事件词汇、item 形状完全相同，各画一遍必然会走样。
 */
export function TurnList({
  turns: raw,
  times,
  streaming,
  retry = null,
  awaitingUser = false,
  showPayload = true,
  cwd = "",
  onRetry,
  onFork,
  windowed = false,
  initialFromEnd,
}: {
  turns: Turn[];
  /** 每一轮的起止时刻（轮次号 → 时刻）。不传 = 不显示时间（侧边聊天继承来的那段）。 */
  times?: Record<number, TurnTime>;
  streaming: boolean;
  /** 模型请求出错、正在自动重试：「正在生成」那里换成重试提示。 */
  retry?: RetryView | null;
  /** 模型停下来等用户回答提问：还算这一轮，但不该再显示「正在生成」。 */
  awaitingUser?: boolean;
  /** 是否给助手轮画「查看报文」入口。侧边聊天传 false（它不抓包）。 */
  showPayload?: boolean;
  /** 预览工具卡片里的文件时用来解析相对路径。 */
  cwd?: string;
  /**
   * 重试。**只有真正跑着的那条会话才传** —— 侧边聊天、侧边聊天里那段继承来的
   * 上下文都不该往回改。
   *
   * `reply = true` 是回答上的重试：就地重写这条回答（`retry_reply`）；
   * `false` 是提问上的重试：把这句话原样再问一遍（`regenerate`）。
   */
  onRetry?: (turn: number, reply: boolean) => void;
  /**
   * 只保留第 `keepBefore` 轮之前的历史，分叉出一条新会话。`draft` 是提问上的分叉
   * 带过去的那句话，新会话里摆进输入框。
   */
  onFork?: (keepBefore: number, draft?: string) => void;
  /** 窗口化挂载（只画最近一批，往上翻再补）。只有主对话那份开 —— 见下面的说明。 */
  windowed?: boolean;
  /**
   * 一进来就停在「离末尾第几轮」附近。给回到上次位置的窗口化用：窗口得先够到那儿，
   * 否则滚不过去（见 `list.tsx` 的会话位置记忆）。
   */
  initialFromEnd?: number;
}) {
  const turns = useMemo(() => mergeAssistantRuns(raw), [raw]);
  // 一圈正在跑着的时候整排都不给改动：重试会插进队列、等这一轮跑完才生效，那时
  // 用户多半已经忘了自己点过它；分叉 / 编辑要关掉当前会话再开新的，正在跑的那一轮
  // 与排队里的消息会跟着没掉 —— 按钮看着只是「分一条出去」，不该有这个副作用。
  const live = !streaming;
  const slots = onRetry && live ? assistantActionSlots(turns) : [];
  // 会话正在跑的是**最后那一轮**（一问一答成对）；不是最后几轮各算各的 —— 否则
  // 切走再回来时，历史里最后一张没结果的工具卡会被当成「还在跑」。
  const liveTurn = useMemo(() => {
    for (let i = turns.length - 1; i >= 0; i--) {
      if (turns[i].turn !== undefined) return turns[i].turn;
    }
    return undefined;
  }, [turns]);
  // 「这句提问之后还有没有别的用户轮」从后往前扫一遍。原先每个用户轮都现算
  // `turns.slice(i + 1).some(...)`：一千九百条时是上百万次元素拷贝，而流式每来
  // 一帧增量都要再算一遍。
  const userAfter = useMemo(() => {
    const out = new Array<boolean>(turns.length);
    let seen = false;
    for (let i = turns.length - 1; i >= 0; i--) {
      out[i] = seen;
      if (turns[i].role === "user") seen = true;
    }
    return out;
  }, [turns]);

  // 只挂最近一批轮次。
  //
  // 全量挂载时每段正文都要当场跑一遍 markdown 解析 —— 打开一条一千九百条的会话就是
  // 几百毫秒的白屏，而 `content-visibility` 只省布局与绘制，省不掉这一步。数据仍然
  // 全量在 `turns` 里（搜索、跳转、重试都找得到），这里只控制画多少；往上翻到顶
  // 再补一批（见下面的观察器）。
  const auto = Math.max(0, turns.length - INITIAL_TURNS);
  const [expandedTo, setExpandedTo] = useState<number | null>(() =>
    initialFromEnd === undefined
      ? null
      : Math.max(0, turns.length - 1 - initialFromEnd - WINDOW_PAD),
  );
  const start = expandedTo === null ? auto : Math.min(expandedTo, auto);

  const listRef = useRef<HTMLDivElement>(null);
  const sentinelRef = useRef<HTMLDivElement>(null);
  // 补窗口时新增的那批插在视野**上方**：滚动位置要跟着挪同样的距离，否则人被甩走。
  const anchor = useRef<{ el: Element; top: number } | null>(null);
  const expand = () => {
    const first = listRef.current?.firstElementChild;
    if (first) anchor.current = { el: first, top: first.getBoundingClientRect().top };
    setExpandedTo((cur) => Math.max(0, (cur ?? auto) - STEP_TURNS));
  };
  const expandRef = useRef(expand);
  expandRef.current = expand;

  // biome-ignore lint/correctness/useExhaustiveDependencies: 每补一批窗口都要重新观察这个新哨兵；effect 本身不读 start
  useEffect(() => {
    const el = sentinelRef.current;
    if (!el) return;
    // 提前一屏就补：等真滚到顶上再补，那一下会顶到一半空着。
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) expandRef.current();
      },
      { rootMargin: "800px 0px 0px 0px" },
    );
    io.observe(el);
    return () => io.disconnect();
  }, [start]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: 补完窗口后按记下的锚点挪回落差；效果本身不读 start
  useLayoutEffect(() => {
    const a = anchor.current;
    if (!a) return;
    anchor.current = null;
    const box = scrollBoxOf(a.el);
    if (!box) return;
    const delta = a.el.getBoundingClientRect().top - a.top;
    if (delta) box.scrollTop += delta;
  }, [start]);

  // 跳到某一轮前先把窗口撑到那一轮：没挂出来的元素 `querySelector` 找不到，
  // `list.tsx::TouchFocus` 会一直等下去。
  const focus = useStore((s) => s.focusTurn);
  useEffect(() => {
    if (!windowed || !focus || start === 0) return;
    const at = turns.findIndex((t) => t.turn !== undefined && t.turn >= focus.turn);
    if (at >= 0 && at < start) setExpandedTo(at);
  }, [windowed, focus, turns, start]);

  return (
    <div className="flex flex-col gap-6">
      {start > 0 && <div ref={sentinelRef} aria-hidden className="h-px shrink-0" />}
      <div ref={listRef} className="flex flex-col gap-6">
        {turns.slice(start).map((t, k) => {
          const i = start + k;
          const asks = slots[i];
          const turn = t.turn;
          return (
            <TurnView
              key={i}
              turn={t}
              time={turn !== undefined ? times?.[turn] : undefined}
              isLast={i === turns.length - 1}
              liveTurn={i === turns.length - 1 && turn !== undefined && turn === liveTurn}
              streaming={streaming}
              retry={retry}
              awaitingUser={awaitingUser}
              showPayload={showPayload}
              cwd={cwd}
              // 没有轮次号（历史里那种极端竞态）就没法指名改哪一轮。
              onRetry={
                onRetry && live && turn !== undefined && (t.role === "user" || asks !== undefined)
                  ? () => onRetry(turn, t.role === "assistant")
                  : undefined
              }
              // 提问上的重试：这句之后还有回答以外的对话（下一句提问）才要先问一句。
              retryAsks={t.role === "user" ? userAfter[i] : asks}
              onFork={forkTarget(t, onFork, live)}
            />
          );
        })}
      </div>
      {/* 消息已发出、助手轮还没开始：和空的助手轮同一个位置，接上时不会跳。 */}
      {streaming && !awaitingUser && turns[turns.length - 1]?.role === "user" && (
        <GeneratingHint label retry={retry} />
      )}
    </div>
  );
}
