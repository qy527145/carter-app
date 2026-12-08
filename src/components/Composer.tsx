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
  CircleHelp,
  Cpu,
  Download,
  File as FileIcon,
  Folder,
  FolderOpen,
  GitFork,
  ImagePlus,
  ListOrdered,
  LoaderCircle,
  type LucideIcon,
  MessageSquarePlus,
  MessagesSquare,
  Mic,
  Send,
  Settings,
  Shrink,
  Sparkles,
  Square,
  Target,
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
  readImage,
  saveImage,
  sendCommand,
  transcribeAudio,
} from "../lib/api";
import { landFlight } from "../lib/flight";
import { fmtTokens, shortenPath } from "../lib/format";
import { isImeComposing } from "../lib/ime";
import { displayName, modelTitle, useModelCatalog } from "../lib/modelLabel";
import { contextSummary, formatContext, parseContexts } from "../lib/promptContext";
import * as ops from "../lib/sessionOps";
import { toastError } from "../lib/toast";
import { blobToDataUrl, type Recorder, startRecording } from "../lib/voice";
import { type QueuedPrompt, useStore } from "../store";
import { ContextChips } from "./ContextChip";
import { ContextPanel } from "./ContextPanel";
import { Glyph } from "./toolcards/ToolCard";

// ---------------------------------------------------------------------------
// 弹出菜单
// ---------------------------------------------------------------------------

type Tone = "blue" | "green" | "orange" | "violet" | "pink";

type MenuItem = {
  /** 选中后要插进文本的东西（`/name ` 或 `@path `）。 */
  insert: string;
  label: string;
  hint?: string;
  onPick?: () => void;
  /** 左侧的彩色图标块。斜杠命令每条一个，`@` 引用按文件 / 目录区分。 */
  icon?: LucideIcon;
  tone?: Tone;
  /** 名字用等宽字体（文件路径要对齐着看；命令名是词，不需要）。 */
  mono?: boolean;
  /** 右侧的小标签（「自定义」）。 */
  badge?: string;
};

/**
 * 内置命令各自的图标与色调。
 *
 * 菜单里一眼要分出「这条做什么」—— 一列 `/xxx` 纯文本只能逐字读。色调按动作的性质分：
 * 会话类（新建、派生）蓝、上下文类（压缩、目标）紫、环境类（模型、目录）橙、
 * 其余（导出、设置、帮助）绿。与 `GUI_BUILTINS` 同一份名单，缺了的退回通用图标。
 */
const COMMAND_ICONS: Record<string, { icon: LucideIcon; tone: Tone }> = {
  new: { icon: MessageSquarePlus, tone: "blue" },
  fork: { icon: GitFork, tone: "blue" },
  btw: { icon: MessagesSquare, tone: "blue" },
  side: { icon: MessagesSquare, tone: "blue" },
  goal: { icon: Target, tone: "violet" },
  compact: { icon: Shrink, tone: "violet" },
  model: { icon: Cpu, tone: "orange" },
  cwd: { icon: FolderOpen, tone: "orange" },
  export: { icon: Download, tone: "green" },
  settings: { icon: Settings, tone: "green" },
  help: { icon: CircleHelp, tone: "green" },
};

