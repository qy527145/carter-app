// 「助理有新消息」这条提示的判定：秘书往对话里写了东西，而老板没看着那一栏。
//
// 这条线只靠事件驱动（见 `lib/events.ts`），加过的开关都很容易在下次改动里被
// 顺手改错一个条件 —— 错的方向又恰好是「安静」：不亮就不亮，没人发现。
// 所以这里把四种典型场合摆出来：不在场要亮、在场不亮、老板自己说的不亮、
// 别的会话不亮。

import { beforeEach, describe, expect, test } from "bun:test";

import { useStore } from "../store";

/** 秘书对话的固定 id，与后端 `assistant::CHAT_SESSION_ID` 一致。 */
const CHAT = "assistant";

beforeEach(() => {
  useStore.setState({
    view: "chat",
    sessionId: null,
    assistantTab: "chat",
    secretaryUnread: 0,
  });
});

/** 站在别的会话里，秘书那条在后台。 */
function elsewhere() {
  useStore.setState({ view: "chat", sessionId: "s-1", assistantTab: "chat" });
}

/** 正在看秘书对话。 */
function watching() {
  useStore.setState({ view: "chat", sessionId: CHAT, assistantTab: "chat" });
}

const unread = () => useStore.getState().secretaryUnread;
const note = (sessionId: string, fromBoss = false) =>
  useStore.getState().noteSecretaryMessage(sessionId, fromBoss);

describe("秘书对话的未读计数", () => {
  test("不在那一栏时，秘书写进来的消息记一笔", () => {
    elsewhere();
    note(CHAT);
    expect(unread()).toBe(1);
    note(CHAT);
    expect(unread()).toBe(2);
  });

  test("老板自己开头的那一轮不算「没看到」", () => {
    elsewhere();
    note(CHAT, true);
    expect(unread()).toBe(0);
  });

  test("别的会话往这儿报一条，不该挂到助理入口上", () => {
    elsewhere();
    note("s-2");
    expect(unread()).toBe(0);
  });

  test("正看着那一栏的时候不计数", () => {
    watching();
    note(CHAT);
    expect(unread()).toBe(0);
  });

  test("在助理面板 / 工作台上也不算看到了正文", () => {
    // 助理面板：那页只有工单与请示，对话正文不在眼前。
    useStore.setState({ view: "assistant", sessionId: null, assistantTab: "chat" });
    note(CHAT);
    expect(unread()).toBe(1);
    // 工作台：那一栏开着，但显示的正是「它在干什么」，消息落在另一面。
    useStore.setState({ view: "chat", sessionId: CHAT, assistantTab: "desk" });
    note(CHAT);
    expect(unread()).toBe(2);
  });

  test("切到「和秘书说话」就把计数清零", () => {
    elsewhere();
    note(CHAT);
    useStore.setState({ sessionId: CHAT });
    expect(unread()).toBe(1);
    useStore.getState().setAssistantTab("chat");
    expect(unread()).toBe(0);
  });

  test("从助理面板点进对话：切页那一刻才算看到，接上会话时清零", () => {
    // 面板那一页（`view === "assistant"`）不显示对话正文，未读要留着。
    useStore.setState({ view: "assistant", sessionId: null, assistantTab: "chat" });
    note(CHAT);
    expect(unread()).toBe(1);
    expect(useStore.getState().assistantTab).toBe("chat");
    // 接上会话之前，界面还停在面板上 —— 这时候抹掉就等于没提示过。
    useStore.getState().setView("chat");
    expect(unread()).toBe(1);
    useStore.getState().beginSession({
      session_id: CHAT,
      model: "m",
      cwd: "/tmp",
      history: [],
      goal: null,
      changes: [],
    });
    expect(unread()).toBe(0);
  });

  test("进设置页看一眼不该把未读抹掉", () => {
    elsewhere();
    note(CHAT);
    useStore.getState().setView("settings");
    expect(unread()).toBe(1);
  });
});
