// 「看 X 在做什么」：秘书（默认叫卡特，用户可改名）干过的每件事，以及它派出去的全部工单。
//
// 老板（用户）和秘书的分工：
//
//   * 「和秘书说话」那一栏是老板和秘书说话的地方 —— 只有老板的话、秘书的回复、
//     请示和简报。
//   * 这一栏是秘书自己的工作记录：接活、派单、工单汇报、核对、替你拍板、向你请示、
//     收尾……每一件都是一条，新的在下面，实时追加。
//
// 它不是另一个菜单页面，而是助理页的另一面（顶栏的药丸切过来）。老板不需要盯着
// 这里；但想知道「它到底在干嘛」时，一翻就到，翻回去也还在原来的对话上。

import {
  Activity,
  BadgeCheck,
  Bell,
  ChevronRight,
  ListChecks,
  Megaphone,
  MessageSquare,
  Scale,
  Search,
  Sparkles,
  Square,
  X,
} from "lucide-react";
import { type ReactNode, useEffect, useMemo, useState } from "react";
import { MarkdownBlock } from "../../components/Markdown";
import { Button, IconButton } from "../../components/ui/Button";
import { Badge, ConfirmDialog, EmptyState, Loading, Modal } from "../../components/ui/Panel";
import {
  type AssistantDecision,
  type AssistantTicket,
  assistantTicketAction,
  type FeedItem,
  getAssistantFeed,
  pushAssistantNow,
  sendAssistantBriefing,
} from "../../lib/api";
import {
  DECISION_FILTERS,
  type DecisionFilter,
  decisionCounts,
  decisionLine,
  decisionNeedsYou,
  filterDecisions,
  hasIdleDecisions,
  IDLE_FILTER,
  isIdleDecision,
  VERDICT_LABEL,
  verdictTone,
} from "../../lib/decisionUi";
import { baseName, fullTime, relTime } from "../../lib/format";
import { tr } from "../../lib/i18nContext";
import { useSecretaryName } from "../../lib/secretaryName";
import { openSecretaryChat, openSession, refreshAssistant } from "../../lib/sessionOps";
import { TICKET_STATUS_LABEL, TICKET_STATUS_TONE, ticketLive } from "../../lib/ticketUi";
import { toastError, toastOk } from "../../lib/toast";
import { type DeskView, useStore } from "../../store";
import { DecisionActions } from "./DecisionActions";
import { chipClass, dayLabel, hhmm, KIND_ICON, toneClass } from "./feedUi";
import { WorkFeed } from "./WorkFeed";

// ---------------------------------------------------------------------------
// 词表
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// 面板
// ---------------------------------------------------------------------------

/**
 * 「看 X 在做什么」这一栏：上面一个小切换 —— 工作记录（瀑布）/ 工单 / 判定。
 *
 * 三者是同一件事的三个视角：瀑布按时间回答「它刚才干了什么」，工单表按事回答
 * 「派出去的活现在都怎么样了」，判定按接单记录回答「它为什么接了 / 没接」。
 * 工单详情抽屉三者共用，点哪一边都能打开。
 */
export function AssistantDesk() {
  const deskTicket = useStore((s) => s.deskTicket);
  const setDeskTicket = useStore((s) => s.setDeskTicket);
  const view = useStore((s) => s.deskView);
  return (
    <div className="flex min-h-0 flex-1">
      <div className="relative flex min-h-0 min-w-0 flex-1 flex-col">
        <DeskBar />
        <MetricsStrip />
        {view === "tickets" ? (
          <TicketBoard />
        ) : view === "decisions" ? (
          <DecisionFeed />
        ) : (
          <WorkFeed />
        )}
      </div>
      {deskTicket && <TicketPanel id={deskTicket} onClose={() => setDeskTicket(null)} />}
    </div>
  );
}

/** 今天做了什么：一行数字，贴着栏头。从原来的助理总览页挪来 —— 那页已经并进这里。 */
function MetricsStrip() {
  const m = useStore((s) => s.assistant?.metrics);
  if (!m) return null;
  const rate = m.self_resolved === null ? null : `${Math.round(m.self_resolved * 100)}%`;
  return (
    <div className="mx-4 mt-2 flex shrink-0 flex-wrap items-center gap-x-2.5 gap-y-1 rounded-lg bg-card px-3 py-1.5 text-[11px] text-dim">
      <span>
        {tr("今天请示", "Asked today")}{" "}
        <strong className="font-medium tabular-nums text-ink">{m.escalations_today}</strong>
      </span>
      <span className="text-dim/40">·</span>
      <span>
        {tr("自决", "Self-decided")}{" "}
        <strong className="font-medium tabular-nums text-ink">{m.directives_today}</strong>
      </span>
      {rate && (
        <>
          <span className="text-dim/40">·</span>
          <span>
            {tr("自决率", "Self-decided rate")}{" "}
            <strong className="font-medium tabular-nums text-ink">{rate}</strong>
          </span>
        </>
      )}
      <span className="text-dim/40">·</span>
      <span>
        {tr("在办", "Open tickets")}{" "}
        <strong className="font-medium tabular-nums text-ink">{m.open_tickets}</strong>
      </span>
    </div>
  );
}

