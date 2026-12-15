// 值守配置：拍板模式、汇报节奏、授权表、台账。
//
// 整块默认折起来。它不是日常要看的东西 —— 日常只有「有没有事等我」和「它在盯什么」。
// 头一行把当前口径说完（授权内自己定 · 每 4 小时汇报 · 授权与台账），要改才展开。

import { ChevronRight } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button } from "../../components/ui/Button";
import { Input, Segmented, Switch, Textarea } from "../../components/ui/Input";
import { Badge, Banner, Card, Collapse, Section } from "../../components/ui/Panel";
import {
  ACTION_CLASS_LABEL,
  type ActionClass,
  type AssistantView,
  addAssistantWindow,
  answerAssistantEscalation,
  type CharterScope,
  closeAssistantWindow,
  type Escalation,
  getAssistantLedger,
  IRREVERSIBLE_ACTIONS,
  type LedgerEntry,
  type Policy,
  type PolicyRule,
  type PolicyVerdict,
  type SuperviseMode,
  saveAssistantPolicy,
  saveAssistantSettings,
} from "../../lib/api";
import { fullTime } from "../../lib/format";
import { tr } from "../../lib/i18nContext";
import { useSecretaryName } from "../../lib/secretaryName";
import { toastError, toastOk } from "../../lib/toast";

export function SuperviseSection({
  a,
  defaultOpen = false,
}: {
  a: AssistantView;
  defaultOpen?: boolean;
}) {
  const name = useSecretaryName();
  const [open, setOpen] = useState(defaultOpen);
  const obligations = (a.obligations ?? []).filter(
    (o) => o.state === "active" || o.state === "paused",
  );
  const mode = a.settings.supervisor?.mode ?? "assist";
  const briefing = a.settings.briefing?.every_minutes ?? 240;
  const modeLabel =
    mode === "assist"
      ? tr("授权内自己定", "Acts within its charter")
      : mode === "off"
        ? tr("不替我判断", "Never decides for me")
        : tr("都先问我", "Ask me first");
  const briefLabel =
    briefing === 0
      ? tr("不定期汇报", "Irregular briefings")
      : briefing % 1440 === 0
        ? tr(`每 ${briefing / 1440} 天汇报`, `Briefing every ${briefing / 1440} d`)
        : briefing % 60 === 0
          ? tr(`每 ${briefing / 60} 小时汇报`, `Briefing every ${briefing / 60} h`)
          : tr(`每 ${briefing} 分钟汇报`, `Briefing every ${briefing} min`);
  return (
    <Section>
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        className="flex w-full items-center gap-2 rounded-lg px-1 py-1 text-left hover:bg-ink/[0.03]"
      >
        <ChevronRight
          size={12}
          className={`shrink-0 text-dim transition-transform ${open ? "rotate-90" : ""}`}
        />
        <span className="text-sm font-medium">
          {tr("怎么拍板和汇报", "How it decides and reports")}
        </span>
        <span className="min-w-0 truncate text-[11px] text-dim">
          {modeLabel} · {briefLabel} · {tr("授权与台账", "permissions and ledger")}
        </span>
      </button>
      <Collapse open={open}>
        <div className="mt-3 space-y-3 border-l border-edge pl-3">
          <div className="flex flex-wrap items-center gap-2">
            <span className="text-[11px] text-dim">{tr(`${name}拍板`, `${name} decides`)}</span>
            <Segmented<SuperviseMode>
              value={mode}
              onChange={(next) => {
                saveAssistantSettings({
                  ...a.settings,
                  supervisor: { ...a.settings.supervisor, mode: next },
                }).catch(toastError);
              }}
              options={[
                { id: "assist", label: tr("授权内自己定", "Within charter") },
                { id: "observe", label: tr("都先问我", "Ask me first") },
                { id: "off", label: tr("不替我判断", "Never decide") },
              ]}
            />
            <span className="text-[10px] text-dim">
              {tr(
                `「都先问我」时${name}带着建议来请示，你点一下就照办`,
                `In “Ask me first” mode ${name} comes with a suggestion; one click and it proceeds`,
              )}
            </span>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <span className="text-[11px] text-dim">{tr("定期汇报", "Regular briefing")}</span>
            <Segmented<string>
              value={String(briefing)}
              onChange={(v) => {
                saveAssistantSettings({
                  ...a.settings,
                  briefing: { every_minutes: Number(v) },
                }).catch(toastError);
              }}
              options={[
                { id: "60", label: tr("每小时", "Hourly") },
                { id: "240", label: tr("每 4 小时", "Every 4 h") },
                { id: "1440", label: tr("每天", "Daily") },
                { id: "0", label: tr("不定期", "Irregular") },
              ]}
            />
            <span className="text-[10px] text-dim">
              {tr("这段时间没事就不发", "Skipped when nothing happened")}
            </span>
          </div>

          {obligations.length > 0 && (
            <div>
              <div className="mb-1 text-[11px] text-dim">
                {tr("长期事项", "Long-running items")}
              </div>
              <div className="space-y-1">
                {obligations.map((o) => (
                  <div
                    key={o.id}
                    className="flex items-center gap-2 rounded bg-card px-2 py-1 text-[11px]"
                  >
                    <Badge>
                      {o.state === "paused" ? tr("暂停", "Paused") : tr("进行中", "Active")}
                    </Badge>
                    <span className="min-w-0 flex-1 truncate" title={o.text}>
                      {o.text}
                    </span>
                  </div>
                ))}
              </div>
            </div>
          )}

          <PolicyTable policy={a.policy} />
          <LedgerBox />
        </div>
      </Collapse>
    </Section>
  );
}

