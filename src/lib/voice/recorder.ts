// 麦克风 → 一句一句的语音段。边说边转写的采集端。
//
// `getUserMedia`（回声消除 / 降噪 / 自动增益）→ `ScriptProcessor` 收 Float32 帧 →
// `Segmenter` 按停顿切句 → 每切出一句就重采样成 16 kHz 并交给 `onSegment`。
// 录音本身不中断：切句后的文字随说随出，用户不用等自己停手。
//
// `ScriptProcessorNode` 已不推荐，但各 WebView 都还支持，省掉单独一个 worklet
// 文件；真被移除时再换 `AudioWorklet`。

import { tr } from "../i18nContext";
import { toWav } from "./audio";
import { Segmenter } from "./segmenter";

export type RecorderOptions = {
  /**
   * 每切出一段调用一次，拿到的是已编码的 16 kHz 单声道 WAV。
   *
   * 返回 Promise 时会被串起来：先切的段先交出去，`stop()` 也会等所有回调跑完。
   * 转写要按说话顺序追加，所以这里不能并发。
   */
  onSegment?: (wav: Uint8Array) => void | Promise<void>;
  /** 采集被外部中断（设备被拔掉），不是用户点的停止。 */
  onEnded?: () => void;
};

export type Recorder = {
  /** 停止并释放麦克风，把最后没切出的那截也交出去。返回时 `onSegment` 都已跑完。 */
  stop: () => Promise<void>;
  /** 放弃这次录音（切走会话、关窗口）：不交出剩余部分。 */
  cancel: () => void;
  /** 最近一帧的 RMS，给界面画电平用。 */
  level: number;
};

/**
 * 开始录音。权限被拒、没有麦克风都会 reject —— 错误文案由调用方展示
 * （浏览器的 `NotAllowedError` 对用户没什么可读性）。
 */
export async function startRecording(opts: RecorderOptions = {}): Promise<Recorder> {
  if (!navigator.mediaDevices?.getUserMedia) {
    throw new Error(
      tr(
        "这个环境不支持录音（没有麦克风接口）",
        "Recording is not supported here (no microphone API)",
      ),
    );
  }
  const stream = await navigator.mediaDevices.getUserMedia({
    audio: {
      channelCount: 1,
      echoCancellation: true,
      noiseSuppression: true,
      autoGainControl: true,
    },
  });
  const Ctx =
    window.AudioContext ??
    (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
  const ctx = new Ctx();
  // 某些 WebView 里 AudioContext 创建即 suspended，不 resume 收不到帧。
  await ctx.resume().catch(() => {});
  const rate = ctx.sampleRate;
  const source = ctx.createMediaStreamSource(stream);
  const node = ctx.createScriptProcessor(4096, 1, 1);
  const segmenter = new Segmenter(rate);

  let chain: Promise<void> = Promise.resolve();
  let released = false;

  const deliver = (samples: Float32Array) => {
    if (!opts.onSegment || samples.length === 0) return;
    // 重采样是异步的，用串行链保证「先说的先交」。
    chain = chain
      .then(() => toWav(samples, rate))
      .then((wav) => opts.onSegment?.(wav))
      .then(() => undefined)
      .catch(() => {}); // 单段失败只丢这一段，不卡住后续
  };

  node.onaudioprocess = (e) => {
    if (released) return;
    const frame = new Float32Array(e.inputBuffer.getChannelData(0));
    rec.level = Math.sqrt(frame.reduce((sum, s) => sum + s * s, 0) / frame.length);
    const part = segmenter.push(frame);
    if (part) deliver(part);
  };
  source.connect(node);
  // 不接 destination 不会触发回调；输出全零，不出声。
  node.connect(ctx.destination);

  stream.getAudioTracks()[0]?.addEventListener("ended", () => {
    if (!released) opts.onEnded?.();
  });

  const release = () => {
    if (released) return;
    released = true;
    node.onaudioprocess = null;
    node.disconnect();
    source.disconnect();
    for (const track of stream.getTracks()) track.stop();
    void ctx.close().catch(() => {});
  };

  const rec: Recorder = {
    level: 0,
    async stop() {
      release();
      // 采集必须在 close 之前把剩余样本取出来。
      const rest = segmenter.flush();
      deliver(rest);
      await chain;
    },
    cancel() {
      release();
      segmenter.flush();
    },
  };
  return rec;
}
