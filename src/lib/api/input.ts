import { invoke } from "@tauri-apps/api/core";

// ---------------------------------------------------------------------------
// 输入框：斜杠命令、@ 文件、图片
// ---------------------------------------------------------------------------

/**
 * 一条能出现在 `/` 菜单里的命令。
 *
 * `builtin` 由本应用执行；`custom` 是 `~/.carter/commands/*.md` 里的命令，
 * 按回车后**不立即发送**，而是把它的展开交给后端（见下）——
 * 展开后的正文（含注入的文件内容）不该出现在输入框里。
 */
export type CommandRow = {
  name: string;
  description: string;
  argument_hint: string | null;
  kind: "builtin" | "custom";
};

export function listCommands(cwd?: string | null): Promise<CommandRow[]> {
  return invoke<CommandRow[]>("list_commands", { cwd: cwd ?? null });
}

/** `@` 菜单的文件列表：相对工作目录的路径。 */
export function listFiles(cwd: string | null, query: string, limit = 50): Promise<string[]> {
  return invoke<string[]>("list_files", { cwd, query, limit });
}

/**
 * 把粘贴进来的图片存进 carter 的图片库，返回可插进消息文本的 `[img:hash.ext]` 引用。
 *
 * `data` 是裸 base64 或 data URL 都行。服务端按 sha256 内容寻址去重，
 * 并在入库前把长边压到 1568px。
 */
export function saveImage(data: string, ext?: string | null): Promise<string> {
  return invoke<string>("save_image", { data, ext: ext ?? null });
}

/** 把一条图片引用（`[img:hash.ext]` 或裸 `hash.ext`）读成 data URL；读不到返回 null。 */
export function readImage(token: string): Promise<string | null> {
  return invoke<string | null>("read_image", { token });
}

/**
 * 语音转文字：把一段录音（裸 base64 或 data URL）发给设置里配置的接口。
 *
 * 音频只发到那个地址，本应用不中转、不落盘。没配接口时会 reject，错误文案
 * 已经写成一句能照着做的话，直接展示即可。
 */
export function transcribeAudio(audio: string, mime?: string | null): Promise<string> {
  return invoke<string>("transcribe_audio", { audio, mime: mime ?? null });
}

/**
 * 一次转写配置的测试结果。
 *
 * `ok` = HTTP 2xx 且响应像转写结果。`text` 为空很正常：样本是一段提示音，
 * 大多数服务会回空字符串 —— 那也说明地址、密钥、模型名都对了。
 * 失败时 `error` 是一句能照着改的话，`endpoint` 是**实际打到的地址**。
 */
export type SttTestOutcome = {
  endpoint: string;
  model: string;
  /** 走的是哪条线。DeepSeek 没有模型名，界面显示它代替 `model`。 */
  dialect: string;
  latency_ms: number;
  ok: boolean;
  /** 样本里说的那句话，界面拿它对照 `text`。 */
  sample_text: string;
  text: string;
  error: string | null;
};

/**
 * 测一段还没保存的转写配置：后端用内置真人语音走一遍完整请求。
 *
 * 不依赖麦克风权限 —— 先把地址测通，再去开麦克风。`dialect` 为 `deepseek` 时
 * 三个 OpenAI 兼容参数可以留空，后端改读 `toolBaseUrl` / `toolApiKey`。
 */
export function testStt(
  baseUrl: string,
  model: string,
  apiKey: string,
  dialect: "openai" | "deepseek" = "openai",
  toolBaseUrl = "",
  toolApiKey = "",
  /** 输入框里还没保存的代理：测试用它，而不是已保存的那份。 */
  draft?: { mode?: string; url?: string },
): Promise<SttTestOutcome> {
  return invoke<SttTestOutcome>("test_stt", {
    baseUrl,
    model,
    apiKey,
    dialect,
    toolBaseUrl,
    toolApiKey,
    draft,
  });
}

// ---------------------------------------------------------------------------
// 朗读（DeepSeek `/v1/tools/tts`）
// ---------------------------------------------------------------------------

/**
 * 朗读事件通道。与 `src-tauri/src/commands/voice.rs` 的 `SPEAK_EVENT` 必须一致。
 * 改名会**静默**让声音消失：订阅还在，只是永远收不到东西。
 */
export const SPEAK_EVENT = "carter://tts";

/** 一条朗读事件。音频是裸 PCM 的 base64（24 kHz / 16 位 / 单声道）。 */
export type SpeakEvent =
  | { kind: "start"; id: string; sample_rate: number }
  | { kind: "chunk"; id: string; pcm: string }
  | { kind: "done"; id: string; bytes: number; secs: number; chars: number }
  | { kind: "error"; id: string; message: string };

/**
 * 读一段文字。合成是流式的：声音在 `SPEAK_EVENT` 上边到边播，这个 promise
 * 只在一整段结束时 resolve（失败时 reject，错误文案已经写成一句人话）。
 */
export function speakText(text: string, id: string): Promise<void> {
  return invoke<void>("speak_text", { text, id });
}

/** 停止正在进行的朗读。没有在跑时什么也不做。 */
export function stopSpeaking(): Promise<void> {
  return invoke<void>("stop_tts");
}

// ---------------------------------------------------------------------------
// 流式朗读会话（WebSocket）
//
// 与 `speakText` 的区别：文字可以**边生成边送**。电话式的对话里回答是一段段
// 到达的，等整段齐了再开口就晚了。音频仍然走 `SPEAK_EVENT` 的 chunk。
// ---------------------------------------------------------------------------

