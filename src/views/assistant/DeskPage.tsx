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
  ArrowDown,
  BadgeCheck,
  Bell,
  Bot,
  ChevronRight,
  ChevronUp,
  ClipboardCheck,
  Gavel,
  HandHelping,
  Inbox,
  ListChecks,
  Mail,
  Megaphone,
  MessageSquare,
  Radar,
  Search,
  Send,
  ShieldAlert,
  Sparkles,
  TriangleAlert,
  User,
  X,
} from "lucide-react";
import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { MarkdownBlock } from "../../components/chat/secretary";
import { Button, IconButton } from "../../components/ui/Button";
import { Badge, EmptyState, Loading, Modal } from "../../components/ui/Panel";
import {
  type AssistantTicket,
  type FeedActor,
  type FeedItem,
  type FeedKind,
  getAssistantFeed,
  sendAssistantBriefing,
} from "../../lib/api";
import { baseName, fullTime, relTime } from "../../lib/format";
import { useSecretaryName } from "../../lib/secretaryName";
import { openSecretaryChat, openSession, refreshAssistant } from "../../lib/sessionOps";
import { TICKET_STATUS_LABEL, TICKET_STATUS_TONE } from "../../lib/ticketUi";
import { toastError, toastOk } from "../../lib/toast";
import { useStore } from "../../store";

// ---------------------------------------------------------------------------
// 词表
// ---------------------------------------------------------------------------

const KIND_ICON: Record<FeedKind, typeof Bot> = {
  brief: User,
  intake: Radar,
  dispatch: Send,
  report: Inbox,
  letter: Mail,
  verify: ClipboardCheck,
  directive: Gavel,
  proposal: Sparkles,
  escalation: HandHelping,
  answer: BadgeCheck,
  close: ListChecks,
  action: ShieldAlert,
  alert: TriangleAlert,
  briefing: Megaphone,
};

const ACTOR_LABEL: Record<FeedActor, string> = {
  boss: "你",
  // 秘书一项在渲染时换成用户起的名字（见 `actorLabel`）。
  secretary: "",
  worker: "工单",
  system: "系统",
};

/** 筛选：老板最关心的几类放前面。 */
type Filter = "all" | "decided" | "asked" | "dispatch" | "report" | "alert";

const FILTERS: { id: Filter; label: string; kinds: FeedKind[] | null }[] = [
  { id: "all", label: "全部", kinds: null },
  { id: "decided", label: "替你拍板", kinds: ["directive", "proposal"] },
  { id: "asked", label: "向你请示", kinds: ["escalation", "answer"] },
  { id: "dispatch", label: "派活", kinds: ["dispatch", "intake", "brief"] },
  { id: "report", label: "工单汇报", kinds: ["report", "letter", "verify", "close"] },
  { id: "alert", label: "出岔子", kinds: ["alert", "action"] },
];

function toneClass(item: FeedItem): string {
  if (item.tone === "error") return "text-danger";
  if (item.tone === "warn") return "text-tone-orange";
  if (item.tone === "ok") return "text-tone-green";
  if (item.actor === "secretary") return "text-tone-blue";
  if (item.actor === "boss") return "text-tone-violet";
  return "text-dim";
}

/** 时间线圆点的底色：秘书的事用蓝色，工单的事安静，异常才上色。 */
function chipClass(item: FeedItem): string {
  if (item.tone === "error") return "bg-danger/10 text-danger ring-danger/25";
  if (item.tone === "warn") return "bg-tone-orange/10 text-tone-orange ring-tone-orange/25";
  if (item.tone === "ok") return "bg-tone-green/10 text-tone-green ring-tone-green/25";
  if (item.actor === "secretary") return "bg-tone-blue/[0.08] text-tone-blue ring-tone-blue/20";
  if (item.actor === "boss") return "bg-tone-violet/10 text-tone-violet ring-tone-violet/25";
  return "bg-card text-dim ring-edge";
}

function dayLabel(ms: number): string {
  const d = new Date(ms);
  const today = new Date();
  const y = new Date();
  y.setDate(today.getDate() - 1);
  const same = (a: Date, b: Date) =>
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate();
  if (same(d, today)) return "今天";
  if (same(d, y)) return "昨天";
  return `${d.getMonth() + 1} 月 ${d.getDate()} 日`;
}

