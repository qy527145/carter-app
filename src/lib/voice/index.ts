// 语音输入：转写接口地址的规则。
//
// 采集在 `recorder.ts`，切句在 `segmenter.ts`，编码在 `audio.ts`。这里只留一个
// 纯函数 —— 设置页要显示「会请求 …」，它与后端 `stt::Config::endpoint` 必须是
// 同一套规则，否则界面写着一个地址、请求打到另一个。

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

/**
 * DeepSeek 工具接口的完整地址（`/v1/tools/{asr,tts,ocr}`）。
 *
 * 与后端 `tts::tools_endpoint` 同一套规则：已经指向尾段就原样用；到 `/v1`
 * 为止只补尾段；其余补 `/v1/尾段`。设置页用它显示「会请求 …」。
 */
export function toolsEndpoint(base: string, tail: "asr" | "tts" | "ocr"): string {
  const b = base.trim().replace(/\/+$/, "");
  if (!b) return "";
  if (b.endsWith(`/tools/${tail}`)) return b;
  if (b.endsWith("/v1")) return `${b}/tools/${tail}`;
  return `${b}/v1/tools/${tail}`;
}
