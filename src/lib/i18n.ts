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
  "page.decision": ["工单判定", "Ticket judgement"],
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
  "settings.tab.decision": ["工单判定", "Ticket judgement"],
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
  "common.retry": ["重试", "Retry"],
  "common.save": ["保存", "Save"],
  "common.saving": ["保存中…", "Saving…"],
  "common.cancel": ["取消", "Cancel"],
  "common.delete": ["删除", "Delete"],
  "common.edit": ["编辑", "Edit"],
  "common.required": ["必填", "Required"],
  "common.disabled": ["已停用", "Disabled"],
  "common.confirmDelete": ["确认删除", "Delete"],
  "common.value": ["值", "Value"],
  "common.add": ["添加", "Add"],
  "mcp.addServer": ["添加 server", "Add server"],
  "mcp.addTitle": ["添加 MCP server", "Add MCP server"],
  "mcp.editTitle": ["编辑 MCP server · {name}", "Edit MCP server · {name}"],
  "mcp.name": ["名称", "Name"],
  "mcp.nameHint": ["只能用字母、数字、-、_", "Letters, digits, - and _ only"],
  "mcp.namePlaceholder": ["例如 fs、github", "e.g. fs, github"],
  "mcp.transport": ["传输方式", "Transport"],
  "mcp.stdio": ["stdio（本地子进程）", "stdio (local subprocess)"],
  "mcp.http": ["http（远程）", "http (remote)"],
  "mcp.argsHint": ["一行一个", "One per line"],
  "mcp.env": ["环境变量 env", "Environment (env)"],
  "mcp.pairs": ["键值对", "Key-value pairs"],
  "mcp.envKey": ["变量名", "Variable"],
  "mcp.headerKey": ["头名", "Header"],
  "mcp.headers": ["请求头 headers", "Headers"],
  "mcp.enable": ["启用这个 server", "Enable this server"],
  "mcp.sessionNote": [
    "MCP server 是在会话建立时连的。改完要新开一个会话才会生效 —— 正在跑的对话不会中途重连。",
    "MCP servers connect when a session starts. Changes take effect in a new session — running chats never reconnect mid-way.",
  ],
  "mcp.intro": [
    "写在配置的 [mcp.servers.*] 下。server 提供的工具会在会话建立时并入工具池，与内置工具共用一个命名空间。",
    "Stored under [mcp.servers.*] in the config. Tools a server offers join the tool pool when a session starts, sharing one namespace with built-in tools.",
  ],
  "mcp.empty": [
    "没有配置 MCP server。点右上角「添加 server」。stdio 跑本地子进程，http 连远程端点。",
    "No MCP servers configured. Use “Add server” in the top right. stdio runs a local subprocess; http connects to a remote endpoint.",
  ],
  "mcp.removeRow": ["移除这一行", "Remove this row"],
  "mcp.addPair": ["添加一项", "Add a pair"],
  "mcp.deleteTitle": ["删除 MCP server", "Delete MCP server"],
  "mcp.deleteMessage": [
    "将从配置里移除 [mcp.servers.{name}]。",
    "Removes [mcp.servers.{name}] from the config.",
  ],
  "mcp.deleted": ["已删除 {name}", "Deleted {name}"],
  "captures.cleared": ["已清理 {size} 的报文记录", "Cleared {size} of captures"],
  "captures.nothing": ["没有可清理的报文记录", "No captures to clear"],
  "captures.intro": [
    "对话右侧的报文面板能查到每次模型调用的原始 HTTP 报文。这些记录按会话存在 ~/.carter-app/captures/，每次请求都带着当时的完整上下文，所以只增不减 —— 长会话一条就可能有几百 MB。删除会话时会一并删掉它的报文记录。",
    "The captures panel beside the chat shows the raw HTTP request for every model call. Records live per session under ~/.carter-app/captures/ and carry the full context of that moment, so they only grow — a long session can run to hundreds of MB. Deleting a session deletes its captures too.",
  ],
  "captures.disk": ["磁盘占用", "Disk usage"],
  "captures.files": ["{n} 条会话的报文记录", "Captures from {n} sessions"],
  "captures.empty": ["还没有报文记录", "No captures yet"],
  "captures.refresh": ["刷新", "Refresh"],
  "captures.clearAll": ["清理全部", "Clear all"],
  "captures.clearTitle": ["清理全部报文记录", "Clear all captures"],
  "captures.clearLabel": ["清理 {size}", "Clear {size}"],
  "captures.clearMessage": [
    "将删除全部 {n} 条会话的报文记录，不可恢复。对话历史不受影响，只是这些历史回答的「查看报文」不再有内容；正在进行的请求会照常记录。",
    "Deletes captures from all {n} sessions; this cannot be undone. Chat history is untouched — only “View request” on past answers goes empty. Requests in flight are still recorded.",
  ],
  "channels.default": ["默认", "Default"],
  "channels.protocolDefault": ["(协议默认)", "(protocol default)"],
  "channels.keySet": ["密钥已配置", "Key configured"],
  "channels.keyMissing": ["未配置密钥", "No key configured"],
  "channels.modelCount": ["{n} 个模型", "{n} models"],
  "channels.toolCount": ["服务端工具 {n} 个", "{n} server-side tools"],
  "channels.unsupported": [
    "声明了 {tools}，但 {protocol} 没有对应物，请求时会被丢掉 —— 模型不会真的调用它们。",
    "Declares {tools}, but {protocol} has no equivalent; they are dropped from requests — the model never calls them.",
  ],
  "channels.protocolsTitle": ["三种线协议", "Three wire protocols"],
  "channels.protocol.anthropic": [
    "anthropic —— Anthropic Messages。服务端工具支持 web_search / web_fetch / code_execution / computer_use。",
    "anthropic — Anthropic Messages. Server-side tools: web_search / web_fetch / code_execution / computer_use.",
  ],
  "channels.protocol.responses": [
    "openai_responses —— OpenAI Responses。服务端工具支持 web_search / web_search_preview / code_interpreter / file_search。",
    "openai_responses — OpenAI Responses. Server-side tools: web_search / web_search_preview / code_interpreter / file_search.",
  ],
  "channels.protocol.chat": [
    "openai_chat —— OpenAI Chat Completions。没有任何服务端工具，渠道里声明的会被明确报出来并忽略。",
    "openai_chat — OpenAI Chat Completions. No server-side tools at all; anything declared is reported and ignored.",
  ],
  "channels.protocol.kind": [
    "渠道用的是哪一种由 kind 决定；kind 可以是别名（deepseek、ollama…），carter 会把它映射到上面三种之一，并补上默认地址。",
    "kind selects the protocol; it may be an alias (deepseek, ollama…), which carter maps to one of the three above and fills in a default base URL.",
  ],
  "channels.new": ["新建渠道", "New provider"],
  "channels.intro": [
    "渠道写在 {path} 的 [providers.*] 下。这里改完会保留文件里的注释与 ${环境变量} 引用，只动你改过的那几个键。",
    "Providers live under [providers.*] in {path}. Saving keeps comments and ${ENV} references in the file intact and only touches the keys you changed.",
  ],
  "channels.empty": [
    "还没有配置任何渠道。点右上角「新建渠道」，或者在配置文件里加一段 [providers.名字]。",
    "No providers configured. Use “New provider” in the top right, or add a [providers.name] block to the config file.",
  ],
  "channels.noChannelHint": [
    "没有渠道时无法新建会话 —— 会话要挑一个模型，而模型挂在渠道下。",
    "Without a provider you cannot start a chat — every chat picks a model, and models belong to providers.",
  ],
  "extensions.saved": ["已保存 {n} 个快捷动作", "Saved {n} quick actions"],
  "extensions.cleared": ["已清空快捷动作", "Quick actions cleared"],
  "extensions.intro": [
    "两条不执行脚本的扩展路径：给命令面板加动作、给界面加样式。都不碰模型与工具，改错了自己就能撤回。",
    "Two extension paths that execute no scripts: actions in the command palette, and custom styling. Neither touches models or tools, and any mistake is easy to undo.",
  ],
  "extensions.actions": ["快捷动作", "Quick actions"],
  "extensions.actionsHint": [
    "一行一条，写成 标题 | 提示词。在命令面板（⌘P / Ctrl+P）里选中后，提示词会填进输入框 —— 先看一眼、改一改再发，不会替你按下发送。",
    "One per line as Title | prompt. Picking one in the command palette (⌘P / Ctrl+P) fills the composer — review, edit, then send yourself; it never presses send.",
  ],
  "extensions.actionsPlaceholder": [
    "审一遍改动 | 看我这一轮的改动，指出风险\n写周报 | 把本周完成的事情整理成周报",
    "Review changes | Look at this turn's changes and flag risks\nWeekly report | Turn this week's work into a status update",
  ],
  "extensions.actionsActive": ["当前会生效 {n} 条", "{n} active"],
  "extensions.actionsOff": ["留空即关闭", "Leave empty to disable"],
  "extensions.style": ["自定义样式", "Custom styling"],
  "extensions.styleHint": [
    "在 {path}/custom.css 里写 CSS，启动时会注入界面。只覆盖样式、不执行脚本；删掉文件就恢复原样。适合调字号、间距，或者把某一处颜色换成自己的。",
    "Put CSS in {path}/custom.css and it is injected at launch. Styling only, no scripts; delete the file to revert. Good for font sizes, spacing, or recoloring one spot.",
  ],
  "voice.savedOn": [
    "已保存，输入框上会出现麦克风",
    "Saved — a microphone now appears in the composer",
  ],
  "voice.savedOff": ["已关闭语音输入", "Voice input turned off"],
  "voice.intro": [
    "输入框右下角的麦克风把录到的话转成文字，追加到当前草稿末尾。转写走你自己配的 OpenAI 兼容接口 —— 音频只从这台机器直接发到下面这个地址，本应用不中转、不落盘。留空即关闭，输入框上不会出现麦克风。",
    "The microphone in the composer turns speech into text and appends it to the draft. Transcription uses the OpenAI-compatible endpoint you configure here — audio goes straight from this machine to that address; the app never relays or stores it. Leave blank to turn it off and hide the microphone.",
  ],
  "voice.endpoint": ["转写接口", "Transcription endpoint"],
  "voice.baseUrl": ["接口地址", "Endpoint URL"],
  "voice.baseHintResolved": [
    "会请求 {url}。地址写到 /v1 为止即可；已经填了 /audio/transcriptions 就原样用。",
    "Requests {url}. Enter the URL up to /v1; a URL already ending in /audio/transcriptions is used as-is.",
  ],
  "voice.baseHint": [
    "会请求 {地址}/v1/audio/transcriptions；本地服务可以直接填完整地址。",
    "Requests {url}/v1/audio/transcriptions; local services may use the full URL.",
  ],
  "voice.model": ["模型", "Model"],
  "voice.key": ["API Key（本地服务可留空）", "API key (optional for local services)"],
  "voice.savedHint": [
    "保存后立刻生效，不用重启。录音格式跟着浏览器走（通常 webm/opus）。",
    "Applies immediately, no restart. Audio is captured as 16 kHz mono WAV and sent sentence by sentence.",
  ],
  "voice.test": ["测试", "Test"],
  "voice.testing": ["测试中", "Testing"],
  "voice.ok": ["接口可用", "Endpoint works"],
  "voice.fail": ["没通", "Failed"],
  "voice.sample": ["样本转写回来：", "Sample transcribed as: "],
  "voice.emptySample": [
    "服务正常应答。样本是一段提示音，识别为空是正常的 —— 真正的校对点一下输入框上的麦克风。",
    "The service answered correctly. The sample is a short tone, so an empty transcript is expected — use the microphone in the composer for a real check.",
  ],
  "voice.privacy": [
    "音频只发到这里的地址，本应用不中转、不落盘。",
    "Audio is sent only to this address; the app never relays or stores it.",
  ],
  "tools.alwaysOn": ["始终启用", "Always on"],
  "tools.noDescription": ["（无描述）", "(no description)"],
  "tools.parameters": ["参数（JSON Schema）", "Parameters (JSON Schema)"],
  "tools.timeout": ["命令超时", "Command timeout"],
  "tools.seconds": ["秒", "sec"],
  "tools.onTimeout": ["超时后", "On timeout"],
  "tools.background": ["转后台", "Move to background"],
  "tools.kill": ["终止", "Terminate"],
  "tools.backgroundHint": [
    "前台命令跑满时长仍未结束，就转到后台继续跑，跑完自动唤醒对话；模型会被告知这是超时转的，不是你操作的。模型单次调用可以自己指定更长的超时。存在 config.toml，carter 命令行也按这个来。",
    "A foreground command still running at the limit moves to the background and wakes the chat when it finishes; the model is told it timed out rather than being interrupted by you. A call may request a longer timeout. Stored in config.toml, shared with the carter CLI.",
  ],
  "tools.killHint": [
    "前台命令跑满时长仍未结束就结束整棵进程树；模型会被告知这是超时，不是你中断的，并拿到已有的输出。模型单次调用可以自己指定更长的超时。存在 config.toml，carter 命令行也按这个来。",
    "A foreground command still running at the limit has its whole process tree ended; the model is told it timed out rather than being interrupted, and keeps the output so far. A call may request a longer timeout. Stored in config.toml, shared with the carter CLI.",
  ],
  "tools.intro": [
    "这里列的是本地会执行的工具。厂商在服务端执行的（web_search 等）属于渠道能力，见「渠道」页；MCP 提供的工具要连上 server 才知道名字，见「MCP」页。",
    "These tools run locally. Provider-side tools (web_search and friends) are provider capabilities — see Providers; MCP tools are only known once a server connects — see MCP.",
  ],
  "tools.localOnly": [
    "工具开关存在 ~/.carter-app/settings.json，只对本应用生效 —— carter 命令行读不到它，在那边这些工具依然是开着的。",
    "Tool switches live in ~/.carter-app/settings.json and apply to this app only — the carter CLI cannot read them and keeps these tools enabled.",
  ],
  "tools.offCount": ["已关闭 {n} 个：{names}", "{n} off: {names}"],
  "tools.empty": ["没有可用的内置工具。", "No built-in tools available."],
  "scenes.step.scene": ["指定模型", "Pinned model"],
  "scenes.step.fast": ["副模型", "Secondary model"],
  "scenes.step.main": ["主模型", "Main model"],
  "scenes.step.session": ["会话模型", "Session model"],
  "scenes.pointer.main": ["主模型", "Main model"],
  "scenes.pointer.fast": ["副模型", "Secondary model"],
  "scenes.storage.config": [
    "存在 config.toml（agent.model），carter CLI 也用它",
    "Stored in config.toml (agent.model); the carter CLI uses it too",
  ],
  "scenes.storage.assistant": [
    "存在助理设置里；判定模型可在「设置 › 工单判定」调整",
    "Stored in assistant settings; the judging model is under Settings › Ticket judging",
  ],
  "scenes.storage.app": ["存在应用设置里，只有本应用用", "Stored in app settings, used only here"],
  "scenes.sessionTip": [
    "发起这次调用的那条会话当前用的模型（可能中途切过）",
    "The model the calling session currently uses (it may have switched mid-way)",
  ],
  "scenes.unsetTip": ["未设置，跳过", "Not set; skipped"],
  "scenes.missingTip": [
    "{model} 已不在任何渠道里，跳过",
    "{model} is no longer in any provider; skipped",
  ],
  "scenes.defaultTag": ["（默认）", " (default)"],
  "scenes.unset": ["未设置", "Not set"],
  "scenes.unavailable": ["无可用模型", "No model available"],
  "scenes.sessionCurrent": ["会话当前模型", "Session's current model"],
  "scenes.cliShared": ["CLI 共用", "Shared with CLI"],
  "scenes.assistant": ["助理", "Assistant"],
  "scenes.appOnly": ["本应用", "This app"],
  "scenes.default": ["默认：{value}", "Default: {value}"],
  "scenes.reset": ["恢复默认", "Reset to default"],
  "scenes.effectiveLabel": ["实际使用", "In use:"],
  "scenes.intro": [
    "每个场景可以指向主模型或副模型（跟着它们变，在「模型」页设置），也可以直接钉死一个具体模型。用不上时沿箭头往后找，高亮的那一格是此刻实际会用的；会话模型指发起调用的那条会话当前用的模型（可能中途切过）。改动从下一次调用起生效，助理对话会当场切换。",
    "Each scene can point at the main or secondary model (following whatever the Models page sets), or pin a specific model. If one is unusable, the chain falls through to the next; the highlighted step is what is actually used. The session step means the calling session's current model (it may have switched mid-way). Changes apply from the next call; the assistant chat switches immediately.",
  ],
  "scenes.empty": ["还没有配置模型", "No models configured yet"],
  "scenes.defaultName": ["默认", "default"],
  "scenes.changed": ["{scene} → {model}", "{scene} → {model}"],
  "catalog.fetch": ["拉取目录", "Fetch catalog"],
  "catalog.error": [
    "读不到模型目录，只能手写 meta：{error}",
    "Catalog unavailable; enter meta by hand: {error}",
  ],
  "catalog.placeholder": ["从目录选择模型…", "Pick a model from the catalog…"],
  "catalog.deprecated": ["{name}（已弃用）", "{name} (deprecated)"],
  "sessions.hits": ["命中 {n} 条会话", "{n} chats matched"],
  "sessions.untitled": ["未命名会话", "Untitled chat"],
  "sessions.matches": ["{n} 处命中", "{n} matches"],
  "sessions.mine": ["我说的", "Mine"],
  "sessions.model": ["模型说的", "Model"],
  "sessions.intro": [
    "这里是全部会话，按工作目录分组，包括当前对话之外的目录。会话文件在 ~/.carter/projects/<项目>/*.jsonl，与 carter 命令行共用 —— 那边也能 /resume 到这些对话。点开别的目录的会话时，工具与工作目录都跟着那条会话自己记的目录走。",
    "Every chat, grouped by working directory, including directories other than the current one. Session files live in ~/.carter/projects/<project>/*.jsonl and are shared with the carter CLI — it can /resume them too. Opening a chat from another directory uses that chat's own cwd for tools and the working directory.",
  ],
  "sessions.searchPlaceholder": [
    "搜索全部会话内容（跨所有目录）…",
    "Search all chats across every directory…",
  ],
  "sessions.clear": ["清空", "Clear"],
  "sessions.clearSearch": ["清空搜索", "Clear search"],
  "sessions.filter.all": ["全部", "All"],
  "sessions.filter.mine": ["我说过", "Written by me"],
  "sessions.filter.model": ["模型说过", "Written by the model"],
  "sessions.onlyHere": ["只看当前目录", "Only this directory"],
  "sessions.time.any": ["不限时间", "Any time"],
  "sessions.time.7": ["7 天", "7 days"],
  "sessions.time.30": ["30 天", "30 days"],
  "sessions.searching": ["搜索中…", "Searching…"],
  "sessions.noResults": ["没有找到包含「{q}」的会话。", "No chats containing “{q}”."],
  "sessions.empty": ["还没有历史会话。", "No chat history yet."],
  "sessions.count": ["{n} 条", "{n} chats"],
  "sessions.dirs": ["{n} 个目录", "{n} directories"],
  "sessions.current": ["当前", "Current"],
  "sessions.refresh": ["刷新", "Refresh"],
  "changes.intro": [
    "输入框上方的变更条会汇总「到目前为止改了哪些文件」（可随时清空、重新统计）。这份清单来自对工作目录的文件系统监听，不是解析模型调用的参数 —— 所以 bash、脚本、子进程的写入都算在内。下面配置的是清单不看哪些文件；点开清单里的文件还能看到改动 diff。",
    "The change bar above the composer summarizes which files have changed so far (clear and recount at any time). It comes from watching the working directory, not from parsing model calls — writes by bash, scripts and subprocesses all count. Below you configure which files it ignores; clicking a file shows its diff.",
  ],
  "changes.extra": ["额外忽略规则", "Extra ignore rules"],
  "changes.extraHint": [
    "一行一条，相对会话的工作目录。含 / 的按相对路径匹配（dist/**）；不含 / 的按任意层级的名字匹配（*.log、__generated__）。以 # 开头的行是注释。",
    "One per line, relative to the session's working directory. Patterns with / match paths (dist/**); those without match names at any depth (*.log, __generated__). Lines starting with # are comments.",
  ],
  "changes.extraPlaceholder": [
    "# 例如\n*.snap\ncoverage/**\nfixtures/large",
    "# e.g.\n*.snap\ncoverage/**\nfixtures/large",
  ],
  "changes.unsaved": ["未保存", "Unsaved"],
  "changes.always": ["始终忽略", "Always ignored"],
  "changes.alwaysHint": [
    "这些是固定规则，不需要也不能在这里配置。构建产物与依赖目录几乎总是噪音，让每个项目手写一遍没有意义。",
    "Fixed rules — nothing to configure here. Build output and dependency folders are almost always noise; writing them out per project would be pointless.",
  ],
  "changes.dirs": ["目录（任意层级）", "Directories (any depth)"],
  "changes.files": ["文件名", "File names"],
  "changes.git": ["gitignore 与本轮 diff", "gitignore and this turn's diff"],
  "changes.gitHint": [
    "工作目录在 git 仓库里时，清单会尊重 .gitignore（含嵌套的与全局 excludes）—— 装了 git 就用 git check-ignore 判断，没装则用进程内的同一套 ripgrep 引擎，两种情况下清单一致。",
    "Inside a git repository the list respects .gitignore (including nested and global excludes) — judged by git check-ignore when git is installed, or by the same in-process ripgrep engine otherwise; both give the same list.",
  ],
  "changes.turnHint": [
    "预览里的「本轮改动」也来自 git：每轮开始时用 git stash create 给当前工作区拍一张快照（只写对象，不动工作区），结束时用 git diff 算这一轮真正改了什么。",
    "The “this turn” diff also comes from git: at the start of each turn git stash create snapshots the working tree (objects only, nothing is touched), and git diff computes what actually changed.",
  ],
  "changes.noGitHint": [
    "不是 git 仓库、或者本机没装 git 时，清单与文件预览仍然可用，但没有 diff —— 没有基线就还原不了改动前的内容。",
    "Outside git, or without git installed, the list and file preview still work but there is no diff — without a baseline the previous content cannot be recovered.",
  ],
  "about.version": ["版本", "Version"],
  "about.check": ["检查更新", "Check for updates"],
  "about.checking": ["检查中…", "Checking…"],
  "about.upToDate": ["已经是最新版本", "You are up to date"],
  "about.available": ["有新版 {v}", "Version {v} available"],
  "about.availableAsset": [
    "有新版 {v}（{asset}，{size}）",
    "Version {v} available ({asset}, {size})",
  ],
  "about.installing": ["正在安装", "Installing"],
  "about.restarting": ["即将重启", "Restarting"],
  "about.updateTo": ["更新到 {v}", "Update to {v}"],
  "about.releasePage": ["发布页", "Release page"],
  "about.notes": ["{v} 更新内容", "What's new in {v}"],
  "about.updateHint": [
    "点「更新到」就会下载安装包、静默装好，然后 Carter 自己重启到新版本。Release 里直接放各平台的安装包：Windows 的 NSIS、macOS（Apple Silicon）的 DMG、Linux 的 deb。",
    "“Update to” downloads the installer, installs it silently, and Carter restarts into the new version. Releases ship per-platform installers: NSIS for Windows, DMG for macOS (Apple Silicon), deb for Linux.",
  ],
  "about.paths": ["路径", "Paths"],
  "about.configFile": ["配置文件", "Config file"],
  "about.shared": ["共享数据", "Shared data"],
  "about.private": ["应用私有", "App-private"],
  "about.defaultCwd": ["默认工作目录", "Default working directory"],
  "about.pathsHint": [
    "共享数据（config / sessions / skills / models.json）与 carter 命令行是同一份。应用私有目录只放本应用独有的东西：原始报文抓包、界面设置。",
    "Shared data (config / sessions / skills / models.json) is the same one the carter CLI uses. The app-private directory holds only what is unique to this app: raw captures and UI settings.",
  ],
  "about.status": ["当前状态", "Status"],
  "about.exists": ["已存在", "Present"],
  "about.configMissing": [
    "还没建出来 —— 去「渠道」页加一个渠道",
    "Not created yet — add a provider on the Providers page",
  ],
  "about.cache": ["models.dev 缓存", "models.dev cache"],
  "about.cacheMissing": [
    "还没有 —— 去「模型」页点「刷新元数据」",
    "Not yet — click “Refresh metadata” on the Models page",
  ],
  "about.sources": ["目录来源", "Catalog source"],
  "about.builtinSnapshot": ["内置快照（{date}）", "Bundled snapshot ({date})"],
  "about.builtinRetry": [
    "内置快照（{date}）· {time} 尝试联网刷新未成功",
    "Bundled snapshot ({date}) · refresh attempt at {time} failed",
  ],
  "about.snapshotInfo": ["{source} · {time} · {n} 条", "{source} · {time} · {n} entries"],
  "about.defaultModel": ["默认模型", "Default model"],
  "about.unset": ["（未设置）", "(not set)"],
  "about.todo": ["这一版还没做的事", "Not done in this version"],
  "about.todoHooks": [
    "hooks / env / system.md —— 只在配置文件里能改。",
    "hooks / env / system.md — editable only in the config file.",
  ],
  "about.todoSandbox": [
    "工具审批与沙箱 —— 首版不做，但拦截点已经在底座预留。",
    "Tool approval and sandboxing — not in this version, but the interception points already exist in the core.",
  ],
  "about.todoKey": [
    "API Key 进系统凭据库 —— 目前和命令行一样存在 config.toml 里（或写成 ${环境变量} 由环境提供）。",
    "API keys in the system keychain — for now they live in config.toml like the CLI (or come from ${ENV}).",
  ],
  "about.todoMcp": [
    "单个 MCP 工具的开关 —— MCP 工具名要连上 server 才知道，所以只能在 server 一级启停。",
    "Per-tool MCP switches — MCP tool names are only known once a server connects, so toggling happens at the server level.",
  ],
  "about.repo": ["carter 仓库", "carter repository"],
  "about.tagline": [
    "底层是一个 Rust agent harness，本应用只做界面与编排。",
    "Underneath is a Rust agent harness; this app provides the interface and orchestration.",
  ],
  "memory.kind.prefer": ["偏好", "Preference"],
  "memory.kind.pitfall": ["坑", "Pitfall"],
  "memory.kind.fact": ["事实", "Fact"],
  "memory.hint.prefer": [
    "老板的习惯、口味与纠正后立下的规矩，跟人走。",
    "The user's habits, tastes and rules set after a correction; travels with the person.",
  ],
  "memory.hint.pitfall": [
    "这个项目踩过的坑，以及下次怎么绕开。工单复盘会自动写进来。",
    "Pitfalls hit in this project and how to avoid them next time. Ticket retrospectives write here automatically.",
  ],
  "memory.hint.fact": [
    "项目 / 环境事实：命令、约定、目录结构。",
    "Project and environment facts: commands, conventions, directory layout.",
  ],
  "memory.audience.chat": ["只管对话", "Chats only"],
  "memory.audience.worker": ["工单也遵守", "Tickets too"],
  "memory.title": ["记忆", "Memory"],
  "memory.add": ["添加", "Add"],
  "memory.intro": [
    "卡特从你和它的对话、以及派出去的工单里总结出来的东西。主对话、助理对话、工单读的都是这一份，按项目过滤后每轮注入。偏好跟人走；坑与事实跟项目走。",
    "What Carter has distilled from your conversations and the tickets it ran. Main chats, the assistant chat and tickets all read this one list, filtered by project and injected each turn. Preferences follow the person; pitfalls and facts follow the project.",
  ],
  "memory.filter.all": ["全部 {n}", "All {n}"],
  "memory.filter.prefer": ["偏好 {n}", "Preferences {n}"],
  "memory.filter.pitfall": ["坑 {n}", "Pitfalls {n}"],
  "memory.filter.fact": ["事实 {n}", "Facts {n}"],
  "memory.grouped": ["按类别分组", "Grouped by kind"],
  "memory.emptyAll": [
    "还没有记下什么。在对话里说「记住……」或在建议条上点「记住」，就会出现在这里。",
    "Nothing saved yet. Say “remember…” in a chat or click “Remember” on the suggestion bar and it appears here.",
  ],
  "memory.emptyKind": ["这一类还没有。", "Nothing in this kind yet."],
  "memory.footer": [
    "项目级的条目由工单收尾复盘自动写入，这里新增的默认对所有项目生效。一条记错的记忆会影响之后每一轮对话，拿不准就删掉。",
    "Project-level entries are written automatically by ticket retrospectives; entries added here apply to all projects by default. A wrong memory affects every later turn — delete it when unsure.",
  ],
  "memory.episodes": ["往期纪要", "Past briefings"],
  "memory.episodesHint": [
    "助理对话每天（或空闲几小时后）整理成一期。原话收进存档、不再进上下文，留下的是这里的纪要 —— 之后的对话靠它和上面那些记忆接上前情。",
    "The assistant chat is folded into a briefing each day (or after a few idle hours). The raw words are archived and leave the context; these briefings remain, and later chats pick up the thread from them and the memories above.",
  ],
  "memory.kindLabel": ["类别", "Kind"],
  "memory.scope": ["生效范围", "Applies to"],
  "memory.placeholder.pitfall": [
    "例如：这个仓库打包偶发 NSIS 下载哈希不匹配，重试即可",
    "e.g. Packaging here sometimes fails on an NSIS download hash mismatch; just retry",
  ],
  "memory.placeholder.fact": [
    "例如：测试命令是 bun run test，不要单独跑 vitest",
    "e.g. Tests run via bun run test; do not run vitest separately",
  ],
  "memory.placeholder.prefer": [
    "例如：周末别打扰我，线上故障除外",
    "e.g. Don't ping me on weekends unless production is down",
  ],
  "memory.toggleAudience": ["切换这条记忆由谁遵守", "Toggle who follows this memory"],
  "memory.inferred": ["推断", "Inferred"],
  "memory.inferredTip": ["这条是推断出来的，可以改或删", "Inferred; edit or delete it"],
  "memory.deleteTitle": ["删掉这条记忆", "Delete this memory"],
  "memory.deleteMessage": ["之后就不再按「{text}」行事了。", "It will no longer act on “{text}”."],
  "memory.edit": ["改", "Edit"],
  "memory.remove": ["删掉", "Delete"],
  "usage.days.7": ["7 天", "7 days"],
  "usage.days.30": ["30 天", "30 days"],
  "usage.days.90": ["90 天", "90 days"],
  "usage.intro": [
    "每跑完一轮就记一行：什么时候、哪个模型、多少 token、花了多少钱（~/.carter-app/usage/log.jsonl）。底栏那条统计只算当前这条对话；这里是把所有对话加起来的总账。明细保留 120 天，超过后随文件滚动清掉。子 agent 与压缩摘要的请求另算，不进这份账。",
    "Every finished turn appends a line: when, which model, how many tokens, how much it cost (~/.carter-app/usage/log.jsonl). The status bar counts only the current chat; this page totals every chat. Details are kept for 120 days and rolled off after that. Subagent and compaction requests are metered separately and not counted here.",
  ],
  "usage.total": ["总账", "Total"],
  "usage.cost": ["花费", "Cost"],
  "usage.turns": ["轮次", "Turns"],
  "usage.sessions": ["会话", "Chats"],
  "usage.emptyRange": ["这段时间还没有记账。", "Nothing recorded in this range."],
  "usage.byModel": ["按模型", "By model"],
  "usage.empty": ["还没有记账。", "Nothing recorded yet."],
  "usage.detail": ["{turns} 轮 · {tokens} token", "{turns} turns · {tokens} tokens"],
  "models.editTip": ["编辑这个模型", "Edit this model"],
  "models.noMeta": ["（未设 meta）", "(no meta)"],
  "models.context": ["上下文 {n}", "Context {n}"],
  "models.maxOut": ["最大输出 {n}", "Max output {n}"],
  "models.price": ["输入 {in} · 输出 {out}", "In {in} · out {out}"],
  "models.perMillion": [" / 百万 token", " / 1M tokens"],
  "models.reasoning": ["推理 {level}", "Reasoning {level}"],
  "models.setDefault": ["设为默认", "Set as default"],
  "models.setDefaultTip": ["新对话默认用它", "New chats use it by default"],
  "models.setFast": ["设为副模型", "Set as secondary"],
  "models.setFastTip": [
    "辅助场景（标题、记忆、助理等）默认指向它，见「场景模型」页",
    "Auxiliary work (titles, memory, assistant…) points here by default — see Scene models",
  ],
  "models.clearFast": ["清除副模型", "Clear secondary"],
  "models.clearFastTip": ["清除后回落主模型", "Clearing falls back to the main model"],
  "models.autoCompact": ["自动压缩上下文", "Auto-compact context"],
  "models.autoCompactHint": [
    "占用超过阈值时，把较早的对话换成摘要（手动随时可用 /compact）",
    "Past a threshold, older turns become a summary (or run /compact any time)",
  ],
  "models.threshold": ["触发阈值", "Threshold"],
  "models.maxOutputTitle": ["单次最大输出", "Max output per request"],
  "models.maxOutputUnset": ["未配置（由渠道决定）", "Not set (provider decides)"],
  "models.set32k": ["设为 32K", "Set 32K"],
  "models.maxOutputHint": [
    "每一次请求（含思考）最多能生成多少。推理模型的思考和正文共用这一份额度，给小了可能被思考吃光正文。别超过模型本身的输出上限（卡片上「输出」那一项），有的渠道收到超限值会直接报错。存在 config.toml，carter 命令行也按这个来。",
    "How much a single request (including thinking) may generate. Reasoning models share this budget between thinking and prose, so too small a value can be eaten by thinking. Keep it under the model's own output limit (the “out” figure on its card); some providers reject oversized values outright. Stored in config.toml, shared with the carter CLI.",
  ],
  "models.refreshing": ["拉取中…", "Fetching…"],
  "models.refresh": ["刷新元数据", "Refresh metadata"],
  "models.refreshBuiltin": [
    "这次没拉到在线目录，用的是本地缓存 / 内置快照（{n} 条）。{error}",
    "The online catalog was unreachable; using the local cache / bundled snapshot ({n} entries). {error}",
  ],
  "models.refreshed": [
    "已更新模型元数据（{n} 条{via}）",
    "Model metadata refreshed ({n} entries{via})",
  ],
  "models.refreshedVia": ["，走的是 {host}", " via {host}"],
  "models.add": ["添加模型", "Add model"],
  "models.intro": [
    "上下文窗口、能力与定价来自 models.dev 的本地缓存。缓存不在、或某条 meta 查不到时，只有那一行会标出原因 —— 其余照常显示。主模型（agent.model）是新对话默认用的；副模型（agent.fast_model）给标题、记忆、助理这类辅助活儿用 —— 要的是便宜和快，不必用最强的模型。每个场景具体指向谁、怎么回落，见「场景模型」页。",
    "Context window, capabilities and pricing come from the local models.dev cache. If the cache is missing or one meta cannot be resolved, only that row explains why — the rest render normally. The main model (agent.model) is the default for new chats; the secondary model (agent.fast_model) handles auxiliary work like titles, memory and the assistant — cheap and fast beats strongest. See Scene models for what each scene points at and how fallback works.",
  ],
  "models.empty": [
    "还没有模型。先到「渠道」页给某个渠道加上模型。",
    "No models yet. Add models to a provider on the Providers page first.",
  ],
  "models.defaultSet": ["默认模型已设为 {ref}", "Default model set to {ref}"],
  "models.fastSet": ["副模型已设为 {ref}", "Secondary model set to {ref}"],
  "models.fastCleared": ["副模型已清除", "Secondary model cleared"],
  "modelRows.label": ["模型", "Models"],
  "modelRows.metaByProvider": ["元数据按 {provider} 匹配", "Metadata matched via {provider}"],
  "modelRows.refFormat": [
    "模型引用写作 渠道名/显示名",
    "Model references read provider/display name",
  ],
  "modelRows.fetchUpstream": ["从上游拉取", "Fetch from provider"],
  "modelRows.pickCatalog": ["从目录选", "Pick from catalog"],
  "modelRows.add": ["添加", "Add"],
  "modelRows.unbound": [
    "有 {n} 个模型没绑元数据（{names}）。carter 要靠 meta 解析模型，保存前得给它们各绑一个 —— 名字对不上目录时，用行尾的「绑元数据」搜一个。",
    "{n} models have no metadata ({names}). Carter needs meta to resolve models, so bind each before saving — when a name does not match the catalog, search one with “Bind metadata” at the end of the row.",
  ],
  "modelRows.empty": [
    "还没有模型。用「从上游拉取」问渠道自己要，或者从目录里选。",
    "No models yet. Use “Fetch from provider” to ask the provider, or pick one from the catalog.",
  ],
  "modelRows.bindTitle": ["给这一行绑元数据", "Bind metadata to this row"],
  "modelRows.newModel": ["新模型", "New model"],
  "modelRows.collapse": ["收起这一行", "Collapse this row"],
  "modelRows.expand": ["展开编辑这一行", "Expand to edit this row"],
  "modelRows.unboundBadge": ["未绑元数据", "No metadata"],
  "modelRows.brokenBadge": ["meta 查不到", "Meta not found"],
  "modelRows.unnamed": ["（未命名）", "(unnamed)"],
  "modelRows.bindSearchTip": [
    "在 models.dev 目录里搜一个元数据绑上来",
    "Search models.dev and bind one",
  ],
  "modelRows.rebind": ["改绑定", "Rebind"],
  "modelRows.bind": ["绑元数据", "Bind metadata"],
  "modelRows.removeTip": ["删除这个模型", "Delete this model"],
  "modelRows.displayName": ["显示名（引用名）", "Display name (reference)"],
  "modelRows.displayPlaceholder": ["如 haiku", "e.g. haiku"],
  "modelRows.reference": ["模型引用：渠道名/{name}", "Reference: provider/{name}"],
  "modelRows.nameHint": ["只能用字母、数字、-、_", "Letters, digits, - and _ only"],
  "modelRows.apiName": ["实际模型名", "Actual model name"],
  "modelRows.apiPlaceholder": ["留空 = 显示名", "Empty = display name"],
  "modelRows.apiHint": ["真正发给上游的名字", "The name actually sent upstream"],
  "modelRows.meta": ["元数据 meta", "Metadata (meta)"],
  "modelRows.metaHint": ["models.dev 的查找 id", "Lookup id on models.dev"],
  "modelRows.metaPlaceholder": [
    "服务商/模型id，如 anthropic/claude-sonnet-4-5",
    "provider/model-id, e.g. anthropic/claude-sonnet-4-5",
  ],
  "modelRows.reasoning": ["默认推理", "Default reasoning"],
  "modelRows.reasoningCustom": ["配置里是自定义取值", "Custom value in config"],
  "modelRows.reasoningCustomTip": [
    "这个取值界面改不了，去配置文件里改",
    "This value is edited in the config file, not here",
  ],
  "modelRows.reasoningPlaceholder": ["留空 = 不写这个键", "Empty = key omitted"],
  "modelRows.customReasoning": ["自定义推理", "Custom reasoning"],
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
