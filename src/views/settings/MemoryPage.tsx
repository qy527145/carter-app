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
import { isImeComposing } from "../../lib/ime";
import { refreshAssistant } from "../../lib/sessionOps";
import { toastError } from "../../lib/toast";
import { useStore } from "../../store";

type Filter = "all" | AssistantMemoryKind;

const KIND_LABEL: Record<AssistantMemoryKind, string> = {
  prefer: "偏好",
  pitfall: "坑",
  fact: "事实",
};

const KIND_HINT: Record<AssistantMemoryKind, string> = {
  prefer: "老板的习惯、口味与纠正后立下的规矩，跟人走。",
  pitfall: "这个项目踩过的坑，以及下次怎么绕开。工单复盘会自动写进来。",
  fact: "项目 / 环境事实：命令、约定、目录结构。",
};

const AUDIENCE_OPTIONS: { value: AssistantAudience; label: string }[] = [
  { value: "assistant", label: "只管对话" },
  { value: "worker", label: "工单也遵守" },
];

const KIND_OPTIONS = (Object.keys(KIND_LABEL) as AssistantMemoryKind[]).map((id) => ({
  value: id,
  label: KIND_LABEL[id],
}));

export function MemoryPage() {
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
        title="记忆"
        action={
          <Button size="sm" onClick={() => setAdding((x) => !x)}>
            <Plus size={12} />
            添加
          </Button>
        }
      >
        <p className="mb-4 max-w-xl text-[12px] leading-relaxed text-dim">
          卡特从你和它的对话、以及派出去的工单里总结出来的东西。主对话、助理对话、工单读的都是这一份，
          按项目过滤后每轮注入。<span className="text-ink">偏好</span>跟人走；
          <span className="text-ink">坑</span>与<span className="text-ink">事实</span>跟项目走。
        </p>

        {adding && <AddForm onDone={() => setAdding(false)} />}

        <div className="mb-4 flex flex-wrap items-center gap-2">
          <Segmented<Filter>
            value={filter}
            onChange={setFilter}
            options={[
              { id: "all", label: `全部 ${counts.all}` },
              { id: "prefer", label: `偏好 ${counts.prefer}` },
              { id: "pitfall", label: `坑 ${counts.pitfall}` },
              { id: "fact", label: `事实 ${counts.fact}` },
            ]}
          />
          <span className="text-[11px] text-dim">
            {filter === "all" ? "按类别分组" : KIND_HINT[filter]}
          </span>
        </div>

        {shown.length === 0 ? (
          <div className="rounded-xl bg-card px-4 py-8 text-center">
            <Brain size={18} className="mx-auto mb-2 text-dim" />
            <div className="text-[12px] text-dim">
              {memories.length === 0
                ? "还没有记下什么。在对话里说「记住……」或在建议条上点「记住」，就会出现在这里。"
                : "这一类还没有。"}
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
                      <h3 className="text-[12px] font-medium">{KIND_LABEL[kind]}</h3>
                      <span className="text-[11px] text-dim">{KIND_HINT[kind]}</span>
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

        <p className="mt-6 text-[11px] leading-relaxed text-dim">
          项目级的条目由工单收尾复盘自动写入，这里新增的默认对所有项目生效。
          一条记错的记忆会影响之后每一轮对话，拿不准就删掉。
        </p>
      </Section>

      {episodes.length > 0 && (
        <Section title="往期纪要">
          <p className="mb-2 text-[12px] leading-relaxed text-dim">
            助理对话每天（或空闲几小时后）整理成一期。原话收进存档、不再进上下文，
            留下的是这里的纪要 —— 之后的对话靠它和上面那些记忆接上前情。
          </p>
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
            ? "例如：这个仓库打包偶发 NSIS 下载哈希不匹配，重试即可"
            : kind === "fact"
              ? "例如：测试命令是 bun run test，不要单独跑 vitest"
              : "例如：周末别打扰我，线上故障除外"
        }
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (isImeComposing(e)) return;
          if (e.key === "Enter") save();
          if (e.key === "Escape") onDone();
        }}
      />
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-[11px] text-dim">类别</span>
        <Select
          className="w-32"
          value={kind}
          options={KIND_OPTIONS}
          onChange={(v) => setKind(v as AssistantMemoryKind)}
        />
        {kind === "prefer" && (
          <>
            <span className="text-[11px] text-dim">生效范围</span>
            <Select
              className="w-36"
              value={audience}
              options={AUDIENCE_OPTIONS.map((o) => ({ value: o.value, label: o.label }))}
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
          保存
        </Button>
      </div>
    </div>
  );
}

function MemoryRow({ m }: { m: AssistantMemory }) {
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
              {KIND_LABEL[kind]}
            </Badge>
            {kind === "prefer" && (
              <button
                type="button"
                title="切换这条记忆由谁遵守"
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
                {audience === "worker" ? "工单也遵守" : "只管对话"}
              </button>
            )}
            {m.project && (
              <span className="inline-flex items-center gap-0.5" title={m.project}>
                <MapPin size={9} />
                {baseName(m.project)}
              </span>
            )}
            {typeof m.confidence === "number" && m.confidence < 100 && (
              <span title="这条是推断出来的，可以改或删">推断</span>
            )}
            <span className="min-w-0 truncate" title={m.source}>
              {m.source}
            </span>
          </div>
        </div>
        <span className="flex shrink-0 gap-0.5 opacity-0 transition-opacity group-hover:opacity-100 focus-within:opacity-100">
          <IconButton title="改" onClick={() => setEditing(true)}>
            <Pencil size={12} />
          </IconButton>
          <IconButton title="删掉" onClick={() => setConfirm(true)}>
            <Trash size={12} />
          </IconButton>
        </span>
      </div>
      {confirm && (
        <ConfirmDialog
          title="删掉这条记忆"
          danger
          confirmLabel="删掉"
          message={<>之后就不再按「{m.text}」行事了。</>}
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
                who: m.role === "user" ? "你" : "助理",
                text: m.blocks
                  .filter((b) => b.kind === "text")
                  .map((b) => (b as { text: string }).text)
                  .join("\n")
                  .trim(),
              }))
              .filter((l) => l.text)
              .map((l) =>
                l.text.startsWith("【助理汇报】") || l.text.startsWith("【新事件】")
                  ? { who: "汇报", text: l.text }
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
          第 {e.number} 期 · {relTime(e.ended_at)}
        </span>
        <span className="min-w-0 flex-1 whitespace-pre-wrap text-ink/80">{e.summary}</span>
      </button>
      <Collapse open={open}>
        <div className="mt-1.5 max-h-80 space-y-1 overflow-y-auto border-l border-edge pl-3">
          {lines === null ? (
            <Loading />
          ) : lines.length === 0 ? (
            <div className="text-dim">这一期的存档读不出来。</div>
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
