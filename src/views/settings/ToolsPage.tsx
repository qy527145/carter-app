// 工具页：内置工具的开关。
//
// ## 这个开关只影响本应用
//
// carter 0.1.4 的 `ToolRegistry` 是「全部常开」，`Config` 里也没有开关字段，
// 所以名单存在 `~/.carter-app/settings.json`（应用私有数据，见方案 D8）。
// carter CLI 读不到它、也不会受它影响 —— 页面上必须把这句话说出来，
// 否则用户会以为在命令行里也关掉了。

import { ChevronRight, Search, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button, IconButton } from "../../components/ui/Button";
import { Input, Segmented, Switch } from "../../components/ui/Input";
import { Banner, Card, Collapse } from "../../components/ui/Panel";
import {
  type AppSettings,
  type BashTimeoutSettings,
  type CuaStatus,
  cuaStatus,
  getBashTimeout,
  listCuaGrants,
  listTools,
  type OnTimeout,
  requestCuaPermission,
  revokeCuaGrant,
  setAppSettings,
  setBashTimeout,
  type ToolRow,
} from "../../lib/api";
import { useT } from "../../lib/i18n";
import { toastError } from "../../lib/toast";
import { useAsync } from "../../lib/useAsync";
import { useStore } from "../../store";
import { AsyncBody, PageIntro, PageTitle } from "./AsyncBody";
import { filterTools } from "./toolsFilter";

