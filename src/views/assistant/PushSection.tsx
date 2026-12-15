// 主动推送：让助理按你的画像自己找资讯，挑高度匹配的推给你。
//
// 默认关。它不是「定时给我发新闻」，而是「有值得你看的才说一声」—— 所以这里只有
// 三个旋钮：开不开、多久找一次、一天最多几条；再加一份可选的额外关注。
// 找什么、怎么找、推不推，由助理按档案（画像 / 偏好 / 纠正 / 手头的事）与近期工单
// 自己判断 —— **不需要订阅主题**。

import { ChevronRight, Plus, Sparkles, X } from "lucide-react";
import { useState } from "react";
import { Input } from "../../components/ui/Input";
import { Collapse, Section } from "../../components/ui/Panel";
import { type AssistantSettings, pushAssistantNow, saveAssistantSettings } from "../../lib/api";
import { tr } from "../../lib/i18nContext";
import { useSecretaryName } from "../../lib/secretaryName";
import { toastError, toastOk } from "../../lib/toast";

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
          {summary} ·{" "}
          {tr("按你的档案自己挑，不用订阅主题", "picks by your profile, no topics to subscribe")}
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

          <p className="text-[10px] leading-relaxed text-dim">
            {tr(
              "依据：日记整理出来的档案（画像 / 偏好 / 纠正 / 手头的事）与近期工单。不用在这里订阅主题 —— 它自己判断什么对你值得看；没有值得推的就什么都不发。",
              "Based on your archive (profile / preferences / corrections / current work) and recent tickets. No topics to subscribe — it decides what is worth your time, and stays silent when nothing is.",
            )}
          </p>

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
                "额外关注（可以不填 —— 不填就完全按你的档案判断）",
                "Extra interests (optional — empty means it goes entirely by your archive)",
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
                <span className="text-[11px] text-dim/70">
                  {tr("没有额外关注 —— 按档案判断", "Nothing extra — it goes by your archive")}
                </span>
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
                placeholder={tr("可不填。比如某家公司、某个方向", "Optional. A company, a field")}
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

          <button
            type="button"
            disabled={!push.enabled}
            onClick={() =>
              pushAssistantNow()
                .then(() =>
                  toastOk(
                    tr(
                      "让它去找了，有值得看的会推一条到对话里",
                      "It's looking; anything worth reading lands in the chat",
                    ),
                  ),
                )
                .catch(toastError)
            }
            className="flex items-center gap-1.5 rounded-lg px-2 py-1 text-[11px] text-dim transition-colors hover:bg-ink/5 hover:text-ink disabled:cursor-not-allowed disabled:opacity-40"
            title={tr("跳过间隔，现在就找一轮", "Skip the interval and look now")}
          >
            <Sparkles size={12} />
            {tr("现在找一条", "Find one now")}
          </button>
        </div>
      </Collapse>
    </Section>
  );
}

function hours(mins: number): string {
  if (mins % 60 === 0) return tr(`${mins / 60} 小时`, `${mins / 60} h`);
  return tr(`${mins} 分钟`, `${mins} min`);
}
