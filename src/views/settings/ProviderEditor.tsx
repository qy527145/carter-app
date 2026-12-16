// 渠道编辑弹窗：预设、协议、密钥、服务端工具、模型列表。
//
// ## 渠道模板
//
// 新建时先给一排「这是哪家」（Anthropic / DeepSeek / Kimi …）。选一家就把协议、
// base_url、模型列表**一起填好** —— 用户只剩填密钥。模板表在后端
// （`carter-app-core/src/templates.rs`），因为它要和 models.dev 的服务商 id 对齐。
//
// ## 模型从哪来
//
// 三条路，对应 `ModelPickers.tsx` 里的三个对话框：
// 1. **从上游拉**（`GET /v1/models`）：中转站与大多数官方都支持，拉回来的是上游
//    真实模型名，后端顺手对好了元数据。
// 2. **从目录选**：base_url 认得出是哪家官方时，模型名与目录 id 一一对应，
//    不用联网问。
// 3. **手动绑**：名字对不上时，跨服务商搜一个 meta 绑到那一行上。
//
// `meta` 是 models.dev 的查找 id，决定上下文窗口、能力与定价。没有它模型照样能跑，
// 只是这几栏空着 —— 所以界面上「未绑定」是提示，不是错误。
//
// ## 密钥的三态
//
// 弹窗**不回传**已存的密钥。打开时 `api_key` 输入框是空的，placeholder 显示
// 「已配置（留空则不改）」。于是「用户没碰密钥」这件事在提交的数据里是
// `null`，后端据此保持原样 —— 而不是把界面读到的值（可能是 `${VAR}`，
// 也可能是插值后的明文）再写回去。见 core 的 `config_edit.rs`。

import { CircleCheck, TriangleAlert, X } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { ProxyPicker } from "../../components/ProxyPicker";
import { Button } from "../../components/ui/Button";
import { Field, Input, Switch } from "../../components/ui/Input";
import { Banner, ConfirmDialog, Modal } from "../../components/ui/Panel";
import { Select } from "../../components/ui/Select";
import {
  checkServerTools,
  deleteProvider,
  detectCatalogProvider,
  getProviderDetail,
  listChannels,
  listProviderTemplates,
  type ProviderDetail,
  type ProviderDraft,
  type ProviderTemplate,
  type ProxyMode,
  recommendedCatalogModels,
  saveProvider,
  systemProxy,
} from "../../lib/api";
import { useT } from "../../lib/i18n";
import { isImeComposing } from "../../lib/ime";
import { PROTOCOLS, presetFor, UNKNOWN_PROTOCOL_HINT } from "../../lib/protocols";
import { effectiveProxyLabel } from "../../lib/proxyUi";
import { toastError } from "../../lib/toast";
import { useAsync } from "../../lib/useAsync";
import { useStore } from "../../store";
import { useCatalog } from "./CatalogPicker";
import { CatalogDialog, UpstreamFetchDialog } from "./ModelPickers";
import {
  blankModel,
  ModelList,
  type ModelState,
  rowFromEntry,
  rowFromUpstream,
  toDraft,
  toState,
} from "./ModelRows";

