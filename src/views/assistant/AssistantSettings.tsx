// 助理页的配置部分：观察源、规则与约定、拍板方式。
//
import { Pencil, Play, Plus, RefreshCw, Trash } from "lucide-react";
import { type MouseEvent, useState } from "react";
import { Button, IconButton } from "../../components/ui/Button";
import { Field, Input, Switch, Textarea } from "../../components/ui/Input";
import {
  Badge,
  Banner,
  Card,
  ConfirmDialog,
  EmptyState,
  Modal,
  Section,
} from "../../components/ui/Panel";
import { Select } from "../../components/ui/Select";
import {
  type AssistantRule,
  type AssistantSettings,
  type AssistantSource,
  type AssistantTriggerStatus,
  deleteAssistantSource,
  pollAssistantSource,
  SCENE_FAST,
  SCENE_MAIN,
  saveAssistantSettings,
  saveAssistantSource,
  testAssistantCommand,
} from "../../lib/api";
import { launchFlight, leaveMain } from "../../lib/flight";
import { fullTime, relTime } from "../../lib/format";
import { useModelCatalog } from "../../lib/modelLabel";
import { useSecretaryName } from "../../lib/secretaryName";
import { openSecretaryChatWithDraft } from "../../lib/sessionOps";
import { openSettings } from "../../lib/settingsTab";
import { SOURCE_TEMPLATES, type SourceTemplate } from "../../lib/sourceTemplates";
import { toastError, toastOk } from "../../lib/toast";
import { useStore } from "../../store";
import { FAILURES_TO_SHOW, minutesLabel } from "./bits";

// 从 `AssistantPage.tsx` 拆出来 —— 页面顶部回答「有没有事等我」，下面两大块
// 是偶尔调的配置。表单逻辑（模板预填、编辑、测试命令、保存）自成一摊，混在
// 页面文件里时要在一千行里两头跳。

// ---------------------------------------------------------------------------
// 观察源
// ---------------------------------------------------------------------------

