// 模型选择相关的三件套：从上游拉、从目录挑、手动搜 meta。
//
// 渠道编辑框里「模型」那一栏的三条路，对应这里的三个对话框：
//
// 1. **从上游拉取**（[`UpstreamFetchDialog`]）—— 中转站 / OpenRouter / 各家兼容端点都有
//    `GET /v1/models`。拉回来的是**上游模型名**，后端顺手对好了 models.dev 元数据，
//    这里只负责勾选。名字对不上元数据的那些照常能加，只是要人去手动绑。
// 2. **从目录挑**（[`CatalogDialog`]）—— 官方渠道（base_url 认得出是哪家）的模型名与
//    目录 id 一一对应，不用联网问，直接从目录里勾。推荐的那几个排在最前。
// 3. **手动搜**（[`MetaSearchDialog`]）—— 名字对不上时，跨服务商搜一个 meta 绑上去。
//
// 三个对话框都是「选完立刻回填、由调用方负责关」，不在这里保存 —— 保存只有一个
// 入口（渠道编辑框底部的「保存」），否则用户取消编辑时会有一些行已经落盘了。

import {
  ChevronDown,
  ChevronRight,
  CircleAlert,
  CloudDownload,
  LoaderCircle,
  RefreshCw,
  Search,
  TriangleAlert,
} from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { Button } from "../../components/ui/Button";
import { Input } from "../../components/ui/Input";
import { Badge, Modal, Spinner } from "../../components/ui/Panel";
import {
  type CatalogEntry,
  type CatalogHit,
  fetchUpstreamModels,
  listCatalogModels,
  lookupMetas,
  type MetaInfo,
  type MetaMatch,
  recommendedCatalogModels,
  searchCatalogModels,
} from "../../lib/api";
import { capabilityLabel, fmtPrice, fmtTokens } from "../../lib/format";
import { useT } from "../../lib/i18n";

/** 匹配可靠度的词典 key。`none` 不在这里 —— 那种行不该被默认勾上。 */
export function matchLabel(kind: string): string {
  switch (kind) {
    case "exact":
      return "pickers.match.same";
    case "alias":
      return "pickers.match.inferred";
    case "reseller":
      return "pickers.match.resold";
    default:
      return "pickers.match.none";
  }
}

/**
 * 一批 meta 的目录摘要。`null` = 目录里查不到（缓存缺失或写错了）。
 *
 * 用一次往返拿一整批：渠道编辑框里往往有十几行，逐行往返会让界面在打开时闪一串
 * 「加载中」。查不到不报错 —— 那一行会显示「未绑定」，用户可以点开重新绑。
 */
export function useMetaInfo(metas: string[]): Record<string, MetaInfo | null> {
  const [map, setMap] = useState<Record<string, MetaInfo | null>>({});
  // 把数组做进依赖里：调用方每次渲染都会给一个新数组，直接依赖会让 effect 每帧都跑。
  const key = metas.filter(Boolean).join("\n");

  useEffect(() => {
    const list = key ? key.split("\n") : [];
    if (list.length === 0) {
      setMap({});
      return;
    }
    let cancelled = false;
    lookupMetas(list)
      .then((infos) => {
        if (cancelled) return;
        const next: Record<string, MetaInfo | null> = {};
        list.forEach((m, i) => {
          next[m] = infos[i] ?? null;
        });
        setMap(next);
      })
      // 查不了目录不是致命错误：那一行退化成「只有 meta 字符串」，用户照样能保存。
      .catch(() => !cancelled && setMap({}));
    return () => {
      cancelled = true;
    };
  }, [key]);

  return map;
}

