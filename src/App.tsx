// 布局与启动：左侧栏 + 主区（对话 / 设置）+ 报文抽屉 + toast。
//
// 单窗口、单会话（一次只跑一个对话）。启动时续接最近一个会话；从侧栏点历史会话
// 则按 id 打开。换会话一律走「关掉当前的 → 新建/打开」这条路（见 lib/sessionOps）。

import { useEffect, useRef } from "react";

import { ChatView } from "./components/ChatView";
import { CommandPalette } from "./components/CommandPalette";
import { Inspector } from "./components/Inspector";
import { Sidebar } from "./components/Sidebar";
import { SidePanel } from "./components/SidePanel";
import { StatusBar } from "./components/StatusBar";
import { ContextMenuProvider } from "./components/ui/ContextMenu";
import { ToastContainer } from "./components/ui/Toast";
import { appInfo, createSession, customCss, listSessions } from "./lib/api";
import { useAppEvents } from "./lib/events";
import { refreshAssistant } from "./lib/sessionOps";
import { applyTheme } from "./lib/theme";
import { toastError } from "./lib/toast";
import { useStore } from "./store";
import { AssistantPage } from "./views/assistant/AssistantPage";
import { SettingsPage } from "./views/settings/SettingsPage";
import { TeamPage } from "./views/team/TeamPage";

export default function App() {
  useAppEvents();

  // 启动：读应用信息 + 会话列表，然后续接最近一个（没有就新建）。
  // 还没配模型（首次启动）就先不开会话：开了也是报错，顶部的提示条会引导去设置。
  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        void refreshAssistant();
        const info = await appInfo();
        if (cancelled) return;
        useStore.getState().setAppInfo(info);

        const sessions = await listSessions(true);
        if (cancelled) return;
        useStore.getState().setSessions(sessions);

        if (info.setup_hint) return;
        // 独立窗口（`?session=<id>`）：只打开指定的那一条，不续接「最近一个」——
        // 用户点「在新窗口打开」要的就是这一条，换个默认会话会看起来像开错了。
        const pinned = new URLSearchParams(window.location.search).get("session");
        const created = pinned
          ? await createSession({ resume: true, resumeId: pinned })
          : await createSession({ resume: sessions.length > 0 });
        if (cancelled) return;
        useStore.getState().beginSession(created);
      } catch (e) {
        if (!cancelled) {
          useStore.getState().setNotice(String(e));
          toastError(e);
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  // 在设置里配好了模型（提示条从有到无）而还没有会话：补开一个，回到对话就能直接说话。
  // 只认「从有到无」这一下 —— 启动时本来就配好的情况归上面那段管，两边都开会撞车。
  const setupHint = useStore((s) => s.appInfo?.setup_hint ?? null);
  const prevHint = useRef<string | null>(null);
  useEffect(() => {
    const was = prevHint.current;
    prevHint.current = setupHint;
    if (!was || setupHint || useStore.getState().sessionId !== null) return;
    createSession({ resume: false })
      .then((created) => {
        if (useStore.getState().sessionId === null) useStore.getState().beginSession(created);
      })
      .catch(() => {
        /* 配好了也可能还开不出来（模型名写错）—— 点「新对话」时会看到原因 */
      });
  }, [setupHint]);

  // 主题：跟着设置走。`system` 档还要听系统偏好变化，所以 effect 返回清理函数。
  const theme = useStore((s) => s.settings?.theme);
  useEffect(() => {
    if (!theme) return;
    return applyTheme(theme);
  }, [theme]);

  // 用户自定义样式：存在就注入，改坏了删掉文件重启即可。
  useEffect(() => {
    let tag: HTMLStyleElement | null = null;
    customCss()
      .then((css) => {
        if (!css?.trim()) return;
        tag = document.createElement("style");
        tag.id = "carter-custom-css";
        tag.textContent = css;
        document.head.appendChild(tag);
      })
      .catch(() => {
        /* 读不到就是没有，不值得打扰用户 */
      });
    return () => {
      tag?.remove();
    };
  }, []);

  const view = useStore((s) => s.view);

  return (
    // 高度锚在**视口**上（`h-screen`），不靠 html/body/#root 的 `height:100%` 链。
    // 这一层是全部滚动容器的根：它一旦比视口高，对话区就会把输入框顶出屏幕外
    // （表现是「输入框不见了」，而页面上看不出任何错误）。
    // `overflow-hidden` 是第二道保险。
    <ContextMenuProvider>
      <div className="flex h-screen overflow-hidden bg-base text-ink">
        <Sidebar />
        {/* min-h-0 同理：不加的话 flex 子项的自动最小高度是内容高度，
            内容一长就把这一列撑开，里面的滚动容器就永远不滚了。 */}
        <main className="flex min-h-0 min-w-0 flex-1 flex-col">
          {/* 换页只在这里动一次：各页不用各写进场，切回来的每一页节奏都一样。 */}
          <div key={view} className="carter-view flex min-h-0 min-w-0 flex-1 flex-col">
            {view === "chat" ? (
              <>
                <ChatView />
                <StatusBar />
              </>
            ) : view === "assistant" ? (
              <AssistantPage />
            ) : view === "team" ? (
              <TeamPage />
            ) : (
              <SettingsPage />
            )}
          </div>
        </main>
        <SidePanel />
        <Inspector />
        <CommandPalette />
        <ToastContainer />
      </div>
    </ContextMenuProvider>
  );
}