export function EscalationCard({ e }: { e: Escalation }) {
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const send = (choice: string | null) => {
    const said = text.trim();
    if (!choice && !said) return;
    setBusy(true);
    answerAssistantEscalation(e.id, choice, said || null)
      .then(() => {
        setText("");
        toastOk(tr("已经把你的批示送进工单", "Your call was sent to the ticket"));
      })
      .catch(toastError)
      .finally(() => setBusy(false));
  };
  return (
    <Card className="space-y-2">
      <div className="flex flex-wrap items-center gap-2">
        <Badge tone="orange">{tr("等你拍板", "Waiting on you")}</Badge>
        <span className="text-[13px] font-medium">{e.ticket_label}</span>
        <span className="ml-auto text-[11px] text-dim">{remaining(e.expires_at)}</span>
      </div>
      <p className="whitespace-pre-wrap text-[12px]">
        <span className="text-dim">{tr("发生了什么：", "What happened: ")}</span>
        {e.brief.situation}
      </p>
      <p className="whitespace-pre-wrap text-[12px]">
        <span className="text-dim">{tr("我的建议：", "My suggestion: ")}</span>
        <span className="font-medium">{e.brief.proposal}</span>
      </p>
      {e.brief.options.length > 0 && (
        <div className="flex flex-wrap gap-1.5">
          {e.brief.options.map((o) => (
            <Button
              key={o.id}
              size="sm"
              variant={o.risky ? "secondary" : "primary"}
              disabled={busy}
              title={o.consequence}
              onClick={() => send(o.id)}
            >
              {o.label}
              {o.risky && (
                <span className="ml-1 text-[10px] opacity-70">{tr("不可逆", "Irreversible")}</span>
              )}
            </Button>
          ))}
        </div>
      )}
      <p className="text-[11px] text-dim">
        {tr("你不管的话：", "If you say nothing: ")}
        {e.brief.if_silent}
      </p>
      <div className="flex items-start gap-2">
        <Textarea
          value={text}
          onChange={(ev) => setText(ev.target.value)}
          placeholder={tr("或者直接说你的决定…", "Or state your decision…")}
          rows={2}
          className="flex-1"
        />
        <Button size="sm" disabled={busy || !text.trim()} onClick={() => send(null)}>
          {tr("按我说的办", "Do as I say")}
        </Button>
      </div>
      {e.brief.refs.length > 0 && (
        <p className="text-[10px] text-dim">
          {tr("依据：", "Based on: ")}
          {e.brief.refs.join(" · ")}
        </p>
      )}
    </Card>
  );
}

function remaining(ms: number): string {
  const left = ms - Date.now();
  if (left <= 0) return tr("已过期", "Expired");
  const min = Math.ceil(left / 60_000);
  if (min < 60) return tr(`${min} 分钟后搁置`, `Shelved in ${min} min`);
  return tr(`${Math.ceil(min / 60)} 小时后搁置`, `Shelved in ${Math.ceil(min / 60)} h`);
}

const SAFE_ACTIONS = (Object.keys(ACTION_CLASS_LABEL) as ActionClass[]).filter(
  (a) => !IRREVERSIBLE_ACTIONS.includes(a),
);
const RISKY_ACTIONS = IRREVERSIBLE_ACTIONS;

