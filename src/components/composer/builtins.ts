// 内置命令：名单、拆分与执行。
//
import { tr } from "../../lib/i18nContext";
import * as ops from "../../lib/sessionOps";
import { useStore } from "../../store";

// 从 `Composer.tsx` 拆出来 —— 这一摊只是「回车时先把 /name 认出来，能自己
// 做的就自己做」，与输入框的草稿、光标、附件都不相干。名单与后端
// `input.rs::GUI_BUILTINS` 必须一一对应，单独放一处也好看清。

// ---------------------------------------------------------------------------
// 内置命令的执行
// ---------------------------------------------------------------------------

/**
 * 本应用真能执行的内置命令名。
 *
 * 与后端 `crates/carter-app-core/src/input.rs::GUI_BUILTINS` 是同一份名单 ——
 * 那边决定菜单里显示什么，这边决定打出来能不能执行。多一个少一个都会让
 * 「菜单里有、打了没用」或反过来。
 */
export const BUILTIN_NAMES = new Set([
  "new",
  "model",
  "cwd",
  "fork",
  "btw",
  "side",
  "goal",
  "compact",
  "export",
  "settings",
  "help",
]);

/**
 * 把 `/name args` 拆出来，`name` 不是内置命令就返回 null。
 *
 * 只认第一个词，且必须是名单里的名字：`/usr/bin/env` 这种路径、以及用户放在
 * `~/.carter/commands/` 里的自定义命令名都不该在这里被拦下来（它们要么该发给模型，
 * 要么该由后端展开）。
 */
export function builtinOf(text: string): { name: string; args: string } | null {
  if (!text.startsWith("/")) return null;
  const rest = text.slice(1);
  const cut = rest.search(/\s/);
  const name = (cut < 0 ? rest : rest.slice(0, cut)).toLowerCase();
  if (!BUILTIN_NAMES.has(name)) return null;
  return { name, args: cut < 0 ? "" : rest.slice(cut + 1).trim() };
}

/** 执行一个内置命令要用到的几件事（都是 Composer 里的局部函数）。 */
export type BuiltinCtx = {
  setNotice: (m: string | null) => void;
  addUserTurn: (t: string) => void;
};

/**
 * 内置命令的执行结果。三态而不是 `boolean`：`/goal` 不带参数时要把命令名摆回
 * 输入框让用户接着打目标正文，那既不是「执行完了」也不是「不认识这条命令」。
 */
export type BuiltinResult = "done" | "needs-args" | "unhandled";

/**
 * 执行一个内置命令。
 *
 * 这些命令**不进对话文本** —— 它们不是给模型看的内容。名字与说明来自后端的
 * `GUI_BUILTINS`，那边只列本应用真做得到的，所以这里必须每一项都有着落。
 */
export function runBuiltin(name: string, args: string, ctx: BuiltinCtx): BuiltinResult {
  switch (name) {
    case "new":
      ops.newSession();
      return "done";
    case "fork": {
      const id = useStore.getState().sessionId;
      if (id) void ops.fork(id);
      return "done";
    }
    case "export": {
      const id = useStore.getState().sessionId;
      if (id) void ops.export_(id, "markdown");
      return "done";
    }
    case "settings":
      useStore.getState().setView("settings");
      return "done";
    case "model":
      ctx.setNotice(
        tr("点输入框下方的模型名即可切换", "Click the model name below the composer to switch"),
      );
      return "done";
    case "cwd":
      ctx.setNotice(
        tr(
          "点输入框下方的工作目录即可切换（会新开一个会话）",
          "Click the working directory below the composer to switch (starts a new chat)",
        ),
      );
      return "done";
    case "btw":
    case "side":
      // 带上参数的话，那几句话就是侧边聊天的第一问。
      void ops.openSideChat(args);
      return "done";
    case "goal":
      return runGoal(args, ctx);
    case "compact": {
      const id = useStore.getState().sessionId;
      if (!id) ctx.setNotice(tr("会话还没就绪", "Chat not ready"));
      else {
        ops.compact(id);
        if (useStore.getState().streaming)
          ctx.setNotice(
            tr("这一轮跑完之后压缩上下文", "Context will be compacted after this turn"),
          );
      }
      return "done";
    }
    case "help":
      ctx.addUserTurn(HELP_TEXT);
      return "done";
    default:
      return "unhandled";
  }
}

