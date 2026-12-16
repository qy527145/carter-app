// 语音与文档：麦克风、朗读、文档识别。
//
// ## 为什么是一页
//
// 这三件事看着不相干，实际上共用**一把 DeepSeek key 与一个地址**
// （`/v1/tools/{asr,tts,ocr}`）。分成三页就要让人填三遍——而它们本来就是同一个
// 服务的三个端点。所以：上面一块接口，下面三项能力，填一次、各自开关。
//
// ## 新用户先做什么
//
// 页首看清「还差什么」：没 key 时是一条带按钮的提示条，按钮直接把光标送进
// 密钥框；配好之后提示条消失，三项能力各自显示「已就绪 / 没开」。
//
// ## 为什么有一个「其它 OpenAI 兼容」
//
// 语音转文字本来就是两条线：官方的 `/v1/tools/asr`，和任何 OpenAI 兼容的
// `…/audio/transcriptions`（本地 whisper.cpp、自建网关都算）。不是所有网络都
// 能直连 api.deepseek.com，也不是所有人都想为听写多开一把 key。选定哪条线是
// **持久的选择**，所以做成两张可点的卡，而不是一个藏在高级选项里的下拉。
//
// ## 测试测的是输入框里那份
//
// 与工单判定页同一个道理：用户卡在地址 / 密钥上时，先让他看见请求打到哪、
// 服务回了什么。测试不会保存任何东西。

import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { AudioLines, Check, FileText, KeyRound, Loader2, Mic, Play } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { ProxyPicker } from "../../components/ProxyPicker";
import { Button } from "../../components/ui/Button";
import { Field, Input, Segmented, Switch } from "../../components/ui/Input";
import { Badge, Banner, Card, Section } from "../../components/ui/Panel";
import {
  type OcrResult,
  ocrDocument,
  type ProxyMode,
  type SttTestOutcome,
  setAppSettings,
  systemProxy,
  type TtsTestOutcome,
  testStt,
  testTts,
} from "../../lib/api";
import { tNow, useT } from "../../lib/i18n";
import { effectiveProxyLabel } from "../../lib/proxyUi";
import { toastError, toastOk } from "../../lib/toast";
import { sttEndpoint, toolsEndpoint } from "../../lib/voice";
import { useStore } from "../../store";
import { PageIntro, PageTitle } from "./AsyncBody";

type Dialect = "deepseek" | "openai";

const DOC_EXTENSIONS = [
  "pdf",
  "doc",
  "docx",
  "ppt",
  "pptx",
  "png",
  "jpg",
  "jpeg",
  "webp",
  "gif",
  "bmp",
  "tif",
  "tiff",
];

