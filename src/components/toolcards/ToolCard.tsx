// 工具卡片：按工具名分派到不同的呈现。
//
// ## 为什么不是一种卡片
//
// 之前所有工具共用一个模板（名字 + 一行参数 + 一行结果），因为它们拿到的数据
// 就只有那么点 —— 一个截断的参数串和结果的第一行。补齐数据之后（见 core 的
// `tools/record.rs`），能做的事就多了：
//
// * `bash` 要看到**命令本身和它的输出**，那是排障时唯一想看的东西；
// * `todo_write` 是一张清单，不是一段文本；
// * `edit_file` / `write_file` 关心的是**动了哪个文件**；
// * `grep` / `glob` 关心命中数量与文件列表；
// * `read_file` 关心路径与开头几行。
//
// ## 折叠的默认状态
//
// 长输出默认折叠，但**失败的一定展开** —— 出错时用户的第一反应是看输出，
// 让他再点一次是多余的。同理，`bash` 的命令行永远可见：折叠时压成一行跟在
// 标题后面（太长就截断），展开后才完整显示命令与输出。
//
// 结果正文从 `exit_code=0` 这类脚手架里**解出真正的内容**再显示：那是回灌给
// 模型的格式，不是给人看的格式。
//
// ## 信息只有两处
//
// * **工具的输出**（`result`）—— 回灌给模型的那一份，就是工具真返回的东西，不另抄
//   一份给界面。`send_message` 末尾那行目标会话 id 也在这里：模型能拿去
//   `read_session`，界面能拿它画跳转按钮 —— 一份东西两处用，不为界面另造一条
//   只有它认得的通道。
// * **这次调用的完整参数**（`args`）—— 结构化的，调用一开始就齐全。
//
// 卡片（可视化）就是拿这两样编排出来的：`write_file` 写了什么取 `args.content`，
// `bash` 的正文从 `exit_code=` 脚手架里解出来，`grep` 的行数从输出里数出来。没有第三
// 套数据 —— 也正因为如此，结果里不重复装参数里已有的内容（整份文件抄一遍进来，同一份
// 东西存两遍，上下文白大一倍）。

