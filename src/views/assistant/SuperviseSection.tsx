// 值守面板：请示、授权书、台账、指标。
//
// 放在助理页最上面一块 —— 这是用户与「助理的另一半」唯一的直接接触面。
// 原则同整页：先列要人处理的，健康的状态只占一行数字。

import { ChevronRight } from "lucide-react";
import { useEffect, useState } from "react";
import { Button } from "../../components/ui/Button";
import { Input, Segmented, Textarea } from "../../components/ui/Input";
import { Badge, Card, Collapse, Section } from "../../components/ui/Panel";
import {
  ACTION_CLASS_LABEL,
  type ActionClass,
  type AssistantView,
  answerAssistantEscalation,
  type Charter,
  deleteAssistantCharter,
  type Escalation,
  getAssistantLedger,
  IRREVERSIBLE_ACTIONS,
  type LedgerEntry,
  type SuperviseMode,
  saveAssistantCharter,
  saveAssistantSettings,
} from "../../lib/api";
import { fullTime } from "../../lib/format";
import { useSecretaryName } from "../../lib/secretaryName";
import { toastError, toastOk } from "../../lib/toast";

export function SuperviseSection({ a }: { a: AssistantView }) {
  const name = useSecretaryName();
  const open = (a.escalations ?? []).filter((e) => e.status === "open");
  const obligations = (a.obligations ?? []).filter(
    (o) => o.state === "active" || o.state === "paused",
  );
  const m = a.metrics;
  return (
    <Section
      title={`${name}的权限与汇报`}
      action={
        <Badge tone={a.settings.supervisor?.mode === "assist" ? "green" : "blue"}>
          {a.settings.supervisor?.mode === "assist"
            ? "授权内自决"
            : a.settings.supervisor?.mode === "off"
              ? "已关闭"
              : "只写建议"}
        </Badge>
      }
    >
      {m && (
        <>
          <div className="mb-2 flex items-center gap-2">
            <span className="text-[11px] text-dim">{name}拍板</span>
            <Segmented<SuperviseMode>
              value={a.settings.supervisor?.mode ?? "assist"}
              onChange={(mode) => {
                saveAssistantSettings({
                  ...a.settings,
                  supervisor: { ...a.settings.supervisor, mode },
                }).catch(toastError);
              }}
              options={[
                { id: "assist", label: "授权内自己定" },
                { id: "observe", label: "都先问我" },
                { id: "off", label: "不替我判断" },
              ]}
            />
            <span className="text-[10px] text-dim">
              「都先问我」时{name}带着建议来请示，你点一下就照办
            </span>
          </div>
          <div className="mb-2 flex items-center gap-2">
            <span className="text-[11px] text-dim">定期汇报</span>
            <Segmented<string>
              value={String(a.settings.briefing?.every_minutes ?? 240)}
              onChange={(v) => {
                saveAssistantSettings({
                  ...a.settings,
                  briefing: { every_minutes: Number(v) },
                }).catch(toastError);
              }}
              options={[
                { id: "60", label: "每小时" },
                { id: "240", label: "每 4 小时" },
                { id: "1440", label: "每天" },
                { id: "0", label: "不定期" },
              ]}
            />
            <span className="text-[10px] text-dim">这段时间没事就不发</span>
          </div>
          <div className="mb-3 grid grid-cols-2 gap-2 sm:grid-cols-5">
            <Stat label="今天请示" value={m.escalations_today} />
            <Stat label="今天自决" value={m.directives_today} />
            <Stat
              label="自决率"
              value={m.self_resolved === null ? "—" : `${Math.round(m.self_resolved * 100)}%`}
            />
            <Stat label="未决请示" value={m.open_escalations} />
            <Stat label="在办工单" value={m.open_tickets} />
          </div>
        </>
      )}

      {open.length === 0 ? (
        <p className="mb-3 text-[12px] text-dim">
          没有等你拍板的事。工单的汇报先由值守消化，能自决的不会来打扰你。
        </p>
      ) : (
        <div className="mb-3 space-y-2">
          {open.map((e) => (
            <EscalationCard key={e.id} e={e} />
          ))}
        </div>
      )}

      {obligations.length > 0 && (
        <div className="mb-3">
          <div className="mb-1 text-[11px] text-dim">长期事项</div>
          <div className="space-y-1">
            {obligations.map((o) => (
              <div
                key={o.id}
                className="flex items-center gap-2 rounded bg-card px-2 py-1 text-[11px]"
              >
                <Badge>{o.state === "paused" ? "暂停" : "进行中"}</Badge>
                <span className="min-w-0 flex-1 truncate" title={o.text}>
                  {o.text}
                </span>
              </div>
            ))}
          </div>
        </div>
      )}

      <Charters list={a.charters ?? []} />
      <LedgerBox />
    </Section>
  );
}

