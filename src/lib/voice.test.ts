import { describe, expect, test } from "bun:test";
import { sttEndpoint } from "./voice";

// 与后端 `stt::Config::endpoint` 是同一套规则：界面显示「会请求 …」不能和
// 真正打出去的地址对不上。
describe("sttEndpoint", () => {
  test("只给到网关前缀时补上 /v1/audio/transcriptions", () => {
    // 用户真实配的那条：前缀是 Keyflow 的网页路径，少补一层 /v1 会打到 SPA 兜底。
    expect(sttEndpoint("http://192.168.145.16/ai_key")).toBe(
      "http://192.168.145.16/ai_key/v1/audio/transcriptions",
    );
    expect(sttEndpoint("https://api.example.com")).toBe(
      "https://api.example.com/v1/audio/transcriptions",
    );
  });

  test("以 /v1 结尾时只补尾段", () => {
    expect(sttEndpoint("https://api.openai.com/v1")).toBe(
      "https://api.openai.com/v1/audio/transcriptions",
    );
    expect(sttEndpoint("https://api.openai.com/v1/")).toBe(
      "https://api.openai.com/v1/audio/transcriptions",
    );
  });

  test("完整地址原样用", () => {
    expect(sttEndpoint("http://localhost:8080/audio/transcriptions")).toBe(
      "http://localhost:8080/audio/transcriptions",
    );
  });

  test("空输入给空串，界面据此换成通用提示", () => {
    expect(sttEndpoint("")).toBe("");
    expect(sttEndpoint("   ")).toBe("");
  });
});