/** 这一栏的头：此刻的节奏 + 三个视角的切换 + 动作。 */
function DeskBar() {
  const name = useSecretaryName();
  const a = useStore((s) => s.assistant);
  const view = useStore((s) => s.deskView);
  const setView = useStore((s) => s.setDeskView);
  const open = (a?.escalations ?? []).filter((e) => e.status === "open").length;
  const running =
    a?.tickets.filter((t) => ["working", "verifying", "rework"].includes(t.status)).length ?? 0;
  const queued = a?.tickets.filter((t) => t.status === "queued").length ?? 0;
  const total = a?.tickets.length ?? 0;
  const needsYou = (a?.decisions ?? []).filter(decisionNeedsYou).length;
  const seg = (id: DeskView, icon: ReactNode, label: string, n?: number) => (
    <button
      type="button"
      role="tab"
      aria-selected={view === id}
      onClick={() => setView(id)}
      className={`carter-press flex items-center gap-1.5 rounded-md px-2.5 py-1 text-[12px] transition-colors ${
        view === id ? "bg-elevated font-medium text-ink shadow-soft" : "text-dim hover:text-ink"
      }`}
    >
      {icon}
      {label}
      {n !== undefined && n > 0 && <span className="tabular-nums text-[10px] text-dim">{n}</span>}
    </button>
  );
  return (
    <div className="flex shrink-0 items-center gap-3 px-4 pt-3">
      <div role="tablist" className="flex items-center gap-0.5 rounded-lg bg-ink/[0.045] p-0.5">
        {seg("feed", <Activity size={12} />, tr("工作记录", "Activity"))}
        {seg("tickets", <ListChecks size={12} />, tr("工单", "Tickets"), total)}
        {seg("decisions", <Scale size={12} />, tr("判定", "Judgements"), needsYou)}
      </div>
      <span className="flex min-w-0 items-center gap-1.5 truncate text-[11px] text-dim">
        <span
          className={`size-1.5 shrink-0 rounded-full ${running > 0 ? "animate-pulse bg-tone-blue" : "bg-dim/50"}`}
        />
        {running > 0
          ? tr(`${running} 件在做`, `${running} in progress`)
          : tr("没有在做的", "Nothing in progress")}
        {queued > 0 && tr(` · ${queued} 件排队`, ` · ${queued} queued`)}
        {open > 0 && (
          <span className="text-tone-orange">
            {tr(`· ${open} 件等你拍板`, `· ${open} waiting on you`)}
          </span>
        )}
      </span>
      <span className="ml-auto flex shrink-0 items-center gap-1">
        <button
          type="button"
          onClick={() =>
            sendAssistantBriefing()
              .then((sent) =>
                toastOk(
                  sent
                    ? tr("已经汇总到对话里了", "Summary added to the chat")
                    : tr("这段时间没有需要汇报的事", "Nothing worth reporting lately"),
                ),
              )
              .catch(toastError)
          }
          className="flex items-center gap-1 rounded-full px-2 py-1 text-[11px] text-dim transition-colors hover:bg-ink/5 hover:text-ink"
          title={tr(
            `让${name}把这段时间的工作汇总一段发到对话里`,
            `Ask ${name} to summarise recent work in the chat`,
          )}
        >
          <Megaphone size={12} />
          {tr("汇报一下", "Summarise")}
        </button>
        <button
          type="button"
          onClick={() =>
            pushAssistantNow()
              .then(() =>
                toastOk(
                  tr(
                    "让它去找了，有值得看的会推一条到对话里",
                    "It's looking; anything worth reading lands in the chat",
                  ),
                ),
              )
              .catch(toastError)
          }
          className="flex items-center gap-1 rounded-full px-2 py-1 text-[11px] text-dim transition-colors hover:bg-ink/5 hover:text-ink"
          title={tr(
            `让${name}现在去找一条值得看的推给你（需要先在设置里打开主动推送）`,
            `Ask ${name} to find one thing worth reading (turn pushes on in settings first)`,
          )}
        >
          <Sparkles size={12} />
          {tr("找一条", "Find one")}
        </button>
        <button
          type="button"
          onClick={() => void openSecretaryChat()}
          className="flex items-center gap-1 rounded-full px-2 py-1 text-[11px] text-dim transition-colors hover:bg-ink/5 hover:text-ink"
        >
          <MessageSquare size={12} />
          {tr(`和${name}说话`, `Talk to ${name}`)}
        </button>
      </span>
    </div>
  );
}

