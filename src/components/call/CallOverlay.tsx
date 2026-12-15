// 语音通话：半双工的对讲机式对话。
//
// ## 它是什么，不是什么
//
// 「打电话」的真实手感需要全双工：说话时对方在听、可以随时打断、没有停顿感。
// 做不到的根子是转写——服务端一次收一整段音频，没有增量结果，所以必须等你停下、
// 切句、传完、等文字回来，才能开始想。这条链路上每一环都是串行的（见 README 的
// 语音一节）。所以这里是**半双工**：
//
//   听（麦克风开）→ 想（麦克风关）→ 说（麦克风关）→ 听
//
// 它不会假装成电话。界面上写着这条约束，用户知道要等一个来回。
//
// ## 为什么说话时要关麦
//
// 不关就会把自己的声音收回去：TTS 从扬声器出来，麦克风接住，转写成文字再发给
// 模型，模型回一句「你刚才说什么」。要真正解决得做回声消除（远端信号从近端里
// 减掉），那是另一档工程量；半双工用「关麦」换掉它，代价是用户不能像打电话那样
// 直接插话 —— 想打断就点「打断」。
//
// ## 与对话列表的关系
//
// 通话**不另开一条会话**：它接着说当前这条。所以聊到一半退出通话，历史还在，
// 可以接着打字；反过来也一样。

import { Loader2, Mic, MicOff, PhoneOff, Radio, Square } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { transcribeAudio } from "../../lib/api";
import { useT } from "../../lib/i18n";
import * as ops from "../../lib/sessionOps";
import { toastError } from "../../lib/toast";
import { bytesToBase64 } from "../../lib/voice/audio";
import { type Recorder, startRecording } from "../../lib/voice/recorder";
import {
  beginStream,
  cancelStream,
  endStream,
  feedStream,
  waitForSettle,
} from "../../lib/voice/speak";
import { useStore } from "../../store";
import { Modal } from "../ui/Panel";

type Phase = "idle" | "listening" | "thinking" | "speaking";

/** 一轮回答最多等多久（含工具调用）。超时就回到「听」，不让界面一直转。 */
const TURN_TIMEOUT_MS = 120_000;

/** 读 store 里「这一轮之后」的助手正文。 */
function answerSince(start: number): string {
  const turns = useStore.getState().turns.slice(start);
  const parts: string[] = [];
  for (const t of turns) {
    if (t.role !== "assistant") continue;
    for (const item of t.items) if (item.kind === "text") parts.push(item.text);
  }
  return parts.join("\n\n");
}

/**
 * 去掉围栏代码块。
 *
 * 朗读一段代码没有意义，而在流式场景里逐个分句判断围栏状态很容易错位，所以
 * 这里对**累积全文**重算一遍（正文不长，每次几十微秒），调用方只关心过滤后的增量。
 */
function stripFences(text: string): string {
  const out: string[] = [];
  let fence: string | null = null;
  for (const line of text.split("\n")) {
    const trimmed = line.trimStart();
    if (fence !== null) {
      if (trimmed.startsWith(fence)) fence = null;
      continue;
    }
    if (trimmed.startsWith("```") || trimmed.startsWith("~~~")) {
      fence = trimmed.slice(0, 3);
      continue;
    }
    out.push(line);
  }
  return out.join("\n");
}

/** 最后一个句末标点的位置（含）。没有就返回 -1。 */
function lastBreak(text: string): number {
  for (let i = text.length - 1; i >= 0; i--) {
    if ("。！？!?\n；;".includes(text[i])) return i;
  }
  return -1;
}