/** 开一段流式朗读会话。连不上会以 `error` 事件回来，不会卡住调用方。 */
export function ttsOpen(id: string): Promise<void> {
  return invoke<void>("tts_open", { id });
}

/** 送一句文字进去。返回 false 表示会话已经结束。 */
export function ttsSay(id: string, text: string): Promise<boolean> {
  return invoke<boolean>("tts_say", { id, text });
}

/** 文字送完了；之后仍会继续收音频。 */
export function ttsFinish(id: string): Promise<void> {
  return invoke<void>("tts_finish", { id });
}

/** 不要了：关掉连接。 */
export function ttsCancel(id: string): Promise<void> {
  return invoke<void>("tts_cancel", { id });
}

/** 一次朗读配置的测试结果。成功时 `data_url` 是可直接播放的 WAV。 */
export type TtsTestOutcome = {
  endpoint: string;
  latency_ms: number;
  ok: boolean;
  bytes: number;
  secs: number;
  chars: number;
  data_url: string | null;
  error: string | null;
};

/** 测一份还没保存的朗读配置：合成一句话并把音频带回来试听。 */
export function testTts(
  baseUrl: string,
  apiKey: string,
  voice: string,
  /** 输入框里还没保存的代理；不传就用已保存的设置。 */
  draftProxy?: { mode?: string; url?: string },
): Promise<TtsTestOutcome> {
  return invoke<TtsTestOutcome>("test_tts", { baseUrl, apiKey, voice, draftProxy });
}

// ---------------------------------------------------------------------------
// 文档识别（DeepSeek `/v1/tools/ocr`）
// ---------------------------------------------------------------------------

/** 识别结果里的一页。 */
export type OcrPage = {
  index: number;
  text: string;
  /** `stop` 或 `length`；后者表示这一页内容不完整。 */
  finish_reason: string;
};

/** 一个文件的识别结果。`text` 已经按页拼好，可直接进消息。 */
export type OcrResult = {
  id: string;
  page_count: number;
  pages: OcrPage[];
  /** 拼好的正文（每页一个「【第 N 页】」小标题）。 */
  text: string;
  /** 超过上限被省略的字符数；0 = 完整。 */
  truncated: number;
};

/**
 * 识别一个文件。字节由后端从 `path` 直接读，不经过这里 —— 100 MB 的 base64
 * 足以把界面卡住。路径来自系统的文件选择框（`@tauri-apps/plugin-dialog`）。
 */
export function ocrDocument(path: string): Promise<OcrResult> {
  return invoke<OcrResult>("ocr_document", { path });
}

/**
 * 区域截图：调系统自带的截图工具，返回 `data:image/png;base64,…`。
 *
 * 用户取消选区时会 reject（文案是「截图已取消」），调用方当成一次普通取消即可。
 */
export function captureRegion(): Promise<string> {
  return invoke<string>("capture_region");
}

/**
 * 文件预览：点击变更条里的一行时打开。
 *
 * `path` 可以是相对会话 cwd 的路径，也可以是绝对路径（工具可能写到 cwd 之外）。
 * 后端把「文件不在了 / 是二进制 / 是图片 / 读失败」都收成枚举变体，所以这里
 * 不会 reject —— 调用方按 `kind` 分别渲染即可。
 */
export function previewFile(cwd: string | null, path: string): Promise<FilePreview> {
  return invoke<FilePreview>("preview_file", { cwd, path });
}

/** 一个文件的预览结果。`kind` 决定弹窗里画什么。 */
/**
 * 某个文件从第 `since` 轮起累计的 diff（点开预览时按需算）。
 *
 * 只有 cwd 在 git 仓库里、且那几轮记下了轮首基线时才会有 `diff`；其余情况是
 * `unavailable` + 一句原因。
 */
export type FileDiff =
  | { kind: "diff"; path: string; text: string; truncated: boolean }
  | { kind: "empty"; path: string }
  | { kind: "unavailable"; path: string; reason: string };

export function fileDiff(
  sessionId: string,
  since: number,
  cwd: string,
  path: string,
): Promise<FileDiff> {
  return invoke<FileDiff>("file_diff", { sessionId, since, cwd, path });
}

/**
 * 把一个文件恢复到第 `since` 轮开始之前。
 *
 * `restored` = 按基线内容写回；`removed` = 这轮新建的，已删除。没有基线时
 * 会 reject，错误文案后端已经写成一句人话，直接展示即可。
 */
export type RevertOutcome = "restored" | "removed";

export function revertFile(
  sessionId: string,
  since: number,
  cwd: string,
  path: string,
): Promise<RevertOutcome> {
  return invoke<RevertOutcome>("revert_file", { sessionId, since, cwd, path });
}

/** 变更条的固定忽略名单。设置页展示用，真实来源在 core 里。 */
export type ChangeRules = { dirs: string[]; files: string[] };

export function changeRules(): Promise<ChangeRules> {
  return invoke<ChangeRules>("change_rules");
}

export type FilePreview =
  | {
      kind: "text";
      path: string;
      bytes: number;
      mtime: number | null;
      content: string;
      /** 文件过大，`content` 只是开头一段（后端已截断）。 */
      truncated: boolean;
    }
  | { kind: "image"; path: string; bytes: number; mtime: number | null; data_url: string }
  | { kind: "binary"; path: string; bytes: number; mtime: number | null }
  | { kind: "dir"; path: string }
  | { kind: "missing"; path: string }
  | { kind: "error"; path: string; message: string };
