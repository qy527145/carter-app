// 老板 ↔ 秘书对话里，秘书记进来的几种卡片：
//
// * 做完了（`【助理汇报】做完了 · #3 修登录`，归属带 `done`）：一段汇总打头，
//   「看详情」把完整过程渲染出来。老板默认只看结论，要查随时展开。
// * 请示（`【助理汇报】等你拍板 · …（请示 esc_…）`）：秘书拿不准、要老板拍板的一件事。
//   选项画成按钮，点了 = 老板的批示，交给秘书转达给工单 —— 老板不直接碰工单。
// * 简报（`【简报】`，老记录是 `【秘书简报】`）：秘书定期汇总的工作。
//
// 其它旧格式的汇报（老版本留在历史里的「待查看 · #3」之类）只画成一条安静的记录，
// 不再给「打开工单对话」与回答框：那会让老板绕过秘书直接指挥工单。

import {
  ArrowUpRight,
  Bot,
  Check,
  ChevronRight,
  HandHelping,
  ListChecks,
  Megaphone,
} from "lucide-react";
import { useState } from "react";
import { answerAssistantEscalation } from "../../lib/api";
import { useT } from "../../lib/i18n";
import { isImeComposing } from "../../lib/ime";
import { useSecretaryName } from "../../lib/secretaryName";
import { openAssistantDesk, openTicketBoard } from "../../lib/sessionOps";
import { toastError, toastOk } from "../../lib/toast";
import { useStore } from "../../store";
import { Markdown } from "../Markdown";
import { ReadingModal } from "../ReadingModal";
import { Button } from "../ui/Button";
import { Input } from "../ui/Input";
import { useMessageMenu } from "./messageMenu";

export const BRIEFING_MARK = "【简报】";
/** 老版本写进历史的简报标记，仍然要认得。 */
export const LEGACY_BRIEFING_MARK = "【秘书简报】";

/** 这条是不是简报（新旧两种标记都算）。 */
export function isBriefing(text: string): boolean {
  return text.startsWith(BRIEFING_MARK) || text.startsWith(LEGACY_BRIEFING_MARK);
}
export const REPORT_MARK = "【助理汇报】";
export const DETAILS_MARK = "【详情】";
/** 助理主动推的一条资讯。与汇报分开：它不是「哪张工单的结局」，是一条可以接着聊的消息。 */
export const PUSH_MARK = "【推送】";

/** 正文末尾的「（请示 esc_…）」。 */
export function escalationIdOf(text: string): string | null {
  return /（请示 (esc_[^）\s]+)）\s*$/.exec(text)?.[1] ?? null;
}

/** 标题行统一的样子：一个小图标 + 一句话 + 右侧动作。 */
function CardHead({
  tone,
  icon,
  title,
  action,
}: {
  tone: "green" | "orange" | "blue" | "dim";
  icon: React.ReactNode;
  title: string;
  action?: React.ReactNode;
}) {
  const color =
    tone === "green"
      ? "text-tone-green"
      : tone === "orange"
        ? "text-tone-orange"
        : tone === "blue"
          ? "text-tone-blue"
          : "text-dim";
  return (
    <div className={`flex items-center gap-1.5 text-[12px] font-medium ${color}`}>
      <span className="shrink-0">{icon}</span>
      <span className="min-w-0 truncate">{title}</span>
      {action && <span className="ml-auto flex shrink-0 items-center gap-1">{action}</span>}
    </div>
  );
}

function Inline({ children, onClick }: { children: React.ReactNode; onClick: () => void }) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="flex items-center gap-0.5 rounded px-1 py-0.5 font-normal text-dim transition-colors hover:bg-ink/5 hover:text-ink"
    >
      {children}
    </button>
  );
}

/**
 * 一件事做完了。默认只有结论那一段 —— 老板日常要的就是「做没做完、结果如何」；
 * 「看详情」里是任务、验收、它报的结果和核对过的证据。
 */
