import { describe, expect, test } from "bun:test";

import type { ModelRow } from "./api";
import { capabilityLabel } from "./format";
import { matchModels, modelHaystack } from "./modelSearch";

/** 只填检索用得上的字段，其余给默认值 —— 这些用例关心的是「搜得中搜不中」。 */
function row(over: Partial<ModelRow> = {}): ModelRow {
  return {
    reference: "ws/sonnet",
    provider: "ws",
    name: "sonnet",
    api_name: "claude-sonnet-5-5",
    meta: "anthropic/claude-sonnet-5-5",
    label: "Claude Sonnet 5.5",
    is_default: false,
    is_fast: false,
    protocol: "anthropic",
    default_reasoning: null,
    context_window: 200_000,
    max_output_tokens: 64_000,
    capabilities: ["tools", "vision"],
    pricing: null,
    error: null,
    ...over,
  };
}

const refs = (models: ModelRow[], q: string) => matchModels(models, q).map((m) => m.reference);

describe("模型检索", () => {
  test("空查询和纯空白都返回全部", () => {
    const all = [row({ reference: "ws/a" }), row({ reference: "ws/b" })];
    expect(matchModels(all, "")).toHaveLength(2);
    expect(matchModels(all, "   ")).toHaveLength(2);
  });

  test("大小写不敏感", () => {
    const all = [row({ reference: "ws/opus", name: "opus", api_name: "claude-opus-5-5" })];
    expect(refs(all, "OPUS")).toEqual(["ws/opus"]);
    expect(refs(all, "Claude-Opus")).toEqual(["ws/opus"]);
  });

  test("能按实际发给上游的模型名搜到", () => {
    const all = [
      row({ reference: "ws/sonnet", name: "sonnet", api_name: "claude-sonnet-5-5" }),
      row({ reference: "ws/haiku", name: "haiku", api_name: "claude-haiku-4-5" }),
    ];
    expect(refs(all, "haiku")).toEqual(["ws/haiku"]);
  });

  test("能按能力的中文名搜到", () => {
    // 能力标记本身是 `thinking`，但用户找的是「哪个能思考」。
    const label = capabilityLabel("thinking");
    const all = [
      row({ reference: "ws/think", capabilities: ["thinking"] }),
      row({ reference: "ws/plain", capabilities: [] }),
    ];
    expect(refs(all, label)).toEqual(["ws/think"]);
  });

  test("多个词要同时命中", () => {
    const all = [
      row({ reference: "ws/both", capabilities: ["vision", "thinking"] }),
      row({ reference: "ws/vision-only", capabilities: ["vision"] }),
    ];
    const vision = capabilityLabel("vision");
    const thinking = capabilityLabel("thinking");
    expect(refs(all, `${vision} ${thinking}`)).toEqual(["ws/both"]);
  });

  test("搜不到时返回空数组，而不是退回全部", () => {
    expect(refs([row()], "不存在的模型")).toEqual([]);
  });

  test("可搜文本里带着引用和目录名", () => {
    const hay = modelHaystack(row());
    expect(hay).toContain("ws/sonnet");
    expect(hay).toContain("anthropic/claude-sonnet-5-5");
    expect(hay).toContain("claude sonnet 5.5");
  });
});