/** 工单表的分组。顺序就是重要性：要你的在最上面，收了尾的在最下面。 */
type Bucket = "attention" | "active" | "waiting" | "done";

/** 分组名与说明按界面语言取 —— 用函数而不是常量，切语言后重渲染即跟着变。 */
function buckets(): { id: Bucket; label: string; hint: string }[] {
  return [
    {
      id: "attention",
      label: tr("要留意", "Attention"),
      hint: tr(
        "等你拍板、受阻、失败、跑完没汇报",
        "Waiting on you, blocked, failed, finished without a report",
      ),
    },
    {
      id: "active",
      label: tr("在做", "In progress"),
      hint: tr("排队、进行中、核对中、返工", "Queued, working, verifying, rework"),
    },
    {
      id: "waiting",
      label: tr("在等别人", "Waiting on others"),
      hint: tr("已经回了对方，等对方的下文", "Replied; waiting for the other side"),
    },
    {
      id: "done",
      label: tr("收尾了", "Wrapped up"),
      hint: tr("做完、不用做、叫停", "Done, no action needed, stopped"),
    },
  ];
}

function bucketOf(t: AssistantTicket): Bucket {
  switch (t.status) {
    case "needs_user":
    case "needs_decision":
    case "blocked":
    case "failed":
    case "unreported":
      return "attention";
    case "queued":
    case "working":
    case "verifying":
    case "rework":
      return "active";
    case "waiting":
      return "waiting";
    default:
      // ready 也算收尾：结果已经交了，由完成汇报告诉你。
      return "done";
  }
}

const RUNNING: AssistantTicket["status"][] = ["working", "verifying", "rework"];

function TicketBoard() {
  const tickets = useStore((s) => s.assistant?.tickets ?? EMPTY_TICKETS);
  const active = useStore((s) => s.deskTicket);
  const setActive = useStore((s) => s.setDeskTicket);
  const [bucket, setBucket] = useState<Bucket | "all">("all");
  const [q, setQ] = useState("");
  // 叫停的确认放在板一级：行上只传一个回调，不必每行挂一个弹层。
  const [closing, setClosing] = useState<AssistantTicket | null>(null);
  const [stopping, setStopping] = useState(false);

  const stop = (t: AssistantTicket) => {
    setStopping(true);
    assistantTicketAction(t.id, { type: "stop" })
      .then(() => {
        toastOk(
          tr(
            `已叫停 #${t.number} · 有新事件还会唤醒它`,
            `Stopped #${t.number} · new events will wake it again`,
          ),
        );
        setClosing(null);
      })
      .catch(toastError)
      .finally(() => setStopping(false));
  };

  const grouped = useMemo(() => {
    const needle = q.trim().toLowerCase();
    const hit = (t: AssistantTicket) =>
      !needle ||
      `#${t.number} ${t.title} ${t.task} ${t.cwd} ${t.source_name}`.toLowerCase().includes(needle);
    const by: Record<Bucket, AssistantTicket[]> = {
      attention: [],
      active: [],
      waiting: [],
      done: [],
    };
    for (const t of tickets) if (hit(t)) by[bucketOf(t)].push(t);
    for (const k of Object.keys(by) as Bucket[]) by[k].sort((x, y) => y.updated_at - x.updated_at);
    return by;
  }, [tickets, q]);

  const BUCKETS = buckets();
  const counts = Object.fromEntries(BUCKETS.map((b) => [b.id, grouped[b.id].length])) as Record<
    Bucket,
    number
  >;
  const total = BUCKETS.reduce((n, b) => n + counts[b.id], 0);
  const shown = bucket === "all" ? BUCKETS : BUCKETS.filter((b) => b.id === bucket);

  return (
    <>
      <div className="flex shrink-0 items-center gap-1 overflow-x-auto px-4 py-2 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden">
        {[
          { id: "all" as const, label: tr("全部", "All"), n: total },
          ...BUCKETS.map((b) => ({ id: b.id, label: b.label, n: counts[b.id] })),
        ].map((f) => {
          const on = bucket === f.id;
          return (
            <button
              key={f.id}
              type="button"
              aria-pressed={on}
              onClick={() => setBucket(f.id)}
              className={`carter-press flex shrink-0 items-center gap-1 rounded-full px-2.5 py-1 text-[11px] transition-colors ${
                on
                  ? "bg-ink text-[var(--accent-contrast)]"
                  : "bg-ink/[0.045] text-dim hover:bg-ink/[0.08] hover:text-ink"
              }`}
            >
              {f.label}
              {f.n > 0 && (
                <span className={`tabular-nums ${on ? "opacity-70" : "text-dim/70"}`}>{f.n}</span>
              )}
            </button>
          );
        })}
        <label className="ml-auto flex shrink-0 items-center gap-1.5 rounded-full bg-ink/[0.045] px-2.5 py-1 text-[11px] text-dim focus-within:ring-1 focus-within:ring-edge-strong">
          <Search size={11} className="shrink-0" />
          <input
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder={tr("找工单：编号、标题、目录", "Find tickets: number, title, directory")}
            className="w-44 bg-transparent text-ink outline-none placeholder:text-dim/70"
          />
        </label>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto">
        <div className="mx-auto max-w-3xl px-6 pb-16 pt-1">
          {total === 0 ? (
            <EmptyState
              icon={<ListChecks size={20} />}
              title={
                q
                  ? tr("没有找到", "Nothing found")
                  : tr("还没有派出过工单", "No tickets dispatched yet")
              }
            >
              {q
                ? tr("换个关键词试试。", "Try another keyword.")
                : tr(
                    "交代一件要动手的事，派出去的每一张单子都会列在这里。",
                    "Hand over something that needs doing; every ticket dispatched is listed here.",
                  )}
            </EmptyState>
          ) : (
            shown.map((b) =>
              grouped[b.id].length === 0 ? null : (
                <section key={b.id} className="mb-5">
                  <div className="sticky top-0 z-10 -mx-2 mb-1.5 flex items-baseline gap-2 bg-base/85 px-2 py-1.5 backdrop-blur">
                    <span className="text-[12px] font-medium text-ink">{b.label}</span>
                    <span className="tabular-nums text-[11px] text-dim">
                      {grouped[b.id].length}
                    </span>
                    <span className="truncate text-[11px] text-dim/70">{b.hint}</span>
                  </div>
                  <div className="overflow-hidden rounded-xl bg-card/60 ring-1 ring-edge">
                    {grouped[b.id].map((t, i) => (
                      <TicketRow
                        key={t.id}
                        t={t}
                        first={i === 0}
                        selected={t.id === active}
                        onOpen={() => setActive(t.id)}
                        onStop={() => setClosing(t)}
                      />
                    ))}
                  </div>
                </section>
              ),
            )
          )}
        </div>
      </div>
      {closing && (
        <ConfirmDialog
          title={tr(
            `叫停 #${closing.number} ${closing.title}`,
            `Stop #${closing.number} ${closing.title}`,
          )}
          danger
          confirmLabel={tr("叫停", "Stop")}
          busy={stopping}
          message={tr(
            "正在跑的这一轮会被打断。之后同一来源再有相关事件，这张工单还会被唤醒；要彻底不再管，把它标成「已完成」。",
            "The running turn is interrupted. A later event from the same source wakes the ticket again; mark it done to stop watching entirely.",
          )}
          onCancel={() => setClosing(null)}
          onConfirm={() => stop(closing)}
        />
      )}
    </>
  );
}

