// 助理的全部配置：观察源、接单规则、拍板与授权、主动推送。
//
// 从助理页搬过来。助理页回答的是「现在有没有事等我、它在盯什么」，
// 这些配置是偶尔才调的，和其他能力的配置放在同一层更顺 —— 不用在
// 「助理」和「设置」之间来回找。

import { useEffect, useState } from "react";
import { Switch } from "../../components/ui/Input";
import { Card, Loading, Section } from "../../components/ui/Panel";
import { type AssistantSettings, saveAssistantSettings } from "../../lib/api";
import { tr } from "../../lib/i18nContext";
import { refreshAssistant } from "../../lib/sessionOps";
import { toastError } from "../../lib/toast";
import { useStore } from "../../store";
import { RulesSection, SourcesSection } from "../assistant/AssistantSettings";
import { PushSection } from "../assistant/PushSection";
import { SuperviseSection } from "../assistant/SuperviseSection";
import { PageIntro, PageTitle } from "./AsyncBody";

export function AssistantSettingsPage() {
  const a = useStore((s) => s.assistant);
  const [busy, setBusy] = useState(false);

  // 设置页可能是在助理事件之外打开的，进来先拉一次最新状态。
  useEffect(() => {
    void refreshAssistant();
  }, []);

  if (!a) return <Loading />;

  const save = (patch: Partial<AssistantSettings>) => {
    setBusy(true);
    saveAssistantSettings({ ...a.settings, ...patch })
      .catch(toastError)
      .finally(() => setBusy(false));
  };

  return (
    <>
      <PageTitle id="assistant" fallback="助理" />
      <PageIntro>
        {tr(
          "配它盯什么、按什么规矩接活、哪些事能自己做。改完立刻生效；授权表里的例外只覆盖你改过的那几格，其余仍按默认走。",
          "Configure what it watches, how it takes work, and what it may decide alone. Changes apply immediately; exceptions in the permission table only override the cells you changed.",
        )}
      </PageIntro>
      {/* 总闸放最上面：想让它彻底停手时，第一眼就该看见。原来只有助理面板
          顶栏那枚小图标能暂停，配置搬进设置后没人找得到它。 */}
      <Section title={tr("值守", "On duty")}>
        <Card className="flex items-start gap-3">
          <Switch
            checked={!a.settings.paused}
            disabled={busy}
            onChange={(on) => save({ paused: !on })}
            label={tr("在值守", "On duty")}
          />
          <div className="min-w-0 flex-1">
            <div className="text-[12px] font-medium">
              {a.settings.paused
                ? tr("已暂停，不再接新活", "Paused — no new work")
                : tr("在值守", "On duty")}
            </div>
            <div className="mt-0.5 text-[11px] leading-relaxed text-dim">
              {tr(
                "关掉后不再检查观察源、不接新活、不主动推送；已经在跑的那一轮照常收尾。打开即刻恢复。",
                "When off, it stops checking sources, takes no new work and sends no pushes; a run already in progress finishes normally. Turning it back on takes effect immediately.",
              )}
            </div>
          </div>
        </Card>
      </Section>
      <SourcesSection
        sources={a.sources}
        busy={a.busy}
        triggers={a.triggers}
        urgent={a.urgent_sources}
      />
      <RulesSection settings={a.settings} />
      <SuperviseSection a={a} defaultOpen />
      <PushSection settings={a.settings} />
    </>
  );
}