/** 出厂基线：仓库内的事自己做，出仓库和不可逆的一律先问。 */
function baselineOf(a: ActionClass): PolicyVerdict {
  return IRREVERSIBLE_ACTIONS.includes(a) ||
    a === "add_dependency" ||
    a === "change_public_api" ||
    a === "config_write"
    ? "ask"
    : "allow";
}

function emptyPolicy(): Policy {
  return {
    baseline: Object.fromEntries(
      (Object.keys(ACTION_CLASS_LABEL) as ActionClass[]).map((a) => [a, baselineOf(a)]),
    ) as Record<ActionClass, PolicyVerdict>,
    rules: [],
    windows: [],
  };
}

function sameScope(a: CharterScope, b: CharterScope): boolean {
  if (a.kind !== b.kind) return false;
  return a.kind === "global" || a.value === (b as { value: string }).value;
}

function scopeKey(s: CharterScope): string {
  return s.kind === "global" ? "global" : `${s.kind}:${s.value}`;
}

function scopeName(s: CharterScope): string {
  if (s.kind === "global") return tr("所有项目", "All projects");
  if (s.kind === "project") return s.value;
  return tr(`来源 ${s.value}`, `Source ${s.value}`);
}

function shortName(s: CharterScope): string {
  if (s.kind === "global") return tr("默认", "Default");
  const parts = s.value.split("/").filter(Boolean);
  return parts.slice(-2).join("/") || s.value;
}

function ruleOf(p: Policy, scope: CharterScope): PolicyRule | undefined {
  return p.rules.find((r) => sameScope(r.scope, scope));
}

function hasContent(r: PolicyRule): boolean {
  const c = r.conditions;
  return (
    Object.keys(r.overrides).length > 0 ||
    c.unrestricted ||
    c.push_branches.length > 0 ||
    c.message_targets.length > 0 ||
    c.delete_paths.length > 0 ||
    c.spend_per_action !== null ||
    r.quota.per_hour !== null ||
    r.quota.per_day !== null ||
    r.checks.length > 0 ||
    r.note.trim() !== ""
  );
}

function newRule(scope: CharterScope): PolicyRule {
  return {
    id: `rule_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`,
    scope,
    label: scopeName(scope),
    overrides: {},
    conditions: {
      unrestricted: false,
      push_branches: [],
      message_targets: [],
      delete_paths: [],
      spend_per_action: null,
    },
    quota: { per_hour: null, per_day: null },
    checks: [],
    note: "",
  };
}

function withRule(p: Policy, scope: CharterScope, patch: Partial<PolicyRule>): Policy {
  const rules = p.rules.map((r) => ({ ...r }));
  let r = rules.find((x) => sameScope(x.scope, scope));
  if (!r) {
    r = newRule(scope);
    rules.push(r);
  }
  Object.assign(r, patch);
  return { ...p, rules };
}

function setCellValue(
  p: Policy,
  scope: CharterScope,
  action: ActionClass,
  v: PolicyVerdict | undefined,
): Policy {
  const rules = p.rules.map((r) => ({ ...r, overrides: { ...r.overrides } }));
  let r = rules.find((x) => sameScope(x.scope, scope));
  if (!r) {
    r = newRule(scope);
    rules.push(r);
  }
  if (v) r.overrides[action] = v;
  else delete r.overrides[action];
  return { ...p, rules: rules.filter((x) => x.scope.kind === "global" || hasContent(x)) };
}

/** 这一格在没写例外时落到哪儿：项目先看全局例外，再看基线。 */
function inherited(p: Policy, scope: CharterScope, action: ActionClass): PolicyVerdict {
  if (scope.kind !== "global") {
    const g = ruleOf(p, { kind: "global" })?.overrides[action];
    if (g) return g;
  }
  return p.baseline[action] ?? baselineOf(action);
}

const WINDOW_TERMS: { id: string; label: string; until: () => number }[] = [
  {
    id: "tonight",
    label: tr("到明早 8 点", "Until 8 am"),
    until: () => {
      const t = new Date();
      t.setHours(8, 0, 0, 0);
      if (t.getTime() <= Date.now()) t.setDate(t.getDate() + 1);
      return t.getTime();
    },
  },
  { id: "24h", label: tr("24 小时", "24 hours"), until: () => Date.now() + 24 * 3600_000 },
  { id: "7d", label: tr("7 天", "7 days"), until: () => Date.now() + 7 * 24 * 3600_000 },
];