function Stat({ label, value }: { label: string; value: number | string }) {
  return (
    <div className="rounded-lg bg-card px-3 py-2">
      <div className="text-[16px] font-semibold tabular-nums">{value}</div>
      <div className="text-[10px] text-dim">{label}</div>
    </div>
  );
}

function remaining(ms: number): string {
  const left = ms - Date.now();
  if (left <= 0) return "已过期";
  const min = Math.ceil(left / 60_000);
  if (min < 60) return `${min} 分钟后搁置`;
  return `${Math.ceil(min / 60)} 小时后搁置`;
}

function EscalationCard({ e }: { e: Escalation }) {
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const send = (choice: string | null) => {
    const said = text.trim();
    if (!choice && !said) return;
    setBusy(true);
    answerAssistantEscalation(e.id, choice, said || null)
      .then(() => {
        setText("");
        toastOk("已经把你的批示送进工单");
      })
      .catch(toastError)
      .finally(() => setBusy(false));
  };
  return (
    <Card className="space-y-2">
      <div className="flex flex-wrap items-center gap-2">
        <Badge tone="orange">等你拍板</Badge>
        <span className="text-[13px] font-medium">{e.ticket_label}</span>
        <span className="ml-auto text-[11px] text-dim">{remaining(e.expires_at)}</span>
      </div>
      <p className="whitespace-pre-wrap text-[12px]">
        <span className="text-dim">发生了什么：</span>
        {e.brief.situation}
      </p>
      <p className="whitespace-pre-wrap text-[12px]">
        <span className="text-dim">我的建议：</span>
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
              {o.risky && <span className="ml-1 text-[10px] opacity-70">不可逆</span>}
            </Button>
          ))}
        </div>
      )}
      <p className="text-[11px] text-dim">你不管的话：{e.brief.if_silent}</p>
      <div className="flex items-start gap-2">
        <Textarea
          value={text}
          onChange={(ev) => setText(ev.target.value)}
          placeholder="或者直接说你的决定…"
          rows={2}
          className="flex-1"
        />
        <Button size="sm" disabled={busy || !text.trim()} onClick={() => send(null)}>
          按我说的办
        </Button>
      </div>
      {e.brief.refs.length > 0 && (
        <p className="text-[10px] text-dim">依据：{e.brief.refs.join(" · ")}</p>
      )}
    </Card>
  );
}

function Charters({ list }: { list: Charter[] }) {
  const name = useSecretaryName();
  const [open, setOpen] = useState(false);
  return (
    <div className="mt-1">
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        className="flex items-center gap-1 text-[11px] text-dim hover:text-ink"
      >
        <ChevronRight size={11} className={`transition-transform ${open ? "rotate-90" : ""}`} />
        授权书
        <span className="opacity-70">
          {name}能自己决定什么、什么必须问你（发消息、推送也能限期授权）
        </span>
      </button>
      <Collapse open={open}>
        <div className="mt-2 space-y-2">
          {list.map((c) => (
            <CharterCard key={c.id} c={c} />
          ))}
          <AddCharter />
        </div>
      </Collapse>
    </div>
  );
}

const DEFAULT_MAY: ActionClass[] = ["inspect", "run_checks", "edit_code", "retry", "adjust_plan"];

function scopeLabel(c: Charter): string {
  if (c.scope.kind === "global") return "所有项目";
  if (c.scope.kind === "project") return c.scope.value;
  return `来源 ${c.scope.value}`;
}

