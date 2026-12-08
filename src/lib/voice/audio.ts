// 语音输入的纯音频处理：拼帧、判静音、峰值归一、编码 16 kHz 单声道 PCM16 WAV。
//
// 为什么自己编码 WAV 而不是直接用 `MediaRecorder`：边录边转写要求把音频切成
// 一句一段地发（见同目录 `segmenter.ts`），而 `MediaRecorder` 只在停录时交出
// 一个完整容器。退一步拿到裸 PCM 后，WAV 头只有 44 字节，自己拼比引一个编码库
// 划算；16 kHz 单声道也是各家转写接口的通用输入，能省一半上传量。
//
// 重采样交给 `OfflineAudioContext`（浏览器自带抗混叠滤波），这里只吃 16 kHz 数据。

export const TARGET_RATE = 16000;
/** 低于此 RMS 的帧视为静音。开 AGC 时人声通常在 0.02 以上。 */
export const SILENCE_RMS = 0.01;
/** 有效语音不足这么长就不发请求（误触、或只录到环境声）。 */
export const MIN_SPEECH_SECONDS = 0.6;

export function concatFrames(frames: Float32Array[]): Float32Array {
  const out = new Float32Array(frames.reduce((n, f) => n + f.length, 0));
  let offset = 0;
  for (const f of frames) {
    out.set(f, offset);
    offset += f.length;
  }
  return out;
}

export function rms(samples: Float32Array): number {
  if (samples.length === 0) return 0;
  let sum = 0;
  for (const s of samples) sum += s * s;
  return Math.sqrt(sum / samples.length);
}

/** 峰值归一到约 -1 dBFS：小音量输入更容易被识别。 */
export function normalizePeak(samples: Float32Array, target = 0.89): Float32Array {
  let peak = 0;
  for (const s of samples) {
    const v = Math.abs(s);
    if (v > peak) peak = v;
  }
  if (peak === 0 || peak >= target) return samples;
  const gain = target / peak;
  const out = new Float32Array(samples.length);
  for (let i = 0; i < samples.length; i++) out[i] = samples[i] * gain;
  return out;
}

/** 任意采样率单声道 → 16 kHz。已经是 16 kHz 就原样返回。 */
export async function resample(samples: Float32Array, rate: number): Promise<Float32Array> {
  if (samples.length === 0 || rate === TARGET_RATE) return samples;
  const offline = new OfflineAudioContext(
    1,
    Math.ceil((samples.length * TARGET_RATE) / rate),
    TARGET_RATE,
  );
  const buf = offline.createBuffer(1, samples.length, rate);
  buf.copyToChannel(new Float32Array(samples), 0);
  const src = offline.createBufferSource();
  src.buffer = buf;
  src.connect(offline.destination);
  src.start();
  return (await offline.startRendering()).getChannelData(0);
}

/** Float32 单声道 → 16 位 PCM 的 WAV 字节（44 字节头 + 数据）。 */
export function encodeWav(samples: Float32Array, rate = TARGET_RATE): Uint8Array {
  const bytes = new Uint8Array(44 + samples.length * 2);
  const view = new DataView(bytes.buffer);
  const ascii = (offset: number, s: string) => {
    for (let i = 0; i < s.length; i++) view.setUint8(offset + i, s.charCodeAt(i));
  };
  ascii(0, "RIFF");
  view.setUint32(4, 36 + samples.length * 2, true);
  ascii(8, "WAVE");
  ascii(12, "fmt ");
  view.setUint32(16, 16, true); // fmt 块大小
  view.setUint16(20, 1, true); // PCM
  view.setUint16(22, 1, true); // 单声道
  view.setUint32(24, rate, true);
  view.setUint32(28, rate * 2, true); // 每秒字节数
  view.setUint16(32, 2, true); // 块对齐
  view.setUint16(34, 16, true); // 位深
  ascii(36, "data");
  view.setUint32(40, samples.length * 2, true);
  for (let i = 0; i < samples.length; i++) {
    const v = Math.max(-1, Math.min(1, samples[i]));
    view.setInt16(44 + i * 2, v < 0 ? v * 0x8000 : v * 0x7fff, true);
  }
  return bytes;
}

/** 一段原始采样 → 归一、重采样到 16 kHz、编码成 WAV。 */
export async function toWav(samples: Float32Array, rate: number): Promise<Uint8Array> {
  const mono = normalizePeak(samples);
  return encodeWav(await resample(mono, rate), TARGET_RATE);
}

/** 二进制 → base64（后端 `transcribe_audio` 的入参形状）。分块拼接，避免大段的 `apply` 爆栈。 */
export function bytesToBase64(bytes: Uint8Array): string {
  let binary = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}
