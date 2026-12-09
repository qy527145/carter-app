// 界面语言的「非组件侧」入口。词典与 `useT` 在 `lib/i18n.ts`；这里只放两样东西：
//
// * `Locale` 类型与当前语言的读取（由 `i18n.ts` 注入，每次调用现取 store）。
// * `tr(zh, en)`：给 `lib/` 底下的纯函数（时间格式化、状态标签、判定词条）用。
//   那些文件不能 import React，也不该把 locale 一路当参数传下去。
//
// 组件里仍然用 `useT()` / `tNow()` —— `tr` 不会让组件在切语言时重新渲染。

export type Locale = "zh" | "en";

type Reader = () => Locale;

let read: Reader = () => "zh";

/** 由 `i18n.ts` 在模块加载时注入：从 store 现取一次当前语言。 */
export function bindLocale(fn: Reader) {
  read = fn;
}

export function activeLocale(): Locale {
  return read();
}

/** `[中文, English]` 二选一，按当前界面语言取。 */
export function tr(zh: string, en: string): string {
  return activeLocale() === "en" ? en : zh;
}
