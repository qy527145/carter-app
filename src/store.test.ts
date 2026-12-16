import { describe, expect, test } from "bun:test";

import type { CreatedSession } from "./lib/api";
import { reduceConv, useStore } from "./store";

describe("接回一条正在跑的会话", () => {
  // 接回那一刻这一轮还没产出东西：历史里只有提问，`turn_started` 早就发过了。
  // 之后第一个事件开出来的助手轮得认得出自己是哪一轮 —— 「正在生成」的圆点靠它。
  test("错过 turn_started 时，新开的助手轮沿用提问的轮次号", () => {
    const conv = {
      ...useStore.getState(),
      streaming: true,
      turns: [{ role: "user" as const, text: "接着做", turn: 3 }],
    };
    const next = reduceConv(conv, {
      type: "tool_started",
      call_id: "c1",
      name: "bash",
      args: { command: "ls" },
    });
    const last = next.turns?.at(-1);
    expect(last?.role).toBe("assistant");
    expect(last?.turn).toBe(3);
  });
});

describe("模型请求自动重试", () => {
  const base = () => ({
    ...useStore.getState(),
    streaming: true,
    retry: null,
    turns: [
      { role: "user" as const, text: "查一下", turn: 0 },
      {
        role: "assistant" as const,
        turn: 0,
        items: [
          { kind: "text" as const, text: "我先看看", closed: true },
          { kind: "tool" as const, callId: "c1", name: "bash", args: {} },
          { kind: "thinking" as const, text: "嗯" },
          { kind: "text" as const, text: "结果是", closed: false },
        ],
      },
    ],
  });
  const retrying = { type: "retrying" as const, attempt: 2, max: 5, delay_ms: 2000, error: "503" };

  // 没成的那次说到一半的话不进历史，重发之后模型会从头再说 —— 留着就会出现两遍。
  test("撤掉这次请求的半截正文与思考，之前的工具卡留着", () => {
    const next = reduceConv(base(), retrying);
    const last = next.turns?.at(-1);
    expect(last?.role === "assistant" && last.items.map((i) => i.kind)).toEqual(["text", "tool"]);
    expect(next.retry).toMatchObject({ attempt: 2, max: 5, error: "503" });
    expect(next.retry?.at).toBeGreaterThan(Date.now());
  });

  test("还没产出任何东西时也能进入重试态", () => {
    const conv = { ...base(), turns: [{ role: "user" as const, text: "查一下", turn: 0 }] };
    const next = reduceConv(conv, retrying);
    expect(next.turns).toEqual(conv.turns);
    expect(next.retry?.attempt).toBe(2);
  });

  test("重试成了（又有字流出来）或放弃了（报错）都把提示收掉", () => {
    const conv = { ...base(), ...reduceConv(base(), retrying) };
    expect(conv.retry).not.toBeNull();
    expect(reduceConv(conv, { type: "text_delta", text: "好" }).retry).toBeNull();
    expect(reduceConv(conv, { type: "thinking_delta", text: "想" }).retry).toBeNull();
    expect(reduceConv(conv, { type: "error", message: "503" }).retry).toBeNull();
    expect(reduceConv(conv, { type: "idle" }).retry).toBeNull();
  });
});

describe("底栏的累计用量", () => {
  const turnUsage = (input: number, cost: number) => ({
    type: "turn_usage" as const,
    usage: {
      input_tokens: input,
      output_tokens: 10,
      thinking_tokens: 0,
      cache_read_tokens: 900,
      cache_write_tokens: 20,
    },
    cost,
    model: "m",
  });

  // 底栏要的是整条对话的账：每轮往上加，不能把上一轮覆盖掉（切走再回来同理）。
  test("一轮一轮往上加，不是替换", () => {
    const base = { ...useStore.getState(), usage: null, cost: 0 };
    const once = reduceConv(base, turnUsage(100, 0.01));
    const twice = reduceConv({ ...base, ...once }, turnUsage(5, 0.02));
    expect(twice.usage).toMatchObject({
      input_tokens: 105,
      output_tokens: 20,
      cache_read_tokens: 1800,
      cache_write_tokens: 40,
    });
    expect(twice.cost).toBeCloseTo(0.03);
  });

  // 事件的账由后端按会话落了一份（core 的 `usage.rs`）：打开会话时先接上，
  // 之后的 `turn_usage` 再往上加。
  test("切回一条会话时把后端那份累计账接上", () => {
    useStore.getState().beginSession({
      session_id: "s-usage",
      model: "m",
      model_ref: "ch/m",
      cwd: "/tmp",
      history: [],
      goal: null,
      changes: [],
      usage: {
        input_tokens: 1000,
        output_tokens: 200,
        thinking_tokens: 50,
        cache_read_tokens: 5000,
        cache_write_tokens: 300,
        cost: 0.1234,
      },
    } as CreatedSession);
    expect(useStore.getState().usage).toMatchObject({
      input_tokens: 1000,
      output_tokens: 200,
      cache_read_tokens: 5000,
      cache_write_tokens: 300,
    });
    expect(useStore.getState().cost).toBeCloseTo(0.1234);
  });

  test("还没跑过一轮的会话不摆出零账", () => {
    useStore.getState().beginSession({
      session_id: "s-empty",
      model: "m",
      cwd: "/tmp",
      history: [],
      goal: null,
      changes: [],
      usage: {
        input_tokens: 0,
        output_tokens: 0,
        thinking_tokens: 0,
        cache_read_tokens: 0,
        cache_write_tokens: 0,
        cost: 0,
      },
    } as CreatedSession);
    expect(useStore.getState().usage).toBeNull();
    expect(useStore.getState().cost).toBe(0);
  });
});

describe("提示分级", () => {
  // 轻提示几秒就走、不进顶部横幅；要挂在顶部的照旧进 `notice`。
  test("transient 的 notice 不进顶部横幅", () => {
    const conv = { ...useStore.getState(), notice: null };
    const transient = reduceConv(conv, {
      type: "notice",
      message: "模型已切换为 deepseek-flash",
      level: "transient",
    });
    expect(transient.notice).toBeUndefined();
    const persistent = reduceConv(conv, {
      type: "notice",
      message: "当前渠道不支持这些服务端工具",
    });
    expect(persistent.notice).toBe("当前渠道不支持这些服务端工具");
  });
});