export function SourcesSection({
  sources,
  busy,
  triggers,
  urgent: urgentSources,
}: {
  sources: AssistantSource[];
  busy: string[];
  triggers?: Record<string, AssistantTriggerStatus>;
  urgent?: string[];
}) {
  const name = useSecretaryName();
  const [editing, setEditing] = useState<AssistantSource | null | undefined>(undefined);
  const [confirming, setConfirming] = useState<AssistantSource | null>(null);
  const [polling, setPolling] = useState<string | null>(null);

  // 模板不直接建源：飞到助理对话，把那段话摆进输入框。命令要贴着用户的环境
  // （装没装 gh / dws、盯哪个群），让卡特先跑一遍再存，比在表单里硬填靠谱。
  const startFromTemplate = (e: MouseEvent<HTMLButtonElement>, t: SourceTemplate) => {
    launchFlight(e.currentTarget, t.name);
    leaveMain(() => void openSecretaryChatWithDraft(t.prompt));
  };

  const poll = (s: AssistantSource) => {
    setPolling(s.id);
    pollAssistantSource(s.id)
      .then((n) =>
        toastOk(
          s.state.baselined
            ? n > 0
              ? `「${s.name}」有 ${n} 条新事件，已交给评估`
              : `「${s.name}」没有新事件`
            : `「${s.name}」已记下现状，之后出现的新行才算事件`,
        ),
      )
      .catch(toastError)
      .finally(() => setPolling(null));
  };

  return (
    <Section
      title="观察源"
      action={
        <Button size="sm" onClick={() => setEditing(null)}>
          <Plus size={12} />
          添加
        </Button>
      }
    >
      <div className="mb-3 flex flex-wrap items-center gap-1.5">
        <span className="shrink-0 text-[11px] text-dim">没有现成命令？从模板开始：</span>
        {SOURCE_TEMPLATES.map((t) => (
          <button
            key={t.id}
            type="button"
            title={t.blurb}
            onClick={(e) => startFromTemplate(e, t)}
            className="carter-press rounded-full bg-ink/5 px-2 py-0.5 text-[11px] text-dim transition-colors hover:bg-ink/10 hover:text-ink"
          >
            {t.name}
          </button>
        ))}
        <span className="text-[10px] text-dim/70">
          会带一段话去找{name}，它先把命令和真实输出摆给你看
        </span>
      </div>

      {sources.length === 0 ? (
        <EmptyState>
          还没有观察源。点上面的模板，或者直接写一条命令 —— 它的输出里每出现一行新的，
          就是一件可能要处理的事。
        </EmptyState>
      ) : (
        <div className="space-y-2">
          {sources.map((s) => {
            const checking = busy.includes(s.id) || polling === s.id;
            const trig = triggers?.[s.id];
            const urgent = (urgentSources ?? []).includes(s.id);
            return (
              <Card key={s.id} className="space-y-1">
                <div className="flex items-center gap-2">
                  <span className="truncate text-sm font-medium text-ink">{s.name}</span>
                  <Badge>{minutesLabel(s.every_minutes)}</Badge>
                  {urgent && s.enabled && !s.trigger.trim() && (
                    <Badge tone="blue" title="有工单在等这个来源的回复，检查得更勤">
                      加密检查
                    </Badge>
                  )}
                  {!s.enabled && <Badge tone="orange">已停用</Badge>}
                  {checking && <Badge tone="blue">检查中</Badge>}
                  <span className="ml-auto flex shrink-0 items-center gap-1">
                    <Switch
                      label={`${s.enabled ? "停用" : "启用"} ${s.name}`}
                      checked={s.enabled}
                      onChange={(enabled) =>
                        saveAssistantSource({ ...s, enabled }).catch(toastError)
                      }
                    />
                    <IconButton title="立即检查" disabled={checking} onClick={() => poll(s)}>
                      <RefreshCw size={12} />
                    </IconButton>
                    <IconButton title="编辑" onClick={() => setEditing(s)}>
                      <Pencil size={12} />
                    </IconButton>
                    <IconButton title="删除" onClick={() => setConfirming(s)}>
                      <Trash size={12} />
                    </IconButton>
                  </span>
                </div>
                <div className="mono truncate text-[11px] text-dim" title={s.command}>
                  $ {s.command}
                </div>
                {s.trigger.trim() !== "" && (
                  <div
                    className="mono truncate text-[11px] text-dim"
                    title="触发命令：它每吐一行就让这个来源立刻查一次"
                  >
                    ⚡ {s.trigger}
                  </div>
                )}
                <div className="flex flex-wrap gap-x-3 text-[11px] text-dim">
                  {s.state.last_polled_at ? (
                    <span title={fullTime(s.state.last_polled_at)}>
                      上次检查 {relTime(s.state.last_polled_at)}
                      {s.state.last_new > 0 && `，${s.state.last_new} 条新事件`}
                    </span>
                  ) : (
                    <span>还没检查过</span>
                  )}
                  {!s.state.baselined && s.state.last_polled_at === null && (
                    <span>第一次检查只记下现状</span>
                  )}
                  {s.trigger.trim() !== "" &&
                    (trig?.last_line_at ? (
                      <span
                        title={trig.last_line ?? ""}
                        className={trig.last_error ? "text-[var(--danger)]" : undefined}
                      >
                        {trig.last_error
                          ? `监听器${trig.last_error}`
                          : `监听器有动静 ${relTime(trig.last_line_at)}`}
                        {trig.restarts > 0 && ` · 重启 ${trig.restarts} 次`}
                      </span>
                    ) : (
                      <span className={trig?.last_error ? "text-[var(--danger)]" : undefined}>
                        {trig?.last_error
                          ? `监听器${trig.last_error}`
                          : s.enabled
                            ? "监听器启动中"
                            : "监听器已停"}
                        {(trig?.restarts ?? 0) > 0 && ` · 重启 ${trig?.restarts} 次`}
                      </span>
                    ))}
                  <span className="mono truncate">{s.cwd}</span>
                </div>
                {s.state.last_error && s.state.failures < FAILURES_TO_SHOW && (
                  <div className="text-[11px] text-[var(--danger)]">
                    上次失败：{s.state.last_error}
                  </div>
                )}
              </Card>
            );
          })}
        </div>
      )}

      {editing !== undefined && (
        <SourceEditor editing={editing} onClose={() => setEditing(undefined)} />
      )}
      {confirming && (
        <ConfirmDialog
          title="删除观察源"
          danger
          confirmLabel="删除"
          message={<>不再检查「{confirming.name}」。已经开出来的工单不受影响。</>}
          onCancel={() => setConfirming(null)}
          onConfirm={() => {
            const id = confirming.id;
            setConfirming(null);
            deleteAssistantSource(id).catch(toastError);
          }}
        />
      )}
    </Section>
  );
}

