// 长期记忆：卡特从对话与工单里总结出来的东西，所有会话共用。
//
// 为什么放在全局设置而不是助理面板：它已经不是「秘书的配置」了 —— 主对话、侧边聊天、
// 助理对话、派出去的工单读的都是这一张表。管理它的地方应该跟「工具 / 技能 / 定时任务」
// 同级，而不是藏在一个只能从助理页点进去的角落里。
//
// 版式按「按类别分组、每组一张便签墙」排：偏好跟人走，坑与事实跟项目走。每条都带
// 出处（哪天、从哪句话 / 哪张工单来的）和置信度，用户删之前能判断。

import { Brain, ChevronRight, MapPin, Pencil, Plus, Trash } from "lucide-react";
import { useEffect, useState } from "react";
import { Button, IconButton } from "../../components/ui/Button";
import { Input, Segmented } from "../../components/ui/Input";
import { Badge, Collapse, ConfirmDialog, Loading, Section } from "../../components/ui/Panel";
import { Select } from "../../components/ui/Select";
import {
  type AssistantAudience,
  type AssistantEpisode,
  type AssistantMemory,
  type AssistantMemoryKind,
  getAssistantEpisode,
  saveAssistantMemory,
} from "../../lib/api";
import { baseName, fullTime, relTime } from "../../lib/format";
import { useT } from "../../lib/i18n";
import { isImeComposing } from "../../lib/ime";
import { refreshAssistant } from "../../lib/sessionOps";
import { toastError } from "../../lib/toast";
import { useStore } from "../../store";

type Filter = "all" | AssistantMemoryKind;

const KIND_LABEL: Record<AssistantMemoryKind, string> = {
  prefer: "memory.kind.prefer",
  pitfall: "memory.kind.pitfall",
  fact: "memory.kind.fact",
};

const KIND_HINT: Record<AssistantMemoryKind, string> = {
  prefer: "memory.hint.prefer",
  pitfall: "memory.hint.pitfall",
  fact: "memory.hint.fact",
};

const AUDIENCE_KEYS: { value: AssistantAudience; key: string }[] = [
  { value: "assistant", key: "memory.audience.chat" },
  { value: "worker", key: "memory.audience.worker" },
];

export function MemoryPage() {
  const t = useT();
  const a = useStore((s) => s.assistant);
  const [filter, setFilter] = useState<Filter>("all");
  const [adding, setAdding] = useState(false);

  useEffect(() => {
    if (!a) void refreshAssistant();
  }, [a]);

  if (!a) return <Loading />;

  const memories = a.memories ?? [];
  const episodes = a.episodes ?? [];
  const shown =
    filter === "all" ? memories : memories.filter((m) => (m.kind ?? "prefer") === filter);
  const counts: Record<Filter, number> = {
    all: memories.length,
    prefer: memories.filter((m) => (m.kind ?? "prefer") === "prefer").length,
    pitfall: memories.filter((m) => m.kind === "pitfall").length,
    fact: memories.filter((m) => m.kind === "fact").length,
  };

  return (
    <>
      <Section
        title={t("memory.title")}
        action={
          <Button size="sm" onClick={() => setAdding((x) => !x)}>
            <Plus size={12} />
            {t("memory.add")}
          </Button>
        }
      >
        <p className="mb-4 max-w-xl text-[12px] leading-relaxed text-dim">{t("memory.intro")}</p>

        {adding && <AddForm onDone={() => setAdding(false)} />}

        <div className="mb-4 flex flex-wrap items-center gap-2">
          <Segmented<Filter>
            value={filter}
            onChange={setFilter}
            options={[
              { id: "all", label: t("memory.filter.all", { n: counts.all }) },
              { id: "prefer", label: t("memory.filter.prefer", { n: counts.prefer }) },
              { id: "pitfall", label: t("memory.filter.pitfall", { n: counts.pitfall }) },
              { id: "fact", label: t("memory.filter.fact", { n: counts.fact }) },
            ]}
          />
          <span className="text-[11px] text-dim">
            {filter === "all" ? t("memory.grouped") : t(KIND_HINT[filter])}
          </span>
        </div>

        {shown.length === 0 ? (
          <div className="rounded-xl bg-card px-4 py-8 text-center">
            <Brain size={18} className="mx-auto mb-2 text-dim" />
            <div className="text-[12px] text-dim">
              {memories.length === 0 ? t("memory.emptyAll") : t("memory.emptyKind")}
            </div>
          </div>
        ) : (
          <div className="space-y-6">
            {(Object.keys(KIND_LABEL) as AssistantMemoryKind[])
              .filter((k) => filter === "all" || filter === k)
              .map((kind) => {
                const rows = shown.filter((m) => (m.kind ?? "prefer") === kind);
                if (rows.length === 0) return null;
                return (
                  <div key={kind}>
                    <div className="mb-2 flex items-baseline gap-2">
                      <h3 className="text-[12px] font-medium">{t(KIND_LABEL[kind])}</h3>
                      <span className="text-[11px] text-dim">{t(KIND_HINT[kind])}</span>
                      <span className="ml-auto text-[10px] tabular-nums text-dim">
                        {rows.length}
                      </span>
                    </div>
                    <div className="space-y-1.5">
                      {rows.map((m) => (
                        <MemoryRow key={m.id} m={m} />
                      ))}
                    </div>
                  </div>
                );
              })}
          </div>
        )}

        <p className="mt-6 text-[11px] leading-relaxed text-dim">{t("memory.footer")}</p>
      </Section>

      {episodes.length > 0 && (
        <Section title={t("memory.episodes")}>
          <p className="mb-2 text-[12px] leading-relaxed text-dim">{t("memory.episodesHint")}</p>
          <div className="space-y-1">
            {[...episodes].reverse().map((e) => (
              <EpisodeRow key={e.number} e={e} />
            ))}
          </div>
        </Section>
      )}
    </>
  );
}

