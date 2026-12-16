import { describe, expect, test } from "bun:test";
import type { Item, Turn, TurnChanges } from "../store";
import type { ToolFileView } from "./api/session";
import { changedFiles, changedSince, normalizePath } from "./changesView";

/** 一次成功的工具调用。 */
function tool(name: string, args: unknown, ok = true): Item {
  return {
    kind: "tool",
    callId: `${name}-${Math.random()}`,
    name,
    args,
    result: ok ? { ok: true, content: "", elapsedMs: 0 } : { ok: false, content: "", elapsedMs: 1 },
  };
}

function assistant(turn: number | undefined, items: Item[]): Turn {
  return { role: "assistant", turn, items };
}

/** 后端按轮报上来的文件工具编辑（含子 agent 的调用）。 */
function edit(path: string, kind: "write" | "edit" = "write"): ToolFileView {
  return { path, kind };
}

function changes(files: string[] = [], tool_files: ToolFileView[] = []): TurnChanges {
  return { files, tool_files };
}

const CWD = "/work/proj";

describe("normalizePath", () => {
  test("去掉 cwd 前缀、./ 与反斜杠", () => {
    expect(normalizePath("/work/proj/a.txt", CWD)).toBe("a.txt");
    expect(normalizePath("./a.txt", CWD)).toBe("a.txt");
    expect(normalizePath("src\\a.ts", CWD)).toBe("src/a.ts");
    expect(normalizePath("C:\\work\\proj\\a.txt", "C:\\work\\proj")).toBe("a.txt");
  });

  test("cwd 之外的同名前缀不算子路径", () => {
    expect(normalizePath("/work/proj2/a.txt", CWD)).toBe("/work/proj2/a.txt");
  });
});

describe("changedFiles", () => {
  test("默认：监听补上工具没报过的文件，标为「变更」", () => {
    const files = changedFiles([tool("write_file", { path: "a.txt" })], ["b.txt"], [], CWD);
    expect(files).toEqual([
      { path: "a.txt", kind: "write", count: 1 },
      { path: "b.txt", kind: "other", count: 1 },
    ]);
  });

  test("只统计文件工具时，监听独有的文件整条消失", () => {
    const files = changedFiles([tool("write_file", { path: "a.txt" })], ["b.txt"], [], CWD, true);
    expect(files).toEqual([{ path: "a.txt", kind: "write", count: 1 }]);
  });

  test("子 agent 的编辑只有后端报得上来：只统计文件工具时也在清单里", () => {
    const files = changedFiles([], ["sub.txt"], [edit("sub.txt", "edit")], CWD, true);
    expect(files).toEqual([{ path: "sub.txt", kind: "edit", count: 1 }]);
  });

  test("同一个主对话编辑既在参数里又在后端里：只算一条、不重复计数", () => {
    const files = changedFiles(
      [tool("write_file", { path: "a.txt" })],
      [],
      [edit("a.txt", "write")],
      CWD,
      true,
    );
    expect(files).toEqual([{ path: "a.txt", kind: "write", count: 1 }]);
  });

  test("后端报的文件工具编辑在默认模式下也带「写入 / 修改」标签", () => {
    const files = changedFiles([], ["a.txt"], [edit("a.txt", "write")], CWD);
    expect(files).toEqual([{ path: "a.txt", kind: "write", count: 1 }]);
  });

  test("同一个文件两边都报过只算一条，标签用工具的", () => {
    const files = changedFiles([tool("edit_file", { path: "./a.txt" })], ["a.txt"], [], CWD, true);
    expect(files).toEqual([{ path: "a.txt", kind: "edit", count: 1 }]);
  });

  test("失败的调用与还在跑的调用都不算", () => {
    const running: Item = {
      kind: "tool",
      callId: "t1",
      name: "write_file",
      args: { path: "a.txt" },
    };
    const files = changedFiles(
      [tool("write_file", { path: "b.txt" }, false), running],
      [],
      [],
      CWD,
      true,
    );
    expect(files).toEqual([]);
  });

  test("也认 file_path 参数与绝对路径", () => {
    const files = changedFiles(
      [tool("write_file", { file_path: "/work/proj/nested/a.txt" })],
      [],
      [],
      CWD,
      true,
    );
    expect(files).toEqual([{ path: "nested/a.txt", kind: "write", count: 1 }]);
  });

  test("cwd 之外的写入也列出来（工具那一份是唯一线索）", () => {
    const files = changedFiles([tool("write_file", { path: "/tmp/x.txt" })], [], [], CWD, true);
    expect(files).toEqual([{ path: "/tmp/x.txt", kind: "write", count: 1 }]);
  });

  test("同一文件多次调用累加计数，标签取更强的那个", () => {
    const files = changedFiles(
      [tool("edit_file", { path: "a.txt" }), tool("write_file", { path: "a.txt" })],
      ["a.txt"],
      [edit("a.txt", "edit")],
      CWD,
    );
    expect(files).toEqual([{ path: "a.txt", kind: "write", count: 2 }]);
  });
});

describe("changedSince", () => {
  const turns: Turn[] = [
    { role: "user", text: "改一下", turn: 0 },
    assistant(0, [tool("write_file", { path: "old.txt" })]),
    assistant(1, [tool("edit_file", { path: "new.txt" })]),
  ];
  const changed: Record<number, TurnChanges> = {
    0: changes(["watched-0.txt"], [edit("sub-0.txt", "edit")]),
    1: changes(["watched-1.txt"], [edit("sub-1.txt")]),
  };

  test("从头统计时两种来源都在", () => {
    const files = changedSince(turns, changed, 0, 0, CWD);
    expect(files.map((f) => f.path).sort()).toEqual([
      "new.txt",
      "old.txt",
      "sub-0.txt",
      "sub-1.txt",
      "watched-0.txt",
      "watched-1.txt",
    ]);
  });

  test("起点之后只算那一轮及以后", () => {
    const files = changedSince(turns, changed, 1, 0, CWD);
    expect(files.map((f) => f.path).sort()).toEqual(["new.txt", "sub-1.txt", "watched-1.txt"]);
  });

  test("只统计文件工具时，起点之后只剩工具改过的（含子 agent）", () => {
    const files = changedSince(turns, changed, 1, 0, CWD, true);
    expect(files).toEqual([
      { path: "new.txt", kind: "edit", count: 1 },
      { path: "sub-1.txt", kind: "write", count: 1 },
    ]);
  });

  test("清空时跳过起点那一轮里已有的 item", () => {
    const files = changedSince(turns, changed, 0, 1, CWD, true);
    expect(files.map((f) => f.path).sort()).toEqual(["new.txt", "sub-0.txt", "sub-1.txt"]);
  });

  test("没有轮次号的助手轮只在从头统计时算", () => {
    const odd: Turn[] = [assistant(undefined, [tool("write_file", { path: "a.txt" })])];
    expect(changedSince(odd, {}, 0, 0, CWD, true)).toHaveLength(1);
    expect(changedSince(odd, {}, 2, 0, CWD, true)).toHaveLength(0);
  });
});