function splitList(s: string): string[] {
  return s
    .split(/[,\n，]/)
    .map((x) => x.trim())
    .filter(Boolean);
}

const TRI_LABEL: Record<PolicyVerdict, string> = {
  allow: tr("允许", "Allow"),
  ask: tr("问我", "Ask"),
  deny: tr("禁止", "Deny"),
};

const TRI_STYLE: Record<PolicyVerdict, string> = {
  allow: "text-tone-blue",
  ask: "text-ink",
  deny: "text-tone-orange",
};

function TriState({
  value,
  onChange,
}: {
  value: PolicyVerdict;
  onChange: (v: PolicyVerdict) => void;
}) {
  const opts: PolicyVerdict[] = ["allow", "ask", "deny"];
  return (
    <div className="inline-flex shrink-0 rounded-md bg-ink/[0.045] p-0.5" role="group">
      {opts.map((v) => (
        <button
          key={v}
          type="button"
          aria-pressed={value === v}
          onClick={() => onChange(v)}
          className={`rounded px-2 py-0.5 text-[10px] transition-colors ${
            value === v
              ? `bg-elevated font-medium shadow-soft ${TRI_STYLE[v]}`
              : "text-dim hover:text-ink"
          }`}
        >
          {TRI_LABEL[v]}
        </button>
      ))}
    </div>
  );
}

function needsCondition(r: PolicyRule, a: ActionClass): boolean {
  const c = r.conditions;
  const noCondition =
    !c.unrestricted &&
    c.push_branches.length === 0 &&
    c.message_targets.length === 0 &&
    c.delete_paths.length === 0 &&
    c.spend_per_action === null;
  return (
    IRREVERSIBLE_ACTIONS.includes(a) &&
    r.overrides[a] === "allow" &&
    noCondition &&
    r.quota.per_hour === null &&
    r.quota.per_day === null
  );
}

function ActionRow({
  a,
  scope,
  p,
  busy,
  onSet,
}: {
  a: ActionClass;
  scope: CharterScope;
  p: Policy;
  busy: boolean;
  onSet: (a: ActionClass, v: PolicyVerdict) => void;
}) {
  const rule = ruleOf(p, scope);
  const ov = rule?.overrides[a];
  const shown = ov ?? inherited(p, scope, a);
  const risky = IRREVERSIBLE_ACTIONS.includes(a);
  const isDefault = scope.kind === "global";
  return (
    <div className="flex items-center gap-3 px-3 py-1.5">
      <span
        aria-hidden
        className={`size-1.5 shrink-0 rounded-full ${risky ? "bg-tone-orange" : "bg-tone-blue"}`}
      />
      <span className="min-w-0 flex-1 truncate text-[12px]">{ACTION_CLASS_LABEL[a]}</span>
      <TriState value={shown} onChange={(v) => onSet(a, v)} />
      <span className="w-14 shrink-0 text-right text-[10px]">
        {ov && !isDefault ? (
          <button
            type="button"
            disabled={busy}
            onClick={() => onSet(a, inherited(p, scope, a))}
            className="text-dim hover:text-ink"
          >
            {tr("跟随默认", "Default")}
          </button>
        ) : (
          <span className="text-dim/50">{isDefault ? "" : tr("默认", "Default")}</span>
        )}
      </span>
    </div>
  );
}