const EMPTY_TICKETS: AssistantTicket[] = [];

/** 一张工单一行：状态点、编号与标题、最近一句、在哪做、多久前。 */
function TicketRow({
  t,
  first,
  selected,
  onOpen,
  onStop,
}: {
  t: AssistantTicket;
  first: boolean;
  selected: boolean;
  onOpen: () => void;
  onStop: () => void;
}) {
  const tone = TICKET_STATUS_TONE[t.status];
  const running = RUNNING.includes(t.status);
  // 第二行讲的是「它现在这件事里的状态」：要你回答的问句、它的结论、或者起因。
  // **不拿 task 兜底** —— 那是交给执行会话的原始任务书（规则正文 + 事件原文），
  // 老板看它没有任何信息量。
  const line = (t.question ?? t.summary ?? t.why ?? "").split("\n")[0];
  // 取出来单独存一份：闭包里拿 `t.session_id` 时类型收窄会丢，得再断言一次。
  const sessionId = t.session_id;
  const dot =
    tone === "blue"
      ? "bg-tone-blue"
      : tone === "green"
        ? "bg-tone-green"
        : tone === "orange"
          ? "bg-tone-orange"
          : tone === "violet"
            ? "bg-tone-violet"
            : tone === "pink"
              ? "bg-tone-pink"
              : "bg-dim/50";
  return (
    // 行不是一整块 <button>：右边还要放一个「进执行对话」的按钮，而按钮不能套按钮。
    // 于是拆成「可点开抽屉的正文」+「右侧的常驻动作」两块，底色与分隔线挂在外层，
    // 悬停时整行一起变 —— 视觉上与一行没有区别。
    <div
      className={`group flex w-full items-stretch transition-colors ${
        first ? "" : "border-t border-edge/70"
      } ${selected ? "bg-tone-blue/[0.07]" : "hover:bg-ink/[0.03]"}`}
    >
      <button
        type="button"
        onClick={onOpen}
        aria-label={tr(`打开工单 #${t.number} ${t.title}`, `Open ticket #${t.number} ${t.title}`)}
        className="flex min-w-0 flex-1 items-start gap-3 px-3.5 py-2.5 text-left"
      >
        <span className="relative mt-1.5 flex size-2 shrink-0">
          {running && (
            <span className={`absolute inset-0 animate-ping rounded-full opacity-50 ${dot}`} />
          )}
          <span className={`relative size-2 rounded-full ${dot}`} />
        </span>
        <span className="min-w-0 flex-1">
          <span className="flex items-center gap-2">
            <span className="shrink-0 tabular-nums text-[11px] text-dim">#{t.number}</span>
            <span className="min-w-0 truncate text-[13px] font-medium text-ink">{t.title}</span>
            <Badge tone={tone}>{TICKET_STATUS_LABEL[t.status]}</Badge>
          </span>
          {line && <span className="mt-0.5 block truncate text-[12px] text-ink/70">{line}</span>}
          <span className="mt-1 flex items-center gap-2 text-[10px] text-dim">
            <span className="mono max-w-[18rem] truncate" title={t.cwd}>
              {baseName(t.cwd) || t.cwd}
            </span>
            {t.source_name && (
              <>
                <span className="text-dim/40">·</span>
                <span className="truncate">{t.source_name}</span>
              </>
            )}
            <span className="text-dim/40">·</span>
            <span className="shrink-0">
              {tr(`第 ${Math.max(t.runs, 1)} 次`, `Run ${Math.max(t.runs, 1)}`)}
            </span>
          </span>
        </span>
        <span
          className="mt-0.5 flex shrink-0 items-center gap-1 text-[11px] text-dim"
          title={fullTime(t.updated_at)}
        >
          {relTime(t.updated_at)}
          <ChevronRight size={12} className="text-dim/40 transition-colors group-hover:text-ink" />
        </span>
      </button>
      {/* 行内动作：进执行对话 + 叫停。位置常驻、静止时只留一点存在感，悬停整行才亮 ——
          这两件都是高频操作，藏进悬停里等于让老板每次先摸索一遍。 */}
      {(sessionId || ticketLive(t.status)) && (
        <span className="flex shrink-0 items-start gap-0.5 pt-2 pr-2">
          {ticketLive(t.status) && (
            <IconButton
              title={tr(
                "关闭工单（叫停；同一来源再来事件会再唤醒它）",
                "Close the ticket (stops it; a new event from the same source wakes it)",
              )}
              aria-label={tr("关闭工单", "Close ticket")}
              onClick={onStop}
              className="opacity-60 transition-opacity group-focus-within:opacity-100 group-hover:opacity-100"
            >
              <Square size={12} />
            </IconButton>
          )}
          {sessionId && (
            <IconButton
              title={tr("进执行对话", "Open execution chat")}
              aria-label={tr("进执行对话", "Open execution chat")}
              onClick={() => void openSession(sessionId)}
              className="opacity-60 transition-opacity group-focus-within:opacity-100 group-hover:opacity-100"
            >
              <MessageSquare size={12} />
            </IconButton>
          )}
        </span>
      )}
    </div>
  );
}

