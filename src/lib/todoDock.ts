// 底栏那条待办进度「该不该出现」。
//
// 单独拎出来是因为这里的规则不只管渲染，还是这条例的一条产品约定：
//
// - 叉掉 = 「这一轮别再拿这个烦我」，不是关闭功能。所以归属按**轮**算：换会话、
//   进到下一轮，它自己回来。
// - 全部完成后停 6 秒再说声「做完了」，然后自己收起 —— 这段时间是给用户看的，
//   不收起会让人分不清「还要做」和「已经做完」。
//
// 这两件事以前挤在一个 `dismissed` 布尔里，结果进行中点叉毫无反应：渲染门槛写的是
// `allDone && dismissed`，`dismissed` 只有做完那 6 秒里才被读。这里把它拆成
// 「本轮叉掉的 key」与「做完自动收起」两个状态。

import type { TodoView } from "./api/types";

/**
 * 一条清单归哪一轮。`sessionId` 也要算进去 —— 不然后一条会话的清单会继承前一条
 * 会话里叉掉的状态，明明在干活、进度条却不出现。
 */
export function todoRoundKey(sessionId: string | null, turn: number | undefined): string {
  return `${sessionId ?? ""}#${turn ?? -1}`;
}

/** 空清单不算「做完」：一条都没有时这个条本来就不该渲染。 */
export function allTodosDone(todos: TodoView[]): boolean {
  return todos.length > 0 && todos.every((t) => t.status === "completed");
}

export type TodoDockState = {
  todos: TodoView[];
  /** 当前所属的那一轮，见 `todoRoundKey`。 */
  round: string;
  /** 用户叉掉时所在的那一轮；`null` = 还没叉过。 */
  dismissedRound: string | null;
  /** 全部完成、停够 6 秒之后自己收起来了。 */
  autoHidden: boolean;
};

export function todoDockOpen(s: TodoDockState): boolean {
  // 没清单就没这条：它讲的是「此刻进行到哪」，没有进行中的东西就别占版面。
  if (s.todos.length === 0) return false;
  // 做完停够时间，自己让位。
  if (allTodosDone(s.todos) && s.autoHidden) return false;
  // 本轮叉过就一直不出现，直到下一轮开始（`round` 变了，这条自然失效）。
  return s.dismissedRound !== s.round;
}