function ToolItem({
  t,
  enabled,
  onToggle,
}: {
  t: ToolRow;
  enabled: boolean;
  onToggle: (v: boolean) => void;
}) {
  const tr = useT();
  const [open, setOpen] = useState(false);
  return (
    <Card className="space-y-2">
      <div className="flex items-center gap-2">
        <span className="mono text-sm text-ink">{t.name}</span>
        {t.note && <span className="text-[10px] text-dim">{t.note}</span>}
        <span className="ml-auto">
          {t.toggleable ? (
            <Switch checked={enabled} onChange={onToggle} label={t.name} />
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
/// **只列已授权的程序**，不列「当前有哪些窗口」—— 窗口清单是每时每刻都在变的
/// 东西，铺出来就是十五行「已拒绝」，既没有信息量也没法操作。真正的入口是
/// 模型第一次要碰某个程序时那一次确认；这里只负责事后撤销和看全貌。
type CuaRow = { identity: string; name: string };

/** `C:\...\Code.exe` → `Code.exe`。 */
function fileName(path: string): string {
  const parts = path.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

async function loadCua(): Promise<{ status: CuaStatus; rows: CuaRow[] }> {
  const status = await cuaStatus();
  if (!status.supported) return { status, rows: [] };
  const grants = await listCuaGrants();
  const rows = grants
    .filter((g) => g.allow)
    .map((g) => ({ identity: g.app, name: fileName(g.app) }))
    .sort((a, b) => a.name.localeCompare(b.name));
  return { status, rows };
}

function CuaSection() {
  const t = useT();
  const state = useAsync(loadCua, []);
  const settings = useStore((s) => s.settings);
  const setSettings = useStore((s) => s.setSettings);

  async function toggleAuto(next: boolean) {
    if (!settings) return;
    const value: AppSettings = { ...settings, cua_auto_approve: next };
    setSettings(value); // 先落界面，开关立刻响应
    try {
      await setAppSettings(value);
    } catch (e) {
      setSettings(settings);
      toastError(e);
    }
  }

  async function requestPermission(kind: string) {
    try {
      await requestCuaPermission(kind);
      // 屏幕录制要重启应用才生效，所以这里不判断结果，重新读一次状态即可 ——
      // 界面会如实显示「未授予」，用户知道下一步是去勾选并重启。
      state.reload();
    } catch (e) {
      toastError(e);
    }
  }

  if (!state.data) return null;
  const { status, rows } = state.data;

  return (
    <div className="mt-8">
      <div className="mb-2 flex items-baseline gap-2">
        <span className="text-sm text-ink">{t("cua.title")}</span>
        {status.supported && (
          <span className="text-[11px] text-dim">{t("cua.grantedCount", { n: rows.length })}</span>
        )}
      </div>

      {!status.supported ? (
        <Banner kind="warn">{status.reason ?? t("cua.unsupported")}</Banner>
      ) : (
        <>
          {status.permissions.length > 0 && (
            <div className="mb-3 space-y-2">
              <div className="text-[11px] text-dim">{t("cua.permissions")}</div>
              {status.permissions.map((p) => (
                <Card key={p.kind} className="space-y-1">
                  <div className="flex items-center gap-2">
                    <span className="text-sm text-ink">{p.name}</span>
                    <span className={`text-[11px] ${p.granted ? "text-ok" : "text-danger"}`}>
                      {p.granted ? t("cua.permissionGranted") : t("cua.permissionMissing")}
                    </span>
                    {!p.granted && (
                      <button
                        onClick={() => void requestPermission(p.kind)}
                        className="ml-auto text-[11px] text-dim underline transition-colors hover:text-ink"
                      >
                        {t("cua.requestPermission")}
                      </button>
                    )}
                  </div>
                  {!p.granted && (
                    <div className="text-[11px] leading-relaxed text-dim">{p.hint}</div>
                  )}
                </Card>
              ))}
            </div>
          )}

          <div className="mb-3 text-xs leading-relaxed text-dim">{t("cua.intro")}</div>

          <Card className="mb-2 flex items-center gap-2">
            <span className="text-sm text-ink">{t("cua.autoApprove")}</span>
            <span className="text-[11px] text-dim">{t("cua.autoApproveHint")}</span>
            <span className="ml-auto">
              <Switch
                checked={settings?.cua_auto_approve ?? false}
                onChange={(v) => void toggleAuto(v)}
                label={t("cua.autoApprove")}
              />
            </span>
          </Card>

          {rows.length === 0 ? (
            <div className="rounded-xl border border-edge border-dashed px-4 py-3 text-xs text-dim">
              {t("cua.emptyGrants")}
            </div>
          ) : (
            <div className="space-y-2">
              {rows.map((row) => (
                <Card key={row.identity} className="space-y-1">
                  <div className="flex items-center gap-2">
                    <span className="truncate text-sm text-ink">{row.name}</span>
                    <button
                      onClick={() => {
                        void revokeCuaGrant(row.identity).then(() => state.reload());
                      }}
                      className="ml-auto text-[11px] text-dim underline transition-colors hover:text-ink"
                    >
                      {t("cua.revoke")}
                    </button>
                  </div>
                  <div className="mono truncate text-[11px] text-dim" title={row.identity}>
                    {row.identity}
                  </div>
                </Card>
              ))}
            </div>
          )}

          <div className="mono mt-3 truncate text-[11px] text-dim">
            {t("cua.path")}: {status.grants_path}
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
  const [query, setQuery] = useState("");
  const searchRef = useRef<HTMLInputElement>(null);

  // 清空之后把焦点送回搜索框：空状态那颗按钮点完会消失，焦点掉到 body 上，
  // 键盘用户就得从头 Tab 一遍。
  function clearSearch() {
    setQuery("");
    searchRef.current?.focus();
  }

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

      {/* 搜索紧贴列表：工具二十来个、名字又全是英文小写，靠肉眼找某一个很费劲。
          Esc 清空（与「会话」页一致）；清空后焦点留在框里，方便接着改词。 */}
      <div className="relative mb-3" role="search">
        <Search
          size={13}
          className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-dim"
        />
        <Input
          ref={searchRef}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape" && query) {
              e.preventDefault();
              setQuery("");
            }
          }}
          placeholder={t("tools.searchPlaceholder")}
          aria-label={t("tools.searchPlaceholder")}
          className="pl-8 pr-8"
        />
        {query && (
          <IconButton
            onClick={clearSearch}
            aria-label={t("tools.searchClear")}
            className="absolute right-1.5 top-1/2 -translate-y-1/2"
          >
            <X size={13} />
          </IconButton>
        )}
      </div>

      <div className="space-y-2">
        <AsyncBody state={state} empty={t("tools.empty")}>
          {(tools: ToolRow[]) => {
            const shown = filterTools(tools, query);
            if (shown.length === 0) {
              // 搜不到时给说法与下一步，而不是一片空白 —— 「没有结果」本身就是一条结论。
              return (
                <div className="rounded-xl border border-edge border-dashed px-4 py-6 text-center">
                  <div className="text-sm text-ink">
                    {t("tools.searchEmpty", { q: query.trim() })}
                  </div>
                  <div className="mt-1 text-xs text-dim">{t("tools.searchEmptyHint")}</div>
                  <Button size="sm" variant="secondary" className="mt-3" onClick={clearSearch}>
                    {t("tools.searchClear")}
                  </Button>
                </div>
              );
            }
            return (
              <>
                {query.trim() && (
                  <div className="pb-1 text-xs text-dim">
                    {t("tools.searchCount", { n: shown.length, m: tools.length })}
                  </div>
                )}
                {shown.map((tool) => (
                  <ToolItem
                    key={tool.name}
                    t={tool}
                    // 开关状态以**设置**为准，而不是 `list_tools` 返回的那一份：
                    // 模型可以在对话里用 `carter_settings` 关掉某个工具，那时后端只广播
                    // `settings_changed`（列表不会重拉），照 `t.enabled` 画就会一直显示旧状态。
                    enabled={!off.includes(tool.name)}
                    onToggle={(v) => void toggle(tool.name, v)}
                  />
                ))}
              </>
            );
          }}
        </AsyncBody>
      </div>

      <CuaSection />
    </>
  );
}
