// 模型页：把全部渠道下的 `provider/model` 摊平成一张表。
//
// 与「渠道」页的分工：渠道页管的是「怎么连上游」，模型页管的是「有哪些模型、
// 它们各自是什么规格、默认用哪个」。同一个模型定义在两处都能看到，但只有这里
// 会把 models.dev 的元数据解出来 —— 上下文窗口、能力、定价。
//
// ## 几十条模型时怎么找、怎么看
//
// 一屏放不下十几张卡片，所以这一页靠三样东西：
//
// 1. **顶上的「主 / 副」一栏**：不用滚就知道此刻谁是主、谁是副，点一下滚到那一条。
// 2. **搜索框**：引用、显示名、实际模型名、meta、能力名都能搜，结果按渠道分组。
// 3. **每张卡片上的两个角色标记**：既是状态也是开关，选中的填色 —— 它们右对齐，
//    所以滚动时能顺着同一列扫出「哪一张是主」，不必读每一行的字。

import {
  CheckCircle2,
  CircleAlert,
  Download,
  FlaskConical,
  Loader2,
  Pencil,
  Plus,
  Search,
  Star,
  X,
  Zap,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { Button, IconButton } from "../../components/ui/Button";
import { Input, Segmented, Switch } from "../../components/ui/Input";
import { Badge } from "../../components/ui/Panel";
import {
  type CompactionSettings,
  getCompaction,
  getMaxOutputTokens,
  listModels,
  type ModelProbe,
  type ModelRow,
  refreshModelCatalog,
  sendCommand,
  setCompaction,
  setDefaultModel,
  setFastModel,
  setMaxOutputTokens,
  testModel,
} from "../../lib/api";
import { capabilityLabel, fmtPrice, fmtTokens } from "../../lib/format";
import { useT } from "../../lib/i18n";
import { matchModels } from "../../lib/modelSearch";
import { reasoningDisplay } from "../../lib/protocols";
import { toastError, toastOk } from "../../lib/toast";
import { useAsync } from "../../lib/useAsync";
import { useStore } from "../../store";
import { AsyncBody, PageIntro, PageTitle } from "./AsyncBody";
import { ModelEditor } from "./ModelEditor";

/** 角色。主模型不能空（总有新对话要用），副模型可以。 */
type Role = "main" | "fast";

/**
 * 「主 / 副」标记，兼开关。
 *
 * 每张卡片上都有这两个位置 —— 不是只在设了的那张上冒出来 —— 这样任意一段列表里
 * 都能对照「我是谁、隔壁是谁」；选中的那个填色，未选中的安静地躺在那里。
 *
 * 已经是主模型时不给 `onClick`：主模型没有「取消」，总不能让它空着。
 */
function RoleTag({
  role,
  on,
  onClick,
  title,
}: {
  role: Role;
  on: boolean;
  onClick?: () => void;
  title: string;
}) {
  const t = useT();
  const Icon = role === "main" ? Star : Zap;
  const label = role === "main" ? t("models.roleMain") : t("models.roleFast");
  const look = on
    ? role === "main"
      ? "bg-tone-blue-soft text-tone-blue"
      : "bg-tone-violet-soft text-tone-violet"
    : "text-dim hover:bg-ink/5 hover:text-ink";
  const cls = `inline-flex shrink-0 items-center gap-1 rounded px-2 py-1 text-[10px] font-medium ${look}`;
  const inner = (
    <>
      <Icon size={10} className="icon-optical shrink-0" />
      {label}
    </>
  );

  if (!onClick) {
    return (
      <span className={cls} title={title}>
        {inner}
      </span>
    );
  }
  return (
    <button
      type="button"
      className={`${cls} carter-press`}
      title={title}
      aria-pressed={on}
      onClick={onClick}
    >
      {inner}
    </button>
  );
}

function fmtLatency(ms: number): string {
  return ms < 1000 ? `${ms} ms` : `${(ms / 1000).toFixed(1)} s`;
}

function ModelCard({
  m,
  flash,
  onSetDefault,
  onSetFast,
  onEdit,
}: {
  m: ModelRow;
  /** 刚被「定位」过：短暂描一圈，免得滚过去还找不着。 */
  flash: boolean;
  onSetDefault: () => void;
  onSetFast: () => void;
  onEdit: () => void;
}) {
  const t = useT();
  // 连通性测试：`null` = 还没测过（或正在测），`probing` 时按钮转圈并禁用。
  const [probe, setProbe] = useState<ModelProbe | null>(null);
  const [probing, setProbing] = useState(false);

  function test() {
    setProbing(true);
    setProbe(null);
    testModel(m.reference)
      .then(setProbe)
      .catch((e) => setProbe({ ok: false, latency_ms: 0, reply: null, error: String(e) }))
      .finally(() => setProbing(false));
  }

  // 主模型比副模型重要：两个都占时左边那条给主。
  const edge = m.is_default
    ? "border-l-[3px] border-l-tone-blue"
    : m.is_fast
      ? "border-l-[3px] border-l-tone-violet"
      : "";

  return (
    <div
      data-model-ref={m.reference}
      className={`rounded-xl border border-edge bg-card px-4 py-3 transition-shadow ${edge} ${
        flash ? "ring-2 ring-tone-blue/40" : ""
      }`}
    >
      <div className="flex items-center gap-1.5">
        <span className="mono min-w-0 flex-1 truncate text-sm text-ink" title={m.reference}>
          {m.reference}
        </span>
        <RoleTag
          role="main"
          on={m.is_default}
          onClick={m.is_default ? undefined : onSetDefault}
          title={m.is_default ? t("models.roleMainOn") : t("models.setDefaultTip")}
        />
        <RoleTag
          role="fast"
          on={m.is_fast}
          onClick={onSetFast}
          title={m.is_fast ? t("models.clearFastTip") : t("models.setFastTip")}
        />
        <Badge>{m.protocol}</Badge>
        <button
          type="button"
          onClick={test}
          disabled={probing}
          title={t("models.testTip")}
          className="carter-press inline-flex shrink-0 items-center gap-1 rounded px-2 py-1 text-[10px] font-medium text-dim hover:bg-ink/5 hover:text-ink disabled:cursor-not-allowed disabled:opacity-50"
        >
          {probing ? (
            <Loader2 size={10} className="shrink-0 animate-spin" />
          ) : (
            <FlaskConical size={10} className="icon-optical shrink-0" />
          )}
          {probing ? t("models.testing") : t("models.test")}
        </button>
        <IconButton title={t("models.editTip")} onClick={onEdit}>
          <Pencil size={12} />
        </IconButton>
      </div>

      <div className="mono mt-1 truncate text-[11px] text-dim" title={m.meta}>
        {m.meta || t("models.noMeta")}
        {m.api_name !== m.name && <span className="ml-2">→ {m.api_name}</span>}
      </div>

      {m.error ? (
        // 单行解析失败不能让整页失败：把它挂在这一行上，其余行照常显示。
        <div className="mt-2 flex items-start gap-1.5 rounded-md border border-[var(--warn-border)] bg-[var(--warn-bg)] px-2 py-1.5 text-[11px] leading-relaxed">
          <CircleAlert size={12} className="icon-optical shrink-0 text-tone-orange" />
          <span>{m.error}</span>
        </div>
      ) : (
        <div className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-dim">
          <span>{t("models.context", { n: fmtTokens(m.context_window ?? 0) })}</span>
          <span>{t("models.maxOut", { n: fmtTokens(m.max_output_tokens ?? 0) })}</span>
          {m.pricing && (
            <span>
              {t("models.price", {
                in: fmtPrice(m.pricing.input),
                out: fmtPrice(m.pricing.output),
              })}
              <span className="text-dim/70">{t("models.perMillion")}</span>
            </span>
          )}
          {m.default_reasoning != null && (
            <span>{t("models.reasoning", { level: reasoningDisplay(m.default_reasoning) })}</span>
          )}
          {m.capabilities.length > 0 && (
            <span className="flex flex-wrap gap-1">
              {m.capabilities.map((c) => (
                <Badge key={c}>{capabilityLabel(c)}</Badge>
              ))}
            </span>
          )}
        </div>
      )}

      {probe && (
        <div
          className={`mt-2 flex items-start gap-1.5 rounded-md border px-2 py-1.5 text-[11px] leading-relaxed ${
            probe.ok
              ? "border-tone-green/30 bg-tone-green-soft"
              : "border-[var(--warn-border)] bg-[var(--warn-bg)]"
          }`}
        >
          {probe.ok ? (
            <CheckCircle2 size={12} className="icon-optical shrink-0 text-tone-green" />
          ) : (
            <CircleAlert size={12} className="icon-optical shrink-0 text-tone-orange" />
          )}
          <span className="min-w-0 break-words">
            {probe.ok ? (
              <>
                <span className="text-tone-green">
                  {probe.reply
                    ? t("models.testOk", { time: fmtLatency(probe.latency_ms) })
                    : t("models.testEmptyReply")}
                </span>
                {probe.reply && (
                  <span className="text-dim">
                    {" · "}
                    {t("models.testReply", { reply: probe.reply })}
                  </span>
                )}
              </>
            ) : (
              <span className="text-tone-orange">{probe.error ?? t("models.testFailed")}</span>
            )}
          </span>
        </div>
      )}
    </div>
  );
}

/**
 * 顶部那一栏：此刻谁是主、谁是副。
 *
 * 列表再长也不该让人滚着找答案，所以把它单独拎到搜索框上面。点一下滚到对应
 * 那一条 —— 「看到是谁」和「去改它」之间不该隔着一次滚动。
 */
function RoleSlot({
  role,
  model,
  onReveal,
}: {
  role: Role;
  model: ModelRow | null;
  onReveal: (ref: string) => void;
}) {
  const t = useT();
  const Icon = role === "main" ? Star : Zap;
  const tone = role === "main" ? "text-tone-blue" : "text-tone-violet";
  const title = role === "main" ? t("models.roleMain") : t("models.roleFast");
  const inside = (
    <>
      <Icon size={13} className={`icon-optical mt-0.5 shrink-0 ${tone}`} />
      <span className="min-w-0">
        <span className="block text-[10px] text-dim">{title}</span>
        <span
          className={`mono block truncate text-xs ${model ? "text-ink" : "text-dim"}`}
          title={model?.reference}
        >
          {model ? model.reference : t("models.roleFastUnset")}
        </span>
        {model?.label && <span className="block truncate text-[10px] text-dim">{model.label}</span>}
      </span>
    </>
  );

  if (!model) {
    return (
      <div className="flex min-w-0 items-start gap-2 rounded-xl border border-dashed border-edge px-3 py-2.5">
        {inside}
      </div>
    );
  }
  return (
    <button
      type="button"
      onClick={() => onReveal(model.reference)}
      title={t("models.revealTip")}
      className="carter-press flex min-w-0 items-start gap-2 rounded-xl border border-edge bg-card px-3 py-2.5 text-left hover:bg-ink/[0.03]"
    >
      {inside}
    </button>
  );
}

/** 自动压缩的触发点（占上下文窗口的比例）。给几档就够，没必要做成滑杆。 */
const RATIOS = ["0.6", "0.7", "0.75", "0.8", "0.9"] as const;

/**
 * 自动压缩：开关 + 触发比例。
 *
 * 放在模型页是因为它和模型选择是一回事的两半 —— 压缩用哪个模型在「场景模型」页设；
 * 对话输入框右下角的上下文圆环点开说明里也指到这里。
 */
function CompactionRow() {
  const t = useT();
  const state = useAsync(getCompaction, []);
  const cur = state.data;

  function save(next: CompactionSettings) {
    setCompaction(next.enabled, next.ratio)
      .then(() => state.reload())
      .catch(toastError);
  }

  if (!cur) return null;
  // 配置里写了不在档位上的值（手改的）时也要能显示：补成一档。
  const ratio = String(cur.ratio);
  const options = (RATIOS as readonly string[]).includes(ratio)
    ? RATIOS.map((r) => ({ id: r as string, label: `${Math.round(Number(r) * 100)}%` }))
    : [...RATIOS, ratio]
        .sort((a, b) => Number(a) - Number(b))
        .map((r) => ({ id: r as string, label: `${Math.round(Number(r) * 100)}%` }));

  return (
    <div className="mb-4 rounded-xl border border-edge bg-card px-4 py-3">
      <div className="flex items-center gap-3">
        <span className="text-sm text-ink">{t("models.autoCompact")}</span>
        <span className="text-xs text-dim">{t("models.autoCompactHint")}</span>
        <span className="ml-auto">
          <Switch
            label={t("models.autoCompact")}
            checked={cur.enabled}
            onChange={(enabled) => save({ ...cur, enabled })}
          />
        </span>
      </div>
      {cur.enabled && (
        <div className="mt-2 flex items-center gap-3">
          <span className="text-xs text-dim">{t("models.threshold")}</span>
          <Segmented
            value={ratio}
            options={options}
            onChange={(r) => save({ ...cur, ratio: Number(r) })}
          />
        </div>
      )}
    </div>
  );
}

/** 给输入框用的几档。1K 是下限（再小思考就能吃光额度），不是推荐值。 */
const OUTPUT_TOKEN_MIN = 1024;
const OUTPUT_TOKEN_MAX = 1_000_000;

/**
 * 单次请求的最大输出 tokens（`agent.max_output_tokens`）。
 *
 * 它是**推理模型「思考 + 正文」共用的额度**，所以给的是「一次请求」的预算，不是
 * 「一轮任务」的 —— 长输出靠多轮工具循环，这里给太大只会让「思考吃光额度」和
 * 「网关截断」两种失败都拖得更久。它也不该超过模型本身的上限（模型卡片上的「输出」），
 * 有的渠道收到超限值会直接 400。
 */
function MaxOutputTokensRow() {
  const t = useT();
  const state = useAsync(getMaxOutputTokens, []);
  const cur = state.data ?? null;
  // 和工具页的命令超时一样：草稿在输入框里改，失焦 / 回车才写盘。
  const [draft, setDraft] = useState("");
  useEffect(() => {
    if (cur != null) setDraft(String(cur));
  }, [cur]);

  function save(tokens: number) {
    setMaxOutputTokens(tokens)
      .then(() => state.reload())
      .catch((e) => {
        toastError(e);
        if (cur != null) setDraft(String(cur));
      });
  }

  function commit() {
    if (cur == null) return;
    const n = Math.round(Number(draft));
    if (!Number.isFinite(n) || n === cur) {
      setDraft(String(cur));
      return;
    }
    save(n);
  }

  if (state.loading) return null;
  return (
    <div className="mb-4 rounded-xl border border-edge bg-card px-4 py-3">
      <div className="flex flex-wrap items-center gap-3">
        <span className="text-sm text-ink">{t("models.maxOutputTitle")}</span>
        {cur == null ? (
          <>
            <span className="text-xs text-dim">{t("models.maxOutputUnset")}</span>
            <Button size="sm" className="ml-auto" onClick={() => save(32_000)}>
              {t("models.set32k")}
            </Button>
          </>
        ) : (
          <>
            <span className="flex items-center gap-1.5">
              <Input
                type="number"
                min={OUTPUT_TOKEN_MIN}
                max={OUTPUT_TOKEN_MAX}
                step={1024}
                value={draft}
                onChange={(e) => setDraft(e.target.value)}
                onBlur={commit}
                onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
                className="w-24 text-xs"
              />
              <span className="text-xs text-dim">tokens</span>
            </span>
            <Segmented
              value={String(cur)}
              options={[
                { id: "16000", label: "16K" },
                { id: "32000", label: "32K" },
                { id: "64000", label: "64K" },
              ]}
              onChange={(v) => save(Number(v))}
            />
          </>
        )}
      </div>
      <div className="mt-1.5 text-[11px] leading-relaxed text-dim">{t("models.maxOutputHint")}</div>
    </div>
  );
}

/**
 * 模型列表本体：主 / 副一栏 + 搜索 + 按渠道分组的卡片。
 *
 * 状态（查询词、定位高亮）留在这里，`models` 由外面通过 `useAsync` 拿 —— 重拉时
 * 旧数据还在，所以搜索词不会因为点了「设为主模型」就丢。
 */
function ModelList({
  models,
  onChanged,
  onEdit,
}: {
  models: ModelRow[];
  onChanged: () => void;
  onEdit: (m: ModelRow) => void;
}) {
  const t = useT();
  const [query, setQuery] = useState("");
  const [flash, setFlash] = useState<string | null>(null);
  const timer = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (timer.current !== null) window.clearTimeout(timer.current);
    };
  }, []);

  const q = query.trim();
  const shown = useMemo(() => matchModels(models, query), [models, query]);

  // 后端已按渠道名排好序，这里只在相邻处断开，不重新排 —— 顺序变来变去比分组更烦人。
  const groups = useMemo(() => {
    const out: { provider: string; rows: ModelRow[] }[] = [];
    for (const m of shown) {
      const last = out[out.length - 1];
      if (last && last.provider === m.provider) last.rows.push(m);
      else out.push({ provider: m.provider, rows: [m] });
    }
    return out;
  }, [shown]);

  const main = models.find((m) => m.is_default) ?? null;
  const fast = models.find((m) => m.is_fast) ?? null;

  function reveal(reference: string) {
    // 按引用找卡片：属性值里可能有 `/`、`.`，用选择器前先转义引号。
    const el = document.querySelector<HTMLElement>(
      `[data-model-ref="${reference.replaceAll("\\", "\\\\").replaceAll('"', '\\"')}"]`,
    );
    el?.scrollIntoView({ block: "center", behavior: "smooth" });
    setFlash(reference);
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setFlash(null), 1400);
  }

  function setDefault(m: ModelRow) {
    setDefaultModel(m.reference)
      .then(() => {
        toastOk(t("models.defaultSet", { ref: m.reference }));
        // 配置只管新对话；已开着的会话要收到 set_model 才会换，
        // 否则「切了模型」对正在聊的这条不生效。
        const sid = useStore.getState().sessionId;
        if (sid) {
          sendCommand(sid, { type: "set_model", model: m.reference }).catch(toastError);
        }
        onChanged();
      })
      .catch(toastError);
  }

  function toggleFast(m: ModelRow) {
    // 已经是副模型 → 再点一次是清除（按钮 title 已经说明）。
    const next = m.is_fast ? null : m.reference;
    setFastModel(next)
      .then(() => {
        toastOk(next ? t("models.fastSet", { ref: next }) : t("models.fastCleared"));
        onChanged();
      })
      .catch(toastError);
  }

  return (
    <>
      <div className="mb-4 grid gap-2 sm:grid-cols-2">
        <RoleSlot role="main" model={main} onReveal={reveal} />
        <RoleSlot role="fast" model={fast} onReveal={reveal} />
      </div>

      <div className="relative mb-3">
        <Search
          size={13}
          className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-dim"
        />
        <Input
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape" && query) {
              e.preventDefault();
              setQuery("");
            }
          }}
          placeholder={t("models.searchPlaceholder")}
          aria-label={t("models.searchPlaceholder")}
          className="py-1.5 pl-8 pr-20 text-xs"
        />
        {q ? (
          <span className="absolute right-2 top-1/2 flex -translate-y-1/2 items-center gap-1.5">
            <span className="mono text-[10px] text-dim">
              {t("models.searchCount", { n: shown.length, total: models.length })}
            </span>
            <IconButton title={t("models.clearSearch")} onClick={() => setQuery("")}>
              <X size={12} />
            </IconButton>
          </span>
        ) : null}
      </div>

      {shown.length === 0 ? (
        // 搜不到时给出口，而不是一片空白。
        <div className="rounded-xl border border-dashed border-edge px-4 py-10 text-center text-xs text-dim">
          {t("models.noMatch", { q: query.trim() })}
          <button
            type="button"
            onClick={() => setQuery("")}
            className="ml-1 text-tone-blue hover:underline"
          >
            {t("models.clearSearch")}
          </button>
        </div>
      ) : (
        <div className="space-y-4">
          {groups.map((g) => (
            <div key={g.provider}>
              {/* 只有一个渠道时这一行是废话，直接省掉。 */}
              {groups.length > 1 && (
                <div className="mb-1.5 flex items-center gap-2">
                  <span className="mono text-[11px] font-medium text-ink">{g.provider}</span>
                  <span className="text-[10px] text-dim">
                    {t("models.providerCount", { n: g.rows.length })}
                  </span>
                  <span className="h-px flex-1 bg-edge" />
                </div>
              )}
              <div className="space-y-2">
                {g.rows.map((m) => (
                  <ModelCard
                    key={m.reference}
                    m={m}
                    flash={flash === m.reference}
                    onEdit={() => onEdit(m)}
                    onSetDefault={() => setDefault(m)}
                    onSetFast={() => toggleFast(m)}
                  />
                ))}
              </div>
            </div>
          ))}
        </div>
      )}
    </>
  );
}

