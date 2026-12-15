import { describe, expect, test } from "bun:test";

import type { TeamGoal, TeamTask, TeamTodo } from "./api";
import { contextKey, formatContext, parseContexts } from "./promptContext";
import { taskCard, taskHandoff } from "./teamUi";

const todo: TeamTodo = {
  id: "t-1",
  title: "子任务 A",
  status: "todo",
  status_label: "待办",
  priority: "P3",
  goal_id: "g-1",
  goal_title: "目标",
  blocked_reason: "",
  waiting_on: 0,
  ready: true,
};

describe("上下文卡片的身份", () => {
  test("ref 经过文本来回一趟不丢", () => {
    const card = taskCard(todo);
    const { contexts, rest } = parseContexts(formatContext(card));
    expect(contexts).toEqual([card]);
    expect(rest).toBe("");
  });

  test("看板交过来的卡片和待办条上的是同一张", () => {
    const goal = { id: "g-1", title: "目标" } as TeamGoal;
    const task = { ...todo, waiting_on: [] as string[] } as unknown as TeamTask;
    const [fromBoard] = parseContexts(taskHandoff(goal, task)).contexts;
    expect(contextKey(fromBoard)).toBe(contextKey(taskCard(todo)));
    expect(fromBoard).toEqual(taskCard(todo));
  });

  test("状态变了身份不变", () => {
    const later = taskCard({ ...todo, status_label: "进行中" });
    expect(contextKey(later)).toBe(contextKey(taskCard(todo)));
  });

  test("标题里长得像属性的字不会被当成 ref", () => {
    const card = taskCard({ ...todo, title: 'a ref="x" ref=' });
    const [back] = parseContexts(formatContext(card)).contexts;
    expect(back.ref).toBe("t-1");
    expect(back.title).toBe(card.title);
  });

  test("旧版本写下的标签没有 ref，照样能解析", () => {
    const { contexts } = parseContexts(
      '<carter-context kind="goal" title="目标">\n正文\n</carter-context>',
    );
    expect(contexts).toEqual([{ kind: "goal", title: "目标", body: "正文" }]);
  });
});

describe("卡片只在消息尾部才算卡片", () => {
  const card = formatContext(taskCard(todo));

  test("内嵌在正文里的标签是原文，不是卡片", () => {
    // 「从历史初始化」真实发出去过的那条任务书：历史摘录里躺着一枚旧卡片。
    // 以前它会变成一条任务书消息顶上的一张「新建目标」卡片。
    const prompt =
      "【建立个人档案】读本机的个人数据和最近的对话，写出第一版档案。\n\n" +
      "### 会话 93441a72（2026-11-04，project_test）\n" +
      "- 新建一个目标并创建几个测试用的任务\n" +
      '<carter-context kind="goal" title="新建目标">\n' +
      "帮我在团队目录里建一个目标。\n" +
      "</carter-context>\n\n" +
      "### 会话 617acf06（2026-11-01，xuqiao）\n" +
      "- 用 html 格式，画一只骑自行车的鹈鹕。";
    const { contexts, rest } = parseContexts(prompt);
    expect(contexts).toEqual([]);
    expect(rest).toBe(prompt);
  });

  test("正文后面跟着的卡片照旧认出来", () => {
    const { contexts, rest } = parseContexts(`接着做这个\n${card}`);
    expect(contexts).toEqual([taskCard(todo)]);
    expect(rest).toBe("接着做这个");
  });

  test("卡片后面还有图片引用，仍然是卡片", () => {
    // `[img:…]` 排在卡片后面 —— 它是拼装里最后一截，不该把卡片顶成正文。
    const { contexts, rest } = parseContexts(`${card}\n[img:ab12cd.png]`);
    expect(contexts).toEqual([taskCard(todo)]);
    expect(rest).toBe("[img:ab12cd.png]");
  });

  test("几张卡片连着，一起认", () => {
    const other = formatContext({ kind: "board", title: "新建看板", body: "帮我建一块看板。" });
    const { contexts } = parseContexts(`${card}\n${other}`);
    expect(contexts.map((c) => c.title)).toEqual(["子任务 A", "新建看板"]);
  });

  test("卡片后面又说了话，那串就不是卡片", () => {
    // 输入框不会拼出这种形态；真出现时宁可当原文，也不要在消息顶上凭空造卡片。
    const text = `${card}\n再补一句`;
    const { contexts, rest } = parseContexts(text);
    expect(contexts).toEqual([]);
    expect(rest).toBe(text);
  });

  test("槽位里夹着认不出的种类，前面那串卡片仍然认", () => {
    const odd = '<carter-context kind="unknown" title="别的">\n正文\n</carter-context>';
    const { contexts, rest } = parseContexts(`${card}\n${odd}`);
    expect(contexts).toEqual([taskCard(todo)]);
    // 认不出的那块留给正文：它是原文，不是一张能点的卡片。
    expect(rest).toBe(odd);
  });
});