function DetailFields({
  p,
  scope,
  rule,
  onChange,
}: {
  p: Policy;
  scope: CharterScope;
  rule?: PolicyRule;
  onChange: (next: Policy) => void;
}) {
  const [branches, setBranches] = useState(rule?.conditions.push_branches.join(", ") ?? "");
  const [targets, setTargets] = useState(rule?.conditions.message_targets.join(", ") ?? "");
  const [paths, setPaths] = useState(rule?.conditions.delete_paths.join(", ") ?? "");
  const [spend, setSpend] = useState(
    rule?.conditions.spend_per_action == null ? "" : String(rule.conditions.spend_per_action),
  );
  const [perHour, setPerHour] = useState(
    rule?.quota.per_hour == null ? "" : String(rule.quota.per_hour),
  );
  const [perDay, setPerDay] = useState(
    rule?.quota.per_day == null ? "" : String(rule.quota.per_day),
  );
  const [checks, setChecks] = useState(rule?.checks.join("\n") ?? "");
  const [unrestricted, setUnrestricted] = useState(rule?.conditions.unrestricted ?? false);

  const conditions = (push: Partial<PolicyRule["conditions"]> = {}) => ({
    unrestricted,
    push_branches: splitList(branches),
    message_targets: splitList(targets),
    delete_paths: splitList(paths),
    spend_per_action: spend.trim() === "" ? null : Number(spend),
    ...push,
  });

  const field = (
    label: string,
    value: string,
    set: (v: string) => void,
    placeholder: string,
    patch: (v: string) => Partial<PolicyRule>,
    disabled = false,
  ) => (
    <label className={`space-y-1 ${disabled ? "opacity-45" : ""}`}>
      <span className="block text-[10px] text-dim">{label}</span>
      <Input
        value={value}
        disabled={disabled}
        onChange={(e) => {
          set(e.target.value);
          onChange(withRule(p, scope, patch(e.target.value)));
        }}
        placeholder={placeholder}
        className="text-[11px]"
      />
    </label>
  );

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-2">
        <Switch
          checked={unrestricted}
          label={tr("不限条件", "No condition limit")}
          onChange={(v) => {
            setUnrestricted(v);
            onChange(withRule(p, scope, { conditions: { ...conditions(), unrestricted: v } }));
          }}
        />
        <span className="text-[11px]">{tr("不限条件", "No condition limit")}</span>
        <span className="text-[10px] text-dim">
          {tr(
            "勾上就真的放开，不再按分支 / 对象 / 路径 / 金额拦截",
            "When on, the grant is no longer gated by branch, target, path or amount",
          )}
        </span>
      </div>
      <div className="grid gap-2 sm:grid-cols-2">
        {field(
          tr("推送只允许这些分支", "Push only to these branches"),
          branches,
          setBranches,
          "main, release/*",
          (v) => ({ conditions: conditions({ push_branches: splitList(v) }) }),
          unrestricted,
        )}
        {field(
          tr("发消息只允许这些对象", "Message only these targets"),
          targets,
          setTargets,
          tr("群名 / 人名", "group / person"),
          (v) => ({ conditions: conditions({ message_targets: splitList(v) }) }),
          unrestricted,
        )}
        {field(
          tr("删除只允许这些路径", "Delete only under these paths"),
          paths,
          setPaths,
          "/tmp/build, target/",
          (v) => ({ conditions: conditions({ delete_paths: splitList(v) }) }),
          unrestricted,
        )}
        {field(
          tr("单次花钱上限（美元）", "Spend cap per action (USD)"),
          spend,
          setSpend,
          "10",
          (v) => ({
            conditions: conditions({
              spend_per_action: v.trim() === "" ? null : Number(v),
            }),
          }),
          unrestricted,
        )}
        {field(tr("每小时最多自动几次", "At most per hour"), perHour, setPerHour, "3", (v) => ({
          quota: {
            per_hour: v.trim() === "" ? null : Number(v),
            per_day: perDay.trim() === "" ? null : Number(perDay),
          },
        }))}
        {field(tr("每天最多自动几次", "At most per day"), perDay, setPerDay, "10", (v) => ({
          quota: {
            per_hour: perHour.trim() === "" ? null : Number(perHour),
            per_day: v.trim() === "" ? null : Number(v),
          },
        }))}
      </div>
      <label className="space-y-1">
        <span className="block text-[10px] text-dim">
          {tr("验证命令，一行一条；核对证据时会跑", "Verification commands, one per line")}
        </span>
        <Textarea
          value={checks}
          onChange={(e) => {
            setChecks(e.target.value);
            onChange(
              withRule(p, scope, {
                checks: e.target.value
                  .split("\n")
                  .map((s) => s.trim())
                  .filter(Boolean),
              }),
            );
          }}
          placeholder="cargo test / bun run check"
          rows={2}
          className="text-[11px]"
        />
      </label>
    </div>
  );
}