// ---------------------------------------------------------------------------
// 判定：秘书每一次「接不接」的记录
// ---------------------------------------------------------------------------

const EMPTY_DECISIONS: AssistantDecision[] = [];

/**
 * 「判定」视角：观察源每来一批事件，秘书怎么判的、为什么。
 *
 * 这条信息以前只在工单抽屉的「来龙去脉」最底下、或助理页最底部折叠的
 * 「最近的判定」里。老板每天要问的恰是「它为什么接了 / 没接」，所以单独给一栏。
 */
function DecisionFeed() {
  const a = useStore((s) => s.assistant);
  const setDeskTicket = useStore((s) => s.setDeskTicket);
  const [filter, setFilter] = useState<DecisionFilter>("all");
  const [q, setQ] = useState("");
  const [loaded, setLoaded] = useState(false);

  useEffect(() => {
    refreshAssistant().finally(() => setLoaded(true));
  }, []);

  const decisions = a?.decisions ?? EMPTY_DECISIONS;
  const counts = useMemo(() => decisionCounts(decisions), [decisions]);
  const shown = useMemo(() => filterDecisions(decisions, filter, q), [decisions, filter, q]);
  const filters = hasIdleDecisions(decisions)
    ? [...DECISION_FILTERS, IDLE_FILTER]
    : DECISION_FILTERS;

  return (
    <>
      <div className="flex shrink-0 items-center gap-1 overflow-x-auto px-4 py-2 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden">
        {filters.map((f) => {
          const on = filter === f.id;
          const n = counts[f.id];
          return (
            <button
              key={f.id}
              type="button"
              aria-pressed={on}
              onClick={() => setFilter(f.id)}
              className={`carter-press flex shrink-0 items-center gap-1 rounded-full px-2.5 py-1 text-[11px] transition-colors ${
                on
                  ? "bg-ink text-[var(--accent-contrast)]"
                  : "bg-ink/[0.045] text-dim hover:bg-ink/[0.08] hover:text-ink"
              }`}
            >
              {f.label}
              {n > 0 && (
                <span className={`tabular-nums ${on ? "opacity-70" : "text-dim/70"}`}>{n}</span>
              )}
            </button>
          );
        })}
        <label className="ml-auto flex shrink-0 items-center gap-1.5 rounded-full bg-ink/[0.045] px-2.5 py-1 text-[11px] text-dim focus-within:ring-1 focus-within:ring-edge-strong">
          <Search size={11} className="shrink-0" />
          <input
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder={tr("找判定：事件、来源、理由", "Find judgements: event, source, reason")}
            className="w-44 bg-transparent text-ink outline-none placeholder:text-dim/70"
          />
        </label>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto">
        <div className="mx-auto max-w-3xl px-6 pb-16 pt-1">
          {!a && !loaded ? (
            <Loading />
          ) : shown.length === 0 ? (
            <EmptyState
              icon={<Scale size={20} />}
              title={
                q ? tr("没有找到", "Nothing found") : tr("还没有判定记录", "No judgements yet")
              }
            >
              {q
                ? tr("换个关键词试试。", "Try another keyword.")
                : tr(
                    "观察源有新动静时，它会在这里判断：接不接、要不要送进已有工单。",
                    "When a source has news, the call on whether to accept it or attach it to an existing ticket shows up here.",
                  )}
            </EmptyState>
          ) : (
            <DecisionList items={shown} onTicket={setDeskTicket} />
          )}
        </div>
      </div>
    </>
  );
}

