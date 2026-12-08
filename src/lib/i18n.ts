// 界面文案的多语言。
//
// ## 为什么是前端词典，不是后端
//
// 界面语言只决定「按钮上写哪个词」，不改变发给模型的东西、也不改会话内容。
// 后端只存一个 `locale` 偏好（`AppSettings`），词典放这里 —— 改一句文案不用
// 重新编译 Rust。
//
// ## 怎么用
//
// ```tsx
// const t = useT();
// <button>{t("settings.title")}</button>
// ```
//
// `t(key, fallback?)`：词典里没有这个 key 时返回 fallback，再没有就返回 key
// 本身。这比「缺 key 时静默回退到中文」更容易在开发时发现漏掉的条目。
//
// ## 范围
//
// 只覆盖应用外壳（侧栏、设置导航、命令面板）。会话内容、模型提示词、以及
// 领域很深的面板仍然只有中文 —— 那些文案是产品语气的一部分，逐条翻译会丢掉
// 语气，需要单独的一轮校对。

import { useCallback } from "react";
import { useStore } from "../store";

export const LOCALES = ["zh", "en"] as const;
export type Locale = (typeof LOCALES)[number];

/** `[中文, English]`。key 用点号分段，按界面区域分组。 */
const DICT: Record<string, readonly [string, string]> = {
  "page.channels": ["渠道", "Providers"],
  "page.models": ["模型", "Models"],
  "page.scenes": ["场景模型", "Scene models"],
  "page.connectors": ["连接器", "Connectors"],
  "page.mcp": ["MCP", "MCP"],
  "page.tools": ["工具", "Tools"],
  "page.skills": ["技能", "Skills"],
  "page.schedules": ["定时任务", "Schedules"],
  "page.sessions": ["会话", "Sessions"],
  "page.memory": ["记忆", "Memory"],
  "page.changes": ["变更", "Changes"],
  "page.captures": ["报文", "Captures"],
  "page.usage": ["用量", "Usage"],
  "page.voice": ["语音", "Voice"],
  "page.extensions": ["扩展", "Extensions"],
  "page.appearance": ["外观", "Appearance"],
  "page.about": ["关于", "About"],
  "settings.title": ["设置", "Settings"],
  "settings.back": ["返回", "Back"],
  "settings.backHint": ["回到对话（Esc）", "Back to chat (Esc)"],
  "settings.tab.channels": ["渠道", "Providers"],
  "settings.tab.models": ["模型", "Models"],
  "settings.tab.scenes": ["场景模型", "Scene models"],
  "settings.tab.connectors": ["连接器", "Connectors"],
  "settings.tab.mcp": ["MCP", "MCP"],
  "settings.tab.tools": ["工具", "Tools"],
  "settings.tab.skills": ["技能", "Skills"],
  "settings.tab.schedules": ["定时任务", "Schedules"],
  "settings.tab.sessions": ["会话", "Sessions"],
  "settings.tab.memory": ["记忆", "Memory"],
  "settings.tab.changes": ["变更", "Changes"],
  "settings.tab.captures": ["报文", "Captures"],
  "settings.tab.usage": ["用量", "Usage"],
  "settings.tab.appearance": ["外观", "Appearance"],
  "settings.tab.about": ["关于", "About"],
  "settings.group.intake": ["接入", "Setup"],
  "settings.group.capability": ["能力", "Capabilities"],
  "settings.group.records": ["记录", "Records"],
  "settings.group.app": ["应用", "App"],
  "chat.emptyTitle": ["开始一段对话", "Start a conversation"],
  "chat.emptyHint": ["发条消息就能开始。", "Type a message to begin."],
  "chat.currentModel": ["当前模型", "Current model"],
  "composer.opening": ["正在开一条新对话…", "Opening a new chat…"],
  "composer.notReady": ["会话未就绪 —— 点「新对话」开始", "Session not ready — start a new chat"],
  "composer.answerFirst": ["请先回答上面的问题", "Answer the question above first"],
  "composer.commandHint": ["接着写，Enter 执行", "Keep typing; Enter to run"],
  "composer.extra": [
    "想补充点什么？也可以直接按 Enter 交给卡特",
    "Anything to add? Press Enter to hand it over",
  ],
  "composer.busy": [
    "可以接着说：Enter 补充，⌘/Ctrl+Enter 打断并先处理",
    "Keep going: Enter queues, ⌘/Ctrl+Enter interrupts",
  ],
  "composer.voice": [
    "语音输入（点一下开始，再点一下结束）",
    "Voice input (click to start, click to stop)",
  ],
  "composer.voiceStop": ["结束录音并转成文字", "Stop and transcribe"],
  "composer.voiceBusy": ["正在转写…", "Transcribing…"],
  "palette.backToChat": ["回到对话", "Back to chat"],
  "palette.assistant": ["助理", "Assistant"],
  "palette.team": ["团队", "Team"],
  "palette.newChat": ["新对话", "New chat"],
  "palette.talkToSecretary": ["和秘书说话", "Talk to the secretary"],
  "palette.untitled": ["（未命名对话）", "（Untitled chat）"],
  "palette.settings": ["设置 · {name}", "Settings · {name}"],
  "palette.search": ["搜索命令", "Search commands"],
  "palette.title": ["命令面板", "Command palette"],
  "sidebar.newChat": ["新对话", "New chat"],
  "sidebar.assistant": ["助理", "Assistant"],
  "sidebar.goals": ["目标与任务", "Goals & tasks"],
  "sidebar.settings": ["设置", "Settings"],
  "sidebar.search": ["搜索会话", "Search chats"],
  "sidebar.clearSearch": ["清空搜索", "Clear search"],
  "sidebar.emptyTitle": ["还没有历史会话", "No chats yet"],
  "sidebar.emptyHint": ["发出第一句话后，会话会出现在这里", "Your first message will show up here"],
  "sidebar.noMatch": ["没有匹配「{q}」的会话", "No chats matching “{q}”"],
  "sidebar.fullText": ["去「设置 · 会话」搜全文", "Search full text in Settings · Sessions"],
  "sidebar.collapse": ["收起侧栏", "Collapse sidebar"],
  "sidebar.expand": ["展开侧栏", "Expand sidebar"],
  "sidebar.paused": ["已暂停", "Paused"],
  "sidebar.running": ["{n} 件事在做", "{n} in progress"],
  "sidebar.asks": ["{n} 件事等你拍板", "{n} waiting on you"],
  "theme.label": ["主题", "Theme"],
  "theme.system": ["跟随系统", "System"],
  "theme.light": ["浅色", "Light"],
  "theme.dark": ["深色", "Dark"],
  "appearance.language": ["界面语言", "Interface language"],
  "appearance.languageHint": [
    "只影响本应用的文案，不改会话内容与发给模型的提示词。",
    "Only changes this app's wording — not conversations or model prompts.",
  ],
  "appearance.zh": ["中文", "中文"],
  "appearance.en": ["English", "English"],
};

