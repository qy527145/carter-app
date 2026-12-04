import { describe, expect, test } from "bun:test";
import { metaLacksProvider, needsAutoMeta, pendingNames } from "./autoMeta";
import { applyPick } from "./CatalogPicker";

const entry = {
  id: "claude-fable-5-2",
  name: "Claude Fable 5.2",
  context_window: 1_000_000,
  max_output_tokens: 128_000,
  reasoning: true,
  capabilities: [],
  family: "claude-fable",
  deprecated: false,
  release_date: "2026-11-09",
};

describe("applyPick", () => {
  // 用户真实遇到的那一条：换了 base_url、目录还是上一家的，拼出 `/claude-fable-5-2`。
  // 与其绑一个查不到的值，不如让这一行老老实实显示「未绑元数据」。
  test("没有服务商时不写 meta", () => {
    const out = applyPick({ name: "", meta: "", api_name: "" }, "", entry);
    expect(out.meta).toBe("");
    expect(out.name).toBe("claude-fable-5-2");
    // 块名与目录 id 一致，下发名留空 = 用块名。
    expect(out.api_name).toBe("");
  });

  test("有服务商时是 服务商/模型id", () => {
    const out = applyPick({ name: "", meta: "", api_name: "" }, "anthropic", entry);
    expect(out.meta).toBe("anthropic/claude-fable-5-2");
    expect(out.name).toBe("claude-fable-5-2");
  });

  test("用户自己起的块名不跟着换，真名进 api_name", () => {
    const out = applyPick({ name: "fable", meta: "", api_name: "" }, "anthropic", entry);
    expect(out.name).toBe("fable");
    expect(out.meta).toBe("anthropic/claude-fable-5-2");
    expect(out.api_name).toBe("claude-fable-5-2");
  });
});

describe("metaLacksProvider", () => {
  test("前导斜杠与空服务商都算缺", () => {
    expect(metaLacksProvider("/claude-fable-5-2")).toBe(true);
    expect(metaLacksProvider(" /x ")).toBe(true);
  });

  test("正常写法与空串不算", () => {
    expect(metaLacksProvider("anthropic/claude-fable-5-2")).toBe(false);
    expect(metaLacksProvider("")).toBe(false);
    expect(metaLacksProvider("deepseek-flash")).toBe(false);
  });
});

describe("needsAutoMeta", () => {
  test("有名字没 meta 要绑", () => {
    expect(needsAutoMeta({ name: "claude-fable-5-2", meta: "" })).toBe(true);
  });

  test("缺服务商的 meta 要重绑", () => {
    expect(needsAutoMeta({ name: "claude-fable-5-2", meta: "/claude-fable-5-2" })).toBe(true);
  });

  test("已经绑好、或者还没有名字的都不动", () => {
    expect(needsAutoMeta({ name: "x", meta: "anthropic/claude-fable-5-2" })).toBe(false);
    expect(needsAutoMeta({ name: "  ", meta: "" })).toBe(false);
    // 手写的裸 id 不是这两种形态之一，按「用户自己的写法」留着。
    expect(needsAutoMeta({ name: "x", meta: "claude-fable-5" })).toBe(false);
  });

  // 敲名字敲到一半停手 500ms 就绑上了，接着敲完 —— 那条 meta 属于旧名字。
  test("名字改了之后，上一个名字自动绑的 meta 要重绑", () => {
    const auto = new Map([["deepseek-v4-flash", "deepseek/deepseek-v4-flash"]]);
    const row = { name: "deepseek-v4-flash-0731", meta: "deepseek/deepseek-v4-flash" };
    expect(needsAutoMeta(row, auto)).toBe(true);
    expect(
      needsAutoMeta({ name: "deepseek-v4-flash", meta: "deepseek/deepseek-v4-flash" }, auto),
    ).toBe(false);
  });

  // 用户手写的 meta 不在 auto 里，改名时不该被悄悄换掉。
  test("手写的 meta 改名后仍然留着", () => {
    const auto = new Map([["a", "anthropic/a"]]);
    expect(needsAutoMeta({ name: "b", meta: "anthropic/c" }, auto)).toBe(false);
  });
});

describe("pendingNames", () => {
  test("去重、跳过已试过与不需要绑的行", () => {
    const rows = [
      { name: "a", meta: "" },
      { name: "a", meta: "" },
      { name: "b", meta: "anthropic/b" },
      { name: "c", meta: "/c" },
    ];
    expect(pendingNames(rows, new Set())).toEqual(["a", "c"]);
    expect(pendingNames(rows, new Set(["a"]))).toEqual(["c"]);
  });

  test("旧名字绑出来的那条也会排进待查", () => {
    const auto = new Map([["v4", "deepseek/deepseek-v4"]]);
    const rows = [{ name: "v4-0731", meta: "deepseek/deepseek-v4" }];
    expect(pendingNames(rows, new Set(["v4"]), auto)).toEqual(["v4-0731"]);
  });
});
