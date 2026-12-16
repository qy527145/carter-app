// 对话底栏「变更 N 个文件」这张清单的纯计算：合并两种来源、按轮次筛、只留哪些。
//
// 组件在 `components/chat/changes.tsx`，这里不碰 React —— 合并规则值得单独测：
// 同一个文件同时被 `write_file` 和 `bash` 改过时算一条还是两条、标签算谁，
// 靠肉眼点界面是试不出来的。
//
// ## 两种来源
//
// 1. 文件系统监听（`changedByTurn`，后端 `changes.rs`）是**权威集合** ——
//    不管谁写的、用什么写的，只要落在工作目录下就能看见；
// 2. 成功的 `write_file` / `edit_file` 参数补 cwd 之外的写入，并给出更具体的标签。
//
// 「只统计文件工具改过的」（设置 `changes_tools_only`）打开时，第 1 种来源整个
// 不进清单：监听只知道「变了」，说不出是谁改的；工具参数才知道。

import type { Item, Turn } from "../store";

/**
 * 一条「本轮动过这个文件」的记录。
 *
 * `kind` 只影响**来源标签**：`write` / `edit` 来自成功的 `write_file` / `edit_file`
 * 调用，`other` 表示只有文件系统监听看见了（`bash`、python、MCP、子进程…）。
 * 清单默认以监听为准，工具参数补两件事：cwd 之外的写入，以及更具体的标签。
 */
export type ChangedFile = { path: string; kind: "write" | "edit" | "other"; count: number };

/** 同一路径被多种方式改过时，标签取更强的那个。 */
const KIND_RANK: Record<ChangedFile["kind"], number> = { other: 1, edit: 2, write: 3 };

function argStr(args: unknown, key: string): string | null {
  if (args && typeof args === "object" && key in args) {
    const v = (args as Record<string, unknown>)[key];
    if (typeof v === "string") return v;
  }
  return null;
}

/**
 * 路径对齐：工具参数可能是 `./a.txt`、绝对路径或 Windows 反斜杠，监听器给的是
 * 相对 cwd 的 `/` 分隔路径。两边不化成同一形状，同一个文件就会占两行。
 */
export function normalizePath(raw: string, cwd: string): string {
  let p = raw.trim().replace(/\\/g, "/");
  const root = cwd.replace(/\\/g, "/").replace(/\/+$/, "");
  if (root && p.startsWith(`${root}/`)) p = p.slice(root.length + 1);
  while (p.startsWith("./")) p = p.slice(2);
  return p;
}

/**
 * 合并两种来源，得到这一轮真正动过的文件。
 *
 * 1. 成功的 `write_file` / `edit_file` 参数给出具体标签，补 cwd 之外的写入；
 * 2. 文件系统监听补「没被任何工具报过」的那些。
 *
 * 同一个文件两边都有时只算一条：计数用工具调用次数，监听不重复累加。
 * `toolsOnly` 打开时只要第 1 种 —— 那些正是「文件工具标记过」的文件。
 */
export function changedFiles(
  items: Item[],
  watched: string[],
  cwd: string,
  toolsOnly = false,
): ChangedFile[] {
  const byPath = new Map<string, ChangedFile>();
  const add = (raw: string, kind: ChangedFile["kind"], count: number) => {
    const path = normalizePath(raw, cwd);
    if (!path) return;
    const prev = byPath.get(path);
    if (prev) {
      prev.count += count;
      // 先 write 再 edit 的文件仍标「写入」：同一条路径的语义不要来回跳。
      if (KIND_RANK[kind] > KIND_RANK[prev.kind]) prev.kind = kind;
    } else {
      byPath.set(path, { path, kind, count });
    }
  };

  for (const item of items) {
    if (item.kind !== "tool") continue;
    // 失败的调用没改到磁盘；还在跑（没有结果）的先不算，等结果回来再说。
    if (!item.result?.ok) continue;
    if (item.name !== "write_file" && item.name !== "edit_file") continue;
    const path = argStr(item.args, "path") ?? argStr(item.args, "file_path");
    if (path) add(path, item.name === "write_file" ? "write" : "edit", 1);
  }

  // 只要文件工具改过的：监听结果说不出作者，整个不进清单。
  // 同一个文件若也被工具改过，上面那一轮已经收进来了。
  if (!toolsOnly) {
    for (const path of watched) {
      const key = normalizePath(path, cwd);
      if (key && !byPath.has(key)) byPath.set(key, { path: key, kind: "other", count: 1 });
    }
  }
  return [...byPath.values()];
}

/**
 * 统计起点（`since`）以来**一共**改了哪几个文件 —— 底栏变更条的内容。
 *
 * 不再按轮挂在每条回答末尾：长任务一轮接一轮地改，用户关心的是「到现在为止动过
 * 哪些」，而不是逐条回答往上翻着拼。同一个文件跨轮只算一行，计数累加。
 *
 * 实时那一轮的工具参数在 `turns` 里，监听结果在 `changedByTurn` 里（历史回看时
 * 靠它，事件不回放）。没有轮次号的助手轮（极端竞态）只在从头统计时算进去。
 *
 * 注意子 agent 的调用不在 `turns` 里（它们在 store 的 `agentTools`），所以
 * `toolsOnly` 打开时看不到子 agent 的写入 —— 那是这条清单的已知边界，界面上
 * 的设置项说明里写明了。
 */
export function changedSince(
  turns: Turn[],
  changedByTurn: Record<number, string[]>,
  since: number,
  skip: number,
  cwd: string,
  toolsOnly = false,
): ChangedFile[] {
  const counted = (turn: number | undefined) => (turn === undefined ? since === 0 : turn >= since);
  // 起点那一轮的前 `skip` 条是清空之前就有的（生成中途点的清空），跳过。
  let skipped = 0;
  const items = turns.flatMap((t) => {
    if (t.role !== "assistant" || !counted(t.turn)) return [];
    if (t.turn !== since || skipped >= skip) return t.items;
    const drop = Math.min(skip - skipped, t.items.length);
    skipped += drop;
    return t.items.slice(drop);
  });
  const watched = Object.entries(changedByTurn).flatMap(([k, v]) => (counted(Number(k)) ? v : []));
  return changedFiles(items, watched, cwd, toolsOnly);
}