/** 授权不可逆动作时可选的期限。到点自动收回，只剩默认那几类。 */
const GRANT_TERMS: { id: string; label: string; ms: number }[] = [
  { id: "1d", label: "1 天", ms: 24 * 3600_000 },
  { id: "7d", label: "7 天", ms: 7 * 24 * 3600_000 },
  { id: "30d", label: "30 天", ms: 30 * 24 * 3600_000 },
];

function CharterCard({ c }: { c: Charter }) {
  const name = useSecretaryName();
  const [draft, setDraft] = useState<Charter>(c);
  const [checksText, setChecksText] = useState(c.checks.join("\n"));
  const [term, setTerm] = useState("7d");
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    setDraft(c);
    setChecksText(c.checks.join("\n"));
  }, [c]);
  const toggle = (a: ActionClass) => {
    const has = draft.may.includes(a);
    setDraft({
      ...draft,
      may: has ? draft.may.filter((x) => x !== a) : [...draft.may, a],
      // 勾上 = 不再必须请示；取消不可逆那几类 = 放回「必须请示」，免得留个空档。
      must_ask: has
        ? IRREVERSIBLE_ACTIONS.includes(a) && !draft.must_ask.includes(a)
          ? [...draft.must_ask, a]
          : draft.must_ask
        : draft.must_ask.filter((x) => x !== a),
    });
  };
  const checks = checksText
    .split("\n")
    .map((s) => s.trim())
    .filter(Boolean);
  // 勾了不可逆动作：这份授权书就是「你亲手给的」，必须带期限。
  const grantsRisky = draft.may.some((a) => IRREVERSIBLE_ACTIONS.includes(a));
  const hadRisky = c.may.some((a) => IRREVERSIBLE_ACTIONS.includes(a));
  const needsTerm = grantsRisky && (!hadRisky || !c.expires_at || c.expires_at < Date.now());
  const dirty =
    JSON.stringify(draft.may) !== JSON.stringify(c.may) ||
    JSON.stringify(checks) !== JSON.stringify(c.checks);
  const save = () => {
    setBusy(true);
    const ms = GRANT_TERMS.find((t) => t.id === term)?.ms ?? GRANT_TERMS[1].ms;
    const next: Charter = {
      ...draft,
      checks,
      granted: grantsRisky ? "user" : draft.granted,
      expires_at: grantsRisky
        ? needsTerm
          ? Date.now() + ms
          : draft.expires_at
        : draft.granted === "user"
          ? draft.expires_at
          : null,
    };
    saveAssistantCharter(next)
      .then(() =>
        toastOk(
          grantsRisky ? `已授权，到 ${fullTime(next.expires_at ?? 0)} 自动收回` : "授权书已保存",
        ),
      )
      .catch(toastError)
      .finally(() => setBusy(false));
  };
  const remove = () => {
    setBusy(true);
    deleteAssistantCharter(c.id)
      .then(() => toastOk("已删除这份授权书"))
      .catch(toastError)
      .finally(() => setBusy(false));
  };
  const renew = () => {
    const ms = GRANT_TERMS.find((t) => t.id === term)?.ms ?? GRANT_TERMS[1].ms;
    setBusy(true);
    saveAssistantCharter({ ...c, expires_at: Date.now() + ms })
      .then(() => toastOk("已续期"))
      .catch(toastError)
      .finally(() => setBusy(false));
  };
  const expired = !!c.expires_at && c.expires_at < Date.now();
  const all = Object.keys(ACTION_CLASS_LABEL) as ActionClass[];
  const safe = all.filter((a) => !IRREVERSIBLE_ACTIONS.includes(a));
  const risky = all.filter((a) => IRREVERSIBLE_ACTIONS.includes(a));
  const chip = (a: ActionClass, tone: "blue" | "orange") => {
    const on = draft.may.includes(a);
    return (
      <button
        key={a}
        type="button"
        aria-pressed={on}
        onClick={() => toggle(a)}
        className={`carter-press rounded-full px-2 py-0.5 text-[11px] transition-colors ${
          on
            ? tone === "orange"
              ? "bg-tone-orange/15 text-tone-orange ring-1 ring-tone-orange/30"
              : "bg-tone-blue/12 text-tone-blue ring-1 ring-tone-blue/25"
            : "bg-ink/[0.045] text-dim hover:text-ink"
        }`}
      >
        {ACTION_CLASS_LABEL[a]}
      </button>
    );
  };
  return (
    <Card className="space-y-3">
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-[13px] font-medium">{c.name}</span>
        <Badge>{scopeLabel(c)}</Badge>
        <Badge tone={c.granted === "user" ? "blue" : undefined}>
          {c.granted === "user" ? "你授予的" : "默认"}
        </Badge>
        {c.expires_at && (
          <Badge tone={expired ? "orange" : undefined}>
            {expired ? "已过期" : `到 ${fullTime(c.expires_at)}`}
          </Badge>
        )}
        <span className="ml-auto flex gap-1">
          {c.expires_at && (
            <Button size="sm" variant="ghost" disabled={busy} onClick={renew}>
              续期
            </Button>
          )}
          <Button size="sm" variant="ghost" disabled={busy} onClick={remove}>
            删除
          </Button>
          <Button size="sm" variant="primary" disabled={busy || !dirty} onClick={save}>
            保存
          </Button>
        </span>
      </div>
      <div>
        <div className="mb-1.5 text-[11px] text-dim">仓库里能自己做的</div>
        <div className="flex flex-wrap gap-1.5">{safe.map((a) => chip(a, "blue"))}</div>
      </div>
      <div>
        <div className="mb-1.5 text-[11px] text-dim">
          对外、收不回的 —— 默认每次都问你；勾上就是你授权它在期限内自己做
        </div>
        <div className="flex flex-wrap gap-1.5">{risky.map((a) => chip(a, "orange"))}</div>
        {(needsTerm || c.expires_at) && (
          <div className="mt-2 flex items-center gap-2">
            <span className="text-[11px] text-dim">{needsTerm ? "授权多久" : "续期多久"}</span>
            <Segmented<string>
              value={term}
              onChange={setTerm}
              options={GRANT_TERMS.map((t) => ({ id: t.id, label: t.label }))}
            />
            <span className="text-[10px] text-dim">到期自动收回，记录都在台账里</span>
          </div>
        )}
      </div>
      <Input
        value={checksText}
        onChange={(e) => setChecksText(e.target.value)}
        placeholder={`验证命令，一行一条（如 cargo test / bun run check）；${name}核对证据时会跑`}
        mono
        className="text-[11px]"
      />
    </Card>
  );
}

