// 左侧栏：视图切换 + 会话列表 + 主题。
//
// 宽度可拖，拖完存进设置的 `sidebar_width`（应用私有，见 lib/api 的 AppSettings）。
// 会话列表按工作目录（项目）分组折叠，只展开当前目录那组 —— 别的项目的会话
// 一点就能找到，平时又不挤占当前项目的列表。

import { revealItemInDir } from "@tauri-apps/plugin-opener";
import {
  ChevronRight,
  Copy,
  Folder,
  FolderOpen,
  ListCollapse,
  ListTree,
  MessageSquare,
  Monitor,
  Moon,
  MoreHorizontal,
  PanelLeftClose,
  PanelLeftOpen,
  Plus,
  Radar,
  Search,
  Settings as SettingsIcon,
  Sun,
  Target,
  Trash,
  X,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { type AppSettings, type SessionRow, setAppSettings, type ThemePref } from "../lib/api";
import { copyText } from "../lib/clipboard";
import { baseName } from "../lib/format";
import { useT } from "../lib/i18n";
import { modelSearchText, useModelCatalog } from "../lib/modelLabel";
import {
  ASSISTANT_CHAT_ID,
  newSession,
  openSecretaryChat,
  removeProject,
  startInDirectory,
} from "../lib/sessionOps";
import { toastError } from "../lib/toast";
import { useStore } from "../store";
import { groupByProject, SessionList } from "./SessionList";
import { Button, IconButton } from "./ui/Button";
import { type MenuEntry, useContextMenu } from "./ui/ContextMenu";
import { Input } from "./ui/Input";
import { Collapse, ConfirmDialog, ConfirmMessage } from "./ui/Panel";

const THEMES: { id: ThemePref; label: string; icon: typeof Sun }[] = [
  { id: "system", label: "theme.system", icon: Monitor },
  { id: "light", label: "theme.light", icon: Sun },
  { id: "dark", label: "theme.dark", icon: Moon },
];

const MIN_W = 200;
const MAX_W = 420;

function ThemeToggle() {
  const t = useT();
  const settings = useStore((s) => s.settings);
  const setSettings = useStore((s) => s.setSettings);
  if (!settings) return null;

  const pick = (theme: ThemePref) => {
    const next = { ...settings, theme };
    setSettings(next); // 先落界面，主题立刻切
    void setAppSettings(next).catch(() => {
      /* 存不下就只是下次启动回到旧主题，不值得打断用户 */
    });
  };
  const idx = Math.max(
    0,
    THEMES.findIndex((t) => t.id === settings.theme),
  );

  return (
    <div
      role="radiogroup"
      aria-label={t("theme.label")}
      className="relative flex rounded-md bg-ink/[0.04] p-0.5"
    >
      {/* 选中块是一块滑过去的底，而不是三个按钮各自变色 —— 切换时眼睛跟着它走。 */}
      <span
        aria-hidden
        style={{ transform: `translateX(${idx * 100}%)` }}
        className="absolute inset-y-0.5 left-0.5 w-[calc((100%-4px)/3)] rounded-[5px] bg-elevated shadow-soft transition-transform duration-200 ease-[var(--ease-out)]"
      />
      {THEMES.map((theme) => (
        <button
          key={theme.id}
          role="radio"
          aria-checked={settings.theme === theme.id}
          title={t(theme.label)}
          aria-label={t(theme.label)}
          onClick={() => pick(theme.id)}
          className={`carter-press relative flex flex-1 items-center justify-center rounded-[5px] py-1 ${
            settings.theme === theme.id ? "text-ink" : "text-dim hover:text-ink"
          }`}
        >
          <theme.icon size={13} />
        </button>
      ))}
    </div>
  );
}

/**
 * 按目录分组的会话列表，每组可折叠。
 *
 * 默认只展开当前目录那组；换到别的目录（打开了那边的会话）时跟着改成只展开新的
 * 那组 —— 手动展开过的组不保留，否则开过几次别的项目之后侧栏又会全摊开。
 * 搜索时全部展开：命中项藏在折叠组里等于没搜到。
 */
function ProjectGroups({
  sessions,
  activeId,
  currentCwd,
  query,
}: {
  sessions: SessionRow[];
  activeId: string | null;
  currentCwd: string;
  query: string;
}) {
  const t = useT();
  const searching = query !== "";
  const setView = useStore((s) => s.setView);
  const setTeamCwd = useStore((s) => s.setTeamCwd);
  const home = useStore((s) => s.appInfo?.default_cwd ?? "");
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set([currentCwd]));
  useEffect(() => {
    // 空 = 当前会话刚被删掉（store 清了 cwd）或启动首帧还没开会话。这时保持原样，
    // 侧栏该继续展开刚才那组，而不是全部收起。
    // 家目录下的会话（卡特助理、在 ~ 里开的对话）也不是项目：从项目点进助理再回来，
    // 展开集合若跟着改到 ~，原项目就被折叠了 —— 用户根本没在项目之间切换。
    if (currentCwd && currentCwd !== home) setExpanded(new Set([currentCwd]));
  }, [currentCwd, home]);
  const menu = useContextMenu();
  // 待确认删除的那一组。
  const [deleting, setDeleting] = useState<{ cwd: string; count: number } | null>(null);
  const groups = groupByProject(sessions);
  const toggle = (cwd: string) =>
    setExpanded((prev) => {
      const next = new Set(prev);
      if (next.has(cwd)) next.delete(cwd);
      else next.add(cwd);
      return next;
    });

  const projectMenu = (cwd: string, count: number, gone: boolean): MenuEntry[] => {
    const open = expanded.has(cwd);
    const entries: MenuEntry[] = [
      {
        label: t("sidebar.newChatHere"),
        icon: <Plus size={12} />,
        disabled: gone,
        onSelect: () => {
          setView("chat");
          void startInDirectory(cwd);
        },
      },
    ];
    if (cwd !== home && !gone) {
      entries.push({
        label: t("sidebar.goals"),
        icon: <Target size={12} />,
        onSelect: () => {
          setTeamCwd(cwd);
          setView("team");
        },
      });
    }
    entries.push(
      "separator",
      {
        label: t("sidebar.revealInFinder"),
        icon: <FolderOpen size={12} />,
        disabled: gone,
        onSelect: () => void revealItemInDir(cwd).catch(toastError),
      },
      {
        label: t("sidebar.copyPath"),
        icon: <Copy size={12} />,
        onSelect: () => void copyText(cwd, t("sidebar.pathCopied")),
      },
      "separator",
      {
        label: open ? t("sidebar.collapseGroup") : t("sidebar.expandGroup"),
        icon: <ChevronRight size={12} className={open ? "rotate-90" : ""} />,
        onSelect: () => toggle(cwd),
      },
      {
        label: t("sidebar.expandOnlyThis"),
        icon: <ListCollapse size={12} />,
        onSelect: () => setExpanded(new Set([cwd])),
      },
      {
        label: t("sidebar.expandAll"),
        icon: <ListTree size={12} />,
        onSelect: () => setExpanded(new Set(groups.map((g) => g.cwd))),
      },
      "separator",
      {
        label: t("sidebar.deleteAllChats", { n: count }),
        icon: <Trash size={12} />,
        danger: true,
        onSelect: () => setDeleting({ cwd, count }),
      },
    );
    return entries;
  };

  return (
    <div data-session-scope className="flex flex-col gap-0.5">
      {groups.map((g) => {
        const open = searching || expanded.has(g.cwd);
        const current = g.cwd === currentCwd;
        // 组内各条记的是同一个目录，取哪条都一样。
        const gone = !g.sessions[0]?.cwd_exists;
        // 折起来的组里藏着当前会话：标题行上给个点，免得「我刚才那条去哪了」。
        const hidesActive = !open && g.sessions.some((x) => x.id === activeId);
        return (
          <div key={g.cwd}>
            {/* 标题行拆成两个按钮：折叠与新建是两件事，按钮也不能套按钮。 */}
            <div
              onContextMenu={(e) => {
                e.preventDefault();
                menu.open(
                  { x: e.clientX, y: e.clientY },
                  projectMenu(g.cwd, g.sessions.length, gone),
                );
              }}
              className="group/project sticky top-0 z-[1] flex items-center rounded-md bg-sidebar transition-colors hover:bg-[color-mix(in_srgb,var(--text)_4.5%,var(--bg-sidebar))]"
            >
              <button
                onClick={() => toggle(g.cwd)}
                aria-expanded={open}
                title={gone ? t("sidebar.dirGone", { path: g.cwd }) : g.cwd}
                className={`flex min-w-0 flex-1 items-center gap-1 px-1.5 py-1 text-left text-[11px] outline-none ${
                  current ? "text-ink" : "text-dim"
                }`}
              >
                <ChevronRight
                  size={12}
                  className={`shrink-0 transition-transform duration-200 ease-[var(--ease-out)] ${open ? "rotate-90" : ""}`}
                />
                <Folder size={11} className="shrink-0" />
                <span
                  className={`truncate ${current ? "font-medium" : ""} ${gone ? "line-through opacity-60" : ""}`}
                >
                  {baseName(g.cwd) || t("sidebar.unknownDir")}
                </span>
                {hidesActive && (
                  <span
                    title={t("sidebar.activeInGroup")}
                    className="size-1 shrink-0 rounded-full bg-ink"
                  />
                )}
                <span className="ml-auto shrink-0 tabular-nums text-dim/70 group-hover/project:hidden">
                  {g.sessions.length}
                </span>
              </button>
              {/* 悬停才露出来：静止时标题行只有名字和条数。 */}
              <div className="hidden items-center group-hover/project:flex group-focus-within/project:flex">
                {g.cwd !== home && !gone && (
                  <IconButton
                    title={t("sidebar.viewGoals", { name: baseName(g.cwd) })}
                    aria-label={t("sidebar.viewGoalsAria")}
                    onClick={() => {
                      setTeamCwd(g.cwd);
                      setView("team");
                    }}
                    className="p-1"
                  >
                    <Target size={12} />
                  </IconButton>
                )}
                <IconButton
                  title={t("common.more")}
                  aria-label={t("sidebar.projectMenuAria")}
                  onClick={(e) => {
                    const r = e.currentTarget.getBoundingClientRect();
                    menu.open(
                      { x: r.right, y: r.bottom + 4, align: "end" },
                      projectMenu(g.cwd, g.sessions.length, gone),
                    );
                  }}
                  className="p-1"
                >
                  <MoreHorizontal size={12} />
                </IconButton>
              </div>
              <IconButton
                // 目录没了就别让点：后端也会拒，但先在这里说清楚比点完弹错误强。
                disabled={gone}
                title={gone ? t("sidebar.dirGoneNoNew") : t("sidebar.newInDir", { path: g.cwd })}
                aria-label={t("sidebar.newChatHere")}
                onClick={() => {
                  setView("chat");
                  void startInDirectory(g.cwd);
                }}
                className="p-1"
              >
                <Plus size={12} />
              </IconButton>
            </div>
            <Collapse open={open}>
              <div className="pb-1 pl-2 pt-0.5">
                <SessionList
                  sessions={g.sessions}
                  activeId={activeId}
                  dense
                  groupByTime={false}
                  query={query}
                />
              </div>
            </Collapse>
          </div>
        );
      })}

      {deleting && (
        <ConfirmDialog
          title={t("sidebar.deleteProjectChats")}
          danger
          confirmLabel={t("sidebar.deleteNChats", { n: deleting.count })}
          message={
            <ConfirmMessage
              text={t("sidebar.deleteProjectMessage", { name: deleting.cwd, n: deleting.count })}
            />
          }
          onCancel={() => setDeleting(null)}
          onConfirm={() => {
            const cwd = deleting.cwd;
            setDeleting(null);
            void removeProject(cwd);
          }}
        />
      )}
    </div>
  );
}

