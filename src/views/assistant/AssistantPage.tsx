// 常驻助理面板。
//
// 这一页回答三件事，顺序就是它们的轻重：
//
//   1. 有没有事等我 —— 等你拍板的请示、观察模式下「本来会接」的、连续失败的观察源。
//      没有就整块不出现。
//   2. 它在盯什么、按什么规矩接活、能自己决定什么 —— 这些是配置，已经挪到
//      「设置 → 助理」。这页不再重复它们，只留一个入口。
//   3. 它最近做了什么 —— 观察记录与已结束的工单。
//
// 长期记忆不在这里：它已经是所有会话共用的一份数据，管理入口在「设置 → 记忆」。
// 数据整份来自 store 里的 `assistant`，这页不自己存副本。

import {
  Brain,
  ChevronRight,
  CircleAlert,
  Eye,
  ListChecks,
  MessageSquare,
  Pause,
  Pencil,
  Play,
  Radar,
  SlidersHorizontal,
  Square,
} from "lucide-react";
import { useEffect, useState } from "react";
import { Button, IconButton } from "../../components/ui/Button";
import { Badge, Banner, Card, ConfirmDialog, Loading, Section } from "../../components/ui/Panel";
import {
  type AssistantDecision,
  type AssistantSettings,
  type AssistantTicket,
  type AssistantView,
  assistantTicketAction,
  saveAssistantSettings,
} from "../../lib/api";
import { VERDICT_LABEL, verdictTone } from "../../lib/decisionUi";
import { fullTime, relTime } from "../../lib/format";
import { tr } from "../../lib/i18nContext";
import { useSecretaryName } from "../../lib/secretaryName";
import {
  openAssistantDesk,
  openSecretaryChat,
  openTicketBoard,
  refreshAssistant,
} from "../../lib/sessionOps";
import { openSettings } from "../../lib/settingsTab";
import {
  TICKET_ACTIVE,
  TICKET_NEEDS_PERSON,
  TICKET_STATUS_LABEL,
  TICKET_STATUS_TONE,
  ticketLive,
} from "../../lib/ticketUi";
import { toastError, toastOk } from "../../lib/toast";
import { useStore } from "../../store";
import { Disclosure, FAILURES_TO_SHOW } from "./bits";
import { DecisionActions } from "./DecisionActions";
import { EscalationCard } from "./SuperviseSection";

// ---------------------------------------------------------------------------
// 词表
// ---------------------------------------------------------------------------

// 状态怎么说不在这里写：侧栏、对话头部与这页要画同一套话，词表在
// `lib/ticketUi.ts`。这里只留这页独有的判定（哪些算「等你处理」、哪些贴在
// 进行中那一节），它们从共享词表里取。
const NEEDS_PERSON = TICKET_NEEDS_PERSON;
const ACTIVE = TICKET_ACTIVE;

/** 与后端 `source::FAILURES_TO_SHOW` 一致。 */

// ---------------------------------------------------------------------------
// 页面
// ---------------------------------------------------------------------------