function Popup({
  title,
  items,
  active,
  onPick,
}: {
  title: string;
  items: MenuItem[];
  active: number;
  onPick: (item: MenuItem) => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  // 键盘上下移动时把选中项滚进视野，否则超过一屏就看不见自己在选什么。
  // biome-ignore lint/correctness/useExhaustiveDependencies: active 是「选中项变了」的触发信号，正文靠 DOM 查询
  useEffect(() => {
    ref.current?.querySelector<HTMLElement>('[data-active="true"]')?.scrollIntoView({
      block: "nearest",
    });
  }, [active]);

  if (items.length === 0) return null;
  return (
    <div
      ref={ref}
      className="absolute bottom-full left-0 z-30 mb-2 max-h-64 w-[22rem] max-w-full overflow-y-auto rounded-lg bg-card py-1 shadow-lift"
    >
      <div className="px-3 pb-1 pt-1.5 text-[10px] font-medium uppercase tracking-wider text-dim">
        {title}
      </div>
      {items.map((it, i) => (
        <button
          // biome-ignore lint/suspicious/noArrayIndexKey: 菜单项由输入内容实时生成，插入文本可能重复
          key={`${it.insert}-${i}`}
          data-active={i === active}
          // 用 pointerdown 而不是 click：click 之前输入框会先失焦，
          // 而失焦会关掉菜单，于是这一下永远点不中。
          onPointerDown={(e) => {
            e.preventDefault();
            onPick(it);
          }}
          className={`flex w-full items-center gap-2 px-3 py-1.5 text-left transition-colors ${
            i === active ? "bg-base" : "hover:bg-ink/5"
          }`}
        >
          {it.icon && (
            <Glyph tone={it.tone ?? "blue"}>
              <it.icon size={12} />
            </Glyph>
          )}
          <span
            className={`min-w-0 truncate text-xs text-ink ${
              it.mono ? "mono flex-1" : "shrink-0 font-medium"
            }`}
          >
            {it.label}
          </span>
          {it.hint && (
            <span
              className={`min-w-0 truncate text-[11px] text-dim ${
                it.mono ? "max-w-[55%] shrink-0" : "flex-1"
              }`}
            >
              {it.hint}
            </span>
          )}
          {it.badge && (
            <span className="shrink-0 rounded bg-ink/5 px-1 py-px text-[10px] text-dim">
              {it.badge}
            </span>
          )}
        </button>
      ))}
    </div>
  );
}

// ---------------------------------------------------------------------------
// 图片附件
// ---------------------------------------------------------------------------

/** 一张已粘贴图片的缩略图。 */
function Thumb({ token, onRemove }: { token: string; onRemove: () => void }) {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    let cancelled = false;
    readImage(token)
      .then((u) => !cancelled && setUrl(u))
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [token]);

  return (
    <div className="group relative size-14 shrink-0 overflow-hidden rounded-md bg-base">
      {url ? (
        <img src={url} alt="已粘贴的图片" className="size-full object-cover" />
      ) : (
        <div className="flex size-full items-center justify-center">
          <ImagePlus size={14} className="text-dim" />
        </div>
      )}
      <button
        onClick={onRemove}
        title="移除这张图"
        className="absolute right-0.5 top-0.5 rounded bg-black/60 p-0.5 text-white opacity-0 transition-opacity group-hover:opacity-100"
      >
        <X size={11} />
      </button>
    </div>
  );
}

/**
 * 把文本里的 `[img:...]` 引用渲染成图片。
 *
 * 用在**历史消息**里：粘贴的图存的是引用 token，会话文件是纯文本，
 * 回看时得把它换回图给人看。非图片的文本原样输出。
 */
export function MessageImages({ text }: { text: string }) {
  const parts = useMemo(() => {
    const out: { kind: "text" | "img"; value: string }[] = [];
    const re = /\[img:([0-9a-fA-F]+\.[A-Za-z0-9]+)\]/g;
    let last = 0;
    for (let m = re.exec(text); m; m = re.exec(text)) {
      if (m.index > last) out.push({ kind: "text", value: text.slice(last, m.index) });
      out.push({ kind: "img", value: m[0] });
      last = m.index + m[0].length;
    }
    if (last < text.length) out.push({ kind: "text", value: text.slice(last) });
    return out;
  }, [text]);

  if (parts.length === 0) return null;
  return (
    <>
      {parts.map((p, i) =>
        p.kind === "text" ? (
          <span
            // biome-ignore lint/suspicious/noArrayIndexKey: split 结果按位置交替，同一段文字可以重复出现
            key={i}
            className="whitespace-pre-wrap break-words"
          >
            {p.value}
          </span>
        ) : (
          // biome-ignore lint/suspicious/noArrayIndexKey: 同上，图片 token 可能重复
          <InlineImage key={i} token={p.value} />
        ),
      )}
    </>
  );
}

