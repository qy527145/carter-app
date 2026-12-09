// 团队页里的小部件：空态、计数、页签按钮、健康度徽章、进度环。
//
// 它们与数据无关，只是画法；单独放一处，TeamPage 只留下「页面怎么组织」。

import { Activity, Sparkles, TriangleAlert } from "lucide-react";
import type { TeamHealth } from "../../lib/api/team";
import { tr } from "../../lib/i18nContext";
import { healthSummary } from "./teamHealthUi";

export function Empty({
  icon,
  title,
  hint,
  action,
  onAction,
}: {
  icon: React.ReactNode;
  title: string;
  hint: string;
  action?: string;
  onAction?: () => void;
}) {
  return (
    <div className="flex flex-1 flex-col items-center justify-center gap-2 px-6 py-24 text-center text-sm text-dim">
      {icon}
      <div className="text-ink">{title}</div>
      <div className="max-w-sm text-xs leading-relaxed">{hint}</div>
      {action && onAction && (
        <button
          onClick={onAction}
          className="mt-2 flex items-center gap-1.5 rounded-lg bg-ink px-3 py-1.5 text-xs font-medium text-[var(--accent-contrast)] transition-opacity hover:opacity-90"
        >
          <Sparkles size={12} />
          {action}
        </button>
      )}
    </div>
  );
}

export function Count({ n }: { n: number }) {
  return <span className="text-[10px] tabular-nums text-dim">{n}</span>;
}

export function TabButton({
  active,
  onClick,
  icon,
  children,
}: {
  active: boolean;
  onClick: () => void;
  icon: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <button
      onClick={onClick}
      className={`flex items-center gap-1.5 rounded-md px-2 py-1 text-[11px] transition-colors ${
        active ? "bg-elevated font-medium text-ink shadow-soft" : "text-dim hover:text-ink"
      }`}
    >
      {icon}
      {children}
    </button>
  );
}

export function IconAction({
  onClick,
  title,
  children,
}: {
  onClick: () => void;
  title: string;
  children: React.ReactNode;
}) {
  return (
    <button
      onClick={onClick}
      title={title}
      className="rounded-md p-1.5 text-dim transition-colors hover:bg-ink/5 hover:text-ink"
    >
      {children}
    </button>
  );
}

/**
 * header 上的就绪状态入口。
 *
 * 一切正常时是一个安静的图标 —— 这个功能 99% 的时间不该占版面。有东西坏了才
 * 变成一条橙色药丸带数字，因为那时候它比「配远端」更该被看见：它说的正是
 * 「你现在看到的团队数据没有在同步」。
 *
 * 不受 `data` 保护：`.carter/` 被删之后团队页退化成初始化面板，那时更需要它。
 */
export function HealthChip({
  health,
  onClick,
  onJoining,
}: {
  health: TeamHealth | null;
  onClick: () => void;
  /** 还没检查回来（首次载入）。占位一样安静，避免按钮跳动。 */
  onJoining?: boolean;
}) {
  const summary = health ? healthSummary(health.checks) : null;
  const n = summary?.attention ?? 0;
  const label = summary?.label ?? "";
  const tip = onJoining
    ? tr("团队就绪状态", "Team health")
    : n > 0
      ? tr(`${label}：点开看看哪里没在工作`, `${label}: open to see what is not working`)
      : tr("团队就绪状态：都正常", "Team health: all good");

  if (n > 0) {
    return (
      <button
        onClick={onClick}
        title={tip}
        aria-label={tip}
        className="flex items-center gap-1 rounded-full bg-tone-orange-soft px-2 py-1 text-[10px] text-tone-orange transition-opacity hover:opacity-80"
      >
        <TriangleAlert size={11} />
        {n}
      </button>
    );
  }
  return (
    <IconAction onClick={onClick} title={tip}>
      <Activity size={13} />
    </IconAction>
  );
}

/** 未读数的小红点。 */
export function Dot({ n }: { n: number }) {
  return (
    <span className="min-w-4 rounded-full bg-tone-orange px-1 text-center text-[9px] font-medium leading-4 text-white">
      {n > 99 ? "99+" : n}
    </span>
  );
}

export function FilterChip({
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
      className={`flex items-center gap-1 rounded-full px-2 py-0.5 transition-colors ${
        active ? "bg-ink text-[var(--accent-contrast)]" : "bg-card text-dim hover:text-ink"
      }`}
    >
      {children}
    </button>
  );
}

export function Progress({ value, tone }: { value: number; tone: string }) {
  return (
    <span className="block h-1 overflow-hidden rounded-full bg-ink/[0.07]">
      <span
        className="block h-full rounded-full transition-[width] duration-500"
        style={{ width: `${Math.max(0, Math.min(100, value))}%`, background: tone }}
      />
    </span>
  );
}

/** 进度环。SVG 圆环比条形更适合放在标题右边一小块地方。 */
export function Ring({ value }: { value: number }) {
  const r = 9;
  const c = 2 * Math.PI * r;
  const v = Math.max(0, Math.min(100, value));
  return (
    <svg width="24" height="24" viewBox="0 0 24 24" className="shrink-0 -rotate-90">
      <circle cx="12" cy="12" r={r} fill="none" stroke="var(--border-strong)" strokeWidth="2.5" />
      <circle
        cx="12"
        cy="12"
        r={r}
        fill="none"
        stroke="var(--tone-green)"
        strokeWidth="2.5"
        strokeLinecap="round"
        strokeDasharray={`${(v / 100) * c} ${c}`}
        className="transition-[stroke-dasharray] duration-500"
      />
    </svg>
  );
}
