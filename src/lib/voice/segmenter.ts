// 按停顿把麦克风帧流切成一句一句的语音段，供「边说边转写」。
//
// 为什么要切句：整段录完再转写，用户要等到自己主动停手才看见第一个字；而真实
// 说话里到处都是停顿。切句之后，每说完一句就发一次请求，文字随说随出，录音不中断。
//
// 纯计算，不碰 Web Audio；采样率是输入帧的原始采样率，重采样由调用方做。

import { concatFrames, rms, SILENCE_RMS } from "./audio";

export type SegmenterOptions = {
  /** 说过话之后连续静音这么久就切一段。 */
  silenceSec?: number;
  /** 单段最长时长；到点在后半段最安静的帧处强切，避免一口气不停顿时迟迟不出字。 */
  maxSec?: number;
  /** 段首保留的静音，防止吞掉起音。 */
  preRollSec?: number;
  /** 一段里有效语音不足这么长，遇到静音就丢弃（咳嗽、键盘声）。 */
  minVoicedSec?: number;
};

export class Segmenter {
  private frames: Float32Array[] = [];
  private levels: number[] = [];
  private len = 0;
  private voiced = 0;
  private trailing = 0;
  private readonly silence: number;
  private readonly max: number;
  private readonly preRoll: number;
  private readonly minVoiced: number;

  constructor(rate: number, opts: SegmenterOptions = {}) {
    this.silence = Math.round(rate * (opts.silenceSec ?? 0.6));
    this.max = Math.round(rate * (opts.maxSec ?? 15));
    this.preRoll = Math.round(rate * (opts.preRollSec ?? 0.3));
    this.minVoiced = Math.round(rate * (opts.minVoicedSec ?? 0.2));
  }

  /** 喂一帧；切出一段时返回该段样本，否则返回 null。 */
  push(frame: Float32Array): Float32Array | null {
    const level = rms(frame);
    this.frames.push(frame);
    this.levels.push(level);
    this.len += frame.length;
    if (level >= SILENCE_RMS) {
      this.voiced += frame.length;
      this.trailing = 0;
    } else {
      this.trailing += frame.length;
    }

    if (this.trailing >= this.silence) {
      if (this.voiced >= this.minVoiced) return this.take(this.frames.length);
      // 只有零星噪声：丢掉，回到「等人开口」
      this.voiced = 0;
    }
    if (this.voiced === 0) {
      this.trimToPreRoll();
      return null;
    }
    if (this.len >= this.max) return this.take(this.quietestCut());
    return null;
  }

  /** 录音结束：交出剩余部分（没有有效语音则为空）。 */
  flush(): Float32Array {
    const out = this.voiced >= this.minVoiced ? concatFrames(this.frames) : new Float32Array(0);
    this.frames = [];
    this.levels = [];
    this.len = this.voiced = this.trailing = 0;
    return out;
  }

  private trimToPreRoll(): void {
    while (this.frames.length > 1 && this.len - this.frames[0].length >= this.preRoll) {
      this.len -= this.frames.shift()?.length ?? 0;
      this.levels.shift();
    }
  }

  /** 后半段里最安静那一帧之后切，尽量不把一个字劈成两半。 */
  private quietestCut(): number {
    let best = this.frames.length;
    let bestLevel = Number.POSITIVE_INFINITY;
    for (let i = Math.floor(this.frames.length / 2); i < this.frames.length; i++) {
      if (this.levels[i] < bestLevel) {
        bestLevel = this.levels[i];
        best = i + 1;
      }
    }
    return best;
  }

  /** 交出前 n 帧，余下帧留作下一段的开头。 */
  private take(n: number): Float32Array {
    const out = concatFrames(this.frames.slice(0, n));
    this.frames = this.frames.slice(n);
    this.levels = this.levels.slice(n);
    this.len = this.voiced = this.trailing = 0;
    for (let i = 0; i < this.frames.length; i++) {
      this.len += this.frames[i].length;
      if (this.levels[i] >= SILENCE_RMS) {
        this.voiced += this.frames[i].length;
        this.trailing = 0;
      } else {
        this.trailing += this.frames[i].length;
      }
    }
    return out;
  }
}