export function VoicePage() {
  const t = useT();
  const settings = useStore((s) => s.settings);
  const setSettings = useStore((s) => s.setSettings);

  // 工具接口三个输入框先填后存：测试要用还没保存的值。
  const [base, setBase] = useState(settings?.tool_api_base_url ?? "");
  const [key, setKey] = useState(settings?.tool_api_key ?? "");
  const [savingTools, setSavingTools] = useState(false);
  const [testing, setTesting] = useState(false);
  const [sttOut, setSttOut] = useState<SttTestOutcome | null>(null);
  const [ttsOut, setTtsOut] = useState<TtsTestOutcome | null>(null);
  const keyRef = useRef<HTMLInputElement>(null);

  // 语音转文字（OpenAI 兼容那一栏）
  const [sttBase, setSttBase] = useState(settings?.stt_base_url ?? "");
  const [sttModel, setSttModel] = useState(settings?.stt_model ?? "whisper-1");
  const [sttKey, setSttKey] = useState(settings?.stt_api_key ?? "");
  const [savingStt, setSavingStt] = useState(false);
  const [sttOnly, setSttOnly] = useState<SttTestOutcome | null>(null);
  const [testingStt, setTestingStt] = useState(false);

  // 代理：工具接口与 OpenAI 兼容那条线各自一份，默认跟随「设置 → 网络」。
  // 与地址、密钥一样先填后存，测试用还没保存的那份。
  const [toolProxyMode, setToolProxyMode] = useState<ProxyMode>(
    settings?.tool_proxy_mode ?? "inherit",
  );
  const [toolProxyUrl, setToolProxyUrl] = useState(settings?.tool_proxy_url ?? "");
  const [sttProxyMode, setSttProxyMode] = useState<ProxyMode>(
    settings?.stt_proxy_mode ?? "inherit",
  );
  const [sttProxyUrl, setSttProxyUrl] = useState(settings?.stt_proxy_url ?? "");
  const [detected, setDetected] = useState<string | null>(null);

  // 系统里检测到的代理：把「跟随系统代理」写成实际地址。
  useEffect(() => {
    let alive = true;
    systemProxy()
      .then((p) => alive && setDetected(p))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, []);

  // 文档识别：试识别一份文件
  const [ocrBusy, setOcrBusy] = useState(false);
  const [ocrOut, setOcrOut] = useState<{ name: string; result: OcrResult } | null>(null);

  if (!settings) return null;

  const ready = Boolean(base.trim() && key.trim());
  const dialect: Dialect = settings.stt_dialect === "deepseek" ? "deepseek" : "openai";
  const toolsDirty =
    base.trim() !== settings.tool_api_base_url ||
    key.trim() !== settings.tool_api_key ||
    toolProxyMode !== settings.tool_proxy_mode ||
    toolProxyUrl.trim() !== settings.tool_proxy_url;
  const sttDirty =
    sttBase.trim() !== settings.stt_base_url ||
    (sttModel.trim() || "whisper-1") !== settings.stt_model ||
    sttKey.trim() !== settings.stt_api_key ||
    sttProxyMode !== settings.stt_proxy_mode ||
    sttProxyUrl.trim() !== settings.stt_proxy_url;

  /** 「这个接口实际会走什么代理」—— 与本页两个代理框共用一份判断。 */
  const proxyLabel = (mode: ProxyMode, url: string) =>
    effectiveProxyLabel(
      {
        mode,
        url,
        inherited: { mode: settings.proxy_mode, url: settings.proxy_url },
        systemProxy: detected,
      },
      t,
    );

  const patch = async (next: Record<string, unknown>, ok: string) => {
    const merged = { ...settings, ...next };
    const before = settings;
    setSettings(merged);
    try {
      await setAppSettings(merged);
      toastOk(ok);
    } catch (e) {
      setSettings(before);
      toastError(e);
    }
  };

  const saveTools = async () => {
    setSavingTools(true);
    try {
      await patch(
        {
          tool_api_base_url: base.trim(),
          tool_api_key: key.trim(),
          tool_proxy_mode: toolProxyMode,
          tool_proxy_url: toolProxyUrl.trim(),
        },
        ready ? t("voice.toolsSaved") : t("voice.toolsCleared"),
      );
    } finally {
      setSavingTools(false);
    }
  };

  /** 一次把两条线都测了：同一个 key、同一份地址，分开测只是多点一次。 */
  const runToolsTest = async () => {
    setTesting(true);
    setSttOut(null);
    setTtsOut(null);
    try {
      const [s, v] = await Promise.all([
        testStt("", "", "", "deepseek", base, key, {
          mode: toolProxyMode,
          url: toolProxyUrl,
        }),
        testTts(base, key, settings.tts_voice, { mode: toolProxyMode, url: toolProxyUrl }),
      ]);
      setSttOut(s);
      setTtsOut(v);
    } catch (e) {
      toastError(e);
    } finally {
      setTesting(false);
    }
  };

  const runSttTest = async () => {
    setTestingStt(true);
    setSttOnly(null);
    try {
      setSttOnly(
        await testStt(sttBase, sttModel, sttKey, "openai", base, key, {
          mode: sttProxyMode,
          url: sttProxyUrl,
        }),
      );
    } catch (e) {
      toastError(e);
    } finally {
      setTestingStt(false);
    }
  };

  const pickDialect = (next: Dialect) => {
    if (next === dialect) return;
    void patch(
      { stt_dialect: next },
      next === "deepseek" ? t("voice.backendDeepseekOn") : t("voice.backendOtherOn"),
    );
  };

  const previewVoice = async () => {
    setTesting(true);
    try {
      const out = await testTts(base, key, settings.tts_voice, {
        mode: toolProxyMode,
        url: toolProxyUrl,
      });
      setTtsOut(out);
      if (out.data_url) void new Audio(out.data_url).play().catch(() => {});
      if (!out.ok) toastError(out.error ?? t("voice.fail"));
    } catch (e) {
      toastError(e);
    } finally {
      setTesting(false);
    }
  };

  const tryOcr = async () => {
    try {
      const picked = await openDialog({
        multiple: false,
        directory: false,
        filters: [{ name: tNow("voice.filterDocs", "文档"), extensions: DOC_EXTENSIONS }],
      });
      if (!picked || Array.isArray(picked)) return;
      setOcrBusy(true);
      const result = await ocrDocument(picked);
      setOcrOut({ name: picked.split(/[\\/]/).pop() || picked, result });
    } catch (e) {
      toastError(e);
    } finally {
      setOcrBusy(false);
    }
  };

  return (
    <>
      <PageTitle id="voice" fallback="语音与文档" className="mb-4" />
      <PageIntro>{t("voice.intro")}</PageIntro>

      {/* 没 key 时，本页只回答一个问题：下一步点什么。 */}
      {!ready && (
        <Banner
          kind="warn"
          action={
            <Button size="sm" onClick={() => keyRef.current?.focus()}>
              {t("voice.fillKey")}
            </Button>
          }
        >
          {t("voice.needKey")}
        </Banner>
      )}

      {/* ---------------------------------------------------------------- */}
      {/* 1. 接口：一把 key 管三件事                                          */}
      {/* ---------------------------------------------------------------- */}
      <Section
        title={t("voice.toolsSection")}
        action={
          ready ? (
            <Badge tone="blue">{t("voice.ready")}</Badge>
          ) : (
            <Badge tone="orange">{t("voice.notConfigured")}</Badge>
          )
        }
      >
        <Card>
          <Field label={t("voice.toolsBase")} hint={t("voice.toolsBaseHint")}>
            <Input
              mono
              value={base}
              onChange={(e) => {
                setBase(e.target.value);
                setSttOut(null);
                setTtsOut(null);
              }}
              placeholder="https://api.deepseek.com"
            />
          </Field>
          <div className="mono -mt-1 mb-3 truncate text-[11px] text-dim" title={base}>
            {base ? `POST ${toolsEndpoint(base, "tts")}` : t("voice.toolsBaseEmpty")}
          </div>

          <Field label={t("voice.toolsKey")} hint={t("voice.toolsKeyHint")}>
            <Input
              ref={keyRef}
              mono
              type="password"
              value={key}
              onChange={(e) => {
                setKey(e.target.value);
                setSttOut(null);
                setTtsOut(null);
              }}
              placeholder="sk-…"
            />
          </Field>

          <Field label={t("voice.proxy")} hint={t("voice.proxyHint")}>
            <ProxyPicker
              mode={toolProxyMode}
              url={toolProxyUrl}
              onChange={({ mode, url }) => {
                setToolProxyMode(mode);
                setToolProxyUrl(url);
              }}
            />
            <div className="mt-1.5 flex items-center gap-1 text-[11px] text-dim">
              <span className="text-dim/80">{t("proxy.effective")}</span>
              <span className="truncate text-ink/80">
                {proxyLabel(toolProxyMode, toolProxyUrl)}
              </span>
            </div>
          </Field>

          <div className="flex flex-wrap items-center gap-2">
            <Button
              variant="primary"
              size="sm"
              disabled={savingTools || !toolsDirty}
              onClick={() => void saveTools()}
            >
              {savingTools ? t("common.saving") : toolsDirty ? t("common.save") : t("voice.saved")}
            </Button>
            <Button
              size="sm"
              disabled={testing || !base.trim() || !key.trim()}
              onClick={() => void runToolsTest()}
            >
              {testing ? (
                <>
                  <Loader2 className="mr-1 size-3.5 animate-spin" />
                  {t("voice.testing")}
                </>
              ) : (
                t("voice.testKey")
              )}
            </Button>
            <span className="text-[11px] text-dim">{t("voice.testKeyHint")}</span>
          </div>

          {(sttOut || ttsOut) && (
            <div className="mt-3 grid gap-1.5">
              {sttOut && (
                <TestLine
                  ok={sttOut.ok}
                  name={t("voice.capStt")}
                  detail={detailOfStt(sttOut)}
                  error={sttOut.error}
                />
              )}
              {ttsOut && (
                <TestLine
                  ok={ttsOut.ok}
                  name={t("voice.capTts")}
                  detail={detailOfTts(ttsOut)}
                  error={ttsOut.error}
                />
              )}
            </div>
          )}

          <p className="mt-3 text-[11px] leading-relaxed text-dim/80">{t("voice.privacy")}</p>
        </Card>
      </Section>

      {/* ---------------------------------------------------------------- */}
      {/* 2. 语音转文字                                                       */}
      {/* ---------------------------------------------------------------- */}
      <Section
        title={t("voice.sttSection")}
        action={
          <Badge
            tone={
              dialect === "deepseek"
                ? ready
                  ? "blue"
                  : "orange"
                : sttBase.trim()
                  ? "blue"
                  : "orange"
            }
          >
            {dialect === "deepseek" ? t("voice.backendDeepseek") : t("voice.backendOther")}
          </Badge>
        }
      >
        <div
          className="grid gap-2 sm:grid-cols-2"
          role="radiogroup"
          aria-label={t("voice.sttSection")}
        >
          <BackendCard
            id="deepseek"
            active={dialect === "deepseek"}
            icon={<AudioLines size={15} />}
            title={t("voice.backendDeepseek")}
            blurb={t("voice.backendDeepseekBlurb")}
            status={toolsEndpoint(base, "asr") || t("voice.toolsBaseEmpty")}
            badge={
              !ready ? (
                <Badge tone="orange">{t("voice.needKeyBadge")}</Badge>
              ) : (
                <Badge tone="blue">{t("voice.inUse")}</Badge>
              )
            }
            onPick={() => pickDialect("deepseek")}
          />
          <BackendCard
            id="openai"
            active={dialect === "openai"}
            icon={<Mic size={15} />}
            title={t("voice.backendOther")}
            blurb={t("voice.backendOtherBlurb")}
            status={sttEndpoint(sttBase) || t("voice.backendOtherEmpty")}
            badge={dialect === "openai" ? <Badge tone="blue">{t("voice.inUse")}</Badge> : undefined}
            onPick={() => pickDialect("openai")}
          />
        </div>

        {dialect === "deepseek" ? (
          <Card className="mt-2">
            <p className="text-[12px] leading-relaxed text-dim">{t("voice.deepseekBody")}</p>
            <div className="mono mt-2 flex items-center gap-2 text-[11px] text-dim">
              <KeyRound size={12} className="shrink-0" />
              <span className="truncate">
                {toolsEndpoint(base, "asr") || t("voice.toolsBaseEmpty")}
              </span>
            </div>
            {/* 这条线用的是工具接口那一份代理：把实际会走的说出来，省得在这里
                找不到代理设置又去翻别的页。 */}
            <div className="mt-1.5 text-[11px] text-dim">
              {t("proxy.effective")} {proxyLabel(toolProxyMode, toolProxyUrl)}
            </div>
            {!ready && (
              <Banner
                kind="warn"
                action={
                  <Button size="sm" onClick={() => keyRef.current?.focus()}>
                    {t("voice.fillKey")}
                  </Button>
                }
              >
                {t("voice.deepseekNeedsKey")}
              </Banner>
            )}
          </Card>
        ) : (
          <Card className="mt-2">
            <Field label={t("voice.baseUrl")} hint={t("voice.otherBaseHint")}>
              <Input
                mono
                value={sttBase}
                onChange={(e) => {
                  setSttBase(e.target.value);
                  setSttOnly(null);
                }}
                placeholder="https://api.openai.com/v1"
              />
            </Field>
            <div
              className="mono -mt-1 mb-3 truncate text-[11px] text-dim"
              title={sttEndpoint(sttBase)}
            >
              {sttEndpoint(sttBase) ? `POST ${sttEndpoint(sttBase)}` : t("voice.otherBaseEmpty")}
            </div>
            <Field label={t("voice.model")} hint={t("voice.modelHint")}>
              <Input
                mono
                value={sttModel}
                onChange={(e) => {
                  setSttModel(e.target.value);
                  setSttOnly(null);
                }}
                placeholder="whisper-1"
              />
            </Field>
            <Field label={t("voice.key")} hint={t("voice.keyHint")}>
              <Input
                mono
                type="password"
                value={sttKey}
                onChange={(e) => {
                  setSttKey(e.target.value);
                  setSttOnly(null);
                }}
                placeholder="sk-…"
              />
            </Field>
            <Field label={t("voice.proxy")} hint={t("voice.proxyHint")}>
              <ProxyPicker
                mode={sttProxyMode}
                url={sttProxyUrl}
                onChange={({ mode, url }) => {
                  setSttProxyMode(mode);
                  setSttProxyUrl(url);
                }}
              />
              <div className="mt-1.5 flex items-center gap-1 text-[11px] text-dim">
                <span className="text-dim/80">{t("proxy.effective")}</span>
                <span className="truncate text-ink/80">
                  {proxyLabel(sttProxyMode, sttProxyUrl)}
                </span>
              </div>
            </Field>

            <div className="flex flex-wrap items-center gap-2">
              <Button
                variant="primary"
                size="sm"
                disabled={savingStt || !sttDirty}
                onClick={async () => {
                  setSavingStt(true);
                  try {
                    await patch(
                      {
                        stt_base_url: sttBase.trim(),
                        stt_model: sttModel.trim() || "whisper-1",
                        stt_api_key: sttKey.trim(),
                        stt_proxy_mode: sttProxyMode,
                        stt_proxy_url: sttProxyUrl.trim(),
                      },
                      sttBase.trim() ? t("voice.savedOn") : t("voice.savedOff"),
                    );
                  } finally {
                    setSavingStt(false);
                  }
                }}
              >
                {savingStt ? t("common.saving") : sttDirty ? t("common.save") : t("voice.saved")}
              </Button>
              <Button
                size="sm"
                disabled={testingStt || !sttBase.trim()}
                onClick={() => void runSttTest()}
              >
                {testingStt ? (
                  <>
                    <Loader2 className="mr-1 size-3.5 animate-spin" />
                    {t("voice.testing")}
                  </>
                ) : (
                  t("voice.test")
                )}
              </Button>
            </div>
            {sttOnly && (
              <div className="mt-3">
                <TestLine
                  ok={sttOnly.ok}
                  name={sttOnly.model || sttOnly.dialect}
                  detail={detailOfStt(sttOnly)}
                  error={sttOnly.error}
                />
              </div>
            )}
          </Card>
        )}
      </Section>

      {/* ---------------------------------------------------------------- */}
      {/* 3. 朗读                                                             */}
      {/* ---------------------------------------------------------------- */}
      <Section
        title={t("voice.ttsSection")}
        action={
          settings.tts_enabled && ready ? (
            <Badge tone="blue">{t("voice.on")}</Badge>
          ) : (
            <Badge>{t("voice.off")}</Badge>
          )
        }
      >
        <Card>
          <div className="flex items-start justify-between gap-4">
            <div className="min-w-0">
              <div className="text-sm text-ink">{t("voice.ttsShow")}</div>
              <p className="mt-1 text-[11px] leading-relaxed text-dim">{t("voice.ttsShowHint")}</p>
            </div>
            <Switch
              checked={settings.tts_enabled}
              label={t("voice.ttsShow")}
              onChange={(next) => {
                void patch({ tts_enabled: next }, next ? t("voice.ttsOn") : t("voice.ttsOff"));
              }}
            />
          </div>

          <div className="mt-4 flex flex-wrap items-center gap-3">
            <span className="text-xs text-dim">{t("voice.voice")}</span>
            <Segmented
              value={settings.tts_voice}
              options={[
                { id: "stella", label: t("voice.voiceStella") },
                { id: "tide", label: t("voice.voiceTide") },
              ]}
              onChange={(v) => {
                void patch({ tts_voice: v }, t("voice.voiceSaved"));
              }}
            />
            <Button size="sm" disabled={testing || !ready} onClick={() => void previewVoice()}>
              <Play className="mr-1 size-3" />
              {t("voice.preview")}
            </Button>
          </div>

          <p className="mt-3 text-[11px] leading-relaxed text-dim/80">{t("voice.ttsCost")}</p>
        </Card>
      </Section>

      {/* ---------------------------------------------------------------- */}
      {/* 4. 文档识别                                                         */}
      {/* ---------------------------------------------------------------- */}
      <Section
        title={t("voice.ocrSection")}
        action={
          settings.ocr_enabled && ready ? (
            <Badge tone="blue">{t("voice.on")}</Badge>
          ) : (
            <Badge>{t("voice.off")}</Badge>
          )
        }
      >
        <Card>
          <div className="flex items-start justify-between gap-4">
            <div className="min-w-0">
              <div className="text-sm text-ink">{t("voice.ocrShow")}</div>
              <p className="mt-1 text-[11px] leading-relaxed text-dim">{t("voice.ocrShowHint")}</p>
            </div>
            <Switch
              checked={settings.ocr_enabled}
              label={t("voice.ocrShow")}
              onChange={(next) => {
                void patch({ ocr_enabled: next }, next ? t("voice.ocrOn") : t("voice.ocrOff"));
              }}
            />
          </div>

          <div className="mt-4 flex flex-wrap items-center gap-2">
            <Button size="sm" disabled={ocrBusy || !ready} onClick={() => void tryOcr()}>
              {ocrBusy ? (
                <>
                  <Loader2 className="mr-1 size-3.5 animate-spin" />
                  {t("voice.ocrBusy")}
                </>
              ) : (
                <>
                  <FileText className="mr-1 size-3.5" />
                  {t("voice.ocrTry")}
                </>
              )}
            </Button>
            <span className="text-[11px] text-dim">{t("voice.ocrLimit")}</span>
          </div>

          {ocrOut && (
            <div className="mt-3 rounded-lg bg-ok/10 px-3 py-2 text-[11px] text-ink">
              <div className="flex items-center gap-1.5 font-medium text-ok">
                <Check size={12} />
                {ocrOut.name}
                <span className="font-normal text-dim">
                  {t("voice.ocrPages", { n: ocrOut.result.page_count })}
                  {ocrOut.result.truncated > 0
                    ? ` · ${t("voice.ocrTruncated", { n: ocrOut.result.truncated })}`
                    : ""}
                </span>
              </div>
              <div className="mt-1 line-clamp-3 whitespace-pre-wrap text-dim">
                {ocrOut.result.text.slice(0, 400) || t("voice.ocrEmpty")}
              </div>
            </div>
          )}

          <p className="mt-3 text-[11px] leading-relaxed text-dim/80">{t("voice.ocrPrivacy")}</p>
        </Card>
      </Section>
    </>
  );
}

/** 一张可点的后端卡。与工单判定页的引擎卡同一种形状：整块可点、带「使用中」。 */
function BackendCard({
  active,
  icon,
  title,
  blurb,
  status,
  badge,
  onPick,
}: {
  id?: string;
  active: boolean;
  icon: React.ReactNode;
  title: string;
  blurb: string;
  status: string;
  badge?: React.ReactNode;
  onPick: () => void;
}) {
  return (
    <button
      type="button"
      role="radio"
      aria-checked={active}
      onClick={onPick}
      className={`carter-press rounded-xl border px-4 py-3 text-left outline-none transition-colors focus-visible:ring-2 focus-visible:ring-edge-strong ${
        active
          ? "border-tone-blue/50 bg-tone-blue-soft/30"
          : "border-edge bg-card hover:bg-ink/[0.03]"
      }`}
    >
      <div className="flex items-start gap-3">
        <span
          className={`mt-0.5 rounded-lg p-1.5 ${
            active ? "bg-tone-blue-soft text-tone-blue" : "bg-ink/5 text-dim"
          }`}
        >
          {icon}
        </span>
        <span className="min-w-0 flex-1">
          <span className="flex flex-wrap items-center gap-1.5">
            <span className="text-sm font-medium text-ink">{title}</span>
            {badge}
          </span>
          <span className="mt-1 block text-[11px] leading-relaxed text-dim">{blurb}</span>
          <span className="mono mt-1 block truncate text-[11px] text-dim/80">{status}</span>
        </span>
      </div>
    </button>
  );
}

/** 一行测试结果：名字 + 细节，失败时换红底并把原因写出来。 */
function TestLine({
  ok,
  name,
  detail,
  error,
}: {
  ok: boolean;
  name: string;
  detail: string;
  error: string | null;
}) {
  return (
    <div
      className={`rounded-lg px-3 py-2 text-[11px] ${
        ok ? "bg-ok/10 text-ok" : "bg-danger/10 text-danger"
      }`}
    >
      <div className="flex items-baseline gap-2">
        <span className="font-medium">{name}</span>
        <span className={ok ? "text-ok/80" : "text-danger/80"}>{detail}</span>
      </div>
      {!ok && error && <div className="mt-0.5 whitespace-pre-wrap">{error}</div>}
    </div>
  );
}

function detailOfStt(out: SttTestOutcome): string {
  if (!out.ok) return `${out.latency_ms} ms`;
  // 认出来了就把文字一并显示：用户一眼能判断「真的听懂了」还是「随便回了点东西」。
  const heard = out.text.trim();
  return heard ? `${out.latency_ms} ms · 「${heard.slice(0, 24)}」` : `${out.latency_ms} ms`;
}

function detailOfTts(out: TtsTestOutcome): string {
  if (!out.ok) return `${out.latency_ms} ms`;
  return `${out.latency_ms} ms · ${out.secs.toFixed(1)}s · ${out.chars} ${tNow("voice.chars", "字符")}`;
}