/**
 * 卡特助理（秘书）的入口。
 *
 * 角标 = 等你拍板的请示数，只有这个才需要你；再有就是秘书往对话里写的新消息，
 * 还有工单在跑时右侧点一颗安静的小点。「秘书在做什么」不再单开一个菜单项 ——
 * 它是助理页里的另一栏，顶栏药丸一切就过去。
 *
 * 三种标记有先后：请示（要你动手）> 新消息（有东西可说）> 在跑（只是在干活）。
 * 同时挂两个只会让人先去看不需要回应的那个。
 */
function AssistantEntry() {
  const t = useT();
  const view = useStore((s) => s.view);
  const sessionId = useStore((s) => s.sessionId);
  const a = useStore((s) => s.assistant);
  const unread = useStore((s) => s.secretaryUnread);
  const active = view === "assistant" || (view === "chat" && sessionId === ASSISTANT_CHAT_ID);
  const asks = a?.escalations?.filter((e) => e.status === "open").length ?? 0;
  const running =
    a?.tickets.filter((t) => ["working", "verifying", "rework"].includes(t.status)).length ?? 0;
  return (
    <button
      onClick={() => void openSecretaryChat()}
      className={`${NAV_ITEM} ${active ? navState(true) : "text-ink hover:bg-ink/[0.045]"}`}
    >
      <Radar size={14} className="text-tone-blue" />
      {t("sidebar.assistant")}
      {a?.settings.paused && <span className="text-[10px] text-dim">{t("sidebar.paused")}</span>}
      <span className="ml-auto flex items-center gap-1.5">
        {asks > 0 ? (
          <span
            title={t("sidebar.asks", { n: asks })}
            className="min-w-4 rounded-full bg-tone-orange px-1 text-center text-[10px] font-medium leading-4 text-white"
          >
            {asks}
          </span>
        ) : unread > 0 ? (
          // 蓝色而不是橙色：这些不用你动手，只是一条你还没读的话。
          <span
            title={t("sidebar.newMessages", { n: unread })}
            className="min-w-4 rounded-full bg-tone-blue px-1 text-center text-[10px] font-medium leading-4 text-white"
          >
            {unread}
          </span>
        ) : (
          running > 0 && (
            <span
              title={t("sidebar.running", { n: running })}
              className="size-1.5 animate-pulse rounded-full bg-tone-blue"
            />
          )
        )}
      </span>
    </button>
  );
}