function AddForm({ onDone }: { onDone: () => void }) {
  const t = useT();
  const [text, setText] = useState("");
  const [kind, setKind] = useState<AssistantMemoryKind>("prefer");
  const [audience, setAudience] = useState<AssistantAudience>("assistant");
  const [busy, setBusy] = useState(false);
  const save = () => {
    const t = text.trim();
    if (!t) return;
    setBusy(true);
    saveAssistantMemory(null, t, kind === "prefer" ? audience : "worker", kind)
      .then(() => {
        setText("");
        onDone();
      })
      .catch(toastError)
      .finally(() => setBusy(false));
  };
  return (
    <div className="mb-4 space-y-2 rounded-xl bg-card p-3">
      <Input
        autoFocus
        value={text}
        placeholder={
          kind === "pitfall"
            ? t("memory.placeholder.pitfall")
            : kind === "fact"
              ? t("memory.placeholder.fact")
              : t("memory.placeholder.prefer")
        }
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (isImeComposing(e)) return;
          if (e.key === "Enter") save();
          if (e.key === "Escape") onDone();
        }}
      />
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-[11px] text-dim">{t("memory.kindLabel")}</span>
        <Select
          className="w-32"
          value={kind}
          options={(Object.keys(KIND_LABEL) as AssistantMemoryKind[]).map((id) => ({
            value: id,
            label: t(KIND_LABEL[id]),
          }))}
          onChange={(v) => setKind(v as AssistantMemoryKind)}
        />
        {kind === "prefer" && (
          <>
            <span className="text-[11px] text-dim">{t("memory.scope")}</span>
            <Select
              className="w-36"
              value={audience}
              options={AUDIENCE_KEYS.map((o) => ({ value: o.value, label: t(o.key) }))}
              onChange={(v) => setAudience(v as AssistantAudience)}
            />
          </>
        )}
        <Button
          size="sm"
          variant="primary"
          className="ml-auto"
          disabled={busy || !text.trim()}
          onClick={save}
        >
          {t("common.save")}
        </Button>
      </div>
    </div>
  );
}

