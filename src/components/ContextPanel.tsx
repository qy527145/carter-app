// 上下文面板：这轮请求的窗口被谁占了。
//
// ## 为什么不是又一个数字
//
// 输入框旁边那个环只回答「还剩多少」。真正要动手时（关技能、删记忆、压历史）得知道
// **是谁**在占 —— 一个 83% 的环既可能是长对话，也可能是几十个 MCP 工具声明。这里把
// 固定部分（系统提示 / 技能 / 记忆 / 工具）按来源拆开，再补上消息、压缩缓冲与空闲，
// 于是每一行都是一个能追责的对象。
//
// ## 口径
//
// 上游回报的 `used` 是准的，本地拆的是估的。所以固定类目直接用后端给的 token 数，
// **消息 = used − 固定部分**、空闲 = 窗口 − used：面板加起来永远等于环上那个数，
// 不会出现「面板说满了、环说还有一半」。
//
// ## 图形部分为什么这么素
//
// 这是把一整份窗口切成几块的构成图：一条细的堆叠条 + 一张带色点的表。表就是它的
// 图例与数据表（颜色不足以认类目时，标签与数值都在），所以条上不再压数字，
// 只在悬停时给出「类目 · token · 占比」。颜色按类目固定，不按排序走。

import { LoaderCircle } from "lucide-react";
import { fmtTokens } from "../lib/format";
import { useT } from "../lib/i18n";
import * as ops from "../lib/sessionOps";
import { useStore } from "../store";
import { Button } from "./ui/Button";
import { Modal } from "./ui/Panel";

/** 类目 → 颜色。id 由后端给，跟着类目走，不跟着排序走。 */
const COLORS: Record<string, string> = {
  messages: "var(--ctx-messages)",
  system: "var(--ctx-system)",
  skills: "var(--ctx-skills)",
  memory: "var(--ctx-memory)",
  memory_app: "var(--ctx-memory-app)",
  tools: "var(--ctx-tools)",
  mcp: "var(--ctx-mcp)",
  buffer: "var(--text-dim)",
  free: "var(--border)",
};

type Row = {
  id: string;
  label: string;
  tokens: number;
  /** 空闲那一段只是剩下的底，不参与「类目」叙述。 */
  muted?: boolean;
};

export function ContextPanel({ open, onClose }: { open: boolean; onClose: () => void }) {
  const t = useT();
  const context = useStore((s) => s.context);
  const compacting = useStore((s) => s.compacting);
  const sessionId = useStore((s) => s.sessionId);

  if (!open) return null;

  const window = context?.window ?? 0;
  const used = context?.used ?? 0;
  const threshold = context?.threshold ?? 0;
  const auto = context?.auto ?? false;
  const parts = context?.breakdown?.parts ?? [];
  const fixed = parts.reduce((sum, p) => sum + p.tokens, 0);
  // 估算比上游回报的还大时（刚压缩完、刚换模型），消息一栏不出现负数。
  const messages = Math.max(0, used - fixed);
  // 自动压缩的预留带：窗口里「触发线之上」的那一条。已经过线时它被吃掉一部分，
  // 剩余部分按窗口右端画，绝不越过窗口。
  const reserve = auto ? Math.max(0, window - threshold) : 0;
  const buffer = auto ? Math.max(0, window - Math.max(used, threshold)) : 0;
  // 触发线之下、还没用掉的那段。自动压缩关着时就是整个窗口剩下的部分。
  const free = auto ? Math.max(0, threshold - used) : Math.max(0, window - used);

  const rows: Row[] = [
    ...parts.map((p) => ({ id: p.id, label: p.label, tokens: p.tokens })),
    { id: "messages", label: t("ctx.messages"), tokens: messages },
    ...(buffer > 0 ? [{ id: "buffer", label: t("ctx.buffer"), tokens: buffer, muted: true }] : []),
    { id: "free", label: t("ctx.free"), tokens: free, muted: true },
  ].filter((r) => r.tokens > 0);

  // 条是**位置**的：用掉的 → 到触发线为止的空闲 → 触发线之上的缓冲带。
  // 表格是按类目列的，用不着这个顺序。
  const barRows = [
    ...rows.filter((r) => r.id !== "buffer" && r.id !== "free"),
    ...rows.filter((r) => r.id === "free"),
    ...rows.filter((r) => r.id === "buffer"),
  ];

  // 占比一律按窗口算；条宽再按 max(窗口, 各行之和) 归一，估算偏大时不会画出窗口。
  const total = rows.reduce((sum, r) => sum + r.tokens, 0);
  const denom = Math.max(window, total, 1);
  const pct = (tokens: number) => {
    if (window <= 0) return "—";
    const p = (tokens / window) * 100;
    if (p > 0 && p < 0.05) return "<0.1%";
    return `${p.toFixed(1)}%`;
  };

  const line = threshold > 0 && window > 0 ? Math.round((threshold / window) * 100) : 0;
  const memoryFiles = context?.breakdown?.memory_files ?? [];
  const skills = context?.breakdown?.skills ?? [];

  return (
    <Modal
      title={t("ctx.title")}
      onClose={onClose}
      width={620}
      footer={
        <div className="flex w-full items-center gap-3">
          <span className="min-w-0 flex-1 text-[11px] leading-relaxed text-dim">
            {window <= 0
              ? t("ctx.noWindow")
              : auto
                ? t("ctx.autoOn", {
                    line,
                    threshold: fmtTokens(threshold),
                    reserve: fmtTokens(reserve),
                  })
                : t("ctx.autoOff")}
          </span>
          <Button
            variant="secondary"
            disabled={!sessionId || compacting || window <= 0}
            onClick={() => sessionId && ops.compact(sessionId)}
          >
            {compacting ? <LoaderCircle size={13} className="animate-spin" /> : null}
            {compacting ? t("ctx.compacting") : t("ctx.compactNow")}
          </Button>
        </div>
      }
    >
      {!context || window <= 0 ? (
        <p className="py-8 text-center text-xs text-dim">{t("ctx.empty")}</p>
      ) : (
        <div className="flex flex-col gap-5">
          <Headline used={used} window={window} />
          <StackedBar rows={barRows} window={window} denom={denom} pct={pct} />
          <CategoryTable rows={rows} pct={pct} />
          {memoryFiles.length > 0 && (
            <ItemList
              title={t("ctx.memoryFiles")}
              hint={t("ctx.memoryFilesHint")}
              items={memoryFiles}
            />
          )}
          {skills.length > 0 && (
            <ItemList title={t("ctx.skills")} hint={t("ctx.skillsHint")} items={skills} />
          )}
        </div>
      )}
    </Modal>
  );
}