/**
 * 团队页入口。与「助理」并列，而不是塞进设置 ——
 * 这里是每天要看的地方（我该做什么、现在卡在哪），不是偶尔改一次配置的地方。
 */
function TeamEntry() {
  const t = useT();
  const setView = useStore((s) => s.setView);
  const view = useStore((s) => s.view);
  // 显示正在看哪个项目：入口本身就回答「点进去会看到谁的团队」。
  const teamCwd = useStore((s) => s.teamCwd);
  return (
    <button onClick={() => setView("team")} className={`${NAV_ITEM} ${navState(view === "team")}`}>
      <Target size={14} className={view === "team" ? "text-tone-violet" : ""} />
      {t("sidebar.goals")}
      {teamCwd && (
        <span className="ml-auto min-w-0 truncate text-[10px] font-normal text-dim" title={teamCwd}>
          {baseName(teamCwd)}
        </span>
      )}
    </button>
  );
}

/** 侧栏里的一个导航入口（设置 / 目标与任务）。选中态与悬停态在全栏统一。 */
export const NAV_ITEM =
  "carter-press flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-sm outline-none";
export const navState = (active: boolean) =>
  active ? "bg-ink/[0.08] font-medium text-ink" : "text-dim hover:bg-ink/[0.045] hover:text-ink";

