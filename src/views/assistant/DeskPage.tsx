// 秘书工作台：秘书在干什么，一条瀑布看全。
//
// 老板（用户）和秘书（卡特助理）的分工：
//
//   * 「卡特助理」那条对话是老板和秘书说话的地方 —— 只有老板的话、秘书的回复、
//     请示和简报。
//   * 这一页是秘书自己的工作记录：接活、派单、工单汇报、核对、替你拍板、向你请示、
//     收尾……每一件都是一条，新的在下面，实时追加。
//
// 老板不需要盯着这里；但想知道「它到底在干嘛」时，这里看得到全部。点一条关联的
// 工单，右边展开那张工单的来龙去脉，以及它自己的执行对话（只读地看）。

import {
  ArrowDown,
  BadgeCheck,
  Bell,
  Bot,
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
  Send,
  ShieldAlert,
  Sparkles,
  TriangleAlert,
  User,
  X,
} from "lucide-react";
import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { Button, IconButton } from "../../components/ui/Button";
import { Badge, EmptyState, Loading } from "../../components/ui/Panel";
import {
  type AssistantTicket,
  type FeedActor,
  type FeedItem,
  type FeedKind,
  getAssistantFeed,
  sendAssistantBriefing,
} from "../../lib/api";
import { fullTime, relTime } from "../../lib/format";
import { openAssistantChat, openSession, refreshAssistant } from "../../lib/sessionOps";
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
  secretary: "秘书",
  worker: "工单",
  system: "系统",
};

/** 筛选：老板最关心的几类放前面。 */
type Filter = "all" | "decided" | "asked" | "dispatch" | "report" | "alert";

const FILTERS: { id: Filter; label: string; kinds: FeedKind[] | null }[] = [
  { id: "all", label: "全部", kinds: null },
  { id: "decided", label: "替你拍板", kinds: ["directive", "proposal"] },
  { id: "asked", label: "向你请示", kinds: ["escalation", "answer"] },
  { id: "dispatch", label: "派单", kinds: ["dispatch", "intake", "brief"] },
  { id: "report", label: "工单汇报", kinds: ["report", "letter", "verify", "close"] },
  { id: "alert", label: "异常", kinds: ["alert", "action"] },
];