export function AssistantPage() {
  const a = useStore((s) => s.assistant);
  const name = useSecretaryName();

  // 打开面板时拉一次：事件只在变化时来，界面刚挂上时不一定有最新的。
  useEffect(() => {
    void refreshAssistant();
  }, []);

  if (!a) {
    return (
      <div className="min-h-0 flex-1 overflow-y-auto">
        <div className="mx-auto max-w-3xl px-6 py-6">
          <Loading />
        </div>
      </div>
    );
  }

  const approvals = a.decisions.filter(
    (d) => d.verdict === "would_accept" && !d.ticket_id && !d.dismissed,
  );
  const broken = a.sources.filter((s) => s.enabled && s.state.failures >= FAILURES_TO_SHOW);
  const open = (a.escalations ?? []).filter((e) => e.status === "open");
  const ended = a.tickets
    .filter((t) => !NEEDS_PERSON.includes(t.status) && !ACTIVE.includes(t.status))
    .sort((x, y) => y.updated_at - x.updated_at);
  const needsYou = open.length + approvals.length + broken.length;

  return (
    <div className="min-h-0 flex-1 overflow-y-auto">
      <div className="mx-auto max-w-3xl px-6 py-6">
        <Header settings={a.settings} />

        <FirstRun
          hasSources={a.sources.length > 0}
          hasRules={a.settings.rules.some((r) => r.enabled)}
        />

        {/* 先列要人处理的：有就放最上面，没有就整块不出现。 */}
        {needsYou > 0 && (
          <Section title={tr("需要你处理", "Needs you")}>
            <div className="space-y-2">
              {broken.map((s) => (
                <Banner key={s.id} kind="error">
                  {tr(
                    `观察源「${s.name}」连续 ${s.state.failures} 次检查失败：${s.state.last_error}`,
                    `Source "${s.name}" failed ${s.state.failures} checks in a row: ${s.state.last_error}`,
                  )}
                </Banner>
              ))}
              {open.map((e) => (
                <EscalationCard key={e.id} e={e} />
              ))}
              {approvals.map((d) => (
                <ApprovalCard key={d.id} d={d} />
              ))}
            </div>
          </Section>
        )}

        <AtAGlance metrics={a.metrics} name={name} />

        <Section title={tr("配置", "Setup")}>
          <Card className="flex items-center gap-3">
            <span className="flex size-8 shrink-0 items-center justify-center rounded-lg bg-ink/[0.045] text-dim">
              <SlidersHorizontal size={15} />
            </span>
            <div className="min-w-0 flex-1">
              <div className="text-[12px] font-medium">
                {tr("观察源、接单规则、授权表", "Sources, rules, permissions")}
              </div>
              <div className="text-[11px] text-dim">
                {tr(
                  "这些是偶尔才改的，已经挪到设置里的「助理」",
                  "Rarely changed — now under Settings → Assistant",
                )}
              </div>
            </div>
            <Button size="sm" onClick={() => openSettings("assistant")}>
              {tr("打开设置", "Open settings")}
            </Button>
          </Card>
        </Section>
        <MemoryLink name={name} count={(a.memories ?? []).length} />
        <HistorySection decisions={a.decisions} ended={ended} />
      </div>
    </div>
  );
}

// ---------------------------------------------------------------------------
// 顶栏：身份、说话、暂停
// ---------------------------------------------------------------------------

function Header({ settings }: { settings: AssistantSettings }) {
  const [busy, setBusy] = useState(false);
  const name = useSecretaryName();
  const [renaming, setRenaming] = useState(false);
  const [draft, setDraft] = useState(name);
  const save = (patch: Partial<AssistantSettings>) => {
    setBusy(true);
    saveAssistantSettings({ ...settings, ...patch })
      .catch(toastError)
      .finally(() => setBusy(false));
  };
  return (
    <div className="mb-5 flex items-start gap-3">
      <span className="mt-0.5 flex size-9 shrink-0 items-center justify-center rounded-xl bg-tone-blue/10 text-tone-blue">
        <Radar size={18} />
      </span>
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-2">
          {renaming ? (
            <input
              autoFocus
              value={draft}
              maxLength={12}
              aria-label={tr("助理的名字", "The assistant name")}
              onChange={(e) => setDraft(e.target.value)}
              onBlur={() => {
                setRenaming(false);
                const next = draft.trim();
                if (next && next !== name) save({ name: next });
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") e.currentTarget.blur();
                if (e.key === "Escape") {
                  setDraft(name);
                  setRenaming(false);
                }
              }}
              className="carter-field w-40 rounded-md border border-edge-strong bg-elevated px-1.5 py-0.5 text-[17px] font-semibold tracking-tight outline-none"
            />
          ) : (
            <button
              type="button"
              title={tr("给你的助理改个名字", "Give your assistant a new name")}
              onClick={() => {
                setDraft(name);
                setRenaming(true);
              }}
              className="group/name -ml-1 flex items-center gap-1.5 rounded-md px-1 py-0.5 hover:bg-ink/[0.045]"
            >
              <h1 className="text-[17px] font-semibold tracking-tight">{name}</h1>
              <Pencil
                size={12}
                className="text-dim opacity-0 transition-opacity group-hover/name:opacity-100"
              />
            </button>
          )}
          <span className="text-[12px] text-dim">{tr("你的助理", "Your assistant")}</span>
          {settings.paused ? (
            <Badge tone="orange">{tr("已暂停", "Paused")}</Badge>
          ) : (
            <span className="flex items-center gap-1 text-[11px] text-dim">
              <span className="size-1.5 rounded-full bg-tone-green" />
              {tr("在值守", "On duty")}
            </span>
          )}
        </div>
        <div className="mt-0.5 text-[12px] leading-relaxed text-dim">
          {tr(
            `${name}盯着你交代的几件事，够得上规矩的自己去办，其余的来问你。点名字可以改名。`,
            `${name} watches the things you hand over, handles what the rules allow, and asks you about the rest. Click the name to rename.`,
          )}
        </div>
      </div>
      <div className="flex shrink-0 items-center gap-1.5 pt-0.5">
        <IconButton
          title={
            settings.paused
              ? tr(`恢复${name}`, `Resume ${name}`)
              : tr(
                  `暂停${name}（观察照跑，不再接新活）`,
                  `Pause ${name} (watching continues, no new work)`,
                )
          }
          disabled={busy}
          onClick={() => save({ paused: !settings.paused })}
        >
          {settings.paused ? <Play size={13} /> : <Pause size={13} />}
        </IconButton>
        <Button size="sm" variant="primary" onClick={() => void openSecretaryChat()}>
          <MessageSquare size={12} />
          {tr(`和${name}说话`, `Talk to ${name}`)}
        </Button>
      </div>
    </div>
  );
}

