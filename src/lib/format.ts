// 显示用的格式化。集中在这里是为了让同一件事（时间、字节、token）在整个界面上
// 只有一种写法 —— 以前每个文件各写一遍 `toLocaleString`，格式各不相同。
//
// 文案走 `tr()`：这些函数在 `lib/` 里，拿不到 React 的 `t`；语言由 `i18nContext`
// 注入，日期也按当前语言排版（zh 用 `zh-CN`，en 用 `en-US`）。

import { activeLocale } from "./i18nContext";

/** 一条文案：`[中文, English]`。 */
type Pair = readonly [string, string];

/** 按当前界面语言取一条文案，`{name}` 占位。 */
function tr(pair: Pair, vars?: Record<string, string | number>): string {
  const raw = pair[activeLocale() === "en" ? 1 : 0];
  if (!vars) return raw;
  return raw.replace(/\{(\w+)\}/g, (whole, name: string) =>
    name in vars ? String(vars[name]) : whole,
  );
}

const localeTag = () => (activeLocale() === "en" ? "en-US" : "zh-CN");

/** 会话列表用的相对时间：刚刚 / 12 分钟前 / 昨天 / 03-14。 */
export function relTime(ms: number): string {
  const d = new Date(ms);
  if (Number.isNaN(d.getTime())) return "";

  const diff = Date.now() - ms;
  const min = Math.floor(diff / 60_000);
  if (min < 1) return tr(["刚刚", "just now"]);
  if (min < 60) return tr(["{n} 分钟前", "{n} min ago"], { n: min });

  const today = new Date();
  const sameDay = (a: Date, b: Date) =>
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate();

  if (sameDay(d, today)) {
    return d.toLocaleTimeString(localeTag(), { hour: "2-digit", minute: "2-digit" });
  }
  const yesterday = new Date(today);
  yesterday.setDate(today.getDate() - 1);
  if (sameDay(d, yesterday)) {
    return tr(["昨天 {time}", "Yesterday {time}"], {
      time: d.toLocaleTimeString(localeTag(), { hour: "2-digit", minute: "2-digit" }),
    });
  }
  if (d.getFullYear() === today.getFullYear()) {
    return d.toLocaleDateString(localeTag(), { month: "2-digit", day: "2-digit" });
  }
  return d.toLocaleDateString(localeTag());
}

/** 完整时间，用在 title 属性里。 */
export function fullTime(ms: number): string {
  const d = new Date(ms);
  return Number.isNaN(d.getTime()) ? "" : d.toLocaleString(localeTag());
}

/**
 * 对话里消息旁边的时间：今天 `14:05`，昨天 `昨天 14:05`，今年 `03-14 14:05`，
 * 更早带年份。
 *
 * 与 `relTime` 不同：消息时间要能看出「这两句隔了多久」，所以一律精确到分钟，
 * 不说「3 分钟前」—— 那种写法放在一长串对话里会随时间漂，截图里也读不准。
 */
export function msgTime(ms: number): string {
  const d = new Date(ms);
  if (!ms || Number.isNaN(d.getTime())) return "";
  const hm = d.toLocaleTimeString(localeTag(), { hour: "2-digit", minute: "2-digit" });
  const today = new Date();
  const sameDay = (a: Date, b: Date) =>
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate();
  if (sameDay(d, today)) return hm;
  const yesterday = new Date(today);
  yesterday.setDate(today.getDate() - 1);
  if (sameDay(d, yesterday)) return tr(["昨天 {time}", "Yesterday {time}"], { time: hm });
  const md = d.toLocaleDateString(localeTag(), { month: "2-digit", day: "2-digit" });
  if (d.getFullYear() === today.getFullYear()) return `${md} ${hm}`;
  return `${d.getFullYear()}-${md} ${hm}`;
}

