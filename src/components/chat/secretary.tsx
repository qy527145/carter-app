// 老板 ↔ 秘书对话里，秘书记进来的两种卡片：
//
// * 请示（`【助理汇报】等你拍板 · …（请示 esc_…）`）：秘书拿不准、要老板拍板的一件事。
//   选项画成按钮，点了 = 老板的批示，交给秘书转达给工单 —— 老板不直接碰工单。
// * 简报（`【秘书简报】`）：秘书定期汇总的工作。
//
// 其它旧格式的汇报（老版本留在历史里的「待查看 · #3」之类）只画成一条安静的记录，
// 不再给「打开工单对话」与回答框：那会让老板绕过秘书直接指挥工单。

import { Bot, Check, HandHelping, Megaphone } from "lucide-react";
import { useState } from "react";
import { answerAssistantEscalation } from "../../lib/api";
import { isImeComposing } from "../../lib/ime";
import { toastError, toastOk } from "../../lib/toast";
import { useStore } from "../../store";
import { Button } from "../ui/Button";
import { Input } from "../ui/Input";

export const BRIEFING_MARK = "【秘书简报】";

/** 正文末尾的「（请示 esc_…）」。 */
export function escalationIdOf(text: string): string | null {
  return /（请示 (esc_[^）\s]+)）\s*$/.exec(text)?.[1] ?? null;
}

/** 秘书的请示卡片。 */
export function EscalationTurn({ id, fallback }: { id: string; fallback: string }) {
  const e = useStore((s) => s.assistant?.escalations?.find((x) => x.id === id));
  const setView = useStore((s) => s.setView);
  const setDeskTicket = useStore((s) => s.setDeskTicket);
  const [picked, setPicked] = useState<string | null>(null);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);

  if (!e) {
    return (
      <div className="rounded-xl border border-edge bg-card px-3.5 py-2.5 text-sm text-dim">
        <div className="mb-1 flex items-center gap-1.5 text-xs font-medium">
          <HandHelping size={12} />
          秘书的请示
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
        toastOk("已经交给秘书，它会转达给工单");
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
      className={`rounded-xl border bg-card px-3.5 py-3 ${
        open ? "border-tone-orange/50" : "border-edge"
      }`}
    >
      <div className="flex items-center gap-1.5 text-xs font-medium text-tone-orange">
        <HandHelping size={12} className="shrink-0" />
        <span className="truncate">
          {open ? "等你拍板" : e.status === "answered" ? "你已拍板" : "已不再等待"} ·{" "}
          {e.ticket_label}
        </span>
        {e.ticket && (
          <button
            type="button"
            onClick={() => {
              setDeskTicket(e.ticket);
              setView("desk");
            }}
            className="ml-auto shrink-0 rounded px-1.5 py-0.5 font-normal text-dim hover:bg-ink/5 hover:text-ink"
          >
            在工作台看来龙去脉
          </button>
        )}
      </div>
      <div className="mt-1.5 space-y-1.5 text-sm">
        <p className="whitespace-pre-wrap break-words text-ink">{e.brief.situation}</p>
        <p className="whitespace-pre-wrap break-words">
          <span className="text-dim">我的建议：</span>
          <span className="font-medium">{e.brief.proposal}</span>
        </p>
        <p className="text-xs text-dim">你不管的话：{e.brief.if_silent}</p>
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
                  {o.risky && <span className="text-[10px] opacity-70">不可逆</span>}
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
              placeholder={picked ? "可以再补一句（可选）" : "或者直接说你的决定"}
              className="text-xs"
            />
            <Button
              size="sm"
              variant={picked || text.trim() ? "primary" : "secondary"}
              disabled={busy || (!picked && !text.trim())}
              onClick={send}
            >
              交给秘书
            </Button>
          </div>
        </div>
      ) : (
        answered && <div className="mt-2 text-xs text-dim">你的批示：{answered}</div>
      )}
    </div>
  );
}

/** 秘书的定期简报。 */
export function BriefingTurn({ text }: { text: string }) {
  const rest = text.slice(BRIEFING_MARK.length);
  const cut = rest.indexOf("\n");
  const title = cut < 0 ? rest : rest.slice(0, cut);
  const body = cut < 0 ? "" : rest.slice(cut + 1).trim();
  const setView = useStore((s) => s.setView);
  return (
    <div className="rounded-xl border border-edge bg-card px-3.5 py-2.5">
      <div className="flex items-center gap-1.5 text-xs font-medium text-tone-blue">
        <Megaphone size={12} className="shrink-0" />
        <span className="truncate">秘书简报 · {title}</span>
        <button
          type="button"
          onClick={() => setView("desk")}
          className="ml-auto shrink-0 rounded px-1.5 py-0.5 font-normal text-dim hover:bg-ink/5 hover:text-ink"
        >
          看工作台
        </button>
      </div>
      {body && (
        <div className="mt-1 whitespace-pre-wrap break-words text-sm text-ink">
          {body.replace(/\*\*(.+?)\*\*/g, "$1")}
        </div>
      )}
    </div>
  );
}

/** 老版本留在历史里的工单汇报：只读，一条安静的记录。 */
export function LegacyReportTurn({ title, body }: { title: string; body: string }) {
  const setView = useStore((s) => s.setView);
  return (
    <div className="rounded-xl border border-edge bg-card px-3.5 py-2.5">
      <div className="flex items-center gap-1.5 text-xs font-medium text-dim">
        <Bot size={12} className="shrink-0" />
        <span className="truncate">{title}</span>
        <button
          type="button"
          onClick={() => setView("desk")}
          className="ml-auto shrink-0 rounded px-1.5 py-0.5 font-normal hover:bg-ink/5 hover:text-ink"
        >
          看工作台
        </button>
      </div>
      {body && <div className="mt-1 whitespace-pre-wrap break-words text-sm text-ink">{body}</div>}
    </div>
  );
}