function PolicyTable({ policy }: { policy?: Policy }) {
  const name = useSecretaryName();
  const incoming = policy ?? emptyPolicy();
  const [draft, setDraft] = useState<Policy>(incoming);
  const [scopeSel, setScopeSel] = useState("global");
  const [busy, setBusy] = useState(false);
  const [details, setDetails] = useState(false);
  // 撤销 / 保存后让细则表单跟着重挂，别留着旧输入。
  const [rev, setRev] = useState(0);
  const dirtyRef = useRef(false);
  const dirty = JSON.stringify(draft) !== JSON.stringify(incoming);
  dirtyRef.current = dirty;

  // 其他地方（比如助理事件）带来新表时，只在本地没有未保存改动时同步。
  useEffect(() => {
    if (!dirtyRef.current) setDraft(policy ?? emptyPolicy());
  }, [policy]);

  const columns: CharterScope[] = [
    { kind: "global" },
    ...draft.rules.filter((r) => r.scope.kind !== "global").map((r) => r.scope),
  ];
  const scope: CharterScope = columns.find((s) => scopeKey(s) === scopeSel) ?? { kind: "global" };
  const rule = ruleOf(draft, scope);
  const all = [...SAFE_ACTIONS, ...RISKY_ACTIONS];

  const violations: { action: ActionClass; scope: CharterScope }[] = [];
  for (const r of draft.rules) {
    for (const a of all) {
      if (needsCondition(r, a)) violations.push({ action: a, scope: r.scope });
    }
  }

  const setCell = (a: ActionClass, v: PolicyVerdict) => {
    const fallback = inherited(draft, scope, a);
    const next = setCellValue(draft, scope, a, v === fallback ? undefined : v);
    setDraft(next);
  };

  const addProject = (path: string) => {
    const s: CharterScope = { kind: "project", value: path };
    setDraft(withRule(draft, s, { label: path }));
    setScopeSel(scopeKey(s));
  };

  const save = () => {
    const cleaned: Policy = {
      ...draft,
      rules: draft.rules.filter((r) => r.scope.kind === "global" || hasContent(r)),
    };
    setBusy(true);
    saveAssistantPolicy(cleaned)
      .then((saved) => {
        setDraft(saved);
        setRev((n) => n + 1);
        toastOk(tr("授权表已保存", "Permissions saved"));
      })
      .catch(toastError)
      .finally(() => setBusy(false));
  };

  const addWindow = (w: {
    scope: CharterScope;
    actions: ActionClass[];
    until: number;
    note: string;
  }) => {
    setBusy(true);
    addAssistantWindow(w)
      .then(() => toastOk(tr("已开窗口，到点自动收回", "Window opened; it closes itself")))
      .catch(toastError)
      .finally(() => setBusy(false));
  };

  const closeWindow = (id: string) => {
    setBusy(true);
    closeAssistantWindow(id)
      .then(() => toastOk(tr("已收回", "Closed")))
      .catch(toastError)
      .finally(() => setBusy(false));
  };

  return (
    <div className="mt-1 space-y-3">
      <div>
        <div className="text-[13px] font-medium">{tr("授权表", "Permissions")}</div>
        <div className="text-[11px] text-dim">
          {tr(
            `${name}能自己决定什么、什么必须问你`,
            `What ${name} may decide alone and what must come to you`,
          )}
        </div>
      </div>

      <div className="flex flex-wrap items-center gap-1">
        {columns.map((s) => {
          const on = scopeKey(s) === scopeKey(scope);
          return (
            <button
              key={scopeKey(s)}
              type="button"
              onClick={() => setScopeSel(scopeKey(s))}
              title={scopeName(s)}
              className={`rounded-md px-2.5 py-1 text-[11px] ${
                on ? "bg-ink/[0.08] font-medium text-ink" : "text-dim hover:text-ink"
              }`}
            >
              {shortName(s)}
            </button>
          );
        })}
        <AddProject disabled={busy} onAdd={addProject} />
      </div>

      <Card className="overflow-hidden p-0">
        <div className="flex items-center justify-between gap-2 border-b border-edge px-3 py-1.5 text-[10px] tracking-wider text-dim/70">
          <span>{tr("仓库里", "In the repo")}</span>
          <span>{tr("默认自己决定", "Decided alone by default")}</span>
        </div>
        <div className="divide-y divide-edge/60">
          {SAFE_ACTIONS.map((a) => (
            <ActionRow key={a} a={a} scope={scope} p={draft} busy={busy} onSet={setCell} />
          ))}
        </div>
        <div className="flex items-center justify-between gap-2 border-y border-edge bg-ink/[0.018] px-3 py-1.5 text-[10px] tracking-wider text-dim/70">
          <span>{tr("对外、收不回的", "Outward-facing")}</span>
          <span>
            {tr(
              "默认问你；放开要带条件或次数上限",
              "Asked by default; a grant needs a condition or quota",
            )}
          </span>
        </div>
        <div className="divide-y divide-edge/60">
          {RISKY_ACTIONS.map((a) => (
            <ActionRow key={a} a={a} scope={scope} p={draft} busy={busy} onSet={setCell} />
          ))}
        </div>
      </Card>

      <p className="text-[10px] text-dim">
        {tr(
          "项目例外只覆盖你改过的格子，没改的继续跟随默认",
          "A project exception only overrides the cells you changed",
        )}
      </p>

      {violations.length > 0 && (
        <Banner
          kind="error"
          action={
            <div className="flex shrink-0 items-center gap-1">
              <Button
                size="sm"
                variant="ghost"
                onClick={() => {
                  const v = violations[0];
                  const r = ruleOf(draft, v.scope);
                  const c = r?.conditions ?? {
                    unrestricted: false,
                    push_branches: [],
                    message_targets: [],
                    delete_paths: [],
                    spend_per_action: null,
                  };
                  setDraft(
                    withRule(draft, v.scope, {
                      conditions: { ...c, unrestricted: true },
                    }),
                  );
                  setScopeSel(scopeKey(v.scope));
                  setRev((n) => n + 1);
                  setDetails(true);
                }}
              >
                {tr("不限条件", "No limit")}
              </Button>
              <Button
                size="sm"
                onClick={() => {
                  setScopeSel(scopeKey(violations[0].scope));
                  setDetails(true);
                }}
              >
                {tr("去填条件", "Fix")}
              </Button>
            </div>
          }
        >
          {tr(
            `「${violations.map((v) => ACTION_CLASS_LABEL[v.action]).join("」「")}」要放开，至少给它一个条件或次数上限`,
            `A grant for ${violations.map((v) => ACTION_CLASS_LABEL[v.action]).join(", ")} needs at least one condition or quota`,
          )}
        </Banner>
      )}

      <div>
        <button
          type="button"
          onClick={() => setDetails((o) => !o)}
          className="flex w-full items-center gap-1.5 rounded-lg px-2 py-1.5 text-left hover:bg-ink/[0.03]"
        >
          <ChevronRight
            size={11}
            className={`shrink-0 text-dim transition-transform ${details ? "rotate-90" : ""}`}
          />
          <span className="shrink-0 text-[11px] font-medium">
            {tr("条件与验证", "Conditions & checks")} · {shortName(scope)}
          </span>
          <span className="min-w-0 flex-1 truncate text-[10px] text-dim">
            {tr(
              "条件对上才自己动手，对不上就回来问你",
              "A grant only applies when its conditions match",
            )}
          </span>
        </button>
        <Collapse open={details}>
          <div className="mt-2">
            <DetailFields
              key={`${scopeKey(scope)}-${rev}`}
              p={draft}
              scope={scope}
              rule={rule}
              onChange={setDraft}
            />
          </div>
        </Collapse>
      </div>

      <div className="flex items-center justify-end gap-2">
        {dirty && (
          <span className="text-[10px] text-dim">{tr("有未保存的改动", "Unsaved changes")}</span>
        )}
        <Button
          size="sm"
          variant="ghost"
          disabled={busy || !dirty}
          onClick={() => {
            setDraft(incoming);
            setRev((n) => n + 1);
          }}
        >
          {tr("撤销", "Discard")}
        </Button>
        <Button
          size="sm"
          variant="primary"
          disabled={busy || !dirty || violations.length > 0}
          onClick={save}
        >
          {tr("保存", "Save")}
        </Button>
      </div>

      <WindowsBox
        windows={incoming.windows}
        scope={scope}
        busy={busy}
        onOpen={addWindow}
        onClose={closeWindow}
      />
    </div>
  );
}