/**
 * `/goal` 的几种形态。
 *
 * **命令不进对话文本**：目标由会话任务处理（改状态、落盘、决定要不要自动继续），
 * 它不是给模型看的一句话。假发一条用户气泡会让人以为「我说了这句」，而历史里并没有。
 */
function runGoal(args: string, ctx: BuiltinCtx): BuiltinResult {
  const id = useStore.getState().sessionId;
  if (!id) {
    ctx.setNotice(tr("会话还没就绪", "Chat not ready"));
    return "done";
  }
  const a = args.trim();
  if (!a) {
    // 无参数 = 查看。已有目标时目标条就在输入框上方，这里只需说清怎么改；
    // 还没有的话把输入框切回 `/goal `，让用户接着打目标正文。
    if (useStore.getState().goal) {
      ctx.setNotice(
        tr(
          "目标在上方那条里。用 `/goal <新的目标>` 改写正文，或点目标条上的按钮。",
          "The goal is in the bar above. Use `/goal <new goal>` to rewrite it, or use the buttons on the bar.",
        ),
      );
      return "done";
    }
    return "needs-args";
  }

  switch (a.toLowerCase()) {
    case "clear":
    case "cancel":
      ops.goal(id, { type: "clear" });
      return "done";
    case "pause":
      ops.goal(id, { type: "pause" });
      return "done";
    case "resume":
    case "continue":
      ops.goal(id, { type: "resume" });
      return "done";
    case "done":
    case "complete":
      ops.goal(id, { type: "complete" });
      return "done";
    default:
      // 其余一律当目标正文。想设一个正文恰好叫 `pause` 的目标？点目标条上的
      // 编辑按钮 —— 留一个例外比在这里猜「用户是不是想暂停」划算。
      ops.goal(id, { type: "set", objective: a });
      return "done";
  }
}

/** 把光标放到末尾（插完一段文字之后用）。 */
export function focusEnd(ta: HTMLTextAreaElement | null, pos: number) {
  if (!ta) return;
  requestAnimationFrame(() => {
    ta.focus();
    ta.setSelectionRange(pos, pos);
  });
}

export const HELP_TEXT = tr(
  [
    "可用命令：",
    "/new       开启新对话",
    "/model     切换模型（也可以点输入框下方的模型名）",
    "/cwd       切换工作目录（也可以点输入框下方路径）",
    "/fork      从当前会话派生新会话",
    "/btw       开一个不影响主对话的侧边聊天（可带上第一句：/btw 这个函数干嘛的）",
    "/goal      长任务目标：模型停下而目标没做完时会自动继续",
    "           /goal <目标> 设定    /goal pause | resume | done | clear",
    "/compact   压缩上下文：较早的对话换成一段摘要（输入框右下角的百分比也能点）",
    "/export    导出当前会话到下载目录",
    "/settings  打开设置",
    "/help      显示这段说明",
    "",
    "输入 / 开头会弹出命令菜单，@ 开头会弹出文件/目录引用菜单（目录可以一层层往下选），图片可以直接粘贴。",
    "另外 ~/.carter/commands/ 里的自定义命令（Markdown）也会出现在菜单里。",
  ].join("\n"),
  [
    "Available commands:",
    "/new       Start a new chat",
    "/model     Switch model (or click the model name below the composer)",
    "/cwd       Switch working directory (or click the path below the composer)",
    "/fork      Fork a new chat from this one",
    "/btw       Side chat that does not touch the main chat (may start with a question: /btw what does this function do)",
    "/goal      Long-run goal: auto-continues when the model stops before the goal is done",
    "           /goal <goal> set    /goal pause | resume | done | clear",
    "/compact   Compact context: older turns become a summary (the percentage at the bottom right works too)",
    "/export    Export this chat to Downloads",
    "/settings  Open settings",
    "/help      Show this help",
    "",
    "Type / for the command menu and @ for the file/directory reference menu (directories drill down); images can be pasted directly.",
    "Custom commands (Markdown) in ~/.carter/commands/ also appear in the menu.",
  ].join("\n"),
);
