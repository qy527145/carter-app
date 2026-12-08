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
// 覆盖应用外壳：侧栏、设置导航、命令面板、空会话与输入框提示、外观页。
// 会话内容、模型提示词、以及接入/能力两组的设置页（渠道、模型、连接器、技能…）
// 仍然只有中文 —— 那些是说明性长文，逐条翻译会丢掉语气，需要单独一轮校对，
// 不能顺手塞进这里。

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
  "appearance.theme": ["主题", "Theme"],
  "appearance.themeHint": [
    "「跟随系统」会跟着系统的浅色/深色设置走，切换即时生效。代码块固定用深色配色，不随主题变 —— 正文是给人读的，代码是给眼睛扫的。",
    "“System” follows the OS light/dark setting and applies immediately. Code blocks always use a dark palette — prose is read, code is scanned.",
  ],
  "appearance.density": ["对话密度", "Conversation density"],
  "appearance.densityHint": [
    "「精简」把思考与每一次工具调用折成一行摘要，只留正文 —— 读对话时不必一路划过十几张命令卡片。折起来的过程点一下就能展开，失败的调用会自动展开。两种模式只差界面：工具照常执行、结果照常回灌给模型，发给上游的请求完全一样。",
    "“Compact” folds thinking and each tool call into a one-line summary, leaving only the prose — no need to scroll past a dozen command cards. Folded steps expand on click; failed calls expand automatically. Only the interface differs: tools run as usual, results flow back to the model, and upstream requests are identical.",
  ],
  "appearance.sidebar": ["侧栏", "Sidebar"],
  "appearance.width": ["宽度", "Width"],
  "appearance.widthHint": [
    "也可以直接拖侧栏右边那条线，双击复位到 260px；往左拖到底会把侧栏收起。",
    "You can also drag the line on the sidebar's right edge; double-click resets to 260px, and dragging all the way left collapses it.",
  ],
  "appearance.network": ["网络", "Network"],
  "appearance.accel": ["GitHub 加速站", "GitHub mirrors"],
  "appearance.accelHint": [
    "连不上 GitHub 的网络里，更新检查、连接器安装、团队同步会被重定向到国内的加速站（gh-proxy.com、ghproxy.net、ghfast.top）。多个源同时抢，谁先回响应用谁 —— 官方源慢的时候不会再干等它超时；能直连的机器优先走官方。",
    "On networks that cannot reach GitHub, update checks, connector installs and team sync are redirected to domestic mirrors (gh-proxy.com, ghproxy.net, ghfast.top). Several mirrors race and the first response wins; machines with direct access prefer the official source.",
  ],
  "appearance.proxy": ["代理", "Proxy"],
  "appearance.proxyEmpty": ["留空 = 直连", "Empty = direct"],
  "appearance.proxyHint": [
    "填了之后下载（更新、连接器、团队同步）都走它，支持 http:// 与 socks5://。空着就直连 —— 不读系统代理设置：加速站在国内，绕去境外再回来只会更慢。",
    "Downloads (updates, connectors, team sync) go through it; http:// and socks5:// are supported. Empty means direct — the system proxy is ignored: the mirrors are domestic, so a detour abroad only adds latency.",
  ],
  "appearance.autoUpdate": ["启动时检查更新", "Check for updates on launch"],
  "appearance.autoUpdateHint": [
    "启动几秒后去 GitHub Release 查一次新版本。有的话对话页顶部会出现一条「立即更新」，点一下就会下载、静默装好并自动重启。断网时静默失败，不会弹报错。关掉之后只能从「关于」页手动检查。",
    "A few seconds after launch we check GitHub Releases once. If there is a new version, an “Update now” bar appears atop the chat; clicking downloads, installs silently and restarts. Offline failures are silent. With this off, check manually from About.",
  ],
  "appearance.modelSources": ["额外的模型目录源", "Extra model catalog sources"],
  "appearance.modelSourcesHint": ["一行一个 URL，可选", "One URL per line, optional"],
  "appearance.modelSourcesNote": [
    "「模型」页刷新元数据时，models.dev 官方接口拿不到才试这里的。全部失败时用打包在应用里的快照，离线也能配模型。",
    "Tried only when models.dev is unreachable while refreshing metadata on the Models page. If everything fails, the snapshot bundled with the app is used, so models can be configured offline.",
  ],
  "appearance.shortcuts": ["快捷键", "Shortcuts"],
  "appearance.shortcut.newChat": ["新对话", "New chat"],
  "appearance.shortcut.search": ["搜索会话", "Search chats"],
  "appearance.shortcut.sidebar": ["收起 / 展开侧栏", "Collapse / expand sidebar"],
  "appearance.shortcut.settings": ["打开设置", "Open settings"],
  "appearance.shortcut.back": ["从设置回到对话", "Back to chat from settings"],
  "appearance.shortcut.move": ["在会话列表里移动", "Move through the chat list"],
  "appearance.shortcut.rename": [
    "重命名选中的会话（也可双击标题）",
    "Rename the selected chat (or double-click its title)",
  ],
  "appearance.shortcut.menu": ["打开选中会话的菜单", "Open the selected chat's menu"],
  "appearance.storage": [
    "这些设置存在 ~/.carter-app/settings.json，与 carter 命令行共用的 ~/.carter/ 分开 —— 那边不认这些选项。",
    "These settings live in ~/.carter-app/settings.json, separate from ~/.carter/ shared with the carter CLI — the CLI does not read them.",
  ],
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