function WindowsBox({
  windows,
  scope,
  busy,
  onOpen,
  onClose,
}: {
  windows: Policy["windows"];
  scope: CharterScope;
  busy: boolean;
  onOpen: (w: { scope: CharterScope; actions: ActionClass[]; until: number; note: string }) => void;
  onClose: (id: string) => void;
}) {
  const [picked, setPicked] = useState<ActionClass[]>([]);
  const [term, setTerm] = useState("24h");
  const termMeta = WINDOW_TERMS.find((t) => t.id === term) ?? WINDOW_TERMS[1];
  const toggle = (a: ActionClass) =>
    setPicked((cur) => (cur.includes(a) ? cur.filter((x) => x !== a) : [...cur, a]));

  return (
    <Card className="space-y-2 p-2.5">
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-[11px] font-medium">{tr("临时放手", "Temporary window")}</span>
        <span className="text-[10px] text-dim">
          {tr(
            "给「今晚我睡了」这种场景；到期自动收回，不用续期",
            "For “I'm asleep tonight”; closes itself, nothing to renew",
          )}
        </span>
      </div>
      <div className="flex flex-wrap items-center gap-1">
        {RISKY_ACTIONS.map((a) => {
          const on = picked.includes(a);
          return (
            <button
              key={a}
              type="button"
              disabled={busy}
              aria-pressed={on}
              onClick={() => toggle(a)}
              className={`rounded-full px-2 py-0.5 text-[10px] transition-colors ${
                on
                  ? "bg-tone-orange-soft text-tone-orange ring-1 ring-tone-orange/30"
                  : "bg-ink/[0.045] text-dim hover:text-ink"
              }`}
            >
              {ACTION_CLASS_LABEL[a]}
            </button>
          );
        })}
        <span aria-hidden className="mx-1 h-3 w-px bg-edge" />
        <Segmented<string>
          value={term}
          onChange={setTerm}
          options={WINDOW_TERMS.map((t) => ({ id: t.id, label: t.label }))}
        />
        <Button
          size="sm"
          variant="primary"
          disabled={busy || picked.length === 0}
          onClick={() =>
            onOpen({
              scope,
              actions: picked,
              until: termMeta.until(),
              note: "",
            })
          }
        >
          {tr("开窗", "Open")}
        </Button>
        <span className="text-[10px] text-dim">{shortName(scope)}</span>
      </div>
      {windows.length > 0 && (
        <div className="space-y-1 border-t border-edge pt-2">
          {windows.map((w) => (
            <div key={w.id} className="flex flex-wrap items-center gap-2 text-[11px]">
              <Badge tone="orange">{w.actions.map((a) => ACTION_CLASS_LABEL[a]).join("、")}</Badge>
              <span className="text-dim">{scopeName(w.scope)}</span>
              <span className="text-dim">
                {tr("到", "until")} {fullTime(w.until)}
              </span>
              <Button size="sm" variant="ghost" disabled={busy} onClick={() => onClose(w.id)}>
                {tr("收回", "Close")}
              </Button>
            </div>
          ))}
        </div>
      )}
    </Card>
  );
}

