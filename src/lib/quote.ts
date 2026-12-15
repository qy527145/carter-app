// 引用片段：「选中一句 → 右键 → 引用并追问」。
//
// 引用写进消息文本，用标签包起来，而不是另开一个字段 —— 与 `carter-context` 同一条
// 理由：会话文件只有纯文本，重开、重试、分叉、导出拿到的都只是这段文本，只有写进
// 文本，这些路径上才都认得回来。模型看到的是标签里的原文加一句标注它的来历，
// 读起来就是「用户圈了这一段，然后在问它」。
//
// 与 `carter-context` 分开一套标签，是因为语义不同：
//   · 上下文是机器摆进来的材料（任务、目标、文档），正文可能几万字，界面上收成一枚
//     可展开的卡片；
//   · 引用是用户自己圈出来的话，通常一两段，界面上原样显示成一段带竖线的引文。
// 混进同一套解析里，「可删性」「标题从哪来」「折叠到几行」三件事都会打架。

/** 一条引用的标签体，逐字写在消息里。 */
const TAGS = /<\/?carter-quote\b[^>]*>\n?/g;
/** 开头的一枚引文。不带 `g`：只认紧挨着当前位置的那一块。 */
const HEAD = /^<carter-quote\b[^>]*>([\s\S]*?)<\/carter-quote>\s*/;

/** 把一段选中的文字包成引用块。首尾空行去掉 —— 选区常常连着行尾换行。 */
export function formatQuote(text: string): string {
  return `<carter-quote>\n${text.trim()}\n</carter-quote>`;
}

/**
 * 把消息拆成引用块和其余的话。
 *
 * **只在消息开头认引文。** 消息的拼法是固定的：引文在正文前面（有斜杠命令时排在
 * 命令那一行之后，见 `Composer.send`）。按「文本里出现过标签就抽出来」解析，会把
 * 生成的消息里**引用到的**旧原话当成一次真的引用 —— 那种消息是把历史原话原样嵌进
 * 来的，标签只是材料的一部分，不是这条消息本身的形状。
 *
 * 与 `parseContexts` 一样按**位置**切片，而不是 `replace(原文, "")`：同一条消息里
 * 引了同一段话两次时，后者只会删掉第一处，剩下的标签就原样印在气泡里。
 */
export function parseQuotes(text: string): { quotes: string[]; rest: string } {
  // 开头那点空白，以及斜杠命令那一行：命令必须打头，引文只能排在它后面。
  const lead = /^\s*(?:\/[^\n]*\n)?\s*/.exec(text)?.[0].length ?? 0;
  const quotes: string[] = [];
  let cut = lead;
  for (;;) {
    const m = HEAD.exec(text.slice(cut));
    if (!m) break;
    quotes.push(m[1].trim());
    cut += m[0].length;
  }
  if (quotes.length === 0) return { quotes, rest: text };
  return { quotes, rest: (text.slice(0, lead) + text.slice(cut)).trim() };
}

/** 去掉标签、留下引文正文：复制出去给人读，或搜索片段里用。 */
export function stripQuoteTags(text: string): string {
  return text.replace(TAGS, "").trim();
}

/**
 * 引文的一行摘要：刻度轨的悬停提示、排队条这种只放得下一行的地方。
 *
 * 空白压成一个空格 —— 选区常常跨行，原样塞进 `title` 会在提示的第一行就断掉。
 */
export function quotePreview(text: string, max = 60): string {
  const flat = stripQuoteTags(text).replace(/\s+/g, " ").trim();
  return flat.length > max ? `${flat.slice(0, max)}…` : flat;
}
