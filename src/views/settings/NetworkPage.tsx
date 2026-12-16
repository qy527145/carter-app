// 网络：应用默认代理 + 各外部接口自己的代理 + 下载相关的几项。
//
// ## 为什么单独一页
//
// 代理原来挤在「外观 → 网络」的一个输入框里，而它其实决定的是「应用能不能连上
// 外面的世界」：对话渠道、语音转写、朗读、文档识别、工单判定、更新与镜像下载。
// 这些东西各有各的端点，也各有各的失败方式 —— 把同一个问题藏在外观页里，
// 用户遇到「渠道连不上」时不会想到去那里找。
//
// ## 层级怎么讲
//
// 只有两个层级：应用默认（这一页最上面），以及每个渠道 / 每个外部接口自己的
// 设置。后者默认「跟随默认」，所以绝大多数人只需要动最上面那一个。界面上把
// 「实际生效」写出来 —— 选了跟随系统却不知道系统里配了什么，是这个功能最常见
// 的困惑。
//
// ## 渠道为什么不在这里
//
// 渠道的数量是活的、名字由用户起，混进这一页会把「四个固定来源」的节奏打乱。
// 渠道自己的代理在「渠道」页的编辑弹窗里，与它的地址、密钥放在一起 —— 那里
// 才是用户配置一个渠道时会看的地方。

import { Globe, Info } from "lucide-react";
import { useEffect, useState } from "react";
import { ProxyPicker } from "../../components/ProxyPicker";
import { Switch } from "../../components/ui/Input";
import { Card, Section } from "../../components/ui/Panel";
import { type AppSettings, type ProxyMode, setAppSettings, systemProxy } from "../../lib/api";
import { useT } from "../../lib/i18n";
import { effectiveProxyLabel } from "../../lib/proxyUi";
import { toastError } from "../../lib/toast";
import { useStore } from "../../store";
import { PageIntro, PageTitle } from "./AsyncBody";

/** 一个「跟随默认 / 系统 / 直连 / 指定」的外部接口。 */
function ProxyRow({
  title,
  hint,
  mode,
  url,
  inherited,
  detected,
  onChange,
  onCommit,
}: {
  title: string;
  hint: string;
  mode: ProxyMode;
  url: string;
  inherited: { mode: ProxyMode; url: string };
  detected: string | null;
  onChange: (next: { mode: ProxyMode; url: string }) => void;
  onCommit: (next: { mode: ProxyMode; url: string }) => void;
}) {
  const t = useT();
  return (
    <div className="border-t border-edge pt-3 first:border-0 first:pt-0">
      <div className="text-sm text-ink">{title}</div>
      <div className="mt-0.5 mb-2 text-[11px] leading-relaxed text-dim">{hint}</div>
      <ProxyPicker mode={mode} url={url} onChange={onChange} onCommit={onCommit} />
      <div className="mt-1.5 flex items-center gap-1 text-[11px] text-dim">
        <span className="text-dim/80">{t("proxy.effective")}</span>
        <span className="truncate text-ink/80">
          {effectiveProxyLabel({ mode, url, inherited, systemProxy: detected }, t)}
        </span>
      </div>
    </div>
  );
}