/** 编辑框里的示例。每条都是「一行一件事」的写法 —— 按行比对靠的就是这个。 */
const EXAMPLES: { label: string; name: string; command: string; minutes: number }[] = [
  {
    label: "GitHub 通知",
    name: "GitHub 通知",
    command:
      "gh api notifications --jq '.[] | \"\\(.repository.full_name) [\\(.subject.type)] \\(.subject.title) — \\(.reason) \\(.updated_at)\"'",
    minutes: 5,
  },
  {
    label: "主干 CI",
    name: "主干 CI 失败",
    command:
      'gh run list --branch main --limit 10 --json databaseId,conclusion,displayTitle --jq \'.[] | select(.conclusion=="failure") | "CI 失败 #\\(.databaseId) \\(.displayTitle)"\'',
    minutes: 10,
  },
  {
    label: "指给我的 PR 评审",
    name: "待我评审的 PR",
    command:
      "gh search prs --review-requested=@me --state=open --json repository,number,title,updatedAt --jq '.[] | \"\\(.repository.nameWithOwner)#\\(.number) \\(.title) \\(.updatedAt)\"'",
    minutes: 15,
  },
];

function SourceEditor({
  editing,
  onClose,
}: {
  editing: AssistantSource | null;
  onClose: () => void;
}) {
  const cwd = useStore((s) => s.cwd);
  const [d, setD] = useState<AssistantSource>(
    () =>
      editing ?? {
        id: "",
        name: "",
        command: "",
        cwd,
        every_minutes: 10,
        trigger: "",
        enabled: true,
        state: {
          baselined: false,
          next_at: 0,
          last_polled_at: null,
          last_new: 0,
          last_error: null,
          failures: 0,
        },
      },
  );
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const [output, setOutput] = useState<{ ok: boolean; text: string } | null>(null);

  const set = <K extends keyof AssistantSource>(k: K, v: AssistantSource[K]) =>
    setD((p) => ({ ...p, [k]: v }));
  const valid =
    d.name.trim() !== "" &&
    d.command.trim() !== "" &&
    d.cwd.trim() !== "" &&
    d.every_minutes >= 1 &&
    d.every_minutes <= 24 * 60;

  const test = () => {
    setTesting(true);
    testAssistantCommand(d.command, d.cwd)
      .then((text) => setOutput({ ok: true, text: text.trim() || "（没有输出）" }))
      .catch((e) => setOutput({ ok: false, text: String(e) }))
      .finally(() => setTesting(false));
  };

  return (
    <Modal
      title={editing ? `编辑观察源 · ${editing.name}` : "添加观察源"}
      onClose={onClose}
      width={620}
      footer={
        <>
          <Button onClick={onClose} disabled={saving}>
            取消
          </Button>
          <Button
            variant="primary"
            disabled={!valid || saving}
            onClick={() => {
              setSaving(true);
              saveAssistantSource(d)
                .then(onClose)
                .catch(toastError)
                .finally(() => setSaving(false));
            }}
          >
            {saving ? "保存中…" : "保存"}
          </Button>
        </>
      }
    >
      {!editing && (
        <div className="mb-3 flex flex-wrap items-center gap-1.5 text-[11px] text-dim">
          从示例开始：
          {EXAMPLES.map((x) => (
            <button
              key={x.label}
              className="rounded bg-ink/5 px-1.5 py-0.5 hover:bg-ink/10 hover:text-ink"
              onClick={() =>
                setD((p) => ({ ...p, name: x.name, command: x.command, every_minutes: x.minutes }))
              }
            >
              {x.label}
            </button>
          ))}
        </div>
      )}
      <Field label="名字">
        <Input
          value={d.name}
          onChange={(e) => set("name", e.target.value)}
          placeholder="例如：GitHub 通知"
        />
      </Field>
      <Field label="命令" hint="每行输出一件事。新出现的行会交给评估；第一次检查只记下现状。">
        <Textarea
          mono
          rows={3}
          value={d.command}
          onChange={(e) => set("command", e.target.value)}
        />
      </Field>
      <Field label="工作目录" hint="命令在这里跑；这个来源开出来的工单也在这里干活">
        <Input mono value={d.cwd} onChange={(e) => set("cwd", e.target.value)} />
      </Field>
      <Field label="多久检查一次（分钟）" hint="1 分钟 ~ 24 小时">
        <Input
          type="number"
          min={1}
          max={24 * 60}
          value={String(d.every_minutes)}
          onChange={(e) => set("every_minutes", Number(e.target.value))}
        />
      </Field>
      <Field
        label="触发命令（可选）"
        hint="一条长驻命令：它每吐一行，这个来源就立刻查一次。不产生事件 —— 查的还是上面那条命令，去重与评估照旧。适合 webhook 转发、inotifywait、fswatch；没有就不填，按定时检查。"
      >
        <Textarea
          mono
          rows={2}
          value={d.trigger}
          onChange={(e) => set("trigger", e.target.value)}
          placeholder="例如：inotifywait -m -q -e create,modify /path/to/inbox"
        />
      </Field>
      <div className="mb-2 flex items-center gap-2">
        <Button size="sm" disabled={testing || !d.command.trim()} onClick={test}>
          <Play size={12} />
          {testing ? "运行中…" : "试运行"}
        </Button>
        <span className="text-[11px] text-dim">只跑一下看输出，不记录、不评估</span>
      </div>
      {output && (
        <pre
          className={`mono max-h-48 overflow-auto whitespace-pre-wrap break-all rounded-md bg-ink/5 p-2 text-[11px] ${
            output.ok ? "text-ink/80" : "text-[var(--danger)]"
          }`}
        >
          {output.text}
        </pre>
      )}
    </Modal>
  );
}