/** 今天做了什么：一行数字，不占一块版面。 */
function AtAGlance({ metrics, name }: { metrics?: AssistantView["metrics"]; name: string }) {
  if (!metrics) return null;
  const rate =
    metrics.self_resolved === null ? null : `${Math.round(metrics.self_resolved * 100)}%`;
  return (
    <div className="mb-6 flex flex-wrap items-center gap-x-3 gap-y-1 rounded-lg bg-card px-3 py-2 text-[11px] text-dim">
      <span>
        {tr("今天请示", "Asked today")}{" "}
        <strong className="font-medium tabular-nums text-ink">{metrics.escalations_today}</strong>
      </span>
      <span className="text-dim/40">·</span>
      <span>
        {tr("自决", "Self-decided")}{" "}
        <strong className="font-medium tabular-nums text-ink">{metrics.directives_today}</strong>
      </span>
      {rate && (
        <>
          <span className="text-dim/40">·</span>
          <span>
            {tr("自决率", "Self-decided rate")}{" "}
            <strong className="font-medium tabular-nums text-ink">{rate}</strong>
          </span>
        </>
      )}
      <span className="text-dim/40">·</span>
      <span>
        {tr("在办", "Open tickets")}{" "}
        <strong className="font-medium tabular-nums text-ink">{metrics.open_tickets}</strong>
      </span>
      <button
        type="button"
        className="ml-auto shrink-0 rounded px-1 text-ink underline decoration-edge-strong underline-offset-2 hover:decoration-ink"
        onClick={() => void openAssistantDesk()}
      >
        {tr(`看${name}在做什么`, `Watch ${name} work`)}
      </button>
    </div>
  );
}

/** 长期记忆在全局设置里管；这里只留一个入口，不再把一整面墙塞进助理页。 */
function MemoryLink({ name, count }: { name: string; count: number }) {
  return (
    <button
      type="button"
      onClick={() => openSettings("memory")}
      className="carter-press mb-6 flex w-full items-center gap-2 rounded-lg bg-card px-3 py-2 text-left"
    >
      <span className="flex size-6 shrink-0 items-center justify-center rounded-md bg-tone-violet-soft text-tone-violet">
        <Brain size={13} />
      </span>
      <span className="min-w-0 flex-1 text-[12px] text-dim">
        <span className="text-ink">{tr("长期记忆", "Long-term memory")}</span>
        {count > 0
          ? tr(` · 已记下 ${count} 条`, ` · ${count} saved`)
          : tr(" · 还没有", " · none yet")}
        {tr(
          `。${name}和你、工单之间攒下的偏好与坑，所有会话共用。`,
          `. Preferences and pitfalls {name} gathers with you and the tickets, shared by every chat.`,
        )}
      </span>
      <ChevronRight size={13} className="shrink-0 text-dim" />
    </button>
  );
}

/** 什么都还没配时的引导。配齐之后不再出现。 */
function FirstRun({ hasSources, hasRules }: { hasSources: boolean; hasRules: boolean }) {
  if (hasSources && hasRules) return null;
  return (
    <Banner kind="info">
      <div className="space-y-1">
        <div className="font-medium text-ink">
          {tr("三步让它开始干活", "Three steps to put it to work")}
        </div>
        <div className={hasSources ? "line-through opacity-60" : ""}>
          {tr(
            "1. 加一个观察源：一条每行输出一件事的命令，比如钉钉重要消息、GitHub 通知、主干 CI。",
            "1. Add a source: a command that prints one item per line, e.g. important DingTalk messages, GitHub notifications, main-branch CI.",
          )}
        </div>
        <div className={hasRules ? "line-through opacity-60" : ""}>
          {tr(
            "2. 写一条接单规则：用一句话说清什么样的事可以替你做。",
            "2. Write an acceptance rule: one sentence on what it may do for you.",
          )}
        </div>
        <div>
          {tr(
            "3. 先在「都先问我」下跑几天，看它判的「本来会接」对不对，再让它自己定。",
            "3. Run it in “Ask me first” mode for a few days, check its “would accept” calls, then let it decide.",
          )}
        </div>
      </div>
    </Banner>
  );
}