export function NetworkPage() {
  const t = useT();
  const settings = useStore((s) => s.settings);
  const setSettings = useStore((s) => s.setSettings);
  const [detected, setDetected] = useState<string | null>(null);

  // 系统里到底配了什么：只在打开这一页时问一次。改系统设置后重开页面即可。
  useEffect(() => {
    let alive = true;
    systemProxy()
      .then((p) => alive && setDetected(p))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, []);

  if (!settings) return null;

  /** 立即落盘的那一类（模式、开关）。 */
  const save = (next: Partial<AppSettings>) => {
    const merged = { ...settings, ...next };
    setSettings(merged);
    setAppSettings(merged).catch(toastError);
  };

  /** 地址这类「敲完再存」的字段：输入过程中只改界面，失焦才写盘。 */
  const stash = (next: Partial<AppSettings>) => setSettings({ ...settings, ...next });

  const inherited = { mode: settings.proxy_mode, url: settings.proxy_url };

  return (
    <>
      <PageTitle id="network" fallback="网络" className="mb-4" />
      <PageIntro>{t("network.intro")}</PageIntro>

      <Section title={t("network.default")}>
        <Card>
          <ProxyPicker
            mode={settings.proxy_mode}
            url={settings.proxy_url}
            allowInherit={false}
            onChange={({ mode, url }) =>
              stash({ proxy_mode: mode as AppSettings["proxy_mode"], proxy_url: url })
            }
            onCommit={({ mode, url }) =>
              save({ proxy_mode: mode as AppSettings["proxy_mode"], proxy_url: url })
            }
          />
          <div className="mt-2 flex items-center gap-1 text-[11px] text-dim">
            <span className="text-dim/80">{t("proxy.effective")}</span>
            <span className="truncate text-ink/80">
              {effectiveProxyLabel(
                {
                  mode: settings.proxy_mode,
                  url: settings.proxy_url,
                  inherited,
                  systemProxy: detected,
                },
                t,
              )}
            </span>
          </div>
          <div className="mt-3 border-t border-edge pt-3 text-[11px] leading-relaxed text-dim">
            {t("network.defaultHint")}
          </div>
        </Card>
      </Section>

      <Section title={t("network.overrides")}>
        <Card className="space-y-3">
          <ProxyRow
            title={t("network.stt")}
            hint={t("network.sttHint")}
            mode={settings.stt_proxy_mode}
            url={settings.stt_proxy_url}
            inherited={inherited}
            detected={detected}
            onChange={({ mode, url }) => stash({ stt_proxy_mode: mode, stt_proxy_url: url })}
            onCommit={({ mode, url }) => save({ stt_proxy_mode: mode, stt_proxy_url: url })}
          />
          <ProxyRow
            title={t("network.tools")}
            hint={t("network.toolsHint")}
            mode={settings.tool_proxy_mode}
            url={settings.tool_proxy_url}
            inherited={inherited}
            detected={detected}
            onChange={({ mode, url }) => stash({ tool_proxy_mode: mode, tool_proxy_url: url })}
            onCommit={({ mode, url }) => save({ tool_proxy_mode: mode, tool_proxy_url: url })}
          />
          <ProxyRow
            title={t("network.decision")}
            hint={t("network.decisionHint")}
            mode={settings.decision_proxy_mode}
            url={settings.decision_proxy_url}
            inherited={inherited}
            detected={detected}
            onChange={({ mode, url }) =>
              stash({ decision_proxy_mode: mode, decision_proxy_url: url })
            }
            onCommit={({ mode, url }) =>
              save({ decision_proxy_mode: mode, decision_proxy_url: url })
            }
          />
          <div className="flex items-start gap-2 border-t border-edge pt-3 text-[11px] leading-relaxed text-dim">
            <Info size={12} className="icon-optical mt-0.5 shrink-0" />
            <span>{t("network.channelNote")}</span>
          </div>
        </Card>
      </Section>

      <Section title={t("network.download")}>
        <Card>
          <div className="flex items-start gap-3">
            <div className="flex-1">
              <div className="text-sm text-ink">{t("network.accel")}</div>
              <div className="mt-0.5 text-[11px] leading-relaxed text-dim">
                {t("network.accelHint")}
              </div>
            </div>
            <Switch
              label={t("network.accel")}
              checked={settings.github_accel}
              onChange={(v) => save({ github_accel: v })}
            />
          </div>
          <label className="mt-3 block border-t border-edge pt-3">
            <span className="text-sm text-ink">{t("network.modelSources")}</span>
            <span className="ml-2 text-[11px] text-dim">{t("network.modelSourcesHint")}</span>
            <textarea
              defaultValue={settings.model_sources}
              rows={2}
              spellCheck={false}
              placeholder="https://example.com/models.json"
              className="mono mt-1.5 w-full resize-y rounded-md border border-edge bg-base px-2 py-1.5 text-[11px] text-ink outline-none focus:border-edge-strong"
              onBlur={(e) => {
                const model_sources = e.target.value.trim();
                if (model_sources === settings.model_sources) return;
                save({ model_sources });
              }}
            />
            <span className="mt-1 block text-[11px] leading-relaxed text-dim">
              {t("network.modelSourcesNote")}
            </span>
          </label>
          <div className="mt-3 flex items-start gap-2 border-t border-edge pt-3 text-[11px] leading-relaxed text-dim">
            <Globe size={12} className="icon-optical mt-0.5 shrink-0" />
            <span>{t("network.downloadNote")}</span>
          </div>
        </Card>
      </Section>
    </>
  );
}
