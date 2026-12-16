// 输入框：斜杠命令、@ 文件/目录、粘贴图片、模型选择、工作目录。
//
// ## 弹出菜单的位置
//
// `/` 与 `@` 菜单都往上弹（`bottom-full`），因为它们出现在光标附近、而输入框
// 永远贴着窗口底部 —— 往下弹会被窗口裁掉。
//
// ## 图片为什么单独放一个列表，而不是塞进文本
//
// `[img:hash.ext]` 是 carter 在消息文本里认的引用形态（会话文件因此保持纯文本）。
// 但把这一串 token 明晃晃地摆在输入框里给人看是没有意义的 —— 用户粘的是图，
// 不是 hash。所以图片存在 `attachments` 里、显示成缩略图，发送时才拼到文本末尾。
// 历史消息里那些 token 由 `MessageImages` 渲染回图片。

import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  Camera,
  File as FileIcon,
  FileText,
  Folder,
  ListOrdered,
  LoaderCircle,
  Phone,
  Search,
  Send,
  Sparkles,
  Square,
  X,
  Zap,
} from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

import {
  type CommandRow,
  captureRegion,
  listCommands,
  listFiles,
  type ModelRow,
  ocrDocument,
  saveImage,
  sendCommand,
  transcribeAudio,
} from "../lib/api";
import { landFlight } from "../lib/flight";
import { fmtTokens, shortenPath } from "../lib/format";
import { useT } from "../lib/i18n";
import { activeLocale } from "../lib/i18nContext";
import { isImeComposing } from "../lib/ime";
import { displayName, modelTitle, useModelCatalog } from "../lib/modelLabel";
import { matchModels } from "../lib/modelSearch";
import { contextSummary, formatContext, parseContexts } from "../lib/promptContext";
import { formatQuote, stripQuoteTags } from "../lib/quote";
import * as ops from "../lib/sessionOps";
import { toastError } from "../lib/toast";
import { bytesToBase64 } from "../lib/voice/audio";
import { type Recorder, startRecording } from "../lib/voice/recorder";
import { type QueuedPrompt, useStore } from "../store";
import { ContextChips } from "./ContextChip";
import { ContextPanel } from "./ContextPanel";
import { CallOverlay } from "./call/CallOverlay";
import { Input } from "./ui/Input";
import { QuoteBlock } from "./ui/Quote";

// ---------------------------------------------------------------------------
// 弹出菜单
// ---------------------------------------------------------------------------

import { builtinOf, focusEnd, runBuiltin } from "./composer/builtins";
import { type DocChip, DocChips } from "./composer/docs";
import { MessageImages, Thumb } from "./composer/images";
import { COMMAND_ICONS, type MenuItem, Popup, type Tone } from "./composer/menu";
import { VoiceButton } from "./composer/VoiceButton";
import { VoiceEcho } from "./composer/VoiceEcho";
import { VoiceStatus } from "./composer/VoiceStatus";

export { MessageImages };

/** 一份已识别的文档。发送时拼进消息，不进 textarea。 */
/** 文件选择框里允许挑的格式。与服务端的支持范围一致（它按内容判断，不看扩展名）。 */
const DOC_EXTENSIONS = [
  "pdf",
  "doc",
  "docx",
  "ppt",
  "pptx",
  "png",
  "jpg",
  "jpeg",
  "webp",
  "gif",
  "bmp",
  "tif",
  "tiff",
];

// ---------------------------------------------------------------------------
// 输入框
// ---------------------------------------------------------------------------

/**
 * 输入框跟内容长高，到 `max-h-48`（192px）为止，再长就在框内滚动。
 *
 * 不撑高的话多行文本只能在一行里上下滚动，几行以上的内容就只看得见其中一行 ——
 * 写长提示词时要来回滚着看自己写了什么。上限是必要的：不限高的话一段几百行的
 * 粘贴会把对话流整个挤出窗口，而那时输入框本身也失去了「一瞥即可读」的意义。
 * 上限写死成 192 而不是交给 `max-h-48`：下面要把算出来的高度写成行内样式，
 * 而行内的 `height` 在 `max-height` 之下才守得住，两者得是同一个数。
 *
 * 先把 height 设成 `auto` 再读 `scrollHeight`：留着上一次的行内高度去读，
 * 读到的就是**那一高度**下换行后的结果，删掉几行也不会变矮。
 */
const COMPOSER_MAX_H = 192;

function growComposer(ta: HTMLTextAreaElement | null) {
  if (!ta) return;
  ta.style.height = "auto";
  const full = ta.scrollHeight;
  ta.style.height = `${Math.min(full, COMPOSER_MAX_H)}px`;
  // 到了上限才需要滚动条；没到上限时留着 auto 会在某些行高下闪一条滚动条。
  ta.style.overflowY = full > COMPOSER_MAX_H ? "auto" : "hidden";
}

/**
 * 光标前若是一个 `@引用`，返回 `@` 的位置与之后的查询词；否则 null。
 *
 * 从光标往回找最近的一个 `@`，中间不能有空白 —— 有空白说明那个 `@` 已经是
 * 上一个词的事了；`@` 本身也要在词首（邮箱里的 `@` 不算）。
 */
function atRefAt(text: string, caret: number): { start: number; query: string } | null {
  const upto = text.slice(0, caret);
  const at = upto.lastIndexOf("@");
  if (at < 0) return null;
  const query = upto.slice(at + 1);
  if (/\s/.test(query)) return null;
  const prev = at > 0 ? upto[at - 1] : " ";
  if (!/\s/.test(prev)) return null;
  return { start: at, query };
}

/** 光标前的 `@` 查询词（菜单用它来筛列表）；不在引用里就返回 null。 */
function fileQueryAt(text: string, caret: number): string | null {
  return atRefAt(text, caret)?.query ?? null;
}

/**
 * 选中菜单项时，要替换掉的「正在输入的词」从哪儿开始。
 *
 * 菜单是边打边筛的，选中时不能把结果**追加**在查询词后面 —— 否则会插成
 * `@src/@src/components/` 或 `/goal/goal`。`@` 引用从 `@` 原位替换（插入的
 * snippet 自带 `@`），斜杠命令从行首替换。
 */
function tokenStartAt(text: string, caret: number): number {
  const ref = atRefAt(text, caret);
  if (ref) return ref.start;
  const upto = text.slice(0, caret);
  if (upto.startsWith("/") && !/\s/.test(upto.slice(1))) return 0;
  return caret;
}

