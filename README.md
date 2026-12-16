# carter-app

Tauri + React 桌面 agent 客户端。底层复用 **carter**（agent harness）与 **llm_adapt**（线协议底座）。

## 它是什么

一个能自己跑工具的对话客户端，同时把「模型看到的原始报文」摊开给你看。四件事：

1. **三种线协议原生支持** —— Anthropic Messages / OpenAI Chat Completions / OpenAI Responses。
   渠道按自己声明的协议说话，不做有损归一化。
2. **模型原生的远程工具** —— Anthropic 的 `web_search`、Responses 的 `web_search` 等由厂商自己
   执行。渠道不支持时**明确报出来**，不会静默丢掉让你以为开了。
3. **思考 / 工具 / 多模态统一抽象** —— 走 llm_adapt 的 IR：思考签名、工具结果里的图片、
   认不出的服务端工具块都保得住，块与块的顺序也保得住。
4. **原始报文检视** —— 对话里任意一轮，都能查到产生它的那次 HTTP 请求。
   「可视化」一页把字节**解回 IR** 之后按语义摊开（系统提示词、工具清单、上下文、
   回答与思考、token），「格式化」一页把请求与响应分开摊成结构化 JSON（响应是流式的
   话，就是一串排开、各自美化的 SSE 事件），「原始」一页是不做任何改动的字节。

## 常驻助理

侧栏左下的「助理」是一个常驻后台的主动式助理，移植自 DeepSeek 开源的
dsh-superagent 原型，按单人桌面场景做了裁剪：

- **观察源**：定时跑一条命令（`gh`、`git`、钉钉 `dws` …），输出里新出现的行就是事件。
  第一次检查只记下现状，不会把积压的东西当成新事件。能推的来源可以再配一条**触发命令**
  （webhook 转发、`inotifywait`、`fswatch`）：它每吐一行就立刻查一次，不靠轮询等。
- **接单规则**：一句话写清什么样的事可以替你做。副模型读事件、对照规则判断接单 /
  送进已有工单 / 忽略 —— 拿不准就忽略，不追问。
- **工单**：接了单就在后台开一条普通对话去做，侧栏里看得到、点开能接着聊。执行对话
  必须用 `assistant_report` 汇报结局（待查看 / 等你拍板 / 受阻 / 失败 / 无需处理 / 等回复）。
- **等回复**：工单回复了对方（群里 @ 你的人、私聊你的人）之后，可以说明「在等谁的什么话」
  停下来。观察源里一出现匹配的行就直接送回这张工单接着干，不经过评估、不排队；
  等的时候不占并发名额，到期没等到也会叫醒它一次。有人在等时，那个观察源会自动
  加密到 30 秒一次；配了触发命令的来源本来就不用等轮询。观察源看不到对方下文的场景
  （群里不 @ 你的回复），工单可以再给一条只拉那个人后续消息的**探测命令**，运行时每
  30 秒替它跑，新出现的行直接送回工单。
- **只在需要你时出声**：工单进入要人处理的状态才发系统通知；托盘标题显示待处理件数。
- **先观察再放手**：默认「只观察」，只记录「本来会接」，你批准才开工；看着判得对了再切「自动接单」。

- **和助理聊**：侧栏「新对话」下面的「卡特助理」打开一条常驻的对话（固定会话 id `assistant`），
  它随应用启动、切走也不关。
  直接说「帮我盯着主干 CI，挂了就修」，助理会自己建观察源（先试跑一次命令，跑不通不保存）、
  写接单规则、切换模式；工单要你处理、或观察模式下命中规则时，汇报会推进这条对话，
  你直接回答、说「开工」就能让它接着办。这些工具只在这条对话里有，工单的执行会话改不了自己的规则。

关掉窗口不会退出 —— 应用收进托盘接着盯；真要退出用托盘菜单的「退出」。
状态存在 `~/.carter-app/assistant.json`。

## 结构

```
crates/carter-app-core/   应用核心：会话编排、事件桥、状态根、报文捕获
                          刻意不依赖 Tauri —— 能脱离 webview 测
src-tauri/                薄薄一层：Tauri 命令 + 事件转发
src/                      React 前端
```

依赖方向是单向的：

```
React ──▶ src-tauri ──▶ carter-app-core ──▶ carter ──▶ llm_adapt
```

`carter` 与 `llm_adapt` 直接从 crates.io 引入（`carter = "0.1.4"`、`llm_adapt_core = "0.1.0"`）。
两个 crate 同属这个作者，发布前先在各自仓库里改、发布后再升版本号。

## 跑起来

```bash
bun run init          # 检查工具链 + 安装依赖 + 准备 .env（幂等）
bun run dev           # 打开桌面窗口：前端 HMR，Rust 改动自动重编重启
```