export function CallOverlay({ onClose }: { onClose: () => void }) {
  const t = useT();
  const sessionId = useStore((s) => s.sessionId);
  const [phase, setPhase] = useState<Phase>("idle");
  const [heard, setHeard] = useState("");
  const [answer, setAnswer] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [level, setLevel] = useState(0);

  const recorder = useRef<Recorder | null>(null);
  const busy = useRef(false);
  const alive = useRef(true);
  const streamId = useRef<string | null>(null);
  const phaseRef = useRef<Phase>("idle");
  phaseRef.current = phase;
  /**
   * 第几轮。用户点「打断」或挂断时自增，旧的那一轮在下一个检查点自行退出 ——
   * 否则被打断的循环还会在收尾时把阶段改回「正在听」、把新的一轮搅乱。
   */
  const turnGen = useRef(0);
  /** 正在申请麦克风。异步建立录音器时挡住第二次调用。 */
  const starting = useRef(false);

  // 电平：录音时按帧读 `Recorder.level`，球体跟着呼吸。
  useEffect(() => {
    if (phase !== "listening") {
      setLevel(0);
      return;
    }
    let raf = 0;
    const tick = () => {
      setLevel(recorder.current?.level ?? 0);
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [phase]);

  const stopMic = useCallback(async () => {
    const rec = recorder.current;
    recorder.current = null;
    // 用 `cancel` 而不是 `await rec.stop()`：`stop()` 会等「所有分段回调跑完」，
    // 而我们正是从某个回调里调它的（转写完 → 发消息 → 关麦），等自己就是死锁。
    // 代价只是丢掉还没切出来的半句 —— 用户已经停顿过，那半句本来也没说完。
    rec?.cancel();
  }, []);

  /**
   * 处理一句转写。
   *
   * 这一段里麦克风是关着的：`stopMic` 在发消息之前就把录音停了，回到「听」时
   * 才重新开。半双工的代价都在这里。
   */
  const runTurn = useCallback(
    async (text: string) => {
      if (!sessionId || busy.current) return;
      busy.current = true;
      const gen = ++turnGen.current;
      try {
        await stopMic();
        setPhase("thinking");

        const before = useStore.getState().turns.length;
        await ops.send(sessionId, text);

        // 等这一轮真正开始：`send` 只是把命令投出去，`turns` 还没长。
        const startedAt = Date.now();
        while (alive.current && turnGen.current === gen) {
          const s = useStore.getState();
          if (s.turns.length > before || s.streaming) break;
          if (Date.now() - startedAt > 5_000) break;
          await sleep(80);
        }

        const id = `call-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
        streamId.current = id;
        let opened = false;
        let fed = 0;
        let shown = "";

        while (alive.current && turnGen.current === gen) {
          const full = answerSince(before);
          const spoken = stripFences(full);
          const pending = spoken.slice(fed);
          const cut = lastBreak(pending);
          if (cut >= 0) {
            const piece = pending.slice(0, cut + 1);
            if (piece.trim()) {
              if (!opened) {
                opened = true;
                setPhase("speaking");
                await beginStream(id);
              }
              if (alive.current) feedStream(id, piece);
            }
            fed += cut + 1;
          }
          if (full !== shown) {
            shown = full;
            setAnswer(full);
          }

          const s = useStore.getState();
          if (!s.streaming && s.turns.length > before) {
            // 收尾：把剩下的半句喂进去，然后等它说完。
            const rest = spoken.slice(fed);
            if (rest.trim()) {
              if (!opened) {
                opened = true;
                setPhase("speaking");
                await beginStream(id);
              }
              if (alive.current) feedStream(id, rest);
            }
            if (opened) {
              endStream(id);
              await waitForSettle(id);
            }
            break;
          }
          if (Date.now() - startedAt > TURN_TIMEOUT_MS) break;
          await sleep(120);
        }
      } catch (e) {
        if (alive.current) {
          setError(String(e));
          toastError(e);
        }
      } finally {
        // 被打断的那一轮不碰状态：新的一轮已经接管了阶段与麦克风。
        if (alive.current && turnGen.current === gen) {
          streamId.current = null;
          busy.current = false;
          setPhase("listening");
          await startMicRef.current?.();
        }
      }
    },
    [sessionId, stopMic],
  );

  // `startMic` 与 `runTurn` 互相引用，用 ref 断开这个环。
  const startMicRef = useRef<(() => Promise<void>) | null>(null);

  const startMic = useCallback(async () => {
    // `startRecording` 是异步的：不加这个闸，两次几乎同时的调用会各建一个录音器，
    // 旧的那个再也停不掉（麦克风一直亮着）。
    if (recorder.current || starting.current || !alive.current) return;
    starting.current = true;
    try {
      recorder.current = await startRecording({
        onSegment: async (wav) => {
          // 只有「在听」时才处理：说话阶段的录音已经被 stopMic 拿掉了。
          if (phaseRef.current !== "listening" || busy.current) return;
          setPhase("thinking");
          try {
            const text = (await transcribeAudio(bytesToBase64(wav), "audio/wav")).trim();
            if (!alive.current) return;
            if (!text) {
              setPhase("listening");
              return;
            }
            setHeard(text);
            setAnswer("");
            await runTurn(text);
          } catch (e) {
            if (alive.current) {
              setError(String(e));
              toastError(e);
              setPhase("listening");
            }
          }
        },
        onEnded: () => {
          if (alive.current) setError(t("call.micLost"));
        },
      });
      setPhase("listening");
    } catch (e) {
      setError(String(e));
    } finally {
      starting.current = false;
    }
  }, [runTurn, t]);

  startMicRef.current = startMic;

  // 卸载：放掉麦克风、掐掉朗读。窗口关掉时留存一个还在播的 AudioBuffer 是没意义的。
  useEffect(
    () => () => {
      alive.current = false;
      recorder.current?.cancel();
      recorder.current = null;
      if (streamId.current) void cancelStream(streamId.current);
    },
    [],
  );

  const hangUp = () => {
    // 让所有还在跑的循环下一个检查点就退出。
    turnGen.current += 1;
    void stopMic();
    if (streamId.current) void cancelStream(streamId.current);
    onClose();
  };

  /** 打断：停下它的话，立刻回到「听」。 */
  const interrupt = async () => {
    turnGen.current += 1;
    const id = streamId.current;
    streamId.current = null;
    busy.current = false;
    if (id) await cancelStream(id);
    setPhase("listening");
    await startMic();
  };

  const stateLabel =
    phase === "listening"
      ? t("call.listening")
      : phase === "thinking"
        ? t("call.thinking")
        : phase === "speaking"
          ? t("call.speaking")
          : t("call.ready");

  const scale = 1 + Math.min(0.35, level * 2.4);

  return (
    <Modal title={t("call.title")} onClose={hangUp} width={460}>
      <div className="flex flex-col items-center pb-2">
        {!sessionId ? (
          <div className="py-8 text-sm text-dim">{t("call.noSession")}</div>
        ) : (
          <>
            {/* 球体：听的时候跟着电平一起放大，想的时候慢转，说的时候两层环。
                不是为了好看 —— 用户需要在不看文字的情况下知道现在轮到谁。 */}
            <div className="relative my-2 flex size-40 items-center justify-center">
              <span
                className="absolute inset-0 rounded-full bg-tone-blue-soft transition-transform duration-150"
                style={{ transform: `scale(${phase === "listening" ? scale : 1})` }}
              />
              {phase === "speaking" && (
                <span className="carter-pulse absolute inset-4 rounded-full bg-tone-violet-soft" />
              )}
              <span className="relative flex size-24 items-center justify-center rounded-full bg-elevated shadow-soft ring-1 ring-edge">
                {phase === "listening" ? (
                  <Mic size={28} className="text-tone-blue" />
                ) : phase === "thinking" ? (
                  <Loader2 size={28} className="animate-spin text-dim" />
                ) : phase === "speaking" ? (
                  <Radio size={28} className="text-tone-violet" />
                ) : (
                  <MicOff size={28} className="text-dim" />
                )}
              </span>
            </div>

            <div className="mb-1 text-sm font-medium text-ink">{stateLabel}</div>
            <div className="mb-4 text-[11px] text-dim">
              {phase === "speaking" ? t("call.micOffNote") : t("call.hint")}
            </div>

            <div className="mb-4 flex items-center gap-2">
              {phase === "idle" ? (
                <button
                  type="button"
                  onClick={() => void startMic()}
                  className="carter-press rounded-full bg-accent px-5 py-2 text-sm font-medium text-[var(--accent-contrast)]"
                >
                  {t("call.start")}
                </button>
              ) : phase === "speaking" || phase === "thinking" ? (
                <button
                  type="button"
                  onClick={() => void interrupt()}
                  className="carter-press inline-flex items-center gap-1.5 rounded-full bg-ink/10 px-5 py-2 text-sm font-medium text-ink"
                >
                  <Square size={12} />
                  {t("call.interrupt")}
                </button>
              ) : null}
              <button
                type="button"
                onClick={hangUp}
                className="carter-press inline-flex items-center gap-1.5 rounded-full bg-danger/10 px-4 py-2 text-sm font-medium text-danger"
              >
                <PhoneOff size={13} />
                {t("call.hangUp")}
              </button>
            </div>

            {/* 对话记录：只听时显示你说的话，它开口后显示回答。都只留最后一段，
                通话面不是聊天记录，滚动查看属于主对话。 */}
            <div className="w-full space-y-2">
              {heard && (
                <div className="rounded-lg bg-ink/[0.04] px-3 py-2 text-[12px] leading-relaxed text-ink">
                  <span className="mr-1.5 text-[10px] text-dim">{t("call.you")}</span>
                  {heard}
                </div>
              )}
              {answer && (
                <div className="max-h-40 overflow-y-auto rounded-lg bg-tone-violet-soft/40 px-3 py-2 text-[12px] leading-relaxed text-ink">
                  <span className="mr-1.5 text-[10px] text-dim">{t("call.it")}</span>
                  <span className="whitespace-pre-wrap">{answer}</span>
                </div>
              )}
            </div>

            {error && (
              <div className="mt-3 w-full rounded-lg bg-danger/10 px-3 py-2 text-[11px] text-danger">
                {error}
              </div>
            )}

            <p className="mt-4 text-center text-[10px] leading-relaxed text-dim/70">
              {t("call.halfDuplex")}
            </p>
          </>
        )}
      </div>
    </Modal>
  );
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}
