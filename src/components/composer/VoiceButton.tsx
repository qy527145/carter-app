// 语音按钮：录音时光晕跟着**真实话筒电平**呼吸。
//
// 为什么要有这个光晕：录音是个「没有画面」的状态 —— 用户只能凭一个小红点判断
// 麦克风到底在不在听。光晕由 RMS 驱动，说话就胀、停下就缩，用户不用怀疑。
//
// 电平每帧写一次样式，**不进 React state**：60fps 的 setState 会把整个输入框
// 重渲染一遍，而这个输入框挂着消息列表、模型选择器和菜单。
//
// 只动 `transform` 与 `opacity`（合成器属性）；`prefers-reduced-motion` 下
// 不跑循环，保留一层静态底色说明「在录」。

import { LoaderCircle, Mic } from "lucide-react";
import { useEffect, useRef } from "react";

type Props = {
  recording: boolean;
  transcribing: boolean;
  /** 最近一帧的 RMS（0~1），录音期间每帧读一次。 */
  getLevel: () => number;
  onClick: () => void;
  /** 无障碍名称：图标按钮没有文字，必须有。 */
  label: string;
};

export function VoiceButton({ recording, transcribing, getLevel, onClick, label }: Props) {
  const haloRef = useRef<HTMLSpanElement>(null);

  useEffect(() => {
    const el = haloRef.current;
    if (!el) return;
    if (!recording) {
      el.style.transform = "scale(1)";
      el.style.opacity = "0";
      el.style.willChange = "";
      return;
    }
    // 减弱动效：留一层静态底，不跑逐帧循环。
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      el.style.opacity = "0.28";
      return;
    }
    let raf = 0;
    let smooth = 0;
    el.style.willChange = "transform, opacity";
    const tick = () => {
      // 说话时 RMS 通常在 0.02~0.15：放大 6 倍再平滑，避免整块红在抖。
      const target = Math.min(1, getLevel() * 6);
      smooth += (target - smooth) * 0.2;
      el.style.transform = `scale(${1 + smooth * 0.5})`;
      el.style.opacity = String(0.1 + smooth * 0.32);
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => {
      cancelAnimationFrame(raf);
      el.style.willChange = "";
    };
  }, [recording, getLevel]);

  return (
    <button
      type="button"
      onClick={onClick}
      // 录音期间必须可点（点它就是停录）；只有收尾转写时才禁用。
      disabled={!recording && transcribing}
      aria-label={label}
      aria-pressed={recording}
      title={label}
      className={`carter-press relative grid size-8 place-items-center rounded-full transition-colors disabled:opacity-40 ${
        recording ? "bg-[var(--danger)] text-white" : "text-dim hover:bg-ink/5 hover:text-ink"
      }`}
    >
      {recording && (
        <span
          ref={haloRef}
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 rounded-full bg-[var(--danger)] opacity-0"
        />
      )}
      {!recording && transcribing ? (
        <LoaderCircle size={14} className="animate-spin" />
      ) : (
        <Mic size={14} className="relative" />
      )}
    </button>
  );
}
