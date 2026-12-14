// 工作记录、工单表、判定表共用的词表与配色。
//
// 三处都在表达「这条是什么事、是什么状态」，颜色和图标必须一致；放在一起，
// 改一个色号不会只改到其中一页。

import {
  BadgeCheck,
  type Bot,
  ClipboardCheck,
  Gavel,
  HandHelping,
  Inbox,
  ListChecks,
  Mail,
  Megaphone,
  Radar,
  Send,
  ShieldAlert,
  Sparkles,
  TriangleAlert,
  User,
} from "lucide-react";
import type { FeedActor, FeedItem, FeedKind } from "../../lib/api";
import { tr } from "../../lib/i18nContext";

export const KIND_ICON: Record<FeedKind, typeof Bot> = {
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
  push: Sparkles,
};

export const ACTOR_LABEL: Record<FeedActor, string> = {
  boss: tr("你", "You"),
  // 秘书一项在渲染时换成用户起的名字（见 `actorLabel`）。
  secretary: "",
  worker: tr("工单", "Ticket"),
  system: tr("系统", "System"),
};

/** 筛选：老板最关心的几类放前面。 */
export type Filter = "all" | "decided" | "asked" | "dispatch" | "report" | "alert";

export const FILTERS: { id: Filter; label: string; kinds: FeedKind[] | null }[] = [
  { id: "all", label: tr("全部", "All"), kinds: null },
  { id: "decided", label: tr("替你拍板", "Decided for you"), kinds: ["directive", "proposal"] },
  { id: "asked", label: tr("向你请示", "Asked you"), kinds: ["escalation", "answer"] },
  { id: "dispatch", label: tr("派活", "Dispatched"), kinds: ["dispatch", "intake", "brief"] },
  {
    id: "report",
    label: tr("工单汇报", "Ticket reports"),
    kinds: ["report", "letter", "verify", "close"],
  },
  { id: "alert", label: tr("出岔子", "Trouble"), kinds: ["alert", "action"] },
];

export function toneClass(item: FeedItem): string {
  if (item.tone === "error") return "text-danger";
  if (item.tone === "warn") return "text-tone-orange";
  if (item.tone === "ok") return "text-tone-green";
  if (item.actor === "secretary") return "text-tone-blue";
  if (item.actor === "boss") return "text-tone-violet";
  return "text-dim";
}

/** 时间线圆点的底色：秘书的事用蓝色，工单的事安静，异常才上色。 */
export function chipClass(item: FeedItem): string {
  if (item.tone === "error") return "bg-danger/10 text-danger ring-danger/25";
  if (item.tone === "warn") return "bg-tone-orange/10 text-tone-orange ring-tone-orange/25";
  if (item.tone === "ok") return "bg-tone-green/10 text-tone-green ring-tone-green/25";
  if (item.actor === "secretary") return "bg-tone-blue/[0.08] text-tone-blue ring-tone-blue/20";
  if (item.actor === "boss") return "bg-tone-violet/10 text-tone-violet ring-tone-violet/25";
  return "bg-card text-dim ring-edge";
}

export function dayLabel(ms: number): string {
  const d = new Date(ms);
  const today = new Date();
  const y = new Date();
  y.setDate(today.getDate() - 1);
  const same = (a: Date, b: Date) =>
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate();
  if (same(d, today)) return tr("今天", "Today");
  if (same(d, y)) return tr("昨天", "Yesterday");
  return tr(
    `${d.getMonth() + 1} 月 ${d.getDate()} 日`,
    `${d.toLocaleDateString("en-US", { month: "short", day: "numeric" })}`,
  );
}

export function hhmm(ms: number): string {
  const d = new Date(ms);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}
