// 助理的全部配置：观察源、接单规则、拍板与授权、主动推送。
//
// 从助理页搬过来。助理页回答的是「现在有没有事等我、它在盯什么」，
// 这些配置是偶尔才调的，和其他能力的配置放在同一层更顺 —— 不用在
// 「助理」和「设置」之间来回找。

import { useEffect, useRef, useState } from "react";
import { Input, Switch } from "../../components/ui/Input";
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
  const [draftName, setDraftName] = useState("");

  // 设置页可能是在助理事件之外打开的，进来先拉一次最新状态。
  useEffect(() => {
    void refreshAssistant();
  }, []);

  // 别处改了名字（助理面板页、对话里）要跟着回来；输入中的草稿不能被覆盖，
  // 所以只在没在编辑时同步 —— 失焦时草稿本来就已经提交或复原。
  const [editingName, setEditingName] = useState(false);
  useEffect(() => {
    if (!editingName) setDraftName(a?.settings.name ?? "");
  }, [a?.settings.name, editingName]);

  // Esc 要的是「撤销」，可它同时会让输入框失焦，失焦又走一遍提交 ——
  // 用一个标记把这一次提交挡掉，不然按了 Esc 反而把改到一半的名字存了下去。
  const cancelledName = useRef(false);

  if (!a) return <Loading />;

  const save = (patch: Partial<AssistantSettings>) => {
    setBusy(true);
    saveAssistantSettings({ ...a.settings, ...patch })
      .catch(toastError)
      .finally(() => setBusy(false));
  };

  const commitName = () => {
    setEditingName(false);
    if (cancelledName.current) {
      cancelledName.current = false;
      setDraftName(a.settings.name);
      return;
    }
    const next = draftName.trim();
    if (!next || next === a.settings.name) {
      setDraftName(a.settings.name);
      return;
    }
    save({ name: next });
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
        <Card className="space-y-3">
          <div className="flex items-start gap-3">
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
          </div>
          {/* 称呼也放这儿：原来只有助理面板页能改名，那页现在没有入口 ——
              名字又是所有界面都在用的，至少得有一处固定能改的地方。 */}
          <div className="flex flex-wrap items-center gap-2 border-t border-edge pt-3">
            <span className="shrink-0 text-[11px] text-dim">{tr("称呼", "Name")}</span>
            {/* 宽度交给外面这层：`Input` 自己带 `w-full`，同名工具类谁生效取决于
                样式表里的顺序，直接写 `w-40` 不稳。 */}
            <div className="w-40">
              <Input
                value={draftName}
                maxLength={12}
                disabled={busy}
                aria-label={tr("助理的名字", "The assistant's name")}
                className="h-7 px-2 py-0.5 text-[12px]"
                onFocus={() => setEditingName(true)}
                onChange={(e) => setDraftName(e.target.value)}
                onBlur={commitName}
                onKeyDown={(e) => {
                  if (e.key === "Enter") e.currentTarget.blur();
                  if (e.key === "Escape") {
                    cancelledName.current = true;
                    e.currentTarget.blur();
                  }
                }}
              />
            </div>
            <span className="text-[10px] text-dim">
              {tr(
                "最多 12 个字，对话、侧栏、工作台都跟着改。",
                "Up to 12 characters; the chat, sidebar and workbench all follow.",
              )}
            </span>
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
