// 助理页里几块共用的零件：折叠标题、间隔文案、失败阈值。

import { ChevronRight } from "lucide-react";
import { type ReactNode, useState } from "react";
import { Collapse } from "../../components/ui/Panel";
import { tr } from "../../lib/i18nContext";

export const FAILURES_TO_SHOW = 3;

/**
 * 值守灯：状态本身就是开关。
 *
 * 之前暂停散在三个地方、三种长相（对话顶栏的图标、总览页的图标、设置里的开关），
 * 认不出它们是同一件事，还有人根本找不到。收成一枚：绿的「在值守」、橙的
 * 「已暂停」，按一下交班 / 接班。助理顶栏和设置 › 助理 用的是同一个组件。
 */
export function DutyLamp({
  paused,
  busy,
  onToggle,
}: {
  paused: boolean;
  busy?: boolean;
  onToggle: () => void;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={!paused}
      aria-label={paused ? tr("恢复值守", "Back on duty") : tr("暂停值守", "Pause duty")}
      title={
        paused
          ? tr("现在不在值守，点一下接班", "Not on duty — click to resume")
          : tr(
              "现在在值守，点一下交班（观察照跑，不再接新活）",
              "On duty — click to pause (keeps watching, no new work)",
            )
      }
      disabled={busy}
      onClick={onToggle}
      className={`carter-press flex shrink-0 items-center gap-1.5 rounded-full px-2 py-0.5 text-[11px] transition-colors disabled:cursor-not-allowed disabled:opacity-50 ${
        paused
          ? "bg-[var(--warn-bg)] text-tone-orange hover:brightness-95"
          : "bg-ink/[0.045] text-dim hover:bg-ink/10 hover:text-ink"
      }`}
    >
      <span
        className={`size-1.5 shrink-0 rounded-full ${paused ? "bg-tone-orange" : "bg-tone-green"}`}
      />
      {paused ? tr("已暂停", "Paused") : tr("在值守", "On duty")}
    </button>
  );
}

export function minutesLabel(m: number): string {
  if (m % 60 === 0) return tr(`每 ${m / 60} 小时`, `Every ${m / 60} h`);
  return tr(`每 ${m} 分钟`, `Every ${m} min`);
}

/** 一行标题 + 点开的内容。 */
export function Disclosure({ title, children }: { title: string; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  return (
    <div>
      <button
        onClick={() => setOpen((o) => !o)}
        className="flex items-center gap-1 text-[11px] text-dim hover:text-ink"
      >
        <ChevronRight size={11} className={`transition-transform ${open ? "rotate-90" : ""}`} />
        {title}
      </button>
      <Collapse open={open}>{children}</Collapse>
    </div>
  );
}
