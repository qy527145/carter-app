// 模型页：把全部渠道下的 `provider/model` 摊平成一张表。
//
// 与「渠道」页的分工：渠道页管的是「怎么连上游」，模型页管的是「有哪些模型、
// 它们各自是什么规格、默认用哪个」。同一个模型定义在两处都能看到，但只有这里
// 会把 models.dev 的元数据解出来 —— 上下文窗口、能力、定价。

import { CircleAlert, Download, Pencil, Plus, Star, Zap } from "lucide-react";
import { useEffect, useState } from "react";
import { Button, IconButton } from "../../components/ui/Button";
import { Input, Segmented, Switch } from "../../components/ui/Input";
import { Badge } from "../../components/ui/Panel";
import {
  type CompactionSettings,
  getCompaction,
  getMaxOutputTokens,
  listModels,
  type ModelRow,
  refreshModelCatalog,
  sendCommand,
  setCompaction,
  setDefaultModel,
  setFastModel,
  setMaxOutputTokens,
} from "../../lib/api";
import { capabilityLabel, fmtPrice, fmtTokens } from "../../lib/format";
import { reasoningDisplay } from "../../lib/protocols";
import { toastError, toastOk } from "../../lib/toast";
import { useAsync } from "../../lib/useAsync";
import { useStore } from "../../store";
import { AsyncBody, PageIntro, PageTitle } from "./AsyncBody";
import { ModelEditor } from "./ModelEditor";

