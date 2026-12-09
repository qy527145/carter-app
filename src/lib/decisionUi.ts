// 接单判定在界面上的共用词条：怎么称呼、什么颜色、哪些在等人。
//
// 判定现在有两处要画：助理页底部的「最近的判定」，以及工作台新增的「判定」视角。
// 两处各写一份词表，迟早出现同一张判定在一边叫「本来会接」、另一边叫 needs_you。
// 与 `ticketUi.ts` 同一个理由，只放显示逻辑，不碰调接口。

import type { AssistantDecision, Verdict } from "./api";
import { tr } from "./i18nContext";
import type { TicketTone } from "./ticketUi";

export const VERDICT_LABEL: Record<Verdict, string> = {
  accept: tr("已接单", "Accepted"),
  would_accept: tr("本来会接", "Would accept"),
  attach: tr("送进工单", "Attached"),
  duplicate: tr("重复上报", "Duplicate"),
  ignore: tr("不用管", "Ignored"),
  unavailable: tr("评估失败", "Evaluation failed"),
};

export function verdictTone(v: Verdict): TicketTone | undefined {
  switch (v) {
    case "accept":
      return "green";
    case "would_accept":
      return "blue";
    case "attach":
      return "violet";
    case "duplicate":
      return "orange";
    case "unavailable":
      return "pink";
    default:
      return undefined;
  }
}

/** 要老板决定的：观察模式下判成「本来会接」，还没被批准 / 划掉。 */
export function decisionNeedsYou(d: AssistantDecision): boolean {
  return d.verdict === "would_accept" && !d.ticket_id && !d.dismissed;
}

/** 判成忽略 / 重复 / 评估失败的，可以拿同一批事件再判一次。 */
export function decisionCanReassess(d: AssistantDecision): boolean {
  return d.verdict === "unavailable" || d.verdict === "ignore" || d.verdict === "duplicate";
}

/** 没有启用的接单规则时的空转。`record()` 会把它写进 decisions，但不进工作流。 */
const IDLE_REASON = "没有启用的接单规则";

export function isIdleDecision(d: AssistantDecision): boolean {
  return d.verdict === "ignore" && d.reason === IDLE_REASON;
}

export type DecisionFilter = "all" | "accept" | "attach" | "ignore" | "failed" | "idle";

export const DECISION_FILTERS: { id: DecisionFilter; label: string }[] = [
  { id: "all", label: tr("全部", "All") },
  { id: "accept", label: tr("接单", "Accept") },
  { id: "attach", label: tr("转给工单", "To ticket") },
  { id: "ignore", label: tr("不用管", "Ignored") },
  { id: "failed", label: tr("判断失败", "Failed") },
];

/** 空转单独一档：默认不混进「全部」，首次使用不会被几十条「没有规则」刷屏。 */
export const IDLE_FILTER: { id: DecisionFilter; label: string } = {
  id: "idle",
  label: tr("空转", "Idle"),
};

function matchesFilter(d: AssistantDecision, filter: DecisionFilter): boolean {
  switch (filter) {
    case "all":
      return !isIdleDecision(d);
    case "accept":
      return d.verdict === "accept" || d.verdict === "would_accept";
    case "attach":
      return d.verdict === "attach";
    case "ignore":
      return (d.verdict === "ignore" || d.verdict === "duplicate") && !isIdleDecision(d);
    case "failed":
      return d.verdict === "unavailable";
    case "idle":
      return isIdleDecision(d);
  }
}

export function hasIdleDecisions(list: AssistantDecision[]): boolean {
  return list.some(isIdleDecision);
}

/** 判定的一行标题：事件原文第一行；没有事件（重新评估时）退回来源名。 */
export function decisionLine(d: AssistantDecision): string {
  return d.events[0]?.trim() || d.title?.trim() || d.source_name;
}

export function filterDecisions(
  list: AssistantDecision[],
  filter: DecisionFilter,
  query = "",
): AssistantDecision[] {
  const needle = query.trim().toLowerCase();
  return list.filter((d) => {
    if (!matchesFilter(d, filter)) return false;
    if (!needle) return true;
    return [d.events.join("\n"), d.source_name, d.reason, d.title ?? "", d.rule ?? ""]
      .join("\n")
      .toLowerCase()
      .includes(needle);
  });
}

export function decisionCounts(list: AssistantDecision[]): Record<DecisionFilter, number> {
  const counts: Record<DecisionFilter, number> = {
    all: 0,
    accept: 0,
    attach: 0,
    ignore: 0,
    failed: 0,
    idle: 0,
  };
  const filters: DecisionFilter[] = [...DECISION_FILTERS.map((f) => f.id), IDLE_FILTER.id];
  for (const d of list) {
    for (const f of filters) if (matchesFilter(d, f)) counts[f] += 1;
  }
  return counts;
}
