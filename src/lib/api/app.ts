import { invoke } from "@tauri-apps/api/core";

// ---------------------------------------------------------------------------
// 应用信息与设置
// ---------------------------------------------------------------------------

export type ThemePref = "system" | "light" | "dark";

/**
 * 对话主区的呈现密度。
 *
 * `detailed` = 现在的样子：思考、每一次工具调用都各占一张卡片；
 * `compact` = 只留正文，中间过程折成一行可展开的摘要。
 *
 * **只影响界面**，不改变发给模型的东西 —— 两种模式下工具照常执行、结果照常回灌。
 */
export type ConversationMode = "detailed" | "compact";

/** `~/.carter-app/settings.json`。**carter CLI 不读它。** */
export type QuickAction = { title: string; prompt: string };

/**
 * 代理模式。
 *
 * - `inherit`：跟随应用默认（只有渠道 / 各外部接口能选）
 * - `system`：跟随系统代理（macOS / Windows 读系统设置，各平台都读环境变量）
 * - `direct`：直连，连系统代理也不看
 * - `custom`：用下面填的地址
 */
export type ProxyMode = "inherit" | "system" | "direct" | "custom";

export type AppSettings = {
  theme: ThemePref;
  /** 界面语言：`zh`（默认）| `en`。只影响本应用文案，不动会话内容。 */
  locale: "zh" | "en";
  /** 不注册给模型的本地工具名。 */
  disabled_tools: string[];
  sidebar_width: number;
  /** 对话主区的呈现密度。随时可切，来回切不碰会话历史。 */
  conversation_mode: ConversationMode;
  /**
   * 连续多轮只调工具时，往下一次请求里补一句「说说进展」的提醒。默认开。
   *
   * 关掉它通常是模型的原因：有的模型不支持同一条响应里既有正文又有工具调用，
   * 收到提醒只能二选一 —— 停下来说完（任务被打断）或者干脆无视。
   */
  progress_nudge: boolean;
  /**
   * 电脑操作：不再逐个询问，直接允许所有程序。
   *
   * 关着时第一次碰某个程序会弹一次确认，答过就记住（按程序，不按窗口）。
   * 打开之后一次放行所有程序，并且不写授权表 —— 关掉即恢复逐个询问。
   */
  cua_auto_approve: boolean;
  /**
   * 额外的技能扫描父目录（规范化后的绝对路径）。技能从当前项目的 `.carter/skills`、
   * `~/.carter/skills` 与这些目录**取并集**，项目优先、然后用户、再往后是这里。
   * 改动请走 `addSkillRoot` / `removeSkillRoot` ——
   * `setAppSettings` 是整体覆盖写入，拿旧值写回会把这些路径抹掉。
   */
  skill_roots: string[];
  /** 按名字忽略的技能。**只作用于外部扫描路径**（项目 / 用户技能靠搬目录启停）。 */
  ignored_skills: string[];
  /**
   * 变更条额外忽略的规则，每条一个 glob，相对会话 cwd。
   *
   * 含 `/` 按相对路径匹配（`dist/**`），不含 `/` 按任意层级的名字匹配（`*.log`）。
   * 内置目录规则与 `.gitignore` 不在这里，它们始终生效。
   */
  changes_ignore: string[];
  /**
   * 变更条只统计 `write_file` / `edit_file` 动过的文件。默认关。
   *
   * 关着时清单以文件系统监听为准（bash、脚本、子进程的写入都算）；打开之后
   * 只认工具调用，子 agent 的调用也算在内。
   */
  changes_tools_only: boolean;
  /** 全局昵称：加入新团队时预填的称呼。空 = 用 git 的 `user.name`。 */
  nickname: string;
  /** 从 GitHub 下载（连接器安装、更新）时允许走加速站。 */
  github_accel: boolean;
  /**
   * 应用默认代理。渠道、语音、朗读与文档识别、判定都可以各自覆盖，
   * 没单独设置时跟随它。默认 `system` —— 系统里配了代理的人装完就能用。
   */
  proxy_mode: Exclude<ProxyMode, "inherit">;
  /** 指定代理的地址（`proxy_mode = "custom"` 时）。省略协议按 `http://` 处理。 */
  proxy_url: string;
  /** 语音转写（OpenAI 兼容那条线）自己的代理。默认跟随应用默认。 */
  stt_proxy_mode: ProxyMode;
  stt_proxy_url: string;
  /** 工具接口（朗读 / 文档识别 / DeepSeek 转写）的代理。 */
  tool_proxy_mode: ProxyMode;
  tool_proxy_url: string;
  /** Jev 工单判定的代理。 */
  decision_proxy_mode: ProxyMode;
  decision_proxy_url: string;
  /** models.dev 的额外源，一行一个完整 URL，排在内置源之后试。 */
  model_sources: string;
  /** 启动后自动检查新版本。关掉只剩「关于」页的手动入口。 */
  auto_check_update: boolean;
  /**
   * 语音转文字的接口地址（OpenAI 兼容的 `/audio/transcriptions`）。空 = 没开。
   * 音频只发给这个地址，本应用不中转、不落盘。
   */
  stt_base_url: string;
  /** 转写模型名，如 `whisper-1`。 */
  stt_model: string;
  /** 转写接口的密钥；本地服务常常不需要，留空即可。 */
  stt_api_key: string;
  /**
   * 语音转文字走哪条线：`openai`（默认，OpenAI 兼容）| `deepseek`（官方 `/v1/tools/asr`）。
   * 选 `deepseek` 时上面三个 `stt_*` 字段不再使用，改读工具接口那一份。
   */
  stt_dialect: "openai" | "deepseek";
  /**
   * DeepSeek 工具接口的地址（`/v1/tools/{asr,tts,ocr}` 共用一个入口）。
   * 朗读、文档识别与 DeepSeek 转写都读它；与「渠道」分开存，理由见后端注释。
   */
  tool_api_base_url: string;
  /** 工具接口的密钥。三个能力共用一把；空 = 这三项都没开。 */
  tool_api_key: string;
  /** 朗读音色：`stella`（女声，默认）| `tide`（男声）。 */
  tts_voice: "stella" | "tide";
  /** 回答下面的「朗读」按钮是否出现（还要配了工具接口才生效）。 */
  tts_enabled: boolean;
  /** 输入框里的「文档」入口是否出现（PDF / Word / PPT / 图片先识别成文字）。 */
  ocr_enabled: boolean;
  /**
   * Jev 决策模型的接口地址（`POST …/v1/decisions`）。空 = 没配。
   * 只有工单判定选择「Jev 决策模型」时才会用到。
   */
  decision_base_url: string;
  /** Jev 的模型名，默认 `decision-model-preview`。 */
  decision_model: string;
  /** Jev 接口的密钥；本地服务常常不需要，留空即可。 */
  decision_api_key: string;
  /**
   * 命令面板里的自定义快捷动作：选中就把 `prompt` 填进输入框（不直接发送）。
   * 这是不执行脚本的那条扩展路径 —— 用户能读懂、能改。
   */
  quick_actions: QuickAction[];
  /**
   * 场景模型覆盖：场景 id → `渠道/模型`。改动请走 `setSceneModel`（理由同 `skill_roots`）。
   * 只有本应用独有的场景存在这里，普通对话 / 工单的绑定各有去处，见设置 → 场景模型。
   */
  scene_models: Record<string, string>;
};