/** 一行模型在界面上的一句话说明：目录展示名 · 窗口。查不到时给一句提示。 */
export function metaSummary(
  meta: string,
  info: MetaInfo | null | undefined,
  t: ReturnType<typeof useT>,
): {
  text: string;
  warn: boolean;
} {
  if (!meta.trim()) return { text: t("pickers.unbound"), warn: true };
  if (info === undefined) return { text: t("pickers.loadingMeta"), warn: false };
  if (info === null) return { text: t("pickers.missingMeta"), warn: true };
  const parts = [info.label];
  if (info.context_window) parts.push(fmtTokens(info.context_window));
  if (info.deprecated) {
    parts.push(t("pickers.deprecated"));
  }
  return { text: parts.join(" · "), warn: info.deprecated };
}

/**
 * 一行 meta 的规格摘要：展示名、上下文 / 输出窗口、实际能力、价格。
 *
 * 绑 meta 的全部意义就是这几项 —— 只显示一个展示名等于没绑。所以这里把能力与
 * 价格都摆出来，让「这个模型能不能看图、会不会思考、多贵」在一行里看得见。
 * 目录里没录的项**留白**，不猜（没便宜到可以当成免费）。
 */
export function MetaFacts({
  meta,
  info,
  hideLabel = false,
}: {
  meta: string;
  /** `undefined` = 还在查，`null` = 查不到，有值 = 目录里的摘要。 */
  info: MetaInfo | null | undefined;
  /** 标题已经在别处显示过（模型行）时去掉重复的展示名。 */
  hideLabel?: boolean;
}) {
  const t = useT();
  const summary = metaSummary(meta, info, t);
  // 未绑定 / 查不到 / 还在查：交给一句话说明，不摆空的徽章架子。
  if (!info) {
    return (
      <span className={`text-[11px] ${summary.warn ? "text-tone-orange" : "text-dim"}`}>
        {summary.text}
      </span>
    );
  }

  const p = info.pricing;
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-dim">
      {!hideLabel && <span className="text-ink">{info.label}</span>}
      {info.context_window != null && (
        <span title={t("pickers.contextTip")}>
          {t("pickers.context")}{" "}
          <span className="tabular-nums text-ink">{fmtTokens(info.context_window)}</span>
        </span>
      )}
      {info.max_output_tokens != null && (
        <span title={t("pickers.outputTip")}>
          {t("pickers.output")}{" "}
          <span className="tabular-nums text-ink">{fmtTokens(info.max_output_tokens)}</span>
        </span>
      )}
      {p && (
        <span title={t("pickers.priceTip")}>
          <span className="text-ink">{fmtPrice(p.input)}</span>
          <span className="text-dim/70"> / </span>
          <span className="text-ink">{fmtPrice(p.output)}</span>
        </span>
      )}
      {info.capabilities.length > 0 && (
        <span className="flex flex-wrap gap-1">
          {info.capabilities.map((c) => (
            <Badge key={c}>{capabilityLabel(c)}</Badge>
          ))}
        </span>
      )}
      {info.deprecated && <span className="text-tone-orange">{t("pickers.deprecated")}</span>}
    </div>
  );
}

/**
 * 一排能力徽章。挑模型时的列表项用它 —— 只列名字的话，「这个能不能看图、
 * 会不会思考」只能靠猜。
 */
export function CapabilityChips({ caps }: { caps: string[] }) {
  if (caps.length === 0) return null;
  return (
    <span className="flex shrink-0 flex-wrap justify-end gap-1">
      {caps.map((c) => (
        <Badge key={c} tone={CAP_TONE[c]}>
          {capabilityLabel(c)}
        </Badge>
      ))}
    </span>
  );
}

/**
 * 能力的配色：思考 / 工具 / 图片各一个色，其余（流式、缓存、PDF）用中性描边 ——
 * 前三个决定「这个模型能不能干我想要的活」，后几个是几乎所有模型都有的。
 */
const CAP_TONE: Record<string, "blue" | "green" | "orange" | "violet" | "pink" | undefined> = {
  thinking: "violet",
  tools: "blue",
  vision: "green",
  pdf: "pink",
};

// ---------------------------------------------------------------------------
// 从上游拉取
// ---------------------------------------------------------------------------

/** 一条可勾选的上游行。`checked` 是自己维护的，因为「默认勾哪些」要在数据回来时决定。 */
type UpstreamRow = MetaMatch & { checked: boolean };

