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
import { tr } from "../../lib/i18nContext";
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
              ? tr(
                  `「${s.name}」有 ${n} 条新事件，已交给评估`,
                  `"${s.name}" has ${n} new events, handed to evaluation`,
                )
              : tr(`「${s.name}」没有新事件`, `"${s.name}" has no new events`)
            : tr(
                `「${s.name}」已记下现状，之后出现的新行才算事件`,
                `"${s.name}" recorded the current state; only new lines count as events`,
              ),
        ),
      )
      .catch(toastError)
      .finally(() => setPolling(null));
  };

  return (
    <Section
      title={tr("观察源", "Sources")}
      action={
        <Button size="sm" onClick={() => setEditing(null)}>
          <Plus size={12} />
          {tr("添加", "Add")}
        </Button>
      }
    >
      <div className="mb-3 flex flex-wrap items-center gap-1.5">
        <span className="shrink-0 text-[11px] text-dim">
          {tr("没有现成命令？从模板开始：", "No command handy? Start from a template:")}
        </span>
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
          {tr(
            `会带一段话去找${name}，它先把命令和真实输出摆给你看`,
            `This opens a chat with ${name}, which shows you the command and its real output first`,
          )}
        </span>
      </div>

      {sources.length === 0 ? (
        <EmptyState>
          {tr(
            "还没有观察源。点上面的模板，或者直接写一条命令 —— 它的输出里每出现一行新的，就是一件可能要处理的事。",
            "No sources yet. Pick a template above or write a command — every new line it prints is something that may need handling.",
          )}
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
                    <Badge
                      tone="blue"
                      title={tr(
                        "有工单在等这个来源的回复，检查得更勤",
                        "A ticket is waiting on this source, so it is checked more often",
                      )}
                    >
                      {tr("加密检查", "Faster checks")}
                    </Badge>
                  )}
                  {!s.enabled && <Badge tone="orange">{tr("已停用", "Disabled")}</Badge>}
                  {checking && <Badge tone="blue">{tr("检查中", "Checking")}</Badge>}
                  <span className="ml-auto flex shrink-0 items-center gap-1">
                    <Switch
                      label={tr(
                        `${s.enabled ? "停用" : "启用"} ${s.name}`,
                        `${s.enabled ? "Disable" : "Enable"} ${s.name}`,
                      )}
                      checked={s.enabled}
                      onChange={(enabled) =>
                        saveAssistantSource({ ...s, enabled }).catch(toastError)
                      }
                    />
                    <IconButton
                      title={tr("立即检查", "Check now")}
                      disabled={checking}
                      onClick={() => poll(s)}
                    >
                      <RefreshCw size={12} />
                    </IconButton>
                    <IconButton title={tr("编辑", "Edit")} onClick={() => setEditing(s)}>
                      <Pencil size={12} />
                    </IconButton>
                    <IconButton title={tr("删除", "Delete")} onClick={() => setConfirming(s)}>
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
                    title={tr(
                      "触发命令：它每吐一行就让这个来源立刻查一次",
                      "Trigger command: every line makes this source check right away",
                    )}
                  >
                    ⚡ {s.trigger}
                  </div>
                )}
                <div className="flex flex-wrap gap-x-3 text-[11px] text-dim">
                  {s.state.last_polled_at ? (
                    <span title={fullTime(s.state.last_polled_at)}>
                      {tr(
                        `上次检查 ${relTime(s.state.last_polled_at)}`,
                        `Checked ${relTime(s.state.last_polled_at)}`,
                      )}
                      {s.state.last_new > 0 &&
                        tr(`，${s.state.last_new} 条新事件`, `, ${s.state.last_new} new events`)}
                    </span>
                  ) : (
                    <span>{tr("还没检查过", "Not checked yet")}</span>
                  )}
                  {!s.state.baselined && s.state.last_polled_at === null && (
                    <span>
                      {tr("第一次检查只记下现状", "The first check only records the current state")}
                    </span>
                  )}
                  {s.trigger.trim() !== "" &&
                    (trig?.last_line_at ? (
                      <span
                        title={trig.last_line ?? ""}
                        className={trig.last_error ? "text-[var(--danger)]" : undefined}
                      >
                        {trig.last_error
                          ? tr(`监听器${trig.last_error}`, `Listener ${trig.last_error}`)
                          : tr(
                              `监听器有动静 ${relTime(trig.last_line_at)}`,
                              `Listener active ${relTime(trig.last_line_at)}`,
                            )}
                        {trig.restarts > 0 &&
                          tr(` · 重启 ${trig.restarts} 次`, ` · restarted ${trig.restarts}×`)}
                      </span>
                    ) : (
                      <span className={trig?.last_error ? "text-[var(--danger)]" : undefined}>
                        {trig?.last_error
                          ? tr(`监听器${trig.last_error}`, `Listener ${trig.last_error}`)
                          : s.enabled
                            ? tr("监听器启动中", "Listener starting")
                            : tr("监听器已停", "Listener stopped")}
                        {(trig?.restarts ?? 0) > 0 &&
                          tr(` · 重启 ${trig?.restarts} 次`, ` · restarted ${trig?.restarts}×`)}
                      </span>
                    ))}
                  <span className="mono truncate">{s.cwd}</span>
                </div>
                {s.state.last_error && s.state.failures < FAILURES_TO_SHOW && (
                  <div className="text-[11px] text-[var(--danger)]">
                    {tr("上次失败：", "Last failure: ")}
                    {s.state.last_error}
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
          title={tr("删除观察源", "Delete source")}
          danger
          confirmLabel={tr("删除", "Delete")}
          message={tr(
            `不再检查「${confirming.name}」。已经开出来的工单不受影响。`,
            `"${confirming.name}" is no longer checked. Tickets already opened are unaffected.`,
          )}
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
    label: tr("GitHub 通知", "GitHub notifications"),
    name: tr("GitHub 通知", "GitHub notifications"),
    command:
      "gh api notifications --jq '.[] | \"\\(.repository.full_name) [\\(.subject.type)] \\(.subject.title) — \\(.reason) \\(.updated_at)\"'",
    minutes: 5,
  },
  {
    label: tr("主干 CI", "Main CI"),
    name: tr("主干 CI 失败", "Main-branch CI failures"),
    command:
      'gh run list --branch main --limit 10 --json databaseId,conclusion,displayTitle --jq \'.[] | select(.conclusion=="failure") | "CI 失败 #\\(.databaseId) \\(.displayTitle)"\'',
    minutes: 10,
  },
  {
    label: tr("指给我的 PR 评审", "PR reviews for me"),
    name: tr("待我评审的 PR", "PRs awaiting my review"),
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
      .then((text) =>
        setOutput({ ok: true, text: text.trim() || tr("（没有输出）", "(no output)") }),
      )
      .catch((e) => setOutput({ ok: false, text: String(e) }))
      .finally(() => setTesting(false));
  };

  return (
    <Modal
      title={
        editing
          ? tr(`编辑观察源 · ${editing.name}`, `Edit source · ${editing.name}`)
          : tr("添加观察源", "Add source")
      }
      onClose={onClose}
      width={620}
      footer={
        <>
          <Button onClick={onClose} disabled={saving}>
            {tr("取消", "Cancel")}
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
            {saving ? tr("保存中…", "Saving…") : tr("保存", "Save")}
          </Button>
        </>
      }
    >
      {!editing && (
        <div className="mb-3 flex flex-wrap items-center gap-1.5 text-[11px] text-dim">
          {tr("从示例开始：", "Start from an example:")}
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
      <Field label={tr("名字", "Name")}>
        <Input
          value={d.name}
          onChange={(e) => set("name", e.target.value)}
          placeholder={tr("例如：GitHub 通知", "e.g. GitHub notifications")}
        />
      </Field>
      <Field
        label={tr("命令", "Command")}
        hint={tr(
          "每行输出一件事。新出现的行会交给评估；第一次检查只记下现状。",
          "One item per line. New lines go to evaluation; the first check only records the current state.",
        )}
      >
        <Textarea
          mono
          rows={3}
          value={d.command}
          onChange={(e) => set("command", e.target.value)}
        />
      </Field>
      <Field
        label={tr("工作目录", "Working directory")}
        hint={tr(
          "命令在这里跑；这个来源开出来的工单也在这里干活",
          "The command runs here; tickets opened from this source work here too",
        )}
      >
        <Input mono value={d.cwd} onChange={(e) => set("cwd", e.target.value)} />
      </Field>
      <Field
        label={tr("多久检查一次（分钟）", "Check every (minutes)")}
        hint={tr("1 分钟 ~ 24 小时", "1 minute – 24 hours")}
      >
        <Input
          type="number"
          min={1}
          max={24 * 60}
          value={String(d.every_minutes)}
          onChange={(e) => set("every_minutes", Number(e.target.value))}
        />
      </Field>
      <Field
        label={tr("触发命令（可选）", "Trigger command (optional)")}
        hint={tr(
          "一条长驻命令：它每吐一行，这个来源就立刻查一次。不产生事件 —— 查的还是上面那条命令，去重与评估照旧。适合 webhook 转发、inotifywait、fswatch；没有就不填，按定时检查。",
          "A long-running command: every line makes this source check right away. It does not create events — the command above is still what runs, with the same dedupe and evaluation. Good for webhook relays, inotifywait, fswatch; if none, leave empty and poll on a schedule.",
        )}
      >
        <Textarea
          mono
          rows={2}
          value={d.trigger}
          onChange={(e) => set("trigger", e.target.value)}
          placeholder={tr(
            "例如：inotifywait -m -q -e create,modify /path/to/inbox",
            "e.g. inotifywait -m -q -e create,modify /path/to/inbox",
          )}
        />
      </Field>
      <div className="mb-2 flex items-center gap-2">
        <Button size="sm" disabled={testing || !d.command.trim()} onClick={test}>
          <Play size={12} />
          {testing ? tr("运行中…", "Running…") : tr("试运行", "Test run")}
        </Button>
        <span className="text-[11px] text-dim">
          {tr(
            "只跑一下看输出，不记录、不评估",
            "Runs once to show output; nothing is recorded or evaluated",
          )}
        </span>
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
      title={tr("接单规则", "Acceptance rules")}
      action={
        <Button size="sm" onClick={() => setEditing(true)}>
          <Pencil size={12} />
          {tr("编辑", "Edit")}
        </Button>
      }
    >
      {settings.rules.length === 0 ? (
        <EmptyState>
          {tr(
            "还没有规则 —— 没有规则时助理只记录、从不评估。用一句话写清什么样的事可以替你做，例如「主干 CI 失败时，定位原因并在新分支上修好，不推送」。",
            "No rules yet — without rules the assistant only records and never evaluates. Write in one sentence what it may do for you, e.g. “When main-branch CI fails, find the cause and fix it on a new branch without pushing”.",
          )}
        </EmptyState>
      ) : (
        <div className="space-y-1.5">
          {settings.rules.map((r) => (
            <Card key={r.id} className={r.enabled ? "" : "opacity-50"}>
              <div className="flex items-center gap-2 text-sm font-medium text-ink">
                {r.name}
                {!r.enabled && <Badge>{tr("停用", "Disabled")}</Badge>}
              </div>
              <div className="mt-0.5 text-xs leading-relaxed text-dim">{r.instruction}</div>
            </Card>
          ))}
          <div className="flex flex-wrap items-center gap-x-2 gap-y-1 px-1 text-[11px] text-dim">
            <span>{tr(`${enabled.length} 条启用`, `${enabled.length} enabled`)}</span>
            <span className="text-dim/40">·</span>
            <span className="flex items-center gap-1">
              {tr("同时最多", "Up to")}
              <input
                type="number"
                min={1}
                max={8}
                value={settings.max_running}
                disabled={busy}
                aria-label={tr("同时最多跑几张工单", "Maximum tickets running at once")}
                onChange={(e) => setMax(Number(e.target.value))}
                className="w-10 rounded bg-ink/[0.06] px-1 py-0.5 text-center tabular-nums text-ink outline-none focus:ring-1 focus:ring-tone-blue/40"
              />
              {tr("张工单在跑", "tickets running")}
            </span>
            <span className="text-dim/40">·</span>
            <span className="flex items-center gap-1">
              {tr("每天最多", "Daily cap")}
              <span className="text-dim/60">$</span>
              <input
                type="number"
                min={0}
                step={1}
                value={settings.daily_cost_usd}
                disabled={busy}
                aria-label={tr(
                  "每天给工单花的钱上限，0 表示不限",
                  "Daily spend cap on tickets; 0 means unlimited",
                )}
                onChange={(e) => setCost(Number(e.target.value))}
                className="w-14 rounded bg-ink/[0.06] px-1 py-0.5 text-center tabular-nums text-ink outline-none focus:ring-1 focus:ring-tone-blue/40"
              />
              <span className="text-dim/60">
                {settings.daily_cost_usd > 0 ? "" : tr("（不限）", "(unlimited)")}
              </span>
            </span>
            <span className="text-dim/40">·</span>
            <span>
              {settings.mode === "auto"
                ? tr("命中就开工", "Starts on a match")
                : tr(
                    "只记录「本来会接」，等你批准",
                    "Only records “would accept” for your approval",
                  )}
            </span>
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
    { value: "", label: tr(`默认（${dflt}）`, `Default (${dflt})`) },
    { value: SCENE_MAIN, label: tr("主模型", "Main model") },
    { value: SCENE_FAST, label: tr("副模型", "Fast model") },
    ...models.map((m) => ({ value: m.reference, label: m.label ?? m.reference })),
  ];

  const setRule = (i: number, patch: Partial<AssistantRule>) =>
    setD((p) => ({ ...p, rules: p.rules.map((r, j) => (j === i ? { ...r, ...patch } : r)) }));

  return (
    <Modal
      title={tr("接单规则与工作约定", "Acceptance rules and working agreement")}
      onClose={onClose}
      width={640}
      footer={
        <>
          <Button onClick={onClose} disabled={saving}>
            {tr("取消", "Cancel")}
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
            {saving ? tr("保存中…", "Saving…") : tr("保存", "Save")}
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
                placeholder={tr(
                  "规则名（评估按名字引用）",
                  "Rule name (referenced by name in evaluations)",
                )}
                className="text-xs"
              />
              <Switch
                label={r.enabled ? tr("停用", "Disable") : tr("启用", "Enable")}
                checked={r.enabled}
                onChange={(enabled) => setRule(i, { enabled })}
              />
              <IconButton
                title={tr("删除这条", "Delete this rule")}
                onClick={() => setD((p) => ({ ...p, rules: p.rules.filter((_, j) => j !== i) }))}
              >
                <Trash size={12} />
              </IconButton>
            </div>
            <Textarea
              rows={2}
              value={r.instruction}
              onChange={(e) => setRule(i, { instruction: e.target.value })}
              placeholder={tr(
                "什么样的事可以做、做到什么程度。例如：主干 CI 失败时，定位原因，在新分支上修好并跑通测试，不推送。",
                "What it may do and how far. E.g. When main-branch CI fails, find the cause, fix it on a new branch with tests passing, without pushing.",
              )}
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
          {tr("加一条规则", "Add a rule")}
        </Button>
      </div>

      <Field
        label={tr("工作约定", "Working agreement")}
        hint={tr(
          "每张工单的执行对话都会读到：做到什么程度停、怎么交付、什么不能做",
          "Read by every ticket's execution chat: where to stop, how to deliver, what not to do",
        )}
      >
        <Textarea
          rows={5}
          value={d.scope}
          onChange={(e) => setD((p) => ({ ...p, scope: e.target.value }))}
        />
      </Field>
      <div className="grid grid-cols-2 gap-3">
        <Field label={tr("同时运行", "Concurrency")}>
          <Input
            type="number"
            min={1}
            max={8}
            value={String(d.max_running)}
            onChange={(e) => setD((p) => ({ ...p, max_running: Number(e.target.value) }))}
          />
        </Field>
        <Field label={tr("执行模型", "Work model")}>
          <Select
            value={d.work_model ?? ""}
            onChange={(v) => setD((p) => ({ ...p, work_model: v || null }))}
            options={modelOptions(tr("主模型", "main model"))}
          />
        </Field>
      </div>
      <div className="mb-3 flex flex-wrap items-center gap-2 rounded-md bg-ink/[0.03] px-3 py-2">
        <span className="text-xs text-dim">{tr("工单判定", "Ticket judgement")}</span>
        <span className="text-xs text-ink">
          {d.judge_engine === "jev"
            ? tr("Jev 决策模型", "Jev decision model")
            : tr("大语言模型", "LLM")}
        </span>
        <span className="min-w-0 flex-1 truncate text-[11px] text-dim/80">
          {d.judge_engine === "jev"
            ? tr(
                "判定走 /v1/decisions，地址与模型在设置里配",
                "Judgement uses /v1/decisions; set the endpoint and model in settings",
              )
            : tr(
                `模型：${d.eval_model || "默认（副模型）"}`,
                `Model: ${d.eval_model || tr("default (fast model)", "default (fast model)")}`,
              )}
        </span>
        <Button size="sm" onClick={() => openSettings("decision")}>
          {tr("到设置里改", "Change in settings")}
        </Button>
      </div>
      <Banner kind="info">
        {tr(
          "评估只读事件、不跑工具，宁可漏接也不错接；拿不准时它会忽略，等后续事件说清楚。规则是写给模型看的文字，工具权限与「不能问人」这些限制由应用强制，规则改不了。",
          "Evaluation only reads events and runs no tools; it would rather miss an item than accept a wrong one, and ignores unclear ones until later events settle it. Rules are text for the model; tool permissions and the no-asking limit are enforced by the app, not by rules.",
        )}
      </Banner>
    </Modal>
  );
}
