// 工具页：内置工具的开关。
//
// ## 这个开关只影响本应用
//
// carter 0.1.4 的 `ToolRegistry` 是「全部常开」，`Config` 里也没有开关字段，
// 所以名单存在 `~/.carter-app/settings.json`（应用私有数据，见方案 D8）。
// carter CLI 读不到它、也不会受它影响 —— 页面上必须把这句话说出来，
// 否则用户会以为在命令行里也关掉了。

import { ChevronRight } from "lucide-react";
import { useEffect, useState } from "react";
import { Input, Segmented, Switch } from "../../components/ui/Input";
import { Banner, Card, Collapse } from "../../components/ui/Panel";
import {
  type AppSettings,
  type BashTimeoutSettings,
  type CuaApp,
  type CuaStatus,
  cuaStatus,
  getBashTimeout,
  listCuaApps,
  listCuaGrants,
  listTools,
  type OnTimeout,
  setAppSettings,
  setBashTimeout,
  setCuaGrant,
  type ToolRow,
} from "../../lib/api";
import { useT } from "../../lib/i18n";
import { toastError } from "../../lib/toast";
import { useAsync } from "../../lib/useAsync";
import { useStore } from "../../store";
import { AsyncBody, PageIntro, PageTitle } from "./AsyncBody";

function ToolItem({ t, onToggle }: { t: ToolRow; onToggle: (v: boolean) => void }) {
  const tr = useT();
  const [open, setOpen] = useState(false);
  return (
    <Card className="space-y-2">
      <div className="flex items-center gap-2">
        <span className="mono text-sm text-ink">{t.name}</span>
        {t.note && <span className="text-[10px] text-dim">{t.note}</span>}
        <span className="ml-auto">
          {t.toggleable ? (
            <Switch checked={t.enabled} onChange={onToggle} label={t.name} />
          ) : (
            <span className="text-[10px] text-dim">{tr("tools.alwaysOn")}</span>
          )}
        </span>
      </div>
      <div className="text-xs leading-relaxed text-dim">
        {t.description || tr("tools.noDescription")}
      </div>

      {t.parameters != null && (
        <div className="border-t border-edge pt-2">
          <button
            onClick={() => setOpen((o) => !o)}
            className="flex w-full items-center gap-1.5 text-left text-[11px] text-dim transition-colors hover:text-ink"
          >
            <ChevronRight
              size={11}
              className={`shrink-0 transition-transform ${open ? "rotate-90" : ""}`}
            />
            {tr("tools.parameters")}
          </button>
          <Collapse open={open}>
            <pre className="mono mt-2 max-h-72 overflow-auto rounded-md bg-base p-2 text-[11px] leading-relaxed text-ink">
              {JSON.stringify(t.parameters, null, 2)}
            </pre>
          </Collapse>
        </div>
      )}
    </Card>
  );
}

/**
 * bash 前台命令的超时：多久、超时之后转后台还是结束。
 *
 * 存在 `config.toml`（carter CLI 也认），改完下一条命令生效。两种处理给模型的话不一样
 * —— 它要知道命令是还在后台跑，还是已经没了。
 */
function BashTimeoutRow() {
  const t = useT();
  const state = useAsync(getBashTimeout, []);
  const cur = state.data;
  // 秒数在输入框里先改草稿，失焦 / 回车才存：边打边存会在「1」「12」「120」上各写一次盘。
  const [draft, setDraft] = useState("");
  useEffect(() => {
    if (cur) setDraft(String(cur.secs));
  }, [cur]);

  function save(next: BashTimeoutSettings) {
    setBashTimeout(next.secs, next.on_timeout)
      .then(() => state.reload())
      .catch((e) => {
        toastError(e);
        if (cur) setDraft(String(cur.secs));
      });
  }

  function commitSecs() {
    if (!cur) return;
    const n = Math.round(Number(draft));
    if (!Number.isFinite(n) || n === cur.secs) {
      setDraft(String(cur.secs));
      return;
    }
    save({ ...cur, secs: n });
  }

  if (!cur) return null;
  return (
    <div className="mb-4 rounded-xl border border-edge bg-card px-4 py-3">
      <div className="flex flex-wrap items-center gap-3">
        <span className="text-sm text-ink">{t("tools.timeout")}</span>
        <span className="flex items-center gap-1.5">
          <Input
            type="number"
            min={5}
            max={3600}
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onBlur={commitSecs}
            onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
            className="w-20 text-xs"
          />
          <span className="text-xs text-dim">{t("tools.seconds")}</span>
        </span>
        <span className="text-xs text-dim">{t("tools.onTimeout")}</span>
        <Segmented<OnTimeout>
          value={cur.on_timeout}
          options={[
            { id: "background", label: t("tools.background") },
            { id: "kill", label: t("tools.kill") },
          ]}
          onChange={(on_timeout) => save({ ...cur, on_timeout })}
        />
      </div>
      <div className="mt-1.5 text-[11px] leading-relaxed text-dim">
        {cur.on_timeout === "background" ? t("tools.backgroundHint") : t("tools.killHint")}
      </div>
    </div>
  );
}

