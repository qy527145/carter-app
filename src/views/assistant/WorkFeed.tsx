// 「工作记录」那一页：按时间的瀑布。
//
// 从 `DeskPage.tsx` 拆出来 —— 工单表、判定表、工单抽屉和这一页共用同一个顶栏
// 与抽屉，但筛选胶囊、瀑布、每一条的渲染，以及这里自己的「跟着最新走」滚动，
// 与另外两个视角互不相干；留在一千二百行里改一条渲染要翻过其它两页。

import { ArrowDown, Bell, Bot, ChevronUp, HandHelping } from "lucide-react";
import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { Button } from "../../components/ui/Button";
import { EmptyState, Loading } from "../../components/ui/Panel";
import { type FeedItem, type FeedKind, getAssistantFeed } from "../../lib/api";
import { fullTime } from "../../lib/format";
import { tr } from "../../lib/i18nContext";
import { useSecretaryName } from "../../lib/secretaryName";
import { openSecretaryChat, refreshAssistant } from "../../lib/sessionOps";
import { toastError } from "../../lib/toast";
import { useStore } from "../../store";
import {
  ACTOR_LABEL,
  chipClass,
  dayLabel,
  FILTERS,
  type Filter,
  hhmm,
  KIND_ICON,
  toneClass,
} from "./feedUi";

const PAGE = 200;

/** 工作记录：按时间的瀑布。 */
export function WorkFeed() {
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
            <EmptyState icon={<Bot size={20} />} title={tr("这里还空着", "Nothing here yet")}>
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
              title={tr("看这张工单的来龙去脉", "See the background of this ticket")}
            >
              {x.ticket_label?.split(" ")[0] || tr("工单", "Ticket")} ›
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
            {open ? tr("收起", "Collapse") : tr("展开全部", "Expand all")}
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
        {e.status === "answered"
          ? tr("你已经拍板了", "You have decided")
          : tr("已不再等待", "No longer waiting")}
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
