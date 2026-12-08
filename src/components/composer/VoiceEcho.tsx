// 「刚落地的这句」：语音转写结果插进草稿的那一刻，在上方浮一枚小字幕。
//
// 为什么不是给草稿里的文字做动画：草稿是 `<textarea>`，里面的字没有独立节点，
// 想让某一段淡入就得逐字重建 DOM —— 光标、选区、输入法组合全会被打断。而这段
// 文字真正的住处本来就是草稿，用户需要的是「它什么时候进来的」这个时间感。
//
// 所以用一枚短暂的字幕复述刚进来的一句：淡入 + 2px 落定（沿用聊天正文的
// `carter-bloom`），停留 1.5 s 后淡出。它不拦截点击（`pointer-events-none`），
// 新的一句会替换旧的并重新计时。

import { useEffect, useState } from "react";

/** 停留时长；到点开始淡出（与下面的 duration 对应）。 */
const HOLD_MS = 1500;

export function VoiceEcho({ text }: { text: string }) {
  const [shown, setShown] = useState(true);
  useEffect(() => {
    const id = window.setTimeout(() => setShown(false), HOLD_MS);
    return () => window.clearTimeout(id);
  }, []);

  return (
    <div
      aria-live="polite"
      className={`pointer-events-none absolute -top-9 right-3 z-10 max-w-[80%] truncate rounded-full bg-elevated px-3 py-1 text-[11px] text-dim shadow-soft transition-opacity duration-300 ${
        shown ? "opacity-100" : "opacity-0"
      }`}
    >
      <span className="carter-bloom text-ink">{text}</span>
    </div>
  );
}