export function CompletionTurn({ text, ticketId }: { text: string; ticketId: string }) {
  const t = useT();
  const [detail, setDetail] = useState(false);
  const rest = text.slice(REPORT_MARK.length);
  const cut = rest.indexOf("\n");
  const title = cut < 0 ? rest : rest.slice(0, cut);
  const after = cut < 0 ? "" : rest.slice(cut + 1);
  const dcut = after.indexOf(DETAILS_MARK);
  const summary = (dcut < 0 ? after : after.slice(0, dcut)).trim();
  const details = dcut < 0 ? "" : after.slice(dcut + DETAILS_MARK.length).trim();
  const ticketLabel = title.split(" · ").slice(1).join(" · ");
  // 标题由后端按中文模板写成（「这件不用做 · #3 …」），这里只认前缀决定配色。
  const dropped = title.startsWith("这件不用做");
  // 右键复制 / 朗读的是卡片上摊开的那段汇总；详情在弹窗里，另有一份。
  const onMenu = useMessageMenu(summary);
  return (
    <div onContextMenu={onMenu} className="rounded-xl border border-edge bg-card px-3.5 py-3">
      <CardHead
        tone={dropped ? "dim" : "green"}
        icon={
          dropped ? (
            <Check size={12} className="shrink-0" />
          ) : (
            <span className="flex size-4 items-center justify-center rounded-full bg-tone-green/15 text-tone-green">
              <Check size={10} strokeWidth={3} />
            </span>
          )
        }
        title={title}
        action={
          <>
            {details && (
              <Inline onClick={() => setDetail(true)}>
                {t("sec.seeDetail")}
                <ChevronRight size={11} />
              </Inline>
            )}
            <Inline onClick={() => void openTicketBoard(ticketId)}>
              <ListChecks size={11} />
              {t("chat.ticket.badge")}
            </Inline>
          </>
        }
      />
      {summary && (
        <p className="mt-1.5 whitespace-pre-wrap break-words text-[13px] leading-relaxed text-ink">
          {summary}
        </p>
      )}
      {detail && (
        <ReadingModal
          title={title}
          onClose={() => setDetail(false)}
          text={details || summary}
          footer={
            <Button
              size="sm"
              variant="secondary"
              onClick={() => {
                setDetail(false);
                void openTicketBoard(ticketId);
              }}
            >
              <ListChecks size={12} />
              {t("sec.openInTickets")}
            </Button>
          }
        />
      )}
      {ticketLabel && <div className="sr-only">{ticketLabel}</div>}
    </div>
  );
}

