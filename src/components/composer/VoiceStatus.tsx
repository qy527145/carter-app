// 录音 / 收尾的状态条，挂在输入框下那一行的左侧。
//
// 回答的是录音时用户最想知道的三件事：**在听吗、录了多久、转出什么了**。
// 之前这三件都没有 —— 只有一个变红的麦克风，用户只能猜。
//
// 时长从绝对开始时刻推导（不是累加计时器）：切走再回来、输入框重挂载，
// 数字都不会从 0 重数。

import { LoaderCircle } from "lucide-react";
import { useEffect, useState } from "react";

import { useT } from "../../lib/i18n";

export type VoicePhase = "recording" | "finishing";

function clock(ms: number): string {
  const secs = Math.max(0, Math.floor(ms / 1000));
  return `${Math.floor(secs / 60)}:${String(secs % 60).padStart(2, "0")}`;
}

export function VoiceStatus({
  phase,
  startedAt,
  chars,
}: {
  phase: VoicePhase;
  /** 开始录音的时刻（epoch ms）。 */
  startedAt: number;
  /** 这段录音里已经转写出来的字数。 */
  chars: number;
}) {
  const t = useT();
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    // 半秒一跳就够了：秒数不会因此错位，重渲染却少一半。
    const id = window.setInterval(() => setNow(Date.now()), 500);
    return () => window.clearInterval(id);
  }, []);

  if (phase === "finishing") {
    return (
      <span className="carter-enter inline-flex min-w-0 items-center gap-1.5 text-[11px] text-dim">
        <LoaderCircle size={11} className="animate-spin" />
        {t("voice.status.finishing")}
      </span>
    );
  }

  return (
    <span
      className="carter-enter inline-flex min-w-0 items-center gap-1.5 text-[11px] text-dim"
      // 状态会自己变化，读屏不必逐秒播报；关键信息是「正在听」。
      role="status"
    >
      <span className="carter-live size-1.5 shrink-0 rounded-full bg-[var(--danger)]" />
      <span className="shrink-0 text-ink">{t("voice.status.listening")}</span>
      <span className="shrink-0 tabular-nums">{clock(now - startedAt)}</span>
      {chars > 0 && <span className="truncate">{t("voice.status.transcribed", { n: chars })}</span>}
      <span className="hidden shrink-0 text-dim/70 sm:inline">{t("voice.status.tapToStop")}</span>
    </span>
  );
}
