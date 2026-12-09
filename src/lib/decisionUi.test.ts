import { describe, expect, test } from "bun:test";

import type { AssistantDecision } from "./api";
import {
  DECISION_FILTERS,
  decisionCanReassess,
  decisionCounts,
  decisionLine,
  decisionNeedsYou,
  filterDecisions,
  hasIdleDecisions,
  isIdleDecision,
  VERDICT_LABEL,
  verdictTone,
} from "./decisionUi";

/** 只填判定用得上的字段。 */
function decision(patch: Partial<AssistantDecision> = {}): AssistantDecision {
  return {
    id: "dec_1",
    at: 0,
    source_id: "src_1",
    source_name: "GitHub 通知",
    events: ["CI failed on main"],
    verdict: "accept",
    rule: "修 CI",
    reason: "主干 CI 挂了",
    title: "修主干 CI",
    task: "看日志",
    ticket_id: "tk_1",
    dismissed: false,
    ...patch,
  };
}

describe("判定的词表", () => {
  test("六种判定都有称呼与颜色", () => {
    for (const v of [
      "accept",
      "would_accept",
      "attach",
      "duplicate",
      "ignore",
      "unavailable",
    ] as const) {
      expect(VERDICT_LABEL[v]).toBeTruthy();
    }
    expect(verdictTone("accept")).toBe("green");
    expect(verdictTone("would_accept")).toBe("blue");
    expect(verdictTone("attach")).toBe("violet");
    expect(verdictTone("duplicate")).toBe("orange");
    expect(verdictTone("unavailable")).toBe("pink");
    expect(verdictTone("ignore")).toBeUndefined();
  });
});

describe("哪些判定要老板处理", () => {
  test("只有未划掉、还没关联工单的「本来会接」需要人", () => {
    expect(decisionNeedsYou(decision({ verdict: "would_accept", ticket_id: null }))).toBe(true);
    expect(
      decisionNeedsYou(decision({ verdict: "would_accept", ticket_id: null, dismissed: true })),
    ).toBe(false);
    expect(decisionNeedsYou(decision({ verdict: "would_accept", ticket_id: "tk_1" }))).toBe(false);
    expect(decisionNeedsYou(decision({ verdict: "accept" }))).toBe(false);
  });

  test("忽略、重复与评估失败可以重新评估", () => {
    expect(decisionCanReassess(decision({ verdict: "ignore" }))).toBe(true);
    expect(decisionCanReassess(decision({ verdict: "duplicate" }))).toBe(true);
    expect(decisionCanReassess(decision({ verdict: "unavailable" }))).toBe(true);
    expect(decisionCanReassess(decision({ verdict: "accept" }))).toBe(false);
    expect(decisionCanReassess(decision({ verdict: "attach" }))).toBe(false);
  });
});

describe("筛选与计数", () => {
  const idle = decision({
    id: "dec_idle",
    verdict: "ignore",
    reason: "没有启用的接单规则",
    ticket_id: null,
    events: ["随便一行"],
  });
  const list = [
    decision({ id: "a", verdict: "accept" }),
    decision({ id: "b", verdict: "would_accept", ticket_id: null }),
    decision({ id: "c", verdict: "attach", ticket_id: "tk_2" }),
    decision({ id: "d", verdict: "ignore", ticket_id: null }),
    decision({ id: "e", verdict: "unavailable", ticket_id: null }),
    idle,
  ];

  test("空转默认不进「全部」，单独一档", () => {
    expect(isIdleDecision(idle)).toBe(true);
    expect(hasIdleDecisions(list)).toBe(true);
    const all = filterDecisions(list, "all");
    expect(all.map((d) => d.id)).toEqual(["a", "b", "c", "d", "e"]);
    expect(filterDecisions(list, "idle").map((d) => d.id)).toEqual(["dec_idle"]);
  });

  test("接单包含「本来会接」", () => {
    expect(filterDecisions(list, "accept").map((d) => d.id)).toEqual(["a", "b"]);
  });

  test("计数与筛选一致", () => {
    const counts = decisionCounts(list);
    expect(counts.all).toBe(5);
    expect(counts.accept).toBe(2);
    expect(counts.attach).toBe(1);
    expect(counts.ignore).toBe(1);
    expect(counts.failed).toBe(1);
    expect(counts.idle).toBe(1);
    for (const f of DECISION_FILTERS) {
      expect(filterDecisions(list, f.id).length).toBe(counts[f.id]);
    }
  });

  test("关键词能搜事件、来源、理由", () => {
    expect(filterDecisions(list, "all", "main").length).toBe(5);
    expect(filterDecisions(list, "all", "随便").length).toBe(0);
    expect(filterDecisions(list, "idle", "随便").length).toBe(1);
    expect(filterDecisions(list, "all", "主干").length).toBe(5);
  });

  test("没有事件时标题退回来源名", () => {
    expect(decisionLine(decision({ events: [] }))).toBe("修主干 CI");
    expect(decisionLine(decision({ events: [], title: null }))).toBe("GitHub 通知");
  });
});
