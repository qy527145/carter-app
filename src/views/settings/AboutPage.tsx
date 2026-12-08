// 关于：版本、路径、以及几个「为什么」。
//
// 设置项里有几件事只能在文件里做（比如 hooks、env、system.md）。与其假装它们
// 不存在，不如把路径列在这里 —— 用户至少知道该去翻哪个文件。

import { openUrl } from "@tauri-apps/plugin-opener";
import { ExternalLink, FolderOpen } from "lucide-react";
import { useState } from "react";
import { ReleaseNotes } from "../../components/ReleaseNotes";
import { Button } from "../../components/ui/Button";
import { Card, Section } from "../../components/ui/Panel";
import { checkUpdate, type ReleaseInfo, type UpdateCheck } from "../../lib/api";
import { useT } from "../../lib/i18n";
import { cancelUpdate, percent, startUpdate, updating, useUpdateState } from "../../lib/updater";
import { useStore } from "../../store";
import { PageTitle } from "./AsyncBody";

function PathRow({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-baseline gap-3 py-1.5">
      <span className="w-24 shrink-0 text-xs text-dim">{label}</span>
      <span className="mono min-w-0 flex-1 break-all text-[11px] text-ink">{value}</span>
    </div>
  );
}

function mb(bytes: number): string {
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

/**
 * 更新卡片：这里只负责「检查」与「一键更新」，和首页那条提示是同一套流程
 * （状态在 `lib/updater.ts`，两处共用一份进度）。
 *
 * 不再分「下载 / 安装」两个按钮：用户要的是「装上新版」，中间那两个按钮只是把
 * 我们内部的实现步骤摊给了他。文件名与大小仍然列出来 —— Release 里没有签名
 * 清单，那是他能核对的全部。
 */
function UpdateCard() {
  const t = useT();
  const appInfo = useStore((s) => s.appInfo);
  // 启动后自动检查查到的新版（如果有）直接作为初始结果，免得进这一页再查一次。
  const autoFound = useStore((s) => s.updateAvailable);
  const [result, setResult] = useState<UpdateCheck | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const update = useUpdateState();

  const current = appInfo?.version ?? "";
  const release: ReleaseInfo | null = result?.release ?? autoFound;
  const running = updating(update);
  const pct = percent(update);

  const run = async (f: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await f();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Section title={t("about.version")}>
      <Card>
        <div className="flex flex-wrap items-center gap-2">
          <span className="mono text-xs text-ink">{current ? `v${current}` : "…"}</span>
          <Button
            size="sm"
            disabled={busy || running}
            onClick={() =>
              run(async () => {
                const r = await checkUpdate();
                setResult(r);
                // 手动查过就以这次为准：启动时那个标记可能已经过期。
                useStore.getState().setUpdateAvailable(r.release);
              })
            }
          >
            {busy ? t("about.checking") : t("about.check")}
          </Button>
          {result && !result.has_update && (
            <span className="text-[11px] text-dim">{t("about.upToDate")}</span>
          )}
          {release && (
            <span className="text-[11px] text-tone-orange">
              {release.asset_name
                ? t("about.availableAsset", {
                    v: release.version,
                    asset: release.asset_name,
                    size: mb(release.asset_size),
                  })
                : t("about.available", { v: release.version })}
            </span>
          )}
        </div>

        {error && <div className="mt-2 text-[11px] text-tone-red">{error}</div>}

        {release?.asset_name && (
          <div className="mt-3 flex flex-wrap items-center gap-2 border-t border-edge pt-3">
            {running ? (
              <>
                <div className="h-1 min-w-40 flex-1 overflow-hidden rounded-full bg-bubble">
                  <div
                    className={`h-full bg-accent ${pct === null ? "carter-indeterminate w-1/3" : "transition-[width] duration-200"}`}
                    style={pct === null ? undefined : { width: `${pct}%` }}
                  />
                </div>
                <span className="text-[11px] tabular-nums text-dim">
                  {update.kind === "downloading"
                    ? update.total
                      ? `${mb(update.done)} / ${mb(update.total)}`
                      : t("about.downloaded", { size: mb(update.done) })
                    : update.kind === "installing"
                      ? t("about.installing")
                      : t("about.restarting")}
                </span>
                {update.kind === "downloading" && (
                  <Button size="sm" variant="ghost" onClick={() => void cancelUpdate()}>
                    {t("common.cancel")}
                  </Button>
                )}
              </>
            ) : (
              <Button size="sm" onClick={() => void startUpdate()}>
                {t("about.updateTo", { v: release.version })}
              </Button>
            )}
            <Button
              size="sm"
              variant="ghost"
              onClick={() => void openUrl(release.html_url).catch(() => {})}
            >
              {t("about.releasePage")}
            </Button>
          </div>
        )}

        {/* 更新内容直接摆出来：进到这一页的人就是来看「新版有什么」的。 */}
        {release?.asset_name && release.notes.trim() && (
          <div className="mt-3 rounded-md bg-ink/5 px-3 py-2.5">
            <div className="mb-1.5 text-[11px] text-dim">
              {t("about.notes", { v: release.version })}
            </div>
            <ReleaseNotes notes={release.notes} />
          </div>
        )}

        <div className="mt-2 text-[11px] leading-relaxed text-dim">{t("about.updateHint")}</div>
      </Card>
    </Section>
  );
}

export function AboutPage() {
  const t = useT();
  const appInfo = useStore((s) => s.appInfo);

  // 路径由后端给：拼 `~/.carter` 要看平台，前端硬编码任一种分隔符都会在
  // 另一套系统上混排出 `/Users/x\.carter`。
  const carterHome = appInfo?.carter_home ?? "…";
  const appHome = appInfo?.app_home ?? "…";

  return (
    <>
      <PageTitle id="about" fallback="关于" className="mb-1" />
      <div className="mb-5 text-xs text-dim">
        {appInfo ? `${appInfo.name} v${appInfo.version}` : "…"}
      </div>

      <UpdateCard />

      <Section title={t("about.paths")}>
        <Card>
          <PathRow label={t("about.configFile")} value={appInfo?.config_path ?? "…"} />
          <PathRow label={t("about.shared")} value={carterHome} />
          <PathRow label={t("about.private")} value={appHome} />
          <PathRow label={t("about.defaultCwd")} value={appInfo?.default_cwd ?? "…"} />
          <div className="mt-2 border-t border-edge pt-2 text-[11px] leading-relaxed text-dim">
            {t("about.pathsHint")}
          </div>
        </Card>
      </Section>

      <Section title={t("about.status")}>
        <Card>
          <div className="space-y-1.5 text-xs">
            <div className="flex items-center gap-2">
              <span className="text-dim">{t("about.configFile")}</span>
              <span className={appInfo?.config_exists ? "text-ink" : "text-tone-orange"}>
                {appInfo?.config_exists ? t("about.exists") : t("about.configMissing")}
              </span>
            </div>
            <div className="flex items-center gap-2">
              <span className="text-dim">{t("about.cache")}</span>
              <span className={appInfo?.models_cache_exists ? "text-ink" : "text-tone-orange"}>
                {appInfo?.models_cache_exists ? t("about.exists") : t("about.cacheMissing")}
              </span>
            </div>
            <div className="flex items-baseline gap-2">
              <span className="text-dim">{t("about.sources")}</span>
              {/* `source === "builtin"`：上次刷新没联网成功，用的是包里带的快照。 */}
              <span className="min-w-0 flex-1 break-all text-[11px] text-ink">
                {!appInfo?.models_meta
                  ? t("about.builtinSnapshot", { date: appInfo?.models_snapshot_date ?? "…" })
                  : appInfo.models_meta.source === "builtin"
                    ? t("about.builtinRetry", {
                        date: appInfo.models_snapshot_date,
                        time: new Date(appInfo.models_meta.fetched_at).toLocaleString(),
                      })
                    : t("about.snapshotInfo", {
                        source: appInfo.models_meta.source,
                        time: new Date(appInfo.models_meta.fetched_at).toLocaleString(),
                        n: appInfo.models_meta.count,
                      })}
              </span>
            </div>
            <div className="flex items-center gap-2">
              <span className="text-dim">{t("about.defaultModel")}</span>
              <span className="mono text-ink">{appInfo?.default_model || t("about.unset")}</span>
            </div>
          </div>
        </Card>
      </Section>

      <Section title={t("about.todo")}>
        <Card>
          <ul className="space-y-1.5 text-[11px] leading-relaxed text-dim">
            <li>{t("about.todoHooks")}</li>
            <li>{t("about.todoSandbox")}</li>
            <li>{t("about.todoKey")}</li>
            <li>{t("about.todoMcp")}</li>
          </ul>
        </Card>
      </Section>

      <Section>
        <button
          onClick={() =>
            openUrl("https://github.com/qy527145/carter").catch(() => {
              /* 打不开浏览器不是错误 */
            })
          }
          className="inline-flex items-center gap-1.5 rounded-md bg-ink/5 px-3 py-1.5 text-sm text-dim transition-colors hover:bg-ink/10 hover:text-ink"
        >
          <ExternalLink size={13} />
          {t("about.repo")}
        </button>
        <span className="ml-2 inline-flex items-center gap-1.5 text-[11px] text-dim">
          <FolderOpen size={11} />
          {t("about.tagline")}
        </span>
      </Section>
    </>
  );
}
