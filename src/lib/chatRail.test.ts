import { describe, expect, test } from "bun:test";
import { indexAt, sampleIndexes, stepBack, stepForward } from "./chatRail";

describe("sampleIndexes", () => {
  test("条数不足上限时全部保留", () => {
    expect(sampleIndexes(3, 8)).toEqual([0, 1, 2]);
    expect(sampleIndexes(8, 8)).toEqual([0, 1, 2, 3, 4, 5, 6, 7]);
  });

  test("超过上限时首尾必取、下标严格递增", () => {
    const out = sampleIndexes(100, 12);
    expect(out[0]).toBe(0);
    expect(out[out.length - 1]).toBe(99);
    expect(out.length).toBeLessThanOrEqual(12);
    for (let i = 1; i < out.length; i++) expect(out[i]).toBeGreaterThan(out[i - 1]);
  });

  test("上限为 1 时只留最后一条（最新的一句最有用）", () => {
    expect(sampleIndexes(50, 1)).toEqual([49]);
  });

  test("空会话 / 非法上限返回空", () => {
    expect(sampleIndexes(0, 10)).toEqual([]);
    expect(sampleIndexes(5, 0)).toEqual([]);
  });
});

describe("indexAt", () => {
  const tops = [-800, -300, 40, 600];

  test("顶线落在两条之间时取上面那条", () => {
    expect(indexAt(tops, 0)).toBe(1);
    expect(indexAt(tops, 50)).toBe(2);
  });

  test("正好压在顶线上算这一条", () => {
    expect(indexAt(tops, 40)).toBe(2);
  });

  test("都在视口下面时返回 -1", () => {
    expect(indexAt(tops, -2000)).toBe(-1);
  });

  test("空列表返回 -1", () => {
    expect(indexAt([], 0)).toBe(-1);
  });
});

describe("stepBack", () => {
  const tops = [-900, -200, 12, 800];

  test("正在读的那句被回答推远了：回到它本身", () => {
    // 第二条（-200）已经滚上去 200px，说明人正在读它下面的回答。
    expect(stepBack(tops, 0)).toBe(1);
  });

  test("那句贴在顶上时再往上一条", () => {
    expect(stepBack([-500, 12, 800], 12)).toBe(0);
  });

  test("已经在第一条上：没有上一条", () => {
    expect(stepBack([5, 300], 5)).toBeNull();
  });

  test("所有消息都在下面：没有上一条", () => {
    expect(stepBack([300, 900], 0)).toBeNull();
  });
});

describe("stepForward", () => {
  const tops = [-900, -200, 12, 800];

  test("下一条是顶线下面最近的一条", () => {
    expect(stepForward(tops, -250)).toBe(1);
  });

  test("只露出一点的那条也算「已经在这条上」，往下一条走", () => {
    // 12px 在容差内 —— 它其实就贴在人眼前，再跳过去等于没动。
    expect(stepForward(tops, 0)).toBe(3);
  });

  test("已经贴在顶上的那条跳过", () => {
    expect(stepForward(tops, 12)).toBe(3);
  });

  test("没有更下面的消息时返回 null", () => {
    expect(stepForward(tops, 800)).toBeNull();
  });
});
