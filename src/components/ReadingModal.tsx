// 「读一篇东西」的弹窗：档案的正文、一份汇报的详情都走这里。
//
// 为什么单独一个组件而不是各处手拼 Modal：这几处要的是同一套阅读规格 ——
// 780 宽、正文 46em 居中、字号 14px。之前档案在列表里就地展开、汇报详情用 680 的
// 通用弹窗，表格和代码在两边被压得不成样子，调一次要改两处。
//
// 只负责排版，不负责取数据：`loading` 由调用方给，读失败也用 `empty` 那句兜住。

import type { ReactNode } from "react";
import { Markdown } from "./Markdown";
import { Modal } from "./ui/Panel";

export function ReadingModal({
  title,
  meta,
  text,
  onClose,
  loading = false,
  empty,
  footer,
}: {
  title: string;
  /** 标题下面那一行小字：路径、字数、时间之类。 */
  meta?: ReactNode;
  text: string;
  onClose: () => void;
  loading?: boolean;
  /** 读出来是空的时候显示什么。 */
  empty?: string;
  /** 弹窗底部的操作（「在工单里打开」之类）。 */
  footer?: ReactNode;
}) {
  return (
    <Modal title={title} onClose={onClose} width={780} footer={footer}>
      <div className="mx-auto max-w-[46em] pb-2">
        {meta && (
          <div className="mb-4 flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-dim">
            {meta}
          </div>
        )}
        {loading ? (
          <div className="space-y-2.5 motion-safe:animate-pulse" aria-busy="true">
            <div className="h-3.5 w-1/3 rounded bg-ink/10" />
            <div className="h-3 w-full rounded bg-ink/[0.06]" />
            <div className="h-3 w-11/12 rounded bg-ink/[0.06]" />
            <div className="h-3 w-5/6 rounded bg-ink/[0.06]" />
          </div>
        ) : text.trim() === "" ? (
          <span className="text-[12px] text-dim">{empty}</span>
        ) : (
          <Markdown text={text} />
        )}
      </div>
    </Modal>
  );
}