// ---------------------------------------------------------------------------
// 规则与约定
// ---------------------------------------------------------------------------

export function RulesSection({ settings }: { settings: AssistantSettings }) {
  const [editing, setEditing] = useState(false);
  const [busy, setBusy] = useState(false);
  const enabled = settings.rules.filter((r) => r.enabled);
  // 同时跑几张是可以直接在这儿改的：它是用户最常调的那一个，藏进「编辑」弹窗里
  // 只为了改一个数字，不合适。改大之后排队的会立刻开工（后端 `launch_queued`）。
  const setMax = (n: number) => {
    const v = Math.max(1, Math.min(8, n));
    if (v === settings.max_running) return;
    setBusy(true);
    saveAssistantSettings({ ...settings, max_running: v })
      .catch(toastError)
      .finally(() => setBusy(false));
  };
  // 0 = 不限。负数按 0 处理，非数字不动。
  const setCost = (n: number) => {
    const v = Number.isFinite(n) ? Math.max(0, n) : 0;
    if (v === settings.daily_cost_usd) return;
    setBusy(true);
    saveAssistantSettings({ ...settings, daily_cost_usd: v })
      .catch(toastError)
      .finally(() => setBusy(false));
  };
  return (
    <Section
      title="接单规则"
      action={
        <Button size="sm" onClick={() => setEditing(true)}>
          <Pencil size={12} />
          编辑
        </Button>
      }
    >
      {settings.rules.length === 0 ? (
        <EmptyState>
          还没有规则 —— 没有规则时助理只记录、从不评估。用一句话写清什么样的事可以替你做，
          例如「主干 CI 失败时，定位原因并在新分支上修好，不推送」。
        </EmptyState>
      ) : (
        <div className="space-y-1.5">
          {settings.rules.map((r) => (
            <Card key={r.id} className={r.enabled ? "" : "opacity-50"}>
              <div className="flex items-center gap-2 text-sm font-medium text-ink">
                {r.name}
                {!r.enabled && <Badge>停用</Badge>}
              </div>
              <div className="mt-0.5 text-xs leading-relaxed text-dim">{r.instruction}</div>
            </Card>
          ))}
          <div className="flex flex-wrap items-center gap-x-2 gap-y-1 px-1 text-[11px] text-dim">
            <span>{enabled.length} 条启用</span>
            <span className="text-dim/40">·</span>
            <span className="flex items-center gap-1">
              同时最多
              <input
                type="number"
                min={1}
                max={8}
                value={settings.max_running}
                disabled={busy}
                aria-label="同时最多跑几张工单"
                onChange={(e) => setMax(Number(e.target.value))}
                className="w-10 rounded bg-ink/[0.06] px-1 py-0.5 text-center tabular-nums text-ink outline-none focus:ring-1 focus:ring-tone-blue/40"
              />
              张工单在跑
            </span>
            <span className="text-dim/40">·</span>
            <span className="flex items-center gap-1">
              每天最多
              <span className="text-dim/60">$</span>
              <input
                type="number"
                min={0}
                step={1}
                value={settings.daily_cost_usd}
                disabled={busy}
                aria-label="每天给工单花的钱上限，0 表示不限"
                onChange={(e) => setCost(Number(e.target.value))}
                className="w-14 rounded bg-ink/[0.06] px-1 py-0.5 text-center tabular-nums text-ink outline-none focus:ring-1 focus:ring-tone-blue/40"
              />
              <span className="text-dim/60">{settings.daily_cost_usd > 0 ? "" : "（不限）"}</span>
            </span>
            <span className="text-dim/40">·</span>
            <span>{settings.mode === "auto" ? "命中就开工" : "只记录「本来会接」，等你批准"}</span>
          </div>
        </div>
      )}
      {editing && <SettingsEditor settings={settings} onClose={() => setEditing(false)} />}
    </Section>
  );
}

