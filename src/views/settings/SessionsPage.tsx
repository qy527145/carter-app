// 会话页：跨所有项目的全量列表 + 全文搜索 + 重命名 / fork / 导出 / 删除。
//
// 侧栏同样按目录分组，但只展开当前目录、行也更紧凑；这里多出来的是全部展开的
// 宽松视图、文件大小，以及跨全部会话的全文搜索。
//
// 两个列表共用 `SessionList` 的行，行内动作只有一份实现。

import { Folder, Search, X } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { groupByProject, SessionList } from "../../components/SessionList";
import { Button, IconButton } from "../../components/ui/Button";
import { Input } from "../../components/ui/Input";
import { Badge, Card, Spinner } from "../../components/ui/Panel";
import { listSessions, type SearchHit, type SessionRow, searchSessions } from "../../lib/api";
import { fmtBytes, fullTime, relTime, shortenPath } from "../../lib/format";
import { useT } from "../../lib/i18n";
import { displayName, modelTitle, useModelCatalog } from "../../lib/modelLabel";
import { stripContextTags } from "../../lib/promptContext";
import { openSession } from "../../lib/sessionOps";
import { toastError } from "../../lib/toast";
import { useAsync } from "../../lib/useAsync";
import { useStore } from "../../store";
import { AsyncBody, PageIntro, PageTitle } from "./AsyncBody";

/** 搜索命中列表。与「列表」是两种视图，所以单独一块。 */
/** 片段里把命中词标出来（不区分大小写，标全部出现处）。 */
function Marked({ text, query }: { text: string; query: string }) {
  const q = query.trim();
  if (!q) return <>{text}</>;
  const parts = text.split(new RegExp(`(${q.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")})`, "gi"));
  return (
    <>
      {parts.map((p, i) =>
        i % 2 === 1 ? (
          // biome-ignore lint/suspicious/noArrayIndexKey: split 出来的片段靠奇偶交替区分正文与命中词，位置就是身份
          <mark key={i} className="rounded-[3px] bg-tone-orange-soft px-px text-ink">
            {p}
          </mark>
        ) : (
          p
        ),
      )}
    </>
  );
}

function SearchResults({
  hits,
  query,
  onOpen,
  onClear,
}: {
  hits: SearchHit[];
  query: string;
  onOpen: (id: string) => void;
  onClear: () => void;
}) {
  const t = useT();
  const models = useModelCatalog();
  return (
    <div
      className="space-y-2"
      // 结果之间 ↑↓ 走动；到顶再 ↑ 回到搜索框。
      onKeyDown={(e) => {
        if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
        const all = Array.from(e.currentTarget.querySelectorAll<HTMLElement>("[data-hit]"));
        const i = all.indexOf(document.activeElement as HTMLElement);
        if (i < 0) return;
        e.preventDefault();
        const next = i + (e.key === "ArrowDown" ? 1 : -1);
        if (next < 0) document.querySelector<HTMLInputElement>("[data-session-search]")?.focus();
        else all[Math.min(next, all.length - 1)].focus();
      }}
    >
      <div className="flex items-center gap-2 text-xs text-dim">
        <span>{t("sessions.hits", { n: hits.length })}</span>
        <IconButton title={t("sessions.clearSearch")} onClick={onClear}>
          <X size={12} />
        </IconButton>
      </div>
      {hits.map((h) => (
        <Card key={h.id} onClick={() => onOpen(h.id)} className="carter-press space-y-1" data-hit>
          <div className="flex items-center gap-2">
            <span className="truncate text-sm text-ink">
              <Marked text={h.title || t("sessions.untitled")} query={query} />
            </span>
            <Badge tone="blue">{t("sessions.matches", { n: h.matches })}</Badge>
            {(h.role === "user" || h.role === "assistant") && (
              <Badge tone={h.role === "user" ? "violet" : "green"}>
                {h.role === "user" ? t("sessions.mine") : t("sessions.model")}
              </Badge>
            )}
            <span className="ml-auto shrink-0 text-[11px] text-dim" title={fullTime(h.updated_at)}>
              {relTime(h.updated_at)}
            </span>
          </div>
          <div className="text-xs leading-relaxed text-dim">
            <Marked text={stripContextTags(h.snippet)} query={query} />
          </div>
          <div className="mono flex items-center gap-1.5 truncate text-[10px] text-dim/70">
            <span className="truncate" title={modelTitle(h.model, models)}>
              {displayName(h.model, models)}
            </span>
            <span>·</span>
            <span className="truncate" title={h.cwd}>
              {shortenPath(h.cwd)}
            </span>
          </div>
        </Card>
      ))}
    </div>
  );
}

