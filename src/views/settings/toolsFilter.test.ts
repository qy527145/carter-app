import { describe, expect, test } from "bun:test";
import { filterTools } from "./toolsFilter";

const rows = [
  {
    name: "bash",
    description: "在会话的工作目录里执行一条命令。命令超时后转后台继续跑。",
    note: "macOS",
  },
  {
    name: "carter_settings",
    description: "读写 Carter 桌面应用自己的设置。",
    note: "只在主对话 / 侧边聊天里挂上",
  },
  {
    name: "save_memory",
    description: "把值得跨会话记住的信息写进持久记忆。",
    note: null,
  },
];

const names = (q: string) => filterTools(rows, q).map((r) => r.name);

describe("filterTools", () => {
  test("空查询返回全部", () => {
    expect(names("")).toEqual(["bash", "carter_settings", "save_memory"]);
    expect(names("   ")).toEqual(["bash", "carter_settings", "save_memory"]);
  });

  test("按名字匹配，大小写不敏感", () => {
    expect(names("BASH")).toEqual(["bash"]);
    expect(names("carter")).toEqual(["carter_settings"]);
  });

  // 用户按下划线记名字的人不多：两种写法都要能搜到。
  test("下划线当词边界", () => {
    expect(names("carter settings")).toEqual(["carter_settings"]);
    expect(names("carter_settings")).toEqual(["carter_settings"]);
    expect(names("save memory")).toEqual(["save_memory"]);
  });

  // 只搜名字的话「记忆」「超时」这类词一个都命中不了，搜索框就成了摆设。
  test("说明里的中文也能搜", () => {
    expect(names("记忆")).toEqual(["save_memory"]);
    expect(names("超时")).toEqual(["bash"]);
    expect(names("桌面应用")).toEqual(["carter_settings"]);
  });

  test("note 也参与搜索", () => {
    expect(names("侧边聊天")).toEqual(["carter_settings"]);
  });

  test("多个词按 AND 收窄", () => {
    expect(names("carter 设置")).toEqual(["carter_settings"]);
    expect(names("bash 记忆")).toEqual([]);
  });

  test("没有命中时是空数组，不是全部", () => {
    expect(names("zzz")).toEqual([]);
  });

  test("不改动传入的数组", () => {
    const input = [...rows];
    filterTools(input, "");
    expect(input).toEqual(rows);
  });
});