/** 秘书的请示卡片。 */
export function EscalationTurn({ id, fallback }: { id: string; fallback: string }) {
  const t = useT();
  const e = useStore((s) => s.assistant?.escalations?.find((x) => x.id === id));
  const [picked, setPicked] = useState<string | null>(null);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const name = useSecretaryName();
  // 卡片上摊开的三段（情况 / 提案 / 不处理会怎样）。找不到这份请示时只剩正文。
  const onMenu = useMessageMenu(
    e
      ? [e.brief.situation, e.brief.proposal, e.brief.if_silent].filter(Boolean).join("\n\n")
      : fallback,
  );

  if (!e) {
    return (
      <div
        onContextMenu={onMenu}
        className="rounded-xl border border-edge bg-card px-3.5 py-2.5 text-sm text-dim"
      >
        <div className="mb-1 flex items-center gap-1.5 text-xs font-medium">
          <HandHelping size={12} />
          {t("sec.escalationTitle", { name })}
        </div>
        <div className="whitespace-pre-wrap break-words">{fallback}</div>
      </div>
    );
  }

  const open = e.status === "open";
  const send = () => {
    const said = text.trim();
    if (busy || (!picked && !said)) return;
    setBusy(true);
    answerAssistantEscalation(e.id, picked, said || null)
      .then(() => {
        toastOk(t("sec.handedOver", { name }));
        setPicked(null);
        setText("");
      })
      .catch(toastError)
      .finally(() => setBusy(false));
  };
  const answered = e.answer
    ? [
        e.answer.choice
          ? (e.brief.options.find((o) => o.id === e.answer?.choice)?.label ?? e.answer.choice)
          : null,
        e.answer.text,
      ]
        .filter(Boolean)
        .join("：")
    : null;

  return (
    <div
      onContextMenu={onMenu}
      className={`rounded-xl border bg-card px-3.5 py-3 ${
        open ? "border-tone-orange/45" : "border-edge"
      }`}
    >
      <CardHead
        tone={open ? "orange" : "dim"}
        icon={<HandHelping size={12} className="shrink-0" />}
        title={`${t(open ? "sec.statusOpen" : e.status === "answered" ? "sec.statusAnswered" : "sec.statusClosed")} · ${e.ticket_label}`}
        action={
          e.ticket && (
            <Inline onClick={() => void openAssistantDesk(e.ticket)}>
              {t("chat.ticket.detail")}
              <ArrowUpRight size={11} />
            </Inline>
          )
        }
      />
      <div className="mt-2 space-y-1.5 text-[13px]">
        <p className="whitespace-pre-wrap break-words leading-relaxed text-ink">
          {e.brief.situation}
        </p>
        <p className="rounded-lg bg-tone-orange/[0.06] px-2.5 py-1.5 whitespace-pre-wrap break-words leading-relaxed">
          <span className="text-[11px] text-dim">{t("sec.myProposal")} </span>
          <span className="font-medium text-ink">{e.brief.proposal}</span>
        </p>
        <p className="text-[11px] text-dim">{t("sec.ifYouIgnore", { text: e.brief.if_silent })}</p>
      </div>
      {open ? (
        <div className="mt-2 space-y-1.5">
          {e.brief.options.length > 0 && (
            <div className="flex flex-wrap gap-1.5">
              {e.brief.options.map((o) => (
                <Button
                  key={o.id}
                  size="sm"
                  disabled={busy}
                  variant={picked === o.id ? "primary" : "secondary"}
                  title={o.consequence || undefined}
                  onClick={() => {
                    setPicked((cur) => (cur === o.id ? null : o.id));
                  }}
                >
                  {picked === o.id && <Check size={11} className="shrink-0" />}
                  <span className="max-w-[28rem] truncate">{o.label}</span>
                  {o.risky && (
                    <span className="text-[10px] opacity-70">{t("sec.irreversible")}</span>
                  )}
                </Button>
              ))}
            </div>
          )}
          <div className="flex gap-2">
            <Input
              value={text}
              onChange={(ev) => setText(ev.target.value)}
              onKeyDown={(ev) => {
                if (isImeComposing(ev)) return;
                if (ev.key === "Enter") send();
              }}
              placeholder={picked ? t("sec.noteOptional") : t("sec.orDecide")}
              className="text-xs"
            />
            <Button
              size="sm"
              variant={picked || text.trim() ? "primary" : "secondary"}
              disabled={busy || (!picked && !text.trim())}
              onClick={send}
            >
              {t("sec.handOver", { name })}
            </Button>
          </div>
        </div>
      ) : (
        answered && (
          <div className="mt-2 text-[11px] text-dim">
            {t("sec.yourDecision", { text: answered })}
          </div>
        )
      )}
    </div>
  );
}

/**
 * 正文的一小段摘要，给卡片用。
 *
 * 简报正文是 Markdown：卡片里放三行纯文本，比把整篇 Markdown 塞进卡片更像
 * 「一眼看个大概」，也不会在卡片里再长出一套标题和表格。
 */