export function SessionsPage() {
  const t = useT();
  // 侧栏里改名 / fork / 删掉一条时，这一份也得跟着变 —— 两处各显示一份不同的
  // 会话表是最难解释的那种不一致。`sessionsNonce` 就是「别处的列表动过了」。
  const sessionsNonce = useStore((s) => s.sessionsNonce);
  const state = useAsync(() => listSessions(true), [sessionsNonce]);
  // 高亮当前正开着的那条；当前目录那个分组也标出来。
  const activeId = useStore((s) => s.sessionId);
  const currentCwd = useStore((s) => s.cwd);

  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<SearchHit[] | null>(null);
  const [searching, setSearching] = useState(false);
  // 筛选：只看某一侧说的话 / 只看当前目录 / 只看最近一段时间。
  // 会话攒到几百条之后，「我记得我提过一个需求」和「模型解释过什么」混在一起找，
  // 光靠关键词很难缩小范围。
  const [role, setRole] = useState<"" | "user" | "assistant">("");
  const [onlyHere, setOnlyHere] = useState(false);
  const [within, setWithin] = useState<0 | 7 | 30>(0);
  const cwd = useStore((s) => s.cwd);

  // 搜索按 250ms 防抖 —— 每敲一个字就扫一遍全部会话文件，长会话多了会卡。
  useEffect(() => {
    const q = query.trim();
    if (!q) {
      setHits(null);
      return;
    }
    let cancelled = false;
    setSearching(true);
    const timer = setTimeout(() => {
      searchSessions(q, {
        role: role || null,
        cwd: onlyHere ? cwd : null,
        since: within ? Date.now() - within * 86_400_000 : null,
      })
        .then((r) => {
          if (!cancelled) setHits(r);
        })
        .catch((e) => {
          if (!cancelled) {
            setHits([]);
            toastError(e);
          }
        })
        .finally(() => {
          if (!cancelled) setSearching(false);
        });
    }, 250);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [query, role, onlyHere, within, cwd]);

  const sessions = state.data ?? [];
  const bytes = sessions.reduce((a, s) => a + s.bytes, 0);
  const groups = useMemo(() => groupByProject(sessions), [sessions]);

  return (
    <>
      <PageTitle id="sessions" fallback="会话" className="mb-4" />

      <PageIntro>{t("sessions.intro")}</PageIntro>

      <div className="relative mb-4">
        <Search
          size={13}
          className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-dim"
        />
        <Input
          autoFocus
          data-session-search
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape" && query) {
              e.preventDefault();
              setQuery("");
            } else if (e.key === "ArrowDown") {
              const first = document.querySelector<HTMLElement>("[data-hit], [data-session-row]");
              if (first) {
                e.preventDefault();
                first.focus();
              }
            }
          }}
          placeholder={t("sessions.searchPlaceholder")}
          className="pl-8 pr-8"
        />
        {searching ? (
          <span className="absolute right-2.5 top-1/2 -translate-y-1/2">
            <Spinner size={13} />
          </span>
        ) : (
          query && (
            <button
              onClick={() => setQuery("")}
              aria-label={t("sessions.clear")}
              className="carter-press absolute right-2 top-1/2 -translate-y-1/2 rounded p-0.5 text-dim hover:text-ink"
            >
              <X size={13} />
            </button>
          )
        )}
      </div>

      {/* 筛选只在有查询词时才有意义 —— 空搜索时整行不出现，省得占地方。 */}
      {query.trim() && (
        <div className="mb-3 flex flex-wrap items-center gap-1 text-[11px] text-dim">
          {(
            [
              ["", t("sessions.filter.all")],
              ["user", t("sessions.filter.mine")],
              ["assistant", t("sessions.filter.model")],
            ] as const
          ).map(([id, label]) => (
            <Chip key={id || "all"} active={role === id} onClick={() => setRole(id)}>
              {label}
            </Chip>
          ))}
          <span className="mx-1 h-3 w-px bg-edge" />
          <Chip active={onlyHere} onClick={() => setOnlyHere((v) => !v)}>
            {t("sessions.onlyHere")}
          </Chip>
          <span className="mx-1 h-3 w-px bg-edge" />
          {(
            [
              [0, t("sessions.time.any")],
              [7, t("sessions.time.7")],
              [30, t("sessions.time.30")],
            ] as const
          ).map(([n, label]) => (
            <Chip key={n} active={within === n} onClick={() => setWithin(n)}>
              {label}
            </Chip>
          ))}
        </div>
      )}

      {hits !== null ? (
        searching && hits.length === 0 ? (
          <div className="flex items-center justify-center gap-2 py-8 text-sm text-dim">
            <Spinner />
            {t("sessions.searching")}
          </div>
        ) : hits.length === 0 ? (
          <div className="py-8 text-center text-sm text-dim">
            {t("sessions.noResults", { q: query.trim() })}
          </div>
        ) : (
          <SearchResults
            hits={hits}
            query={query}
            onOpen={(id) => {
              setQuery("");
              openSession(id);
            }}
            onClear={() => setQuery("")}
          />
        )
      ) : (
        <AsyncBody state={state} empty={t("sessions.empty")}>
          {(rows: SessionRow[]) => (
            <>
              <div className="mb-3 flex items-center gap-2 text-[11px] text-dim">
                <span>{t("sessions.count", { n: rows.length })}</span>
                <span>·</span>
                <span>{t("sessions.dirs", { n: groups.length })}</span>
                <span>·</span>
                <span>{fmtBytes(bytes)}</span>
                <Button size="sm" variant="ghost" className="ml-auto" onClick={state.reload}>
                  {t("sessions.refresh")}
                </Button>
              </div>

              <div data-session-scope className="space-y-5">
                {groups.map((g) => (
                  <div key={g.cwd}>
                    <div className="sticky top-0 z-[1] mb-1 flex items-center gap-1.5 bg-base px-3 py-1 text-[11px] text-dim">
                      <Folder size={11} className="shrink-0" />
                      <span className="mono truncate" title={g.cwd}>
                        {shortenPath(g.cwd)}
                      </span>
                      {g.cwd === currentCwd && <Badge tone="green">{t("sessions.current")}</Badge>}
                      <span className="ml-auto shrink-0">
                        {t("sessions.count", { n: g.sessions.length })}
                      </span>
                    </div>
                    {/* 本页已经按目录分组，再套一层今天/昨天就是两层表头。 */}
                    <SessionList
                      sessions={g.sessions}
                      activeId={activeId}
                      dense={false}
                      groupByTime={false}
                    />
                  </div>
                ))}
              </div>
            </>
          )}
        </AsyncBody>
      )}
    </>
  );
}

/** 筛选行里的小胶囊。选中态与设置页导航用同一套「比周围亮」的表达。 */
function Chip({
  active,
  onClick,
  children,
}: {
  active: boolean;
  onClick: () => void;
  children: React.ReactNode;
}) {
  return (
    <button
      onClick={onClick}
      className={`rounded-full px-2 py-0.5 text-[11px] transition-colors ${
        active ? "bg-ink/10 text-ink" : "text-dim hover:bg-ink/5 hover:text-ink"
      }`}
    >
      {children}
    </button>
  );
}
