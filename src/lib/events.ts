//! 把 Tauri 的事件总线接进 store。
//!
//! 后端把所有会话的事件都广播到同一条通道上，所以这里要按 `session_id` 分流：
//! 属于主对话的走 `applyEvent`，属于侧边聊天（`/btw`）的走 `applySideEvent`，
//! 其余的（同时跑着的别的对话）直接丢掉 —— 混进同一个气泡是最难查的一类 bug。
//!
//! ## 增量按帧合并
//!
//! `text_delta` 是上游 SSE 推一块、这里收一块，快的时候一帧里能到七八条。
//! 每条都单独 set 一次 store 的话，React 要把整段 markdown 重新解析、重新 diff
//! 一遍 DOM —— 一帧做八次，长回答时能明显看出掉帧。
//!
//! 所以增量先攒进缓冲、下一帧一起交（`requestAnimationFrame`）。合并不改变
//! 最终内容，只是把「八次小重排」换成「一次正常重排」；视觉上反而更顺 ——
//! 字是成串落定的，不再一蹦一蹦。
//!
//! 缓冲**必须**在非增量事件到达前刷掉：`text_end` / `tool_started` 的语义依赖
//! 「此前所有增量都已落地」，否则文字会被归到下一个 item 上。

import { listen } from "@tauri-apps/api/event";
import { useEffect } from "react";
import { useStore } from "../store";
import {
  type AppEvent,
  appInfo,
  EVENT_NAME,
  type ReleaseInfo,
  type SessionEvent,
  SHOT_EVENT,
  UPDATE_AVAILABLE,
} from "./api";
import { tr } from "./i18nContext";
import { openSecretaryChat, refreshAssistant, refreshSessions } from "./sessionOps";
import { toastInfo, toastWarn } from "./toast";
import { watchUpdateProgress } from "./updater";

type Chunk = { kind: "text" | "thinking"; text: string };

type Buffer = { chunks: Chunk[]; raf: number; timer: ReturnType<typeof setTimeout> };

/** 按会话 id 存的待合并增量。 */
const buffers = new Map<string, Buffer>();

/**
 * 把缓冲交出去。
 *
 * 归属在这里现查而不是入队时记下：流式期间用户可能正好切走会话或关掉侧边聊天，
 * 那时这批字该丢掉，而不是写进另一个对话。
 */
function flush(sessionId: string): void {
  const buf = buffers.get(sessionId);
  if (!buf) return;
  buffers.delete(sessionId);
  cancelAnimationFrame(buf.raf);
  clearTimeout(buf.timer);

  const state = useStore.getState();
  let apply: ((e: SessionEvent) => void) | null = null;
  if (state.sessionId === sessionId) apply = (e) => useStore.getState().applyEvent(e);
  else if (state.side?.sessionId === sessionId) {
    apply = (e) => useStore.getState().applySideEvent(e);
  }
  if (!apply) return;

  for (const c of buf.chunks) {
    apply(
      c.kind === "text"
        ? { type: "text_delta", text: c.text }
        : { type: "thinking_delta", text: c.text },
    );
  }
}

/** 增量入缓冲。同类的相邻块直接拼字符串，减少 flush 时的 set 次数。 */
function push(sessionId: string, chunk: Chunk): void {
  let buf = buffers.get(sessionId);
  if (!buf) {
    buf = {
      chunks: [],
      raf: 0,
      // rAF 在窗口最小化时会被节流甚至不触发。没有这个兜底，一批字会一直
      // 攒到窗口恢复才出现；流量本身不会丢，但「生成中」的观感会冻住。
      timer: setTimeout(() => flush(sessionId), 250),
    };
    buffers.set(sessionId, buf);
    buf.raf = requestAnimationFrame(() => flush(sessionId));
  }
  const last = buf.chunks[buf.chunks.length - 1];
  if (last && last.kind === chunk.kind) last.text += chunk.text;
  else buf.chunks.push(chunk);
}