export function Composer() {
  const t = useT();
  const [text, setText] = useState("");
  // 语音输入：只有在设置里配了转写接口时才露出麦克风（见 core 的 `stt.rs`）。
  const sttReady = useStore((s) => {
    const st = s.settings;
    if (!st) return false;
    // 选 DeepSeek 时麦克风认的是工具接口那把 key，不是 OpenAI 兼容那一栏。
    return st.stt_dialect === "deepseek"
      ? Boolean(st.tool_api_key?.trim())
      : Boolean(st.stt_base_url?.trim());
  });
  // 文档识别：配了工具接口、且这一项没被关掉，才出现入口。
  const ocrReady = useStore((s) =>
    Boolean(s.settings?.ocr_enabled && s.settings?.tool_api_key?.trim()),
  );
  // 通话要「能听」也要「能说」：两样都就绪才给入口，否则点进去只会卡在某一步。
  const ttsReady = useStore(
    (s) =>
      Boolean(s.settings?.tts_enabled) &&
      Boolean(s.settings?.tool_api_key?.trim()) &&
      Boolean(s.settings?.tool_api_base_url?.trim()),
  );
  const [callOpen, setCallOpen] = useState(false);
  const [recording, setRecording] = useState(false);
  const [transcribing, setTranscribing] = useState(false);
  // Recorder 不是可渲染的值，放 ref 里；`recording` 只负责按钮的样子。
  const recorderRef = useRef<Recorder | null>(null);
  // 回调里判断「还在不在录」要读当前值，不能读渲染时闭包里的 state。
  const recordingRef = useRef(false);
  // 这一次录音的开始时刻与已转写字数：状态条按它们显示时长/进度。
  const [voiceStartedAt, setVoiceStartedAt] = useState(0);
  const [voiceChars, setVoiceChars] = useState(0);
  // 刚落地的那一句（字幕用）；`seq` 每次递增，换一句就重新入场。
  const [echo, setEcho] = useState<{ seq: number; text: string } | null>(null);
  const echoSeq = useRef(0);
  // 选定的斜杠命令（不带 `/`）。它是一枚整体的标签，不在 `text` 里：
  // 否则退格一下就成了残缺的命令名，还会把菜单重新弹出来。
  const [command, setCommand] = useState<string | null>(null);
  /**
   * 摆在输入框上方的上下文卡片。可以有多枚（见 lib/promptContext）。
   *
   * 状态放在 store 里而不是这里：待办条上的勾选就认这份列表 —— 勾了就是摆进
   * 输入框了，再点一下撤掉。两处各记一份的话，中间必然要夹一个「确认摆放」
   * 的按钮，而那一下是纯粹多出来的。
   */
  const contexts = useStore((s) => s.composerContexts);
  const setContexts = useStore((s) => s.setComposerContexts);
  /**
   * 从对话里圈出来的引文（选中 → 右键「引用这段并追问」）。
   *
   * 与上下文分开放：上下文是机器摆进来的材料，引文是用户自己圈的一句原话，发送时
   * 也排在不同的位置（引文紧跟提问，上下文排在后面）。两者在界面上都收成卡片，
   * 但卡片管的是不同的组件 —— 引文要能原样读回来，上下文要能展开看全文。
   */
  const [quotes, setQuotes] = useState<string[]>([]);
  const [attachments, setAttachments] = useState<string[]>([]);
  const [pasting, setPasting] = useState(false);
  /**
   * 识别过的文档。与图片附件分开存：图片是引用 token（会话文件保持纯文本），
   * 文档是**整段正文**，发送时拼在用户的话前面。
   *
   * 不直接塞进 `text` 的原因很实在：一份几十页的 PDF 识别出来是十万字级的字符串，
   * 放进 textarea 会让输入框卡顿，而用户根本不需要在框里编辑它。
   */
  const [docs, setDocs] = useState<DocChip[]>([]);
  const [ocrBusy, setOcrBusy] = useState(false);

  const [commands, setCommands] = useState<CommandRow[]>([]);
  const [files, setFiles] = useState<string[]>([]);
  const [fileQuery, setFileQuery] = useState<string | null>(null);
  const [active, setActive] = useState(0);
  const commandsRef = useRef<CommandRow[]>([]);
  commandsRef.current = commands;

  const streaming = useStore((s) => s.streaming);
  const sessionId = useStore((s) => s.sessionId);
  const cwd = useStore((s) => s.cwd);
  const modelRef = useStore((s) => s.modelRef);
  const pendingAsk = useStore((s) => s.pendingForm);
  const addUserTurn = useStore((s) => s.addUserTurn);
  const setNotice = useStore((s) => s.setNotice);
  const queued = useStore((s) => s.queued);
  // 直发的那条已经画在对话里了，从这一刻起就该能停，不等 `turn_started`。
  const busy = streaming || queued.some((q) => q.direct);
  const enqueuePrompt = useStore((s) => s.enqueuePrompt);

  const taRef = useRef<HTMLTextAreaElement>(null);
  const contextRef = useRef<HTMLDivElement>(null);
  const commandRef = useRef<HTMLSpanElement>(null);
  // 命令标签浮在第一行开头，文字靠首行缩进让位：折行后仍顶格，看上去就是行内元素。
  const [indent, setIndent] = useState(0);
  const [landTick, setLandTick] = useState(0);

  useLayoutEffect(() => {
    setIndent(command && commandRef.current ? commandRef.current.offsetWidth + 6 : 0);
  }, [command]);

  // 在这一帧上屏之前接住飞来的卡片（见 lib/flight）。
  useLayoutEffect(() => {
    if (landTick === 0) return;
    landFlight(contextRef.current?.querySelector("[data-context-chip]") ?? taRef.current);
  }, [landTick]);

  // 内容变了就把框撑到合适高度。挂在这里而不是 `onChange` 里，是因为文本还会从
  // 别的路径进来（分叉的草稿、菜单插入的 `@目录/`、清空），逐处调用总会漏一处。
  // biome-ignore lint/correctness/useExhaustiveDependencies: text / indent 是「内容或缩进变了」的触发信号，正文只量高度
  useEffect(() => {
    growComposer(taRef.current);
  }, [text, indent]);

  // 窗口变窄 → 同样一段话多折几行。不重量的话框会停在旧高度上、内容被切掉一截。
  useEffect(() => {
    const onResize = () => growComposer(taRef.current);
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  const connected = sessionId !== null;
  // 会话正在开（「交给卡特」先落地、后连会话的那一段）：还不能发，但输入框要能用 ——
  // 刚落地的卡片就摆在这里，禁用会把它压暗一半，看起来像没落地、点了个寂寞。
  const opening = useStore((s) => s.opening);
  const disabled = !connected || pendingAsk !== null;
  const typingBlocked = pendingAsk !== null || (!connected && !opening);

  // 提问上的「分叉」把那句话交到这里：新会话打开后摆进输入框，等用户改完再发。
  //
  // 会话还在开（`opening`）时也要收：「交给卡特」的卡片要先落地、后连会话，等它就位
  // 再摆的话，卡片会在半空停住不动。
  const composerDraft = useStore((s) => s.composerDraft);
  useEffect(() => {
    if (composerDraft === null || !(connected || opening)) return;
    useStore.getState().setComposerDraft(null);
    const { contexts: ctxs, rest } = parseContexts(composerDraft);
    const split = splitCommand(rest, commandsRef.current);
    setContexts(ctxs);
    setCommand(split?.name ?? null);
    const body = split ? split.rest : rest;
    setText(body);
    setFileQuery(null);
    setLandTick((n) => n + 1);
    focusEnd(taRef.current, body.length);
  }, [composerDraft, connected, opening, setContexts]);

  // 对话里右击「引用这段并追问」：把那段话挂到输入框上方，光标留在正文末尾 ——
  // 人要的是「接着问」，不是「看着这段引文」。
  const incomingQuote = useStore((s) => s.composerQuote);
  useEffect(() => {
    if (!incomingQuote) return;
    useStore.getState().clearComposerQuote();
    setQuotes((q) => (q.includes(incomingQuote.text) ? q : [...q, incomingQuote.text]));
    focusEnd(taRef.current, taRef.current?.value.length ?? 0);
  }, [incomingQuote]);

  // 全局快捷键截的图：后端已经存进图片库，这里只负责挂上去。取走即清空 ——
  // 留在 store 里的话，下次切回这条对话会再挂一遍。
  const pendingShot = useStore((s) => s.pendingShot);
  useEffect(() => {
    if (!pendingShot) return;
    useStore.getState().clearPendingShot();
    setAttachments((a) => (a.includes(pendingShot) ? a : [...a, pendingShot]));
  }, [pendingShot]);

  // 命令列表按 cwd 取一次。自定义命令来自磁盘，cwd 变了要重取。
  useEffect(() => {
    listCommands(cwd || null)
      .then(setCommands)
      .catch(() => setCommands([]));
  }, [cwd]);

  // `@` 的文件搜索：按 250ms 防抖，边打边搜。
  useEffect(() => {
    if (fileQuery === null) {
      setFiles([]);
      return;
    }
    let cancelled = false;
    const t = setTimeout(() => {
      listFiles(cwd || null, fileQuery, 50)
        .then((r) => !cancelled && setFiles(r))
        .catch(() => !cancelled && setFiles([]));
    }, 200);
    return () => {
      cancelled = true;
      clearTimeout(t);
    };
  }, [fileQuery, cwd]);

  // -------------------------------------------------------------------------
  // 菜单：由「光标前是什么」决定，而不是由某个开关状态决定 ——
  // 这样用户在句中打 `@` 也能触发，而开始打字后菜单自己就没了。
  // -------------------------------------------------------------------------

  const slashItems: MenuItem[] = useMemo(() => {
    if (command || !text.startsWith("/") || text.includes(" ")) return [];
    const q = text.slice(1).toLowerCase();
    return commands
      .filter((c) => c.name.toLowerCase().includes(q))
      .map((c) => {
        const look = COMMAND_ICONS[c.name];
        return {
          insert: `/${c.name} `,
          // 名字不带斜杠：左边的图标已经说明「这是一条命令」，再挂一个 `/` 是噪音。
          label: c.name,
          hint: builtinDescription(c) || c.argument_hint || "",
          // 自定义命令（`~/.carter/commands/`）是展开成提示词发给模型的，统一一个图标。
          icon: c.kind === "builtin" ? (look?.icon ?? Zap) : Sparkles,
          tone: c.kind === "builtin" ? (look?.tone ?? "green") : "pink",
          badge: c.kind === "builtin" ? undefined : t("composer.customTag"),
        };
      });
  }, [text, commands, command, t]);

  const fileItems: MenuItem[] = useMemo(() => {
    if (fileQuery === null) return [];
    return files.map((f) => {
      // 目录（后端用尾随 `/` 标记）选中后**不补空格**：菜单继续停在那个目录里，
      // 用户可以接着选下一层。文件才补空格、结束这次引用。
      const isDir = f.endsWith("/");
      return {
        insert: isDir ? `@${f}` : `@${f} `,
        label: f,
        hint: isDir ? t("composer.dir") : undefined,
        icon: isDir ? Folder : FileIcon,
        tone: isDir ? ("orange" as const) : ("blue" as const),
        mono: true,
      };
    });
  }, [fileQuery, files]);

  const menu = fileQuery !== null ? "file" : slashItems.length > 0 ? "slash" : null;
  const items = menu === "file" ? fileItems : slashItems;

  // 换菜单 / 换了候选集就回到第一项，否则高亮会停在越界的位置上。
  // biome-ignore lint/correctness/useExhaustiveDependencies: menu 与 items.length 是「候选变了」的触发信号，正文只 setActive
  useEffect(() => setActive(0), [menu, items.length]);

  /** 文本变化时顺便重新判断光标前是不是 `@`。 */
  const onTextChange = (next: string, caret: number) => {
    // 手打或粘贴的 `/goal ` 也变成标签，与从菜单选的一个样子。
    const split = command ? null : splitCommand(next, commands);
    if (split) {
      setCommand(split.name);
      setText(split.rest);
      setFileQuery(null);
      focusEnd(taRef.current, Math.max(0, caret - (next.length - split.rest.length)));
      return;
    }
    setText(next);
    setFileQuery(fileQueryAt(next, caret));
  };

  const insert = useCallback(
    (snippet: string) => {
      const ta = taRef.current;
      if (!ta) {
        setText((t) => t + snippet);
        return;
      }
      const caret = ta.selectionStart;
      const end = ta.selectionEnd;
      // 正在输入的那段路径/命令名要换掉，而不是在后面追加。
      const start = tokenStartAt(text, caret);
      const next = text.slice(0, start) + snippet + text.slice(end);
      const pos = start + snippet.length;
      setText(next);
      // 插入的是 `@dir/`（目录）时菜单继续打开，查询词就是新目录 —— 多级引用
      // 可以一层层往下点。文件引用带尾随空格，fileQueryAt 会自然返回 null。
      setFileQuery(fileQueryAt(next, pos));
      requestAnimationFrame(() => {
        ta.focus();
        ta.setSelectionRange(pos, pos);
      });
    },
    [text],
  );

  const onPick = useCallback(
    (item: MenuItem) => {
      if (item.onPick) {
        item.onPick();
        setText("");
        setFileQuery(null);
        return;
      }
      if (item.insert.startsWith("/")) {
        // 内置命令就地执行，不进文本 —— 它不是给模型看的内容。
        const name = item.insert.slice(1).trim();
        const result = runBuiltin(name, "", { setNotice, addUserTurn });
        if (result === "done") {
          setText("");
          setFileQuery(null);
          return;
        }
        if (result === "needs-args") {
          // 点击菜单里的 `/goal` 与手打一样：把命令摆好等用户补目标正文。
          setCommand(name);
          setText("");
          setFileQuery(null);
          focusEnd(taRef.current, 0);
          return;
        }
        // 自定义命令：摆成标签让用户补参数，
        // 真正的展开在发送时由后端做（见 core 的 expand_input）。
        setCommand(name);
        setText("");
        setFileQuery(null);
        focusEnd(taRef.current, 0);
        return;
      }
      insert(item.insert);
    },
    [insert, setNotice, addUserTurn],
  );

  // -------------------------------------------------------------------------
  // 粘贴图片
  // -------------------------------------------------------------------------

  const onPaste = useCallback(async (e: React.ClipboardEvent<HTMLTextAreaElement>) => {
    const images = Array.from(e.clipboardData.items).filter((it) => it.type.startsWith("image/"));
    if (images.length === 0) return; // 普通文本粘贴，走默认行为
    e.preventDefault();
    setPasting(true);
    try {
      for (const it of images) {
        const file = it.getAsFile();
        if (!file) continue;
        const buf = await file.arrayBuffer();
        const b64 = arrayBufferToBase64(buf);
        const ext = (it.type.split("/")[1] || "png").replace("jpeg", "jpg");
        const token = await saveImage(b64, ext);
        setAttachments((a) => (a.includes(token) ? a : [...a, token]));
      }
    } catch (err) {
      toastError(err);
    } finally {
      setPasting(false);
    }
  }, []);

  // -------------------------------------------------------------------------
  // 发送 / 取消
  // -------------------------------------------------------------------------

  /**
   * 发送。`interject` = 插队：中断当前这一轮，让这条消息下一个跑。
   *
   * 这里**不**直接往 `turns` 里塞用户气泡 —— 后端可能正在跑别的消息，气泡提前
   * 出现会把它下面那一轮的流式输出截断成两段。真正的插入时机是 `turn_started`
   * 带着 `prompt_id` 回来的时候（见 store 的 `applyEvent`）。
   */
  const send = (interject = false) => {
    const typed = text.trim();
    const t = command ? `/${command} ${typed}`.trim() : typed;
    // 打在输入框里的内置命令：**本地执行**，不进对话文本、也不发给模型。
    //
    // 之前只有从菜单里**点**才会执行内置命令，手打 `/help` 再回车是把字面量
    // `/help` 当消息发给模型 —— 模型只能一头雾水地问你想干什么。
    // 这条检查放在最前面，也是为了 `/goal pause` 这类命令在**生成中**照样能生效
    // （会话那边对 cancel / 作答 / goal 是即时处理的），否则目标模式跑起来就停不下了。
    const cmd = builtinOf(t);
    if (cmd) {
      const result = runBuiltin(cmd.name, cmd.args, { setNotice, addUserTurn });
      if (result === "done") {
        clearInput();
        return;
      }
      if (result === "needs-args") {
        // 命令想让你把话说完（`/goal` 后面接目标正文）。把命令名摆好、光标放末尾，
        // 而不是把用户已经打的那几个字发出去。
        setCommand(cmd.name);
        setText("");
        setFileQuery(null);
        focusEnd(taRef.current, 0);
        return;
      }
    }
    if ((!t && contexts.length === 0 && attachments.length === 0) || !sessionId || disabled) return;
    // 图片引用拼在文本末尾：carter 在消息文本里认 `[img:...]` 这个形态。
    // 上下文排在用户的话后面：`/命令` 必须打头，后端才认得出来。
    //
    // 文档也走 `<carter-context>` 标签，而不是把正文直接铺进消息：识别出来的
    // 可能是十万字，铺进去会让这条消息在对话里变成一堵墙。标签让模型照样看到
    // 全文（后端不剥标签），界面则收成一枚可展开的「文档 · 合同.pdf」。
    const block = contexts.map(formatContext).join("\n");
    const docBlock = docs
      .map((d) => formatContext({ kind: "doc", title: d.name, body: d.text }))
      .join("\n");
    // 引文紧挨着提问：模型读到的是「先说引了哪一段，再看到问的是什么」。
    // 唯一例外是斜杠命令 —— 它必须打头，后端才认得出来，这时引文排在命令后面。
    const quoteBlock = quotes.map(formatQuote).join("\n");
    const payload = [
      ...(command ? [t, quoteBlock] : [quoteBlock, t]),
      block,
      docBlock,
      ...attachments,
    ]
      .filter(Boolean)
      .join("\n");
    const id = nextPromptId();
    // 挂进「排队中」：模型写这一轮时用户还能接着说，后端的队列保证顺序。
    // 后端闲着、前面也没有别的消息时不用等，标成直发（见 `QueuedPrompt.direct`）。
    const s = useStore.getState();
    const direct = !s.streaming && !s.compacting && s.queued.length === 0;
    enqueuePrompt({ id, text: payload, direct });
    setText("");
    setCommand(null);
    setContexts([]);
    setAttachments([]);
    setFileQuery(null);
    ops.send(sessionId, payload, { id, interject }).catch((e) => setNotice(String(e)));
  };

  // 不动上下文卡片：中途跑一条 `/compact`，不该把摆好的任务一起扔掉。
  const clearInput = () => {
    setText("");
    setCommand(null);
    setAttachments([]);
    setDocs([]);
    setFileQuery(null);
  };

  const cancel = () => {
    if (sessionId) ops.cancel(sessionId).catch((e) => setNotice(String(e)));
  };

  const onKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    // 输入法组字中（如拼音候选框开着）按回车只是上屏，不发送。
    if (isImeComposing(e)) return;
    if (menu && items.length > 0) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setActive((i) => (i + 1) % items.length);
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        setActive((i) => (i - 1 + items.length) % items.length);
        return;
      }
      if (e.key === "Enter" || e.key === "Tab") {
        e.preventDefault();
        onPick(items[active]);
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        setFileQuery(null);
        setText("");
        return;
      }
    }
    // 光标在最前面时退格删掉整枚命令标签，与删除一个字符是同一个手势。
    if (
      command &&
      (e.key === "Backspace" || (e.key === "Escape" && !text)) &&
      e.currentTarget.selectionStart === 0 &&
      e.currentTarget.selectionEnd === 0
    ) {
      e.preventDefault();
      setCommand(null);
      return;
    }
    // Enter 发送，Shift+Enter 换行。生成中按 Cmd/Ctrl+Enter = 插队：
    // 中断这一轮，先处理这条。
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      send(e.metaKey || e.ctrlKey);
    }
  };

  /** 一句转写结果接到草稿末尾：用户常常是「先打半句、再补一句语音」。 */
  const appendHeard = (heard: string) => {
    const clean = heard.trim();
    if (!clean) return;
    setText((prev) => {
      const base = prev.trimEnd();
      return base ? `${base} ${clean}` : clean;
    });
    // 状态条上的「已转写 N 字」：这是用户确认「它真的在转」的唯一凭据。
    setVoiceChars((n) => n + clean.length);
    // 草稿里的字没法单独做动画（textarea），所以在卡片上方浮一枚字幕复述这一句。
    echoSeq.current += 1;
    setEcho({ seq: echoSeq.current, text: clean });
  };

  // 麦克风电平：给按钮的光晕逐帧读，不走 state（见 composer/VoiceButton.tsx）。
  const getLevel = useCallback(() => recorderRef.current?.level ?? 0, []);

  /** 收麦：把最后没切出的那截也转完。段落转写是串行的，`stop()` 会等它们跑完。 */
  const stopVoice = async () => {
    const rec = recorderRef.current;
    recorderRef.current = null;
    recordingRef.current = false;
    setRecording(false);
    if (!rec) return;
    setTranscribing(true);
    try {
      await rec.stop();
    } finally {
      setTranscribing(false);
    }
  };

  // 麦克风：点一下开始录，再点一下结束。录音期间**按停顿边说边转写** ——
  // 每说完一句就发一次请求，文字直接接到草稿末尾，不用等用户停手
  // （切句规则见 lib/voice/segmenter.ts）。整段录完再转写的话，用户要等自己
  // 停手才看见第一个字，而真实说话里到处都是停顿。
  const toggleVoice = async () => {
    if (recordingRef.current) {
      await stopVoice();
      return;
    }
    if (transcribing) return;
    // 一段失败之后不再继续发：那多半是地址 / 密钥 / 网络的问题，
    // 继续录只会把同一句错反复弹出来。
    let failed = false;
    try {
      const rec = await startRecording({
        onSegment: async (wav) => {
          if (failed) return;
          try {
            appendHeard(await transcribeAudio(bytesToBase64(wav), "audio/wav"));
          } catch (e) {
            failed = true;
            toastError(e);
            void stopVoice();
          }
        },
        // 设备被拔掉：当作一次正常收尾，把已经听到的部分留住。
        onEnded: () => void stopVoice(),
      });
      recorderRef.current = rec;
      recordingRef.current = true;
      setVoiceStartedAt(Date.now());
      setVoiceChars(0);
      setRecording(true);
    } catch (e) {
      toastError(e);
    }
  };

  // 卸载（切走会话、关窗口）时放掉麦克风 —— 否则系统会一直亮着录音指示。
  useEffect(
    () => () => {
      recordingRef.current = false;
      recorderRef.current?.cancel();
    },
    [],
  );

  // 区域截图：系统工具负责选区，拿回来的图与粘贴图片走同一条入库路。
  const shoot = async () => {
    setPasting(true);
    try {
      const data = await captureRegion();
      const token = await saveImage(data, "png");
      setAttachments((a) => (a.includes(token) ? a : [...a, token]));
    } catch (e) {
      const msg = typeof e === "string" ? e : String(e);
      // 用户自己取消选区不是错误，不该弹提示。
      if (!msg.includes("取消")) toastError(e);
    } finally {
      setPasting(false);
    }
  };

  // 文档：选一个文件 → 后端读盘直传识别 → 结果作为附件挂在输入框上方。
  //
  // 为什么走系统文件选择框而不是拖放：拖放要换 Tauri 的窗口级事件，而这条路径
  // 真正的成本在识别（几十秒），选文件那一下快慢无关紧要。选完就有了绝对路径，
  // 后端直接读 —— 100 MB 的文件不必经过 IPC 变成 base64。
  const pickDocument = async () => {
    try {
      const picked = await openDialog({
        multiple: false,
        directory: false,
        filters: [{ name: "文档", extensions: DOC_EXTENSIONS }],
      });
      if (!picked || Array.isArray(picked)) return;
      setOcrBusy(true);
      const res = await ocrDocument(picked);
      const name = picked.split(/[\\/]/).pop() || picked;
      const incomplete = res.pages.filter((p) => p.finish_reason === "length").length;
      setDocs((d) => [...d, { name, text: res.text, pages: res.page_count, incomplete }]);
    } catch (e) {
      toastError(e);
    } finally {
      setOcrBusy(false);
    }
  };

  const canSend =
    (text.trim() !== "" ||
      command !== null ||
      contexts.length > 0 ||
      attachments.length > 0 ||
      docs.length > 0) &&
    !disabled;
  const commandRow = command ? commands.find((c) => c.name === command) : undefined;

  return (
    <div className="shrink-0 px-4 pb-4 pt-1">
      <div className="relative mx-auto max-w-3xl">
        {/* 刚落地的语音转写：浮在卡片上方，淡入后自己淡出（见 composer/VoiceEcho.tsx）。 */}
        {echo && <VoiceEcho key={echo.seq} text={echo.text} />}
        {/* 输入卡片：没有描边，全身分只靠底色的明度差（elevated 比 base 暗一档）。
            焦点是两圈咬合环，见 index.css 的 .focus-ring-bite —— 比「阴影变大」
            明确得多，而且在暗色下也成立（暗色里阴影本来就看不见）。 */}
        <div className="focus-ring-bite rounded-2xl bg-elevated shadow-soft">
          {attachments.length > 0 && (
            <div className="flex flex-wrap gap-2 px-3.5 pt-3">
              {attachments.map((t) => (
                <Thumb
                  key={t}
                  token={t}
                  onRemove={() => setAttachments((a) => a.filter((x) => x !== t))}
                />
              ))}
            </div>
          )}

          <DocChips docs={docs} onRemove={(i) => setDocs((d) => d.filter((_, n) => n !== i))} />

          <QueueStrip queued={queued} sessionId={sessionId} />

          {quotes.length > 0 && (
            <div className="flex flex-col gap-1.5 px-3.5 pt-3">
              {quotes.map((q, i) => (
                <QuoteBlock
                  // biome-ignore lint/suspicious/noArrayIndexKey: 引文按圈选的先后排列，同一段话可以引两次
                  key={`${i}:${q.slice(0, 24)}`}
                  text={q}
                  lines={4}
                  onRemove={() => {
                    setQuotes((list) => list.filter((_, n) => n !== i));
                    taRef.current?.focus();
                  }}
                />
              ))}
            </div>
          )}

          {contexts.length > 0 && (
            <div ref={contextRef} className="px-3.5 pt-3">
              <ContextChips
                contexts={contexts}
                onRemove={(i) => {
                  setContexts(contexts.filter((_, n) => n !== i));
                  taRef.current?.focus();
                }}
              />
            </div>
          )}

          <div className="relative">
            {command && (
              <CommandTag
                ref={commandRef}
                name={command}
                builtin={commandRow?.kind === "builtin"}
                title={commandRow?.description}
                onRemove={() => {
                  setCommand(null);
                  taRef.current?.focus();
                }}
              />
            )}
            <textarea
              ref={taRef}
              rows={1}
              value={text}
              onChange={(e) => onTextChange(e.target.value, e.target.selectionStart)}
              onPaste={onPaste}
              onKeyDown={onKeyDown}
              disabled={typingBlocked}
              style={{ textIndent: indent }}
              placeholder={
                opening
                  ? t("composer.opening")
                  : !connected
                    ? t("composer.notReady")
                    : pendingAsk
                      ? t("composer.answerFirst")
                      : command
                        ? commandRow?.argument_hint || t("composer.commandHint")
                        : contexts.length > 0
                          ? t("composer.extra")
                          : busy
                            ? t("composer.busy")
                            : sessionId === ops.ASSISTANT_CHAT_ID
                              ? t("composer.assistantPlaceholder")
                              : t("composer.placeholder")
              }
              className="block max-h-48 min-h-14 w-full resize-none bg-transparent px-4 pb-1 pt-3.5 text-[15px] leading-relaxed text-ink outline-none placeholder:text-dim disabled:opacity-50"
            />
          </div>

          {/* 输入框下的一行：模型、工作目录、发送。 */}
          <div className="flex items-center gap-2 px-2.5 pb-2">
            <ModelPicker modelRef={modelRef} />
            {/* 助理对话不属于哪个项目，换目录等于另开一条，不给这个入口。 */}
            {sessionId !== ops.ASSISTANT_CHAT_ID && <CwdPicker cwd={cwd} />}
            {pasting && <LoaderCircle size={13} className="animate-spin text-dim" />}
            {(recording || transcribing) && (
              <VoiceStatus
                phase={recording ? "recording" : "finishing"}
                startedAt={voiceStartedAt}
                chars={voiceChars}
              />
            )}
            <span className="flex-1" />
            <ContextRing />
            {/* 文档：识别 PDF / Word / PPT / 图片，把文字挂成附件。只在配了
                工具接口时出现 —— 没配就点，只会换来一句「没开启」。 */}
            {ocrReady && (
              <button
                onClick={() => void pickDocument()}
                disabled={ocrBusy}
                title={t("composer.document")}
                className="rounded-full p-2 text-dim transition-colors hover:bg-ink/5 hover:text-ink disabled:opacity-40"
              >
                {ocrBusy ? (
                  <LoaderCircle size={14} className="animate-spin" />
                ) : (
                  <FileText size={14} />
                )}
              </button>
            )}
            <button
              onClick={() => void shoot()}
              disabled={pasting}
              title={t("composer.screenshot")}
              className="rounded-full p-2 text-dim transition-colors hover:bg-ink/5 hover:text-ink disabled:opacity-40"
            >
              <Camera size={14} />
            </button>
            {/* 语音输入：只在配了转写接口时出现。录音时按钮变红、光晕跟着电平呼吸；
                收尾转写时转圈。录音期间按钮**仍然可点**（点它就是停录）——
                禁用会让用户以为卡住，而他恰恰想在这一刻结束。 */}
            {sttReady && (
              <VoiceButton
                recording={recording}
                transcribing={transcribing}
                getLevel={getLevel}
                onClick={() => void toggleVoice()}
                label={
                  recording
                    ? t("composer.voiceStop")
                    : transcribing
                      ? t("composer.voiceBusy")
                      : t("composer.voice")
                }
              />
            )}
            {/* 通话：转写与朗读都配好了才出现。它是半双工的对讲机式对话 ——
                点击后在新面板里开始，不在输入框里启动录音。 */}
            {sttReady && ttsReady && (
              <button
                onClick={() => setCallOpen(true)}
                title={t("composer.call")}
                className="rounded-full p-2 text-dim transition-colors hover:bg-ink/5 hover:text-ink"
              >
                <Phone size={14} />
              </button>
            )}
            {/* 停止和发送共用一个位置，互斥出现：生成中且输入框是空的 → 停止；
                一旦打了字 → 变回发送（插话，⌘/Ctrl+Enter 插队）。
                两个按钮并排时停止很容易被忽略，也容易点错。 */}
            {busy && !canSend ? (
              <button
                onClick={cancel}
                title={t("composer.stop")}
                className="rounded-full bg-[var(--danger)] p-2 text-white transition-opacity hover:opacity-85"
              >
                <Square size={14} fill="currentColor" strokeWidth={0} />
              </button>
            ) : (
              <button
                onClick={() => send(false)}
                disabled={!canSend}
                title={busy ? t("composer.queueTip") : t("composer.send")}
                className="rounded-full bg-accent p-2 text-[var(--accent-contrast)] transition-opacity hover:opacity-90 disabled:opacity-30"
              >
                <Send size={14} />
              </button>
            )}
          </div>
        </div>

        {menu === "slash" && (
          <Popup
            title={t("composer.commands")}
            items={slashItems}
            active={active}
            onPick={onPick}
          />
        )}
        {menu === "file" && (
          <Popup title={t("composer.files")} items={fileItems} active={active} onPick={onPick} />
        )}
      </div>
      {/* 通话面板。它自己在 body 上开一层，与输入框的布局无关。 */}
      {callOpen && <CallOverlay onClose={() => setCallOpen(false)} />}
    </div>
  );
}

