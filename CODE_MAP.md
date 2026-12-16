# Code Map

给维护者的地图：**改什么去哪找**。产品说明看 README，工程约定看 AGENTS.md。

## 分层

```
前端 (src/)                 React 19，只通过 src/lib/api/ 调后端
  ▼ invoke / 事件
src-tauri/src/commands/     #[tauri::command] 按领域分文件；lib.rs 只剩启动、托盘、注册
  ▼
crates/carter-app-core/     全部业务逻辑；不依赖 Tauri，能脱离 webview 测
  ▼
carter / llm_adapt_core     底层的 agent 循环、工具、会话、协议编解码
```

一个请求的典型路径：`组件 → api.ts 的封装 → tauri 命令 → core 的函数 → 返回/事件 → events.ts 分流进 store`。

## 前端（`src/`）

| 路径 | 职责 |
| ---- | ---- |
| `lib/api.ts` | 再导出 `lib/api/*`；外部只从这里引 |
| `lib/api/` | **唯一**调用 `invoke` 的地方。按领域分文件：`types`（事件与视图类型）、`session`、`channels`、`assistant`、`team`、`skills`、`connectors`、`update` … |
| `lib/events.ts` | 事件总线接进 store；按 `session_id` 分流主对话 / 侧边聊天；增量按帧合并 |
| `store.ts` | zustand 状态根：会话、消息项、界面开关 |
| `lib/updater.ts` | 一键更新的前端状态（首页提示条与关于页共用一份） |
| `components/ReleaseNotes.tsx` | 一版的更新说明（Markdown），首页提示条与关于页共用 |
| `lib/sessionOps.ts` | 会话级操作的组合（新建、切换、刷新、带着草稿打开助理对话） |
| `lib/teamUi.ts` / `ticketUi.ts` | 团队看板 / 工单的纯展示逻辑（有 bun 测试） |
| `views/settings/` | 设置页各分区；`ScenesPage` 是场景模型；`DecisionPage` 是工单判定（大语言模型 / Jev 决策模型）；`ConnectorsPage` / `SkillsPage` / `AboutPage` 是连接器、技能、更新；`CapturesPage` 是抓包占用与一键清理；`MemoryPage` 是统一长期记忆与往期纪要 |
| `views/team/` | 团队看板、依赖图、任务抽屉 |
| `views/assistant/` | `DeskPage` 秘书工作台（工作瀑布 + 工单抽屉 + 顶部数字带）；`AssistantSettings.tsx` 观察源与接单规则；`SuperviseSection` 折叠的拍板与汇报配置；`bits.tsx` 值守灯等共用零件 |
| `lib/sourceTemplates.ts` | 观察源模板：点一下带到助理对话，让卡特先跑出真实输出再存 |
| `components/chat/secretary.tsx` | 老板对话里的请示卡片与简报卡片 |
| `components/ContextPanel.tsx` | 上下文面板：点输入框旁的占用环打开，按类目拆开窗口占用（堆叠条 + 表格 + 记忆/技能明细） |
| `components/` | 输入框、侧栏、更新提示条、工具卡片渲染；`BackgroundTasksBar` 是后台任务条（后台命令 + 后台子 agent 组，含「终止」） |
| `components/toolcards/ToolCard.tsx` | 按工具名分派的卡片；`AgentCard` / `AgentRows` 是 `task` 的三层呈现（卡 → 子 agent 行 → 它的工具卡），行里的工具卡从 store 的 `agentTools[agent_id]` 取 |
| `components/ChatView.tsx` | 再导出 `components/chat/*` |
| `components/chat/` | 对话主区：`fragments`（正文片段）、`changes`（本轮动过的文件）、`turns`（一轮消息）、`list`（列表与贴底滚动）、`chrome`（头部 / 待办 / 输入区与 `ChatView` 本体） |
| `components/payload/` | 报文面板：JSON 树、SSE 时间线、可视化 |

## 应用核心（`crates/carter-app-core/src/`）

### 会话与消息

