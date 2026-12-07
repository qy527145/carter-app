// 判定上的动作：开工 / 不用 / 重新评估。
//
// 助理页底部的「最近的判定」与工作台的「判定」视角要画同一组按钮。各写一份的话，
// 「开工之后打不打开那张单」这种细节迟早只在一边成立，所以收成一个组件。

import { Play, RotateCcw, X } from "lucide-react";
import { useState } from "react";

import { Button, IconButton } from "../../components/ui/Button";
import {
  type AssistantDecision,
  approveAssistantDecision,
  dismissAssistantDecision,
  reassessAssistantDecision,
} from "../../lib/api";
import { decisionCanReassess, decisionNeedsYou, VERDICT_LABEL } from "../../lib/decisionUi";
import { refreshAssistant } from "../../lib/sessionOps";
import { toastError, toastOk } from "../../lib/toast";

export function DecisionActions({
  d,
  onOpenTicket,
}: {
  d: AssistantDecision;
  /** 批准「本来会接」之后，新工单的 id 交给调用方决定要不要打开。 */
  onOpenTicket?: (ticketId: string) => void;
}) {
  const [busy, setBusy] = useState(false);
  const needs = decisionNeedsYou(d);
  const reassess = decisionCanReassess(d);
  if (!needs && !reassess) return null;

  const approve = () => {
    setBusy(true);
    approveAssistantDecision(d.id)
      .then((id) => {
        toastOk("已开工");
        if (onOpenTicket) onOpenTicket(id);
        else void refreshAssistant();
      })
      .catch(toastError)
      .finally(() => setBusy(false));
  };

  const dismiss = () => {
    setBusy(true);
    dismissAssistantDecision(d.id)
      .then(() => void refreshAssistant())
      .catch(toastError)
      .finally(() => setBusy(false));
  };

  const again = () => {
    setBusy(true);
    reassessAssistantDecision(d.id)
      .then((r) => {
        toastOk(`重新评估：${VERDICT_LABEL[r.verdict]}`);
        void refreshAssistant();
      })
      .catch(toastError)
      .finally(() => setBusy(false));
  };

  return (
    <span className="flex shrink-0 items-center gap-1">
      {needs && (
        <>
          <Button size="sm" variant="primary" disabled={busy} onClick={approve}>
            <Play size={12} />
            开工
          </Button>
          <IconButton title="不用" aria-label="不用" disabled={busy} onClick={dismiss}>
            <X size={12} />
          </IconButton>
        </>
      )}
      {reassess && (
        <IconButton title="重新评估" aria-label="重新评估" disabled={busy} onClick={again}>
          <RotateCcw size={12} />
        </IconButton>
      )}
    </span>
  );
}
