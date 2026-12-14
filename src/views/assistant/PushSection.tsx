// 主动推送：让助理按你的画像自己找资讯，挑高度匹配的推给你。
//
// 默认关。它不是「定时给我发新闻」，而是「有值得你看的才说一声」—— 所以这里只有
// 三个旋钮：开不开、多久找一次、一天最多几条；再加一份手写的兴趣主题。
// 找什么、怎么找、推不推，由助理按长期记忆里的画像自己判断。

import { ChevronRight, Plus, X } from "lucide-react";
import { useState } from "react";
import { Input } from "../../components/ui/Input";
import { Collapse, Section } from "../../components/ui/Panel";
import { type AssistantSettings, saveAssistantSettings } from "../../lib/api";
import { tr } from "../../lib/i18nContext";
import { useSecretaryName } from "../../lib/secretaryName";
import { toastError } from "../../lib/toast";

export function PushSection({ settings }: { settings: AssistantSettings }) {
  const name = useSecretaryName();
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState("");

  const push = settings.push ?? {
    enabled: false,
    every_minutes: 360,
    daily_max: 3,
    topics: [],
  };
  const save = (patch: Partial<typeof push>) => {
    saveAssistantSettings({ ...settings, push: { ...push, ...patch } }).catch(toastError);
  };

  const summary = push.enabled
    ? tr(
        `开着 · 每 ${hours(push.every_minutes)} 找一次 · 一天最多 ${push.daily_max} 条`,
        `On · every ${hours(push.every_minutes)} · at most ${push.daily_max}/day`,
      )
    : tr("关着", "Off");

  const addTopic = () => {
    const t = draft.trim();
    if (!t || push.topics.includes(t)) return;
    save({ topics: [...push.topics, t] });
    setDraft("");
  };

  return (
    <Section>
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        className="flex w-full items-center gap-2 rounded-lg px-1 py-1 text-left hover:bg-ink/[0.03]"
      >
        <ChevronRight
          size={12}
          className={`shrink-0 text-dim transition-transform ${open ? "rotate-90" : ""}`}
        />
        <span className="text-sm font-medium">{tr("主动推送", "Proactive pushes")}</span>
        <span className="min-w-0 truncate text-[11px] text-dim">
          {summary} · {tr("按你的画像挑资讯", "picks news by your profile")}
        </span>
      </button>
      <Collapse open={open}>
        <div className="mt-3 space-y-3 border-l border-edge pl-3">
          <label className="flex items-center gap-2 text-[12px]">
            <input
              type="checkbox"
              checked={push.enabled}
              onChange={(e) => save({ enabled: e.target.checked })}
            />
            <span>{tr(`让${name}主动推给我资讯`, `Let ${name} push news to me`)}</span>
            <span className="text-[10px] text-dim">
              {tr("关掉之后不再检索，也不占时间", "Off means no research at all")}
            </span>
          </label>

          <div className="flex flex-wrap items-center gap-2">
            <span className="text-[11px] text-dim">{tr("多久找一次", "How often")}</span>
            <Input
              value={String(push.every_minutes)}
              onChange={(e) => {
                const n = Number(e.target.value);
                if (Number.isFinite(n) && n >= 30) save({ every_minutes: n });
              }}
              className="w-24"
            />
            <span className="text-[10px] text-dim">{tr("分钟", "minutes")}</span>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <span className="text-[11px] text-dim">{tr("一天最多", "At most per day")}</span>
            <Input
              value={String(push.daily_max)}
              onChange={(e) => {
                const n = Number(e.target.value);
                if (Number.isFinite(n) && n >= 0) save({ daily_max: n });
              }}
              className="w-20"
            />
            <span className="text-[10px] text-dim">
              {tr("宁可少推，别把对话刷成信息流", "Fewer is better")}
            </span>
          </div>

          <div>
            <div className="mb-1 text-[11px] text-dim">
              {tr(
                "兴趣主题（可不填 —— 不填就只看它对你的了解）",
                "Topics (optional — empty means it goes by what it knows about you)",
              )}
            </div>
            <div className="mb-1.5 flex flex-wrap gap-1.5">
              {push.topics.map((t) => (
                <span
                  key={t}
                  className="flex items-center gap-1 rounded-full bg-ink/[0.06] px-2 py-0.5 text-[11px]"
                >
                  {t}
                  <button
                    type="button"
                    onClick={() => save({ topics: push.topics.filter((x) => x !== t) })}
                    className="text-dim hover:text-ink"
                    title={tr("删掉", "Remove")}
                  >
                    <X size={10} />
                  </button>
                </span>
              ))}
              {push.topics.length === 0 && (
                <span className="text-[11px] text-dim/70">{tr("还没有主题", "No topics yet")}</span>
              )}
            </div>
            <div className="flex items-center gap-1.5">
              <Input
                value={draft}
                onChange={(e) => setDraft(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    addTopic();
                  }
                }}
                placeholder={tr(
                  "比如：AI 编程工具、桌面客户端",
                  "e.g. AI coding tools, desktop clients",
                )}
                className="flex-1"
              />
              <button
                type="button"
                onClick={addTopic}
                className="rounded-lg px-2 py-1 text-[11px] text-dim hover:bg-ink/5 hover:text-ink"
              >
                <Plus size={12} />
              </button>
            </div>
          </div>

          <p className="text-[10px] leading-relaxed text-dim">
            {tr(
              "推出来的东西会进和它的对话，你可以直接接着问。没有值得推的，它会什么都不发。",
              "Pushes land in your chat with it, so you can just keep asking. Nothing worth sending means silence.",
            )}
          </p>
        </div>
      </Collapse>
    </Section>
  );
}

function hours(mins: number): string {
  if (mins % 60 === 0) return tr(`${mins / 60} 小时`, `${mins / 60} h`);
  return tr(`${mins} 分钟`, `${mins} min`);
}