function AddCharter() {
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("");
  const [path, setPath] = useState("");
  const [busy, setBusy] = useState(false);
  const add = () => {
    const scope: Charter["scope"] = path.trim()
      ? { kind: "project", value: path.trim() }
      : { kind: "global" };
    setBusy(true);
    saveAssistantCharter({
      id: "",
      name: name.trim() || "新授权书",
      scope,
      may: DEFAULT_MAY,
      must_ask: IRREVERSIBLE_ACTIONS,
      checks: [],
      notify: "immediate",
      granted: "default",
      expires_at: null,
      note: "",
    })
      .then(() => {
        setOpen(false);
        setName("");
        setPath("");
        toastOk("已新建授权书");
      })
      .catch(toastError)
      .finally(() => setBusy(false));
  };
  if (!open) {
    return (
      <Button size="sm" variant="ghost" onClick={() => setOpen(true)}>
        + 新建授权书
      </Button>
    );
  }
  return (
    <Card className="space-y-2">
      <Input
        value={name}
        onChange={(e) => setName(e.target.value)}
        placeholder="名字，如「这个仓库的日常维护」"
      />
      <Input
        value={path}
        onChange={(e) => setPath(e.target.value)}
        placeholder="项目绝对路径（留空 = 所有项目）"
        mono
      />
      <div className="flex gap-2">
        <Button size="sm" disabled={busy} onClick={add}>
          新建
        </Button>
        <Button size="sm" variant="ghost" onClick={() => setOpen(false)}>
          取消
        </Button>
      </div>
    </Card>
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
        决策台账
      </button>
      <Collapse open={open}>
        <div className="mt-2 space-y-1">
          {!rows && <p className="text-[11px] text-dim">读取中…</p>}
          {rows?.length === 0 && <p className="text-[11px] text-dim">还没有记录。</p>}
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