import {
  ArrowDownToLine,
  Check,
  ChevronRight,
  CircleCheck,
  CircleX,
  FileText,
  Folder,
  Globe,
  ListChecks,
  LoaderCircle,
  MessageSquare,
  MessagesSquare,
  Monitor,
  Pencil,
  Search,
  Square,
  Terminal,
  Users,
  Wrench,
  X,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { type AgentRun, sendCommand } from "../../lib/api";
import { tr } from "../../lib/i18nContext";
import { openSession } from "../../lib/sessionOps";
import { toastError } from "../../lib/toast";
import { type Item, useStore } from "../../store";
import { HtmlFilePreview, imageTokenIn, looksLikeHtml, StoredImage } from "../Media";
import { Collapse } from "../ui/Panel";

export type ToolItem = Extract<Item, { kind: "tool" }>;

// ---------------------------------------------------------------------------
// 共用外壳
// ---------------------------------------------------------------------------

/** 全应用唯一的彩色落点：内容块左侧的小图标底衬。类名必须字面量，否则扫不到。 */
const GLYPH = {
  blue: "bg-tone-blue-soft text-tone-blue",
  green: "bg-tone-green-soft text-tone-green",
  orange: "bg-tone-orange-soft text-tone-orange",
  violet: "bg-tone-violet-soft text-tone-violet",
  pink: "bg-tone-pink-soft text-tone-pink",
} as const;

export function Glyph({ tone, children }: { tone: keyof typeof GLYPH; children: React.ReactNode }) {
  return (
    <span className={`flex size-5 shrink-0 items-center justify-center rounded ${GLYPH[tone]}`}>
      {children}
    </span>
  );
}

function Card({
  tone,
  icon,
  title,
  subtitle: rawSubtitle,
  subtitleOnlyCollapsed = false,
  status,
  preview,
  children,
  defaultOpen = false,
  forceOpen = false,
  collapsible = true,
}: {
  tone: keyof typeof GLYPH;
  icon: React.ReactNode;
  title: string;
  subtitle?: string;
  /** 展开时隐藏 subtitle —— 正文里已经有完整版了（如 bash 的命令）。 */
  subtitleOnlyCollapsed?: boolean;
  status: React.ReactNode;
  /** 折叠时**也**显示的内容。命令、路径这类「不看就没意义」的东西放这里。 */
  preview?: React.ReactNode;
  /** 可折叠的正文（输出、清单…）。 */
  children?: React.ReactNode;
  defaultOpen?: boolean;
  /** 失败时强制展开。 */
  forceOpen?: boolean;
  collapsible?: boolean;
}) {
  // `defaultOpen` 只是**初始**值。流式过程中每个 todo_write 到达时都曾是「最后一个」，
  // 于是它们各自以展开状态挂载、之后不再收回去 —— 一轮下来同一份清单展开好几遍。
  // 所以这里让「展开/收起」跟着 `defaultOpen` 走，只在用户手动点过之后才由用户说了算。
  const [manual, setManual] = useState<boolean | null>(null);
  const open = manual ?? defaultOpen;
  const expanded = forceOpen || open;
  const hasBody = children != null;
  const subtitle = subtitleOnlyCollapsed && expanded ? undefined : rawSubtitle;

  const head = (
    <>
      <Glyph tone={tone}>{icon}</Glyph>
      <span className="mono shrink-0 text-xs text-ink">{title}</span>
      {subtitle && (
        <span className="mono min-w-0 flex-1 truncate text-[11px] text-dim" title={subtitle}>
          {subtitle}
        </span>
      )}
      {!subtitle && <span className="flex-1" />}
      {collapsible && hasBody && (
        <ChevronRight
          size={11}
          className={`shrink-0 text-dim transition-transform ${expanded ? "rotate-90" : ""}`}
        />
      )}
      {status}
    </>
  );

  return (
    <div className="overflow-hidden rounded-lg bg-card">
      {collapsible && hasBody ? (
        <button
          onClick={() => setManual(!expanded)}
          className="flex w-full items-center gap-2 px-3 py-2 text-left transition-colors hover:bg-ink/5"
        >
          {head}
        </button>
      ) : (
        <div className="flex items-center gap-2 px-3 py-2">{head}</div>
      )}
      {preview != null && <div className="border-t border-edge bg-base px-3 py-2">{preview}</div>}
      {/* 用 Collapse 而不是条件挂载：流里工具卡片挨得密，展开一次跳几百像素、
          滚动位置会跟着乱跳；而且收起再展开时输出的滚动位置该还在原处。 */}
      {hasBody && (
        <Collapse open={expanded}>
          <div className="border-t border-edge bg-base px-3 py-2">{children}</div>
        </Collapse>
      )}
    </div>
  );
}

function Status({ item }: { item: ToolItem }) {
  const r = item.result;
  if (!r) return <LoaderCircle size={12} className="shrink-0 animate-spin text-dim" />;
  return (
    <span className="flex shrink-0 items-center gap-1.5">
      {r.elapsedMs >= 1000 && (
        <span className="tabular-nums text-[10px] text-dim">
          {(r.elapsedMs / 1000).toFixed(1)}s
        </span>
      )}
      {r.ok ? (
        <CircleCheck size={13} className="text-[var(--ok)]" />
      ) : (
        <CircleX size={13} className="text-[var(--danger)]" />
      )}
    </span>
  );
}

/**
 * 结果正文。等宽、可滚动、保留原始换行 —— 输出是给眼睛扫的。
 *
 * `follow`：实时输出时贴底跟随（像终端一样看最新的几行）；用户往上翻了就不再拽回去，
 * 翻回底部再接着跟。
 */
function Output({ text, follow = false }: { text: string; follow?: boolean }) {
  const ref = useRef<HTMLPreElement>(null);
  const pinned = useRef(true);
  // biome-ignore lint/correctness/useExhaustiveDependencies: 新输出到达时要重新贴底，`text` 就是触发条件
  useEffect(() => {
    const el = ref.current;
    if (follow && el && pinned.current) el.scrollTop = el.scrollHeight;
  }, [text, follow]);
  return (
    <pre
      ref={ref}
      onScroll={(e) => {
        const el = e.currentTarget;
        pinned.current = el.scrollHeight - el.scrollTop - el.clientHeight < 8;
      }}
      className="max-h-72 overflow-auto whitespace-pre-wrap break-all text-[11px] leading-relaxed text-ink"
    >
      {text}
    </pre>
  );
}

/** 卡片正文里带小标题的一段（如 bash 的「输入」「输出」）。 */
function Section({
  label,
  extra,
  children,
}: {
  label: string;
  extra?: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <div>
      <div className="mb-1 flex items-center gap-2 text-[10px] text-dim">
        <span>{label}</span>
        {extra}
      </div>
      {children}
    </div>
  );
}

/** 失败时把结果直白地顶出来（红色），不等用户展开。 */
function ErrorLine({ text }: { text: string }) {
  return (
    <div className="mono whitespace-pre-wrap break-all text-[11px] leading-relaxed text-[var(--danger)]">
      {text}
    </div>
  );
}

// ---------------------------------------------------------------------------
// 各工具的取值辅助
// ---------------------------------------------------------------------------

function str(args: unknown, key: string): string | null {
  if (args && typeof args === "object" && key in args) {
    const v = (args as Record<string, unknown>)[key];
    if (typeof v === "string") return v;
    if (typeof v === "number" || typeof v === "boolean") return String(v);
  }
  return null;
}

/** 从 `exit_code=0\n<正文>` 里解出正文。bash 的结果是回灌给模型的格式。 */
function bashBody(content: string): { code: string | null; body: string } {
  const m = content.match(/^exit_code=(-?\d+)\n?/);
  if (!m) return { code: null, body: content };
  return { code: m[1], body: content.slice(m[0].length) };
}

/** 相对路径缩短到末两段，完整路径放 title。 */
function tail(p: string, n = 2): string {
  const parts = p.split(/[\\/]/).filter(Boolean);
  return parts.length <= n ? p : `…/${parts.slice(-n).join("/")}`;
}

// ---------------------------------------------------------------------------
// 各个工具
// ---------------------------------------------------------------------------

function BashCard({ item }: { item: ToolItem }) {
  const command = str(item.args, "command") ?? "";
  // 模型用一句话说明这条命令在干嘛（工具 schema 里的必填参数），折叠时当标题用。
  const description = str(item.args, "description")?.trim() || null;
  const r = item.result;
  const parsed = r ? bashBody(r.content) : null;
  const live = !r ? (item.liveOutput ?? "") : "";
  // 卡片自己记着属于哪条会话 —— 侧边聊天的卡片不能用主对话的 id。
  const sessionId = item.sessionId ?? null;

  /**
   * 对**这一条**命令做操作。注意与输入框上的「停止」的区别：这里不会结束
   * 这一轮，模型会拿到「命令被中断 / 已转后台」的结果继续往下走。
   */
  const act = (action: "interrupt" | "background") => {
    if (!sessionId) return;
    sendCommand(sessionId, {
      type: "tool_action",
      call_id: item.callId,
      action,
    }).catch(toastError);
  };

  return (
    <Card
      tone="blue"
      icon={<Terminal size={11} />}
      title="bash"
      status={<Status item={item} />}
      // 折叠时优先显示模型给的一句话说明（没有就退回命令），压成一行、CSS 截断；
      // 展开后命令在正文里完整显示。
      subtitle={(description ?? command).replace(/\s+/g, " ").trim()}
      subtitleOnlyCollapsed
      // 正在跑的命令要有自己的出口。之前只有输入框上的「停止」——
      // 一条跑偏的 `brew install` 会顺带掐掉模型已经想好的后续步骤。
      preview={
        !r ? (
          <div className="flex items-center gap-1.5">
            <button
              onClick={() => act("interrupt")}
              title={tr(
                "只结束这条命令；模型会拿到「已中断」的结果继续往下走",
                'End only this command; the model gets an "interrupted" result and continues',
              )}
              className="inline-flex items-center gap-1 rounded bg-bubble px-1.5 py-0.5 text-[11px] text-dim transition-colors hover:text-[var(--danger)]"
            >
              <Square size={10} />
              {tr("中断命令", "Interrupt")}
            </button>
            <button
              onClick={() => act("background")}
              title={tr(
                "命令继续跑，工具立刻返回 shell_id；命令结束时会自动通知模型",
                "The command keeps running; the tool returns a shell_id immediately and the model is notified when it finishes",
              )}
              className="inline-flex items-center gap-1 rounded bg-bubble px-1.5 py-0.5 text-[11px] text-dim transition-colors hover:text-tone-blue"
            >
              <ArrowDownToLine size={10} />
              {tr("转后台", "Background")}
            </button>
          </div>
        ) : undefined
      }
      // 运行中一有输出就展开：跑着的命令最想看的就是它在干什么。结果到了收回去，
      // 由用户决定要不要再看（失败照旧强制展开）。
      defaultOpen={!r && live.length > 0}
      forceOpen={r ? !r.ok : false}
    >
      {/* 输入、输出各占一段、中间一条分隔线：合在一起的话，长命令折行后
          和输出的第一行挨着，分不清哪里是命令哪里是结果。 */}
      <Section label={tr("输入", "Input")}>
        {description && <div className="mb-1.5 text-[11px] text-dim">{description}</div>}
        <div className="mono flex gap-2 text-[11px]">
          <span className="shrink-0 select-none text-dim">$</span>
          <span className="min-w-0 whitespace-pre-wrap break-all text-ink">{command}</span>
        </div>
      </Section>
      <div className="-mx-3 my-2 border-t border-edge" />
      <Section
        label={tr("输出", "Output")}
        extra={
          parsed?.code != null && !r?.ok ? (
            <span className="text-[var(--danger)]">
              {tr(`退出码 ${parsed.code}`, `Exit code ${parsed.code}`)}
            </span>
          ) : undefined
        }
      >
        {parsed ? (
          parsed.body.trim() ? (
            <Output text={parsed.body} />
          ) : (
            <span className="text-[11px] text-dim">{tr("（无输出）", "(no output)")}</span>
          )
        ) : live ? (
          <Output text={live} follow />
        ) : (
          <span className="text-[11px] text-dim">{tr("运行中…", "Running…")}</span>
        )}
      </Section>
    </Card>
  );
}

/** `todo_write` 的清单。这是它唯一值得看的东西，不该退化成一段 JSON。 */
function TodoCard({ item, isLast = true }: { item: ToolItem; isLast?: boolean }) {
  const todos = todosOf(item);
  const done = todos.filter((t) => t.status === "completed").length;
  const running = todos.some((t) => t.status === "in_progress");

  return (
    <Card
      tone="violet"
      icon={<ListChecks size={11} />}
      title="todo_write"
      subtitle={
        todos.length
          ? tr(`${done}/${todos.length} 已完成`, `${done}/${todos.length} done`)
          : undefined
      }
      status={<Status item={item} />}
      // 一轮里模型常调好几次 todo_write（每次都推进一步）。全部展开的话，
      // 同一份清单会在对话里重复出现好几遍 —— 只有最后一次是当下状态。
      defaultOpen={isLast}
    >
      {todos.length === 0 ? (
        <div className="text-[11px] text-dim">{tr("（空清单）", "(empty list)")}</div>
      ) : (
        <ul className="space-y-1">
          {todos.map((t, i) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: 模型每轮重写整份清单，内容本身可能重复，位置才是身份
            <li key={i} className="flex items-start gap-2 text-[12px] leading-relaxed">
              {t.status === "completed" ? (
                <CircleCheck size={13} className="icon-optical shrink-0 text-[var(--ok)]" />
              ) : t.status === "in_progress" ? (
                <LoaderCircle
                  size={13}
                  className={`icon-optical shrink-0 text-tone-blue ${running ? "animate-spin" : ""}`}
                />
              ) : (
                <span className="icon-optical inline-block size-3 shrink-0 rounded-full border border-edge" />
              )}
              <span className={t.status === "completed" ? "text-dim line-through" : "text-ink"}>
                {t.status === "in_progress" && t.active_form ? t.active_form : t.content}
              </span>
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}

type Todo = { content: string; active_form?: string; status: string };

/** 从参数或结果里取 todo 列表。两者都试 —— 结果里那份才是最终态。 */
function todosOf(item: ToolItem): Todo[] {
  const fromArgs = (item.args as { todos?: unknown })?.todos;
  if (Array.isArray(fromArgs)) {
    return fromArgs.filter(isTodo);
  }
  return [];
}

function isTodo(v: unknown): v is Todo {
  return (
    !!v &&
    typeof v === "object" &&
    typeof (v as Todo).content === "string" &&
    typeof (v as Todo).status === "string"
  );
}

function FileCard({
  item,
  tone,
  icon,
  title,
  cwd = "",
  render = false,
  written = false,
}: {
  item: ToolItem;
  tone: keyof typeof GLYPH;
  icon: React.ReactNode;
  title: string;
  /** 会话工作目录。写了 HTML 时用它把相对路径对回磁盘上的文件。 */
  cwd?: string;
  /** 这个工具写出来的是不是可以直接渲染的东西（见 `HtmlFilePreview`）。 */
  render?: boolean;
  /** 参数里那段正文就是这个工具写进去的内容 —— 摊开给人看。 */
  written?: boolean;
}) {
  const path = str(item.args, "path") ?? str(item.args, "file_path") ?? "";
  // 写了什么在参数里，不在结果里（见模块头的「卡片只读两样东西」）。
  const content = written ? (str(item.args, "content") ?? "") : "";
  const r = item.result;
  // `write_file` 的结果只有一句「wrote N bytes to X」—— 那正是要说的事，
  // 但它前面还有一行路径，显示出来意义不大。
  const body = r ? r.content.replace(/^exit_code=\d+\n/, "") : "";
  // 只有真写成功了才渲染 —— 报错的调用底下那张卡片会去读一个可能根本不存在的文件。
  const showHtml = render && r?.ok && path !== "" && looksLikeHtml(path);
  // 空文件不摊开：一片空白不如留着结果那一句。HTML 有自己的预览，也不再重复贴源码。
  const showWritten = content !== "" && !showHtml;
  // 没有路径的卡片（`save_memory` / `skill`）把参数里的名字挂在标题上。
  const subtitle = path ? tail(path) : (str(item.args, "name") ?? undefined);

  return (
    <Card
      tone={tone}
      icon={icon}
      title={title}
      subtitle={subtitle}
      status={<Status item={item} />}
      // 一份刚写出来的东西，默认就该让人看见 —— 那是这次调用的全部意义。
      defaultOpen={showHtml || showWritten}
      forceOpen={r ? !r.ok : false}
    >
      {path && (
        <div className="mono mb-1 break-all text-[11px] text-dim" title={path}>
          {path}
        </div>
      )}
      {showHtml && <HtmlFilePreview path={path} cwd={cwd} />}
      {showWritten && (
        <Section
          label={tr("写入的内容", "Written content")}
          extra={
            <span className="tabular-nums">
              {tr(
                `${content.split("\n").length.toLocaleString()} 行`,
                `${content.split("\n").length.toLocaleString()} lines`,
              )}
            </span>
          }
        >
          <Output text={content} />
        </Section>
      )}
      {body && <Output text={body} />}
    </Card>
  );
}

/** `edit_file`：把 old/new 并列出来。改了什么比「成功」重要得多。 */
function EditCard({ item }: { item: ToolItem }) {
  const path = str(item.args, "path") ?? str(item.args, "file_path") ?? "";
  const oldStr = str(item.args, "old_string") ?? "";
  const newStr = str(item.args, "new_string") ?? "";
  const r = item.result;

  return (
    <Card
      tone="orange"
      icon={<Pencil size={11} />}
      title="edit_file"
      subtitle={path ? tail(path) : undefined}
      status={<Status item={item} />}
      defaultOpen={!item.result}
      forceOpen={r ? !r.ok : false}
    >
      <div className="mono mb-2 break-all text-[11px] text-dim" title={path}>
        {path}
      </div>
      {oldStr === "" && newStr === "" ? (
        <Output text={r?.content ?? ""} />
      ) : (
        <div className="space-y-1.5">
          <div className="rounded border border-[var(--error-border)] bg-[var(--error-bg)] px-2 py-1">
            <div className="mb-0.5 text-[10px] text-dim">{tr("替换前", "Before")}</div>
            <pre className="max-h-40 overflow-auto whitespace-pre-wrap break-all text-[11px] leading-relaxed text-ink">
              {oldStr || tr("（空）", "(empty)")}
            </pre>
          </div>
          <div className="rounded bg-[var(--ok)]/10 px-2 py-1">
            <div className="mb-0.5 text-[10px] text-dim">{tr("替换后", "After")}</div>
            <pre className="max-h-40 overflow-auto whitespace-pre-wrap break-all text-[11px] leading-relaxed text-ink">
              {newStr || tr("（空）", "(empty)")}
            </pre>
          </div>
          {r && !r.ok && <ErrorLine text={r.content} />}
        </div>
      )}
    </Card>
  );
}

/** `grep` / `glob`：核心信息是「命中多少、命中哪些」。 */
function SearchCard({
  item,
  tone,
  icon,
  title,
}: {
  item: ToolItem;
  tone: keyof typeof GLYPH;
  icon: React.ReactNode;
  title: string;
}) {
  const pattern = str(item.args, "pattern") ?? "";
  const scope = str(item.args, "path") ?? ".";
  const r = item.result;
  const body = r?.content ?? "";
  const lines = body.split("\n").filter((l) => l.trim() !== "");
  const empty = !body.trim() || /^\(.*no .*(match|result)/i.test(body.trim());

  return (
    <Card
      tone={tone}
      icon={icon}
      title={title}
      subtitle={`${pattern}${pattern ? " · " : ""}${scope}`}
      status={
        <>
          {r && !empty && (
            <span className="shrink-0 tabular-nums text-[10px] text-dim">
              {tr(`${lines.length} 行`, `${lines.length} lines`)}
            </span>
          )}
          <Status item={item} />
        </>
      }
      defaultOpen={false}
      forceOpen={r ? !r.ok : false}
    >
      {empty ? (
        <div className="text-[11px] text-dim">{tr("没有命中。", "No matches.")}</div>
      ) : (
        <Output text={body} />
      )}
    </Card>
  );
}

function ReadCard({ item }: { item: ToolItem }) {
  const path = str(item.args, "path") ?? str(item.args, "file_path") ?? "";
  const r = item.result;
  const body = r?.content ?? "";
  const lineCount = body ? body.split("\n").length : 0;
  // `read_file` 读到图片时，结果就是 `[img:<hash>.<ext>]` 加一行说明。那串 token
  // 对人有意义的形态是图本身 —— 原样显示等于什么都没给。
  const image = r?.ok ? imageTokenIn(body) : null;

  return (
    <Card
      tone="green"
      icon={<FileText size={11} />}
      title="read_file"
      subtitle={path ? tail(path) : undefined}
      status={
        <>
          {lineCount > 0 && (
            <span className="shrink-0 tabular-nums text-[10px] text-dim">
              {tr(`${lineCount} 行`, `${lineCount} lines`)}
            </span>
          )}
          <Status item={item} />
        </>
      }
      defaultOpen={image !== null}
      forceOpen={r ? !r.ok : false}
    >
      <div className="mono mb-1 break-all text-[11px] text-dim" title={path}>
        {path}
      </div>
      {image && <StoredImage token={image} alt={path ? tail(path, 1) : tr("图片", "Image")} />}
      {body && !image && <Output text={body} />}
    </Card>
  );
}

/**
 * `cua`：本机桌面操作。
 *
 * 截图结果现在第一行是 `[img:<hash>.png]`（base64 在工具层就落盘了，不进上下文），
 * 所以这里能直接把它渲染成图；其余动作是 JSON 文本，默认收起 —— 一棵树几百个元素，
 * 摊开会把整段对话顶走。
 */
function CuaCard({ item }: { item: ToolItem }) {
  const action = str(item.args, "action") ?? "";
  const app = str(item.args, "app") ?? "";
  const r = item.result;
  const body = r?.content ?? "";
  const image = r?.ok ? imageTokenIn(body) : null;
  const rest = image ? body.slice(body.indexOf("]") + 1).trim() : body;

  let subtitle: string | undefined;
  let note = "";
  if (image) {
    subtitle = tr("截图", "Screenshot");
    try {
      const m = JSON.parse(rest) as { width?: number; height?: number; scale?: number };
      if (m.width && m.height) {
        subtitle = `${m.width}×${m.height}${m.scale ? ` · ${m.scale}x` : ""}`;
      }
    } catch {
      // 元信息缺失不影响看图。
    }
  } else if (str(item.args, "element")) {
    subtitle = str(item.args, "element") ?? undefined;
  } else if (app) {
    subtitle = tr(`应用 ${app}`, `App ${app}`);
  }

  // 读树的结果很大，标题行先说清这次读到多少、有没有走差分。
  if (!image && r?.ok && action === "get_tree") {
    try {
      const j = JSON.parse(body) as { elements?: unknown[]; diff?: boolean; unchanged?: number };
      const n = Array.isArray(j.elements) ? j.elements.length : 0;
      note = j.diff ? tr(`${n} 个变化`, `${n} changed`) : tr(`${n} 个元素`, `${n} elements`);
      if (j.diff && j.unchanged != null) {
        note += tr(` · ${j.unchanged} 未变`, ` · ${j.unchanged} unchanged`);
      }
      if (!j.diff) note += tr(" · 全量", " · full");
    } catch {
      // 不是 JSON 就按普通文本显示。
    }
  }

  return (
    <Card
      tone="violet"
      icon={<Monitor size={11} />}
      title={action ? `cua · ${action}` : "cua"}
      subtitle={subtitle}
      status={
        <>
          {note && <span className="shrink-0 tabular-nums text-[10px] text-dim">{note}</span>}
          <Status item={item} />
        </>
      }
      defaultOpen={image !== null}
      forceOpen={r ? !r.ok : false}
    >
      {image && <StoredImage token={image} alt={action} />}
      {rest && !image && <Output text={rest} />}
    </Card>
  );
}

/**
 * `task`：主对话派出去的几个子 agent（carter 的并发 task 工具）。
 *
 * ## 层次
 *
 * 子 agent 自己敲的命令**不**与主对话的卡片平铺在一起（那样一张 task 卡旁边跟着几十
 * 张 bash 卡，看不出谁是谁的）：后端在每次调用上标了 `agent_id`，store 按它把那些卡片
 * 收进 `agentTools`，这里再按行展开 —— task 卡 → 某个子 agent 的行 → 它的工具卡片。
 * 三层都能折，默认全收起：跑十几分钟的时候，「谁还活着、卡在哪」一行就够。
 *
 * ## 前台与后台
 *
 * 前台：工具等到全部结束才返回，结论就是结果正文。后台（`run_in_background`）：
 * 工具立刻返回一个 `task_id`，这张卡上标「后台」，子 agent 的后续动态改在输入框上方
 * 的后台任务条里看（同一份 `agents`，按 id 对上），结束时以一条系统通知送回结论。
 */
function AgentCard({ item, cwd = "" }: { item: ToolItem; cwd?: string }) {
  const r = item.result;
  // 后台组的行以后台表为准：卡片上那份只到最近一次进度，而接回会话时它可能是空的；
  // 后台表是接回时随快照带回的，此刻还在跑的组一定在里面。
  const group = useStore((s) => s.backgroundAgents.find((g) => g.id === item.callId));
  const agents = group?.agents ?? item.agents ?? [];
  const running = agents.filter((a) => a.status === "running").length;
  const failed = agents.filter((a) => a.status === "failed").length;
  const background = r?.ok === true && r.content.startsWith("task_id=");
  const summary = !r
    ? agents.length === 0
      ? tr("派发中…", "Dispatching…")
      : running > 0
        ? tr(`${running}/${agents.length} 个在跑`, `${running}/${agents.length} running`) +
          currentTools(agents)
        : tr(`${agents.length} 个子 agent`, `${agents.length} subagents`)
    : background
      ? running > 0
        ? tr(`已转后台 · ${running} 个在跑`, `In background · ${running} running`)
        : tr("已转后台 · 已结束", "In background · finished")
      : agents.length > 1
        ? tr(`${agents.length} 个子 agent`, `${agents.length} subagents`) +
          (failed ? tr(` · ${failed} 个失败`, ` · ${failed} failed`) : "")
        : (agents[0]?.description ?? tr("子 agent", "Subagent"));

  return (
    <Card
      tone="violet"
      icon={<Users size={11} />}
      title="task"
      subtitle={summary}
      status={
        <>
          {background && (
            <span className="shrink-0 rounded bg-bubble px-1 py-px text-[10px] text-dim">
              {tr("后台", "Background")}
            </span>
          )}
          <Status item={item} />
        </>
      }
      // 默认收起：标题行已经说了「几个在跑、卡在哪」。失败照旧强制展开。
      defaultOpen={false}
      forceOpen={r ? !r.ok : false}
    >
      {/* 历史里的 task 卡没有子 agent 表（进度事件不回放），只剩结论。 */}
      {agents.length > 0 ? (
        <AgentRows agents={agents} cwd={cwd} />
      ) : (
        !r && (
          <div className="text-[11px] text-dim">
            {tr("正在派发子 agent…", "Dispatching subagents…")}
          </div>
        )
      )}
      {r && !background && (
        <Section label={agents.length > 1 ? tr("汇总", "Summary") : tr("结论", "Conclusion")}>
          <Output text={r.content} />
        </Section>
      )}
      {r && background && (
        <div className="mt-2 text-[11px] text-dim">
          {tr(
            "子 agent 在后台跑着，进度看输入框上方的后台任务条；全部结束后会以一条系统通知把结论送回来。",
            "The subagents run in the background; watch the background bar above the composer. When all finish, a system notice brings back the conclusion.",
          )}
        </div>
      )}
    </Card>
  );
}

/** 标题行上「正在用什么」：最多列两个，再多就省略。 */
function currentTools(agents: AgentRun[]): string {
  const names = agents.filter((a) => a.status === "running" && a.tool).map((a) => a.tool);
  if (names.length === 0) return "";
  const shown = [...new Set(names)].slice(0, 2).join(tr("、", ", "));
  return ` · ${shown}${names.length > 2 ? "…" : ""}`;
}

/**
 * 几个子 agent 各一行，每行可展开看它自己的工具调用。`task` 卡片与后台任务条共用 ——
 * 同一个子 agent 在两处长得一样，用户不用重新认一遍。
 */
export function AgentRows({ agents, cwd = "" }: { agents: AgentRun[]; cwd?: string }) {
  return (
    <ul className="space-y-1.5">
      {agents.map((a) => (
        <AgentRow key={a.id} agent={a} cwd={cwd} />
      ))}
    </ul>
  );
}

function AgentRow({ agent: a, cwd }: { agent: AgentRun; cwd: string }) {
  // 只订阅自己那一格：别的子 agent 每来一条事件都重画整张卡，几个并行跑起来会很卡。
  const tools = useStore((s) => s.agentTools[a.id]);
  const [open, setOpen] = useState(false);
  const steps = tools?.length ?? a.steps;
  const failed = a.status === "failed";

  return (
    <li className="overflow-hidden rounded-md bg-ink/[0.03]">
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        className="flex w-full items-center gap-1.5 px-2 py-1.5 text-left transition-colors hover:bg-ink/5"
      >
        <ChevronRight
          size={11}
          className={`shrink-0 text-dim transition-transform ${open ? "rotate-90" : ""}`}
        />
        <AgentDot status={a.status} />
        <span className="min-w-0 flex-1 truncate text-[11px] text-ink">{a.description}</span>
        {a.status === "running" && a.tool && (
          <span className="mono shrink-0 rounded bg-ink/5 px-1 text-[10px] text-dim">{a.tool}</span>
        )}
        {a.status !== "running" && (
          <span className={`shrink-0 text-[10px] ${failed ? "text-[var(--danger)]" : "text-dim"}`}>
            {agentStatusLabel(a.status)}
          </span>
        )}
        {steps > 0 && (
          <span className="shrink-0 tabular-nums text-[10px] text-dim">
            {tr(`${steps} 步`, `${steps} steps`)}
          </span>
        )}
      </button>
      {/* 收起时也露一眼它在说什么：跑着的子 agent 最近两行输出，比一个转圈的点有用。 */}
      {!open && a.status === "running" && a.text && (
        <div className="mono line-clamp-2 whitespace-pre-wrap break-all px-2 pb-1.5 text-[10px] leading-relaxed text-dim">
          {a.text}
        </div>
      )}
      <Collapse open={open}>
        <div className="space-y-1.5 border-t border-edge px-2 py-1.5">
          {tools && tools.length > 0 ? (
            tools.map((t) => <ToolCard key={t.callId} item={t} cwd={cwd} />)
          ) : (
            <div className="text-[11px] text-dim">
              {a.status === "running"
                ? tr("还没调过工具（在思考）。", "No tool calls yet (thinking).")
                : tr("没有调过工具。", "No tool calls.")}
            </div>
          )}
          {a.text && (
            <Section
              label={
                a.status === "running" ? tr("最近输出", "Latest output") : tr("结论", "Conclusion")
              }
            >
              <Output text={a.text} />
            </Section>
          )}
        </div>
      </Collapse>
    </li>
  );
}

function agentStatusLabel(status: string): string {
  switch (status) {
    case "done":
      return tr("完成", "Done");
    case "failed":
      return tr("失败", "Failed");
    case "cancelled":
      return tr("已取消", "Cancelled");
    default:
      return status;
  }
}

/** 子 agent 状态的圆点：跑着转、成了绿、挂了红、断了灰。 */
export function AgentDot({ status }: { status: string }) {
  if (status === "running") {
    return <LoaderCircle size={10} className="shrink-0 animate-spin text-tone-violet" />;
  }
  if (status === "done") return <CircleCheck size={10} className="shrink-0 text-[var(--ok)]" />;
  if (status === "failed") return <CircleX size={10} className="shrink-0 text-[var(--danger)]" />;
  return <Square size={9} className="shrink-0 text-dim" />;
}

/** 兜底：未知的工具也不能什么都不显示。参数原样摊开。 */
function GenericCard({ item }: { item: ToolItem }) {
  const r = item.result;
  const hasArgs = item.args != null && typeof item.args === "object";
  return (
    <Card
      tone="blue"
      icon={<Wrench size={11} />}
      title={item.name}
      subtitle={hasArgs ? summarize(item.args) : undefined}
      status={<Status item={item} />}
      defaultOpen={false}
      forceOpen={r ? !r.ok : false}
    >
      {hasArgs && (
        <pre className="mb-2 max-h-40 overflow-auto whitespace-pre-wrap break-all text-[11px] leading-relaxed text-dim">
          {JSON.stringify(item.args, null, 2)}
        </pre>
      )}
      {r && <Output text={r.content} />}
    </Card>
  );
}

/**
 * `send_message`：这条会话发出去的一封信。
 *
 * 收信方那边看到的是 `PeerTurn`（一张带「打开对方会话」的卡片），发送方这里以前
 * 只有一张普通工具卡 —— 同一件事在两边长得完全不一样，而且在发送方根本看不出这封
 * 信去了哪里、也点不过去。现在两边都摊成一张卡片：正文是发出去的那段话，右上角
 * 一个回跳，按后端附在结果末行的 `目标会话：<id>` 找到对方。
 *
 * 不按地址（`carter-app-79d8`）跳：地址会重名，改名之后也不认识了。
 */
function PeerCard({ item }: { item: ToolItem }) {
  const to = str(item.args, "to") ?? "";
  const body = str(item.args, "message") ?? "";
  const r = item.result;
  const target = r ? /目标会话：(\S+)/.exec(r.content)?.[1] : undefined;
  return (
    <Card
      tone="blue"
      icon={<MessagesSquare size={11} />}
      title={tr("跨会话消息", "Cross-chat message")}
      subtitle={to ? tr(`发给 ${to}`, `To ${to}`) : undefined}
      status={<Status item={item} />}
      defaultOpen
      forceOpen={r ? !r.ok : false}
    >
      {target && (
        <button
          type="button"
          onClick={() => openSession(target)}
          className="mb-1.5 flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] text-dim hover:bg-ink/5 hover:text-ink"
        >
          <MessageSquare size={11} />
          {tr("打开对方会话", "Open the other chat")}
        </button>
      )}
      {body && <div className="whitespace-pre-wrap break-words text-sm text-ink">{body}</div>}
      {r && !r.ok && <ErrorLine text={r.content} />}
    </Card>
  );
}

/** 一行摘要，给卡片标题右边用。 */
function summarize(args: unknown): string {
  try {
    const s = JSON.stringify(args);
    return s.length > 90 ? `${s.slice(0, 90)}…` : s;
  } catch {
    return "";
  }
}

// ---------------------------------------------------------------------------
// 分派
// ---------------------------------------------------------------------------

type CardProps = { item: ToolItem; isLast?: boolean; cwd?: string };

const DISPATCH: Record<string, (p: CardProps) => React.ReactElement> = {
  bash: BashCard,
  task: AgentCard,
  todo_write: TodoCard,
  glob: (p) => <SearchCard {...p} tone="blue" icon={<Folder size={11} />} title="glob" />,
  grep: (p) => <SearchCard {...p} tone="green" icon={<Search size={11} />} title="grep" />,
  cua: CuaCard,
  read_file: ReadCard,
  send_message: PeerCard,
  edit_file: EditCard,
  write_file: (p) => (
    <FileCard {...p} tone="orange" icon={<Pencil size={11} />} title="write_file" render written />
  ),
  save_memory: (p) => (
    <FileCard {...p} tone="pink" icon={<FileText size={11} />} title="save_memory" />
  ),
  skill: (p) => <FileCard {...p} tone="violet" icon={<Wrench size={11} />} title="skill" />,
};

export function ToolCard({ item, isLast, cwd }: CardProps) {
  const Impl = DISPATCH[item.name] ?? GenericCard;
  return <Impl item={item} isLast={isLast} cwd={cwd} />;
}

/** 服务端工具活动（web_search 等）。本地没执行过，长得必须和本地工具不一样。 */
export function ServerCard({ item }: { item: Extract<Item, { kind: "server" }> }) {
  return (
    <div className="rounded-lg border border-dashed border-edge bg-ink/[0.03] px-3 py-2">
      <div className="flex items-center gap-2">
        <Glyph tone="orange">
          <Globe size={11} />
        </Glyph>
        <span className="mono text-xs text-ink">{item.rawType}</span>
        <span className="rounded bg-bubble px-1.5 py-0.5 text-[10px] text-dim">
          {tr("服务端活动", "Server activity")}
        </span>
      </div>
      {item.summary && (
        <div className="mt-1 truncate text-xs text-dim" title={item.summary}>
          {item.summary}
        </div>
      )}
    </div>
  );
}

/** 小图标，给别处复用。 */
export const ToolIcons = { Check, X };
