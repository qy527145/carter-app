// 录音：麦克风 → 一个 Blob，交给后端转写（见 core 的 `stt.rs`）。
//
// 只在用户点了麦克风按钮时才申请权限 —— 启动时弹权限框是最容易被拒绝的时机。
// 录音不落盘：`MediaRecorder` 的数据留在内存里，转写完就丢。
//
// 浏览器支持的容器不统一（Safari 是 mp4/aac，Chromium 系是 webm/opus），所以
// 先问一遍 `isTypeSupported`，把实际类型一并交给后端拼扩展名。

/** 一次录音的句柄。 */
export type Recorder = {
  /** 结束录音并拿到音频；用户中途撤销时返回 `null`。 */
  stop: () => Promise<{ blob: Blob; mime: string } | null>;
  /** 放弃这次录音（切走会话、关窗口时用）。 */
  cancel: () => void;
};

const PREFERRED = ["audio/webm;codecs=opus", "audio/webm", "audio/mp4", "audio/ogg"];

function pickMime(): string {
  for (const m of PREFERRED) {
    if (typeof MediaRecorder !== "undefined" && MediaRecorder.isTypeSupported(m)) return m;
  }
  return "";
}

/**
 * 开始录音。权限被拒、没有麦克风都会 reject —— 错误文案由调用方展示
 * （浏览器的 `NotAllowedError` 对用户没什么可读性）。
 */
export async function startRecording(): Promise<Recorder> {
  if (!navigator.mediaDevices?.getUserMedia) {
    throw new Error("这个环境不支持录音（没有麦克风接口）");
  }
  const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
  const mime = pickMime();
  let rec: MediaRecorder;
  try {
    rec = mime ? new MediaRecorder(stream, { mimeType: mime }) : new MediaRecorder(stream);
  } catch {
    for (const track of stream.getTracks()) track.stop();
    throw new Error("这台机器的浏览器不支持录音");
  }

  const chunks: BlobPart[] = [];
  rec.ondataavailable = (e) => {
    if (e.data.size > 0) chunks.push(e.data);
  };
  let cancelled = false;
  rec.start();

  const release = () => {
    for (const track of stream.getTracks()) track.stop();
  };

  return {
    stop() {
      return new Promise((resolve) => {
        rec.onstop = () => {
          release();
          if (cancelled) {
            resolve(null);
            return;
          }
          const type = rec.mimeType || mime || "audio/webm";
          resolve({ blob: new Blob(chunks, { type }), mime: type });
        };
        rec.stop();
      });
    },
    cancel() {
      cancelled = true;
      try {
        rec.stop();
      } catch {
        // 已经在停止中：`onstop` 会照常触发。
      }
      release();
    },
  };
}

/**
 * 转写接口的完整地址，规则与后端 `stt::Config::endpoint` 一致。
 *
 * 只在设置页展示用（「会请求 …」那一行）；真正发请求的是后端。两边必须给出
 * 同一个结果，否则界面上写着一个地址、请求打到另一个。
 *
 * 三条：已经指向 `/audio/transcriptions` 原样用；以 `/v1` 结尾只补尾段；
 * 其余补 `/v1/audio/transcriptions`（自建网关常只给到前缀）。
 */
export function sttEndpoint(base: string): string {
  const b = base.trim().replace(/\/+$/, "");
  if (!b) return "";
  if (b.endsWith("/audio/transcriptions")) return b;
  if (b.endsWith("/v1")) return `${b}/audio/transcriptions`;
  return `${b}/v1/audio/transcriptions`;
}

/** Blob → `data:` URL。后端两种写法都认，这里用 data URL 省一次拼接。 */
export function blobToDataUrl(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result));
    reader.onerror = () => reject(new Error("读不出这段录音"));
    reader.readAsDataURL(blob);
  });
}
