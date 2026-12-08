import { describe, expect, test } from "bun:test";
import { Segmenter } from "./segmenter";

const RATE = 16_000;
/** 20 ms 一帧，和 ScriptProcessor 的块大小同量级。 */
const FRAME = 320;

function tone(level: number, frames = 1): Float32Array[] {
  const out: Float32Array[] = [];
  for (let i = 0; i < frames; i++) {
    const f = new Float32Array(FRAME);
    f.fill(level);
    out.push(f);
  }
  return out;
}

/** 喂一串帧，收集所有切出来的段。 */
function feed(seg: Segmenter, frames: Float32Array[]): Float32Array[] {
  const out: Float32Array[] = [];
  for (const f of frames) {
    const part = seg.push(f);
    if (part) out.push(part);
  }
  return out;
}

describe("Segmenter", () => {
  test("说完一句再静音，就切出一段", () => {
    const seg = new Segmenter(RATE);
    // 0.5 s 说话 + 0.8 s 静音（超过 0.6 s 的阈值）
    const parts = feed(seg, [...tone(0.2, 25), ...tone(0, 40)]);
    expect(parts).toHaveLength(1);
    expect(parts[0].length).toBeGreaterThan(0);
  });

  test("只有环境噪声时不切段，也不发请求", () => {
    const seg = new Segmenter(RATE);
    const parts = feed(seg, tone(0.001, 60));
    expect(parts).toHaveLength(0);
    // 静音结束时 flush 也不该交出东西。
    expect(seg.flush().length).toBe(0);
  });

  test("停顿不够长不切：一句话不会被切成两半", () => {
    const seg = new Segmenter(RATE);
    const parts = feed(seg, [...tone(0.2, 50), ...tone(0, 20), ...tone(0.2, 50)]);
    expect(parts).toHaveLength(0);
    // 交给 flush 的是一整句。
    expect(seg.flush().length).toBe((50 + 20 + 50) * FRAME);
  });

  test("一口气不停时按上限强切，不等到用户停手", () => {
    const seg = new Segmenter(RATE, { maxSec: 2 });
    const parts = feed(seg, tone(0.2, 150)); // 3 s 连续说话
    expect(parts.length).toBeGreaterThan(0);
    expect(parts[0].length).toBeLessThanOrEqual(2 * RATE);
  });

  test("切完一段后剩下的帧留作下一段，不丢样本", () => {
    const seg = new Segmenter(RATE);
    const speech = tone(0.2, 25);
    const silence = tone(0, 40);
    const parts = feed(seg, [...speech, ...silence]);
    const flushed = seg.flush();
    // 第一段至少包含全部人声；剩余部分（尾随静音）单独交出去。
    expect(parts[0].length).toBeGreaterThanOrEqual(speech.length * FRAME);
    expect(flushed.length + parts[0].length).toBeGreaterThanOrEqual(speech.length * FRAME);
  });

  test("段首留一点前置静音，避免吞掉起音", () => {
    const seg = new Segmenter(RATE, { preRollSec: 0.2 });
    // 先静音 0.5 s，再说 0.5 s，再静音 0.8 s
    const parts = feed(seg, [...tone(0, 25), ...tone(0.2, 25), ...tone(0, 40)]);
    expect(parts).toHaveLength(1);
    // 只保留约 0.2 s 的前置静音，而不是之前的全部 0.5 s。
    expect(parts[0].length).toBeLessThan((25 + 25 + 40) * FRAME);
    expect(parts[0].length).toBeGreaterThanOrEqual((25 * FRAME * 0.2) / 0.5);
  });
});