| 文件 | 职责 |
| ---- | ---- |
| `session/mod.rs` | 会话入口：`start_session` / `attach_session`、`SessionCtx`、GUI 说明 |
| `session/runner.rs` | `Runner` 结构体、主循环、命令分发、提交 |
| `session/turn.rs` | 跑一轮：系统提示、工具池、`run_one_turn`、目标驱动 |
| `session/compact.rs` | 压缩与上下文占用 |
| `session/context_breakdown.rs` | 上下文面板的固定部分：系统提示 / 技能 / 记忆 / 工具 / MCP 按来源拆开计数 |
| `session/events.rs` | 文件变更监听、事件发射、轮末钩子 |
| `session/helpers.rs` | 自由函数：目标落盘、插队 / 撤回、输入展开、续接 |
| `steer.rs` | 插话：一轮进行中用户补的话，下一次请求就带给模型（carter 的 `RunOptions.steer`） |
| `session/sinks.rs` | carter 的渲染出口 → IPC（`TxSink` / `ContextTap` / `CompactSink`） |
| `sessions.rs` | 对话管理：列举、重命名、fork、删除、搜索、导出 |
| `shell.rs` | 应用状态根 `AppShell`：配置、会话表、事件广播 |
| `view.rs` | 会话历史 → 前端展示形态 |
| `history.rs` | 历史自愈：补上「有 tool_use 没有 tool_result」的断口 |
| `title.rs` / `timeline.rs` / `prompts.rs` / `images.rs` | 标题、每轮起止时刻、用户原文、图片：都只服务界面 |
| `side.rs` | 侧边聊天（`/btw`）：会话管理；转录与说明在 `carter::side` |
| `peers.rs` + `tools/peer.rs` | 跨会话消息 |
| `protocol.rs` | App ↔ 前端 的 IPC 契约（事件与视图类型） |

### 工具

| 文件 | 职责 |
| ---- | ---- |
| `tools/mod.rs` | 工具池装配：按会话 cwd 包路径解析、套用户开关、外包记录层。**bash / grep / ask_user / 后台命令 / 并发 task（前台 + 后台）/ goal_update 都在 carter 里**，这里只重建 `task` 的工具快照让子 agent 也遵守开关，并把句柄上的 `background_agents` 登记表挂给它 |
| `tools/record.rs` | 记录包装层：完整参数 / 结果 / 耗时 → 界面；从 carter 的 task-local 取 `agent_id` 标在事件上，界面据此把子 agent 的调用收进它那一行 |
| `tools/remember.rs` | `save_memory` 的应用版：写统一长期记忆（`assistant.json`），不再写 `CARTER.md` |
| `tools/multi_skill.rs` | 多根 `skill` 工具 |
| `tools/cwd.rs` / `control.rs` / `record.rs` | 相对路径解析、按调用控制（实现 carter 的 `CommandControl`）、调用记录 |
| `tools/schedule.rs` | 定时任务 |
| `tools/settings.rs` | `carter_settings`：对话里读写本应用的 `settings.json` 与 `config.toml`（定点、带校验、密钥打码） |

### 配置与模型

| 文件 | 职责 |
| ---- | ---- |
| `app_settings.rs` | 界面设置（主题、工具开关、加速/代理、自动更新） |
| `scene_models.rs` | 场景模型：八个场景各用哪个模型、回落链（设置页「场景模型」与运行时共用一份规则） |
| `config_edit.rs` | 保真编辑 `~/.carter/config.toml`（保留注释与 `${ENV}`） |
| `catalog.rs` / `models_sync.rs` / `upstream_models.rs` | 模型目录、按需补元数据、从上游拉清单 |
| `templates.rs` | 渠道模板（kind / base_url / 该绑哪家目录） |
| `paths.rs` / `platform.rs` | 应用私有路径、OS / shell 探测、PATH 补全 |

### 网络与更新

| 文件 | 职责 |
| ---- | ---- |
| `net.rs` | **所有外网下载的统一入口**：GitHub 加速站、并发抢源、子进程代理变量。改镜像策略只改这里 |
| `update.rs` | 自更新：查 Release → 挑安装包 → 下载 → 交给系统装 |

### 技能与连接器

