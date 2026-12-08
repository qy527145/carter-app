// 扩展：不执行代码的两条界面扩展路径。
//
// 为什么不做插件 API：能跑脚本的插件要沙箱、要权限模型、要版本契约，而这里真正
// 需要的只是「多一个入口」和「改一点样式」。前者用快捷动作（一句话 + 一段提示词），
// 后者用一张 custom.css —— 两者用户都读得懂，改坏了也能自己撤回。
//
// 这两条都不碰模型与工具：动作只是把文字填进输入框，样式只覆盖外观。

import { useState } from "react";
import { Button } from "../../components/ui/Button";
import { Card, Section } from "../../components/ui/Panel";
import { type QuickAction, setAppSettings } from "../../lib/api";
import { useT } from "../../lib/i18n";
import { toastError, toastOk } from "../../lib/toast";
import { useStore } from "../../store";
import { PageIntro, PageTitle } from "./AsyncBody";

/** 文本 ↔ 动作列表：一行一条，`标题 | 提示词`。竖线比 JSON 更适合手写。 */
function parseActions(text: string): QuickAction[] {
  return text
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith("#"))
    .map((line) => {
      const at = line.indexOf("|");
      if (at < 0) return { title: line, prompt: line };
      return { title: line.slice(0, at).trim(), prompt: line.slice(at + 1).trim() };
    })
    .filter((a) => a.title && a.prompt);
}

function formatActions(actions: QuickAction[]): string {
  return actions.map((a) => `${a.title} | ${a.prompt}`).join("\n");
}

export function ExtensionsPage() {
  const t = useT();
  const settings = useStore((s) => s.settings);
  const setSettings = useStore((s) => s.setSettings);
  const appHome = useStore((s) => s.appInfo?.app_home ?? "~/.carter-app");
  const [draft, setDraft] = useState(() => formatActions(settings?.quick_actions ?? []));
  const [saving, setSaving] = useState(false);

  if (!settings) return null;

  const parsed = parseActions(draft);

  const save = async () => {
    const next = { ...settings, quick_actions: parsed };
    setSettings(next);
    setSaving(true);
    try {
      await setAppSettings(next);
      toastOk(
        parsed.length ? t("extensions.saved", { n: parsed.length }) : t("extensions.cleared"),
      );
    } catch (e) {
      toastError(e);
    } finally {
      setSaving(false);
    }
  };

  return (
    <>
      <PageTitle id="extensions" fallback="扩展" className="mb-4" />

      <PageIntro>{t("extensions.intro")}</PageIntro>

      <Section title={t("extensions.actions")}>
        <Card>
          <p className="mb-2 text-[11px] leading-relaxed text-dim">{t("extensions.actionsHint")}</p>
          <textarea
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            spellCheck={false}
            rows={5}
            placeholder={t("extensions.actionsPlaceholder")}
            className="mono block w-full resize-y rounded-lg bg-elevated px-3 py-2 text-xs text-ink outline-none placeholder:text-dim/50"
          />
          <div className="mt-2 flex items-center gap-2">
            <Button variant="primary" size="sm" disabled={saving} onClick={() => void save()}>
              {t("common.save")}
            </Button>
            <span className="text-[11px] text-dim">
              {parsed.length
                ? t("extensions.actionsActive", { n: parsed.length })
                : t("extensions.actionsOff")}
            </span>
          </div>
        </Card>
      </Section>

      <Section title={t("extensions.style")}>
        <Card>
          <p className="text-[11px] leading-relaxed text-dim">
            {t("extensions.styleHint", { path: appHome })}
          </p>
        </Card>
      </Section>
    </>
  );
}