/** 一段耗时：`850ms` / `12s` / `3分05秒` / `1小时02分`。用在回答末尾的「用时」上。 */
export function fmtDuration(ms: number): string {
  if (ms < 1000) return `${Math.max(0, Math.round(ms))}ms`;
  const s = Math.round(ms / 1000);
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) {
    return tr(["{m}分{s}秒", "{m}m {s}s"], { m, s: String(s % 60).padStart(2, "0") });
  }
  return tr(["{h}小时{m}分", "{h}h {m}m"], {
    h: Math.floor(m / 60),
    m: String(m % 60).padStart(2, "0"),
  });
}

/** 会话列表按 今天 / 昨天 / 更早 分组。 */
export type TimeBucket = "今天" | "昨天" | "更早";

export function bucketOf(ms: number): TimeBucket {
  const d = new Date(ms);
  const today = new Date();
  const sameDay = (a: Date, b: Date) =>
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate();
  if (sameDay(d, today)) return "今天";
  const yesterday = new Date(today);
  yesterday.setDate(today.getDate() - 1);
  if (sameDay(d, yesterday)) return "昨天";
  return "更早";
}

export function fmtBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  if (n < 1024 ** 3) return `${(n / 1024 / 1024).toFixed(1)} MB`;
  // 抓包目录会长到这个量级；写成「3686.4 MB」得心算一下才知道有多大。
  return `${(n / 1024 ** 3).toFixed(2)} GB`;
}

/**
 * 路径过长时只留尾两段，但**保留盘符**。
 *
 * 之前是 `…/Users/xuqiao`，把 `C:\Users\xuqiao` 的盘符抹掉了 —— 看着像个 Unix
 * 路径，于是和 bash 里 `pwd` 的输出（`/c/Users/xuqiao`）对不上，让人以为两处用的
 * 不是同一个目录。显示成 `C:\…\xuqiao` 就没有这个歧义了。
 *
 * 完整路径始终在 `title` 里。
 */
export function shortenPath(p: string): string {
  // 短路径直接全显示 —— 这最常见，也最没有歧义。
  if (p.length <= 30) return p;
  const win = /^[A-Za-z]:[\\/]/.test(p);
  const sep = win ? "\\" : "/";
  const parts = p.split(/[\\/]/).filter(Boolean);
  if (parts.length <= 3) return p;
  const tail = parts.slice(-2).join(sep);
  return win ? `${parts[0]}${sep}…${sep}${tail}` : `…${sep}${tail}`;
}

/** 路径的最后一段（目录名）。根目录之类没有最后一段的，原样返回。 */
export function baseName(p: string): string {
  const parts = p.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? p;
}

/** 计数（字数、token、事件数）的千分位：12345 → 12,345。 */
export function fmtNumber(n: number): string {
  return n.toLocaleString("zh-CN");
}

/** 上下文窗口这类大数字：200000 → 200K。 */
export function fmtTokens(n: number): string {
  if (n >= 1000) {
    const k = n / 1000;
    return `${Number.isInteger(k) ? k : k.toFixed(1)}K`;
  }
  return String(n);
}

/** 定价是「每百万 token 的美元」。免费模型给 0，要显示成「免费」而不是 $0.000。 */
export function fmtPrice(usd: number | null | undefined): string {
  if (usd === null || usd === undefined) return "—";
  if (usd === 0) return tr(["免费", "Free"]);
  return `$${usd < 1 ? usd.toFixed(3) : usd.toFixed(2)}`;
}

export function fmtMs(v: number | null): string {
  if (v === null) return "—";
  return v < 1000 ? `${v}ms` : `${(v / 1000).toFixed(2)}s`;
}

/** 能力标识 → 界面文案。未知的原样返回，至少不显示成 undefined。 */
export function capabilityLabel(cap: string): string {
  switch (cap) {
    case "tools":
      return tr(["工具", "Tools"]);
    case "vision":
      return tr(["图片", "Vision"]);
    case "thinking":
      return tr(["思考", "Thinking"]);
    case "pdf":
      return "PDF";
    case "streaming":
      return tr(["流式", "Streaming"]);
    case "prompt_cache":
      return tr(["缓存", "Cache"]);
    default:
      return cap;
  }
}