/** 当前偏好，缺省中文。 */
export function currentLocale(settings: { locale?: string } | null | undefined): Locale {
  return settings?.locale === "en" ? "en" : "zh";
}

/**
 * 取一句文案。`vars` 用 `{name}` 占位。
 *
 * 词典里查不到时用 `fallback`（调用方通常传原来的中文），再没有就返回 key ——
 * 屏幕上出现一个点号 key 很刺眼，但比静默回退成中文更容易在开发时发现。
 */
export function t(
  locale: Locale,
  key: string,
  vars?: Record<string, string | number>,
  fallback?: string,
): string {
  const entry = DICT[key];
  const raw = entry ? (locale === "en" ? entry[1] : entry[0]) : (fallback ?? key);
  if (!vars) return raw;
  return raw.replace(/\{(\w+)\}/g, (whole, name: string) =>
    name in vars ? String(vars[name]) : whole,
  );
}

/** 组件里用：跟随设置变化重新渲染。 */
export function useT() {
  const locale = useStore((s) => currentLocale(s.settings));
  return useCallback(
    (key: string, vars?: Record<string, string | number>, fallback?: string) =>
      t(locale, key, vars, fallback),
    [locale],
  );
}

/** 非组件代码（右键菜单的构造、事件回调）用：从 store 现取一次。 */
export function tNow(key: string, fallback?: string): string {
  return t(currentLocale(useStore.getState().settings), key, undefined, fallback);
}