function SettingsEditor({
  settings,
  onClose,
}: {
  settings: AssistantSettings;
  onClose: () => void;
}) {
  const [d, setD] = useState<AssistantSettings>(settings);
  const [saving, setSaving] = useState(false);
  const models = useModelCatalog();
  // 与「设置 → 场景模型」同一套取值：指针（主 / 副模型）或具体模型。空 = 场景默认。
  const modelOptions = (dflt: string) => [
    { value: "", label: `默认（${dflt}）` },
    { value: SCENE_MAIN, label: "主模型" },
    { value: SCENE_FAST, label: "副模型" },
    ...models.map((m) => ({ value: m.reference, label: m.label ?? m.reference })),
  ];

  const setRule = (i: number, patch: Partial<AssistantRule>) =>
    setD((p) => ({ ...p, rules: p.rules.map((r, j) => (j === i ? { ...r, ...patch } : r)) }));

  return (
    <Modal
      title="接单规则与工作约定"
      onClose={onClose}
      width={640}
      footer={
        <>
          <Button onClick={onClose} disabled={saving}>
            取消
          </Button>
          <Button
            variant="primary"
            disabled={saving}
            onClick={() => {
              setSaving(true);
              saveAssistantSettings(d)
                .then(onClose)
                .catch(toastError)
                .finally(() => setSaving(false));
            }}
          >
            {saving ? "保存中…" : "保存"}
          </Button>
        </>
      }
    >
      <div className="mb-4 space-y-2">
        {d.rules.map((r, i) => (
          <div key={r.id || i} className="space-y-1.5 rounded-md bg-ink/[0.03] p-2">
            <div className="flex items-center gap-2">
              <Input
                value={r.name}
                onChange={(e) => setRule(i, { name: e.target.value })}
                placeholder="规则名（评估按名字引用）"
                className="text-xs"
              />
              <Switch
                label={r.enabled ? "停用" : "启用"}
                checked={r.enabled}
                onChange={(enabled) => setRule(i, { enabled })}
              />
              <IconButton
                title="删除这条"
                onClick={() => setD((p) => ({ ...p, rules: p.rules.filter((_, j) => j !== i) }))}
              >
                <Trash size={12} />
              </IconButton>
            </div>
            <Textarea
              rows={2}
              value={r.instruction}
              onChange={(e) => setRule(i, { instruction: e.target.value })}
              placeholder="什么样的事可以做、做到什么程度。例如：主干 CI 失败时，定位原因，在新分支上修好并跑通测试，不推送。"
              className="text-xs"
            />
          </div>
        ))}
        <Button
          size="sm"
          onClick={() =>
            setD((p) => ({
              ...p,
              rules: [...p.rules, { id: "", name: "", instruction: "", enabled: true }],
            }))
          }
        >
          <Plus size={12} />
          加一条规则
        </Button>
      </div>

      <Field
        label="工作约定"
        hint="每张工单的执行对话都会读到：做到什么程度停、怎么交付、什么不能做"
      >
        <Textarea
          rows={5}
          value={d.scope}
          onChange={(e) => setD((p) => ({ ...p, scope: e.target.value }))}
        />
      </Field>
      <div className="grid grid-cols-2 gap-3">
        <Field label="同时运行">
          <Input
            type="number"
            min={1}
            max={8}
            value={String(d.max_running)}
            onChange={(e) => setD((p) => ({ ...p, max_running: Number(e.target.value) }))}
          />
        </Field>
        <Field label="执行模型">
          <Select
            value={d.work_model ?? ""}
            onChange={(v) => setD((p) => ({ ...p, work_model: v || null }))}
            options={modelOptions("主模型")}
          />
        </Field>
      </div>
      <div className="mb-3 flex flex-wrap items-center gap-2 rounded-md bg-ink/[0.03] px-3 py-2">
        <span className="text-xs text-dim">工单判定</span>
        <span className="text-xs text-ink">
          {d.judge_engine === "jev" ? "Jev 决策模型" : "大语言模型"}
        </span>
        <span className="min-w-0 flex-1 truncate text-[11px] text-dim/80">
          {d.judge_engine === "jev"
            ? "判定走 /v1/decisions，地址与模型在设置里配"
            : `模型：${d.eval_model || "默认（副模型）"}`}
        </span>
        <Button size="sm" onClick={() => openSettings("decision")}>
          到设置里改
        </Button>
      </div>
      <Banner kind="info">
        评估只读事件、不跑工具，宁可漏接也不错接；拿不准时它会忽略，等后续事件说清楚。
        规则是写给模型看的文字，工具权限与「不能问人」这些限制由应用强制，规则改不了。
      </Banner>
    </Modal>
  );
}