function DecisionList({
  items,
  onTicket,
}: {
  items: AssistantDecision[];
  onTicket: (id: string) => void;
}) {
  const rows: ReactNode[] = [];
  let day = "";
  for (const d of items) {
    const label = dayLabel(d.at);
    if (label !== day) {
      day = label;
      rows.push(
        <div
          key={`d-${d.id}`}
          className="sticky top-0 z-10 -mx-2 mb-1 mt-4 flex items-center gap-2 bg-base/85 px-2 py-1.5 text-[11px] font-medium text-dim backdrop-blur first:mt-0"
        >
          {label}
          <span className="h-px flex-1 bg-edge" />
        </div>,
      );
    }
    rows.push(<DecisionEntry key={d.id} d={d} onTicket={onTicket} />);
  }
  return <div className="relative">{rows}</div>;
}

/** 一条判定：判成什么、针对哪条事件、为什么、连到哪张单。 */
function DecisionEntry({ d, onTicket }: { d: AssistantDecision; onTicket: (id: string) => void }) {
  const [open, setOpen] = useState(false);
  const ticket = useStore((s) =>
    d.ticket_id ? s.assistant?.tickets.find((t) => t.id === d.ticket_id) : undefined,
  );
  const line = decisionLine(d);
  const many = d.events.length > 1;
  const reason = d.reason.trim();
  const long = reason.length > 90 || reason.split("\n").length > 2;
  return (
    <div className="flex gap-3">
      <span
        className="w-10 shrink-0 pt-2 text-right text-[10px] tabular-nums text-dim/70"
        title={fullTime(d.at)}
      >
        {hhmm(d.at)}
      </span>
      <div
        className={`mb-1.5 min-w-0 flex-1 rounded-lg px-3 py-2 transition-colors ${
          d.dismissed ? "opacity-55" : ""
        } ${isIdleDecision(d) ? "bg-card/40" : "bg-card/60 hover:bg-card"}`}
      >
        <div className="flex min-w-0 items-center gap-2">
          <Badge tone={verdictTone(d.verdict)}>{VERDICT_LABEL[d.verdict]}</Badge>
          {d.dismissed && (
            <span className="shrink-0 text-[10px] text-dim">{tr("已划掉", "Dismissed")}</span>
          )}
          <span
            className="min-w-0 flex-1 truncate text-[12px] text-ink/85"
            title={d.events.join("\n")}
          >
            {line}
          </span>
          {many && (
            <span className="shrink-0 text-[10px] text-dim">
              {tr(`等 ${d.events.length} 条`, `${d.events.length} events`)}
            </span>
          )}
          <DecisionActions d={d} onOpenTicket={onTicket} />
        </div>
        <div className="mt-1 flex flex-wrap items-center gap-x-1.5 text-[11px] text-dim">
          <span className="truncate">
            {tr(`来源「${d.source_name}」`, `Source "${d.source_name}"`)}
          </span>
          {d.rule && (
            <>
              <span className="text-dim/40">·</span>
              <span className="truncate">{tr(`规则「${d.rule}」`, `Rule "${d.rule}"`)}</span>
            </>
          )}
          {d.ticket_id && (
            <>
              <span className="text-dim/40">·</span>
              {ticket ? (
                <button
                  type="button"
                  onClick={() => d.ticket_id && onTicket(d.ticket_id)}
                  className="max-w-[16rem] truncate rounded px-1 text-tone-violet hover:bg-ink/5 hover:text-ink"
                  title={tr(
                    `看 #${ticket.number} ${ticket.title} 的来龙去脉`,
                    `See the background of #${ticket.number} ${ticket.title}`,
                  )}
                >
                  #{ticket.number} {ticket.title} ›
                </button>
              ) : (
                <span>{tr("工单已清理", "Ticket cleaned up")}</span>
              )}
            </>
          )}
        </div>
        {reason && (
          <>
            <div
              className={`mt-1 whitespace-pre-wrap break-words text-[12px] leading-relaxed text-ink/75 ${
                long && !open ? "line-clamp-2" : ""
              }`}
            >
              {reason}
            </div>
            {long && (
              <button
                type="button"
                onClick={() => setOpen((o) => !o)}
                className="mt-0.5 text-[11px] text-dim hover:text-ink"
              >
                {open ? tr("收起", "Collapse") : tr("展开全部", "Expand all")}
              </button>
            )}
          </>
        )}
      </div>
    </div>
  );
}

