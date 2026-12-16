// 单个模型的编辑弹窗。
//
// 与「渠道」页那个大编辑框的分工：那边一次管一个渠道的全部模型，这边只管一个，
// 用的人是「我已经知道要加哪个模型」而不是「我要从头配一个渠道」。
// 两者写的是同一段配置（`[providers.X.models.Y]`），只是入口不同。
//
// 所以这里的字段是同一个模型行在渠道编辑框里的那几栏：块名、下发名、meta、
// 推理档位。meta 一样可以从目录里选、也可以在目录里搜出来绑上。
//
// 「这个渠道是哪家官方」由渠道列表里的 base_url 决定（而不是只看 kind）：
// 把一个 kind=anthropic 的渠道指到中转站上时，用 anthropic 的目录会把名字逐个对错。

import { Search } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { Button } from "../../components/ui/Button";
import { Field, Input } from "../../components/ui/Input";
import { ConfirmDialog, Modal } from "../../components/ui/Panel";
import { Select } from "../../components/ui/Select";
import {
  type ChannelRow,
  deleteModel,
  detectCatalogProvider,
  listChannels,
  type ModelRow,
  saveModel,
} from "../../lib/api";
import { useT } from "../../lib/i18n";
import {
  presetFor,
  REASONING_EFFORTS,
  reasoningIsCustom,
  reasoningText,
} from "../../lib/protocols";
import { toastError } from "../../lib/toast";
import { useAsync } from "../../lib/useAsync";
import { useAutoMetaBind } from "./autoMeta";
import {
  applyPick,
  blockNameFor,
  CatalogError,
  CatalogPicker,
  catalogIdOf,
  useCatalog,
} from "./CatalogPicker";
import { MetaFacts, MetaSearchDialog, useMetaInfo } from "./ModelPickers";