function hhmm(ms: number): string {
  const d = new Date(ms);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

// ---------------------------------------------------------------------------
// 面板
// ---------------------------------------------------------------------------

const PAGE = 200;

/**
 * 「看 X 在做什么」这一栏：上面一个小切换 —— 工作记录（瀑布）/ 工单（全部派出去的单子）。
 *
 * 两者是同一件事的两个视角：瀑布按时间回答「它刚才干了什么」，工单表按事回答
 * 「派出去的活现在都怎么样了」。工单详情抽屉两边共用，点哪一边都能打开。
 */
export function AssistantDesk() {
  const deskTicket = useStore((s) => s.deskTicket);
  const setDeskTicket = useStore((s) => s.setDeskTicket);
  const view = useStore((s) => s.deskView);
  return (
    <div className="flex min-h-0 flex-1">
      <div className="relative flex min-h-0 min-w-0 flex-1 flex-col">
        <DeskBar />
        {view === "tickets" ? <TicketBoard /> : <WorkFeed />}
      </div>
      {deskTicket && <TicketPanel id={deskTicket} onClose={() => setDeskTicket(null)} />}
    </div>
  );
}

/** 这一栏的头：此刻的节奏 + 两个视角的切换 + 动作。 */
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
        {seg("feed", <Activity size={12} />, "工作记录")}
        {seg("tickets", <ListChecks size={12} />, "工单", total)}
      </div>
      <span className="flex min-w-0 items-center gap-1.5 truncate text-[11px] text-dim">
        <span
          className={`size-1.5 shrink-0 rounded-full ${running > 0 ? "animate-pulse bg-tone-blue" : "bg-dim/50"}`}
        />
        {running > 0 ? `${running} 件在做` : "没有在做的"}
        {queued > 0 && ` · ${queued} 件排队`}
        {open > 0 && <span className="text-tone-orange">· {open} 件等你拍板</span>}
      </span>
      <span className="ml-auto flex shrink-0 items-center gap-1">
        <button
          type="button"
          onClick={() =>
            sendAssistantBriefing()
              .then((sent) => toastOk(sent ? "已经汇总到对话里了" : "这段时间没有需要汇报的事"))
              .catch(toastError)
          }
          className="flex items-center gap-1 rounded-full px-2 py-1 text-[11px] text-dim transition-colors hover:bg-ink/5 hover:text-ink"
          title={`让${name}把这段时间的工作汇总一段发到对话里`}
        >
          <Megaphone size={12} />
          汇报一下
        </button>
        <button
          type="button"
          onClick={() => void openSecretaryChat()}
          className="flex items-center gap-1 rounded-full px-2 py-1 text-[11px] text-dim transition-colors hover:bg-ink/5 hover:text-ink"
        >
          <MessageSquare size={12} />和{name}说话
        </button>
      </span>
    </div>
  );
}

