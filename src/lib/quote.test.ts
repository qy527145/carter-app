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
    const text = `${formatQuote("重复")}\n中间\n${formatQuote("重复")}`;
    const { quotes, rest } = parseQuotes(text);
    expect(quotes).toEqual(["重复", "重复"]);
    expect(rest).toBe("中间");
  });

  test("引用夹在句子中间时不被吞掉", () => {
    const text = `开头\n${formatQuote("引文")}\n结尾`;
    expect(parseQuotes(text)).toEqual({ quotes: ["引文"], rest: "开头\n\n结尾" });
  });

  test("未闭合的标签当作普通文字留下", () => {
    const text = "他说 <carter-quote> 但没写完";
    expect(parseQuotes(text)).toEqual({ quotes: [], rest: text });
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