/** models.dev 缓存是哪一次、从哪个源拉的。镜像 `catalog::CacheMeta`。 */
export type ModelsMeta = {
  source: string;
  fetched_at: number;
  count: number;
  snapshot_date: string;
};

export type AppInfo = {
  name: string;
  version: string;
  default_cwd: string;
  default_model: string;
  /** 默认模型还不能拿来对话时缺什么（没配模型、没填密钥之类）；能用时是 `null`。 */
  setup_hint: string | null;
  /** 配置文件位置 —— 有些事只能去文件里做，界面要把路径写出来。 */
  config_path: string;
  /** 与 carter 命令行共享的数据根目录（由后端给出，分隔符跟随平台）。 */
  carter_home: string;
  /** 应用私有目录（报文抓包、界面设置）。 */
  app_home: string;
  config_exists: boolean;
  models_cache_exists: boolean;
  settings: AppSettings;
  /** models.dev 缓存的来源记录；从没刷新过是 `null`。 */
  models_meta: ModelsMeta | null;
  /** 编进安装包的目录快照是哪天的（`YYYY-MM-DD`）。 */
  models_snapshot_date: string;
};

export function appInfo(): Promise<AppInfo> {
  return invoke<AppInfo>("app_info");
}

export function setAppSettings(settings: AppSettings): Promise<void> {
  return invoke<void>("set_app_settings", { settings });
}

/**
 * 系统当前检测到的代理地址（`http://127.0.0.1:7897`）。没设置时是 `null`。
 *
 * 「跟随系统代理」实际会连到哪里，在界面上要说清楚 —— 否则用户看到「跟随系统」
 * 却不知道为什么还是不通，只能去翻系统设置。
 */
export function systemProxy(): Promise<string | null> {
  return invoke<string | null>("system_proxy");
}

/**
 * 用户自定义样式表（`~/.carter-app/custom.css`）。没有文件时是 `null`。
 *
 * 界面的最小扩展点：只覆盖样式、不执行脚本，改坏了删掉文件即可。
 */
export function customCss(): Promise<string | null> {
  return invoke<string | null>("custom_css");
}

/**
 * 开发用：打开 WebView 的开发者工具。
 *
 * 应用接管右键菜单之后，默认菜单里那个「检查元素」也没了 —— 这个命令把同一个入口
 * 留给 dev 构建（见 components/ui/ContextMenu.tsx），正式包里不会挂出来。
 */
export function openDevtools(): Promise<void> {
  return invoke<void>("open_devtools");
}
