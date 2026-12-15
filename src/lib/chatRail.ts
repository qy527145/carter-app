// 对话右侧的「我的消息」刻度轨，以及底部「上一条 / 下一条我的消息」的落点计算。
//
// 一套长对话里，人真正会回去找的是**自己说过的话**：模型那几千字回答只是在解释它。
// 所以轨上只标用户轮，跳转也只在这些轮之间走。
//
// 这里只放纯计算（哪几条上榜、视口顶线落在第几条上），DOM 一处不碰 —— 这些判断
// 值得单独测：一条长回答把两句提问隔开时，「上一条」到底该落到哪一句，靠肉眼试
// 是试不出来的。

/**
 * 从 `count` 条里均匀抽不超过 `max` 条，返回下标（升序，首尾必取）。
 *
 * 一千九百轮的会话不可能一轮一道刻度：300px 高的轨上，每条不到半个像素，看得见
 * 的和看不见的都是噪声。抽稀之后这道轨是「地图」，精确定位交给「上一条」按钮。
 */
export function sampleIndexes(count: number, max: number): number[] {
  if (count <= 0 || max <= 0) return [];
  if (count <= max) return Array.from({ length: count }, (_, i) => i);
  if (max === 1) return [count - 1];
  const out: number[] = [];
  const last = count - 1;
  for (let i = 0; i < max; i++) {
    const at = Math.round((i * last) / (max - 1));
    if (out[out.length - 1] !== at) out.push(at);
  }
  return out;
}

/**
 * 视口顶线落在第几条上：`tops` 是每条相对视口顶的距离（向上滚过的为负，升序）。
 * 返回最后一个 `top <= line` 的下标；都还在下面时返回 -1。
 *
 * 二分是因为它会被滚动事件按帧调用 —— 一百来条线性扫一遍其实也够快，但没必要。
 */
export function indexAt(tops: number[], line: number): number {
  let lo = 0;
  let hi = tops.length - 1;
  let ans = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (tops[mid] <= line) {
      ans = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  return ans;
}

/**
 * 「上一条我的消息」该落到哪一条。
 *
 * 正在读的那一句已经贴在视口顶上（`top >= line - tol`）时再往上一条 —— 否则点了
 * 没反应，人会以为按钮坏了；那句已经被上面几屏回答推远了，就回到它本身。
 */
export function stepBack(tops: number[], line: number, tol = 24): number | null {
  const at = indexAt(tops, line);
  if (at < 0) return null;
  return tops[at] >= line - tol ? (at > 0 ? at - 1 : null) : at;
}

/**
 * 「下一条我的消息」该落到哪一条。与 `stepBack` 对称：已经在视口顶上的那一句不算
 * 「下一条」，跳过它。
 */
export function stepForward(tops: number[], line: number, tol = 24): number | null {
  const at = indexAt(tops, line);
  let next = at + 1;
  if (next < tops.length && tops[next] <= line + tol) next += 1;
  return next < tops.length ? next : null;
}
