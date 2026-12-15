// 长文 Markdown：汇报详情、简报、个人档案的正文。
//
// 为什么和对话正文（`chat/fragments.tsx`）分开：对话正文要按会话 cwd 解析图片、
// 本地链接，还要把 html / svg 代码块换成沙箱预览 —— 那些都需要一个会话上下文。
// 这里只有一段纯文本，组件能少一个就少一个：链接交给系统浏览器，代码块给一个
// 语言标签和复制按钮，表格套一层横向滚动容器。
//
// 排版不在这里，在 `index.css` 的 `.carter-md`：对话正文、更新说明和这里共用同一套。

import { openUrl } from "@tauri-apps/plugin-opener";
import { Check, Copy } from "lucide-react";
import { type ComponentProps, type ReactNode, useCallback, useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { copyText } from "../lib/clipboard";
import { tr } from "../lib/i18nContext";

/** 把 react-markdown 给的那棵子节点树摊回纯文本（复制、判断语言都要用）。 */
function textOf(node: ReactNode): string {
  if (node === null || node === undefined || typeof node === "boolean") return "";
  if (typeof node === "string" || typeof node === "number") return String(node);
  if (Array.isArray(node)) return node.map(textOf).join("");
  if (typeof node === "object" && "props" in node) {
    return textOf((node as { props?: { children?: ReactNode } }).props?.children);
  }
  return "";
}

/**
 * 链接：交给系统浏览器。
 *
 * webview 里直接跳转会把整个应用换成一个网页，`target="_blank"` 在打包后的
 * `tauri://localhost` 下也不保证有窗口可开，所以显式走 opener。
 */
function Anchor({ href, children }: ComponentProps<"a">) {
  return (
    <a
      href={href}
      onClick={(e) => {
        e.preventDefault();
        if (href) void openUrl(href).catch(() => {});
      }}
    >
      {children}
    </a>
  );
}

/**
 * 表格：外面套一层滚动容器。
 *
 * 之前直接在 `table` 上写 `display: block; overflow-x: auto`，那会把表格盒从
 * table 改成 block，列宽不再按内容分配 —— 长中文列和短代码列一起被压成差不多的
 * 宽度，`bun workspaces` 这种就会在中间断词。外层滚动 + 正常的 table 布局才对。
 */
function Table({ children }: { children?: ReactNode }) {
  return (
    <div className="carter-table">
      <table>{children}</table>
    </div>
  );
}

/** 对话正文也套这一层：表格样式全站只有一份，滚动行为也该只有一份。 */
export const MarkdownTable = Table;

/**
 * 代码块：一条语言标签 + 一个复制按钮。
 *
 * 只做「这一段是什么」和「拿走」两件事，不加行号 —— 汇报里的代码片段通常不到
 * 十行，行号只会让复制出去的内容多出噪音。
 */
function CodeBlock({ children }: { children?: ReactNode }) {
  const [copied, setCopied] = useState(false);
  const el = children as { props?: { className?: string; children?: ReactNode } } | null;
  const lang = /language-([\w-]+)/.exec(el?.props?.className ?? "")?.[1]?.toLowerCase();
  const source = textOf(el?.props?.children).replace(/\n$/, "");

  const copy = useCallback(async () => {
    if (await copyText(source, null)) {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    }
  }, [source]);

  return (
    <div className="carter-codeblock">
      <div className="carter-codeblock-head">
        <span className="carter-codeblock-lang">{lang || "text"}</span>
        <button
          type="button"
          onClick={() => void copy()}
          className="carter-codeblock-copy"
          aria-label={tr("复制代码", "Copy code")}
        >
          {copied ? <Check size={11} strokeWidth={2.5} /> : <Copy size={11} />}
          <span>{copied ? tr("已复制", "Copied") : tr("复制", "Copy")}</span>
        </button>
      </div>
      <pre>{children}</pre>
    </div>
  );
}

const COMPONENTS = { a: Anchor, table: Table, pre: CodeBlock };

/**
 * 一段 Markdown。
 *
 * `className` 只加在容器上 —— 字号由调用处决定（弹窗里 14px，档案页同档），
 * 其余排版跟着 `.carter-md` 的相对值走。
 */
export function Markdown({ text, className = "" }: { text: string; className?: string }) {
  return (
    <div className={`carter-md text-sm text-ink ${className}`}>
      <ReactMarkdown remarkPlugins={[remarkGfm]} components={COMPONENTS}>
        {text}
      </ReactMarkdown>
    </div>
  );
}

/** 旧名字。汇报卡片、档案页、工单详情都用这一处。 */
export function MarkdownBlock({ text }: { text: string }) {
  return <Markdown text={text} />;
}
