// 外观：主题与对话密度。

import { useState } from "react";
import { ModePill } from "../../components/ModePill";
import { Input, Segmented, Switch } from "../../components/ui/Input";
import { Card, Section } from "../../components/ui/Panel";
import { setAppSettings, type ThemePref } from "../../lib/api";
import { useT } from "../../lib/i18n";
import { toastError } from "../../lib/toast";
import { useStore } from "../../store";
import { PageIntro, PageTitle } from "./AsyncBody";

const THEMES: { id: ThemePref; label: string }[] = [
  { id: "system", label: "theme.system" },
  { id: "light", label: "theme.light" },
  { id: "dark", label: "theme.dark" },
];

const IS_MAC = navigator.platform.toLowerCase().includes("mac");
const MOD = IS_MAC ? "⌘" : "Ctrl";

/** 界面语言。词典在前端（`lib/i18n.ts`），这里只改偏好。 */
const LOCALES: { id: "zh" | "en"; label: string }[] = [
  { id: "zh", label: "中文" },
  { id: "en", label: "English" },
];

const SHORTCUTS: [string[], string][] = [
  [[MOD, "N"], "appearance.shortcut.newChat"],
  [[MOD, "K"], "appearance.shortcut.search"],
  [[MOD, "B"], "appearance.shortcut.sidebar"],
  [[MOD, ","], "appearance.shortcut.settings"],
  [["Esc"], "appearance.shortcut.back"],
  [["↑", "↓"], "appearance.shortcut.move"],
  [["F2"], "appearance.shortcut.rename"],
  [["⇧", "F10"], "appearance.shortcut.menu"],
];