export function ProviderEditor({
  /** `null` = 新建。 */
  editing,
  onClose,
}: {
  editing: string | null;
  onClose: (changed: boolean) => void;
}) {
  const t = useT();
  const [loaded, setLoaded] = useState<ProviderDetail | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);

  // 表单。新建时先给一份空壳。
  // 新建时渠道名先跟着默认协议走，选别的协议会跟着换（见 changeKind）。
  const [name, setName] = useState(editing ?? "anthropic");
  const [kind, setKind] = useState("anthropic");
  // 防重名（新建与改名都要）：保存是按名字 upsert 的，撞上已有渠道会把它整个覆盖掉。
  const [existing, setExisting] = useState<string[]>([]);
  const [baseUrl, setBaseUrl] = useState("");
  const [apiKey, setApiKey] = useState("");
  // 留空 = 不改；想真的清掉已存的密钥得明说。两种意图不能共用一个空串。
  const [clearKey, setClearKey] = useState(false);
  // 渠道自己的代理。默认 `inherit` = 跟随「设置 → 网络」里的应用默认。
  const [proxyMode, setProxyMode] = useState<ProxyMode>("inherit");
  const [proxyUrl, setProxyUrl] = useState("");
  const [serverTools, setServerTools] = useState<string[]>([]);
  const [maxUses, setMaxUses] = useState("");
  const [models, setModels] = useState<ModelState[]>([blankModel()]);
  /** 系统里检测到的代理，用来把「跟随系统代理」写成实际地址。 */
  const [detected, setDetected] = useState<string | null>(null);
  const [customTool, setCustomTool] = useState("");

  const [unsupported, setUnsupported] = useState<string[]>([]);
  const [saving, setSaving] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  /** 用户点过的模板（只用于高亮）。 */
  const [templateId, setTemplateId] = useState<string | null>(null);
  /** 当前 baseUrl 对应 models.dev 的哪家 —— 模型能不能从目录里选就看它。 */
  const [catalogProvider, setCatalogProvider] = useState<string | null>(null);
  /** 打开「从上游拉取」/「从目录多选」。 */
  const [picker, setPicker] = useState<"upstream" | "catalog" | null>(null);

  const templates = useAsync(listProviderTemplates, []);
  const appProxy = useStore((s) => s.settings);

  useEffect(() => {
    let alive = true;
    systemProxy()
      .then((p) => alive && setDetected(p))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, []);

  // 编辑时拉原始配置回填。
  useEffect(() => {
    listChannels()
      .then((cs) => setExisting(cs.map((c) => c.name)))
      .catch(() => setExisting([]));
    if (!editing) {
      setModels([blankModel()]);
      return;
    }
    let cancelled = false;
    getProviderDetail(editing)
      .then((d) => {
        if (cancelled) return;
        setLoaded(d);
        setKind(d.kind);
        setBaseUrl(d.base_url);
        setServerTools(d.server_tools);
        setProxyMode(d.proxy_mode);
        setProxyUrl(d.proxy_url);
        setMaxUses(d.server_tool_max_uses ? String(d.server_tool_max_uses) : "");
        setModels(d.models.length > 0 ? d.models.map(toState) : [blankModel()]);
        // api_key 刻意不回填：留空即「不改」。
      })
      .catch((e) => !cancelled && setLoadError(String(e)));
    return () => {
      cancelled = true;
    };
  }, [editing]);

  // 勾了哪些工具、当前协议认不认。直接问后端 —— 前端自己维护这张表会漂移。
  useEffect(() => {
    let cancelled = false;
    checkServerTools(kind, serverTools)
      .then(([, bad]) => !cancelled && setUnsupported(bad))
      .catch(() => !cancelled && setUnsupported([]));
    return () => {
      cancelled = true;
    };
  }, [kind, serverTools]);

  // 认「这个地址是哪家」。地址留空时回落到协议预设的目录（官方渠道不填地址也认得出）；
  // 填了地址就必须以地址为准 —— 用户完全可能把 kind=anthropic 指到中转站上，
  // 那时用 anthropic 的目录会把中转站的模型名一个个对错。
  useEffect(() => {
    if (!baseUrl.trim()) {
      setCatalogProvider(presetFor(kind)?.metaProvider || null);
      return;
    }
    let cancelled = false;
    // 每敲一个字母打一次 IPC 没必要，也避免请求乱序覆盖。
    const timer = setTimeout(() => {
      detectCatalogProvider(baseUrl)
        .then((p) => !cancelled && setCatalogProvider(p))
        .catch(() => !cancelled && setCatalogProvider(null));
    }, 400);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [baseUrl, kind]);

  const preset = presetFor(kind);
  // 编辑已有渠道：名字可以改，但预设、跟着协议换名、预填模型这些「新建才有」的行为都不要。
  const nameLocked = editing !== null;
  const renaming = editing !== null && name.trim() !== editing;

  // 旧配置里可能写着别名 kind（`deepseek` 之类）。下拉只列三种线协议，所以要把
  // 当前这个别名单独塞进去 —— 否则选择框会显示成占位符，看着像配置丢了。
  const alias = preset && preset.kind !== preset.protocol ? preset : undefined;
  const protocolOptions = useMemo(() => {
    const opts = PROTOCOLS.map((p) => ({
      value: p.kind,
      label: p.label,
      hint: p.kind,
    }));
    if (alias) {
      opts.push({
        value: alias.kind,
        label: `${alias.label}${t("prov.aliasTag")}`,
        hint: `${alias.kind} → ${alias.protocol}`,
      });
    }
    return opts;
  }, [alias]);
  const catalog = useCatalog(catalogProvider ?? "");

  const addRows = (rows: ModelState[]) =>
    setModels((ms) => {
      // 空壳行会被下面的过滤去掉；同名块也不再重复加 —— 重复的块名在 TOML 里是覆盖。
      // `fresh` 内部也要去重：上游可能同时给出 `a.b` 与 `a-b`，块名归一后撞车。
      const taken = new Set(ms.map((m) => m.name.trim()).filter(Boolean));
      const fresh = rows.filter((r) => {
        const k = r.name.trim();
        if (!k || taken.has(k)) return false;
        taken.add(k);
        return true;
      });
      const kept = ms.filter((m) => m.name.trim() || m.meta.trim());
      return [...kept, ...fresh];
    });

  /**
   * 套用一个模板：协议、地址、渠道名一起填好，再把目录里的推荐模型填进列表 ——
   * 用户只剩填密钥。模板行只在新建时出现，所以这里不用管编辑中的渠道。
   *
   * 渠道名只在「还是空的」或「还是上一个模板的默认名」时才换：用户自己起过名字
   * （甚至已经改成了 `ds`）不该被覆盖。
   */
  const applyTemplate = async (tpl: ProviderTemplate) => {
    setTemplateId(tpl.id);
    const autoName = name.trim() === "" || templates.data?.some((x) => x.name === name);
    if (autoName) setName(tpl.name);
    setKind(tpl.kind);
    setBaseUrl(tpl.base_url);

    if (!tpl.catalog) {
      setModels([blankModel()]);
      return;
    }
    const catalog = tpl.catalog;
    try {
      const entries = await recommendedCatalogModels(catalog);
      setModels(entries.length > 0 ? entries.map((e) => rowFromEntry(catalog, e)) : [blankModel()]);
    } catch {
      // 目录还没拉过、或者缓存坏了：留一行空的，用户可以用「从上游拉取」问上游。
      setModels([blankModel()]);
    }
  };

  // 新建官方渠道：目录回来了、用户还没动过任何一行 —— 预选目录里最新的那个。
  // 模板没覆盖到的（比如手动选了 kind = anthropic）走这条路。
  //
  // 三个条件缺一不可：认得出目录服务商、条目**确实属于**这一家（`catalog.providerId`
  // 与 `catalogProvider` 是两回事 —— 换了 base_url 之后前者要等下一次拉取才换，
  // 只看 `entries` 会拿上一家的目录拼出 `/claude-fable-5-2` 这种没有服务商的 meta）、
  // 以及这一行还是空的。
  useEffect(() => {
    if (nameLocked || !catalogProvider || templateId) return;
    if (!catalog.entries || catalog.providerId !== catalogProvider) return;
    const first = catalog.entries.find((e) => !e.deprecated);
    if (!first) return;
    setModels((ms) =>
      ms.length === 1 && !ms[0].name.trim() && !ms[0].meta.trim()
        ? [rowFromEntry(catalog.providerId, first)]
        : ms,
    );
  }, [catalog.entries, catalog.providerId, catalogProvider, nameLocked, templateId]);

  // 新建时渠道名跟着协议走、换了协议就把目录预填的模型清掉。
  // 有一行是用户手写的就整个不动。
  const changeKind = (k: string) => {
    if (!nameLocked && (name.trim() === "" || name === kind)) setName(k);
    setTemplateId(null);
    if (!nameLocked) {
      setModels((ms) => (ms.every((m) => !m.name.trim() && !m.meta.trim()) ? [blankModel()] : ms));
    }
    setKind(k);
  };

  const duplicate = name.trim() !== editing && existing.includes(name.trim());

  const valid = useMemo(() => {
    if (!name.trim() || duplicate) return false;
    if (!kind.trim()) return false;
    // 模型行允许整行留空（用户点了「添加」还没填），但不能有半填的。
    return models.every((m) => {
      const empty = !m.name.trim() && !m.meta.trim();
      return empty || (m.name.trim() !== "" && m.meta.trim() !== "");
    });
  }, [name, kind, models, duplicate]);

  const addTool = (raw: string) => {
    const v = raw.trim();
    if (v && !serverTools.includes(v)) setServerTools([...serverTools, v]);
  };

  async function submit() {
    setSaving(true);
    try {
      const draft: ProviderDraft = {
        name: name.trim(),
        kind: kind.trim(),
        // 三态：明确要清 → 空串；敲了东西 → 那个值；什么都没动 → null（保持原样）。
        api_key: clearKey ? "" : apiKey === "" ? null : apiKey,
        // 空 base_url 就是「删掉这个键」，carter 会回落到协议的默认地址。
        base_url: baseUrl.trim(),
        server_tools: serverTools,
        server_tool_max_uses: maxUses.trim() ? Number(maxUses.replace(/\D/g, "")) : null,
        models: models.filter((m) => m.name.trim() && m.meta.trim()).map(toDraft),
        // 改名时后端把整段挪过去，并改写默认模型、副模型、定时任务里的引用。
        rename_from: editing,
        proxy_mode: proxyMode,
        proxy_url: proxyUrl.trim(),
      };
      await saveProvider(draft);
      onClose(true);
    } catch (e) {
      toastError(e);
    } finally {
      setSaving(false);
    }
  }

  async function doDelete() {
    if (!editing) return;
    setSaving(true);
    try {
      await deleteProvider(editing);
      onClose(true);
    } catch (e) {
      toastError(e);
    } finally {
      setSaving(false);
    }
  }

  // 已知的工具名（当前协议的快选 + 各协议常见名字的并集），供 chip 快选。
  const knownTools = useMemo(() => {
    const set = new Set<string>();
    for (const p of PROTOCOLS) for (const tool of p.serverTools) set.add(tool);
    for (const tool of preset?.serverTools ?? []) set.add(tool);
    return [...set];
  }, [preset]);

  return (
    <Modal
      title={editing ? t("prov.editTitle", { name: editing }) : t("prov.newTitle")}
      onClose={() => onClose(false)}
      width={620}
      footer={
        <>
          {editing && (
            <Button
              variant="danger"
              className="mr-auto"
              onClick={() => setConfirmDelete(true)}
              disabled={saving}
            >
              {t("prov.delete")}
            </Button>
          )}
          <Button onClick={() => onClose(false)} disabled={saving}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" onClick={submit} disabled={!valid || saving}>
            {saving ? t("common.saving") : t("common.save")}
          </Button>
        </>
      }
    >
      {loadError && (
        <div className="mb-3">
          <Banner kind="error">{loadError}</Banner>
        </div>
      )}

      {/* 预设 ------------------------------------------------------------ */}
      {!nameLocked && (
        <Field label={t("prov.preset")} hint={t("prov.presetHint")}>
          <div className="flex flex-wrap gap-1.5">
            {(templates.data ?? []).map((tpl) => (
              <button
                key={tpl.id}
                type="button"
                title={tpl.note}
                onClick={() => void applyTemplate(tpl)}
                className={`rounded-md border px-2 py-1 text-xs transition-colors ${
                  templateId === tpl.id
                    ? "border-dim bg-base text-ink"
                    : "border-edge text-dim hover:border-dim hover:text-ink"
                }`}
              >
                {tpl.label}
              </button>
            ))}
            <button
              type="button"
              onClick={() => {
                setTemplateId(null);
                setName("");
                setKind("openai_chat");
                setBaseUrl("");
                setModels([blankModel()]);
              }}
              className={`rounded-md border border-dashed px-2 py-1 text-xs transition-colors ${
                templateId === null
                  ? "border-dim text-ink"
                  : "border-edge text-dim hover:border-dim hover:text-ink"
              }`}
            >
              {t("prov.custom")}
            </button>
          </div>
          <div className="mt-1.5 text-[11px] leading-relaxed text-dim">
            {(templates.data ?? []).find((tpl) => tpl.id === templateId)?.note ??
              t("prov.customHint")}
          </div>
        </Field>
      )}

      <Field
        label={t("prov.name")}
        hint={
          duplicate ? (
            <span className="text-[var(--danger)]">{t("prov.nameDup")}</span>
          ) : renaming ? (
            t("prov.nameRename")
          ) : (
            t("prov.nameHint")
          )
        }
      >
        <Input
          mono
          value={name}
          onChange={(e) => setName(e.target.value)}
          placeholder={t("prov.namePlaceholder")}
        />
      </Field>

      <Field
        label={t("prov.protocol")}
        hint={
          preset
            ? preset.kind === preset.protocol
              ? t("prov.protocolUse", { protocol: preset.protocol })
              : t("prov.protocolAlias", { label: preset.label, protocol: preset.protocol })
            : t("prov.protocolUnknown")
        }
      >
        <Select value={kind} onChange={changeKind} options={protocolOptions} />
      </Field>
      {alias && (
        <div className="mb-3">
          <Banner kind="info">
            {t("prov.aliasBanner", { kind: alias.kind, protocol: alias.protocol })}
          </Banner>
        </div>
      )}
      {!preset && kind.trim() !== "" && (
        <div className="mb-3">
          <Banner kind="warn">
            <span className="flex items-start gap-2">
              <TriangleAlert size={13} className="icon-optical shrink-0" />
              {UNKNOWN_PROTOCOL_HINT}
            </span>
          </Banner>
        </div>
      )}

      <Field
        label="Base URL"
        hint={
          preset?.defaultBaseUrl
            ? t("prov.baseUrlHintDefault", { url: preset.defaultBaseUrl })
            : t("prov.baseUrlHintRequired")
        }
      >
        <Input
          mono
          value={baseUrl}
          onChange={(e) => setBaseUrl(e.target.value)}
          placeholder={preset?.defaultBaseUrl || "https://…"}
        />
      </Field>

      <Field
        label="API Key"
        hint={
          loaded?.has_api_key
            ? t("prov.keySetHint")
            : catalogProvider
              ? t("prov.keyOfficialHint")
              : t("prov.keyEnvHint")
        }
      >
        <Input
          mono
          type="password"
          value={clearKey ? "" : apiKey}
          onChange={(e) => {
            setClearKey(false);
            setApiKey(e.target.value);
          }}
          disabled={clearKey}
          placeholder={loaded?.has_api_key ? t("prov.keyMasked") : t("prov.keyPlaceholder")}
        />
      </Field>
      {loaded?.has_api_key && (
        <div className="-mt-2 mb-3 flex items-center gap-2 text-[11px] text-dim">
          <span className="min-w-0 flex-1 truncate">
            {t("prov.keyStoredBefore")}
            <span className="mono">{loaded.api_key || t("prov.keyEmpty")}</span>
            {t("prov.keyStoredAfter")}
          </span>
          <button
            onClick={() => setClearKey((c) => !c)}
            className={`shrink-0 rounded border px-1.5 py-0.5 transition-colors ${
              clearKey
                ? "border-[var(--error-border)] text-[var(--danger)]"
                : "border-edge hover:text-ink"
            }`}
          >
            {clearKey ? t("prov.keyClearing") : t("prov.keyClear")}
          </button>
        </div>
      )}

      <Field label={t("prov.proxy")} hint={t("prov.proxyHint")}>
        <ProxyPicker
          mode={proxyMode}
          url={proxyUrl}
          onChange={({ mode, url }) => {
            setProxyMode(mode);
            setProxyUrl(url);
          }}
        />
        <div className="mt-1.5 flex items-center gap-1 text-[11px] text-dim">
          <span className="text-dim/80">{t("proxy.effective")}</span>
          <span className="truncate text-ink/80">
            {effectiveProxyLabel(
              {
                mode: proxyMode,
                url: proxyUrl,
                inherited: {
                  mode: appProxy?.proxy_mode ?? "system",
                  url: appProxy?.proxy_url ?? "",
                },
                systemProxy: detected,
              },
              t,
            )}
          </span>
        </div>
      </Field>

      <Field
        label={t("prov.serverTools")}
        hint={unsupported.length > 0 ? t("prov.serverToolsBad") : t("prov.serverToolsHint")}
      >
        <div className="flex flex-wrap gap-1.5">
          {serverTools.length === 0 && (
            <span className="text-xs text-dim">{t("prov.noTools")}</span>
          )}
          {serverTools.map((tool) => {
            const bad = unsupported.includes(tool);
            return (
              <span
                key={tool}
                className={`inline-flex items-center gap-1 rounded border px-1.5 py-0.5 text-[11px] ${
                  bad
                    ? "border-[var(--error-border)] bg-[var(--error-bg)] text-[var(--danger)]"
                    : "border-edge text-ink"
                }`}
              >
                <span className="mono">{tool}</span>
                {bad && <span title={t("prov.toolBadTip")}>{t("prov.toolBad")}</span>}
                <button
                  onClick={() => setServerTools(serverTools.filter((x) => x !== tool))}
                  aria-label={t("prov.removeTool", { tool })}
                  className="text-dim transition-colors hover:text-ink"
                >
                  <X size={10} />
                </button>
              </span>
            );
          })}
        </div>
        <div className="mt-2 flex flex-wrap gap-1">
          {knownTools
            .filter((tool) => !serverTools.includes(tool))
            .map((tool) => (
              <button
                key={tool}
                onClick={() => addTool(tool)}
                className="rounded border border-dashed border-edge px-1.5 py-0.5 text-[11px] text-dim transition-colors hover:border-dim hover:text-ink"
              >
                + {tool}
              </button>
            ))}
        </div>
        <div className="mt-2 flex gap-2">
          <Input
            mono
            value={customTool}
            onChange={(e) => setCustomTool(e.target.value)}
            onKeyDown={(e) => {
              if (isImeComposing(e)) return;
              if (e.key === "Enter") {
                e.preventDefault();
                addTool(customTool);
                setCustomTool("");
              }
            }}
            placeholder={t("prov.customToolPlaceholder")}
            className="flex-1 py-1.5 text-xs"
          />
        </div>
      </Field>

      <Field label={t("prov.maxUses")} hint={t("prov.maxUsesHint")}>
        <Input
          mono
          value={maxUses}
          onChange={(e) => setMaxUses(e.target.value.replace(/\D/g, ""))}
          placeholder={t("prov.maxUsesPlaceholder")}
        />
      </Field>

      {/* 模型列表 --------------------------------------------------------- */}
      <ModelList
        models={models}
        setModels={setModels}
        catalogProvider={catalogProvider}
        catalog={catalog}
        onFetchUpstream={() => setPicker("upstream")}
        onPickCatalog={() => setPicker("catalog")}
      />

      <div className="flex items-center gap-2 text-[11px] leading-relaxed text-dim">
        <CircleCheck size={12} className="shrink-0" />
        {t("prov.hotReload")}
      </div>

      {picker === "upstream" && (
        <UpstreamFetchDialog
          kind={kind}
          baseUrl={baseUrl}
          apiKey={apiKey}
          provider={editing}
          onClose={() => setPicker(null)}
          onApply={(rows) => {
            addRows(rows.map((r) => rowFromUpstream(r.name, r.meta)));
            setPicker(null);
          }}
        />
      )}

      {picker === "catalog" && catalogProvider && (
        <CatalogDialog
          providerId={catalogProvider}
          onClose={() => setPicker(null)}
          onApply={(entries) => {
            addRows(entries.map((e) => rowFromEntry(catalogProvider, e)));
            setPicker(null);
          }}
        />
      )}

      {confirmDelete && editing && (
        <ConfirmDialog
          title={t("prov.delete")}
          danger
          confirmLabel={t("common.confirmDelete")}
          message={<>{t("prov.deleteMessage", { name: editing })}</>}
          onCancel={() => setConfirmDelete(false)}
          onConfirm={() => {
            setConfirmDelete(false);
            void doDelete();
          }}
        />
      )}
    </Modal>
  );
}

/** 一个布尔开关行（MCP 用）。 */
export function SwitchRow({
  label,
  hint,
  checked,
  onChange,
}: {
  label: string;
  hint?: string;
  checked: boolean;
  onChange: (v: boolean) => void;
}) {
  return (
    <div className="flex items-center gap-3">
      <div className="min-w-0 flex-1">
        <div className="text-sm text-ink">{label}</div>
        {hint && <div className="text-[11px] text-dim">{hint}</div>}
      </div>
      <Switch checked={checked} onChange={onChange} label={label} />
    </div>
  );
}