function toneClass(item: FeedItem): string {
  if (item.tone === "error") return "text-danger";
  if (item.tone === "warn") return "text-tone-orange";
  if (item.tone === "ok") return "text-tone-green";
  if (item.actor === "secretary") return "text-tone-blue";
  if (item.actor === "boss") return "text-tone-violet";
  return "text-dim";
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
// 页面
// ---------------------------------------------------------------------------

const PAGE = 200;

export function DeskPage() {
  const feed = useStore((s) => s.feed);
  const setFeed = useStore((s) => s.setFeed);
  const prependFeed = useStore((s) => s.prependFeed);
  const a = useStore((s) => s.assistant);
  const deskTicket = useStore((s) => s.deskTicket);
  const setDeskTicket = useStore((s) => s.setDeskTicket);
  const [loaded, setLoaded] = useState(false);
  const [more, setMore] = useState(true);
  const [filter, setFilter] = useState<Filter>("all");
  const scroller = useRef<HTMLDivElement>(null);
  const stick = useRef(true);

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

  // 贴底：新的一条来了，人在底部就跟着滚；往上翻着看的时候不打扰。
  // biome-ignore lint/correctness/useExhaustiveDependencies: 只在条数变化时检查
  useEffect(() => {
    const el = scroller.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  }, [shown.length]);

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

  const open = (a?.escalations ?? []).filter((e) => e.status === "open").length;
  const running =
    a?.tickets.filter((t) => ["working", "verifying", "rework"].includes(t.status)).length ?? 0;
  const queued = a?.tickets.filter((t) => t.status === "queued").length ?? 0;

  return (
    <div className="flex min-h-0 flex-1">
      <div className="flex min-h-0 min-w-0 flex-1 flex-col">
        {/* 顶栏：秘书此刻在做什么，一眼看完。 */}
        <div className="flex h-11 shrink-0 items-center gap-2 border-b border-edge px-4">
          <Bot size={14} className="shrink-0 text-tone-blue" />
          <span className="shrink-0 text-sm font-medium text-ink">秘书工作台</span>
          <span className="truncate text-xs text-dim">
            {[
              `${running} 张在做`,
              ...(queued > 0 ? [`${queued} 张排队`] : []),
              ...(open > 0 ? [`${open} 件等你拍板`] : []),
              ...(a?.metrics?.directives_today
                ? [`今天替你拍板 ${a.metrics.directives_today} 次`]
                : []),
            ].join(" · ")}
          </span>
          <span className="ml-auto flex shrink-0 items-center gap-1">
            <Button
              size="sm"
              variant="ghost"
              onClick={() =>
                sendAssistantBriefing()
                  .then((sent) =>
                    toastOk(sent ? "秘书已把简报发到你们的对话里" : "这段时间没有值得汇报的事"),
                  )
                  .catch(toastError)
              }
            >
              <Megaphone size={12} />
              现在汇报
            </Button>
            <Button size="sm" onClick={() => void openAssistantChat()}>
              <MessageSquare size={12} />
              和秘书说话
            </Button>
          </span>
        </div>

        {/* 筛选 */}
        <div className="flex shrink-0 items-center gap-1 border-b border-edge px-4 py-1.5">
          {FILTERS.map((f) => (
            <button
              key={f.id}
              type="button"
              onClick={() => setFilter(f.id)}
              className={`rounded-md px-2 py-0.5 text-xs ${
                filter === f.id ? "bg-ink/[0.08] font-medium text-ink" : "text-dim hover:text-ink"
              }`}
            >
              {f.label}
            </button>
          ))}
        </div>

        <div
          ref={scroller}
          onScroll={(e) => {
            const el = e.currentTarget;
            stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80;
          }}
          className="min-h-0 flex-1 overflow-y-auto"
        >
          <div className="mx-auto max-w-3xl px-6 py-4">
            {!loaded ? (
              <Loading />
            ) : shown.length === 0 ? (
              <EmptyState icon={<Bot size={20} />} title="秘书还没有工作记录">
                在「卡特助理」里交代一件事，或者配好观察源，它开始干活后每一步都会出现在这里。
              </EmptyState>
            ) : (
              <>
                {more && filter === "all" && (
                  <div className="mb-3 flex justify-center">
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
        {!stick.current && shown.length > 0 && (
          <div className="pointer-events-none relative">
            <IconButton
              title="回到最新"
              className="pointer-events-auto absolute -top-10 right-6 bg-card shadow"
              onClick={() => {
                const el = scroller.current;
                if (el) el.scrollTop = el.scrollHeight;
                stick.current = true;
              }}
            >
              <ArrowDown size={14} />
            </IconButton>
          </div>
        )}
      </div>
      {deskTicket && <TicketDrawer id={deskTicket} onClose={() => setDeskTicket(null)} />}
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
          className="sticky top-0 z-10 -mx-2 mb-2 mt-4 bg-base/90 px-2 py-1 text-[11px] font-medium text-dim backdrop-blur first:mt-0"
        >
          {d}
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
  const [open, setOpen] = useState(false);
  const body = x.body?.trim() ?? "";
  const long = body.length > 160 || body.split("\n").length > 3;
  const selected = !!x.ticket && x.ticket === active;
  return (
    <div className="group relative flex gap-3 pb-3">
      {/* 时间线：一根竖线串起所有条目。 */}
      <div className="flex w-12 shrink-0 flex-col items-end pt-0.5">
        <span className="text-[10px] tabular-nums text-dim" title={fullTime(x.at)}>
          {hhmm(x.at)}
        </span>
      </div>
      <div className="relative flex flex-col items-center">
        <span
          className={`z-[1] flex size-6 items-center justify-center rounded-full bg-card ring-1 ring-edge ${toneClass(x)}`}
        >
          <Icon size={12} />
        </span>
        <span className="absolute top-6 bottom-[-12px] w-px bg-edge group-last:hidden" />
      </div>
      <div
        className={`min-w-0 flex-1 rounded-lg px-3 py-2 ${
          selected ? "bg-ink/[0.06]" : "bg-card"
        } ${x.kind === "escalation" ? "ring-1 ring-tone-orange/40" : ""}`}
      >
        <div className="flex items-center gap-1.5 text-[12px]">
          <span className="shrink-0 text-[10px] text-dim">{ACTOR_LABEL[x.actor]}</span>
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
            className={`mt-1 whitespace-pre-wrap break-words text-[12px] text-ink/85 ${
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
            {open ? "收起" : "展开"}
          </button>
        )}
        {x.kind === "escalation" && x.escalation && <EscalationHint id={x.escalation} />}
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
        {e.status === "answered" ? "已答复" : "已不再等待"}
      </div>
    );
  }
  return (
    <button
      type="button"
      onClick={() => void openAssistantChat()}
      className="mt-1.5 flex items-center gap-1 text-[11px] text-tone-orange hover:underline"
    >
      <HandHelping size={11} />
      等你拍板 —— 去对话里回复秘书
    </button>
  );
}

// ---------------------------------------------------------------------------
// 工单抽屉：这张工单的来龙去脉
// ---------------------------------------------------------------------------

function TicketDrawer({ id, onClose }: { id: string; onClose: () => void }) {
  const t: AssistantTicket | undefined = useStore((s) =>
    s.assistant?.tickets.find((x) => x.id === id),
  );
  const [items, setItems] = useState<FeedItem[] | null>(null);
  const feedLen = useStore((s) => s.feed.length);

  // biome-ignore lint/correctness/useExhaustiveDependencies: 工作流有新条目时重拉
  useEffect(() => {
    getAssistantFeed({ ticket: id, limit: 200 }).then(setItems).catch(toastError);
  }, [id, feedLen]);

  return (
    <aside className="flex w-[380px] shrink-0 flex-col border-l border-edge bg-sidebar">
      <div className="flex h-11 shrink-0 items-center gap-2 border-b border-edge px-3">
        <ListChecks size={13} className="shrink-0 text-dim" />
        <span className="min-w-0 truncate text-sm font-medium">
          {t ? `#${t.number} ${t.title}` : "工单"}
        </span>
        {t && <Badge tone={TICKET_STATUS_TONE[t.status]}>{TICKET_STATUS_LABEL[t.status]}</Badge>}
        <IconButton title="关闭" className="ml-auto" onClick={onClose}>
          <X size={13} />
        </IconButton>
      </div>
      <div className="min-h-0 flex-1 space-y-3 overflow-y-auto px-3 py-3">
        {t ? (
          <>
            <section className="space-y-1 text-[12px]">
              <div className="text-[11px] text-dim">任务</div>
              <div className="whitespace-pre-wrap break-words">{t.task}</div>
              {t.acceptance && t.acceptance.length > 0 && (
                <>
                  <div className="pt-1 text-[11px] text-dim">验收</div>
                  <ul className="list-disc pl-4">
                    {t.acceptance.map((x) => (
                      <li key={x}>{x}</li>
                    ))}
                  </ul>
                </>
              )}
              <div className="pt-1 text-[11px] text-dim">
                在 <span className="mono">{t.cwd}</span> · 第 {t.runs} 次开工 · 更新于{" "}
                {relTime(t.updated_at)}
              </div>
              {t.summary && (
                <>
                  <div className="pt-1 text-[11px] text-dim">最近汇报</div>
                  <div className="whitespace-pre-wrap break-words">{t.summary}</div>
                </>
              )}
              {t.evidence && (
                <div className="text-[11px] text-dim">
                  证据：
                  {[
                    t.evidence.checks.filter((c) => c.ok).length > 0 &&
                      `${t.evidence.checks.filter((c) => c.ok).length} 条检查通过`,
                    t.evidence.changes.length > 0 && `改了 ${t.evidence.changes.length} 个文件`,
                    t.evidence.note,
                  ]
                    .filter(Boolean)
                    .join("；") || "无"}
                </div>
              )}
            </section>
            {t.session_id && (
              <Button
                size="sm"
                variant="secondary"
                className="w-full"
                onClick={() => t.session_id && openSession(t.session_id)}
              >
                <MessageSquare size={12} />
                看它的执行对话（只读）
              </Button>
            )}
          </>
        ) : (
          <div className="text-[12px] text-dim">这张工单已经被清理，只剩下工作记录。</div>
        )}
        <section>
          <div className="mb-1.5 text-[11px] text-dim">来龙去脉</div>
          {!items ? (
            <Loading />
          ) : items.length === 0 ? (
            <div className="text-[12px] text-dim">没有记录。</div>
          ) : (
            <div className="space-y-1.5">
              {items.map((x) => {
                const Icon = KIND_ICON[x.kind] ?? Bell;
                return (
                  <div key={x.id} className="rounded-md bg-card px-2 py-1.5 text-[11px]">
                    <div className="flex items-center gap-1.5">
                      <Icon size={11} className={toneClass(x)} />
                      <span className={`min-w-0 truncate ${toneClass(x)}`}>{x.title}</span>
                      <span className="ml-auto shrink-0 text-dim" title={fullTime(x.at)}>
                        {hhmm(x.at)}
                      </span>
                    </div>
                    {x.body && (
                      <div className="mt-0.5 line-clamp-4 whitespace-pre-wrap break-words text-ink/80">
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
    </aside>
  );
}
