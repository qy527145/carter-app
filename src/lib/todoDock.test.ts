import { describe, expect, test } from "bun:test";

import type { TodoView } from "./api/types";
import { allTodosDone, todoDockOpen, todoRoundKey } from "./todoDock";

function todo(status: TodoView["status"], content = "x"): TodoView {
  return { content, active_form: content, status };
}

const ROUND = todoRoundKey("s1", 3);

describe("todoRoundKey", () => {
  test("下一轮是另一个 key", () => {
    expect(todoRoundKey("s1", 4)).not.toBe(ROUND);
  });

  test("换会话是另一个 key", () => {
    expect(todoRoundKey("s2", 3)).not.toBe(ROUND);
  });

  test("没有会话 / 没有轮次时也有稳定的 key", () => {
    expect(todoRoundKey(null, undefined)).toBe(todoRoundKey(null, undefined));
    expect(todoRoundKey(null, undefined)).not.toBe(todoRoundKey("s1", undefined));
  });
});

describe("allTodosDone", () => {
  test("全部完成才算", () => {
    expect(allTodosDone([todo("completed"), todo("completed")])).toBe(true);
  });

  test("还有 pending / in_progress 就不算", () => {
    expect(allTodosDone([todo("completed"), todo("pending")])).toBe(false);
    expect(allTodosDone([todo("in_progress")])).toBe(false);
  });

  test("空清单不算做完", () => {
    expect(allTodosDone([])).toBe(false);
  });
});

describe("todoDockOpen", () => {
  test("没有清单时不占版面", () => {
    expect(todoDockOpen({ todos: [], round: ROUND, dismissedRound: null, autoHidden: false })).toBe(
      false,
    );
  });

  test("进行中默认出现", () => {
    expect(
      todoDockOpen({
        todos: [todo("completed"), todo("pending")],
        round: ROUND,
        dismissedRound: null,
        autoHidden: false,
      }),
    ).toBe(true);
  });

  test("进行中叉掉，本轮不再出现", () => {
    expect(
      todoDockOpen({
        todos: [todo("completed"), todo("pending")],
        round: ROUND,
        dismissedRound: ROUND,
        autoHidden: false,
      }),
    ).toBe(false);
  });

  test("下一轮开始时自己回来", () => {
    expect(
      todoDockOpen({
        todos: [todo("pending")],
        round: todoRoundKey("s1", 4),
        dismissedRound: ROUND,
        autoHidden: false,
      }),
    ).toBe(true);
  });

  test("换会话时自己回来", () => {
    expect(
      todoDockOpen({
        todos: [todo("pending")],
        round: todoRoundKey("s2", 3),
        dismissedRound: ROUND,
        autoHidden: false,
      }),
    ).toBe(true);
  });

  test("全部完成、停够时间之后收起", () => {
    expect(
      todoDockOpen({
        todos: [todo("completed")],
        round: ROUND,
        dismissedRound: null,
        autoHidden: true,
      }),
    ).toBe(false);
  });

  test("收起之后又冒出未完成项：重新出现", () => {
    expect(
      todoDockOpen({
        todos: [todo("completed"), todo("pending")],
        round: ROUND,
        dismissedRound: null,
        autoHidden: true,
      }),
    ).toBe(true);
  });
});