// ---------------------------------------------------------------------------
// 工单
// ---------------------------------------------------------------------------

function TicketCard({ t }: { t: AssistantTicket }) {
  const [busy, setBusy] = useState(false);
  const [confirmStop, setConfirmStop] = useState(false);

  const act = (action: Parameters<typeof assistantTicketAction>[1], ok?: string) => {
    setBusy(true);
    assistantTicketAction(t.id, action)
      .then(() => {
        if (ok) toastOk(ok);
      })
      .catch(toastError)
      .finally(() => setBusy(false));
  };

  const live = ticketLive(t.status);

  return (
    <Card className="space-y-2">
      <div className="flex items-center gap-2">
        <ListChecks size={13} className="shrink-0 text-dim" />
        <span className="mono shrink-0 text-xs text-dim">#{t.number}</span>
        <span className="truncate text-sm font-medium text-ink" title={t.title}>
          {t.title}
        </span>
        <Badge tone={TICKET_STATUS_TONE[t.status]}>{TICKET_STATUS_LABEL[t.status]}</Badge>
        {t.pending.length > 0 && t.status !== "queued" && (
          <Badge title={tr("等着送进执行会话的消息", "Messages waiting for the execution chat")}>
            {tr(`${t.pending.length} 条待送`, `${t.pending.length} pending`)}
          </Badge>
        )}
        <span className="ml-auto flex shrink-0 items-center gap-1">
          {/* 老板不直接指挥工单：只能在工作台看来龙去脉；紧急时可以叫停（这是老板的刹车）。 */}
          <IconButton
            title={tr("在工单列表里看这张工单", "Open this ticket in the list")}
            onClick={() => void openTicketBoard(t.id)}
          >
            <MessageSquare size={12} />
          </IconButton>
          {live && (
            <IconButton
              title={tr("叫停", "Stop")}
              disabled={busy}
              onClick={() => setConfirmStop(true)}
            >
              <Square size={12} />
            </IconButton>
          )}
        </span>
      </div>

      {t.question && (
        <div className="rounded-md bg-tone-violet-soft px-3 py-2 text-xs leading-relaxed text-ink">
          {t.question}
        </div>
      )}
      {t.summary && (
        <div className="whitespace-pre-wrap text-xs leading-relaxed text-ink/80">{t.summary}</div>
      )}
      {t.status === "waiting" && t.wait && (
        <div className="rounded-md bg-ink/5 px-3 py-2 text-xs leading-relaxed text-ink/80">
          {tr("在等：", "Waiting for: ")}
          {t.wait.note}
          {t.wait.keywords.length > 0 && (
            <span className="text-dim">
              {tr(
                `（认「${t.wait.keywords.join("」「")}」）`,
                `(matches "${t.wait.keywords.join('", "')}")`,
              )}
            </span>
          )}
          <span className="text-dim">
            {tr(` · 最晚 ${fullTime(t.wait.until)}`, ` · by ${fullTime(t.wait.until)}`)}
          </span>
          {t.wait.probe && (
            <div className="mono mt-1 truncate text-[11px] text-dim" title={t.wait.probe}>
              ⌖ {t.wait.probe}
              {t.wait.probe_state?.last_error && (
                <span className="text-[var(--danger)]">
                  {tr(
                    ` · 上次失败：${t.wait.probe_state.last_error}`,
                    ` · last failure: ${t.wait.probe_state.last_error}`,
                  )}
                </span>
              )}
            </div>
          )}
        </div>
      )}

      <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-dim">
        {t.rule ? <span>{tr(`规则「${t.rule}」`, `Rule "${t.rule}"`)}</span> : null}
        <span>{tr(`来源「${t.source_name}」`, `Source "${t.source_name}"`)}</span>
        <span title={fullTime(t.updated_at)}>{relTime(t.updated_at)}</span>
        <span className="mono truncate">{t.cwd}</span>
      </div>

      <Disclosure title={tr("任务与事件", "Task and events")}>
        <div className="space-y-2 pt-1 text-[11px] leading-relaxed text-dim">
          <div className="whitespace-pre-wrap text-ink/80">{t.task}</div>
          <ul className="mono space-y-0.5">
            {t.events.map((e, i) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: 事件日志只追加，同一句话可以重复出现
              <li key={i} className="break-all">
                {e}
              </li>
            ))}
          </ul>
        </div>
      </Disclosure>

      {confirmStop && (
        <ConfirmDialog
          title={tr(`叫停 #${t.number}`, `Stop #${t.number}`)}
          danger
          confirmLabel={tr("叫停", "Stop")}
          message={tr(
            "正在跑的这一轮会被打断。之后同一来源再有相关事件，这张工单还会被唤醒；要彻底不再管，把它标成「已完成」。执行对话本身留着，可以点开接着聊。",
            "The running turn is interrupted. A later event from the same source wakes the ticket again; mark it done to stop watching entirely. The execution chat is kept — open it to keep talking.",
          )}
          onCancel={() => setConfirmStop(false)}
          onConfirm={() => {
            setConfirmStop(false);
            act({ type: "stop" }, tr("已叫停", "Stopped"));
          }}
        />
      )}
    </Card>
  );
}

