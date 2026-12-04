// 只填了模型名时，顺手把 meta 绑上。
//
// 渠道编辑框里要填三样东西，而真正决定「上下文窗口 / 能力 / 价格」的只有 meta ——
// 名字和目录 id 又常常对不上（`claude-fable-5-2` 是 id，`claude-fable-5.2` 是别的
// 转售商的写法）。让用户为了一个 id 再去开一次搜索框，是这一栏最容易卡住的地方。
//
// 所以：显示名一停手（500ms），后端按名字在目录里找一条最可能的条目，直接填进
// meta，并把块名留成用户写的那个。找不到就什么都不做 —— 那一行照旧显示「未绑
// 元数据」，人还能手动绑。**不做第二遍猜测**：同一个名字只试一次，用户删掉自动
// 填好的 meta 也是他的意思，别跟他抢。
//
// 中转站（认不出是目录里哪一家）同样适用：匹配不依赖 `catalogProvider`，名字对
// 得上哪个原厂条目就绑哪个，这正是「同名模型在几十家转售商下都有」时想要的结果。

import { useEffect, useRef } from "react";
import { matchModelMetas } from "../../lib/api";

/**
 * `meta` 缺服务商（`/claude-fable-5-2`）。
 *
 * 这种值目录里永远查不到，等于没绑 —— 早先换 base_url 时拿上一家的目录拼出来的
 * 就是它。界面上按「未绑定」对待，自动绑定会把它换成完整的 `服务商/模型id`。
 */
export function metaLacksProvider(meta: string): boolean {
  const m = meta.trim();
  return m.startsWith("/") || (m.includes("/") && m.split("/")[0].trim() === "");
}

/**
 * 这一行现在等不等一个 meta：有名字，但没有 meta、或者 meta 缺服务商。
 *
 * `auto` 记着「哪个名字被自动绑成了哪条 meta」。当前 meta 正是**别的名字**绑出来的
 * 时候，它同样算「等着」—— 用户还在敲名字（`deepseek-v4-flash` 敲到一半停手 500ms
 * 就绑上了，接着敲完 `-0731`），这条 meta 已经不是它了，得按新名字重绑一次。
 * 用户自己手写的 meta 不在 `auto` 里，永远不会被这样换成别的。
 */
export function needsAutoMeta(
  row: { name: string; meta: string },
  auto: ReadonlyMap<string, string> = new Map(),
): boolean {
  const name = row.name.trim();
  if (!name) return false;
  const meta = row.meta.trim();
  if (meta === "" || metaLacksProvider(meta)) return true;
  for (const [n, m] of auto) {
    if (m === meta && n !== name) return true;
  }
  return false;
}

/**
 * 这一轮要查哪些名字：还等着 meta、且没为这个**名字**试过。
 *
 * `tried` 记的是「试过的名字」而不是「试过的行」—— 行是按位置存在的，用户在同一
 * 行里把名字从 `opus` 改成 `claude-opus-5-5` 之后值得再试一次。
 */
export function pendingNames(
  rows: { name: string; meta: string }[],
  tried: ReadonlySet<string>,
  auto: ReadonlyMap<string, string> = new Map(),
): string[] {
  const out = new Set<string>();
  for (const r of rows) {
    if (!needsAutoMeta(r, auto)) continue;
    const n = r.name.trim();
    if (!tried.has(n)) out.add(n);
  }
  return [...out];
}

/**
 * 名字停手 500ms 就去目录里对一次，命中的填进 meta。
 *
 * `onMatch(name, meta)` 由调用方决定落到哪一行 —— 响应回来时用户可能已经改了名字
 * 或者自己手绑了一条，所以只有**名字仍然一致、且这一行还等着**的才该被打上。
 */
export function useAutoMetaBind(
  rows: { name: string; meta: string }[],
  onMatch: (name: string, meta: string) => void,
  hint: string | null,
  enabled = true,
): void {
  /** 已经为哪些名字查过（查过但没对上也算查过）。 */
  const tried = useRef<Set<string>>(new Set());
  /** 自动绑出来的 `名字 → meta`，用来识别「名字改了、meta 还是上一个名字的」。 */
  const auto = useRef<Map<string, string>>(new Map());
  // 回调与行数据每次渲染都是新的，但只有**内容**变了才该重新计时 —— 否则父组件的
  // 任何一次渲染（比如一批 meta 查完）都会把 500ms 的计时器打回原点。
  const latest = useRef({ rows, onMatch });
  latest.current = { rows, onMatch };
  const key = rows.map((r) => `${r.name}\u0000${r.meta}`).join("\n");

  // biome-ignore lint/correctness/useExhaustiveDependencies: 行数据与回调走 ref（见上），依赖只认内容 key
  useEffect(() => {
    if (!enabled) return;
    const names = pendingNames(latest.current.rows, tried.current, auto.current);
    if (names.length === 0) return;
    const timer = setTimeout(() => {
      for (const n of names) tried.current.add(n);
      matchModelMetas(names, hint)
        .then((matches) => {
          for (const m of matches) {
            if (!m.meta || m.match_kind === "none") continue;
            const row = latest.current.rows.find((r) => r.name.trim() === m.name);
            if (!row || !needsAutoMeta(row, auto.current)) continue;
            auto.current.set(m.name, m.meta);
            latest.current.onMatch(m.name, m.meta);
          }
        })
        // 目录还没拉过 / 缓存坏了：这一行留给人手动绑，别把它标成「试过了」，
        // 用户刷新完目录之后再敲同一个名字还能生效。
        .catch(() => {
          for (const n of names) tried.current.delete(n);
        });
    }, 500);
    return () => clearTimeout(timer);
  }, [key, hint, enabled]);
}