export function ModelEditor({
  /** 给了就是在编辑这一条；`null` 是新增。 */
  editing,
  onClose,
}: {
  editing: ModelRow | null;
  onClose: (changed: boolean) => void;
}) {
  const t = useT();
  const channels = useAsync(listChannels, []);

  const [provider, setProvider] = useState(editing?.provider ?? "");
  const [name, setName] = useState(editing?.name ?? "");
  const [meta, setMeta] = useState(editing?.meta ?? "");
  const [apiName, setApiName] = useState(editing?.api_name ?? "");
  const [reasoning, setReasoning] = useState(reasoningText(editing?.default_reasoning));
  // 配置里手写的 `{ budget = 1024 }` 界面表达不了 —— 只展示、不改写。
  const reasoningCustom = reasoningIsCustom(editing?.default_reasoning);
  // 编辑时块名是这条记录的身份，改了就是另一个模型 —— 挡住。
  const nameLocked = editing !== null;

  const [saving, setSaving] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [searching, setSearching] = useState(false);

  // 渠道列表可能还没拉回来（或者编辑的渠道刚被删掉），用编辑目标兜底一个空壳，
  // 否则下拉会是空的、而当前值又不在选项里。
  const options = useMemo<ChannelRow[]>(() => {
    const list = channels.data ?? [];
    if (provider && !list.some((c) => c.name === provider)) {
      return [
        {
          name: provider,
          kind: "",
          protocol: "",
          base_url: "",
          has_api_key: false,
          unsupported_server_tools: [],
          supported_server_tools: [],
          models: [],
          is_default: false,
          proxy_mode: "inherit",
          proxy_url: "",
        },
        ...list,
      ];
    }
    return list;
  }, [channels.data, provider]);

  const channel = options.find((c) => c.name === provider);
  const providerKind = channel?.kind ?? "";

  // 「这个渠道对应目录里的哪家」：有 base_url 就以它为准（认不出就是没有目录），
  // 没填地址才回落到协议预设 —— 与渠道编辑框同一条规则。
  const [catalogProvider, setCatalogProvider] = useState<string | null>(null);
  useEffect(() => {
    const baseUrl = channel?.base_url?.trim() ?? "";
    if (!baseUrl) {
      setCatalogProvider(presetFor(providerKind)?.metaProvider || null);
      return;
    }
    let cancelled = false;
    detectCatalogProvider(baseUrl)
      .then((p) => !cancelled && setCatalogProvider(p))
      .catch(() => !cancelled && setCatalogProvider(null));
    return () => {
      cancelled = true;
    };
  }, [channel?.base_url, providerKind]);

  const catalog = useCatalog(catalogProvider ?? "");
  const pickedId = catalogIdOf(meta, catalogProvider ?? "");
  const infos = useMetaInfo(meta.trim() ? [meta.trim()] : []);
  const info = meta.trim() ? infos[meta.trim()] : undefined;

  // 只填了块名 / 实际模型名时，顺手把 meta 绑上 —— 与渠道编辑框里的模型行同一条逻辑。
  // 绑定只写 meta，块名与下发名保持用户写的。
  useAutoMetaBind(
    [{ name, meta }],
    (hitName, hitMeta) => {
      if (name.trim() !== hitName || meta.trim() === hitMeta) return;
      setMeta(hitMeta);
    },
    catalogProvider,
  );

  const valid = provider.trim() !== "" && name.trim() !== "" && meta.trim() !== "";

  async function submit() {
    setSaving(true);
    try {
      await saveModel(provider, {
        name: name.trim(),
        meta: meta.trim(),
        api_name: apiName.trim() || null,
        // 自定义取值传 null = 别动这个键；否则空串 = 删掉它。
        default_reasoning: reasoningCustom ? null : reasoning,
      });
      onClose(true);
    } catch (e) {
      toastError(e);
    } finally {
      setSaving(false);
    }
  }

  async function doDelete() {
    setSaving(true);
    try {
      await deleteModel(provider, name);
      onClose(true);
    } catch (e) {
      toastError(e);
    } finally {
      setSaving(false);
    }
  }

  return (
    <Modal
      title={editing ? t("mEdit.editTitle", { ref: editing.reference }) : t("mEdit.addTitle")}
      onClose={() => onClose(false)}
      width={480}
      footer={
        <>
          {editing && (
            <Button
              variant="danger"
              className="mr-auto"
              onClick={() => setConfirmDelete(true)}
              disabled={saving}
            >
              {t("mEdit.delete")}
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
      <Field label={t("mEdit.provider")} hint={t("mEdit.providerHint")}>
        <Select
          value={provider}
          onChange={setProvider}
          disabled={nameLocked}
          placeholder={t("mEdit.providerPlaceholder")}
          options={options.map((c) => ({ value: c.name, label: c.name }))}
        />
      </Field>

      <CatalogError catalog={catalog} />
      {catalogProvider && catalog.entries && catalog.providerId === catalogProvider && (
        <Field label={t("mEdit.fromCatalog")} hint={t("mEdit.fromCatalogHint")}>
          <CatalogPicker
            entries={catalog.entries}
            value={catalog.entries.some((e) => e.id === pickedId) ? pickedId : ""}
            onPick={(e) => {
              const next = applyPick({ name, meta, api_name: apiName }, catalogProvider ?? "", e);
              // 编辑时块名是这条记录的身份，不能跟着换 —— 那就靠 api_name 指到真名上。
              const block = nameLocked ? name : next.name;
              setName(block);
              setMeta(next.meta);
              setApiName(block === e.id ? "" : e.id);
            }}
          />
        </Field>
      )}

      <Field label={t("mEdit.blockName")} hint={t("mEdit.blockNameHint")}>
        <Input
          mono
          value={name}
          onChange={(e) => setName(e.target.value)}
          disabled={nameLocked}
          placeholder={t("mEdit.blockNamePlaceholder")}
        />
      </Field>

      <Field
        label="meta"
        hint={
          <button
            onClick={() => setSearching(true)}
            className="inline-flex items-center gap-1 text-dim transition-colors hover:text-ink"
          >
            <Search size={10} />
            {t("mEdit.searchCatalog")}
          </button>
        }
      >
        <Input
          mono
          value={meta}
          onChange={(e) => setMeta(e.target.value)}
          placeholder={t("mEdit.metaPlaceholder")}
        />
      </Field>
      <div className="-mt-2 mb-3">
        <MetaFacts meta={meta} info={info} />
      </div>

      <Field label={t("mEdit.apiName")} hint={t("mEdit.apiNameHint")}>
        <Input
          mono
          value={apiName}
          onChange={(e) => setApiName(e.target.value)}
          placeholder={t("mEdit.apiNamePlaceholder")}
        />
      </Field>

      <Field
        label={t("mEdit.reasoning")}
        hint={reasoningCustom ? t("mEdit.reasoningCustom") : t("mEdit.reasoningEmpty")}
      >
        {reasoningCustom ? (
          <div className="rounded-md border border-dashed border-edge px-3 py-2 text-sm text-dim">
            {t("mEdit.reasoningCustomBody", {
              value: JSON.stringify(editing?.default_reasoning),
            })}
          </div>
        ) : (
          <Select
            value={reasoning}
            onChange={setReasoning}
            options={REASONING_EFFORTS.map((r) => ({ value: r.value, label: t(r.label) }))}
          />
        )}
      </Field>

      {/* 顺手把现有渠道下有哪些模型列出来 —— 免得在同一个块名上重复添加。 */}
      {editing === null && provider && (
        <ExistingModels models={options.find((c) => c.name === provider)?.models ?? []} />
      )}

      {searching && (
        <MetaSearchDialog
          title={t("mEdit.searchMeta")}
          initial={name || apiName}
          onClose={() => setSearching(false)}
          onPick={(hit) => {
            // 只换 meta（以及空着的块名）。下发名是「发什么给上游」，与元数据无关 ——
            // 手动搜 meta 的场合恰恰是名字对不上，这时候拿目录 id 去覆盖它最容易错。
            setName((n) => n.trim() || blockNameFor(hit.id));
            setMeta(hit.meta);
            setSearching(false);
          }}
        />
      )}

      {confirmDelete && editing && (
        <ConfirmDialog
          title={t("mEdit.delete")}
          danger
          confirmLabel={t("common.confirmDelete")}
          message={
            editing.is_default
              ? `${t("mEdit.deleteMessage", { ref: editing.reference })} ${t("mEdit.deleteDefaultWarn")}`
              : t("mEdit.deleteMessage", { ref: editing.reference })
          }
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

/** 当前渠道下已有的模型名。纯提示，不可点。 */
function ExistingModels({ models }: { models: string[] }) {
  const t = useT();
  if (models.length === 0) return null;
  return (
    <div className="mt-1 flex flex-wrap items-center gap-1 text-[11px] text-dim">
      <span>{t("mEdit.existing")}</span>
      {models.map((n) => (
        <span key={n} className="mono rounded bg-bubble px-1.5 py-0.5">
          {n}
        </span>
      ))}
    </div>
  );
}