| 文件 | 职责 |
| ---- | ---- |
| `skills/mod.rs` | 模块说明、`RootKind`、再导出 |
| `skills/scan.rs` | `Scan`：扫描根、并集、列表、读取。**符号链接按目录处理** |
| `skills/edit.rs` | 启停（搬目录 / 忽略名单）、新建、删除 |
| `skills/roots.rs` | 扫描路径管理与预设 |
| `skills/host.rs` | 内置技能 `carter-settings`：启动时写进 `~/.carter/skills/`，教模型每个设置项的含义、界面位置与生效时机。**改正文要把 `VERSION` +1**，否则装好的旧版不更新 |
| `connectors/mod.rs` | IM 连接器：厂商表、CLI / skill / 登录态三层探测、安装与登录 |
| `connectors/bun.rs` | 包管理器选路：优先 bun，没有就下载一份，再没有退回 npm；国内源兜底 |

### 团队与助理

| 文件 | 职责 |
| ---- | ---- |
| `team/` | 目标 / 任务 / 看板，存项目里的 `.carter/`，靠 git 同步 |
| `team/tool/mod.rs` | `team` 工具的动作分发（测试在 `tool/tests.rs`） |
| `team/store.rs` / `model.rs` / `validate.rs` | 一实体一文件、数据模型、校验器 |
| `team/git.rs` / `events.rs` / `inbox.rs` | git 通道、事件流、收件箱 |
| `team/skills.rs` | 写进项目的内置技能（carter-team / goal / task / board） |
| `assistant/` | 卡特助理（秘书）：观察源 → 评估 → 派单 → 值守 → 请示 / 简报。老板只和秘书对话，工单只听秘书的 |
| `assistant/feed.rs` | 秘书工作流（`assistant-feed.jsonl`）：工作台页面的瀑布消息，派单 / 汇报 / 拍板 / 请示都记在这里 |
| `assistant/briefing.rs` | 定期简报：只汇总这段时间真动过的工单（没动就不发），写进老板 ↔ 秘书对话。做完一件事则立刻由 `chat::push_completion` 单独汇报（汇总 + `【详情】`） |
| `assistant/runtime.rs` / `eval.rs` / `memory.rs` | 轮询主循环、事件评估、**统一长期记忆**（偏好 / 坑 / 事实；所有会话按 cwd 注入，工单收尾自动复盘） |
| `assistant/charter.rs` | 授权书：动作类别、风险分级、子工单收窄 |
| `assistant/ledger.rs` | 决策台账（`ledger.jsonl`，追加写；不作为状态源） |
| `assistant/escalation.rs` | 请示：四段式、期限、答复状态机 |
| `assistant/supervise.rs` | 值守轮：事件批次、判断、升级人 |
| `assistant/verify.rs` | `ready` 的证据核对：检查、git 改动、返工 |
| `assistant/metrics.rs` | 值守指标（从台账聚合） |
| `assistant/wait.rs` | 「等回复」：工单声明在等什么，新行先对等待名单、命中直接唤醒，不经评估；探测命令（工单自己给的拉对方后续的命令）也在这里跑 |
| `assistant/trigger.rs` | 触发命令：一条长驻命令，吐一行就让来源立刻查一次（看护进程、退避重启、状态） |
| `tools/assistant_*.rs` | 助理对话里的工单、配置、汇报工具；`assistant_decide.rs` 是值守专用的查看 / 验证 / 判断 / 请示 / 收尾 |
| `tools/guard.rs` | 外部动作识别（推送、发消息、删除、加依赖……），写台账并叫醒值守 |

### 其它

