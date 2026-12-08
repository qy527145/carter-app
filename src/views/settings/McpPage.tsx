// MCP 页：server 的增删改。
//
// carter 的 `McpServerConfig` **没有** `Default`，`transport` 是必填 —— 表单得挡住空值。
// stdio 与 http 两种 transport 的字段是互斥的：后端只写当前 transport 用得上的键，
// 另一个的键会被删掉（留着一个用不上的 url 会让人以为它生效）。

import { Pencil, Plus, Server, Trash, X } from "lucide-react";
import { useState } from "react";
import { Button, IconButton } from "../../components/ui/Button";
import { Field, Input, Segmented } from "../../components/ui/Input";
import { Badge, Banner, Card, ConfirmDialog, Modal } from "../../components/ui/Panel";
import {
  deleteMcpServer,
  listMcpServers,
  type McpDraft,
  type McpServerRow,
  saveMcpServer,
} from "../../lib/api";
import { useT } from "../../lib/i18n";
import { toastError, toastOk } from "../../lib/toast";
import { useAsync } from "../../lib/useAsync";
import { AsyncBody, PageIntro, PageTitle } from "./AsyncBody";

type Pair = [string, string];

/** 键值对编辑器（env / headers 共用）。 */
function PairEditor({
  pairs,
  onChange,
  keyPlaceholder,
}: {
  pairs: Pair[];
  onChange: (p: Pair[]) => void;
  keyPlaceholder: string;
}) {
  const t = useT();
  return (
    <div className="space-y-1.5">
      {pairs.map((p, i) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: 键值对没有 id，键名还在编辑中（可能为空、可能重复）
        <div key={i} className="flex gap-2">
          <Input
            mono
            value={p[0]}
            onChange={(e) => onChange(pairs.map((x, j) => (j === i ? [e.target.value, x[1]] : x)))}
            placeholder={keyPlaceholder}
            className="flex-1 py-1.5 text-xs"
          />
          <Input
            mono
            value={p[1]}
            onChange={(e) => onChange(pairs.map((x, j) => (j === i ? [x[0], e.target.value] : x)))}
            placeholder={t("common.value")}
            className="flex-1 py-1.5 text-xs"
          />
          <IconButton
            title={t("mcp.removeRow")}
            onClick={() => onChange(pairs.filter((_, j) => j !== i))}
          >
            <X size={12} />
          </IconButton>
        </div>
      ))}
      <Button size="sm" onClick={() => onChange([...pairs, ["", ""]])}>
        <Plus size={12} />
        {t("mcp.addPair")}
      </Button>
    </div>
  );
}

function McpEditor({
  editing,
  onClose,
}: {
  editing: McpServerRow | null;
  onClose: (changed: boolean) => void;
}) {
  const t = useT();
  const [name, setName] = useState(editing?.name ?? "");
  const [enabled, setEnabled] = useState(editing?.enabled ?? true);
  const [transport, setTransport] = useState(editing?.transport ?? "stdio");
  const [command, setCommand] = useState(editing?.command ?? "");
  const [args, setArgs] = useState((editing?.args ?? []).join("\n"));
  const [url, setUrl] = useState(editing?.url ?? "");
  const [env, setEnv] = useState<Pair[]>(editing?.env ?? []);
  const [headers, setHeaders] = useState<Pair[]>(editing?.headers ?? []);
  const [saving, setSaving] = useState(false);

  const isStdio = transport === "stdio";
  const valid = name.trim() !== "" && (isStdio ? command.trim() !== "" : url.trim() !== "");

  async function submit() {
    setSaving(true);
    try {
      const draft: McpDraft = {
        name: name.trim(),
        enabled,
        transport,
        command: isStdio ? command.trim() : null,
        // 一行一个参数。空行去掉 —— 它们多半是编辑时的残留。
        args: isStdio
          ? args
              .split("\n")
              .map((a) => a.trim())
              .filter(Boolean)
          : [],
        env: isStdio ? env.filter(([k]) => k.trim()) : [],
        url: isStdio ? null : url.trim(),
        headers: isStdio ? [] : headers.filter(([k]) => k.trim()),
      };
      await saveMcpServer(draft);
      onClose(true);
    } catch (e) {
      toastError(e);
    } finally {
      setSaving(false);
    }
  }

  return (
    <Modal
      title={editing ? t("mcp.editTitle", { name: editing.name }) : t("mcp.addTitle")}
      onClose={() => onClose(false)}
      width={560}
      footer={
        <>
          <Button onClick={() => onClose(false)} disabled={saving}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" onClick={submit} disabled={!valid || saving}>
            {saving ? t("common.saving") : t("common.save")}
          </Button>
        </>
      }
    >
      <Field label={t("mcp.name")} hint={t("mcp.nameHint")}>
        <Input
          mono
          value={name}
          onChange={(e) => setName(e.target.value)}
          disabled={editing !== null}
          placeholder={t("mcp.namePlaceholder")}
        />
      </Field>

      <Field label={t("mcp.transport")}>
        <Segmented
          value={transport}
          onChange={setTransport}
          options={[
            { id: "stdio", label: t("mcp.stdio") },
            { id: "http", label: t("mcp.http") },
          ]}
        />
      </Field>

      {isStdio ? (
        <>
          <Field label="command" hint={t("common.required")}>
            <Input
              mono
              value={command}
              onChange={(e) => setCommand(e.target.value)}
              placeholder="npx"
            />
          </Field>
          <Field label="args" hint={t("mcp.argsHint")}>
            <textarea
              value={args}
              onChange={(e) => setArgs(e.target.value)}
              rows={3}
              placeholder={"-y\n@modelcontextprotocol/server-filesystem"}
              className="carter-field mono w-full resize-y rounded-md border border-edge bg-base px-3 py-2 text-sm text-ink outline-none transition-[border-color,box-shadow] placeholder:text-dim"
            />
          </Field>
          <Field label={t("mcp.env")} hint={t("mcp.pairs")}>
            <PairEditor pairs={env} onChange={setEnv} keyPlaceholder={t("mcp.envKey")} />
          </Field>
        </>
      ) : (
        <>
          <Field label="url" hint={t("common.required")}>
            <Input
              mono
              value={url}
              onChange={(e) => setUrl(e.target.value)}
              placeholder="https://mcp.example.com/sse"
            />
          </Field>
          <Field label={t("mcp.headers")} hint={t("mcp.pairs")}>
            <PairEditor pairs={headers} onChange={setHeaders} keyPlaceholder={t("mcp.headerKey")} />
          </Field>
        </>
      )}

      <label className="mb-2 flex items-center gap-2 text-xs text-dim">
        <input
          type="checkbox"
          checked={enabled}
          onChange={(e) => setEnabled(e.target.checked)}
          className="h-3.5 w-3.5 accent-[var(--accent)]"
        />
        {t("mcp.enable")}
      </label>

      <Banner kind="info">{t("mcp.sessionNote")}</Banner>
    </Modal>
  );
}

