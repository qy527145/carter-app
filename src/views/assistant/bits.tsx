// 助理页里几块共用的零件：折叠标题、间隔文案、失败阈值。

import { ChevronRight } from "lucide-react";
import { type ReactNode, useState } from "react";
import { Collapse } from "../../components/ui/Panel";

export const FAILURES_TO_SHOW = 3;

export function minutesLabel(m: number): string {
  if (m % 60 === 0) return `每 ${m / 60} 小时`;
  return `每 ${m} 分钟`;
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