function AddProject({ disabled, onAdd }: { disabled: boolean; onAdd: (path: string) => void }) {
  const [open, setOpen] = useState(false);
  const [path, setPath] = useState("");
  if (!open) {
    return (
      <Button size="sm" variant="ghost" disabled={disabled} onClick={() => setOpen(true)}>
        + {tr("项目例外", "Project exception")}
      </Button>
    );
  }
  return (
    <div className="flex flex-wrap items-center gap-1">
      <Input
        value={path}
        onChange={(e) => setPath(e.target.value)}
        placeholder={tr("项目绝对路径", "Absolute project path")}
        mono
        className="w-56 text-[11px]"
      />
      <Button
        size="sm"
        disabled={disabled || !path.trim()}
        onClick={() => {
          onAdd(path.trim());
          setOpen(false);
          setPath("");
        }}
      >
        {tr("加", "Add")}
      </Button>
      <Button size="sm" variant="ghost" onClick={() => setOpen(false)}>
        {tr("取消", "Cancel")}
      </Button>
    </div>
  );
}

function LedgerBox() {
  const [open, setOpen] = useState(false);
  const [rows, setRows] = useState<LedgerEntry[] | null>(null);
  useEffect(() => {
    if (!open || rows) return;
    getAssistantLedger(null, 60).then(setRows).catch(toastError);
  }, [open, rows]);
  return (
    <div className="mt-3">
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        className="flex items-center gap-1 text-[11px] text-dim hover:text-ink"
      >
        <ChevronRight size={11} className={`transition-transform ${open ? "rotate-90" : ""}`} />
        {tr("决策台账", "Decision ledger")}
      </button>
      <Collapse open={open}>
        <div className="mt-2 space-y-1">
          {!rows && <p className="text-[11px] text-dim">{tr("读取中…", "Loading…")}</p>}
          {rows?.length === 0 && (
            <p className="text-[11px] text-dim">{tr("还没有记录。", "No records yet.")}</p>
          )}
          {rows?.map((e) => (
            <div key={e.id} className="flex gap-2 rounded bg-card px-2 py-1 text-[11px]">
              <span className="w-14 shrink-0 text-dim">{fullTime(e.at).slice(11)}</span>
              <Badge>{e.kind}</Badge>
              <span className="shrink-0 text-dim">{e.actor}</span>
              <span className="min-w-0 flex-1 truncate font-mono text-[10px] text-dim">
                {JSON.stringify(e.data)}
              </span>
            </div>
          ))}
        </div>
      </Collapse>
    </div>
  );
}