// ---------------------------------------------------------------------------
// 排队中的消息
// ---------------------------------------------------------------------------

/**
 * 已发出、还没轮到它跑的消息。
 *
 * 它显示在输入框**里面**而不是对话流里：对话流里出现的东西必须是「模型已经看到
 * 的」，否则用户会以为模型正在回复一条它根本还没收到的消息。轮到了才挪进去
 * （`turn_started` 带 `prompt_id` 回来，见 store 的 `applyEvent`）。
 */
function QueueStrip({ queued, sessionId }: { queued: QueuedPrompt[]; sessionId: string | null }) {
  const t = useT();
  const waiting = queued.filter((q) => !q.direct);
  if (waiting.length === 0) return null;
  return (
    <div className="border-b border-edge/70 px-3.5 py-2">
      <div className="mb-1 flex items-center gap-1.5 text-[10px] text-dim">
        <ListOrdered size={11} />
        {t("composer.queued", { n: waiting.length })}
      </div>
      <ul className="space-y-0.5">
        {waiting.map((q) => (
          <li
            key={q.id}
            className="group flex items-center gap-2 rounded px-1 py-0.5 hover:bg-ink/5"
          >
            <span
              className="min-w-0 flex-1 truncate text-xs text-dim"
              // 引文标签在排队条上只该露出引的那句话，不该把 `<carter-quote>` 印出来。
              title={contextSummary(stripQuoteTags(q.text))}
            >
              {contextSummary(stripQuoteTags(q.text))}
            </span>
            <button
              onClick={() => sessionId && ops.promote(sessionId, q.id)}
              title={t("composer.promoteTip")}
              className="inline-flex shrink-0 items-center gap-0.5 rounded px-1.5 py-0.5 text-[11px] text-dim opacity-0 transition-opacity hover:bg-elevated hover:text-ink group-hover:opacity-100"
            >
              <Zap size={10} />
              {t("composer.promote")}
            </button>
            <button
              onClick={() => sessionId && ops.dropQueued(sessionId, q.id)}
              title={t("composer.withdrawTip")}
              className="shrink-0 rounded p-0.5 text-dim opacity-0 transition-opacity hover:text-[var(--danger)] group-hover:opacity-100"
            >
              <X size={12} />
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}

/**
 * 把开头的 `/已知命令 ` 拆出来。必须已经打了空白才算选定 ——
 * 还在打命令名时要留给菜单，`/usr/bin` 这种路径也不在名单里，不会被误伤。
 */
function splitCommand(text: string, commands: CommandRow[]): { name: string; rest: string } | null {
  const m = /^\/(\S+)\s+([\s\S]*)$/.exec(text);
  if (!m || !commands.some((c) => c.name === m[1])) return null;
  return { name: m[1], rest: m[2] };
}

const TAG_TONE: Record<Tone, string> = {
  blue: "bg-tone-blue-soft text-tone-blue",
  green: "bg-tone-green-soft text-tone-green",
  orange: "bg-tone-orange-soft text-tone-orange",
  violet: "bg-tone-violet-soft text-tone-violet",
  pink: "bg-tone-pink-soft text-tone-pink",
};

/** 输入框第一行开头那枚命令标签。悬停时图标换成叉，点一下移除。 */
function CommandTag({
  ref,
  name,
  builtin,
  title,
  onRemove,
}: {
  ref: React.Ref<HTMLSpanElement>;
  name: string;
  builtin: boolean;
  title?: string;
  onRemove: () => void;
}) {
  const t = useT();
  const look = builtin ? COMMAND_ICONS[name] : undefined;
  const Icon = look?.icon ?? (builtin ? Zap : Sparkles);
  const tone = look?.tone ?? (builtin ? "green" : "pink");
  return (
    <span
      ref={ref}
      title={title}
      className={`carter-pop group/tag absolute left-4 top-3.5 z-10 inline-flex h-6 items-center gap-1 rounded-md pl-1.5 pr-2 text-[13px] font-medium ${TAG_TONE[tone]}`}
    >
      <button
        type="button"
        onClick={onRemove}
        aria-label={t("composer.removeCommand", { name })}
        className="relative flex size-3.5 items-center justify-center"
      >
        <Icon size={13} className="group-hover/tag:opacity-0" />
        <X size={13} className="absolute opacity-0 group-hover/tag:opacity-100" />
      </button>
      {name}
    </span>
  );
}

/**
 * 命令菜单里的一行说明。
 *
 * 内置命令的说明由后端给出，写成「中文\u{1}English」两半（见 core 的 `input.rs`）——
 * 这里按界面语言挑一半。自定义命令是用户自己写的 Markdown，原样显示。
 */
function builtinDescription(c: CommandRow): string {
  const raw = c.description;
  const i = raw.indexOf("\u0001");
  if (i < 0) return raw;
  const [zh, en] = [raw.slice(0, i), raw.slice(i + 1)];
  return activeLocale() === "en" ? en || zh : zh;
}

/** 排队消息的编号。只在本进程内有效，`turn_started` 原样带回即可。 */
let promptSeq = Date.now();
function nextPromptId(): number {
  promptSeq += 1;
  return promptSeq;
}

// ---------------------------------------------------------------------------
// 模型选择 / 工作目录
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// 上下文占用
// ---------------------------------------------------------------------------

/**
 * 输入框右下角的上下文占用环（Claude Code / Codex 底栏那个百分比）。
 *
 * 数来自后端的 `context` 事件：最近一次主对话请求上游回报的占用（没有时用估算），除以模型窗口。
 * 到自动压缩触发线的 80% 开始变橙、过线变红；点一下就是 `/compact`。
 * 压缩进行中换成转圈 —— 那期间发的消息会排在压缩之后。
 */
function ContextRing() {
  const t = useT();
  const context = useStore((s) => s.context);
  const compacting = useStore((s) => s.compacting);
  const sessionId = useStore((s) => s.sessionId);
  const [open, setOpen] = useState(false);
  if (!sessionId || !context || context.window <= 0) return null;

  const ratio = Math.min(1, context.used / context.window);
  const pct = Math.round(ratio * 100);
  const line = context.threshold > 0 ? context.threshold / context.window : 1;
  const color =
    ratio >= line
      ? "var(--danger)"
      : ratio >= line * 0.8
        ? "var(--tone-orange)"
        : "var(--tone-blue)";
  const R = 6;
  const C = 2 * Math.PI * R;

  const title = [
    t("composer.ringTitle", {
      pct,
      used: fmtTokens(context.used),
      window: fmtTokens(context.window),
    }),
    context.auto
      ? t("composer.ringAuto", {
          line: Math.round(line * 100),
          threshold: fmtTokens(context.threshold),
        })
      : t("composer.ringAutoOff"),
    compacting ? t("composer.ringCompacting") : t("composer.ringTip"),
  ].join("\n");

  return (
    <>
      <button
        onClick={() => setOpen(true)}
        title={title}
        aria-haspopup="dialog"
        className="inline-flex items-center gap-1 rounded-md px-1.5 py-1 text-[11px] tabular-nums text-dim transition-colors hover:bg-ink/5 hover:text-ink"
      >
        {compacting ? (
          <LoaderCircle size={14} className="animate-spin" />
        ) : (
          <svg width="14" height="14" viewBox="0 0 16 16" className="-rotate-90">
            <circle
              cx="8"
              cy="8"
              r={R}
              fill="none"
              stroke="currentColor"
              strokeOpacity="0.18"
              strokeWidth="2.2"
            />
            <circle
              cx="8"
              cy="8"
              r={R}
              fill="none"
              stroke={color}
              strokeWidth="2.2"
              strokeLinecap="round"
              strokeDasharray={`${C * ratio} ${C}`}
            />
          </svg>
        )}
        {compacting ? t("composer.compacting") : `${pct}%`}
      </button>
      <ContextPanel open={open} onClose={() => setOpen(false)} />
    </>
  );
}

function ModelPicker({ modelRef }: { modelRef: string }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const models = useModelCatalog();
  const sessionId = useStore((s) => s.sessionId);
  const setNotice = useStore((s) => s.setNotice);

  const pick = (ref: string) => {
    setOpen(false);
    if (!sessionId) return;
    sendCommand(sessionId, { type: "set_model", model: ref }).catch((e) => setNotice(String(e)));
  };

  // 按渠道分组，一个渠道一段。
  const groups = useMemo(() => {
    const m = new Map<string, ModelRow[]>();
    for (const x of models) {
      const arr = m.get(x.provider) ?? [];
      arr.push(x);
      m.set(x.provider, arr);
    }
    return [...m.entries()];
  }, [models]);

  return (
    // `relative` 是菜单的定位基准。之前菜单挂在一个 `fixed inset-0` 的遮罩里面，
    // 于是 `left-4` 是**离窗口左边 4px**、`bottom-[5.5rem]` 是离窗口底部 ——
    // 菜单就从窗口左下角弹出来了，跟按钮没有任何位置关系。
    <div className="relative">
      <button
        onClick={() => setOpen((o) => !o)}
        // 平时是 `渠道/显示名`；悬停给出实际请求名与 meta —— 排查「为什么计费
        // 不对 / 能力不对」时要的就是那两个名字。
        title={
          modelRef
            ? `${modelTitle(modelRef, models)}
${t("composer.clickToSwitchModel")}`
            : t("composer.pickModel")
        }
        className="mono max-w-[16rem] truncate rounded-md px-1.5 py-1 text-[11px] text-dim transition-colors hover:bg-ink/5 hover:text-ink"
      >
        {modelRef ? displayName(modelRef, models) : t("composer.pickModel")}
      </button>

      {open && (
        <>
          {/* 只负责「点别处关掉」的全屏遮罩，不参与定位。它在 DOM 上先于菜单，
              所以菜单（z-50 > z-40）盖在它上面，点击仍然落得到菜单项。 */}
          <div className="fixed inset-0 z-40" onClick={() => setOpen(false)} />
          <ModelMenu
            groups={groups}
            current={modelRef}
            onPick={pick}
            onClose={() => setOpen(false)}
          />
        </>
      )}
    </div>
  );
}

/**
 * 对话里的模型菜单。
 *
 * 渠道一多，这个菜单就变成一条得滚很久的长卷 —— 所以顶上固定一个搜索框：
 * 输入即过滤，↑↓ 选、Enter 确认、Esc 关掉。匹配规则和「设置 › 模型」页共用
 * `matchModels`，两处搜「图片」得到的是同一批模型。
 *
 * 打开时把光标停在当前模型上，换的不是「随便一个」时也少按几下。
 */
function ModelMenu({
  groups,
  current,
  onPick,
  onClose,
}: {
  groups: [string, ModelRow[]][];
  current: string;
  onPick: (ref: string) => void;
  onClose: () => void;
}) {
  const t = useT();
  const [query, setQuery] = useState("");
  // 打开时的默认高亮 = 当前模型在整张表里的位置（找不到就从头开始）。
  const [active, setActive] = useState(() => {
    const i = groups.flatMap(([, list]) => list).findIndex((m) => m.reference === current);
    return Math.max(i, 0);
  });
  const listRef = useRef<HTMLDivElement>(null);

  // 过滤后重新编号：键盘要在一个连续的下标上走，渲染还得按渠道分组。
  const shown = useMemo(() => {
    let i = 0;
    return groups
      .map(([provider, list]) => ({
        provider,
        rows: matchModels(list, query).map((m) => ({ m, idx: i++ })),
      }))
      .filter((g) => g.rows.length > 0);
  }, [groups, query]);

  const flat = useMemo(() => shown.flatMap((g) => g.rows.map((r) => r.m)), [shown]);

  // 用键盘走到屏幕外的项时把它带进视野；`nearest` 保证鼠标悬停不会触发滚动。
  useEffect(() => {
    listRef.current
      ?.querySelector<HTMLElement>(`[data-model-idx="${active}"]`)
      ?.scrollIntoView({ block: "nearest" });
  }, [active]);

  function pick(target?: ModelRow) {
    const m = target ?? flat[active];
    if (m) onPick(m.reference);
  }

  return (
    <div
      onClick={(e) => e.stopPropagation()}
      className="absolute bottom-full left-0 z-50 mb-2 w-72 overflow-hidden rounded-lg bg-card shadow-lift"
    >
      <div className="border-b border-edge p-1.5">
        <div className="relative">
          <Search size={12} className="absolute left-2 top-1/2 -translate-y-1/2 text-dim" />
          <Input
            autoFocus
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              // 换一批结果就从第一条重新开始 —— 否则高亮可能落在已经不在列表里的位置上。
              setActive(0);
            }}
            onKeyDown={(e) => {
              if (e.key === "ArrowDown") {
                e.preventDefault();
                setActive((i) => Math.min(i + 1, flat.length - 1));
              } else if (e.key === "ArrowUp") {
                e.preventDefault();
                setActive((i) => Math.max(i - 1, 0));
              } else if (e.key === "Enter") {
                // 输入法选词的那一下回车不是「确认」，否则打英文会把半截词选走。
                if (isImeComposing(e)) return;
                e.preventDefault();
                pick();
              } else if (e.key === "Escape") {
                e.preventDefault();
                onClose();
              }
            }}
            placeholder={t("composer.searchModel")}
            aria-label={t("composer.searchModel")}
            className="py-1 pl-7 text-xs"
          />
        </div>
      </div>

      <div ref={listRef} className="max-h-72 overflow-y-auto py-1">
        {groups.length === 0 && (
          <div className="px-3 py-2 text-xs text-dim">{t("composer.noModels")}</div>
        )}
        {groups.length > 0 && flat.length === 0 && (
          <div className="px-3 py-3 text-xs text-dim">{t("composer.noMatchModel")}</div>
        )}
        {shown.map(({ provider, rows }) => (
          <div key={provider}>
            <div className="px-3 pb-0.5 pt-2 text-[10px] font-medium uppercase tracking-wider text-dim">
              {provider}
            </div>
            {rows.map(({ m, idx }) => (
              <button
                key={m.reference}
                data-model-idx={idx}
                onClick={() => pick(m)}
                onMouseEnter={() => setActive(idx)}
                title={`${m.reference}
实际请求：${m.api_name}${
                  m.meta
                    ? `
元数据：${m.meta}`
                    : ""
                }`}
                className={`flex w-full items-center gap-2 px-3 py-1.5 text-left transition-colors ${
                  idx === active ? "bg-ink/5" : ""
                } ${m.reference === current ? "text-ink" : "text-dim"}`}
              >
                <span className="w-3 shrink-0">{m.reference === current ? "✓" : ""}</span>
                {/* 显示目录展示名（「Claude Opus 5.5」），块名放右边 —— 块名是
                    配置里的身份，展示名是认得出这是哪个模型的那个名字。 */}
                <span className="min-w-0 flex-1 truncate text-xs">{m.label ?? m.name}</span>
                <span className="mono shrink-0 text-[10px] text-dim">{m.name}</span>
              </button>
            ))}
          </div>
        ))}
      </div>
    </div>
  );
}

function CwdPicker({ cwd }: { cwd: string }) {
  const t = useT();
  const [busy, setBusy] = useState(false);

  async function pick() {
    setBusy(true);
    try {
      const dir = await openDialog({
        directory: true,
        multiple: false,
        title: t("composer.pickCwd"),
      });
      if (typeof dir !== "string" || !dir) return;
      if (dir === cwd) return;
      // 会话是按工作目录分文件存的，换目录必然是新会话 —— 这不是可以「就地切换」
      // 的东西。所以这里明确说清楚发生了什么，而不是让用户以为只是换了个标签。
      await ops.startInDirectory(dir);
    } catch (e) {
      toastError(e);
    } finally {
      setBusy(false);
    }
  }

  return (
    <button
      onClick={pick}
      disabled={busy}
      title={cwd ? `${cwd}\n${t("composer.switchCwdTip")}` : t("composer.pickCwd")}
      className="flex min-w-0 max-w-[20rem] items-center gap-1.5 rounded-md px-1.5 py-1 text-[11px] text-dim transition-colors hover:bg-ink/5 hover:text-ink disabled:opacity-50"
    >
      {busy ? (
        <LoaderCircle size={11} className="animate-spin" />
      ) : (
        <Folder size={11} className="shrink-0" />
      )}
      <span className="mono truncate">{cwd ? shortenPath(cwd) : t("composer.pickDir")}</span>
    </button>
  );
}

// ---------------------------------------------------------------------------

function arrayBufferToBase64(buf: ArrayBuffer): string {
  const bytes = new Uint8Array(buf);
  // 分块拼接：一次 apply 几十万元素会爆栈。
  let binary = "";
  const CHUNK = 0x8000;
  for (let i = 0; i < bytes.length; i += CHUNK) {
    binary += String.fromCharCode(...bytes.subarray(i, i + CHUNK));
  }
  return btoa(binary);
}
