// 朗读的播放端：收后端推来的 PCM 分块，排着播。
//
// 为什么不是 `<audio src=…>`：声音是**边合成边回来**的裸 PCM，没有文件头、
// 没有长度，`<audio>` 拿它没辙。Web Audio 可以按块建 `AudioBuffer` 并预约
// 播放时刻 —— 一块接一块排下去，听感上是连续的。
//
// 采样率由后端的 `start` 事件给出（24 kHz），这里不写死：两边约定的是同一个
// 常量（`tts.rs::PCM_SAMPLE_RATE`），但传过来就是唯一的真相。
//
// 一段的结束不等于立刻回到空闲：最后一块可能还在播（预约在未来十几秒），
// 所以要按预约末尾等到真播完，按钮才变回「朗读」。

import { useSyncExternalStore } from "react";
import {
  SPEAK_EVENT,
  type SpeakEvent,
  speakText,
  stopSpeaking,
  ttsCancel,
  ttsFinish,
  ttsOpen,
  ttsSay,
} from "../api";
import { toastError } from "../toast";

export type SpeakStatus = "idle" | "loading" | "playing";

export type SpeakState = {
  /** 正在（或刚要）朗读的那一段的 id。调用方自己起名，按钮靠它认「是不是我」。 */
  id: string | null;
  status: SpeakStatus;
  /** 最近一次失败的一句人话。 */
  error: string | null;
};

let state: SpeakState = { id: null, status: "idle", error: null };
const listeners = new Set<() => void>();

function set(patch: Partial<SpeakState>) {
  state = { ...state, ...patch };
  for (const fn of listeners) fn();
}

export function subscribeSpeak(fn: () => void): () => void {
  listeners.add(fn);
  return () => {
    listeners.delete(fn);
  };
}

export function speakSnapshot(): SpeakState {
  return state;
}

/** 订阅朗读状态的 hook。`id` 不传时跟着任何一段走。 */
export function useSpeak(id?: string): SpeakState {
  const s = useSyncExternalStore(subscribeSpeak, speakSnapshot, speakSnapshot);
  if (id === undefined) return s;
  return s.id === id ? s : { id, status: "idle", error: null };
}

// ---------------------------------------------------------------------------
// 播放
// ---------------------------------------------------------------------------

let ctx: AudioContext | null = null;
/** 采样率由 `start` 事件给出，之后每一块都用它建 `AudioBuffer`。 */
let sampleRate = 24_000;
/** 下一块要排到的时刻（AudioContext 的时间轴，秒）。 */
let endAt = 0;
let nodes: AudioBufferSourceNode[] = [];
let currentId: string | null = null;
let idleTimer: ReturnType<typeof setTimeout> | null = null;
let unlisten: (() => void) | null = null;
/** 订阅只建一份。两次点击同时进来时，靠这个 promise 合并成一次 `listen`。 */
let listenerPromise: Promise<void> | null = null;

function ensureContext(): AudioContext {
  if (!ctx) ctx = new AudioContext();
  // 浏览器的自动播放策略：没有用户手势时是 suspended。朗读总是由点击触发，
  // 所以这里 resume 一定在允许的上下文里。
  if (ctx.state === "suspended") void ctx.resume();
  return ctx;
}

function clearTimer() {
  if (idleTimer !== null) {
    clearTimeout(idleTimer);
    idleTimer = null;
  }
}

function stopNodes() {
  for (const n of nodes) {
    try {
      n.stop();
    } catch {
      /* 已经播完的节点 stop 会抛，忽略 */
    }
  }
  nodes = [];
  endAt = 0;
  // 一段结束了，半个采样不该带到下一段去。
  carry = null;
}

/** 回到空闲（真播完了，或被停掉了）。 */
function settle(error: string | null = null) {
  const ended = currentId;
  clearTimer();
  stopNodes();
  currentId = null;
  set({ id: null, status: "idle", error });
  if (error) toastError(error);
  if (ended !== null) {
    for (const w of waiters) if (w.id === ended) w.resolve();
    waiters = waiters.filter((w) => w.id !== ended);
  }
}

/** 等某一段真正播完（或被打断）。`speakAndWait` / `endStream` 的上层用它编排。 */
let waiters: { id: string; resolve: () => void }[] = [];

export function waitForSettle(id: string): Promise<void> {
  if (currentId !== id) return Promise.resolve();
  return new Promise((resolve) => {
    waiters.push({ id, resolve });
  });
}

// ---------------------------------------------------------------------------
// 流式会话：文字边生成边送
// ---------------------------------------------------------------------------

/**
 * 开一段流式朗读。之后用同一个 `id` 逐句 `feedStream`，说完 `endStream`。
 *
 * 与 [`speak`] 共用同一条播放管线：`start` / `chunk` / `done` 事件不区分是
 * 一次性文本还是流式会话，所以听感、解码、调度都是同一套。
 */
export async function beginStream(id: string): Promise<void> {
  await ensureStyles();
  if (currentId !== null) {
    // 上一段立刻停：两段人声叠在一起没有意义，后端也只有一个播放槽。
    const prev = currentId;
    stopNodes();
    clearTimer();
    void stopSpeaking().catch(() => {});
    void ttsCancel(prev).catch(() => {});
    settle();
  }
  carry = null;
  currentId = id;
  set({ id, status: "loading", error: null });
  try {
    await ttsOpen(id);
  } catch (e) {
    if (currentId === id) settle(String(e));
  }
}