function InlineImage({ token }: { token: string }) {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    let cancelled = false;
    readImage(token)
      .then((u) => !cancelled && setUrl(u))
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [token]);

  if (!url) {
    return (
      <span className="mono my-1 block rounded border border-dashed border-edge px-2 py-1 text-[11px] text-dim">
        {token}（读不到图片文件）
      </span>
    );
  }
  return (
    <img
      src={url}
      alt="粘贴的图片"
      className="my-1.5 block max-h-64 max-w-full rounded-lg object-contain"
    />
  );
}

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
  const [text, setText] = useState("");
  // 语音输入：只有在设置里配了转写接口时才露出麦克风（见 core 的 `stt.rs`）。
  const sttReady = useStore((s) => Boolean(s.settings?.stt_base_url?.trim()));
  const [recording, setRecording] = useState(false);
  const [transcribing, setTranscribing] = useState(false);
  // Recorder 不是可渲染的值，放 ref 里；`recording` 只负责按钮的样子。
  const recorderRef = useRef<Recorder | null>(null);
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
  const [attachments, setAttachments] = useState<string[]>([]);
  const [pasting, setPasting] = useState(false);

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
          hint: c.description || c.argument_hint || "",
          // 自定义命令（`~/.carter/commands/`）是展开成提示词发给模型的，统一一个图标。
          icon: c.kind === "builtin" ? (look?.icon ?? Zap) : Sparkles,
          tone: c.kind === "builtin" ? (look?.tone ?? "green") : "pink",
          badge: c.kind === "builtin" ? undefined : "自定义",
        };
      });
  }, [text, commands, command]);

  const fileItems: MenuItem[] = useMemo(() => {
    if (fileQuery === null) return [];
    return files.map((f) => {
      // 目录（后端用尾随 `/` 标记）选中后**不补空格**：菜单继续停在那个目录里，
      // 用户可以接着选下一层。文件才补空格、结束这次引用。
      const isDir = f.endsWith("/");
      return {
        insert: isDir ? `@${f}` : `@${f} `,
        label: f,
        hint: isDir ? "目录" : undefined,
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
    const block = contexts.map(formatContext).join("\n");
    const payload = [t, block, ...attachments].filter(Boolean).join("\n");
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

  // 麦克风：点一下开始录，再点一下结束并转写。转写结果追加到当前草稿末尾 ——
  // 用户常常是「先打半句、再补一句语音」。
  const toggleVoice = async () => {
    if (transcribing) return;
    if (!recording) {
      try {
        recorderRef.current = await startRecording();
        setRecording(true);
      } catch (e) {
        toastError(e);
      }
      return;
    }
    setRecording(false);
    const rec = recorderRef.current;
    recorderRef.current = null;
    if (!rec) return;
    setTranscribing(true);
    try {
      const out = await rec.stop();
      if (!out) return;
      const data = await blobToDataUrl(out.blob);
      const heard = await transcribeAudio(data, out.mime);
      if (!heard.trim()) {
        toastError("没有听清，再说一次试试");
        return;
      }
      setText((prev) => {
        const base = prev.trimEnd();
        return base ? `${base} ${heard.trim()}` : heard.trim();
      });
    } catch (e) {
      toastError(e);
    } finally {
      setTranscribing(false);
    }
  };

  // 卸载（切走会话、关窗口）时放掉麦克风 —— 否则系统会一直亮着录音指示。
  useEffect(() => () => recorderRef.current?.cancel(), []);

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

  const canSend =
    (text.trim() !== "" || command !== null || contexts.length > 0 || attachments.length > 0) &&
    !disabled;
  const commandRow = command ? commands.find((c) => c.name === command) : undefined;

  return (
    <div className="shrink-0 px-4 pb-4 pt-1">
      <div className="relative mx-auto max-w-3xl">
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

          <QueueStrip queued={queued} sessionId={sessionId} />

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
                  ? "正在开一条新对话…"
                  : !connected
                    ? "会话未就绪 —— 点「新对话」开始"
                    : pendingAsk
                      ? "请先回答上面的问题"
                      : command
                        ? commandRow?.argument_hint || "接着写，Enter 执行"
                        : contexts.length > 0
                          ? "想补充点什么？也可以直接按 Enter 交给卡特"
                          : busy
                            ? "可以接着说：Enter 补充，⌘/Ctrl+Enter 打断并先处理"
                            : sessionId === ops.ASSISTANT_CHAT_ID
                              ? "告诉助理要盯什么、什么事可以替你做，或回答它的问题"
                              : "输入消息   / 命令   @ 引用文件/目录   可直接粘贴图片"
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
            <span className="flex-1" />
            <ContextRing />
            <button
              onClick={() => void shoot()}
              disabled={pasting}
              title="区域截图（截完直接作为图片附上）"
              className="rounded-full p-2 text-dim transition-colors hover:bg-ink/5 hover:text-ink disabled:opacity-40"
            >
              <Camera size={14} />
            </button>
            {/* 语音输入：只在配了转写接口时出现。录音中变红，转写中转圈。 */}
            {sttReady && (
              <button
                onClick={() => void toggleVoice()}
                disabled={transcribing}
                title={
                  recording
                    ? "结束录音并转成文字"
                    : transcribing
                      ? "正在转写…"
                      : "语音输入（点一下开始，再点一下结束）"
                }
                className={`rounded-full p-2 transition-colors ${
                  recording
                    ? "bg-[var(--danger)] text-white hover:opacity-85"
                    : "text-dim hover:bg-ink/5 hover:text-ink"
                } disabled:opacity-40`}
              >
                {transcribing ? (
                  <LoaderCircle size={14} className="animate-spin" />
                ) : (
                  <Mic size={14} />
                )}
              </button>
            )}
            {/* 停止和发送共用一个位置，互斥出现：生成中且输入框是空的 → 停止；
                一旦打了字 → 变回发送（插话，⌘/Ctrl+Enter 插队）。
                两个按钮并排时停止很容易被忽略，也容易点错。 */}
            {busy && !canSend ? (
              <button
                onClick={cancel}
                title="停止这一轮（正在跑的命令会被立刻结束）"
                className="rounded-full bg-[var(--danger)] p-2 text-white transition-opacity hover:opacity-85"
              >
                <Square size={14} fill="currentColor" strokeWidth={0} />
              </button>
            ) : (
              <button
                onClick={() => send(false)}
                disabled={!canSend}
                title={busy ? "补充给模型，下一次请求带上（⌘/Ctrl+Enter 打断并先处理）" : "发送"}
                className="rounded-full bg-accent p-2 text-[var(--accent-contrast)] transition-opacity hover:opacity-90 disabled:opacity-30"
              >
                <Send size={14} />
              </button>
            )}
          </div>
        </div>

        {menu === "slash" && (
          <Popup title="命令" items={slashItems} active={active} onPick={onPick} />
        )}
        {menu === "file" && (
          <Popup title="引用文件 / 目录" items={fileItems} active={active} onPick={onPick} />
        )}
      </div>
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
  const waiting = queued.filter((q) => !q.direct);
  if (waiting.length === 0) return null;
  return (
    <div className="border-b border-edge/70 px-3.5 py-2">
      <div className="mb-1 flex items-center gap-1.5 text-[10px] text-dim">
        <ListOrdered size={11} />
        待发送 {waiting.length} 条 · 下一次请求时带给模型
      </div>
      <ul className="space-y-0.5">
        {waiting.map((q) => (
          <li
            key={q.id}
            className="group flex items-center gap-2 rounded px-1 py-0.5 hover:bg-ink/5"
          >
            <span
              className="min-w-0 flex-1 truncate text-xs text-dim"
              title={contextSummary(q.text)}
            >
              {contextSummary(q.text)}
            </span>
            <button
              onClick={() => sessionId && ops.promote(sessionId, q.id)}
              title="插队：中断当前这一轮，先处理这条"
              className="inline-flex shrink-0 items-center gap-0.5 rounded px-1.5 py-0.5 text-[11px] text-dim opacity-0 transition-opacity hover:bg-elevated hover:text-ink group-hover:opacity-100"
            >
              <Zap size={10} />
              插队
            </button>
            <button
              onClick={() => sessionId && ops.dropQueued(sessionId, q.id)}
              title="撤回这条（还没开始跑）"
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
        aria-label={`移除命令 ${name}`}
        className="relative flex size-3.5 items-center justify-center"
      >
        <Icon size={13} className="group-hover/tag:opacity-0" />
        <X size={13} className="absolute opacity-0 group-hover/tag:opacity-100" />
      </button>
      {name}
    </span>
  );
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
    `上下文 ${pct}%：约 ${fmtTokens(context.used)} / ${fmtTokens(context.window)} tokens`,
    context.auto
      ? `超过 ${Math.round(line * 100)}%（${fmtTokens(context.threshold)}）时自动压缩`
      : "自动压缩已关闭（设置 → 模型）",
    compacting ? "正在压缩…" : "点开看是谁占了窗口，可以在里面立即压缩",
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
        {compacting ? "压缩中" : `${pct}%`}
      </button>
      <ContextPanel open={open} onClose={() => setOpen(false)} />
    </>
  );
}

function ModelPicker({ modelRef }: { modelRef: string }) {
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
点击切换模型`
            : "选择模型"
        }
        className="mono max-w-[16rem] truncate rounded-md px-1.5 py-1 text-[11px] text-dim transition-colors hover:bg-ink/5 hover:text-ink"
      >
        {modelRef ? displayName(modelRef, models) : "选择模型"}
      </button>

      {open && (
        <>
          {/* 只负责「点别处关掉」的全屏遮罩，不参与定位。它在 DOM 上先于菜单，
              所以菜单（z-50 > z-40）盖在它上面，点击仍然落得到菜单项。 */}
          <div className="fixed inset-0 z-40" onClick={() => setOpen(false)} />
          <ModelMenu groups={groups} current={modelRef} onPick={pick} />
        </>
      )}
    </div>
  );
}

function ModelMenu({
  groups,
  current,
  onPick,
}: {
  groups: [string, ModelRow[]][];
  current: string;
  onPick: (ref: string) => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  return (
    <div
      ref={ref}
      onClick={(e) => e.stopPropagation()}
      className="absolute bottom-full left-0 z-50 mb-2 max-h-80 w-72 overflow-y-auto rounded-lg bg-card py-1 shadow-lift"
    >
      {groups.length === 0 && (
        <div className="px-3 py-2 text-xs text-dim">
          没有可用的模型，先去「设置 → 渠道」配一个。
        </div>
      )}
      {groups.map(([provider, list]) => (
        <div key={provider}>
          <div className="px-3 pb-0.5 pt-2 text-[10px] font-medium uppercase tracking-wider text-dim">
            {provider}
          </div>
          {list.map((m) => (
            <button
              key={m.reference}
              onClick={() => onPick(m.reference)}
              title={`${m.reference}
实际请求：${m.api_name}${
                m.meta
                  ? `
元数据：${m.meta}`
                  : ""
              }`}
              className={`flex w-full items-center gap-2 px-3 py-1.5 text-left transition-colors hover:bg-ink/5 ${
                m.reference === current ? "text-ink" : "text-dim"
              }`}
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
  );
}

function CwdPicker({ cwd }: { cwd: string }) {
  const [busy, setBusy] = useState(false);

  async function pick() {
    setBusy(true);
    try {
      const dir = await openDialog({ directory: true, multiple: false, title: "选择工作目录" });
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
      title={cwd ? `${cwd}\n点击切换（会新开一个会话）` : "选择工作目录"}
      className="flex min-w-0 max-w-[20rem] items-center gap-1.5 rounded-md px-1.5 py-1 text-[11px] text-dim transition-colors hover:bg-ink/5 hover:text-ink disabled:opacity-50"
    >
      {busy ? (
        <LoaderCircle size={11} className="animate-spin" />
      ) : (
        <Folder size={11} className="shrink-0" />
      )}
      <span className="mono truncate">{cwd ? shortenPath(cwd) : "选择目录"}</span>
    </button>
  );
}

// ---------------------------------------------------------------------------
// 内置命令的执行
// ---------------------------------------------------------------------------

/**
 * 本应用真能执行的内置命令名。
 *
 * 与后端 `crates/carter-app-core/src/input.rs::GUI_BUILTINS` 是同一份名单 ——
 * 那边决定菜单里显示什么，这边决定打出来能不能执行。多一个少一个都会让
 * 「菜单里有、打了没用」或反过来。
 */
const BUILTIN_NAMES = new Set([
  "new",
  "model",
  "cwd",
  "fork",
  "btw",
  "side",
  "goal",
  "compact",
  "export",
  "settings",
  "help",
]);

/**
 * 把 `/name args` 拆出来，`name` 不是内置命令就返回 null。
 *
 * 只认第一个词，且必须是名单里的名字：`/usr/bin/env` 这种路径、以及用户放在
 * `~/.carter/commands/` 里的自定义命令名都不该在这里被拦下来（它们要么该发给模型，
 * 要么该由后端展开）。
 */
function builtinOf(text: string): { name: string; args: string } | null {
  if (!text.startsWith("/")) return null;
  const rest = text.slice(1);
  const cut = rest.search(/\s/);
  const name = (cut < 0 ? rest : rest.slice(0, cut)).toLowerCase();
  if (!BUILTIN_NAMES.has(name)) return null;
  return { name, args: cut < 0 ? "" : rest.slice(cut + 1).trim() };
}

/** 执行一个内置命令要用到的几件事（都是 Composer 里的局部函数）。 */
type BuiltinCtx = {
  setNotice: (m: string | null) => void;
  addUserTurn: (t: string) => void;
};

/**
 * 内置命令的执行结果。三态而不是 `boolean`：`/goal` 不带参数时要把命令名摆回
 * 输入框让用户接着打目标正文，那既不是「执行完了」也不是「不认识这条命令」。
 */
type BuiltinResult = "done" | "needs-args" | "unhandled";

/**
 * 执行一个内置命令。
 *
 * 这些命令**不进对话文本** —— 它们不是给模型看的内容。名字与说明来自后端的
 * `GUI_BUILTINS`，那边只列本应用真做得到的，所以这里必须每一项都有着落。
 */
function runBuiltin(name: string, args: string, ctx: BuiltinCtx): BuiltinResult {
  switch (name) {
    case "new":
      ops.newSession();
      return "done";
    case "fork": {
      const id = useStore.getState().sessionId;
      if (id) void ops.fork(id);
      return "done";
    }
    case "export": {
      const id = useStore.getState().sessionId;
      if (id) void ops.export_(id, "markdown");
      return "done";
    }
    case "settings":
      useStore.getState().setView("settings");
      return "done";
    case "model":
      ctx.setNotice("点输入框下方的模型名即可切换");
      return "done";
    case "cwd":
      ctx.setNotice("点输入框下方的工作目录即可切换（会新开一个会话）");
      return "done";
    case "btw":
    case "side":
      // 带上参数的话，那几句话就是侧边聊天的第一问。
      void ops.openSideChat(args);
      return "done";
    case "goal":
      return runGoal(args, ctx);
    case "compact": {
      const id = useStore.getState().sessionId;
      if (!id) ctx.setNotice("会话还没就绪");
      else {
        ops.compact(id);
        if (useStore.getState().streaming) ctx.setNotice("这一轮跑完之后压缩上下文");
      }
      return "done";
    }
    case "help":
      ctx.addUserTurn(HELP_TEXT);
      return "done";
    default:
      return "unhandled";
  }
}

/**
 * `/goal` 的几种形态。
 *
 * **命令不进对话文本**：目标由会话任务处理（改状态、落盘、决定要不要自动继续），
 * 它不是给模型看的一句话。假发一条用户气泡会让人以为「我说了这句」，而历史里并没有。
 */
function runGoal(args: string, ctx: BuiltinCtx): BuiltinResult {
  const id = useStore.getState().sessionId;
  if (!id) {
    ctx.setNotice("会话还没就绪");
    return "done";
  }
  const a = args.trim();
  if (!a) {
    // 无参数 = 查看。已有目标时目标条就在输入框上方，这里只需说清怎么改；
    // 还没有的话把输入框切回 `/goal `，让用户接着打目标正文。
    if (useStore.getState().goal) {
      ctx.setNotice("目标在上方那条里。用 `/goal <新的目标>` 改写正文，或点目标条上的按钮。");
      return "done";
    }
    return "needs-args";
  }

  switch (a.toLowerCase()) {
    case "clear":
    case "cancel":
      ops.goal(id, { type: "clear" });
      return "done";
    case "pause":
      ops.goal(id, { type: "pause" });
      return "done";
    case "resume":
    case "continue":
      ops.goal(id, { type: "resume" });
      return "done";
    case "done":
    case "complete":
      ops.goal(id, { type: "complete" });
      return "done";
    default:
      // 其余一律当目标正文。想设一个正文恰好叫 `pause` 的目标？点目标条上的
      // 编辑按钮 —— 留一个例外比在这里猜「用户是不是想暂停」划算。
      ops.goal(id, { type: "set", objective: a });
      return "done";
  }
}

/** 把光标放到末尾（插完一段文字之后用）。 */
function focusEnd(ta: HTMLTextAreaElement | null, pos: number) {
  if (!ta) return;
  requestAnimationFrame(() => {
    ta.focus();
    ta.setSelectionRange(pos, pos);
  });
}

const HELP_TEXT = [
  "可用命令：",
  "/new       开启新对话",
  "/model     切换模型（也可以点输入框下方的模型名）",
  "/cwd       切换工作目录（也可以点输入框下方路径）",
  "/fork      从当前会话派生新会话",
  "/btw       开一个不影响主对话的侧边聊天（可带上第一句：/btw 这个函数干嘛的）",
  "/goal      长任务目标：模型停下而目标没做完时会自动继续",
  "           /goal <目标> 设定    /goal pause | resume | done | clear",
  "/compact   压缩上下文：较早的对话换成一段摘要（输入框右下角的百分比也能点）",
  "/export    导出当前会话到下载目录",
  "/settings  打开设置",
  "/help      显示这段说明",
  "",
  "输入 / 开头会弹出命令菜单，@ 开头会弹出文件/目录引用菜单（目录可以一层层往下选），图片可以直接粘贴。",
  "另外 ~/.carter/commands/ 里的自定义命令（Markdown）也会出现在菜单里。",
].join("\n");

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