/** 哪些行默认勾上：能对上元数据的、像对话模型的、没弃用的。 */
function shouldPreselect(m: MetaMatch): boolean {
  return m.chat_capable && !m.deprecated && m.match_kind !== "none";
}

export function UpstreamFetchDialog({
  kind,
  baseUrl,
  apiKey,
  provider,
  onClose,
  onApply,
}: {
  kind: string;
  baseUrl: string;
  apiKey: string;
  /** 编辑已有渠道时传渠道名 —— 空密钥时后端会用它读已存的那份。 */
  provider: string | null;
  onClose: () => void;
  onApply: (rows: { name: string; meta: string | null }[]) => void;
}) {
  const t = useT();
  const [rows, setRows] = useState<UpstreamRow[] | null>(null);
  const [url, setUrl] = useState("");
  const [hint, setHint] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [search, setSearch] = useState("");
  const [onlyChat, setOnlyChat] = useState(true);
  const [nonce, setNonce] = useState(0);

  // biome-ignore lint/correctness/useExhaustiveDependencies: nonce 是「手动重拉」的触发器，正文不读它
  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setError(null);
    fetchUpstreamModels(kind, baseUrl, apiKey, provider)
      .then((res) => {
        if (cancelled) return;
        setUrl(res.url);
        setHint(res.provider_hint);
        setRows(res.models.map((m) => ({ ...m, checked: shouldPreselect(m) })));
      })
      .catch((e) => !cancelled && setError(String(e)))
      .finally(() => !cancelled && setLoading(false));
    return () => {
      cancelled = true;
    };
  }, [kind, baseUrl, apiKey, provider, nonce]);

  const shown = useMemo(() => {
    const list = rows ?? [];
    const q = search.trim().toLowerCase();
    return list.filter((r) => {
      if (onlyChat && !r.chat_capable) return false;
      if (!q) return true;
      return (
        r.name.toLowerCase().includes(q) ||
        (r.meta ?? "").toLowerCase().includes(q) ||
        (r.label ?? "").toLowerCase().includes(q)
      );
    });
  }, [rows, search, onlyChat]);

  const checkedCount = (rows ?? []).filter((r) => r.checked).length;
  const unmatched = (rows ?? []).filter((r) => r.checked && r.match_kind === "none").length;

  const toggle = (i: number) =>
    setRows((rs) => (rs ? rs.map((r, j) => (j === i ? { ...r, checked: !r.checked } : r)) : null));

  const setShown = (on: boolean) => {
    const names = new Set(shown.map((r) => r.name));
    setRows((rs) => (rs ? rs.map((r) => (names.has(r.name) ? { ...r, checked: on } : r)) : null));
  };

  return (
    <Modal
      title={t("pickers.upstreamTitle")}
      width={620}
      onClose={onClose}
      footer={
        <>
          <span className="mr-auto text-[11px] text-dim">
            {t("pickers.selected", { n: checkedCount })}
            {unmatched > 0 && t("pickers.selectedUnmatched", { n: unmatched })}
          </span>
          <Button onClick={onClose}>{t("common.cancel")}</Button>
          <Button
            variant="primary"
            disabled={checkedCount === 0}
            onClick={() =>
              onApply(
                (rows ?? []).filter((r) => r.checked).map((r) => ({ name: r.name, meta: r.meta })),
              )
            }
          >
            {t("pickers.addN", { n: checkedCount })}
          </Button>
        </>
      }
    >
      {loading ? (
        <div className="flex items-center gap-2 py-8 text-sm text-dim">
          <Spinner />
          {t("pickers.askingUpstream")}
        </div>
      ) : error ? (
        <div className="space-y-3">
          <div className="flex items-start gap-2 rounded-lg border border-[var(--error-border)] bg-[var(--error-bg)] px-3 py-2 text-xs leading-relaxed">
            <CircleAlert size={13} className="icon-optical shrink-0 text-[var(--danger)]" />
            <span>{error}</span>
          </div>
          <p className="text-[11px] leading-relaxed text-dim">{t("pickers.upstreamFail")}</p>
          <Button size="sm" onClick={() => setNonce((n) => n + 1)}>
            <RefreshCw size={12} />
            {t("common.retry")}
          </Button>
        </div>
      ) : (
        <div className="space-y-2">
          <div className="flex items-center gap-2">
            <span className="flex items-center gap-1.5 text-[11px] text-dim">
              <CloudDownload size={12} className="shrink-0" />
              {t("pickers.totalN", { n: rows?.length ?? 0 })}
              {hint && t("pickers.matchedBy", { hint })}
            </span>
          </div>
          <div className="mono truncate text-[10px] text-dim" title={url}>
            GET {url}
          </div>

          <div className="flex items-center gap-2">
            <div className="relative min-w-0 flex-1">
              <Search size={12} className="absolute left-2 top-1/2 -translate-y-1/2 text-dim" />
              <Input
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder={t("pickers.filterPlaceholder")}
                className="py-1.5 pl-7 text-xs"
              />
            </div>
            <label className="flex shrink-0 items-center gap-1 text-[11px] text-dim">
              <input
                type="checkbox"
                checked={onlyChat}
                onChange={(e) => setOnlyChat(e.target.checked)}
              />
              {t("pickers.dialogOnly")}
            </label>
          </div>

          <div className="flex items-center gap-3 text-[11px]">
            <button className="text-dim hover:text-ink" onClick={() => setShown(true)}>
              {t("pickers.selectShown", { n: shown.length })}
            </button>
            <button className="text-dim hover:text-ink" onClick={() => setShown(false)}>
              {t("pickers.unselect")}
            </button>
          </div>

          <div className="max-h-[45vh] space-y-1 overflow-y-auto pr-1">
            {shown.length === 0 && (
              <div className="py-6 text-center text-xs text-dim">{t("pickers.noFilterMatch")}</div>
            )}
            {shown.map((r) => {
              const i = (rows ?? []).indexOf(r);
              return (
                <button
                  key={r.name}
                  onClick={() => toggle(i)}
                  className="flex w-full items-start gap-2 rounded-md bg-base px-2.5 py-1.5 text-left transition-colors hover:border-dim"
                >
                  <input
                    type="checkbox"
                    checked={r.checked}
                    onChange={() => toggle(i)}
                    className="icon-optical shrink-0"
                  />
                  <span className="min-w-0 flex-1">
                    {/* 标题优先目录展示名 —— 上游给的名字常常是 `deepseek-v4.1-flash`，
                        「DeepSeek V4.1 Flash」好读得多；真名放第二行对照。 */}
                    <span className="block truncate text-xs text-ink">{r.label ?? r.name}</span>
                    <span className="mono block truncate text-[11px] text-dim">
                      {r.name !== (r.label ?? r.name) && <>{r.name} · </>}
                      {r.meta ? (
                        <>
                          {t(matchLabel(r.match_kind))} · {r.meta}
                          {r.context_window ? ` · ${fmtTokens(r.context_window)}` : ""}
                        </>
                      ) : (
                        <span className="text-tone-orange">{t("pickers.noMetaWarn")}</span>
                      )}
                      {r.deprecated && (
                        <span className="ml-1 text-tone-orange">{t("pickers.deprecated")}</span>
                      )}
                    </span>
                  </span>
                  <CapabilityChips caps={r.capabilities} />
                </button>
              );
            })}
          </div>
        </div>
      )}
    </Modal>
  );
}

