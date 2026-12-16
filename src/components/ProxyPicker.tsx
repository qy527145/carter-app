// 代理选择：跟随上一级 / 跟随系统 / 直连 / 指定。
//
// ## 为什么用 Segmented 而不是下拉
//
// 选项固定就四个、彼此互斥，用户是在**比较**而不是在**查找**：一眼看完四种，
// 不必先点开再认。应用里的主题、语言、对话密度都是同一个控件，这里也一致 ——
// 少一种「长得不一样的选择器」就少一次重新学习。
//
// ## 地址什么时候出现
//
// 只有「指定代理」才露出地址框。切到别的模式时不把它清掉：用户常常在两个代理
// 之间来回比，抹掉填过的地址是最烦人的那种丢数据。后端同样把地址原样留着。
//
// ## 空地址是直连
//
// 选了「指定」却没有地址，后端按直连处理（而不是把空串丢给 reqwest 换一个
// 看不懂的错）。这里把这句话写在地址框下面，用户不用去猜。

import type { ProxyMode } from "../lib/api";
import { useT } from "../lib/i18n";
import { effectiveProxyLabel } from "../lib/proxyUi";
import { Input, Segmented } from "./ui/Input";

export function ProxyPicker({
  mode,
  url,
  allowInherit = true,
  onChange,
  onCommit,
  placeholder = "http://127.0.0.1:7897",
}: {
  mode: ProxyMode;
  url: string;
  /** 渠道 / 各外部接口可以「跟随应用默认」；应用默认自己不行。 */
  allowInherit?: boolean;
  /** 每次改动（含逐字输入）。只改界面草稿的调用方用它。 */
  onChange: (next: { mode: ProxyMode; url: string }) => void;
  /** 地址栏失焦：**立刻落盘**的调用方用它，避免每敲一个字符写一次设置文件。 */
  onCommit?: (next: { mode: ProxyMode; url: string }) => void;
  placeholder?: string;
}) {
  const t = useT();
  const options: { id: ProxyMode; label: string }[] = [
    ...(allowInherit ? [{ id: "inherit" as const, label: t("proxy.inherit") }] : []),
    { id: "system", label: t("proxy.system") },
    { id: "direct", label: t("proxy.direct") },
    { id: "custom", label: t("proxy.custom") },
  ];

  return (
    <div>
      <Segmented
        value={mode}
        options={options}
        onChange={(m) => {
          onChange({ mode: m, url });
          // 换模式本身就是一次完整的决定，直接落盘。
          onCommit?.({ mode: m, url });
        }}
      />
      {mode === "custom" && (
        <div className="mt-2">
          <Input
            mono
            value={url}
            placeholder={placeholder}
            spellCheck={false}
            autoComplete="off"
            // 选择器本身是一组 radio，地址框是单独一个输入；给它一个名字，
            // 读屏时才知道这栏填的是什么。
            aria-label={t("proxy.urlLabel")}
            onChange={(e) => onChange({ mode, url: e.target.value })}
            onBlur={(e) => onCommit?.({ mode: "custom", url: e.target.value })}
            className="text-xs"
          />
          <div className="mt-1 text-[11px] leading-relaxed text-dim">
            {url.trim() ? t("proxy.urlHint") : t("proxy.urlEmpty")}
          </div>
        </div>
      )}
    </div>
  );
}

/**
 * 「实际生效：…」那一行。
 *
 * 四个页面都要它，且这句话必须**处处一致** —— 各写一份，改文案时漏掉一处，
 * 用户就会在两个页面上看到两种说法，然后开始怀疑到底哪个是真的。
 */
export function ProxyEffective({
  mode,
  url,
  inherited,
  systemProxy,
  className = "",
}: {
  mode: ProxyMode;
  url: string;
  inherited: { mode: ProxyMode; url: string };
  systemProxy: string | null;
  className?: string;
}) {
  const t = useT();
  return (
    <div className={`flex items-center gap-1 text-[11px] text-dim ${className}`}>
      <span className="shrink-0 text-dim/80">{t("proxy.effective")}</span>
      <span className="truncate text-ink/80">
        {effectiveProxyLabel({ mode, url, inherited, systemProxy }, t)}
      </span>
    </div>
  );
}