// ---------------------------------------------------------------------------

function TicketPanel({ id, onClose }: { id: string; onClose: () => void }) {
  const name = useSecretaryName();
  const t: AssistantTicket | undefined = useStore((s) =>
    s.assistant?.tickets.find((x) => x.id === id),
  );
  const [items, setItems] = useState<FeedItem[] | null>(null);
  const [full, setFull] = useState(false);
  const feedLen = useStore((s) => s.feed.length);

  // biome-ignore lint/correctness/useExhaustiveDependencies: 工作流有新条目时重拉
  useEffect(() => {
    getAssistantFeed({ ticket: id, limit: 200 }).then(setItems).catch(toastError);
  }, [id, feedLen]);

  const evidence = t?.evidence;
  const checksOk = evidence?.checks.filter((c) => c.ok).length ?? 0;

  return (
    <aside className="flex w-[min(400px,45%)] shrink-0 flex-col border-l border-edge bg-sidebar">
      <div className="flex h-11 shrink-0 items-center gap-2 border-b border-edge px-3">
        <span className="flex size-6 shrink-0 items-center justify-center rounded-md bg-tone-violet/10 text-tone-violet">
          <ListChecks size={13} />
        </span>
        <span className="min-w-0 truncate text-[13px] font-semibold">
          {t ? `#${t.number} ${t.title}` : tr("工单", "Ticket")}
        </span>
        {t && <Badge tone={TICKET_STATUS_TONE[t.status]}>{TICKET_STATUS_LABEL[t.status]}</Badge>}
        <IconButton title={tr("关闭", "Close")} className="ml-auto" onClick={onClose}>
          <X size={13} />
        </IconButton>
      </div>
      <div className="min-h-0 flex-1 space-y-4 overflow-y-auto px-4 py-4">
        {t ? (
          <>
            <section className="space-y-2 text-[12px]">
              <div className="flex flex-wrap items-center gap-1.5 text-[11px] text-dim">
                <span className="mono max-w-full truncate" title={t.cwd}>
                  {t.cwd}
                </span>
                <span>·</span>
                <span>{tr(`第 ${t.runs} 次开工`, `Run ${t.runs}`)}</span>
                <span>·</span>
                <span>
                  {tr(`${relTime(t.updated_at)}更新`, `updated ${relTime(t.updated_at)}`)}
                </span>
              </div>
              <p className="whitespace-pre-wrap break-words leading-relaxed text-ink">
                {t.why || t.question || t.summary || t.title}
              </p>
              {(t.acceptance ?? []).length > 0 && (
                <div>
                  <div className="mb-1 text-[11px] font-medium text-dim">
                    {tr("验收标准", "Acceptance criteria")}
                  </div>
                  <ul className="space-y-0.5">
                    {(t.acceptance ?? []).map((x) => (
                      <li key={x} className="flex gap-1.5 leading-relaxed">
                        <ListChecks size={11} className="mt-1 shrink-0 text-dim" />
                        <span>{x}</span>
                      </li>
                    ))}
                  </ul>
                </div>
              )}
              {/* 原始任务书是写给执行会话的（规则正文 + 事件原文），不是给老板看的。
                  需要核对「它到底被交代了什么」时再展开，默认折起来。 */}
              <details className="group">
                <summary className="cursor-pointer select-none text-[11px] text-dim hover:text-ink">
                  {tr("原始任务书", "Raw assignment")}
                </summary>
                <p className="mt-1 whitespace-pre-wrap break-words rounded-lg bg-card px-3 py-2 text-[11px] leading-relaxed text-ink/70">
                  {t.task}
                </p>
              </details>
            </section>
            {t.summary && (
              <section>
                <div className="mb-1 text-[11px] font-medium text-dim">
                  {tr("最近一次汇报", "Latest report")}
                </div>
                <p className="whitespace-pre-wrap break-words rounded-lg bg-card px-3 py-2 text-[12px] leading-relaxed">
                  {t.summary}
                </p>
              </section>
            )}
            {evidence && (
              <section>
                <div className="mb-1 text-[11px] font-medium text-dim">
                  {tr("核对过的证据", "Verified evidence")}
                </div>
                <div className="space-y-1 text-[11px]">
                  {evidence.checks.length > 0 && (
                    <div className="flex items-center gap-1.5">
                      <BadgeCheck
                        size={12}
                        className={
                          checksOk === evidence.checks.length
                            ? "text-tone-green"
                            : "text-tone-orange"
                        }
                      />
                      {tr(
                        `${checksOk}/${evidence.checks.length} 条检查通过`,
                        `${checksOk}/${evidence.checks.length} checks passed`,
                      )}
                    </div>
                  )}
                  {evidence.changes.length > 0 && (
                    <div className="text-dim">
                      {tr(
                        `改了 ${evidence.changes.length} 个文件`,
                        `${evidence.changes.length} files changed`,
                      )}
                    </div>
                  )}
                  {evidence.note && <div className="text-dim">{evidence.note}</div>}
                </div>
              </section>
            )}
            {t.session_id && (
              <div className="flex gap-2">
                <Button
                  size="sm"
                  variant="secondary"
                  className="flex-1"
                  title={tr(
                    `进入这张工单的执行对话，可以直接给它交代；你说的话会同步给${name}`,
                    `Open this ticket's execution chat and brief it directly; what you say is shared with ${name}`,
                  )}
                  onClick={() => t.session_id && openSession(t.session_id)}
                >
                  <MessageSquare size={12} />
                  {tr("进执行对话（可直接交代）", "Execution chat (you can brief it)")}
                </Button>
                <Button size="sm" variant="ghost" onClick={() => setFull(true)}>
                  {tr("全屏", "Full screen")}
                </Button>
              </div>
            )}
          </>
        ) : (
          <div className="text-[12px] text-dim">
            {tr(
              "这张工单已经被清理，只剩下工作记录。",
              "This ticket was cleaned up; only its activity record remains.",
            )}
          </div>
        )}
        <section>
          <div className="mb-1.5 text-[11px] font-medium text-dim">
            {tr("来龙去脉", "Background")}
          </div>
          {!items ? (
            <Loading />
          ) : items.length === 0 ? (
            <div className="text-[12px] text-dim">{tr("没有记录。", "No records.")}</div>
          ) : (
            <div className="relative space-y-1.5 border-l border-edge pl-3">
              {items.map((x) => {
                const Icon = KIND_ICON[x.kind] ?? Bell;
                return (
                  <div key={x.id} className="relative text-[11px]">
                    <span
                      className={`absolute -left-[18px] top-1 flex size-3.5 items-center justify-center rounded-full ring-1 ${chipClass(x)}`}
                    >
                      <Icon size={8} />
                    </span>
                    <div className="flex items-center gap-1.5">
                      <span className={`min-w-0 truncate font-medium ${toneClass(x)}`}>
                        {x.title}
                      </span>
                      <span
                        className="ml-auto shrink-0 tabular-nums text-dim/70"
                        title={fullTime(x.at)}
                      >
                        {hhmm(x.at)}
                      </span>
                    </div>
                    {x.body && (
                      <div className="mt-0.5 line-clamp-3 whitespace-pre-wrap break-words leading-relaxed text-ink/70">
                        {x.body}
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </section>
      </div>
      {full && t && (
        <Modal title={`#${t.number} ${t.title}`} onClose={() => setFull(false)} width={720}>
          <div className="space-y-3 text-[13px]">
            {t.why && <p className="whitespace-pre-wrap break-words leading-relaxed">{t.why}</p>}
            {t.summary && (
              <div>
                <div className="mb-1 text-[11px] font-medium text-dim">
                  {tr("它报的结果", "What it reported")}
                </div>
                <MarkdownBlock text={t.summary} />
              </div>
            )}
            <details>
              <summary className="cursor-pointer select-none text-[11px] text-dim hover:text-ink">
                {tr("原始任务书", "Raw assignment")}
              </summary>
              <p className="mt-1 whitespace-pre-wrap break-words text-[12px] leading-relaxed text-ink/70">
                {t.task}
              </p>
            </details>
          </div>
        </Modal>
      )}
    </aside>
  );
}
