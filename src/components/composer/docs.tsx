// 输入框上的文档附件：一份已识别的 PDF / Word / PPT / 图片。
//
// 文档与图片的差别决定了它们长得不一样：图片是缩略图（认得出是哪张），文档是
// 一行带页数的标签（认得出是哪份、有多少页）。正文不进输入框 —— 十万字的合同
// 塞进 textarea 只会让打字变卡，而它本来也不需要被编辑。

import { FileText, X } from "lucide-react";
import { useT } from "../../lib/i18n";

export type DocChip = {
  name: string;
  text: string;
  pages: number;
  /** 因输出上限被截断的页数。 */
  incomplete: number;
};

export function DocChips({
  docs,
  onRemove,
}: {
  docs: DocChip[];
  onRemove: (index: number) => void;
}) {
  const t = useT();
  if (docs.length === 0) return null;
  return (
    <div className="flex flex-wrap gap-2 px-3.5 pt-3">
      {docs.map((d, i) => (
        <div
          // biome-ignore lint/suspicious/noArrayIndexKey: 同一份文件可以被选多次，名字不唯一
          key={`${d.name}-${i}`}
          className="group flex max-w-full items-center gap-2 rounded-lg border border-edge bg-base px-2.5 py-1.5"
          title={d.incomplete > 0 ? t("composer.docIncomplete", { n: d.incomplete }) : d.name}
        >
          <FileText size={14} className="shrink-0 text-tone-blue" />
          <span className="min-w-0 truncate text-xs text-ink">{d.name}</span>
          <span className="shrink-0 text-[11px] tabular-nums text-dim">
            {t("composer.docPages", { n: d.pages })}
          </span>
          {d.incomplete > 0 && (
            <span className="shrink-0 rounded bg-tone-orange-soft px-1.5 py-0.5 text-[10px] text-tone-orange">
              {t("composer.docPartial")}
            </span>
          )}
          <button
            type="button"
            onClick={() => onRemove(i)}
            title={t("img.remove")}
            className="shrink-0 rounded p-0.5 text-dim opacity-0 transition-opacity hover:bg-ink/5 hover:text-ink group-hover:opacity-100"
          >
            <X size={12} />
          </button>
        </div>
      ))}
    </div>
  );
}