function plainPreview(md: string, max = 150): string {
  const s = md
    .replace(/```[\s\S]*?```/g, " ")
    .replace(/^#{1,6}\s+/gm, "")
    .replace(/^\s*[-*+]\s+/gm, "· ")
    .replace(/^\s*\d+\.\s+/gm, "")
    .replace(/!\[[^\]]*\]\([^)]*\)/g, "")
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/[*_`~|>]/g, "")
    .replace(/\s+/g, " ")
    .trim();
  return s.length > max ? `${s.slice(0, max)}…` : s;
}

/** 秘书的定期简报。 */
export function BriefingTurn({ text }: { text: string }) {
  const t = useT();
  const name = useSecretaryName();
  const [open, setOpen] = useState(false);
  const mark = text.startsWith(LEGACY_BRIEFING_MARK) ? LEGACY_BRIEFING_MARK : BRIEFING_MARK;
  const rest = text.slice(mark.length);
  const cut = rest.indexOf("\n");
  const title = cut < 0 ? rest : rest.slice(0, cut);
  const body = cut < 0 ? "" : rest.slice(cut + 1).trim();
  const preview = plainPreview(body);
  const onMenu = useMessageMenu(body);
  return (
    <div onContextMenu={onMenu} className="rounded-xl border border-edge bg-card px-3.5 py-3">
      <CardHead
        tone="blue"
        icon={<Megaphone size={12} className="shrink-0" />}
        title={t("sec.briefingTitle", { name, title })}
        action={
          <>
            {body && (
              <Inline onClick={() => setOpen(true)}>
                {t("sec.seeDetail")}
                <ChevronRight size={11} />
              </Inline>
            )}
            <Inline onClick={() => void openAssistantDesk()}>
              {t("assistant.watch", { name })}
              <ArrowUpRight size={11} />
            </Inline>
          </>
        }
      />
      {preview && (
        <p className="mt-1.5 line-clamp-3 text-[13px] leading-relaxed text-ink/85">{preview}</p>
      )}
      {open && (
        <ReadingModal
          title={t("sec.briefingTitle", { name, title })}
          onClose={() => setOpen(false)}
          text={body}
        />
      )}
    </div>
  );
}

/** 助理主动推的一条资讯。读起来像一句话，不像一份报告；追问直接接在下面。 */
export function PushTurn({ text }: { text: string }) {
  const t = useT();
  const name = useSecretaryName();
  const rest = text.slice(PUSH_MARK.length);
  const cut = rest.indexOf("\n");
  const title = cut < 0 ? rest : rest.slice(0, cut);
  const body = cut < 0 ? "" : rest.slice(cut + 1).trim();
  // 一张推送就是「一句话 + 一段正文」，标题也算这张卡说的话。
  const onMenu = useMessageMenu([title, body].filter(Boolean).join("\n\n"));
  return (
    <div onContextMenu={onMenu} className="rounded-xl border border-edge bg-card px-3.5 py-3">
      <CardHead
        tone="blue"
        icon={<Megaphone size={12} className="shrink-0" />}
        title={t("sec.pushTitle", { name })}
        action={
          <Inline onClick={() => void openAssistantDesk()}>
            {t("assistant.watch", { name })}
            <ArrowUpRight size={11} />
          </Inline>
        }
      />
      <p className="mt-1.5 text-[14px] font-medium leading-relaxed text-ink">{title}</p>
      {body && (
        <div className="mt-1">
          <Markdown text={body} />
        </div>
      )}
    </div>
  );
}

/** 老版本留在历史里的工单汇报：只读，一条安静的记录。 */
export function LegacyReportTurn({ title, body }: { title: string; body: string }) {
  const t = useT();
  const name = useSecretaryName();
  const [open, setOpen] = useState(false);
  const onMenu = useMessageMenu([title, body].filter(Boolean).join("\n\n"));
  return (
    <div onContextMenu={onMenu} className="rounded-xl border border-edge bg-card px-3.5 py-2.5">
      <CardHead
        tone="dim"
        icon={<Bot size={12} className="shrink-0" />}
        title={title}
        action={
          <>
            {body && (
              <Inline onClick={() => setOpen(true)}>
                {t("sec.seeDetail")}
                <ChevronRight size={11} />
              </Inline>
            )}
            <Inline onClick={() => void openAssistantDesk()}>
              {t("assistant.watch", { name })}
              <ArrowUpRight size={11} />
            </Inline>
          </>
        }
      />
      {body && (
        <div className="mt-1 line-clamp-2 whitespace-pre-wrap break-words text-sm leading-relaxed text-ink/80">
          {body}
        </div>
      )}
      {open && <ReadingModal title={title} onClose={() => setOpen(false)} text={body} />}
    </div>
  );
}