function MemoryRow({ m }: { m: AssistantMemory }) {
  const t = useT();
  const [editing, setEditing] = useState(false);
  const [text, setText] = useState(m.text);
  const [confirm, setConfirm] = useState(false);
  const kind = m.kind ?? "prefer";
  const audience = m.audience ?? "assistant";
  const save = () => {
    const t = text.trim();
    if (!t || t === m.text) {
      setEditing(false);
      return;
    }
    saveAssistantMemory(m.id, t)
      .then(() => setEditing(false))
      .catch(toastError);
  };
  return (
    <div className="group rounded-lg bg-card px-3 py-2">
      <div className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          {editing ? (
            <Input
              autoFocus
              value={text}
              onChange={(e) => setText(e.target.value)}
              onBlur={save}
              onKeyDown={(e) => {
                if (isImeComposing(e)) return;
                if (e.key === "Enter") save();
                if (e.key === "Escape") {
                  setText(m.text);
                  setEditing(false);
                }
              }}
            />
          ) : (
            <div className="text-[13px] leading-relaxed text-ink">{m.text}</div>
          )}
          <div className="mt-1 flex flex-wrap items-center gap-1.5 text-[10px] text-dim">
            <Badge tone={kind === "pitfall" ? "orange" : kind === "fact" ? "blue" : undefined}>
              {t(KIND_LABEL[kind])}
            </Badge>
            {kind === "prefer" && (
              <button
                type="button"
                title={t("memory.toggleAudience")}
                className={`rounded px-1 py-0.5 transition-colors hover:bg-ink/[0.06] hover:text-ink ${
                  audience === "worker" ? "text-accent" : ""
                }`}
                onClick={() =>
                  saveAssistantMemory(
                    m.id,
                    m.text,
                    audience === "worker" ? "assistant" : "worker",
                  ).catch(toastError)
                }
              >
                {audience === "worker" ? t("memory.audience.worker") : t("memory.audience.chat")}
              </button>
            )}
            {m.project && (
              <span className="inline-flex items-center gap-0.5" title={m.project}>
                <MapPin size={9} />
                {baseName(m.project)}
              </span>
            )}
            {typeof m.confidence === "number" && m.confidence < 100 && (
              <span title={t("memory.inferredTip")}>{t("memory.inferred")}</span>
            )}
            <span className="min-w-0 truncate" title={m.source}>
              {m.source}
            </span>
          </div>
        </div>
        <span className="flex shrink-0 gap-0.5 opacity-0 transition-opacity group-hover:opacity-100 focus-within:opacity-100">
          <IconButton title={t("memory.edit")} onClick={() => setEditing(true)}>
            <Pencil size={12} />
          </IconButton>
          <IconButton title={t("memory.remove")} onClick={() => setConfirm(true)}>
            <Trash size={12} />
          </IconButton>
        </span>
      </div>
      {confirm && (
        <ConfirmDialog
          title={t("memory.deleteTitle")}
          danger
          confirmLabel={t("memory.remove")}
          message={t("memory.deleteMessage", { text: m.text })}
          onCancel={() => setConfirm(false)}
          onConfirm={() => {
            setConfirm(false);
            saveAssistantMemory(m.id, "").catch(toastError);
          }}
        />
      )}
    </div>
  );
}

/** 一期的纪要；点开看那一期的原话（往期存档）。 */
function EpisodeRow({ e }: { e: AssistantEpisode }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const [lines, setLines] = useState<{ who: string; text: string }[] | null>(null);
  const toggle = () => {
    const next = !open;
    setOpen(next);
    if (next && lines === null) {
      getAssistantEpisode(e.number)
        .then((msgs) =>
          setLines(
            msgs
              .map((m) => ({
                who: m.role === "user" ? t("mem.you") : t("mem.assistant"),
                text: m.blocks
                  .filter((b) => b.kind === "text")
                  .map((b) => (b as { text: string }).text)
                  .join("\n")
                  .trim(),
              }))
              .filter((l) => l.text)
              .map((l) =>
                l.text.startsWith("【助理汇报】") || l.text.startsWith("【新事件】")
                  ? { who: t("mem.report"), text: l.text }
                  : l,
              ),
          ),
        )
        .catch((err) => {
          setLines([]);
          toastError(err);
        });
    }
  };
  return (
    <div className="rounded-lg bg-card px-3 py-2 text-[11px]">
      <button onClick={toggle} className="flex w-full items-start gap-2 text-left">
        <ChevronRight
          size={11}
          className={`mt-0.5 shrink-0 text-dim transition-transform ${open ? "rotate-90" : ""}`}
        />
        <span
          className="shrink-0 text-dim"
          title={`${fullTime(e.started_at)} ~ ${fullTime(e.ended_at)}`}
        >
          {t("mem.episode", { n: e.number, time: relTime(e.ended_at) })}
        </span>
        <span className="min-w-0 flex-1 whitespace-pre-wrap text-ink/80">{e.summary}</span>
      </button>
      <Collapse open={open}>
        <div className="mt-1.5 max-h-80 space-y-1 overflow-y-auto border-l border-edge pl-3">
          {lines === null ? (
            <Loading />
          ) : lines.length === 0 ? (
            <div className="text-dim">{t("mem.archiveMissing")}</div>
          ) : (
            lines.map((l, i) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: 存档只读，同一句话可以重复出现
              <div key={i} className="whitespace-pre-wrap leading-relaxed">
                <span className="mr-1.5 shrink-0 text-dim">{l.who}</span>
                <span className="text-ink/80">{l.text}</span>
              </div>
            ))
          )}
        </div>
      </Collapse>
    </div>
  );
}