export function McpPage() {
  const t = useT();
  const state = useAsync(listMcpServers, []);
  const [editing, setEditing] = useState<McpServerRow | null | undefined>(undefined);
  const [confirming, setConfirming] = useState<string | null>(null);

  return (
    <>
      <div className="mb-4 flex items-center gap-2">
        <PageTitle id="mcp" fallback="MCP" className="mb-4" />
        <Button variant="primary" size="sm" className="ml-auto" onClick={() => setEditing(null)}>
          <Plus size={13} />
          {t("mcp.addServer")}
        </Button>
      </div>

      <PageIntro>{t("mcp.intro")}</PageIntro>

      <div className="space-y-2">
        <AsyncBody state={state} empty={<>{t("mcp.empty")}</>}>
          {(servers: McpServerRow[]) => (
            <>
              {servers.map((s) => (
                <Card key={s.name} className="space-y-1.5">
                  <div className="flex items-center gap-2">
                    <Server size={13} className="shrink-0 text-tone-blue" />
                    <span className="text-sm font-medium text-ink">{s.name}</span>
                    <Badge>{s.transport}</Badge>
                    {!s.enabled && <Badge tone="orange">{t("common.disabled")}</Badge>}
                    <span className="ml-auto flex shrink-0 items-center gap-1">
                      <IconButton title={t("common.edit")} onClick={() => setEditing(s)}>
                        <Pencil size={12} />
                      </IconButton>
                      <IconButton title={t("common.delete")} onClick={() => setConfirming(s.name)}>
                        <Trash size={12} />
                      </IconButton>
                    </span>
                  </div>
                  <div className="mono truncate text-[11px] text-dim" title={s.target}>
                    {s.target || "—"}
                    {s.args.length > 0 && <span className="ml-2">{s.args.join(" ")}</span>}
                  </div>
                  {(s.env.length > 0 || s.headers.length > 0) && (
                    <div className="flex flex-wrap gap-1 text-[10px] text-dim">
                      {[...s.env, ...s.headers].map(([k]) => (
                        <Badge key={k}>{k}</Badge>
                      ))}
                    </div>
                  )}
                </Card>
              ))}
            </>
          )}
        </AsyncBody>
      </div>

      {editing !== undefined && (
        <McpEditor
          editing={editing}
          onClose={(changed) => {
            setEditing(undefined);
            if (changed) state.reload();
          }}
        />
      )}

      {confirming && (
        <ConfirmDialog
          title={t("mcp.deleteTitle")}
          danger
          confirmLabel={t("common.confirmDelete")}
          message={<>{t("mcp.deleteMessage", { name: confirming })}</>}
          onCancel={() => setConfirming(null)}
          onConfirm={() => {
            const name = confirming;
            setConfirming(null);
            deleteMcpServer(name)
              .then(() => {
                toastOk(t("mcp.deleted", { name }));
                state.reload();
              })
              .catch(toastError);
          }}
        />
      )}
    </>
  );
}