function Headline({ used, window }: { used: number; window: number }) {
  const t = useT();
  const ratio = Math.min(1, used / window);
  return (
    <div className="flex items-baseline gap-2">
      {/* 面板里唯一的「大数」：占比。其余都是它的注脚。 */}
      <span className="text-[28px] font-semibold leading-none">{Math.round(ratio * 100)}%</span>
      <span className="text-xs text-dim">
        {t("ctx.used", { used: fmtTokens(used), window: fmtTokens(window) })}
      </span>
    </div>
  );
}

function StackedBar({
  rows,
  window,
  denom,
  pct,
}: {
  rows: Row[];
  window: number;
  denom: number;
  pct: (tokens: number) => string;
}) {
  return (
    // 2px 的间隔由 surface 色的容器底透出来 —— 不给每段描边。
    <div
      className="flex h-2.5 w-full gap-[2px] overflow-hidden rounded-full bg-ink/[0.04]"
      aria-hidden
    >
      {rows.map((r) => (
        <div
          key={r.id}
          title={`${r.label} · ${fmtTokens(r.tokens)} tokens · ${pct(r.tokens)}`}
          className="h-full shrink-0 rounded-[2px] first:rounded-l-full last:rounded-r-full"
          style={{
            width: `${(r.tokens / denom) * 100}%`,
            minWidth: r.tokens > 0 ? 3 : 0,
            background: COLORS[r.id] ?? "var(--text-dim)",
            opacity: r.muted ? 0.55 : 1,
          }}
        />
      ))}
      {/* 窗口与各行之和有差额时（估算偏小），补一条看不见的底，防止最后一段贴边。 */}
      {window > denom && <div className="h-full flex-1" />}
    </div>
  );
}

function CategoryTable({ rows, pct }: { rows: Row[]; pct: (tokens: number) => string }) {
  const t = useT();
  return (
    <table className="w-full border-collapse text-xs">
      <thead>
        <tr className="border-b border-edge text-[10px] uppercase tracking-wide text-dim">
          <th className="py-1.5 text-left font-medium">{t("ctx.colCategory")}</th>
          <th className="w-24 py-1.5 text-right font-medium">tokens</th>
          <th className="w-16 py-1.5 text-right font-medium">{t("ctx.colShare")}</th>
        </tr>
      </thead>
      <tbody>
        {rows.map((r) => (
          <tr key={r.id} className="border-b border-edge/60 last:border-0">
            <td className="py-2">
              <span className="flex items-center gap-2">
                <span
                  className="size-2.5 shrink-0 rounded-[3px]"
                  style={{
                    background: COLORS[r.id] ?? "var(--text-dim)",
                    opacity: r.muted ? 0.55 : 1,
                  }}
                />
                <span className={r.muted ? "text-dim" : "text-ink"}>{r.label}</span>
              </span>
            </td>
            <td className="py-2 text-right tabular-nums text-ink">{fmtTokens(r.tokens)}</td>
            <td className="py-2 text-right tabular-nums text-dim">{pct(r.tokens)}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function ItemList({
  title,
  hint,
  items,
}: {
  title: string;
  hint: string;
  items: { label: string; tokens: number }[];
}) {
  return (
    <section>
      <div className="mb-1.5 flex items-baseline gap-2">
        <h3 className="text-[10px] font-medium uppercase tracking-wide text-dim">{title}</h3>
        <span className="min-w-0 truncate text-[11px] text-dim/80">{hint}</span>
      </div>
      <ul className="max-h-48 overflow-y-auto rounded-lg bg-ink/[0.03] px-2.5 py-1.5">
        {items.map((it) => (
          <li key={it.label} className="flex items-baseline gap-3 py-1">
            <span className="mono min-w-0 flex-1 truncate text-[11px] text-ink" title={it.label}>
              {it.label}
            </span>
            <span className="shrink-0 text-[11px] tabular-nums text-dim">
              {fmtTokens(it.tokens)}
            </span>
          </li>
        ))}
      </ul>
    </section>
  );
}