/** 送一句进去。会话已经结束（或换了段）时静默丢弃。 */
export function feedStream(id: string, text: string): void {
  if (currentId !== id || !text.trim()) return;
  void ttsSay(id, text).catch(() => {});
}

/** 文字送完了：剩下的音频会继续流回来，播完自动回到空闲。 */
export function endStream(id: string): void {
  if (currentId !== id) return;
  void ttsFinish(id).catch(() => {});
}

/** 立刻停下并关掉会话。 */
export async function cancelStream(id: string): Promise<void> {
  void ttsCancel(id).catch(() => {});
  if (currentId === id) settle();
}

/** 预约在还剩多少秒之后回空闲 —— 最后一块可能还在播。 */
function scheduleIdle() {
  clearTimer();
  const remain = Math.max(0, endAt - (ctx?.currentTime ?? 0));
  idleTimer = setTimeout(
    () => {
      idleTimer = null;
      if (currentId !== null) settle();
    },
    Math.ceil(remain * 1000) + 120,
  );
}

function b64ToBytes(b64: string): Uint8Array | null {
  try {
    const bin = atob(b64);
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    return bytes;
  } catch {
    return null;
  }
}

/**
 * 跨块的半个采样。
 *
 * 裸 PCM 没有帧边界：HTTP 分块（以及 WSS 的二进制帧）可以在任意字节处切开，
 * 一个 16 位采样可能横跨两块。早先的实现对每块单独 `getInt16`、奇数长度时
 * 把最后一个字节丢掉 —— 那一个字节一丢，后面**整段**采样都错位，每个采样
 * 的高低字节读反，听起来就是持续的电流声。留着它、拼到下一块开头即可。
 */
let carry: number | null = null;

function decodeChunk(b64: string): Int16Array | null {
  const raw = b64ToBytes(b64);
  if (!raw) return null;
  let bytes = raw;
  if (carry !== null) {
    bytes = new Uint8Array(raw.length + 1);
    bytes[0] = carry;
    bytes.set(raw, 1);
    carry = null;
  }
  const samples = bytes.byteLength >> 1;
  if (bytes.byteLength % 2 === 1) carry = bytes[bytes.byteLength - 1];
  if (samples === 0) return new Int16Array(0);
  const view = new DataView(bytes.buffer, bytes.byteOffset, samples * 2);
  const out = new Int16Array(samples);
  for (let i = 0; i < samples; i++) out[i] = view.getInt16(i * 2, true);
  return out;
}

function push(pcmB64: string) {
  const audio = ensureContext();
  const ints = decodeChunk(pcmB64);
  if (!ints || ints.length === 0) return;
  const buffer = audio.createBuffer(1, ints.length, sampleRate);
  const ch = buffer.getChannelData(0);
  for (let i = 0; i < ints.length; i++) ch[i] = ints[i] / 32768;

  const src = audio.createBufferSource();
  src.buffer = buffer;
  src.connect(audio.destination);
  // 第一块之前留一点余量：合成比真实时间快，余量不够时后面的块会挤在一起
  // （`start` 传一个已经过去的时刻会被立刻播放，导致叠音）。
  const at = Math.max(endAt, audio.currentTime + 0.05);
  src.start(at);
  endAt = at + buffer.duration;
  nodes.push(src);
  src.onended = () => {
    nodes = nodes.filter((n) => n !== src);
  };
  // 只在第一次进第一块时通知一次：每块都 set 会让整条对话每几十毫秒重渲染一遍。
  if (state.status !== "playing") set({ status: "playing" });
}

function onEvent(ev: SpeakEvent) {
  // 只认当前这一段：用户点了别的消息时，前一段的尾巴还在路上。
  if (ev.id !== currentId) return;
  switch (ev.kind) {
    case "start":
      stopNodes();
      ensureContext();
      sampleRate = ev.sample_rate || 24_000;
      endAt = (ctx?.currentTime ?? 0) + 0.12;
      set({ status: "loading", error: null });
      break;
    case "chunk":
      push(ev.pcm);
      break;
    case "done":
      scheduleIdle();
      break;
    case "error":
      settle(ev.message);
      break;
  }
}

async function ensureListener() {
  if (unlisten) return;
  listenerPromise ??= (async () => {
    const { listen } = await import("@tauri-apps/api/event");
    unlisten = await listen<SpeakEvent>(SPEAK_EVENT, (e) => onEvent(e.payload));
  })();
  await listenerPromise;
}

async function ensureStyles() {
  // 订阅只需要建一次；两个窗口各自建自己的那份。
  await ensureListener();
}

/**
 * 朗读一段文字。同一时间只有一段：点了别的，前一段立刻停。
 *
 * `id` 由调用方给（每条消息一个稳定值），按钮据此判断「现在读的是不是我」。
 */
export async function speak(id: string, text: string): Promise<void> {
  await ensureStyles();
  if (currentId === id) {
    await stop();
    return;
  }
  // 先让上一段停下：两个声音叠在一起没有意义，后端也只有一个槽位。
  if (currentId !== null) {
    stopNodes();
    clearTimer();
    void stopSpeaking().catch(() => {});
  }
  currentId = id;
  set({ id, status: "loading", error: null });
  try {
    await speakText(text, id);
  } catch (e) {
    // 事件里通常已经带过一遍原因；这里补的是「命令本身就没走通」那种情况。
    if (currentId === id) settle(state.error ?? String(e));
  }
}

/** 停止朗读。 */
export async function stop(): Promise<void> {
  const had = currentId;
  settle();
  if (had !== null) await stopSpeaking().catch(() => {});
}
