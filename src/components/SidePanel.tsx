// 侧边聊天（/btw）：右边一个抽屉，与主对话并存。
//
// 三条设计取舍：
//
// 1. **抽屉，不是整屏。** 「侧边」的全部意义就是主对话还看得见 —— 主对话正在流式输出
//    的时候，用户得能看着它继续动，才敢往这边打字。整屏切换就退化成「另一个对话」了。
// 2. **自己一个精简输入框。** 不复用 `Composer.tsx`：那个带着 `@文件`、图片、模型
//    选择器、工作目录，是「这条对话的身份」那一层；侧边聊天是临时问一句，塞进去
//    是错的一层。
// 3. **z-30，比报文抽屉（z-40）低。** 两个都在右边，同时开会叠在一起；报文是
//    「看一眼就关」的临时视图，盖在上面更符合直觉。

import { ChevronRight, Globe, Send, Square, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";

import { useT } from "../lib/i18n";
import { isImeComposing } from "../lib/ime";
import { displayName, modelTitle, useModelCatalog } from "../lib/modelLabel";
import * as ops from "../lib/sessionOps";
import { useStore } from "../store";
import { ChangesPanel, TurnList } from "./ChatView";
import { IconButton } from "./ui/Button";
import { Collapse } from "./ui/Panel";

export function SidePanel() {
  const t = useT();
  const side = useStore((s) => s.side);
  // 变更条只统计文件工具改过的 —— 与主对话读同一个设置项。
  const changesToolsOnly = useStore((s) => s.settings?.changes_tools_only ?? false);
  const addSideUserTurn = useStore((s) => s.addSideUserTurn);
  const [text, setText] = useState("");
  const [inheritedOpen, setInheritedOpen] = useState(false);
  const scrollRef = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const taRef = useRef<HTMLTextAreaElement>(null);

  // 贴底跟随，规则与主对话一致：用户往上翻时不要把他拽回来。
  // biome-ignore lint/correctness/useExhaustiveDependencies: 只在轮次/流式状态变化时贴底，正文不直接读它们
  useEffect(() => {
    const el = scrollRef.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  }, [side?.turns, side?.streaming]);

  // 打开时把焦点放进输入框 —— 抽屉刚开还要再点一下才能打字，很别扭。
  // biome-ignore lint/correctness/useExhaustiveDependencies: 只在意「换了哪条会话」，正文只读 side 是否存在
  useEffect(() => {
    if (side) taRef.current?.focus();
  }, [side?.sessionId]);

  const models = useModelCatalog();

  if (!side) return null;

  const send = () => {
    const t = text.trim();
    if (!t || side.streaming) return;
    setText("");
    addSideUserTurn(t);
    ops.send(side.sessionId, t).catch((e) => useStore.getState().setSideNotice(String(e)));
  };

  const cancel = () => {
    ops.cancel(side.sessionId).catch(() => {
      /* 会话可能已经结束 */
    });
  };

  return (
    <div className="carter-drawer fixed inset-y-0 right-0 z-30 flex w-[min(30rem,46vw)] flex-col border-l border-edge bg-sidebar shadow-2xl">
      <div className="flex h-11 shrink-0 items-center gap-2 border-b border-edge px-3">
        <Globe size={14} className="shrink-0 text-tone-violet" />
        <span className="text-sm text-ink">{t("side.title")}</span>
        <span className="truncate text-[11px] text-dim">
          {t("side.inheritsBefore")}{" "}
          <span className="mono" title={modelTitle(side.modelRef, models)}>
            {displayName(side.modelRef, models)}
          </span>{" "}
          {t("side.inheritsAfter")}
        </span>
        <IconButton className="ml-auto" title={t("side.close")} onClick={ops.closeSideChat}>
          <X size={14} />
        </IconButton>
      </div>

      {side.notice && (
        <div className="shrink-0 border-b border-edge px-3 py-2 text-xs text-tone-orange">
          {side.notice}
        </div>
      )}

      <div
        ref={scrollRef}
        onScroll={() => {
          const el = scrollRef.current;
          if (!el) return;
          stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 48;
        }}
        className="min-h-0 flex-1 overflow-y-auto px-3 py-4"
      >
        {/* 继承的上下文默认**折叠**：展开着会把侧边那几句对话顶到屏幕外，
            而用户打开抽屉要看的是自己刚问的那句。 */}
        {side.inheritedTurns.length > 0 && (
          <div className="mb-4 rounded-lg bg-ink/[0.03]">
            <button
              onClick={() => setInheritedOpen((o) => !o)}
              className="flex w-full items-center gap-1.5 px-3 py-1.5 text-left text-[11px] text-dim transition-colors hover:text-ink"
            >
              <ChevronRight
                size={11}
                className={`shrink-0 transition-transform ${inheritedOpen ? "rotate-90" : ""}`}
              />
              <span className="min-w-0 flex-1">
                {t("side.inherited", { n: side.inheritedTurns.length })}
              </span>
            </button>
            <Collapse open={inheritedOpen}>
              <div className="border-t border-edge px-3 py-3 opacity-70">
                <TurnList
                  turns={side.inheritedTurns}
                  streaming={false}
                  showPayload={false}
                  cwd={side.cwd}
                />
              </div>
            </Collapse>
          </div>
        )}

        {side.turns.length === 0 && side.streaming && (
          <div className="text-sm text-dim">{t("turn.generatingEllipsis")}</div>
        )}
        <TurnList
          turns={side.turns}
          times={side.times}
          streaming={side.streaming}
          retry={side.retry}
          showPayload={false}
          cwd={side.cwd}
        />
      </div>

      <ChangesPanel
        sessionId={side.sessionId}
        turns={side.turns}
        changedByTurn={side.changed}
        since={side.changesSince}
        skip={side.changesSkip}
        cwd={side.cwd}
        toolsOnly={changesToolsOnly}
      />

      <div className="shrink-0 border-t border-edge p-2.5">
        <div className="focus-ring-bite rounded-xl bg-elevated shadow-soft">
          <textarea
            ref={taRef}
            rows={1}
            value={text}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              // 输入法组字中的回车只是上屏，不发送
              if (isImeComposing(e)) return;
              if (e.key === "Enter" && !e.shiftKey) {
                e.preventDefault();
                send();
              }
              if (e.key === "Escape") ops.closeSideChat();
            }}
            placeholder={t("side.placeholder")}
            className="max-h-32 min-h-11 w-full resize-none bg-transparent px-3 py-2.5 text-sm leading-relaxed text-ink outline-none placeholder:text-dim"
          />
          <div className="flex items-center gap-2 px-2.5 pb-2">
            <span className="text-[11px] text-dim">{t("side.note")}</span>
            <span className="flex-1" />
            {side.streaming ? (
              <button
                onClick={cancel}
                title={t("side.interrupt")}
                className="inline-flex items-center gap-1.5 rounded-full bg-bubble px-2.5 py-1 text-[11px] text-dim transition-colors hover:text-[var(--danger)]"
              >
                <Square size={10} />
                {t("side.stop")}
              </button>
            ) : (
              <button
                onClick={send}
                disabled={!text.trim()}
                title={t("composer.send")}
                className="rounded-full bg-accent p-1.5 text-[var(--accent-contrast)] transition-opacity hover:opacity-90 disabled:opacity-30"
              >
                <Send size={12} />
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