const IS_MAC = navigator.platform.toLowerCase().includes("mac");
const MOD = IS_MAC ? "⌘" : "Ctrl+";

export function Sidebar() {
  const t = useT();
  const sessions = useStore((s) => s.sessions);
  const sessionId = useStore((s) => s.sessionId);
  const cwd = useStore((s) => s.cwd);
  const appInfo = useStore((s) => s.appInfo);
  const view = useStore((s) => s.view);
  const setView = useStore((s) => s.setView);
  const settings = useStore((s) => s.settings);
  const setSettings = useStore((s) => s.setSettings);

  const [query, setQuery] = useState("");
  const [width, setWidth] = useState(settings?.sidebar_width ?? 260);
  const [resizing, setResizing] = useState(false);
  // 收起侧栏：只是这一次运行里的状态，不落盘 —— 下次打开应用侧栏还在，
  // 不会出现「侧栏没了、不知道怎么调出来」。
  const [collapsed, setCollapsed] = useState(false);
  const searchRef = useRef<HTMLInputElement>(null);
  const dragging = useRef(false);

  // 设置加载晚于首帧，拿到后对齐一次。
  useEffect(() => {
    if (settings?.sidebar_width) setWidth(settings.sidebar_width);
  }, [settings?.sidebar_width]);

  // 全局快捷键：⌘K 搜会话（侧栏收着就先展开）、⌘B 收展侧栏、⌘N 新对话、⌘, 设置。
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const mod = IS_MAC ? e.metaKey : e.ctrlKey;
      if (!mod || e.altKey) return;
      const k = e.key.toLowerCase();
      if (k === "k") {
        e.preventDefault();
        setCollapsed(false);
        // 侧栏开着时**同步**聚焦：按下 ⌘K 紧接着打字，延一帧的话头几个字会落到别处。
        // 收着的时候 input 还是 inert，只能等展开那一帧再聚焦。
        const focus = () => {
          searchRef.current?.focus();
          searchRef.current?.select();
        };
        focus();
        if (document.activeElement !== searchRef.current) requestAnimationFrame(focus);
      } else if (k === "b" && !e.shiftKey) {
        e.preventDefault();
        setCollapsed((c) => !c);
      } else if (k === "n" && !e.shiftKey) {
        e.preventDefault();
        newSession();
      } else if (k === ",") {
        e.preventDefault();
        setView("settings");
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [setView]);

  const onDragStart = useCallback((e: React.PointerEvent) => {
    dragging.current = true;
    setResizing(true);
    e.currentTarget.setPointerCapture(e.pointerId);
  }, []);

  const onDragMove = useCallback((e: React.PointerEvent) => {
    if (!dragging.current) return;
    // 往左拖过最小宽度一大截 = 想把它收起来（与 VS Code 的手势一致）。
    if (e.clientX < MIN_W / 2) {
      setCollapsed(true);
      return;
    }
    setCollapsed(false);
    setWidth(Math.min(MAX_W, Math.max(MIN_W, e.clientX)));
  }, []);

  const saveWidth = useCallback(
    (w: number) => {
      const s = useStore.getState().settings;
      if (!s) return;
      const next: AppSettings = { ...s, sidebar_width: w };
      setSettings(next);
      // 存不下就只是下次启动回到旧宽度，不值得打断用户。
      void setAppSettings(next).catch(() => {});
    },
    [setSettings],
  );

  const onDragEnd = useCallback(() => {
    if (!dragging.current) return;
    dragging.current = false;
    setResizing(false);
    // 只在松手时落盘 —— 拖动过程中每一帧都写文件没有意义。
    saveWidth(width);
  }, [width, saveWidth]);

  const models = useModelCatalog();
  const q = query.trim().toLowerCase();
  // 模型的三种写法都能搜到（引用 / 展示名 / 实际名）—— 用户记得住的往往不是
  // 配置里那个块名。
  // 助理对话有自己的入口，不混在项目的会话列表里。
  // 工单的执行对话是秘书手下的活，不是老板的对话：从工作台点进去看，侧栏里不列。
  const tickets = useStore((st) => st.assistant?.tickets);
  const ticketSessions = useMemo(
    () => new Set((tickets ?? []).map((t) => t.session_id).filter(Boolean)),
    [tickets],
  );
  const listed = sessions.filter((s) => s.id !== ASSISTANT_CHAT_ID && !ticketSessions.has(s.id));
  const shown = q
    ? listed.filter(
        (s) =>
          (s.title ?? "").toLowerCase().includes(q) ||
          modelSearchText(s.model, models).includes(q) ||
          s.cwd.toLowerCase().includes(q),
      )
    : listed;

  return (
    <>
      <aside
        // 收起时宽度过渡到 0，内容按原宽度排好、只是被裁掉 —— 不会在动画途中
        // 一路挤压、换行。拖动期间关掉过渡，否则边线会跟不上手。
        style={{ width: collapsed ? 0 : width }}
        aria-hidden={collapsed}
        inert={collapsed}
        className={`carter-sidebar flex shrink-0 flex-col overflow-hidden bg-sidebar [--row-bg:var(--bg-sidebar)] ${
          collapsed ? "" : "border-r border-edge"
        } ${resizing ? "" : "transition-[width] duration-200 ease-[var(--ease-out)]"}`}
      >
        <div style={{ width }} className="flex min-h-0 flex-1 flex-col">
          {/* 品牌行 */}
          <div className="flex items-center gap-2 px-3 pb-2 pt-3">
            <div className="flex size-7 shrink-0 items-center justify-center rounded-lg bg-ink text-[var(--accent-contrast)]">
              <MessageSquare size={14} />
            </div>
            <div className="min-w-0 flex-1">
              <div className="truncate text-sm font-semibold tracking-tight">Carter</div>
              {appInfo && <div className="text-[10px] text-dim">v{appInfo.version}</div>}
            </div>
            <IconButton
              title={`${t("sidebar.collapse")} (${MOD}B)`}
              aria-label={t("sidebar.collapse")}
              onClick={() => setCollapsed(true)}
            >
              <PanelLeftClose size={14} />
            </IconButton>
          </div>

          <div className="px-3 pb-3 pt-1">
            <Button
              variant="primary"
              onClick={newSession}
              title={`${t("sidebar.newChat")} (${MOD}N)`}
              className="group/new w-full"
            >
              <Plus size={14} />
              {t("sidebar.newChat")}
              <kbd className="ml-auto font-sans text-[10px] font-normal opacity-0 transition-opacity group-hover/new:opacity-50">
                {MOD}N
              </kbd>
            </Button>
            <div className="mt-1.5 space-y-0.5">
              <AssistantEntry />
              <TeamEntry />
            </div>
          </div>

          {/* 常驻，不按会话条数隐藏 —— 会话列表短的时候藏起来省不了多少地方，
            却让人以为「这个应用没有搜索」；而且隐藏期间 query 仍然在生效，
            会出现列表被过滤着、却没有输入框可以清空的状态。 */}
          <div className="px-2 pb-2">
            <div className="group/search relative">
              <Search
                size={12}
                className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-dim"
              />
              <Input
                ref={searchRef}
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Escape") {
                    // 第一下清空，第二下（已经空了）把焦点还给页面。
                    if (query) setQuery("");
                    else e.currentTarget.blur();
                  } else if (e.key === "ArrowDown" || e.key === "Enter") {
                    // 从搜索框直接走进结果：↓ 落到第一条，↵ 直接打开第一条。
                    const first = document.querySelector<HTMLElement>("aside [data-session-row]");
                    if (!first) return;
                    e.preventDefault();
                    if (e.key === "Enter") first.click();
                    else first.focus();
                  }
                }}
                placeholder={t("sidebar.search")}
                className="py-1.5 pl-7 pr-12 text-xs"
              />
              {query ? (
                <button
                  onClick={() => {
                    setQuery("");
                    searchRef.current?.focus();
                  }}
                  aria-label={t("sidebar.clearSearch")}
                  className="carter-press absolute right-1.5 top-1/2 -translate-y-1/2 rounded p-0.5 text-dim hover:text-ink"
                >
                  <X size={12} />
                </button>
              ) : (
                <kbd className="pointer-events-none absolute right-2 top-1/2 -translate-y-1/2 font-sans text-[10px] text-dim/60 group-focus-within/search:opacity-0">
                  {MOD}K
                </kbd>
              )}
            </div>
          </div>

          <div className="min-h-0 flex-1 overflow-y-auto px-2 pb-3">
            {listed.length === 0 && (
              <div className="px-2 py-8 text-center text-xs leading-relaxed text-dim">
                {t("sidebar.emptyTitle")}
                <div className="mt-1 text-dim/70">{t("sidebar.emptyHint")}</div>
              </div>
            )}
            {shown.length === 0 && listed.length > 0 && (
              <div className="px-2 py-8 text-center text-xs text-dim">
                {t("sidebar.noMatch", { q: query.trim() })}
                <button
                  onClick={() => setView("settings")}
                  className="mt-1.5 block w-full text-dim/80 underline-offset-2 hover:text-ink hover:underline"
                >
                  {t("sidebar.fullText")}
                </button>
              </div>
            )}
            <ProjectGroups sessions={shown} activeId={sessionId} currentCwd={cwd} query={q} />
          </div>

          {/* 底部：设置 + 主题。设置放在这里而不是顶部导航里 —— 它是「偶尔去一次」
            的地方，占着顶部第一屏的位置不值当；而左下角是这类入口的常规位置。 */}
          <div className="space-y-1.5 border-t border-edge p-2">
            <button
              onClick={() => setView("settings")}
              title={`${t("sidebar.settings")} (${MOD},)`}
              className={`${NAV_ITEM} ${navState(view === "settings")}`}
            >
              <SettingsIcon size={14} />
              {t("sidebar.settings")}
            </button>
            <ThemeToggle />
          </div>
        </div>
      </aside>

      {/* 拖动条。落在 aside 外面，免得被它的 overflow 裁掉。
          命中区 6px 宽、视觉线 1px：好抓，又不显得粗。 */}
      {collapsed ? (
        // 收起后留一条窄轨：最常用的几个入口仍然一下就能点到，
        // 不必为了开个新对话先把整个侧栏拉出来。
        <nav className="flex w-11 shrink-0 flex-col items-center gap-1 border-r border-edge bg-sidebar py-3">
          <IconButton
            onClick={() => setCollapsed(false)}
            title={`${t("sidebar.expand")} (${MOD}B)`}
            aria-label={t("sidebar.expand")}
          >
            <PanelLeftOpen size={15} />
          </IconButton>
          <div className="my-1 h-px w-5 bg-edge" />
          <IconButton
            onClick={newSession}
            title={`${t("sidebar.newChat")} (${MOD}N)`}
            aria-label={t("sidebar.newChat")}
          >
            <Plus size={15} />
          </IconButton>
          <IconButton
            onClick={() => void openSecretaryChat()}
            title={t("sidebar.assistant")}
            aria-label={t("sidebar.assistant")}
          >
            <Radar size={15} />
          </IconButton>
          <IconButton
            onClick={() => setView("team")}
            title={t("sidebar.goals")}
            aria-label={t("sidebar.goals")}
            className={view === "team" ? "bg-ink/[0.08] text-ink" : ""}
          >
            <Target size={15} />
          </IconButton>
          <IconButton
            onClick={() => {
              setCollapsed(false);
              requestAnimationFrame(() => searchRef.current?.focus());
            }}
            title={`${t("sidebar.search")} (${MOD}K)`}
            aria-label={t("sidebar.search")}
          >
            <Search size={15} />
          </IconButton>
          <IconButton
            onClick={() => setView("settings")}
            title={`${t("sidebar.settings")} (${MOD},)`}
            aria-label={t("sidebar.settings")}
            className={`mt-auto ${view === "settings" ? "bg-ink/[0.08] text-ink" : ""}`}
          >
            <SettingsIcon size={15} />
          </IconButton>
        </nav>
      ) : (
        <div
          role="separator"
          aria-orientation="vertical"
          aria-label={t("sidebar.resizeAria")}
          onPointerDown={onDragStart}
          onPointerMove={onDragMove}
          onPointerUp={onDragEnd}
          onPointerCancel={onDragEnd}
          // 双击复位到默认宽度 —— 拖窄了想调回来时不用瞄着拖。
          onDoubleClick={() => {
            setWidth(260);
            saveWidth(260);
          }}
          title={t("sidebar.resizeTip")}
          className="group/resize relative z-10 -ml-[3px] w-1.5 shrink-0 cursor-col-resize"
        >
          <span
            className={`absolute inset-y-0 left-1/2 w-0.5 -translate-x-1/2 transition-colors duration-150 ${
              resizing ? "bg-tone-blue" : "group-hover/resize:bg-edge-strong"
            }`}
          />
        </div>
      )}
    </>
  );
}
