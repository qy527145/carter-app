// 输入框里的图片：附件缩略图、历史消息里的图片还原、行内小图。
//
import { ImagePlus, X } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { readImage } from "../../lib/api";
import { useT } from "../../lib/i18n";

// 从 `Composer.tsx` 拆出来 —— 它们只认 `[img:hash.ext]` 与图片库，不读输入框
// 的草稿与光标；混在输入框里时改缩略图的悬停态要先找到一千行里的这一小段。

export function Thumb({ token, onRemove }: { token: string; onRemove: () => void }) {
  const t = useT();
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
        <img src={url} alt={t("img.pasted")} className="size-full object-cover" />
      ) : (
        <div className="flex size-full items-center justify-center">
          <ImagePlus size={14} className="text-dim" />
        </div>
      )}
      <button
        onClick={onRemove}
        title={t("img.remove")}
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
  const t = useT();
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
        {t("img.unreadable", { token })}
      </span>
    );
  }
  return (
    <img
      src={url}
      alt={t("img.pasted")}
      className="my-1.5 block max-h-64 max-w-full rounded-lg object-contain"
    />
  );
}