export function AppearancePage() {
  const t = useT();
  const settings = useStore((s) => s.settings);
  const setSettings = useStore((s) => s.setSettings);
  const [width, setWidth] = useState(settings?.sidebar_width ?? 260);

  if (!settings) return null;

  const pick = (theme: ThemePref) => {
    const next = { ...settings, theme };
    setSettings(next); // 先落界面，切换立刻可见
    setAppSettings(next).catch(toastError);
  };

  const pickLocale = (locale: "zh" | "en") => {
    const next = { ...settings, locale };
    setSettings(next);
    setAppSettings(next).catch(toastError);
  };

  return (
    <>
      <PageTitle id="appearance" fallback="外观" className="mb-4" />

      <Section title={t("appearance.theme")}>
        <Card>
          <Segmented
            value={settings.theme}
            options={THEMES.map((x) => ({ ...x, label: t(x.label) }))}
            onChange={pick}
          />
          <div className="mt-3 text-[11px] leading-relaxed text-dim">
            {t("appearance.themeHint")}
          </div>
        </Card>
      </Section>

      <Section title={t("appearance.language")}>
        <Card>
          <Segmented
            value={settings.locale ?? "zh"}
            options={LOCALES.map((x) => ({
              ...x,
              label: t(x.id === "zh" ? "appearance.zh" : "appearance.en"),
            }))}
            onChange={pickLocale}
          />
          <div className="mt-3 text-[11px] leading-relaxed text-dim">
            {t("appearance.languageHint")}
          </div>
        </Card>
      </Section>

      <Section title={t("appearance.density")}>
        <Card>
          <ModePill />
          <div className="mt-3 text-[11px] leading-relaxed text-dim">
            {t("appearance.densityHint")}
          </div>
          <div className="mt-3 flex items-start gap-3 border-t border-edge pt-3">
            <div className="flex-1">
              <div className="text-sm text-ink">{t("appearance.progressNudge")}</div>
              <div className="mt-0.5 text-[11px] leading-relaxed text-dim">
                {t("appearance.progressNudgeHint")}
              </div>
            </div>
            <Switch
              label={t("appearance.progressNudge")}
              checked={settings.progress_nudge ?? true}
              onChange={(v) => {
                const next = { ...settings, progress_nudge: v };
                setSettings(next);
                setAppSettings(next).catch(toastError);
              }}
            />
          </div>
        </Card>
      </Section>

      <Section title={t("appearance.sidebar")}>
        <Card>
          <div className="flex items-center gap-3">
            <div className="text-sm text-ink">{t("appearance.width")}</div>
            <input
              type="range"
              min={200}
              max={420}
              step={10}
              value={width}
              aria-label={t("appearance.width")}
              // 拖动时只改界面（侧栏实时跟着变宽），松手再落盘。
              onChange={(e) => {
                const w = Number(e.target.value);
                setWidth(w);
                setSettings({ ...settings, sidebar_width: w });
              }}
              onPointerUp={() =>
                setAppSettings({ ...settings, sidebar_width: width }).catch(toastError)
              }
              onKeyUp={() =>
                setAppSettings({ ...settings, sidebar_width: width }).catch(toastError)
              }
              className="h-1 flex-1 cursor-pointer accent-[var(--accent)]"
            />
            <span className="w-12 text-right text-xs tabular-nums text-dim">{width}px</span>
          </div>
          <div className="mt-2 text-[11px] leading-relaxed text-dim">
            {t("appearance.widthHint")}
          </div>
        </Card>
      </Section>

      <Section title={t("appearance.network")}>
        <Card>
          <div className="flex items-start gap-3">
            <div className="flex-1">
              <div className="text-sm text-ink">{t("appearance.accel")}</div>
              <div className="mt-0.5 text-[11px] leading-relaxed text-dim">
                {t("appearance.accelHint")}
              </div>
            </div>
            <Switch
              label={t("appearance.accel")}
              checked={settings.github_accel}
              onChange={(v) => {
                const next = { ...settings, github_accel: v };
                setSettings(next);
                setAppSettings(next).catch(toastError);
              }}
            />
          </div>
          <label className="mt-3 block border-t border-edge pt-3">
            <span className="text-sm text-ink">{t("appearance.proxy")}</span>
            <span className="ml-2 text-[11px] text-dim">{t("appearance.proxyEmpty")}</span>
            <Input
              mono
              defaultValue={settings.http_proxy}
              placeholder="http://127.0.0.1:7897"
              className="mt-1.5 text-xs"
              onBlur={(e) => {
                const proxy = e.target.value.trim();
                if (proxy === settings.http_proxy) return;
                const next = { ...settings, http_proxy: proxy };
                setSettings(next);
                setAppSettings(next).catch(toastError);
              }}
            />
            <span className="mt-1 block text-[11px] leading-relaxed text-dim">
              {t("appearance.proxyHint")}
            </span>
          </label>
          <div className="mt-3 flex items-start gap-3 border-t border-edge pt-3">
            <div className="flex-1">
              <div className="text-sm text-ink">{t("appearance.autoUpdate")}</div>
              <div className="mt-0.5 text-[11px] leading-relaxed text-dim">
                {t("appearance.autoUpdateHint")}
              </div>
            </div>
            <Switch
              label={t("appearance.autoUpdate")}
              checked={settings.auto_check_update}
              onChange={(v) => {
                const next = { ...settings, auto_check_update: v };
                setSettings(next);
                setAppSettings(next).catch(toastError);
              }}
            />
          </div>
          <label className="mt-3 block border-t border-edge pt-3">
            <span className="text-sm text-ink">{t("appearance.modelSources")}</span>
            <span className="ml-2 text-[11px] text-dim">{t("appearance.modelSourcesHint")}</span>
            <textarea
              defaultValue={settings.model_sources}
              rows={2}
              spellCheck={false}
              placeholder="https://example.com/models.json"
              className="mono mt-1.5 w-full resize-y rounded-md border border-edge bg-base px-2 py-1.5 text-[11px] text-ink outline-none focus:border-edge-strong"
              onBlur={(e) => {
                const model_sources = e.target.value.trim();
                if (model_sources === settings.model_sources) return;
                const next = { ...settings, model_sources };
                setSettings(next);
                setAppSettings(next).catch(toastError);
              }}
            />
            <span className="mt-1 block text-[11px] leading-relaxed text-dim">
              {t("appearance.modelSourcesNote")}
            </span>
          </label>
        </Card>
      </Section>

      <Section title={t("appearance.shortcuts")}>
        <Card className="py-1">
          {SHORTCUTS.map(([keys, label], i) => (
            <div
              key={label}
              className={`flex items-center py-2 text-sm ${i > 0 ? "border-t border-edge" : ""}`}
            >
              <span className="flex-1 text-ink">{t(label)}</span>
              <span className="flex gap-1">
                {keys.map((k) => (
                  <kbd
                    key={k}
                    className="min-w-5 rounded border border-edge bg-base px-1.5 py-px text-center font-sans text-[11px] text-dim"
                  >
                    {k}
                  </kbd>
                ))}
              </span>
            </div>
          ))}
        </Card>
      </Section>

      <PageIntro>{t("appearance.storage")}</PageIntro>
    </>
  );
}