/** 工作记录：按时间的瀑布。 */
function WorkFeed() {
  const name = useSecretaryName();
  const feed = useStore((s) => s.feed);
  const setFeed = useStore((s) => s.setFeed);
  const prependFeed = useStore((s) => s.prependFeed);
  const deskTicket = useStore((s) => s.deskTicket);
  const setDeskTicket = useStore((s) => s.setDeskTicket);
  const [loaded, setLoaded] = useState(false);
  const [more, setMore] = useState(true);
  const [filter, setFilter] = useState<Filter>("all");
  const scroller = useRef<HTMLDivElement>(null);
  // 「跟着最新走」。进来时、切筛选时、有新的一条时都回到最底下；人往上翻就停。
  const stick = useRef(true);
  const [away, setAway] = useState(false);

  /**
   * 滚到最底下。
   *
   * 内容异步来，折行与排版落地后总高还会变，所以不能只设一次
   * `scrollTop = scrollHeight` —— 那时量到的是「还没排完」的高度，人一进来会停在半截。
   * 调用方负责在之后补一次（见下面那个 effect）。
   */
  const toLatest = (smooth = false) => {
    const el = scroller.current;
    if (!el) return;
    el.scrollTo({ top: el.scrollHeight, behavior: smooth ? "smooth" : "auto" });
    setAway(false);
  };

  useEffect(() => {
    void refreshAssistant();
    getAssistantFeed({ limit: PAGE })
      .then((items) => {
        setFeed(items);
        setMore(items.length >= PAGE);
      })
      .catch(toastError)
      .finally(() => setLoaded(true));
  }, [setFeed]);

  const shown = useMemo(() => {
    const kinds = FILTERS.find((f) => f.id === filter)?.kinds;
    return kinds ? feed.filter((x) => kinds.includes(x.kind)) : feed;
  }, [feed, filter]);

  // 进来、切换筛选、来新条：停在最新。人往上翻着看的时候（stick = false）不打扰。
  // biome-ignore lint/correctness/useExhaustiveDependencies: 只在条数与筛选变化时定位，正文不读
  useEffect(() => {
    if (!stick.current) {
      setAway(true);
      return;
    }
    toLatest();
    // 两帧之后再补一次：首屏内容是异步来的，排版落地后总高还会变。
    let inner = 0;
    const outer = requestAnimationFrame(() => {
      if (stick.current) toLatest();
      inner = requestAnimationFrame(() => {
        if (stick.current) toLatest();
      });
    });
    return () => {
      cancelAnimationFrame(outer);
      cancelAnimationFrame(inner);
    };
  }, [shown.length, filter, loaded]);

  const loadOlder = () => {
    const first = feed[0];
    if (!first) return;
    const el = scroller.current;
    const before = el ? el.scrollHeight - el.scrollTop : 0;
    getAssistantFeed({ limit: PAGE, before: first.at })
      .then((items) => {
        prependFeed(items);
        setMore(items.length >= PAGE);
        requestAnimationFrame(() => {
          if (el) el.scrollTop = el.scrollHeight - before;
        });
      })
      .catch(toastError);
  };

  const counts = useMemo(() => {
    const by = (kinds: FeedKind[]) => feed.filter((x) => kinds.includes(x.kind)).length;
    return {
      all: feed.length,
      decided: by(["directive", "proposal"]),
      asked: by(["escalation"]),
      dispatch: by(["dispatch", "intake", "brief"]),
      report: by(["report", "letter", "verify", "close"]),
      alert: by(["alert", "action"]),
    } as Record<Filter, number>;
  }, [feed]);

  return (
    <>
      {/* 筛选：做成一条能横扫的胶囊行，数量跟着走。 */}
      <div className="flex shrink-0 items-center gap-1 overflow-x-auto px-4 py-2 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden">
        {FILTERS.map((f) => {
          const on = filter === f.id;
          const n = counts[f.id];
          return (
            <button
              key={f.id}
              type="button"
              onClick={() => {
                stick.current = true;
                setFilter(f.id);
              }}
              aria-pressed={on}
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
      </div>

      <div
        ref={scroller}
        onScroll={(e) => {
          const el = e.currentTarget;
          stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80;
          setAway(!stick.current);
        }}
        className="min-h-0 flex-1 overflow-y-auto"
      >
        <div className="mx-auto max-w-3xl px-6 pb-16 pt-1">
          {!loaded ? (
            <Loading />
          ) : shown.length === 0 ? (
            <EmptyState icon={<Bot size={20} />} title="这里还空着">
              在「和{name}说话」里交代一件事，或者配好观察源；它开始干活后，每一步都会落到这里。
            </EmptyState>
          ) : (
            <>
              {more && filter === "all" && (
                <div className="mb-2 flex justify-center">
                  <Button size="sm" variant="ghost" onClick={loadOlder}>
                    <ChevronUp size={12} />
                    更早的记录
                  </Button>
                </div>
              )}
              <Waterfall items={shown} active={deskTicket} onTicket={setDeskTicket} />
            </>
          )}
        </div>
      </div>
      {away && shown.length > 0 && (
        <div className="pointer-events-none absolute inset-x-0 bottom-4 flex justify-center">
          <button
            type="button"
            onClick={() => {
              stick.current = true;
              toLatest(true);
            }}
            className="pointer-events-auto flex items-center gap-1 rounded-full bg-elevated px-3 py-1.5 text-[11px] font-medium text-ink shadow-lg ring-1 ring-edge"
          >
            <ArrowDown size={12} />
            回到最新
          </button>
        </div>
      )}
    </>
  );
}

// ---------------------------------------------------------------------------
// 工单：派出去的全部单子
// ---------------------------------------------------------------------------

type DeskView = "feed" | "tickets";

/** 工单表的分组。顺序就是重要性：要你的在最上面，收了尾的在最下面。 */
type Bucket = "attention" | "active" | "waiting" | "done";

const BUCKETS: { id: Bucket; label: string; hint: string }[] = [
  { id: "attention", label: "要留意", hint: "等你拍板、受阻、失败、跑完没汇报" },
  { id: "active", label: "在做", hint: "排队、进行中、核对中、返工" },
  { id: "waiting", label: "在等别人", hint: "已经回了对方，等对方的下文" },
  { id: "done", label: "收尾了", hint: "做完、不用做、叫停" },
];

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
          { id: "all" as const, label: "全部", n: total },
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
            placeholder="找工单：编号、标题、目录"
            className="w-44 bg-transparent text-ink outline-none placeholder:text-dim/70"
          />
        </label>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto">
        <div className="mx-auto max-w-3xl px-6 pb-16 pt-1">
          {total === 0 ? (
            <EmptyState icon={<ListChecks size={20} />} title={q ? "没有找到" : "还没有派出过工单"}>
              {q ? "换个关键词试试。" : "交代一件要动手的事，派出去的每一张单子都会列在这里。"}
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
                      />
                    ))}
                  </div>
                </section>
              ),
            )
          )}
        </div>
      </div>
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
}: {
  t: AssistantTicket;
  first: boolean;
  selected: boolean;
  onOpen: () => void;
}) {
  const tone = TICKET_STATUS_TONE[t.status];
  const running = RUNNING.includes(t.status);
  const line = (t.question ?? t.summary ?? t.task).split("\n")[0];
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
        aria-label={`打开工单 #${t.number} ${t.title}`}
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
            <span className="shrink-0">第 {Math.max(t.runs, 1)} 次</span>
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
      {/* 进执行对话：不到抽屉里再点一次。位置常驻、图标默认淡出，悬停整行才亮 ——
          与侧栏的行内动作同一个规矩（静止时不吵，也不让时间戳被挤得跳一下）。 */}
      {sessionId && (
        <span className="flex shrink-0 items-start pt-2 pr-2">
          <IconButton
            title="进执行对话"
            aria-label="进执行对话"
            onClick={() => void openSession(sessionId)}
            className="opacity-0 transition-opacity group-focus-within:opacity-100 group-hover:opacity-100"
          >
            <MessageSquare size={12} />
          </IconButton>
        </span>
      )}
    </div>
  );
}

