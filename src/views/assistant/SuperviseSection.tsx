// 值守配置：拍板模式、汇报节奏、授权书、台账。
//
// 整块默认折起来。它不是日常要看的东西 —— 日常只有「有没有事等我」和「它在盯什么」。
// 头一行把当前口径说完（授权内自己定 · 每 4 小时汇报 · 授权书与台账），要改才展开。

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
import { tr } from "../../lib/i18nContext";
import { useSecretaryName } from "../../lib/secretaryName";
import { toastError, toastOk } from "../../lib/toast";

export function SuperviseSection({ a }: { a: AssistantView }) {
  const name = useSecretaryName();
  const [open, setOpen] = useState(false);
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
          {modeLabel} · {briefLabel} · {tr("授权书与台账", "charters and ledger")}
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

          <Charters list={a.charters ?? []} />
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
        {tr("授权书", "Charters")}
        <span className="opacity-70">
          {tr(
            `${name}能自己决定什么、什么必须问你（发消息、推送也能限期授权）`,
            `What ${name} may decide alone and what must come to you (messages and pushes can be granted for a limited time too)`,
          )}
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
  if (c.scope.kind === "global") return tr("所有项目", "All projects");
  if (c.scope.kind === "project") return c.scope.value;
  return tr(`来源 ${c.scope.value}`, `Source ${c.scope.value}`);
}

/** 授权不可逆动作时可选的期限。到点自动收回，只剩默认那几类。 */
const GRANT_TERMS: { id: string; label: string; ms: number }[] = [
  { id: "1d", label: tr("1 天", "1 day"), ms: 24 * 3600_000 },
  { id: "7d", label: tr("7 天", "7 days"), ms: 7 * 24 * 3600_000 },
  { id: "30d", label: tr("30 天", "30 days"), ms: 30 * 24 * 3600_000 },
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
          grantsRisky
            ? tr(
                `已授权，到 ${fullTime(next.expires_at ?? 0)} 自动收回`,
                `Granted until ${fullTime(next.expires_at ?? 0)}, then revoked`,
              )
            : tr("授权书已保存", "Charter saved"),
        ),
      )
      .catch(toastError)
      .finally(() => setBusy(false));
  };
  const remove = () => {
    setBusy(true);
    deleteAssistantCharter(c.id)
      .then(() => toastOk(tr("已删除这份授权书", "Charter deleted")))
      .catch(toastError)
      .finally(() => setBusy(false));
  };
  const renew = () => {
    const ms = GRANT_TERMS.find((t) => t.id === term)?.ms ?? GRANT_TERMS[1].ms;
    setBusy(true);
    saveAssistantCharter({ ...c, expires_at: Date.now() + ms })
      .then(() => toastOk(tr("已续期", "Renewed")))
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
          {c.granted === "user" ? tr("你授予的", "Granted by you") : tr("默认", "Default")}
        </Badge>
        {c.expires_at && (
          <Badge tone={expired ? "orange" : undefined}>
            {expired
              ? tr("已过期", "Expired")
              : tr(`到 ${fullTime(c.expires_at)}`, `Until ${fullTime(c.expires_at)}`)}
          </Badge>
        )}
        <span className="ml-auto flex gap-1">
          {c.expires_at && (
            <Button size="sm" variant="ghost" disabled={busy} onClick={renew}>
              {tr("续期", "Renew")}
            </Button>
          )}
          <Button size="sm" variant="ghost" disabled={busy} onClick={remove}>
            {tr("删除", "Delete")}
          </Button>
          <Button size="sm" variant="primary" disabled={busy || !dirty} onClick={save}>
            {tr("保存", "Save")}
          </Button>
        </span>
      </div>
      <div>
        <div className="mb-1.5 text-[11px] text-dim">
          {tr("仓库里能自己做的", "It may do in the repo on its own")}
        </div>
        <div className="flex flex-wrap gap-1.5">{safe.map((a) => chip(a, "blue"))}</div>
      </div>
      <div>
        <div className="mb-1.5 text-[11px] text-dim">
          {tr(
            "对外、收不回的 —— 默认每次都问你；勾上就是你授权它在期限内自己做",
            "Outward-facing and irreversible — asked every time by default; ticking grants it for the term",
          )}
        </div>
        <div className="flex flex-wrap gap-1.5">{risky.map((a) => chip(a, "orange"))}</div>
        {(needsTerm || c.expires_at) && (
          <div className="mt-2 flex items-center gap-2">
            <span className="text-[11px] text-dim">
              {needsTerm ? tr("授权多久", "Grant for") : tr("续期多久", "Renew for")}
            </span>
            <Segmented<string>
              value={term}
              onChange={setTerm}
              options={GRANT_TERMS.map((t) => ({ id: t.id, label: t.label }))}
            />
            <span className="text-[10px] text-dim">
              {tr(
                "到期自动收回，记录都在台账里",
                "Revoked automatically at the end; all in the ledger",
              )}
            </span>
          </div>
        )}
      </div>
      <Input
        value={checksText}
        onChange={(e) => setChecksText(e.target.value)}
        placeholder={tr(
          `验证命令，一行一条（如 cargo test / bun run check）；${name}核对证据时会跑`,
          `Verification commands, one per line (e.g. cargo test); ${name} runs them when checking evidence`,
        )}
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
      name: name.trim() || tr("新授权书", "New charter"),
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
        toastOk(tr("已新建授权书", "Charter created"));
      })
      .catch(toastError)
      .finally(() => setBusy(false));
  };
  if (!open) {
    return (
      <Button size="sm" variant="ghost" onClick={() => setOpen(true)}>
        + {tr("新建授权书", "New charter")}
      </Button>
    );
  }
  return (
    <Card className="space-y-2">
      <Input
        value={name}
        onChange={(e) => setName(e.target.value)}
        placeholder={tr(
          "名字，如「这个仓库的日常维护」",
          "Name, e.g. “routine upkeep of this repo”",
        )}
      />
      <Input
        value={path}
        onChange={(e) => setPath(e.target.value)}
        placeholder={tr(
          "项目绝对路径（留空 = 所有项目）",
          "Absolute project path (empty = all projects)",
        )}
        mono
      />
      <div className="flex gap-2">
        <Button size="sm" disabled={busy} onClick={add}>
          {tr("新建", "Create")}
        </Button>
        <Button size="sm" variant="ghost" onClick={() => setOpen(false)}>
          {tr("取消", "Cancel")}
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