export function ModelsPage() {
  const t = useT();
  const state = useAsync(listModels, []);
  const [refreshing, setRefreshing] = useState(false);
  // `undefined` = 弹窗关着；`null` = 新增；有值 = 编辑那一条。
  const [editing, setEditing] = useState<ModelRow | null | undefined>(undefined);

  async function refresh() {
    setRefreshing(true);
    try {
      const out = await refreshModelCatalog();
      if (out.source === "builtin") {
        // 所有源都没拉到：缓存还是旧的那份（或内置快照）。说清楚，别让人以为成功了。
        toastError(
          t("models.refreshBuiltin", {
            n: out.count,
            error: out.failed[0]?.error ?? "",
          }),
        );
      } else {
        const via = out.source.includes("models.dev")
          ? ""
          : t("models.refreshedVia", { host: new URL(out.source).host });
        toastOk(t("models.refreshed", { n: out.count, via }));
      }
      state.reload();
    } catch (e) {
      toastError(e);
    } finally {
      setRefreshing(false);
    }
  }

  return (
    <>
      <div className="mb-4 flex items-center gap-2">
        <PageTitle id="models" fallback="模型" className="mb-4" />
        <Button variant="primary" size="sm" className="ml-auto" onClick={() => setEditing(null)}>
          <Plus size={13} />
          {t("models.add")}
        </Button>
        <Button size="sm" onClick={refresh} disabled={refreshing}>
          <Download size={13} />
          {refreshing ? t("models.refreshing") : t("models.refresh")}
        </Button>
      </div>

      <PageIntro>{t("models.intro")}</PageIntro>

      <MaxOutputTokensRow />

      <CompactionRow />

      <AsyncBody state={state} empty={t("models.empty")}>
        {(models: ModelRow[]) => (
          <ModelList models={models} onChanged={state.reload} onEdit={setEditing} />
        )}
      </AsyncBody>

      {editing !== undefined && (
        <ModelEditor
          editing={editing}
          onClose={(changed) => {
            setEditing(undefined);
            if (changed) state.reload();
          }}
        />
      )}
    </>
  );
}