// ---------------------------------------------------------------------------
// 瀑布
// ---------------------------------------------------------------------------

function Waterfall({
  items,
  active,
  onTicket,
}: {
  items: FeedItem[];
  active: string | null;
  onTicket: (id: string) => void;
}) {
  const rows: ReactNode[] = [];
  let day = "";
  for (const x of items) {
    const d = dayLabel(x.at);
    if (d !== day) {
      day = d;
      rows.push(
        <div
          key={`d-${x.id}`}
          className="sticky top-0 z-10 -mx-2 mb-1 mt-4 flex items-center gap-2 bg-base/85 px-2 py-1.5 text-[11px] font-medium text-dim backdrop-blur first:mt-0"
        >
          {d}
          <span className="h-px flex-1 bg-edge" />
        </div>,
      );
    }
    rows.push(<Entry key={x.id} x={x} active={active} onTicket={onTicket} />);
  }
  return <div className="relative">{rows}</div>;
}

function Entry({
  x,
  active,
  onTicket,
}: {
  x: FeedItem;
  active: string | null;
  onTicket: (id: string) => void;
}) {
  const Icon = KIND_ICON[x.kind] ?? Bell;
  const name = useSecretaryName();
  const [open, setOpen] = useState(false);
  const body = x.body?.trim() ?? "";
  const long = body.length > 180 || body.split("\n").length > 3;
  const selected = !!x.ticket && x.ticket === active;
  const asked = x.kind === "escalation";
  return (
    <div className="group relative flex gap-3">
      {/* 时间线：一根竖线串起所有条目，时间是安静的那一列。 */}
      <div className="flex w-10 shrink-0 justify-end pt-1.5">
        <span className="text-[10px] tabular-nums text-dim/70" title={fullTime(x.at)}>
          {hhmm(x.at)}
        </span>
      </div>
      <div className="relative flex flex-col items-center">
        <span
          className={`z-[1] flex size-6 items-center justify-center rounded-full ring-1 ${chipClass(x)}`}
        >
          <Icon size={12} />
        </span>
        <span className="absolute bottom-0 top-6 w-px bg-edge group-last:hidden" />
      </div>
      <div
        className={`mb-1.5 min-w-0 flex-1 rounded-lg px-3 py-2 transition-colors ${
          selected
            ? "bg-tone-blue/[0.07] ring-1 ring-tone-blue/25"
            : asked
              ? "bg-tone-orange/[0.06] ring-1 ring-tone-orange/25"
              : "bg-card/60 hover:bg-card"
        }`}
      >
        <div className="flex items-center gap-1.5 text-[12px]">
          <span className="shrink-0 text-[10px] uppercase tracking-wide text-dim/80">
            {x.actor === "secretary" ? name : ACTOR_LABEL[x.actor]}
          </span>
          <span className={`min-w-0 truncate font-medium ${toneClass(x)}`}>{x.title}</span>
          {x.ticket && (
            <button
              type="button"
              onClick={() => x.ticket && onTicket(x.ticket)}
              className="ml-auto shrink-0 rounded px-1.5 py-0.5 text-[11px] text-dim hover:bg-ink/5 hover:text-ink"
              title="看这张工单的来龙去脉"
            >
              {x.ticket_label?.split(" ")[0] || "工单"} ›
            </button>
          )}
        </div>
        {body && (
          <div
            className={`mt-1 whitespace-pre-wrap break-words text-[12px] leading-relaxed text-ink/80 ${
              long && !open ? "line-clamp-3" : ""
            }`}
          >
            {body}
          </div>
        )}
        {long && (
          <button
            type="button"
            onClick={() => setOpen((o) => !o)}
            className="mt-0.5 text-[11px] text-dim hover:text-ink"
          >
            {open ? "收起" : "展开全部"}
          </button>
        )}
        {asked && x.escalation && <EscalationHint id={x.escalation} />}
      </div>
    </div>
  );
}