前置依赖见 [Tauri Prerequisites](https://v2.tauri.app/start/prerequisites/)。

### 常用脚本

| 命令                         | 作用                                                                         |
| ---------------------------- | ---------------------------------------------------------------------------- |
| `bun run dev`                | `tauri dev`                                                                  |
| `bun run dev:sandbox`        | 同上，但 `CARTER_HOME` / `CARTER_APP_HOME` 指向 `.sandbox/`，不碰真实数据；`--fresh` 清空重来，`--empty` 模拟全新用户 |
| `bun run build`              | 按当前操作系统自动选平台打安装包 → `target/release/bundle/`；额外参数转给 `tauri build` |
| `bun run build:win`          | Windows：NSIS + MSI。非 Windows 上走 `cargo-xwin` 交叉编译，只出 NSIS（需 `cargo install cargo-xwin`、`rustup target add x86_64-pc-windows-msvc`、nsis 与 llvm） |
| `bun run build:mac`          | macOS：`.app` + `.dmg`，只能在 macOS 上打                                     |
| `bun run build:linux`        | Linux：deb + rpm + AppImage，只能在 Linux 上打                                |
| `bun run build:debug`        | 带 devtools 与 sourcemap 的调试包                                            |
| `bun run check`              | `lint` + `typecheck` + `fmt:check` + `clippy`（`-D warnings`），提交前跑     |
| `bun run fix`                | biome 自动修 + `cargo fmt` + `clippy --fix`                                  |
| `bun run fmt`                | 只格式化（biome + cargo fmt）                                                |
| `bun run lint` / `typecheck` / `clippy` | 单独跑某一项检查                                                  |
| `bun run test`               | `test:web`（bun test）+ `test:rs`（整个 workspace 的 cargo test）            |
| `bun run test:core`          | 只测 `carter-app-core`，最常用                                               |
| `bun run logs [-f] [-n N]`   | 看 `~/.carter-app/app.log`；`--sandbox` 看沙箱的，`--path` 只打印路径        |
| `bun run upgrade [patch\|minor\|major\|x.y.z]` | 同步改三处版本号，并提交、打 tag；不带参数只打印当前版本 |
| `bun run release:notes [tag]` | 预览由提交记录生成的更新说明；不带参数是「上一个 tag 到 HEAD」 |
| `bun run clean [--web\|--all]` | 清 `dist/` 与 `cargo clean`；`--all` 连 `node_modules/`、`.sandbox/` 一起  |
| `bun run icon <png>`         | 由一张 1024×1024 PNG 生成全部平台图标                                         |

`web:dev` / `web:build` 只给 `tauri.conf.json` 的 `beforeDevCommand` / `beforeBuildCommand` 用。

### 发布

`bun run upgrade patch` 会同步改三处版本号、提交并打 tag；把 tag 推到远端即触发
发布流水线（[.github/workflows/release.yml](.github/workflows/release.yml)）。
也可以手动触发：Actions → **Release** → Run workflow，`tag` 填要发布的版本
（如 `v0.1.2`）；默认值 `dry-run` 只构建、不发 Release，适合先验证流水线。

Release 正文里的**更新说明由提交标题自动生成**（`feat` / `fix` / `perf`，见
`scripts/release-notes.ts`），应用里的「更新内容」读的就是它 —— 所以这三类提交的标题
要写成用户能看懂的一句话。发版前可以用 `bun run release:notes` 预览。

Release 里**只放三份安装包**，没有压缩包：

| 平台 | 文件 | 装法 |
| ---- | ---- | ---- |
| Windows | `carter-app_<版本>_x64-setup.exe`（NSIS） | 双击 |
| macOS（Apple Silicon） | `carter-app_<版本>_aarch64.dmg` | 打开镜像，把 Carter 拖进 Applications |
| Linux（x86_64） | `carter-app_<版本>_amd64.deb` | `sudo dpkg -i …` |

流水线（[.github/workflows/release.yml](.github/workflows/release.yml)）就是三台
构建机各跑一次 `tauri build`，产物直接传进 Release —— 不经过 cargo-dist，
所以不产生 tar.xz / zip 这类归档。发版步骤见 [docs/release.md](docs/release.md)。

### 应用内更新

Release 里既然就是安装包，应用就按平台把这一份下载下来交给系统装，不另养一套
「更新器专用」的归档与签名清单（见 `crates/carter-app-core/src/update.rs`）：

- 启动 8 秒后查一次 GitHub Release（**设置 → 外观 → 网络**里可以关掉），有新版时在
  **设置 → 关于** 挂一个提示；
- 首页提示条点「更新内容」可展开这一版的更新说明，**设置 → 关于** 里直接列出；
- 下载前把文件名和大小报出来，下载中可取消；下载完点「安装」——
  Windows 起 NSIS 安装程序，macOS 用 `hdiutil` 挂载、`ditto` 覆盖当前那个 `.app`，
  Linux 在终端里跑 `sudo dpkg -i`；
- 装完点「重启 Carter」切到新版。

下载走与连接器、团队同步同一条网络路径：官方源与各加速站**同时抢**，谁先回响应头
就用谁，官方源慢的时候不会再干等它超时；上一次成功的源会排到最前面。也吃
「设置 → 外观 → 网络」里填的代理。

也可以手动触发：Actions → **Release** → Run workflow，`tag` 填要发布的版本
（如 `v0.1.1`）。默认值 `dry-run` 只构建、不发 Release，适合验证流水线；tag 推送
则由 [release-on-tag.yml](.github/workflows/release-on-tag.yml) 转发成一次
workflow_dispatch —— dist 的 workflow 一次只能挂一种触发器。

### 网络

GitHub 连不上时（更新检查、连接器安装、团队同步）会自动改走 `gh-proxy.com` /
`ghproxy.net` / `ghfast.top` —— 多个源并发抢占，不是串行干等超时。models.dev 目录只有官方接口这一个在线源，拉不到就回退到打包快照，所以
离线首装也能直接配模型。这两项都可以在**设置 → 外观 → 网络**里调整，也可以填自己的
代理。

### 连接器的包管理器

lark-cli 这类装在 npm 上的连接器 CLI，默认改用 **bun**：本机 `PATH` 里有 bun 就用
用户的，没有就自动从 GitHub Release 下一位静态二进制到 `~/.carter-app/bin/`，再没有
才退回 npm。走 npm 时若用户没配过源，会把 `npm_config_registry` 指向国内镜像。

### 本地配置

`.env` 只在 debug 构建里加载，发布的安装包使用代码里的默认值。密钥放 `.env.local`（不会被提交）。

| 变量              | 默认                                         | 说明                         |
| ----------------- | -------------------------------------------- | ---------------------------- |
| `CARTER_LOG`       | `info,carter_app_core=info,carter=warn` | 日志过滤（tracing EnvFilter） |
| `CARTER_HOME`      | `~/.carter`                             | 与 CLI 共享的数据目录        |
| `CARTER_APP_HOME`  | `~/.carter-app`                         | 本应用独有的数据目录         |
| `CARTER_ACCEL`     | `1`                                     | `0` 关掉 GitHub 加速站（排障用） |
| `CARTER_NO_NETWORK` | 不设                                   | `1` 时不再主动联网补模型目录 |
| `CARTER_SHOT_SHORTCUT` | `Ctrl+Alt+Shift+S`                   | 全局截图快捷键。写坏了退回默认键 |

第一次跑需要至少一个渠道。可以直接在**设置 → 渠道**里新建（界面会写回
`~/.carter/config.toml`），也可以先在文件里配好：

```toml
[providers.anthropic]
kind = "anthropic"
api_key = "${ANTHROPIC_API_KEY}"
server_tools = ["web_search"]      # 可选：让模型自己联网搜索

  [providers.anthropic.models.sonnet]
  meta = "anthropic/claude-sonnet-4-5"
```

完整配置说明见 carter 仓库的 `config.example.toml`。会话、技能、记忆与 carter CLI 共用
`~/.carter/`；客户端独有的数据（原始报文捕获、界面设置）落在 `~/.carter-app/`。

## 输入框里能做什么

| 输入 | 行为 |
|---|---|
| `/` | 弹出命令菜单（每项一个高亮图标，不是一串 `/xxx`）。内置命令（`/new` `/model` `/cwd` `/fork` `/btw` `/goal` `/compact` `/export` `/settings` `/help`）由本应用执行 —— **从菜单点、或者直接打出来回车都一样**；`~/.carter/commands/*.md` 里的自定义命令按回车后由后端展开成 prompt |
| `@` | 弹出文件菜单（按工作目录里的路径模糊匹配）。发送时把文件内容按 `--- path ---` 包裹成上下文块注进去，超过 128 KB 的文件只给路径让模型自己读 |
| 粘贴图片 | 存进 carter 的内容寻址图片库（sha256 去重 + 长边压到 1568px），消息里只留 `[img:hash.ext]` 引用 —— 会话文件保持纯文本 |
| 点模型名 | 下拉切换本会话的模型（按渠道分组） |
| 点工作目录 | 原生目录选择器。换目录**会新开一个会话**：carter 的会话按 cwd 分文件存，换目录在磁盘上就是另一条对话 |
| 点右下角百分比 | 上下文占用环。悬停看 token 明细，点一下立刻压缩（等于 `/compact`） |

斜杠命令与 `@文件` 的展开都在**后端**做，不在输入框里 —— 展开后是几百行文件内容，
摆在输入框里给用户看着它发出去没有意义。这也让 GUI 与 CLI 走同一套规则
（自定义命令用 carter 的 `commands::expand`，图片用 `media::inline_user_attachments`）。

**模型正在干活时也能继续说话。** 发出去的消息进「排队中」，这一轮一结束就依次处理；
`Enter` 排队，`⌘/Ctrl+Enter`（或排队条上的「插队」）会中断当前这一轮、把这条提到最前。
点「停止」是**立刻**生效的：正在跑的 shell 命令会被连同子进程一起杀掉，不会等它
跑满超时。会话任务意外退出（窗口重开、上一轮被强制中断）时，发下一条消息会自动
按磁盘上的历史重建会话，界面不会停在一条「发不进任何东西」的对话上。

## 长任务目标与侧边聊天

两个斜杠命令，对应两种以前做不了的用法。

**`/goal <目标>` —— 挂住一个目标，让模型接着干。** 说完「把这个仓库的告警清零」就撒手，
模型停下而目标未完成时，本应用会自己追加一轮「继续」推着它走，界面上每多推一轮就多一条
「自动继续」的分隔条。目标条上有暂停 / 继续 / 编辑 / 完成 / 清除。模型想收工时调用
`goal_update` 说明是完成了、被卡住了、还是需要你拍板 —— 「需要拍板」会把它问的问题显示在
目标条上，而不是让它自己把「要不要删这个文件」拍掉。

**`/btw <随口一问>` —— 侧边聊天，不动主对话。** 主对话正在跑长任务时，想插一句
「顺便问下，`SessionHandle` 是干嘛的」：右边滑出一个抽屉，它**继承主对话的历史作为参考**
（折叠在顶部，默认不展开），独立并发跑，主对话的流式输出照常继续。关掉抽屉即丢 ——
它不落盘、不进侧栏、不进报文面板，也不会把这句话留在主对话的上下文里。

两条都不需要额外配置。`/goal` 的状态存在 `~/.carter-app/goals/<会话 id>.json`，
`/btw` 什么都不存。

## 上下文占用与压缩

输入框右下角有个小环，写的是**当前上下文占模型窗口的百分比**。数字来自后端
`context` 事件：历史消息 + 系统提示 + 工具声明的估算 token 数，除以模型窗口。

- **自动压缩**：占用越过阈值（默认 75%，设置 → 模型里可调、可关，范围 30%–95%）时，
  下一次模型调用之前先把中间的历史换成一段摘要，首条用户消息和最近几条消息保留原文。
  环到阈值的 80% 时变橙、过线变红。
- **手动压缩**：`/compact`，或者直接点那个环。压缩进行中环换成转圈，这期间发出去的
  消息排在压缩之后。
- 摘要用的是**副模型**（`agent.fast_model`），没配就回落主模型。

阈值与开关存在 `~/.carter/config.toml` 的 `agent.compact_enabled` /
`agent.compact_threshold_ratio`，和命令行共用。

## 子 agent

`task` 工具让主对话一次派生多个子 agent **并发**跑：

```json
{ "tasks": [{ "description": "查依赖", "prompt": "……完整指令……" }, …] }
```

每个子任务有自己的上下文，看不到主对话（所以 prompt 必须自包含）。工具名用
`tools: ["read_file", …]` 收窄白名单。实现在 carter 里（`agent/subagent.rs`），
这里只做呈现。

**前台与后台。** 默认前台：这一轮等它们全部结束，结论直接作为工具结果回灌。写
`run_in_background: true` 则立刻返回一个 `task_id`，这一轮可以收工去做别的；它们
全部结束时，系统以一条 `【子 agent】` 开头的消息把每个子 agent 的结论送回来、再起
一轮 —— 与后台命令（`bash` 的 `run_in_background`）同一套做法。在跑的组显示在输入框
上方的后台任务条里，可以「终止」（模型会收到「被用户终止」的通知）。

**层次。** 子 agent 自己敲的命令**不**与主对话的卡片平铺在一起：carter 给每次调用标上
`agent_id`，界面按它把那些卡片收进 `task` 卡片里对应的那一行底下 —— task 卡 → 子 agent
的行（状态、当前工具、步数、最近输出）→ 它的每一次工具调用，三层都能折，默认全收起。
后台任务条里展开一组看到的是同一套行。

按「停止」会连同前台的子 agent 一起取消；后台的组不归这一轮管，要停去任务条上按。
子 agent **不能再派生**子 agent（它们的工具池是去掉 `task` 之后的快照），否则一层套一层
没有尽头。

## 定时任务

三种节奏：一次、每 N 分钟、每天某个时刻。建的方式有两种，结果相同：

- **对话里说**：「每天早上九点把 CI 状态汇总一下」，模型调 `schedule` 工具建好；
- **设置 → 定时任务**：列表、开关、立即运行、编辑、删除。

**到点会新开一条对话**，把任务里写的那句话原样作为用户消息发出去，然后正常跑一轮。
不往你正在聊的那条里插：那会和你的话交错，还可能撞上一个正等着你回答的 `ask_user_question`
而一直卡住。因为触发时没人在场，发出去的 prompt 末尾会附一句「需要拍板的事写进回答里，
别调 ask_user_question」。

几条一致性上的做法：

- **先写盘再触发**：`next_at` 提前推进并落盘，崩了最多丢一次，不会反复重跑同一个时刻；
- **漏跑只补 24 小时内的**：关一周再开机，不该一口气补跑七次；
- **间隔按原相位往前数**，不从当前时间重新起算，否则每次的几秒延迟会累积成可见漂移；
- **一次性任务跑完不改它记录的时间**，界面上开关是禁用的，要再用只能改时间 ——
  否则一打开就会立刻再跑一遍。

表存在 `~/.carter-app/schedules.json`，调度器跟着应用起，**最小化窗口不影响**。
`schedule` 工具不出现在子 agent 的工具池里：并行的几个各建一份会造出重复任务。

## 工具

内置工具**不是** carter 那套原样搬过来的 —— 下面这些是本应用自己的实现或包装：

- **`bash`** 跨平台。carter 那个硬编码 `sh -c`；从资源管理器或 IDE 启动时 PATH 常被
  精简（Git for Windows 只把 `Git\cmd` 写进 PATH，那里有 `git.exe` 却没有 `sh.exe`），
  于是模型每次调用都拿到 `failed to spawn command` 而且看不出原因。现在会按
  PATH → 常见安装位置探测 POSIX shell，找不到才退回 `cmd /C`，并且**把探测结果写进
  工具描述** —— 模型看不到我们的进程环境，只能从描述里知道该写 `ls` 还是 `dir`。
  另外 `bash` 显式跑在会话的 cwd 里（桌面进程的 cwd 取决于从哪启动，与会话的 cwd
  不是一回事），Windows 上还会按 OEM 代码页解 `cmd` 的中文输出。
  用户点「停止」时命令会被立刻杀掉（独立进程组，整棵树一起收）；起服务、跑长构建
  这类命令写 `run_in_background: true`，立刻拿回一个 `shell_id`，之后用
  `bash_output` 读增量输出、`kill_shell` 结束它 —— 不把整轮对话卡在一条命令上。
  **正在跑的那张 bash 卡片上还有两颗按钮**：「中断命令」只结束这一条（模型会拿到
  「已中断」的结果接着往下走，不等同于整轮停止）；「转后台」让命令继续跑，工具立刻
  返回 `shell_id`，已经产出的输出也写进日志。
- **`ask_user_question`** 一次问一组问题，支持多选、选项可带说明。carter 那个一次
  只能问一个：三个问题就是三轮完整的模型往返，而且用户看不到全貌就没法做取舍。
- **`task`** 一次派生多个子 agent 并发跑，前台等结论、后台立刻返回；卡片上每个子 agent
  一行，展开能看到它自己的每一次工具调用。细节见上面「子 agent」一节。
- **`schedule`** 用对话建定时任务（`create` / `list` / `update` / `delete` 四个动作）。
  时间是本机时间的字符串，模型不必自己做日期运算。与 `goal_update` 一样挂在子 agent
  快照之后 —— 子 agent 看不到它。
- **`carter_settings`** 在对话里读写**本应用自己的**设置（`~/.carter-app/settings.json`
  与 `~/.carter/config.toml`）：`show` / `set` / `reset` / `config_set` / `reload`。
  `set` 只合并给出的键、校验类型与枚举值后原子写盘；`config_set` 按点分路径只改一个键，
  注释与 `${ENV}` 字面量原样保留。`show` 里的密钥打码。配套的内置技能 `carter-settings`
  （启动时装进 `~/.carter/skills/`，用户改过不覆盖）讲每一项的含义、界面位置与生效时机，
  于是「把主题改浅色」或者贴一张设置页截图问「这里为什么灰着」都能在对话里解决。
  只挂在主对话、侧边聊天与助理对话里；工单、值守、选题这类后台会话拿不到它。

- **文件工具**（`read_file` / `write_file` / `edit_file` / `glob` / `grep`）包一层
  `CwdScoped`：把相对路径按**会话的**工作目录解析。carter 那五个工具直接
  `Path::new(&path)`，相对路径落到**进程的** cwd 上 —— 命令行下这是对的，桌面应用下
  必然错（进程 cwd 取决于从哪启动），而且它不报错：系统提示里写着「工作目录：…」，
  文件却读写到了别处。`~` 也一并展开（`std::fs` 不认 `~`）。
  `save_memory` 的**项目级**作用域同理但没法靠改参数救（目标路径是它内部按 `scope`
  算的，而 `scope` 的默认值就是 `project`），所以直接**明确拒绝**并提示改用
  `scope = "global"` 或 `write_file` —— 写错地方的记忆比没有记忆更坏。

其余工具（`grep` / `todo_write` / …）沿用 carter 的实现，但外面套了一层
**记录包装**：carter 的 UI 事件只带截断的参数与「结果第一行 120 字符」，数据不够就只能
给所有工具画同一种卡片。包装层把完整的参数、结果与耗时送给界面，于是每种工具能按
自己的习惯呈现 —— bash 显示命令与输出、`todo_write` 显示清单、`edit_file` 显示改动前后、
`grep` 显示命中数。底栏的待办进度在全部完成后 6 秒自动收起。

## 对话里的图与网页

助手写出来的东西可以被**直接看见**，不必再让你自己去打开某个文件：

- **图片** —— `![](chart.png)` 这类相对路径按会话工作目录解析，远端地址与 data URL
  照常显示，点一下放大。`read_file` 读到的图片（`[img:…]` 引用）在工具卡片里就是
  缩略图，写进正文也会渲染成图。SVG 与 PNG/JPG 一样处理。
- **HTML** —— 用 ` ```html ` / ` ```svg ` 包起来的代码块变成一张卡片：预览 / 源码两个
  页签、可全屏。写出来的 `.html` 文件（`write_file` 卡片里）默认展开预览；正文里指向
  本地网页的链接点了就地渲染。文件预览弹窗里点开 `.html` 也是先给渲染后的样子。
- **链接** —— 外链走系统浏览器（不会把整个界面导去那张网页），本地路径交给系统默认
  程序，`.html` / `.svg` 在应用内打开。

两条实现上的取舍：

**内容是沙箱里的。** HTML 预览用 `srcdoc` + `sandbox="allow-scripts allow-forms
allow-popups allow-modals"`，**不含 `allow-same-origin`**：图表库能跑、能联网取 CDN，
但拿到的是一个不透明源 —— 读不到主界面的 DOM / localStorage，也调不到 Tauri 的命令
（IPC 只在主框架注入）。代价是页面里用到的 localStorage 会抛错；一段模型输出不该有
和主界面同等的权限。

**本地文件一律经后端读成 data URL。** 界面跑在 `tauri://localhost` 上，`![](chart.png)`
交给 webview 永远是 404，所以走 `preview_file`（与文件预览同一个入口，已挪到
`spawn_blocking`）。解析结果按「cwd + 路径」缓存十几秒，同一个文件被重写成新图时
能换过来。流式生成期间不渲染 HTML 预览 —— `srcDoc` 每个增量都会把 iframe 整页重载，
图表会闪；等这一段写完再挂。

系统提示里加了一段**能力说明**（`session.rs::GUI_INSTRUCTIONS`），否则模型只会把
HTML 写进文件然后说「已生成，你去打开看看」—— 终端里「用户只看得到文本」的假设
在这里不成立。

## 界面里能配什么

| 页 | 能做什么 |
|---|---|
| 渠道 | 增删改 `[providers.*]`：协议、Base URL、API Key、服务端工具、模型列表 |
| 模型 | 全部 `渠道/模型` 一览（上下文窗口、能力、定价来自 models.dev）、增删改、设主模型与**副模型** |
| 工具 | 内置工具的启用/禁用（**只对本应用生效**，见下） |
| 定时任务 | 定时任务的列表、启停、立即运行、增删改（与对话里 `schedule` 工具同一份数据） |
| 技能 | 查看 / 新建 / 编辑 / 启停 / 删除项目级 `<cwd>/.carter/skills/*/SKILL.md` 与用户级 `~/.carter/skills/*/SKILL.md`；可另加扫描路径（Claude Code / Codex 预设或自定义），取并集 |
| MCP | 增删改 `[mcp.servers.*]`（stdio / http） |
| 会话 | **跨所有目录**的会话，按项目分组；全文搜索、重命名、fork、导出、删除 |
| 外观 | 浅色 / 深色 / 跟随系统、侧栏宽度 |
| 关于 | 路径速查与「哪些事还只能在文件里做」 |

改完即时热重载：正在跑的会话从**下一条消息**起用新配置。唯一的例外是 MCP ——
server 是会话建立时连的，改完要新开一个会话。

## 几个不显然的设计

**一个会话一个 tokio 任务。** `Thread` 是可变的、且一轮会连着跑很多次模型调用。
放进共享循环就得给每个会话加锁，而锁还要跨 `await` 持有 —— 一个会话卡在上游网络上，
别的会话全被堵住。一任务一会话天然隔离，并发量就是会话数。

**生成中只接受「取消」、「作答」与「`/goal` 动作」三条命令**，其余排队等这一轮结束。
否则一个还在等上游网络的轮次会把取消按钮也堵住；而 `/goal pause` 尤其不能等 ——
用户按暂停正是因为不想再等自动继续跑下去了。

**事件按会话分包。** 多个会话可以同时跑，事件里带 `session_id`，前端按会话分桶渲染，
不会把两个对话的增量混进同一个气泡。

**text 与 thinking 是**有序的兄弟条目**，不合并成一个字段。** 模型会交错输出，
合并就还原不出顺序 —— 而回灌历史时顺序是硬要求（Anthropic 要求 thinking 块排在最前，
且签名原样回传）。

**报文捕获存 JSONL 而不是 SQLite。** 数据天然按会话分片，查询只有「按会话取全部」
和「按 id 取一条」两种，扫描一个文件与走一次索引没有可感差异；换来的是零额外依赖，
且文件能直接拿编辑器打开 —— 排障时最想做的事就是这个。

**抓包只增不减，所以清理是显式的。** 每次请求都存一份带完整上下文的原始报文，
长会话一条就能到上 GB，也不随会话压缩变小。删会话会带走它自己的那份；
设置页「报文」能看到总占用并一键清空（进行中的请求不受影响，收尾后照常落盘）。

**图片不随历史存 base64。** 一张图几百 KB，直接进会话 JSONL 会把文件撑爆。
历史里存的是 `[img:<hash>.<ext>]` 引用 token，真发出去时才去媒体库取字节。

**改配置走 '定点编辑 TOML'，不是「读进来再全量写回」。** `carter::config::Config` 是
Deserialize-only，而且 `Config::load()` 会先对整份文本做 `${ENV_VAR}` 插值 —— 全量重
序列化会把用户写的 `api_key = "${ANTHROPIC_API_KEY}"` 换成**明文密钥**写进磁盘。
所以界面用 `toml_edit` 在原始文本上只动被改过的那几个键：注释、格式、未知字段与
`${VAR}` 字面量全部原样留下。写盘后再 `Config::load()` 验一次，读不回来就还原上一版。

**工具开关只对本应用生效，而且界面上写明了这一点。** carter 0.1.4 的 `ToolRegistry` 是
「全部常开」、`Config` 里也没有开关字段，所以本应用在 carter 装配完之后自己筛一遍
（`crates/carter-app-core/src/tools.rs`），名单存在 `~/.carter-app/settings.json`。
carter 命令行读不到它 —— 把这条藏在心里、「关了但只在 GUI 里关」是比不做更坏的结果。
子 agent 的工具池用的是**同一份筛过的快照**，所以关掉的工具对子 agent 也失效。

**单个技能的启停是把目录搬走。** carter 的 `parse_skill_md` 不认 frontmatter 里的
`enabled` 字段（会被当未知键静默忽略），所以启停落在文件系统上：目录在
`skills/` 与 `skills.disabled/` 之间搬（项目级、用户级各一套），可逆且不丢内容。

**技能分三级，取并集。** 项目级 `<会话 cwd>/.carter/skills`（从 cwd 往上找最近的
`.carter/skills`，一个都没有就用 cwd 自己）、用户级 `~/.carter/skills`、以及技能页里
加的额外**扫描父目录**（Claude Code 的 `~/.claude/skills`、Codex 的 `~/.codex/skills`
做成一键预设，也可以手填任意路径）。优先级就是上面这个顺序：项目 → 用户 → 外部，
按名字去重、先出现者胜。项目级与用户级都可写；项目级只在这个项目的会话里生效，
carter 命令行也看不到它。列表**不去重** —— 被同名技能挡住的那一行也列出来并标明是谁挡的，
否则「我 Codex 里那个技能为什么不生效」没法回答。外部路径是别人的目录，所以那边的技能
**只读**：开关走「按名字忽略」，编辑与删除按钮不出现。

两个坑写在这里免得再踩：Codex 的技能在 `~/.codex/skills/.system/` 的**下一层**，所以它的
预设一次给两条路径（页面上会显示「子目录 1 / 技能 0」，一眼看出是层级问题）；Codex 的
frontmatter 写成 `name: "imagegen"`，而 carter 的解析器不去引号 —— 直接照抄会得到一个带
引号的名字，而 `skill` 工具是按**目录名**找文件的，那些技能会「列得出来、永远加载不到」。
所以本应用这一层统一以目录名为身份、并褪掉成对的引号。

**自动继续必须有闸。** 目标模式下「模型停下 → 再推一轮」是个闭环，而闭环的反面是
死循环。所以除了模型自己报的结局，还有四条：用户点过停止（**用户的中断永远优先**，
把「停止」变成假的比不做自动继续更坏）、这一轮出错（对着正在失败的上游重试等于把一次
故障放大 20 倍）、连续两轮一个工具都没调（只是在说话，不是在干活）、以及连续 20 轮的
硬上限。判定整块是个纯函数（`goal.rs::decide_after_turn`），每条规则各有一测。

**侧边聊天的历史要截到「干净边界」。** 中途被取消的一轮，历史尾部可能挂着一个没有结果的
`tool_use`，或者停在一条 `tool_result` 消息上。原样种进侧边会话，前者会被上游以
「tool_use 无对应 tool_result」直接 400，后者会让紧接着的用户消息变成连续两条 user
（llm_adapt 的 anthropic codec 是逐条映射、不合并的）。所以只种到**最后一个不含工具调用
的 assistant 消息**为止（`side.rs::truncate_to_clean`）—— 报错的还是侧边那条对话，
用户完全看不出跟主对话有什么关系。

**关会话要显式通知，光从注册表里拿掉不算。** `SessionHandle` 持有命令通道的发送端，
而会话任务又攥着一个 `Arc<SessionHandle>` —— 于是 `cmd_rx.recv()` 永远不会返回 `None`，
任务（连同 MCP 子进程）永远不退出。现在 `close_session` 会 `close.set()` + `cancel.set()`，
并级联关掉挂在它上面的侧边会话。`/btw` 的「关掉即丢」正是靠这条成立。

**报文面板显示的是「模型实际收到/说出的话」，不是对字节的另一套解读。** 解码走
`llm_adapt` 的 codec（`inspect.rs`：`decode_request` / `decode_response` /
`new_stream_decoder` + `BlockAssembler`），与真实链路**同一套代码**。所以协议层要是
把哪个字段丢了（`reasoning_content` 之类），这一页也会一起没有 —— 那正是应该被发现的事；
反过来，前端另写一份「猜」的解码，显示的就不是模型看到的东西，面板也就没有意义了。
协议存在每条抓包记录里（会话建起来时从渠道配置取），老记录按 URL 兜底猜并**标明是猜的**。

**进行中的请求从「发出」那一刻就可见，列表与详情都标着上游渠道。** 请求还没收到响应时，
URL、渠道、模型与请求体就已经确定了 —— 抓包钩子在 `before_request` 就建档（`capture.rs`
的 pending 表），列表每秒取一次，所以这里看到的是「此刻正在发生什么」，而不是等首字甚至
等收完。渠道（`[providers.X]` 的 X）必须单独记：同一个模型可以配在多个渠道上，中转常把
域名配得和官方一样，事后光看 URL 分不出来。列表轮询走的是增量维护的摘要缓存，不会每秒
把整份（可能几 MB 的）报文重新解析一遍。

**「查看报文」跟着回答走，而回答要能跨重启对回它的请求。** 每条助手消息带一个用户轮序号
（实时来自 `turn_started`，历史由 `view.rs` 按同一口径算出来），点它就筛到那一轮。
续接会话时这个序号必须**接在历史后面**（`session.rs` 回填 `thread.user_turns`）——
carter 的 `Thread::from_parts` 从 0 重数，照抄会让重启后的第一轮与历史里的第一轮撞号，
一个筛选条件就套住了两条不相干的请求。

**新会话立刻出现在侧栏，标题随后自己长出来。** carter 的会话文件是**惰性创建**的
（`Recorder` 等到第一条消息才建文件），所以刚点「新对话」时磁盘上什么都没有、
列表里也就没有它 —— 界面上表现为「左边什么都没多」。前端于是补一行临时的当前会话
（`store.ts::withCurrent`），第一条消息落盘后由真正的记录换掉。

标题在第一轮**并行**生成（另一条 tokio 任务，不挡这一轮 —— 挡了就是让用户盯着一个
只影响侧栏一行的模型调用）。提示词与后处理用 carter 的 `generate_title`，外面套一层
把 `reasoning_effort: "none"` 塞进请求体的 provider（`title.rs`）：它的 `max_tokens`
是 32，而**推理模型会把这 32 个 token 全花在思考上**，正文一个字都不剩（DeepSeek 实测
`finish=Length`、`content=""`）。关掉思考，32 个 token 对标题绰绰有余，还省一次推理的钱。
这个字段只对**实测认它**的渠道发（目前是 DeepSeek）—— 不认的厂商多一个字段就 400，
那等于把本来能用的标题弄坏。写回时**只写还没有名字的会话**（`auto_title_allowed`）：
用户在这几百毫秒里自己改过名，机器起的名字就不该盖回去。

**副模型是「压缩上下文 / 起标题 / 总结」专用的那个**（配置里的 `agent.fast_model`）。
那些活儿要的是便宜和快，不必用最强的模型。没配就回落主模型。它在会话里解析一次后
缓存住，用户在设置页改了，下一轮自动重解析。

## 现状

- M0–M5 已完成（llm_adapt 三协议双向、carter 接入、客户端闭环、原生远程工具、报文检视）。
- 管理页从只读升级为**可配置**（渠道 / 模型 / 工具 / 技能 / MCP / 会话），改完热重载。
- **上下文占用可见、可压缩**（自动阈值 + `/compact`）、**`agent` 工具并行派生子 agent**、
  **定时任务**（对话里建，到点自动开新对话）。
- **`openai_chat` 已对真实 API 跑过**（DeepSeek）。联调期间修掉了 llm_adapt 0.1.0 里
  三个只在真实报文上才暴露的问题：工具名被拼成 `bashbash`（同一份字节既进 `BlockStart`
  又作 `name_delta` 往下发）、`reasoning_content` 在解析阶段就被丢掉、以及 `[DONE]` /
  `message_stop` 合成的 `stop` 盖掉真实收尾原因。要 `llm_adapt_core >= 0.1.1`。
- **anthropic / openai_responses 仍未对真实 API 联调过** —— 手上没有对应的 key。
  协议正确性目前由单元测试与「与重构前逐字节比对」保证。

### 还没做的

- **hooks / `[env]` / `system.md`** 只能在配置文件里改。
- **工具审批与沙箱** —— 方案 D10 首版不做，但 `turn.rs` 的拦截点留着。
- **API Key 进系统凭据库** —— 目前和 CLI 一样存在 `config.toml` 里，
  或者写成 `${环境变量}` 由环境提供。
- **单个 MCP 工具的开关** —— MCP 工具名要连上 server 才知道，所以只能在 server 一级启停。
- **自绘标题栏** —— 保留系统标题栏（拖动 / 缩放 / 贴边全交给系统）。
