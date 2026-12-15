import { describe, expect, test } from "bun:test";

import { formatQuote, parseQuotes, quotePreview, stripQuoteTags } from "./quote";

describe("formatQuote", () => {
  test("包成标签，首尾空白去掉", () => {
    expect(formatQuote("  这句话很重要 \n")).toBe("<carter-quote>\n这句话很重要\n</carter-quote>");
  });

  test("多行原样保留（选区常常跨行）", () => {
    expect(formatQuote("第一行\n第二行")).toBe("<carter-quote>\n第一行\n第二行\n</carter-quote>");
  });
});

describe("parseQuotes", () => {
  test("没有引用时原样返回", () => {
    const text = "普通的一句话";
    expect(parseQuotes(text)).toEqual({ quotes: [], rest: text });
  });

  test("引文与其余的话分开", () => {
    const text = "<carter-quote>\n选中的片段\n</carter-quote>\n\n为什么这么说？";
    expect(parseQuotes(text)).toEqual({ quotes: ["选中的片段"], rest: "为什么这么说？" });
  });

  test("只有引用时 rest 为空", () => {
    expect(parseQuotes(formatQuote("只引了一句")).rest).toBe("");
  });

  test("多段引用按出现顺序返回", () => {
    const text = `${formatQuote("甲")}\n${formatQuote("乙")}\n追问`;
    expect(parseQuotes(text)).toEqual({ quotes: ["甲", "乙"], rest: "追问" });
  });

  test("同一段话引两次不会丢第二处（按位置切，不按内容替换）", () => {
    const text = `${formatQuote("重复")}\n${formatQuote("重复")}\n问一句`;
    const { quotes, rest } = parseQuotes(text);
    expect(quotes).toEqual(["重复", "重复"]);
    expect(rest).toBe("问一句");
  });

  test("未闭合的标签当作普通文字留下", () => {
    const text = "他说 <carter-quote> 但没写完";
    expect(parseQuotes(text)).toEqual({ quotes: [], rest: text });
  });

  test("斜杠命令打头时，引文排在命令行后面", () => {
    // `Composer.send` 的拼法：命令必须打头，引文只能紧跟在后。
    const text = `/goal 把这个做完\n${formatQuote("选中的那段")}\n细节在这里`;
    const { quotes, rest } = parseQuotes(text);
    expect(quotes).toEqual(["选中的那段"]);
    expect(rest).toBe("/goal 把这个做完\n细节在这里");
  });

  test("埋在正文中间的引文是原文，不是一次引用", () => {
    // 这条以前是「夹在句子中间也要认出来」。改了：生成的消息会把历史原话原样嵌进来
    // （「从历史初始化」的任务书就是一串历史摘录），那种消息里的标签是材料的一部分，
    // 不是这条消息本身的形状 —— 认成引文的话，消息顶上会凭空多出一段谁也没引过的话。
    const text =
      "### 会话 abc（2026-11-01）\n<carter-quote>\n旧的一段话\n</carter-quote>\n- 后面还有";
    const { quotes, rest } = parseQuotes(text);
    expect(quotes).toEqual([]);
    expect(rest).toBe(text);
  });
});

describe("stripQuoteTags", () => {
  test("去掉标签留下引文正文", () => {
    expect(stripQuoteTags(formatQuote("一句话"))).toBe("一句话");
  });

  test("没有标签时不变", () => {
    expect(stripQuoteTags("  一句话  ")).toBe("一句话");
  });
});

describe("quotePreview", () => {
  test("跨行的选区压成一行", () => {
    expect(quotePreview("第一行\n  第二行\t第三行")).toBe("第一行 第二行 第三行");
  });

  test("超长截断并加省略号", () => {
    const out = quotePreview("一".repeat(80), 60);
    expect(out).toHaveLength(61);
    expect(out.endsWith("…")).toBe(true);
  });

  test("正好等于上限时不加省略号", () => {
    expect(quotePreview("一二三", 3)).toBe("一二三");
  });

  test("空引用返回空串", () => {
    expect(quotePreview(formatQuote(""))).toBe("");
  });
});
