import { describe, expect, test } from "bun:test";
import { concatFrames, encodeWav, normalizePeak, rms, TARGET_RATE } from "./audio";

describe("rms", () => {
  test("静音是 0，满幅是 1", () => {
    expect(rms(new Float32Array(100))).toBe(0);
    expect(rms(new Float32Array(100).fill(1))).toBeCloseTo(1, 5);
    expect(rms(new Float32Array(0))).toBe(0);
  });
});

describe("concatFrames", () => {
  test("按顺序拼起来，长度相加", () => {
    const out = concatFrames([new Float32Array([1, 2]), new Float32Array([3])]);
    expect(Array.from(out)).toEqual([1, 2, 3]);
  });

  test("空输入给空数组", () => {
    expect(concatFrames([]).length).toBe(0);
  });
});

describe("normalizePeak", () => {
  test("小音量提到 -1 dBFS 附近", () => {
    const out = normalizePeak(new Float32Array([0, 0.1, -0.1]));
    expect(Math.max(...out.map(Math.abs))).toBeCloseTo(0.89, 4);
  });

  test("本来就够响的不再放大（避免削波）", () => {
    const src = new Float32Array([0, 0.95, -0.95]);
    expect(normalizePeak(src)).toBe(src);
  });

  test("全零不会除零", () => {
    const out = normalizePeak(new Float32Array([0, 0, 0]));
    expect(Array.from(out)).toEqual([0, 0, 0]);
  });
});

describe("encodeWav", () => {
  test("44 字节头 + 16 位单声道，长度与头里声明的一致", () => {
    const samples = new Float32Array([0, 0.5, -0.5, 1, -1]);
    const wav = encodeWav(samples);
    const view = new DataView(wav.buffer);
    const tag = (o: number, n: number) => String.fromCharCode(...wav.subarray(o, o + n));
    expect(tag(0, 4)).toBe("RIFF");
    expect(tag(8, 4)).toBe("WAVE");
    expect(tag(12, 4)).toBe("fmt ");
    expect(tag(36, 4)).toBe("data");
    expect(view.getUint32(4, true)).toBe(wav.length - 8);
    expect(view.getUint16(20, true)).toBe(1); // PCM
    expect(view.getUint16(22, true)).toBe(1); // 单声道
    expect(view.getUint32(24, true)).toBe(TARGET_RATE);
    expect(view.getUint16(34, true)).toBe(16); // 位深
    expect(view.getUint32(40, true)).toBe(samples.length * 2);
    expect(wav.length).toBe(44 + samples.length * 2);
  });

  test("样本按小端 16 位写出，正负对称", () => {
    const wav = encodeWav(new Float32Array([0.5, -0.5]));
    const view = new DataView(wav.buffer);
    expect(view.getInt16(44, true)).toBe(Math.floor(0.5 * 0x7fff));
    expect(view.getInt16(46, true)).toBe(-0.5 * 0x8000);
  });

  test("超出 [-1,1] 的采样被夹住，不产生溢出环绕", () => {
    const wav = encodeWav(new Float32Array([2, -2]));
    const view = new DataView(wav.buffer);
    expect(view.getInt16(44, true)).toBe(0x7fff);
    expect(view.getInt16(46, true)).toBe(-0x8000);
  });
});
