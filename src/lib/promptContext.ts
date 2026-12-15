// 预制上下文：「交给卡特」这类操作带的一大段说明，人只需要看到一枚小卡片。
//
// 它存在消息文本里，而不是另开字段：会话文件只有纯文本，重开、重试、分叉拿到的都是
// 这段文本，只有写进文本才能在这些路径上都认得回来。模型看到的就是标签里的正文。
//
// ## 为什么是**一组**而不是一张
//
// 「我的任务」里挑几件事一起交给卡特，是最自然的用法：同一个目标下拆出来的几件事，
// 本来就该一起说。早期实现只认第一块标签（`/…/` 不带 `g`），于是界面上只能挂一张卡，
// 多选被悄悄折成单选。现在解析、格式化、摘要都按数组走，界面上的卡片也排成一列。

import { tr } from "./i18nContext";

export type PromptContextKind = "task" | "goal" | "board" | "doc";

export type PromptContext = {
  kind: PromptContextKind;
  title: string;
  body: string;
  /**
   * 稳定标识（任务 id）。
   *
   * 有了它，「这张卡片在不在输入框里」就能按 id 判断，而不是按正文比较 ——
   * 待办的正文里带着「当前状态」这类随时会变的东西，任务一被标成进行中，
   * 按正文算的勾选就悄悄对不上了：卡片还在输入框里，勾却掉了。
   *
   * 它要写进标签：卡片有不少路径是先变成文本、再解析回来的（看板上的「交给卡特」、
   * 分叉带回来的原话）。只留在内存里的话，这些路径上的卡片就没了身份，
   * 待办条认不出它，再勾一下就摆进第二张一样的。
   */
  ref?: string;
};

/** 标签体。属性顺序不固定（模型或旧版本可能写反），逐个取而不是一条正则吃掉。 */
const BLOCK_SRC = "<carter-context\\b([^>]*)>([\\s\\S]*?)<\\/carter-context>";
const BLOCKS = new RegExp(BLOCK_SRC, "g");
const TAGS = /<\/?carter-context\b[^>]*>\n?/g;
const ATTR = (attrs: string, name: string): string | null => {
  const m = new RegExp(`\\b${name}="([^"]*)"`).exec(attrs);
  return m ? unescapeAttr(m[1]) : null;
};

export const CONTEXT_LABEL: Record<PromptContextKind, string> = {
  task: tr("任务", "Task"),
  goal: tr("目标", "Goal"),
  board: tr("看板", "Board"),
  // 识别后的文档。标签里放的是文件原文，所以标题用文件名、正文是一页页的文字。
  doc: tr("文档", "Document"),
};

/**
 * 同一张卡片的身份。
 *
 * 有 `ref` 就用它 —— 任务正文里的状态、受阻原因都会变，按正文算身份的话，
 * 任务一推进，输入框里那张卡就和列表里的这条对不上了。没有 `ref` 的
 * （目标、看板，以及旧版本写下的消息）才退回按内容比。
 */
export function contextKey(c: PromptContext): string {
  if (c.ref) return `${c.kind}\u0000${c.ref}`;
  return `${c.kind}\u0000${c.title}\u0000${c.body}`;
}

function escapeAttr(s: string): string {
  return s
    .replace(/&/g, "&amp;")
    .replace(/"/g, "&quot;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/\n/g, " ");
}

function unescapeAttr(s: string): string {
  return s
    .replace(/&gt;/g, ">")
    .replace(/&lt;/g, "<")
    .replace(/&quot;/g, '"')
    .replace(/&amp;/g, "&");
}

export function formatContext(c: PromptContext): string {
  const ref = c.ref ? ` ref="${escapeAttr(c.ref)}"` : "";
  return `<carter-context kind="${c.kind}"${ref} title="${escapeAttr(c.title)}">\n${c.body}\n</carter-context>`;
}

/**
 * 一条消息里，卡片之后还允许出现的东西：空行和图片引用（`[img:…]`）。
 *
 * 图片是消息拼装里排在卡片后面的最后一截（见 `Composer.send`），所以卡片和它
 * 之间那点空档不该把卡片判成正文。
 */
const IMG_REF = /\[img:[^\]]*\]/g;
function onlyTail(s: string): boolean {
  return s.replace(IMG_REF, "").trim() === "";
}

/**
 * 把文本拆成上下文卡片和其余的话。
 *
 * 卡片可以有好几张，顺序就是摆进输入框的顺序 —— 一起交给卡特时，先后本身就是
 * 用户表达的意思。没有上下文时 `rest` 原样返回。
 *
 * **只在消息尾部认卡片。** 「文本里出现过 `<carter-context>` 就当卡片」撑不住：
 * 生成的消息会把以前的用户原话原样嵌进来（「从历史初始化」的任务书里就是一串
 * 历史摘录），而那段原话里可能正躺着一枚卡片 —— 于是任务书的消息顶上凭空多出
 * 一张「新建目标」，可谁也没建过那个目标。标签是给模型看的材料，不是「这条消息
 * 里一定有卡片」的凭据。
 *
 * 输入框摆进去的卡片一定落在尾部：消息的拼法是固定的 ——
 * `[斜杠命令?] [引文] 正文 [卡片] [文档] [图片引用]`。所以只有「标签之后除了
 * 空行和图片引用再没有别的字」的那一串才是卡片；中间的标签一律当原文留着。
 */
export function parseContexts(text: string): { contexts: PromptContext[]; rest: string } {
  // 从后往前收：一条卡片之后只能有空行和图片引用，否则它和它前面的一串都是正文。
  const kept: { at: number; end: number; ctx: PromptContext }[] = [];
  let cut = text.length;
  const all = [...text.matchAll(BLOCKS)];
  for (let i = all.length - 1; i >= 0; i--) {
    const m = all[i];
    const at = m.index ?? 0;
    const end = at + m[0].length;
    if (!onlyTail(text.slice(end, cut))) break;
    cut = at;
    const kind = ATTR(m[1], "kind");
    // 认不出的种类不算卡片（正文里原样留着），但它夹在中间也不该打断后面那一串。
    if (kind !== "task" && kind !== "goal" && kind !== "board") continue;
    const ref = ATTR(m[1], "ref");
    kept.unshift({
      at,
      end,
      ctx: {
        kind,
        title: ATTR(m[1], "title") ?? "",
        body: m[2].trim(),
        ...(ref ? { ref } : {}),
      },
    });
  }
  if (kept.length === 0) return { contexts: [], rest: text };
  // 按**位置**切掉，而不是 `replace(原文, "")`：后者遇到两张一模一样的卡片时
  // 只会删掉第一处，剩下那张留在正文里，屏幕上就多了一段谁也读不懂的标签。
  let rest = "";
  let cursor = 0;
  for (const k of kept) {
    rest += text.slice(cursor, k.at);
    cursor = k.end;
  }
  rest += text.slice(cursor);
  return { contexts: kept.map((k) => k.ctx), rest: rest.trim() };
}

/** 去掉标签、留下正文：复制出去给人读，或搜索片段里用。 */
export function stripContextTags(text: string): string {
  return text.replace(TAGS, "");
}

/** 一行摘要：排队条、飞行中的卡片这类只放得下一行的地方。 */
export function contextSummary(text: string): string {
  const { contexts, rest } = parseContexts(text);
  const line = rest.split("\n")[0];
  if (contexts.length === 0) return line;
  const head =
    contexts.length === 1
      ? `${CONTEXT_LABEL[contexts[0].kind]} · ${contexts[0].title}`
      : `${contexts.length} 项 · ${contexts[0].title}`;
  return `${head}${line ? `  ${line}` : ""}`;
}