/// 电脑操作的授权表。
///
/// 契约层默认拒绝：授权表里没有的应用一律 `APP_ACCESS_DENIED`。所以这张表就是
/// 用户唯一能点「同意」的地方 —— 少了它，模型每次都会撞墙而用户无从下手。
type CuaRow = { app: CuaApp; allow: boolean };

async function loadCua(): Promise<{ status: CuaStatus; rows: CuaRow[] }> {
  const status = await cuaStatus();
  if (!status.supported) return { status, rows: [] };
  const [apps, grants] = await Promise.all([listCuaApps(), listCuaGrants()]);
  const allow = new Map(grants.map((g) => [g.app, g.allow] as const));
  return {
    status,
    rows: apps.map((app) => ({ app, allow: allow.get(app.id) ?? false })),
  };
}

function CuaSection() {
  const t = useT();
  const state = useAsync(loadCua, []);

  if (!state.data) return null;
  const { status } = state.data;

  return (
    <div className="mt-8">
      <div className="mb-2 text-sm text-ink">{t("cua.title")}</div>
      {!status.supported ? (
        <Banner kind="warn">{status.reason ?? t("cua.unsupported")}</Banner>
      ) : (
        <>
          <div className="mb-3 text-xs leading-relaxed text-dim">{t("cua.intro")}</div>
          <div className="space-y-2">
            {state.data.rows.length === 0 && (
              <div className="text-xs text-dim">{t("cua.empty")}</div>
            )}
            {state.data.rows.map(({ app, allow }) => (
              <Card key={app.id} className="flex items-center gap-2">
                <span className="mono text-xs text-dim">{app.id}</span>
                <span className="truncate text-sm text-ink">{app.name}</span>
                <span className="ml-auto flex items-center gap-2">
                  <span className="text-[11px] text-dim">
                    {allow ? t("cua.allowed") : t("cua.denied")}
                  </span>
                  <Switch
                    checked={allow}
                    onChange={(v) => {
                      void setCuaGrant(app.id, v).then(() => state.reload());
                    }}
                    label={app.name}
                  />
                </span>
              </Card>
            ))}
          </div>
          <div className="mt-3 flex items-center gap-2 text-[11px] text-dim">
            <button
              onClick={() => state.reload()}
              className="underline transition-colors hover:text-ink"
            >
              {t("cua.refresh")}
            </button>
            <span className="mono truncate">
              {t("cua.path")}: {status.grants_path}
            </span>
          </div>
        </>
      )}
    </div>
  );
}

export function ToolsPage() {
  const t = useT();
  // 会话 cwd 只影响 `skill` 那一行的说明：它要指出项目级目录在不在扫描范围里。
  const cwd = useStore((s) => s.cwd);
  const state = useAsync(() => listTools(cwd || null), [cwd]);
  const settings = useStore((s) => s.settings);
  const setSettings = useStore((s) => s.setSettings);
  const [saving, setSaving] = useState(false);

  async function toggle(name: string, enabled: boolean) {
    if (!settings) return;
    const disabled = enabled
      ? settings.disabled_tools.filter((d) => d !== name)
      : [...new Set([...settings.disabled_tools, name])];
    const next: AppSettings = { ...settings, disabled_tools: disabled };
    setSettings(next); // 先落界面，开关立刻响应
    setSaving(true);
    try {
      await setAppSettings(next);
    } catch (e) {
      // 存不下就把界面回滚 —— 否则用户以为关掉了，重启又回来了。
      setSettings(settings);
      toastError(e);
    } finally {
      setSaving(false);
    }
  }

  const off = settings?.disabled_tools ?? [];

  return (
    <>
      <PageTitle id="tools" fallback="工具" className="mb-4" />

      <PageIntro>{t("tools.intro")}</PageIntro>

      <div className="mb-4">
        <Banner kind="warn">{t("tools.localOnly")}</Banner>
      </div>

      <BashTimeoutRow />

      {off.length > 0 && (
        <div className="mb-4 text-xs text-dim">
          {t("tools.offCount", { n: off.length, names: off.join(", ") })}
          {saving && <span className="ml-2">{t("common.saving")}</span>}
        </div>
      )}

      <div className="space-y-2">
        <AsyncBody state={state} empty={t("tools.empty")}>
          {(tools: ToolRow[]) => (
            <>
              {tools.map((t) => (
                <ToolItem key={t.name} t={t} onToggle={(v) => void toggle(t.name, v)} />
              ))}
            </>
          )}
        </AsyncBody>
      </div>

      <CuaSection />
    </>
  );
}
