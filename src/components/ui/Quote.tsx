// 引用片段：输入框上方是可删的引文卡，用户气泡里是只读的引文块 —— 同一个样子。
//
// 不做成「带引号的普通文字」：引文和用户自己的话在视觉上必须一眼分得开 —— 引文是他
// 从上面的回答里圈出来的，不是他这轮想说的新内容。左侧那道竖线就是这条边界，和
// 「跨会话来信」卡片里压竖线的用法是同一个意思。
//
// 颜色只用 `--text-dim` 与一层 5% 的墨：两种底色（输入框 elevated、气泡 bubble）
// 上都要成立，叠一层不透明度比写死某个底色稳。

import { Quote, X } from "lucide-react";
import { useId } from "react";

import { useT } from "../../lib/i18n";

export function QuoteBlock({
  text,
  onRemove,
  lines = 0,
}: {
  text: string;
  /** 给了才显示移除按钮：发出去的那段引文不能再改。 */
  onRemove?: () => void;
  /** 收起时最多显示几行。0 = 全展开（气泡里交给整条消息的折叠去管）。 */
  lines?: number;
}) {
  const t = useT();
  const id = useId();
  if (!text.trim()) return null;
  return (
    <div className="flex min-w-0 gap-2 rounded-md bg-ink/[0.05] py-1.5 pl-2 pr-1.5">
      <span aria-hidden className="w-0.5 shrink-0 rounded-full bg-ink/25" />
      <div className="min-w-0 flex-1">
        <div className="mb-0.5 flex items-center gap-1 text-[10px] font-medium tracking-wide text-dim/90">
          <Quote size={9} className="shrink-0" />
          <span id={id}>{t("turn.quoted")}</span>
        </div>
        <div
          // `title` 兜住被截断的那部分：输入框里的引文卡只占几行，而用户要能确认
          // 圈对没有 —— 悬停一下看到全文，比点开再收起省一步。
          title={lines > 0 ? text : undefined}
          className={`whitespace-pre-wrap break-words text-[12.5px] leading-relaxed text-dim ${
            lines > 0 ? "overflow-hidden" : ""
          }`}
          style={
            lines > 0
              ? {
                  display: "-webkit-box",
                  WebkitBoxOrient: "vertical",
                  WebkitLineClamp: lines,
                }
              : undefined
          }
        >
          {text}
        </div>
      </div>
      {onRemove && (
        <button
          type="button"
          onClick={onRemove}
          title={t("turn.quoteRemove")}
          aria-label={t("turn.quoteRemove")}
          className="carter-press mt-0.5 size-5 shrink-0 rounded text-dim transition-colors hover:bg-ink/10 hover:text-ink"
        >
          <X size={12} className="mx-auto" />
        </button>
      )}
    </div>
  );
}
