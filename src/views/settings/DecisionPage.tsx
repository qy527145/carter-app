// 工单判定：观察源出现新事件后，由谁决定「接单 / 送进已有工单 / 忽略」。
//
// 以前这一项藏在助理页的「接单规则」弹窗里，只能选一个大语言模型；判定换成专用模型
// 之后，配置的份量配不上那个位置了 —— 地址、密钥、模型名、连接测试，都需要一个
// 能写清楚的地方。所以单独一页：
//
//   1. **先选引擎**。两张卡是可点的单选，选完立刻生效（不必再点保存）。
//   2. **再配引擎**。两个引擎的配置都摆出来，没在用的那份也能先填好 —— 切换时
//      不用现场找密钥。正在用的那份带「使用中」。
//   3. **最后是横向指路**。语音、大语言模型、Jev 是三类不同的模型角色，各自在
//      不同的页面配；这里不复制配置，只写清「现在是谁」和「去哪改」。
//
// 「测试」测的是输入框里**还没保存**的那份配置（与语音页同一个道理）：用户卡在
// 地址 / 密钥上时，先让他看见请求打到哪、服务回了什么。

import { Gavel, Loader2, Mic, Sparkles } from "lucide-react";
import { type KeyboardEvent, type ReactNode, useEffect, useState } from "react";
import { ProxyPicker } from "../../components/ProxyPicker";
import { Button } from "../../components/ui/Button";
import { Field, Input } from "../../components/ui/Input";
import { Badge, Banner, Card, Section } from "../../components/ui/Panel";
import { Select } from "../../components/ui/Select";
import {
  type AssistantSettings,
  type DecisionTestOutcome,
  getAssistant,
  type JudgeEngine,
  type ProxyMode,
  SCENE_FAST,
  SCENE_MAIN,
  saveAssistantSettings,
  setAppSettings,
  systemProxy,
  testDecisionModel,
} from "../../lib/api";
import {
  DECISION_MODEL_DEFAULT,
  decisionEndpoint,
  ENGINE_LABEL,
  engineState,
  jevConfigured,
  llmChoiceLabel,
} from "../../lib/decisionEngine";
import { useT } from "../../lib/i18n";
import { displayName, useModelCatalog } from "../../lib/modelLabel";
import { effectiveProxyLabel } from "../../lib/proxyUi";
import { toastError, toastOk } from "../../lib/toast";
import { useAsync } from "../../lib/useAsync";
import { useStore } from "../../store";
import { AsyncBody, PageIntro, PageTitle } from "./AsyncBody";
import { useSettingsNav } from "./nav";

const ENGINES: JudgeEngine[] = ["llm", "jev"];

/** 判定结果在测试按钮下面的说法。与服务端枚举一一对应。 */
const DECISION_LABEL: Record<string, string> = {
  accept: "dec.accept",
  attach: "dec.attach",
  ignore: "dec.ignore",
};

export function DecisionPage() {
  const t = useT();
  const view = useAsync(getAssistant);

  return (
    <>
      <PageTitle id="decision" fallback="工单判定" />
      <PageIntro>{t("dec.intro")}</PageIntro>

      <AsyncBody state={view} empty={t("dec.empty")}>
        {(data) => <Body initial={data.settings} />}
      </AsyncBody>
    </>
  );
}