// ---------------------------------------------------------------------------
// 从目录挑
// ---------------------------------------------------------------------------

/**
 * 官方渠道的模型多选。
 *
 * 「推荐」= 后端按 family 收敛过的那几个（同家族只要最新、跳过弃用与非对话模型）——
 * 官方目录动辄几十条快照，全列出来只会让人更慢。搜索框照样能翻到全部。
 *
 * 列表按 family 分组（`claude-opus` / `deepseek-v4` …）：官方目录里同一代模型常常
 * 有五六个快照，平铺一张表看不出谁和谁是一代。每行带能力徽章，够判断「这个能不能
 * 看图 / 会不会思考」，不用再点开看。
 */
export function CatalogDialog({
  providerId,
  onClose,
  onApply,
}: {
  providerId: string;
  onClose: () => void;
  onApply: (entries: CatalogEntry[]) => void;
}) {
  const t = useT();
  const [recommended, setRecommended] = useState<CatalogEntry[]>([]);
  const [all, setAll] = useState<CatalogEntry[] | null>(null);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState<CapFilter>("all");
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let cancelled = false;
    Promise.all([recommendedCatalogModels(providerId), listCatalogModels(providerId)])
      .then(([rec, full]) => {
        if (cancelled) return;
        setRecommended(rec);
        setAll(full);
        setPicked(new Set(rec.map((e) => e.id)));
      })
      .catch((e) => !cancelled && setError(String(e)))
      .finally(() => !cancelled && setLoading(false));
    return () => {
      cancelled = true;
    };
  }, [providerId]);

  const q = search.trim().toLowerCase();
  const shown = useMemo(() => {
    const base = q
      ? (all ?? []).filter(
          (e) => e.id.toLowerCase().includes(q) || e.name.toLowerCase().includes(q),
        )
      : recommended;
    return filter === "all" ? base : base.filter((e) => e.capabilities.includes(filter));
  }, [all, recommended, q, filter]);

  // 分组：family 优先，没有就按 id 的第一段。分组保持了后端给的顺序
  // （新的在前），所以要按首次出现的位置排。
  const groups = useMemo(() => {
    const map = new Map<string, CatalogEntry[]>();
    for (const e of shown) {
      const key = e.family ?? e.id.split("-")[0];
      const arr = map.get(key);
      if (arr) arr.push(e);
      else map.set(key, [e]);
    }
    return [...map.entries()];
  }, [shown]);

  const toggle = (id: string) =>
    setPicked((p) => {
      const next = new Set(p);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  /** 这一组全勾上 / 全取消。 */
  const toggleGroup = (entries: CatalogEntry[]) => {
    const allOn = entries.every((e) => picked.has(e.id));
    setPicked((p) => {
      const next = new Set(p);
      for (const e of entries) {
        if (allOn) next.delete(e.id);
        else next.add(e.id);
      }
      return next;
    });
  };

  return (
    <Modal
      title={t("pickers.catalogTitle")}
      width={640}
      onClose={onClose}
      footer={
        <>
          <span className="mr-auto text-[11px] text-dim">
            {t("pickers.selected", { n: picked.size })}
          </span>
          <Button onClick={onClose}>{t("common.cancel")}</Button>
          <Button
            variant="primary"
            disabled={picked.size === 0}
            onClick={() => onApply((all ?? []).filter((e) => picked.has(e.id)))}
          >
            {t("pickers.addN", { n: picked.size })}
          </Button>
        </>
      }
    >
      {loading ? (
        <div className="flex items-center gap-2 py-8 text-sm text-dim">
          <Spinner />
          {t("pickers.readingCatalog")}
        </div>
      ) : error ? (
        <div className="space-y-2">
          <div className="flex items-start gap-2 rounded-lg border border-[var(--error-border)] bg-[var(--error-bg)] px-3 py-2 text-xs leading-relaxed">
            <CircleAlert size={13} className="icon-optical shrink-0 text-[var(--danger)]" />
            <span>{error}</span>
          </div>
          <p className="text-[11px] text-dim">{t("pickers.refreshCatalogHint")}</p>
        </div>
      ) : (
        <div className="space-y-2">
          <div className="flex items-center gap-2">
            <div className="relative min-w-0 flex-1">
              <Search size={12} className="absolute left-2 top-1/2 -translate-y-1/2 text-dim" />
              <Input
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder={t("pickers.searchInProvider", {
                  provider: providerId,
                  n: all?.length ?? 0,
                })}
                className="py-1.5 pl-7 text-xs"
              />
            </div>
            <Button
              size="sm"
              onClick={() =>
                // 只对当前看得见的那些生效 —— 「取消全选」把搜索不到的行也清了会很意外。
                setPicked((p) => {
                  const next = new Set(p);
                  const allOn = shown.every((e) => next.has(e.id));
                  for (const e of shown) {
                    if (allOn) next.delete(e.id);
                    else next.add(e.id);
                  }
                  return next;
                })
              }
            >
              {shown.length > 0 && shown.every((e) => picked.has(e.id))
                ? t("pickers.unselectAll")
                : t("pickers.selectAll")}
            </Button>
          </div>

          {/* 按能力筛：拿到一堆名字之后，人真正想筛的是「能看图的」「能调工具的」。 */}
          <div className="flex flex-wrap gap-1">
            {CAP_FILTERS.map((f) => {
              const n = (all ?? []).filter(
                (e) => f.id === "all" || e.capabilities.includes(f.id),
              ).length;
              return (
                <button
                  key={f.id}
                  onClick={() => setFilter(f.id)}
                  className={`rounded-md border px-2 py-1 text-[11px] transition-colors ${
                    filter === f.id
                      ? "border-dim bg-base text-ink"
                      : "border-edge text-dim hover:text-ink"
                  }`}
                >
                  {t(f.label)} <span className="tabular-nums opacity-70">{n}</span>
                </button>
              );
            })}
          </div>

          {!q && <div className="text-[11px] text-dim">{t("pickers.recommended")}</div>}

          <div className="max-h-[50vh] space-y-2 overflow-y-auto pr-1">
            {groups.length === 0 && (
              <div className="py-6 text-center text-xs text-dim">{t("pickers.noMatch")}</div>
            )}
            {groups.map(([family, entries]) => {
              const folded = collapsed.has(family);
              const on = entries.filter((e) => picked.has(e.id)).length;
              return (
                <div key={family}>
                  <div className="flex items-center gap-1.5 border-b border-edge pb-1">
                    <button
                      onClick={() =>
                        setCollapsed((s) => {
                          const next = new Set(s);
                          if (next.has(family)) next.delete(family);
                          else next.add(family);
                          return next;
                        })
                      }
                      className="flex min-w-0 items-center gap-1 text-xs font-medium text-ink"
                    >
                      {folded ? <ChevronRight size={12} /> : <ChevronDown size={12} />}
                      <span className="truncate">{family}</span>
                    </button>
                    <span className="text-[10px] text-dim">
                      {on > 0 ? `${on}/${entries.length}` : entries.length}
                    </span>
                    <button
                      onClick={() => toggleGroup(entries)}
                      className="ml-auto shrink-0 text-[11px] text-dim transition-colors hover:text-ink"
                    >
                      {on === entries.length
                        ? t("pickers.unselectGroup")
                        : t("pickers.selectGroup")}
                    </button>
                  </div>
                  {!folded && (
                    <div className="mt-1 space-y-1">
                      {entries.map((e) => (
                        <button
                          key={e.id}
                          onClick={() => toggle(e.id)}
                          className={`flex w-full items-center gap-2 rounded-md border px-2.5 py-1.5 text-left transition-colors ${
                            picked.has(e.id)
                              ? "border-dim bg-base"
                              : "border-edge bg-base hover:border-dim"
                          }`}
                        >
                          <span className="min-w-0 flex-1">
                            <span className="block truncate text-xs text-ink">{e.name}</span>
                            <span className="mono block truncate text-[11px] text-dim">
                              {e.id}
                              {e.context_window ? ` · ${fmtTokens(e.context_window)}` : ""}
                            </span>
                          </span>
                          <CapabilityChips caps={e.capabilities} />
                          {e.deprecated && (
                            <span className="shrink-0 text-[10px] text-tone-orange">
                              {t("pickers.deprecated")}
                            </span>
                          )}
                          <input
                            type="checkbox"
                            checked={picked.has(e.id)}
                            onChange={() => toggle(e.id)}
                            className="shrink-0"
                          />
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        </div>
      )}
    </Modal>
  );
}

/** 目录对话框顶部的能力筛选。`all` 之外都对应一个能力标记。 */
type CapFilter = "all" | "vision" | "tools" | "thinking";

const CAP_FILTERS: { id: CapFilter; label: string }[] = [
  { id: "all", label: "pickers.cap.all" },
  { id: "vision", label: "pickers.cap.vision" },
  { id: "tools", label: "pickers.cap.tools" },
  { id: "thinking", label: "pickers.cap.thinking" },
];

// ---------------------------------------------------------------------------
// 手动搜 meta
// ---------------------------------------------------------------------------

/**
 * 跨服务商搜一个 meta 绑到某一行上。
 *
 * 这是「名字对不上时」的出口：中转站常常把模型叫成 `deepseek-v4.1-flash`，而目录里
 * 同一个东西叫 `deepseek-flash`。搜一下就能绑上，比让人去翻 models.dev 网站强。
 */
export function MetaSearchDialog({
  title,
  initial,
  onClose,
  onPick,
}: {
  title: string;
  initial?: string;
  onClose: () => void;
  onPick: (hit: CatalogHit) => void;
}) {
  const t = useT();
  const [query, setQuery] = useState(initial ?? "");
  const [hits, setHits] = useState<CatalogHit[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  // 输入停下 250ms 再搜：每敲一个字母打一次近万条的目录没必要。
  useEffect(() => {
    const q = query.trim();
    if (!q) {
      setHits([]);
      return;
    }
    let cancelled = false;
    setLoading(true);
    const timer = setTimeout(() => {
      searchCatalogModels(q)
        .then((list) => !cancelled && setHits(list))
        .catch((e) => !cancelled && setError(String(e)))
        .finally(() => !cancelled && setLoading(false));
    }, 250);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [query]);

  return (
    <Modal
      title={title}
      width={540}
      onClose={onClose}
      footer={<Button onClick={onClose}>{t("common.cancel")}</Button>}
    >
      <div className="relative mb-2">
        {loading ? (
          <LoaderCircle
            size={12}
            className="absolute left-2 top-1/2 -translate-y-1/2 animate-spin text-dim"
          />
        ) : (
          <Search size={12} className="absolute left-2 top-1/2 -translate-y-1/2 text-dim" />
        )}
        <Input
          autoFocus
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder={t("pickers.searchPlaceholder")}
          className="py-1.5 pl-7 text-xs"
        />
      </div>
      <p className="mb-2 flex items-start gap-1.5 text-[11px] leading-relaxed text-dim">
        <TriangleAlert size={12} className="icon-optical shrink-0 text-tone-orange" />
        {t("pickers.searchHint")}
      </p>
      {error && <div className="mb-2 text-xs text-[var(--danger)]">{error}</div>}
      <div className="max-h-[45vh] space-y-1 overflow-y-auto pr-1">
        {hits.map((h) => (
          <button
            key={h.meta}
            onClick={() => onPick(h)}
            className="flex w-full items-center gap-2 rounded-md bg-base px-2.5 py-1.5 text-left transition-colors hover:border-dim"
          >
            <span className="min-w-0 flex-1">
              <span className="block truncate text-xs text-ink">{h.name}</span>
              <span className="mono block truncate text-[11px] text-dim">
                {h.meta}
                {h.context_window ? ` · ${fmtTokens(h.context_window)}` : ""}
              </span>
            </span>
            <CapabilityChips caps={h.capabilities} />
            {h.deprecated && (
              <span className="shrink-0 text-[10px] text-tone-orange">
                {t("pickers.deprecated")}
              </span>
            )}
          </button>
        ))}
        {!loading && query.trim() && hits.length === 0 && !error && (
          <div className="py-6 text-center text-xs text-dim">{t("pickers.catalogEmpty")}</div>
        )}
      </div>
    </Modal>
  );
}