/** 请示条目上：还开着就提示去对话里拍板。 */
function EscalationHint({ id }: { id: string }) {
  const e = useStore((s) => s.assistant?.escalations?.find((x) => x.id === id));
  if (!e) return null;
  if (e.status !== "open") {
    return (
      <div className="mt-1 text-[11px] text-dim">
        {e.status === "answered" ? "你已经拍板了" : "已不再等待"}
      </div>
    );
  }
  return (
    <button
      type="button"
      onClick={() => void openSecretaryChat()}
      className="mt-1.5 flex items-center gap-1 text-[11px] font-medium text-tone-orange hover:underline"
    >
      <HandHelping size={11} />
      等你拍板 —— 回对话里给个准话
    </button>
  );
}

// ---------------------------------------------------------------------------
// 工单详情：这张工单的来龙去脉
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
          {t ? `#${t.number} ${t.title}` : "工单"}
        </span>
        {t && <Badge tone={TICKET_STATUS_TONE[t.status]}>{TICKET_STATUS_LABEL[t.status]}</Badge>}
        <IconButton title="关闭" className="ml-auto" onClick={onClose}>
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
                <span>第 {t.runs} 次开工</span>
                <span>·</span>
                <span>{relTime(t.updated_at)}更新</span>
              </div>
              <p className="whitespace-pre-wrap break-words leading-relaxed text-ink">{t.task}</p>
              {(t.acceptance ?? []).length > 0 && (
                <div>
                  <div className="mb-1 text-[11px] font-medium text-dim">验收标准</div>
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
            </section>
            {t.summary && (
              <section>
                <div className="mb-1 text-[11px] font-medium text-dim">最近一次汇报</div>
                <p className="whitespace-pre-wrap break-words rounded-lg bg-card px-3 py-2 text-[12px] leading-relaxed">
                  {t.summary}
                </p>
              </section>
            )}
            {evidence && (
              <section>
                <div className="mb-1 text-[11px] font-medium text-dim">核对过的证据</div>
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
                      {checksOk}/{evidence.checks.length} 条检查通过
                    </div>
                  )}
                  {evidence.changes.length > 0 && (
                    <div className="text-dim">改了 {evidence.changes.length} 个文件</div>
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
                  title={`进入这张工单的执行对话，可以直接给它交代；你说的话会同步给${name}`}
                  onClick={() => t.session_id && openSession(t.session_id)}
                >
                  <MessageSquare size={12} />
                  进执行对话（可直接交代）
                </Button>
                <Button size="sm" variant="ghost" onClick={() => setFull(true)}>
                  全屏
                </Button>
              </div>
            )}
          </>
        ) : (
          <div className="text-[12px] text-dim">这张工单已经被清理，只剩下工作记录。</div>
        )}
        <section>
          <div className="mb-1.5 text-[11px] font-medium text-dim">来龙去脉</div>
          {!items ? (
            <Loading />
          ) : items.length === 0 ? (
            <div className="text-[12px] text-dim">没有记录。</div>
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
            <p className="whitespace-pre-wrap break-words leading-relaxed">{t.task}</p>
            {t.summary && (
              <div>
                <div className="mb-1 text-[11px] font-medium text-dim">它报的结果</div>
                <MarkdownBlock text={t.summary} />
              </div>
            )}
          </div>
        </Modal>
      )}
    </aside>
  );
}