/** 观察模式下「本来会接」的一条：批准就开工，不用就划掉。 */
function ApprovalCard({ d }: { d: AssistantDecision }) {
  return (
    <Card className="space-y-1.5">
      <div className="flex items-center gap-2">
        <Eye size={13} className="shrink-0 text-tone-blue" />
        <span className="truncate text-sm font-medium text-ink">
          {d.title ?? tr("未命名", "Untitled")}
        </span>
        <Badge tone="blue">{tr("本来会接", "Would accept")}</Badge>
        <span className="ml-auto">
          <DecisionActions d={d} />
        </span>
      </div>
      <div className="text-xs leading-relaxed text-ink/80">{d.task}</div>
      <div className="text-[11px] text-dim">
        {tr(
          `规则「${d.rule}」· 来源「${d.source_name}」· ${relTime(d.at)} · ${d.reason}`,
          `Rule "${d.rule}" · source "${d.source_name}" · ${relTime(d.at)} · ${d.reason}`,
        )}
      </div>
    </Card>
  );
}

function HistorySection({
  decisions,
  ended,
}: {
  decisions: AssistantDecision[];
  ended: AssistantTicket[];
}) {
  if (decisions.length === 0 && ended.length === 0) return null;
  return (
    <Section title={tr("记录", "Record")}>
      {ended.length > 0 && (
        <Disclosure
          title={tr(`已结束的工单（${ended.length}）`, `Finished tickets (${ended.length})`)}
        >
          <div className="space-y-2 pt-2">
            {ended.map((t) => (
              <TicketCard key={t.id} t={t} />
            ))}
          </div>
        </Disclosure>
      )}
      {decisions.length > 0 && (
        <Disclosure
          title={tr(`最近的判定（${decisions.length}）`, `Recent judgements (${decisions.length})`)}
        >
          <div className="space-y-1 pt-2">
            {decisions.map((d) => (
              <DecisionRow key={d.id} d={d} />
            ))}
          </div>
        </Disclosure>
      )}
    </Section>
  );
}

function DecisionRow({ d }: { d: AssistantDecision }) {
  return (
    <div className="rounded-md px-2 py-1.5 text-[11px] hover:bg-ink/[0.03]">
      <div className="flex items-center gap-2">
        <Badge tone={verdictTone(d.verdict)}>{VERDICT_LABEL[d.verdict]}</Badge>
        <span className="truncate text-ink/80" title={d.events.join("\n")}>
          {d.events[0]}
          {d.events.length > 1 &&
            tr(` 等 ${d.events.length} 条`, ` and ${d.events.length - 1} more`)}
        </span>
        <span className="ml-auto shrink-0 text-dim" title={fullTime(d.at)}>
          {relTime(d.at)}
        </span>
        <DecisionActions d={d} />
      </div>
      <div className="mt-0.5 flex gap-1 text-dim">
        {d.verdict === "unavailable" && <CircleAlert size={11} className="mt-0.5 shrink-0" />}
        <span>
          {d.source_name}
          {d.rule && tr(` · 规则「${d.rule}」`, ` · rule "${d.rule}"`)} · {d.reason}
        </span>
      </div>
    </div>
  );
}
