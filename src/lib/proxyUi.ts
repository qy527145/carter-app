// 代理相关的纯展示逻辑（不碰 React，能直接测）。
//
// 「实际生效」这句话是这个功能里最容易让人困惑的地方：两层设置（应用默认 →
// 渠道 / 接口自己的）合成之后到底走什么，界面上必须说清楚，否则「跟随系统」
// 却不知道系统里配了什么、「跟随默认」又看不到默认是什么。判断只有这一份，
// 设置页、渠道卡片、编辑弹窗共用它。

import type { ProxyMode } from "./api";

/** 翻译函数的最小形状（`useT()` 的返回、`tNow` 都满足）。 */
export type Translate = (key: string, vars?: Record<string, string | number>) => string;

/**
 * 合成之后实际会走什么，翻成一句人话。
 *
 * 与后端 `proxy::resolve` 同一套规则：`inherit` 向上取一层；`custom` 没填地址
 * 按直连；`system` 把检测到的地址写出来（没检测到就直说是直连）。
 */
export function effectiveProxyLabel(
  {
    mode,
    url,
    inherited,
    systemProxy,
  }: {
    mode: ProxyMode;
    url: string;
    /** 上一层（应用默认）的设置；`inherit` 时用它。 */
    inherited: { mode: ProxyMode; url: string };
    /** 系统里检测到的代理地址（`null` = 没检测到）。 */
    systemProxy: string | null;
  },
  t: Translate,
): string {
  const pick = mode === "inherit" ? inherited : { mode, url };
  if (pick.mode === "system") {
    return systemProxy ? t("proxy.systemDetected", { url: systemProxy }) : t("proxy.systemNone");
  }
  if (pick.mode === "custom") {
    return pick.url.trim() || t("proxy.direct");
  }
  return t("proxy.direct");
}

/** 渠道卡片上的短标签。`null` = 跟随默认，不占地方。 */
export function proxyBadge(mode: ProxyMode, url: string, t: Translate): string | null {
  if (mode === "inherit") return null;
  if (mode === "custom") return url.trim() ? t("channels.proxyCustom", { url: url.trim() }) : null;
  return t(mode === "system" ? "channels.proxySystem" : "channels.proxyDirect");
}