| 文件 | 职责 |
| ---- | ---- |
| `changes.rs` | 观察文件系统得出「这一轮改了哪些文件」 |
| `capture.rs` / `inspect.rs` / `preview.rs` | 原始报文捕获（含占用统计、清空、随会话删除）、语义视图、变更预览 |
| `schedules.rs` / `memory_suggest.rs` | 定时任务、记忆建议（现在只提纠正候选，交给当天日记；长任务目标的状态机在 `carter::goal`） |
| `diary/` | **个人日记**：每轮用户亲口说的话先落 `pending.jsonl`（不调模型），一天过去后压成 `~/.carter-app/diary/<日期>.md`。按天、个人级、只追加，不进上下文也不进检索；跨天或下次启动补写，没事就不建文件 |
| `memory/` | **个人档案**：日记整理成画像 / 偏好 / 纠正 / 手头的事四个目录（`~/.carter-app/memory/<领域>/*.md`），一篇一个主题、写成自然语言的结论。注入按 `Surface` 过滤、4k 预算并按领域均分；整理与初始化都是普通会话，用通用文件工具直接写 Markdown，没有专用记忆工具 |
| `markup.rs` | 消息里的界面标记（`<carter-context>` 卡片 / `<carter-quote>` 引文）。**把消息当材料用之前先剥掉**（摘录历史、写纪要）：标签混进生成的提示词，界面会把它重新认成一张卡片 |

## Tauri 层（`src-tauri/`）

| 路径 | 职责 |
| ---- | ---- |
| `src/lib.rs` | 启动：插件、托盘、事件总线、`generate_handler!` 注册名单、共用 `prelude` |
| `src/commands/<领域>.rs` | 命令本体，按领域分文件（app / update / session / channels / schedules / assistant / tools / skills / connectors / mcp / input / inspect / team） |

新增命令三处同改：`commands/<领域>.rs`、`lib.rs` 的注册名单、`src/lib/api/<领域>.ts`；必要时 `capabilities/default.json`。

## 跨语言同步点

改这些地方必须两边一起改，否则界面静默错位：

- `protocol.rs` 的结构体 ↔ `src/lib/api/types.ts` 的类型
- 事件名常量：`src-tauri/src/lib.rs` / `commands/update.rs` ↔ `api.ts` / `api/update.ts`
- `update::REPO` ↔ `src-tauri/Cargo.toml` 的 `repository`
- `update::INSTALLERS_MARK` ↔ `scripts/release-notes.ts` 的 `INSTALLERS_MARK` ↔ `release.yml` 里写进正文的那一行

## 脚本（`scripts/`）

| 脚本 | 职责 |
| ---- | ---- |
| `init.ts` / `sandbox.ts` / `clean.ts` | 初始化、隔离数据目录跑 dev、清产物 |
| `build.ts` / `upgrade.ts` | 按平台打包、三处版本号一起改并打 tag |
| `release-notes.ts` | 由提交标题生成一版的更新说明；发布流水线用它写 Release 正文 |
| `logs.ts` | 跟踪 `~/.carter-app/app.log` |

## 大文件的拆法

超过千行的文件按「一个文件一个职责」拆成目录模块，**对外接口不变**：

- Rust：`xxx.rs` → `xxx/mod.rs` + 子文件，`mod.rs` 用 `pub use` 再导出，调用方仍写 `xxx::yyy`。
  子文件之间靠 `use super::*` 共享；需要跨文件用的项标 `pub(super)` / `pub(crate)`。
- TS：`Xxx.ts(x)` → `xxx/` 目录 + 原文件只留 `export * from`，外部 import 路径不变。
- 测试单独放 `tests.rs`，内层 `mod` 不要与文件同名（clippy 会警告）。

## 常见改动落点

- **换镜像 / 加源**：`net.rs` 的 `GITHUB_ACCELS` / `MODEL_SOURCES`。模型目录快照在 carter 里，换源要改那边。
- **加一个连接器**：`connectors/mod.rs` 的 `VENDORS` 加一项（安装命令、登录方式、技能来源）。
- **改技能扫描规则**：`skills/scan.rs` 的 `Scan::from_settings_at` 与 `discover_at`。
- **加一个前端可见状态**：`protocol.rs` → `api.ts` → `events.ts` → store。
- **改助理页的两栏**：`store.assistantTab` 三处一起改 —— `AssistantHeader` 的药丸（`chat/list.tsx`）、`ChatView` 的 `desk` 分支（`chat/chrome.tsx`）、`sessionOps` 的 `openAssistantDesk` / `openSecretaryChat`。