function ModelCard({
  m,
  onSetDefault,
  onSetFast,
  onEdit,
}: {
  m: ModelRow;
  onSetDefault: () => void;
  onSetFast: () => void;
  onEdit: () => void;
}) {
  return (
    <div
      className={`rounded-xl border px-4 py-3 ${
        m.is_default ? "border-dim bg-base" : "border-edge bg-card"
      }`}
    >
      <div className="flex items-center gap-2">
        <span className="mono text-sm text-ink">{m.reference}</span>
        {m.is_default && (
          <span className="inline-flex items-center gap-1 text-[10px] text-tone-blue">
            <Star size={10} />
            默认
          </span>
        )}
        {m.is_fast && (
          <span className="inline-flex items-center gap-1 text-[10px] text-tone-violet">
            <Zap size={10} />
            副模型
          </span>
        )}
        <span className="ml-auto flex items-center gap-1">
          <Badge>{m.protocol}</Badge>
          <IconButton title="编辑这个模型" onClick={onEdit}>
            <Pencil size={12} />
          </IconButton>
        </span>
      </div>

      <div className="mono mt-1 truncate text-[11px] text-dim" title={m.meta}>
        {m.meta || "(未设 meta)"}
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
          <span>
            上下文 <span className="tabular-nums text-ink">{fmtTokens(m.context_window ?? 0)}</span>
          </span>
          <span>
            最大输出{" "}
            <span className="tabular-nums text-ink">{fmtTokens(m.max_output_tokens ?? 0)}</span>
          </span>
          {m.pricing && (
            <span>
              输入 <span className="text-ink">{fmtPrice(m.pricing.input)}</span> · 输出{" "}
              <span className="text-ink">{fmtPrice(m.pricing.output)}</span>
              <span className="text-dim/70"> / 百万 token</span>
            </span>
          )}
          {m.default_reasoning != null && (
            <span>
              推理 <span className="mono text-ink">{reasoningDisplay(m.default_reasoning)}</span>
            </span>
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

      <div className="mt-2 flex flex-wrap items-center gap-2">
        {!m.is_default && (
          <Button size="sm" onClick={onSetDefault} title="新对话默认用它">
            设为默认
          </Button>
        )}
        {!m.is_fast && (
          <Button
            size="sm"
            onClick={onSetFast}
            title="辅助场景（标题、记忆、助理等）默认指向它，见「场景模型」页"
          >
            设为副模型
          </Button>
        )}
        {m.is_fast && (
          <Button size="sm" onClick={() => onSetFast()} title="清除后回落主模型">
            清除副模型
          </Button>
        )}
      </div>
    </div>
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
        <span className="text-sm text-ink">自动压缩上下文</span>
        <span className="text-xs text-dim">
          占用超过阈值时，把较早的对话换成摘要（手动随时可用 /compact）
        </span>
        <span className="ml-auto">
          <Switch
            label="自动压缩上下文"
            checked={cur.enabled}
            onChange={(enabled) => save({ ...cur, enabled })}
          />
        </span>
      </div>
      {cur.enabled && (
        <div className="mt-2 flex items-center gap-3">
          <span className="text-xs text-dim">触发阈值</span>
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
        <span className="text-sm text-ink">单次最大输出</span>
        {cur == null ? (
          <>
            <span className="text-xs text-dim">未配置（由渠道决定）</span>
            <Button size="sm" className="ml-auto" onClick={() => save(32_000)}>
              设为 32K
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
      <div className="mt-1.5 text-[11px] leading-relaxed text-dim">
        每一次请求（含思考）最多能生成多少。推理模型的思考和正文共用这一份额度，
        给小了可能被思考吃光正文。别超过模型本身的输出上限（卡片上「输出」那一项），
        有的渠道收到超限值会直接报错。存在 <span className="mono">config.toml</span>， carter
        命令行也按这个来。
      </div>
    </div>
  );
}

export function ModelsPage() {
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
          `这次没拉到在线目录，用的是本地缓存 / 内置快照（${out.count} 条）。${out.failed[0]?.error ?? ""}`,
        );
      } else {
        const via = out.source.includes("models.dev") ? "" : `，走的是 ${new URL(out.source).host}`;
        toastOk(`已更新模型元数据（${out.count} 条${via}）`);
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
          添加模型
        </Button>
        <Button size="sm" onClick={refresh} disabled={refreshing}>
          <Download size={13} />
          {refreshing ? "拉取中…" : "刷新元数据"}
        </Button>
      </div>

      <PageIntro>
        上下文窗口、能力与定价来自 models.dev 的本地缓存。缓存不在、或某条{" "}
        <span className="mono">meta</span> 查不到时，只有那一行会标出原因 —— 其余照常显示。
        <br />
        <span className="text-ink">主模型</span>（<span className="mono">agent.model</span>）
        是新对话默认用的；<span className="text-ink">副模型</span>（
        <span className="mono">agent.fast_model</span>）给标题、记忆、助理这类辅助活儿用 ——
        要的是便宜和快，不必用最强的模型。每个场景具体指向谁、怎么回落，见「场景模型」页。
      </PageIntro>

      <MaxOutputTokensRow />

      <CompactionRow />

      <div className="space-y-2">
        <AsyncBody
          state={state}
          empty={
            <>
              还没有模型。
              <br />
              先到「渠道」页给某个渠道加上模型。
            </>
          }
        >
          {(models: ModelRow[]) => (
            <>
              {models.map((m) => (
                <ModelCard
                  key={m.reference}
                  m={m}
                  onEdit={() => setEditing(m)}
                  onSetDefault={() => {
                    setDefaultModel(m.reference)
                      .then(() => {
                        toastOk(`默认模型已设为 ${m.reference}`);
                        // 配置只管新对话；已开着的会话要收到 set_model 才会换，
                        // 否则「切了模型」对正在聊的这条不生效。
                        const sid = useStore.getState().sessionId;
                        if (sid) {
                          sendCommand(sid, { type: "set_model", model: m.reference }).catch(
                            toastError,
                          );
                        }
                        state.reload();
                      })
                      .catch(toastError);
                  }}
                  onSetFast={() => {
                    // 已经是副模型 → 再点一次是清除（按钮文案已经说明）。
                    const next = m.is_fast ? null : m.reference;
                    setFastModel(next)
                      .then(() => {
                        toastOk(next ? `副模型已设为 ${next}` : "副模型已清除");
                        state.reload();
                      })
                      .catch(toastError);
                  }}
                />
              ))}
            </>
          )}
        </AsyncBody>
      </div>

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
