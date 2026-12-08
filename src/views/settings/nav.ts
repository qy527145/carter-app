// 设置页里各分区之间的跳转。
//
// 设置外壳是「左侧导航 + 右侧内容」，页与页之间本该能互相指路：判定页说
// 「去语音」「去渠道」，用户不用自己回左边找。上下文由 `SettingsPage` 提供，
// 页面里拿到的就是那个 `setTab`（它同时负责回到顶部与记住上次的位置）。

import { createContext, useContext } from "react";

export const SettingsNavContext = createContext<(tab: string) => void>(() => {});

export function useSettingsNav(): (tab: string) => void {
  return useContext(SettingsNavContext);
}