function Body({ initial }: { initial: AssistantSettings }) {
  const t = useT();
  const app = useStore((s) => s.settings);
  const setApp = useStore((s) => s.setSettings);
  const appInfo = useStore((s) => s.appInfo);
  const models = useModelCatalog();
  const nav = useSettingsNav();

  const [draft, setDraft] = useState<AssistantSettings>(initial);
  const [busy, setBusy] = useState(false);

  // Jev 的三个输入框是「先填、再存」：测试按钮要用还没保存的值，所以不直接绑
  // 应用设置里的那份。
  const [base, setBase] = useState(app?.decision_base_url ?? "");
  const [model, setModel] = useState(app?.decision_model ?? DECISION_MODEL_DEFAULT);
  const [key, setKey] = useState(app?.decision_api_key ?? "");
  const [savingJev, setSavingJev] = useState(false);
  const [testing, setTesting] = useState(false);
  const [result, setResult] = useState<DecisionTestOutcome | null>(null);
  // 判定接口自己的代理；默认跟随「设置 → 网络」。
  const [proxyMode, setProxyMode] = useState<ProxyMode>(app?.decision_proxy_mode ?? "inherit");
  const [proxyUrl, setProxyUrl] = useState(app?.decision_proxy_url ?? "");
  const [detected, setDetected] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    systemProxy()
      .then((p) => alive && setDetected(p))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, []);

  if (!app) return null;

  const endpoint = decisionEndpoint(base);
  const dirty =
    base.trim() !== app.decision_base_url ||
    (model.trim() || DECISION_MODEL_DEFAULT) !== app.decision_model ||
    key.trim() !== app.decision_api_key ||
    proxyMode !== app.decision_proxy_mode ||
    proxyUrl.trim() !== app.decision_proxy_url;

  /** 引擎切换：立刻落盘。失败就退回原来那张卡，不留一个「看起来切了」的界面。 */
  const switchEngine = async (next: JudgeEngine) => {
    if (next === draft.judge_engine || busy) return;
    const before = draft;
    setDraft({ ...draft, judge_engine: next });
    setBusy(true);
    try {
      await saveAssistantSettings({ ...draft, judge_engine: next });
      toastOk(t("dec.engineSwitched", { name: ENGINE_LABEL[next] }));
    } catch (e) {
      setDraft(before);
      toastError(e);
    } finally {
      setBusy(false);
    }
  };

  /** 大语言模型的选择与「场景模型」是同一项，改完立刻生效。 */
  const changeModel = async (value: string) => {
    const next = { ...draft, eval_model: value || null };
    const before = draft;
    setDraft(next);
    try {
      await saveAssistantSettings(next);
    } catch (e) {
      setDraft(before);
      toastError(e);
    }
  };

  const saveJev = async () => {
    const next = {
      ...app,
      decision_base_url: base.trim(),
      decision_model: model.trim() || DECISION_MODEL_DEFAULT,
      decision_api_key: key.trim(),
      decision_proxy_mode: proxyMode,
      decision_proxy_url: proxyUrl.trim(),
    };
    const before = app;
    setApp(next);
    setSavingJev(true);
    try {
      await setAppSettings(next);
      toastOk(next.decision_base_url ? t("dec.jevSaved") : t("dec.jevCleared"));
    } catch (e) {
      setApp(before);
      toastError(e);
    } finally {
      setSavingJev(false);
    }
  };

  const runTest = async () => {
    setTesting(true);
    setResult(null);
    try {
      // 传输入框里的值，不是已保存的值 —— 测试的意义就是「先试再存」。
      setResult(await testDecisionModel(base, model, key, { mode: proxyMode, url: proxyUrl }));
    } catch (e) {
      toastError(e);
    } finally {
      setTesting(false);
    }
  };

  const onEngineKey = (e: KeyboardEvent<HTMLButtonElement>, id: JudgeEngine) => {
    const d =
      e.key === "ArrowRight" || e.key === "ArrowDown"
        ? 1
        : e.key === "ArrowLeft" || e.key === "ArrowUp"
          ? -1
          : 0;
    if (!d) return;
    e.preventDefault();
    const i = ENGINES.indexOf(id);
    const next = ENGINES[(i + d + ENGINES.length) % ENGINES.length];
    e.currentTarget.parentElement?.querySelector<HTMLElement>(`[data-engine="${next}"]`)?.focus();
    void switchEngine(next);
  };

  const llmOptions = [
    { value: "", label: t("dec.llmDefault") },
    { value: SCENE_MAIN, label: t("dec.llmMain") },
    { value: SCENE_FAST, label: t("dec.llmFast") },
    ...models.map((m) => ({
      value: m.reference,
      label: m.label ?? m.reference,
      hint: m.reference,
    })),
  ];

  const jevState = engineState("jev", draft, app, models);
  const mainModel = appInfo?.default_model
    ? displayName(appInfo.default_model, models)
    : t("dec.unconfigured");

  return (
    <>
      <Section title={t("dec.engineSection")}>
        <div className="grid gap-2 sm:grid-cols-2" role="radiogroup" aria-label={t("dec.engine")}>
          {ENGINES.map((id) => {
            const active = draft.judge_engine === id;
            const state = engineState(id, draft, app, models);
            const Icon = id === "llm" ? Sparkles : Gavel;
            return (
              <button
                key={id}
                type="button"
                role="radio"
                aria-checked={active}
                data-engine={id}
                tabIndex={active ? 0 : -1}
                disabled={busy}
                onClick={() => void switchEngine(id)}
                onKeyDown={(e) => onEngineKey(e, id)}
                className={`carter-press rounded-xl border px-4 py-3 text-left outline-none transition-colors focus-visible:ring-2 focus-visible:ring-edge-strong disabled:cursor-not-allowed disabled:opacity-60 ${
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
                    <Icon size={15} />
                  </span>
                  <span className="min-w-0 flex-1">
                    <span className="flex flex-wrap items-center gap-1.5">
                      <span className="text-sm font-medium text-ink">{ENGINE_LABEL[id]}</span>
                      {active && <Badge tone="blue">{t("dec.inUse")}</Badge>}
                      {state.blocked && <Badge tone="orange">{t("dec.misconfigured")}</Badge>}
                    </span>
                    <span className="mt-1 block text-[11px] leading-relaxed text-dim">
                      {id === "llm" ? t("dec.llmBlurb") : t("dec.jevBlurb")}
                    </span>
                    <span className="mono mt-1 block truncate text-[11px] text-dim/80">
                      {state.text}
                    </span>
                  </span>
                </div>
              </button>
            );
          })}
        </div>

        {draft.judge_engine === "jev" && jevState.blocked && (
          <Banner
            kind="warn"
            action={
              <Button size="sm" onClick={() => void switchEngine("llm")}>
                {t("dec.switchToLlm")}
              </Button>
            }
          >
            {t("dec.jevMissingBody")}
          </Banner>
        )}
      </Section>

      <Section
        title={t("dec.llmSection")}
        action={
          draft.judge_engine === "llm" ? <Badge tone="blue">{t("dec.inUse")}</Badge> : undefined
        }
      >
        <Card>
          <Field label={t("dec.judgeModel")} hint={t("dec.judgeModelHint")}>
            <Select
              value={draft.eval_model ?? ""}
              options={llmOptions}
              disabled={busy}
              onChange={(v) => void changeModel(v)}
            />
          </Field>
          <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-[11px] text-dim">
            <span>
              {t("dec.currentBefore")}
              <span className="text-ink">{llmChoiceLabel(draft, models)}</span>
            </span>
            <span className="text-dim/40">·</span>
            <span>{t("dec.fallbackNote")}</span>
          </div>
          <p className="mt-2 text-[11px] leading-relaxed text-dim">
            判定请求优先用 JSON Schema；渠道不支持就自动退到 JSON mode，再退到纯文本。支持关思考的
            渠道会关掉推理，Opus 5.5 这类不允许关闭的保持默认 —— 结构化输出照常生效。
          </p>
          <div className="mt-3 flex flex-wrap gap-1.5">
            <Button size="sm" onClick={() => nav("scenes")}>
              {t("dec.scenes")}
            </Button>
            <Button size="sm" onClick={() => nav("channels")}>
              {t("dec.channels")}
            </Button>
            <Button size="sm" onClick={() => nav("models")}>
              {t("dec.modelList")}
            </Button>
          </div>
        </Card>
      </Section>

      <Section
        title={t("dec.jevSection")}
        action={
          draft.judge_engine === "jev" ? <Badge tone="blue">{t("dec.inUse")}</Badge> : undefined
        }
      >
        <Card>
          <Field
            label={t("dec.endpoint")}
            hint={jevConfigured(app) ? t("dec.configured") : t("dec.endpointHintOff")}
          >
            <Input
              mono
              value={base}
              onChange={(e) => {
                setBase(e.target.value);
                setResult(null);
              }}
              placeholder="http://127.0.0.1:8000/v1"
            />
          </Field>
          <div
            className="mono -mt-1 mb-3 truncate text-[11px] text-dim"
            title={endpoint || undefined}
          >
            {endpoint ? `POST ${endpoint}` : t("dec.endpointHint")}
          </div>

          <Field
            label={t("dec.modelName")}
            hint={t("dec.modelDefault", { model: DECISION_MODEL_DEFAULT })}
          >
            <Input
              mono
              value={model}
              onChange={(e) => {
                setModel(e.target.value);
                setResult(null);
              }}
              placeholder={DECISION_MODEL_DEFAULT}
            />
          </Field>
          <Field label={t("dec.apiKey")} hint={t("dec.apiKeyHint")}>
            <Input
              mono
              type="password"
              value={key}
              onChange={(e) => {
                setKey(e.target.value);
                setResult(null);
              }}
              placeholder={t("dec.apiKeyPlaceholder")}
            />
          </Field>

          <Field label={t("dec.proxy")} hint={t("dec.proxyHint")}>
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
                    inherited: { mode: app.proxy_mode, url: app.proxy_url },
                    systemProxy: detected,
                  },
                  t,
                )}
              </span>
            </div>
          </Field>

          <div className="flex flex-wrap items-center gap-2">
            <Button
              variant="primary"
              size="sm"
              disabled={savingJev || !dirty}
              onClick={() => void saveJev()}
            >
              {savingJev ? t("common.saving") : dirty ? t("common.save") : t("dec.saved")}
            </Button>
            <Button size="sm" disabled={testing || !base.trim()} onClick={() => void runTest()}>
              {testing ? (
                <>
                  <Loader2 className="mr-1 size-3.5 animate-spin" />
                  {t("dec.testing")}
                </>
              ) : (
                t("dec.test")
              )}
            </Button>
            <span className="text-[11px] text-dim">{t("dec.saveNote")}</span>
          </div>
          <p className="mt-2 text-[11px] leading-relaxed text-dim/80">{t("dec.privacy")}</p>

          {result && <TestResult outcome={result} />}
        </Card>
      </Section>

      <Section title={t("dec.related")}>
        <Card className="divide-y divide-edge p-0">
          <RoleRow
            icon={<Sparkles size={14} />}
            name={t("dec.role.main")}
            value={mainModel}
            hint={t("dec.role.mainHint")}
            action={
              <Button size="sm" onClick={() => nav("channels")}>
                {t("dec.configure")}
              </Button>
            }
          />
          <RoleRow
            icon={<Mic size={14} />}
            name={t("dec.role.voice")}
            value={app.stt_model || t("dec.unconfigured")}
            hint={app.stt_base_url ? t("dec.role.voiceHint") : t("dec.role.voiceHintOff")}
            action={
              <Button size="sm" onClick={() => nav("voice")}>
                {t("dec.configure")}
              </Button>
            }
          />
          <RoleRow
            icon={<Gavel size={14} />}
            name={t("dec.role.jev")}
            value={app.decision_model || DECISION_MODEL_DEFAULT}
            hint={jevConfigured(app) ? t("dec.role.jevHint") : t("dec.role.jevHintOff")}
            action={
              <Badge tone={jevConfigured(app) ? undefined : "orange"}>{t("dec.thisPage")}</Badge>
            }
          />
        </Card>
      </Section>
    </>
  );
}

/** 角色行：名字、当前值、一句说明，右侧一个去配置的入口。 */
function RoleRow({
  icon,
  name,
  value,
  hint,
  action,
}: {
  icon: ReactNode;
  name: string;
  value: string;
  hint: string;
  action: ReactNode;
}) {
  return (
    <div className="flex items-center gap-3 px-4 py-3">
      <span className="rounded-md bg-ink/5 p-1.5 text-dim">{icon}</span>
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-baseline gap-2">
          <span className="text-xs font-medium text-ink">{name}</span>
          <span className="mono truncate text-[11px] text-dim">{value}</span>
        </div>
        <div className="mt-0.5 text-[11px] text-dim/80">{hint}</div>
      </div>
      <div className="shrink-0">{action}</div>
    </div>
  );
}

/** 测试结果。失败时同时显示实际打到的地址与后端原话。 */
function TestResult({ outcome }: { outcome: DecisionTestOutcome }) {
  const t = useT();
  const key = DECISION_LABEL[outcome.decision?.trim().toLowerCase()];
  const decision = key ? t(key) : outcome.decision || t("dec.noDecision");
  return (
    <div
      className={`mt-3 rounded-lg px-3 py-2 text-[11px] ${
        outcome.ok ? "bg-ok/10 text-ok" : "bg-danger/10 text-danger"
      }`}
    >
      <div className="flex flex-wrap items-baseline gap-2">
        <span className="font-medium">{outcome.ok ? t("dec.okTitle") : t("dec.failTitle")}</span>
        <span className="text-dim">
          {outcome.model} · {outcome.latency_ms} ms
        </span>
      </div>
      <div className="mono mt-0.5 break-all text-dim">{outcome.endpoint}</div>
      {outcome.ok ? (
        <div className="mt-1">
          {t("dec.verdictBefore")}
          <span className="text-ink">{decision}</span>
          {t("dec.verdictAfter")}
          {outcome.reason && <span className="text-dim">：{outcome.reason}</span>}
        </div>
      ) : (
        <div className="mt-1 whitespace-pre-wrap">{outcome.error}</div>
      )}
    </div>
  );
}
