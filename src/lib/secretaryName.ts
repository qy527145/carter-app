// 秘书叫什么。
//
// 默认「卡特」，用户可以在助理设置里改。界面上所有「和 X 说话」「X 在做什么」
// 「交给 X」都从这里取 —— 写死成「秘书」或「卡特」的地方，改了名字就会对不上。

import { useStore } from "../store";
import { defaultSecretaryName } from "./api";

/** 组件里用：名字变了、界面语言变了都会跟着重画。 */
export function useSecretaryName(): string {
  const name = useStore((s) => s.assistant?.settings.name?.trim());
  useStore((s) => s.settings?.locale);
  return name || defaultSecretaryName();
}

/** 非组件里用（toast、回调）：取此刻的名字。 */
export function secretaryName(): string {
  return useStore.getState().assistant?.settings.name?.trim() || defaultSecretaryName();
}
