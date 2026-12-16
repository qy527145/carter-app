// 「变更」设置页：底栏那条「变更 N 个文件」清单的规则。
//
// 三层忽略规则里，只有最后一层是可配的：
// 1. 固定规则（这里展示，不可改）—— 构建产物与依赖目录；
// 2. `.gitignore`（git 仓库里自动生效，不用也不该在这里配）；
// 3. 这里的额外规则 —— 这个项目特有的、不想看见的产物。
//
// 固定规则从后端拿，不在前端抄一份：界面上写着「会忽略」而实际没忽略，比
// 不展示更糟（与工具页同一个道理）。

import { useState } from "react";
import { Button } from "../../components/ui/Button";
import { Switch, Textarea } from "../../components/ui/Input";
import { Card, Section } from "../../components/ui/Panel";
import { type AppSettings, changeRules, setAppSettings } from "../../lib/api";
import { useT } from "../../lib/i18n";
import { toastError } from "../../lib/toast";
import { useAsync } from "../../lib/useAsync";
import { useStore } from "../../store";
import { AsyncBody, PageIntro, PageTitle } from "./AsyncBody";

export function ChangesPage() {
  const t = useT();
  const settings = useStore((s) => s.settings);
  const setSettings = useStore((s) => s.setSettings);
  const rules = useAsync(changeRules, []);
  // `null` = 跟着已保存的设置走；用户一编辑就变成草稿。保存成功后回到 `null`，
  // 免得界面上留着一份「看起来已保存、其实不是」的文本。
  const [draft, setDraft] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  if (!settings) return null;

  const saved = settings.changes_ignore.join("\n");
  const value = draft ?? saved;
  const dirty = value !== saved;

  async function save() {
    // 闭包里拿不到组件体上那次 `if (!settings)` 的收窄，这里再挡一次。
    if (!settings) return;
    const patterns = value
      .split("\n")
      .map((s) => s.trim())
      .filter((s) => s !== "" && !s.startsWith("#"));
    const next: AppSettings = { ...settings, changes_ignore: patterns };
    setSettings(next);
    setSaving(true);
    try {
      await setAppSettings(next);
      setDraft(null);
    } catch (e) {
      // 存不下就回滚，否则用户以为规则生效了，重启又回来。
      setSettings(settings);
      toastError(e);
    } finally {
      setSaving(false);
    }
  }

  return (
    <>
      <PageTitle id="changes" fallback="变更" className="mb-4" />

      <PageIntro>{t("changes.intro")}</PageIntro>

      <Section title={t("changes.scope")}>
        <Card>
          <div className="flex items-start gap-3">
            <div className="flex-1">
              <div className="text-sm text-ink">{t("changes.toolsOnly")}</div>
              <div className="mt-0.5 text-[11px] leading-relaxed text-dim">
                {t("changes.toolsOnlyHint")}
              </div>
            </div>
            <Switch
              label={t("changes.toolsOnly")}
              checked={settings.changes_tools_only ?? false}
              onChange={(v) => {
                const next: AppSettings = { ...settings, changes_tools_only: v };
                setSettings(next);
                setAppSettings(next).catch(toastError);
              }}
            />
          </div>
        </Card>
      </Section>

      <Section title={t("changes.extra")}>
        <Card>
          <div className="mb-2 text-xs leading-relaxed text-dim">{t("changes.extraHint")}</div>
          <Textarea
            mono
            rows={8}
            value={value}
            onChange={(e) => setDraft(e.target.value)}
            placeholder={t("changes.extraPlaceholder")}
          />
          <div className="mt-3 flex items-center justify-end gap-2">
            {dirty && <span className="text-[11px] text-dim">{t("changes.unsaved")}</span>}
            <Button
              variant="primary"
              size="sm"
              disabled={!dirty || saving}
              onClick={() => void save()}
            >
              {saving ? t("common.saving") : t("common.save")}
            </Button>
          </div>
        </Card>
      </Section>

      <Section title={t("changes.always")}>
        <Card>
          <div className="mb-2 text-xs leading-relaxed text-dim">{t("changes.alwaysHint")}</div>
          <AsyncBody state={rules} empty={null}>
            {(r) => (
              <div className="space-y-2">
                <div>
                  <div className="mb-1 text-[11px] text-dim">{t("changes.dirs")}</div>
                  <div className="flex flex-wrap gap-1">
                    {r.dirs.map((d) => (
                      <span
                        key={d}
                        className="mono rounded bg-bubble px-1.5 py-0.5 text-[11px] text-ink"
                      >
                        {d}
                      </span>
                    ))}
                  </div>
                </div>
                {r.files.length > 0 && (
                  <div>
                    <div className="mb-1 text-[11px] text-dim">{t("changes.files")}</div>
                    <div className="flex flex-wrap gap-1">
                      {r.files.map((f) => (
                        <span
                          key={f}
                          className="mono rounded bg-bubble px-1.5 py-0.5 text-[11px] text-ink"
                        >
                          {f}
                        </span>
                      ))}
                    </div>
                  </div>
                )}
              </div>
            )}
          </AsyncBody>
        </Card>
      </Section>

      <Section title={t("changes.git")}>
        <Card>
          <div className="space-y-2 text-xs leading-relaxed text-dim">
            <p>{t("changes.gitHint")}</p>
            <p>{t("changes.turnHint")}</p>
            <p>{t("changes.noGitHint")}</p>
          </div>
        </Card>
      </Section>
    </>
  );
}
