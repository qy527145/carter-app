// 命令面板：⌘P / Ctrl+P 打开。
//
// 这个应用的可达面已经不小了（四个主视图、十几个设置页、上百条会话），光靠侧栏
// 点进去要记「在哪一页」。面板把「能去的地方」和「能做的事」收成一张可以边打边筛的
// 列表 —— 和 `⌘K 搜会话` 的分工是：⌘K 只在会话里找，⌘P 找一切。
//
// 不引入命令注册表：动作都是现成的函数（`openSettings` / `openSession` / `newSession`），
// 在这里列一遍比多一层间接更直白。

import {
  ArrowRight,
  Brain,
  Cable,
  Clock,
  Cpu,
  FileDiff,
  Info,
  MessageSquarePlus,
  MessagesSquare,
  Palette as PaletteIcon,
  Plug,
  Radar,
  Radio,
  Route,
  Search,
  Server,
  Sparkles,
  Users,
  Wrench,
  Zap,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { useT } from "../lib/i18n";
import { newSession, openAssistantChat, openSession } from "../lib/sessionOps";
import { openSettings } from "../lib/settingsTab";
import { useStore } from "../store";
import { GROUPS } from "../views/settings/SettingsPage";

const IS_MAC = navigator.platform.toLowerCase().includes("mac");

/** 设置页那一栏的图标表：与 `SettingsPage` 的 `GROUPS` 按 id 对齐。 */
const TAB_ICONS: Record<string, typeof Plug> = {
  channels: Plug,
  models: Cpu,
  scenes: Route,
  connectors: Cable,
  mcp: Server,
  tools: Wrench,
  skills: Sparkles,
  schedules: Clock,
  sessions: MessagesSquare,
  memory: Brain,
  changes: FileDiff,
  captures: Radio,
  appearance: PaletteIcon,
  about: Info,
};

type Action = {
  key: string;
  label: string;
  hint: string;
  group: string;
  icon: typeof Plug;
  run: () => void;
};

export function CommandPalette() {
  const [open, setOpen] = useState(false);
  const [q, setQ] = useState("");
  const [sel, setSel] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const sessions = useStore((s) => s.sessions);
  const setView = useStore((s) => s.setView);

  // 全局快捷键：在输入框里也要能按（用户在写一句话，想去设置里改个东西）。
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const mod = IS_MAC ? e.metaKey : e.ctrlKey;
      if (mod && !e.altKey && e.key.toLowerCase() === "p") {
        e.preventDefault();
        setOpen((o) => !o);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => {
    if (!open) return;
    setQ("");
    setSel(0);
    // 打开那一帧 input 还没挂上（条件渲染），等一帧再聚焦。
    requestAnimationFrame(() => inputRef.current?.focus());
  }, [open]);

  const tr = useT();
  // 用户自定义的动作（设置 → 扩展）。选中只把提示词填进输入框，不直接发送。
  const quick = useStore((s) => s.settings?.quick_actions);

  const actions = useMemo<Action[]>(() => {
    const nav: Action[] = [
      {
        key: "view-chat",
        label: tr("palette.backToChat", undefined, "回到对话"),
        hint: tr("palette.hint.mainChat", undefined, "主对话"),
        group: tr("palette.group.go", undefined, "去往"),
        icon: MessagesSquare,
        run: () => setView("chat"),
      },
      {
        key: "view-assistant",
        label: tr("palette.assistant", undefined, "助理"),
        hint: tr("palette.hint.secretary", undefined, "秘书在工作台 / 设置"),
        group: tr("palette.group.go", undefined, "去往"),
        icon: Radar,
        run: () => setView("assistant"),
      },
      {
        key: "view-team",
        label: tr("palette.team", undefined, "团队"),
        hint: tr("palette.hint.team", undefined, "看板与目标"),
        group: tr("palette.group.go", undefined, "去往"),
        icon: Users,
        run: () => setView("team"),
      },
      {
        key: "act-new",
        label: tr("palette.newChat", undefined, "新对话"),
        hint: tr("palette.hint.currentDir", undefined, "当前目录"),
        group: tr("palette.group.action", undefined, "动作"),
        icon: MessageSquarePlus,
        run: () => newSession(),
      },
      {
        key: "act-secretary",
        label: tr("palette.talkToSecretary", undefined, "和秘书说话"),
        hint: tr("palette.hint.assistantChat", undefined, "常驻助理对话"),
        group: tr("palette.group.action", undefined, "动作"),
        icon: Radar,
        run: () => void openAssistantChat(),
      },
    ];
    const settings: Action[] = GROUPS.flatMap((g) =>
      g.tabs.map((t) => ({
        key: `settings-${t.id}`,
        label: tr("palette.settings", { name: tr(`settings.tab.${t.id}`, undefined, t.label) }),
        hint: tr(`settings.group.${g.key}`, undefined, g.label),
        group: tr("palette.group.settings", undefined, "设置"),
        icon: TAB_ICONS[t.id] ?? Plug,
        run: () => openSettings(t.id),
      })),
    );
    const recent: Action[] = sessions.slice(0, 50).map((s) => ({
      key: `session-${s.id}`,
      label: s.title || tr("palette.untitled", undefined, "（未命名对话）"),
      hint: s.cwd,
      group: tr("palette.group.sessions", undefined, "会话"),
      icon: MessagesSquare,
      run: () => openSession(s.id),
    }));
    const custom: Action[] = (quick ?? [])
      .map((q, i) => ({ q, i }))
      .filter(({ q }) => q.title.trim() && q.prompt.trim())
      .map(({ q, i }) => ({
        key: `quick-${i}`,
        label: q.title,
        hint: tr("palette.hint.quick", undefined, "快捷动作"),
        group: tr("palette.group.action", undefined, "动作"),
        icon: Zap,
        run: () => {
          useStore.getState().setComposerDraft(q.prompt);
          setView("chat");
        },
      }));
    return [...nav, ...custom, ...settings, ...recent];
  }, [sessions, setView, tr, quick]);

  const items = useMemo(() => {
    const needle = q.trim().toLowerCase();
    if (!needle) return actions;
    return actions.filter((a) => `${a.label} ${a.hint} ${a.group}`.toLowerCase().includes(needle));
  }, [actions, q]);

  // 选中项跟着结果走，别让它停在一个已经不存在的位置上。
  useEffect(() => {
    setSel((i) => Math.min(i, Math.max(0, items.length - 1)));
  }, [items.length]);

  if (!open) return null;

  const run = (a: Action | undefined) => {
    if (!a) return;
    setOpen(false);
    a.run();
  };

  const onKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Escape") {
      e.preventDefault();
      setOpen(false);
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      setSel((i) => Math.min(i + 1, items.length - 1));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setSel((i) => Math.max(i - 1, 0));
    } else if (e.key === "Enter") {
      e.preventDefault();
      run(items[sel]);
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center bg-black/30 p-4 pt-[12vh] backdrop-blur-[2px]"
      onClick={() => setOpen(false)}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={tr("palette.title", undefined, "命令面板")}
        className="w-full max-w-xl overflow-hidden rounded-xl bg-elevated shadow-lift ring-1 ring-edge"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-2 border-b border-edge px-3">
          <Search size={14} className="shrink-0 text-dim" />
          <input
            ref={inputRef}
            value={q}
            onChange={(e) => setQ(e.target.value)}
            onKeyDown={onKeyDown}
            placeholder={tr("palette.placeholder", undefined, "去某处，或做点什么…")}
            aria-label={tr("palette.search", undefined, "搜索命令")}
            className="min-w-0 flex-1 bg-transparent py-3 text-sm text-ink outline-none placeholder:text-dim/60"
          />
          <kbd className="shrink-0 rounded bg-ink/5 px-1.5 py-0.5 text-[10px] text-dim">Esc</kbd>
        </div>
        <div className="max-h-[52vh] overflow-y-auto p-1.5">
          {items.length === 0 ? (
            <div className="px-3 py-8 text-center text-xs text-dim">
              {tr("palette.noMatch", undefined, "没有匹配的项")}
            </div>
          ) : (
            items.map((a, i) => (
              <button
                key={a.key}
                onMouseMove={() => setSel(i)}
                onClick={() => run(a)}
                className={`flex w-full items-center gap-2.5 rounded-lg px-2.5 py-2 text-left text-[13px] transition-colors ${
                  i === sel ? "bg-ink/[0.07] text-ink" : "text-dim hover:text-ink"
                }`}
              >
                <a.icon size={14} className="shrink-0 opacity-70" />
                <span className="min-w-0 flex-1 truncate">{a.label}</span>
                <span className="max-w-[45%] shrink-0 truncate text-[11px] text-dim/60">
                  {a.hint}
                </span>
                <ArrowRight
                  size={11}
                  className={`shrink-0 ${i === sel ? "opacity-60" : "opacity-0"}`}
                />
              </button>
            ))
          )}
        </div>
      </div>
    </div>
  );
}