/** 订阅 `carter://event`，在整个 App 生命周期内生效。 */
export function useAppEvents() {
  useEffect(() => {
    // 更新进度只订阅一次、状态放在 `updater.ts` 里：首页那条提示与「关于」页
    // 共用同一份，两处各自订阅会在进度上差一帧。
    watchUpdateProgress();
    let unlisten: (() => void) | undefined;
    // listen() 是异步的：清理可能先于它 resolve（React StrictMode 会立刻卸载再挂载）。
    // 用 cancelled 标记，晚到的 unlisten 就地调用，避免留下悬挂的监听器。
    let cancelled = false;

    const onSessionEvent = (sessionId: string, e: SessionEvent) => {
      const state = useStore.getState();
      if (state.sessionId !== null && sessionId === state.sessionId) {
        // 非增量事件先让前面攒的增量落地，顺序才不会被打乱。
        flush(sessionId);
        // 轻提示（`transient`）走 toast，不经过 reducer —— 顶部的挂条只留给
        // 「要人看见并点掉」的那种。要在 `applyEvent` 之前拦下，否则它会被写进
        // 横幅的 `notice` 里。
        if (e.type === "notice" && e.level === "transient") {
          // 警告级（「已按原文发送」一类）用 warn，其余是纯回执用 info。
          (e.message.includes("已按原文发送") ? toastWarn : toastInfo)(e.message);
          return;
        }
        state.applyEvent(e);
        // 压缩完的回执走 toast：历史里已经有一条摘要游标，不必再占顶部横幅。
        if (e.type === "compacted") {
          const what = e.auto
            ? tr("上下文接近上限，已自动压缩", "Context near limit; auto-compacted")
            : tr("上下文已压缩", "Context compacted");
          toastInfo(
            tr(
              `${what}（${e.tier} 摘要）：历史约 ${e.before.toLocaleString()} → ${e.after.toLocaleString()} tokens`,
              `${what} (${e.tier} summary): history about ${e.before.toLocaleString()} → ${e.after.toLocaleString()} tokens`,
            ),
          );
        }
        // 标题是**异步**来的（首轮跑着的时候另一条任务在起名）。它不改对话内容，
        // 只改会话列表里那一行 —— 重拉一次列表，侧栏与顶部标题一起更新。
        if (e.type === "title") void refreshSessions();
        // 换模型之后会话文件里那行的「模型」跟着变了（后端复写了一条 SessionMeta）。
        // 不重拉的话侧栏那一行还写着建会话时 / 上次拉列表时的旧模型 —— 与输入框
        // 下方那个「当前模型」对不上。`ModelChanged` 自己走 `applyEvent` 拿到新模型，
        // 但会话列表只有后端重拉才知道。
        if (e.type === "model_changed") void refreshSessions();
        // 开始一轮 = 这条会话刚被写过。侧栏按写入时间排项目，本地顺手把这一行的时间
        // 刷新掉 —— 续接一条老项目里的会话接着聊时，那个项目当场浮到最上面，
        // 不用等下一次重拉列表。
        if (e.type === "turn_started") useStore.getState().touchSession(sessionId);
      } else if (state.side !== null && sessionId === state.side.sessionId) {
        flush(sessionId);
        if (e.type === "notice" && e.level === "transient") {
          toastInfo(e.message);
          return;
        }
        state.applySideEvent(e);
      }
      // 两者都不是：别的会话的事件。还没连上会话、或事件属于已关闭的对话时
      // 都会走到这里，静默丢掉即可。
    };

    listen<AppEvent>(EVENT_NAME, ({ payload }) => {
      if (payload.type === "config_changed") {
        // 配置被界面改过并已热重载。设置页据此重拉数据。
        useStore.getState().bumpConfig();
        // 应用信息里的默认模型与「还缺什么」也跟着变（填完密钥，提示条就该收起）。
        void appInfo()
          .then((info) => useStore.getState().setAppInfo(info))
          .catch(() => {});
        return;
      }
      if (payload.type === "settings_changed") {
        // 应用自己的设置（`settings.json`）被改过 —— 模型在对话里改的，或用户手改
        // 文件后调了 reload。重拉应用信息：`setAppInfo` 会把 settings 一起换掉，
        // 主题、语言、工具开关随之刷新。
        void appInfo()
          .then((info) => useStore.getState().setAppInfo(info))
          .catch(() => {});
        // 工具清单与技能扫描也读这份设置（`disabled_tools` / `skill_roots`），
        // 它们走 `useAsync`、只跟着 `configNonce` 重拉 —— 不 bump 的话这两页会
        // 停在一份过期的列表上，而 store 里的开关状态已经变了。
        useStore.getState().bumpConfig();
        return;
      }
      if (payload.type === "schedule_fired") {
        // 定时任务开了一条新对话。**不切过去** —— 用户可能正在读别的对话，
        // 被强行拽走只会让人莫名。只刷新侧栏，让它出现在列表里。
        if (payload.error) useStore.getState().setNotice(payload.error);
        void refreshSessions();
        return;
      }
      if (payload.type === "assistant_changed" || payload.type === "assistant_alert") {
        // 助理的状态整份重拉。工单开会话、改标题时侧栏也要跟着变。
        void refreshAssistant();
        if (payload.type === "assistant_alert") void refreshSessions();
        return;
      }
      if (payload.type === "assistant_open") {
        // 托盘「助理」：直接落到助理对话。总览页并进对话与工作台之后，
        // 「打开助理」就是「和它说话」这一件事。
        void openSecretaryChat();
        return;
      }
      if (payload.type === "assistant_feed") {
        useStore.getState().appendFeed(payload.item);
        return;
      }
      if (payload.type === "peer_message") {
        // 收信方可能是刚在后台续接起来的盘上会话：刷新侧栏，让它的「运行中」状态出现。
        // 不切过去，理由同定时任务。
        void refreshSessions();
        return;
      }
      if (payload.type === "ticket_session_opened") {
        // 工单的执行会话刚开出来。**立刻**重拉列表：左边那条对话在这一刻已经
        // 带着标题落盘了，用户派完工单就该点得到它，而不是盯着一个空列表等它
        // 跑出第一句话。工作台也顺手刷一下（那张卡上要出现「打开工单对话」）。
        void refreshSessions();
        void refreshAssistant();
        return;
      }
      if (payload.type === "assistant_turn_ended") {
        // 助理对话这一轮跑完了：它可能刚用配置工具改了观察源、规则或模式，面板要跟上。
        void refreshAssistant();
        return;
      }
      if (payload.type === "session") {
        const { session_id: sid, event: e } = payload;
        // 助理对话结束了一期：面板上的记忆与纪要要重拉，不管现在开着的是哪条对话。
        if (e.type === "assistant_episode") void refreshAssistant();
        // 「在跑」的标记按所有会话记，不只是当前这条：切走之后它还在后台跑，
        // 侧栏那一行的点要留着，跑完再灭。
        if (e.type === "turn_started") {
          useStore.getState().setBusy(sid, true);
          // 秘书往对话里写了一条（推送、简报、完工汇报、请示都是这条路）。老板不在
          // 那一栏时记一笔未读，侧栏入口与顶栏药丸据此亮起来 —— 否则推送落到对话里
          // 只有一条一闪而过的系统通知，人一转身就不知道刚才说了什么。
          // 只认真写了一句话的那种：`prompt_id` 有值 = 老板自己开头的那句；
          // `prompt` 空的是重试 / 重建历史那类复述事件，不算新消息。
          useStore.getState().noteSecretaryMessage(sid, e.prompt_id != null || e.prompt == null);
        } else if (e.type === "idle") useStore.getState().setBusy(sid, false);
        // 增量进缓冲 —— 只认「确实属于当前主对话或当前侧边聊天」的，别的会话
        // 直接丢，免得缓冲里堆着永远不会被交出去的字。
        if (e.type === "text_delta" || e.type === "thinking_delta") {
          const state = useStore.getState();
          const owned = state.sessionId === sid || state.side?.sessionId === sid;
          if (!owned) return;
          push(sid, { kind: e.type === "text_delta" ? "text" : "thinking", text: e.text });
          return;
        }
        onSessionEvent(sid, e);
        return;
      }
      // 连接器那三条只给设置页里那个临时弹窗看（它自己单挂一个监听器，见
      // `ConnectorsPage`）。总线上不处理，但要显式放行 —— 不能掉到下面那条
      // 「当作错误消息弹出来」的分支上。
      if (
        payload.type === "connector_output" ||
        payload.type === "connector_auth_url" ||
        payload.type === "connector_done"
      ) {
        return;
      }
      useStore.getState().setNotice(payload.message);
    }).then((fn) => {
      if (cancelled) fn();
      else unlisten = fn;
    });

    // 启动后自动检查查到新版本。只落一个标记，不弹窗打断 —— 用户可能正开着
    // 某个对话，突然盖上来一个「有新版本」只会被当成广告。详情在「关于」页。
    let unlistenUpdate: (() => void) | undefined;
    let updateCancelled = false;
    listen<ReleaseInfo>(UPDATE_AVAILABLE, ({ payload }) => {
      useStore.getState().setUpdateAvailable(payload);
    }).then((fn) => {
      if (updateCancelled) fn();
      else unlistenUpdate = fn;
    });

    // 全局快捷键截的图。**不直接挂到输入框上**，而是先落进 store：按快捷键的那一刻
    // 输入框可能还没挂载（正停在设置页），直接改组件状态的话这次截图就凭空没了。
    let unlistenShot: (() => void) | undefined;
    let shotCancelled = false;
    listen<string>(SHOT_EVENT, ({ payload }) => {
      useStore.getState().shotToComposer(payload);
    }).then((fn) => {
      if (shotCancelled) fn();
      else unlistenShot = fn;
    });

    return () => {
      cancelled = true;
      unlisten?.();
      updateCancelled = true;
      unlistenUpdate?.();
      shotCancelled = true;
      unlistenShot?.();
      // 卸载（退出应用）时攒着的增量直接丢掉，不再交出去。
      for (const buf of buffers.values()) {
        cancelAnimationFrame(buf.raf);
        clearTimeout(buf.timer);
      }
      buffers.clear();
    };
  }, []);
}
