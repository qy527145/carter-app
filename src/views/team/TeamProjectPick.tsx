// 团队页的项目选择：项目切换器、项目清单、空项目时的建目录面板。
//

import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  ArrowRight,
  Check,
  ChevronDown,
  Folder,
  FolderOpen,
  LoaderCircle,
  Plus,
  Sparkles,
  Target,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { type TeamStatus, teamStatus } from "../../lib/api";
import { baseName } from "../../lib/format";
import { tr } from "../../lib/i18nContext";
import { ASSISTANT_CHAT_ID } from "../../lib/sessionOps";
import { toastError } from "../../lib/toast";
import { useStore } from "../../store";

// 从 `TeamPage.tsx` 拆出来 —— 这一组回答的是「在看哪个项目」，与团队本身的
// 任务图、看板、日志没有来往；它只读会话列表与团队目录设置。

/**
 * 能挑的项目：有过对话的目录（按最近用过排）+ 当前正在看的那个。
 *
 * 家目录不算项目 —— 助理对话住在那里，团队目录建在 `~` 下等于把整台机器当成一个
 * 仓库，几乎一定不是本意。真要用，可以走「选择其他目录…」显式挑。
 */
export function useProjects(): string[] {
  const sessions = useStore((s) => s.sessions);
  const home = useStore((s) => s.appInfo?.default_cwd ?? "");
  const teamCwd = useStore((s) => s.teamCwd);
  return useMemo(() => {
    const latest = new Map<string, number>();
    for (const s of sessions) {
      if (s.id === ASSISTANT_CHAT_ID || !s.cwd || s.cwd === home || !s.cwd_exists) continue;
      latest.set(s.cwd, Math.max(latest.get(s.cwd) ?? 0, s.updated_at));
    }
    const out = [...latest].sort((a, b) => b[1] - a[1]).map(([cwd]) => cwd);
    if (teamCwd && !latest.has(teamCwd)) out.unshift(teamCwd);
    return out;
  }, [sessions, home, teamCwd]);
}

/** 弹系统目录选择框。取消返回 `null`。 */
async function pickDirectory(): Promise<string | null> {
  try {
    const dir = await openDialog({
      directory: true,
      multiple: false,
      title: tr("选择项目目录", "Choose a project directory"),
    });
    return typeof dir === "string" && dir ? dir : null;
  } catch (e) {
    toastError(e);
    return null;
  }
}

// ---------------------------------------------------------------------------
// 项目切换
// ---------------------------------------------------------------------------

/**
 * 标题位置就是项目切换器 —— 「我在看哪个项目的团队」是这一页最重要的上下文，
 * 它应当既是标题、又能直接换，而不是要先绕回侧栏开一条那个项目的对话。
 */
export function ProjectSwitcher({
  current,
  teamName,
  onPick,
}: {
  current: string;
  teamName?: string;
  onPick: (cwd: string) => void;
}) {
  const projects = useProjects();
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: PointerEvent) => {
      if (!wrapRef.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    document.addEventListener("pointerdown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("pointerdown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);

  const title = teamName || (current ? baseName(current) : tr("选择项目", "Choose project"));

  return (
    <div ref={wrapRef} className="relative min-w-0">
      <button
        onClick={() => setOpen((o) => !o)}
        title={current || tr("选择要查看的项目", "Choose a project to view")}
        className="flex min-w-0 items-center gap-2 rounded-lg px-1.5 py-1 text-left transition-colors hover:bg-ink/5"
      >
        <div className="flex size-6 shrink-0 items-center justify-center rounded-md bg-ink text-[var(--accent-contrast)]">
          <Target size={13} />
        </div>
        <div className="min-w-0">
          <div className="flex items-center gap-1 text-sm font-semibold tracking-tight">
            <span className="truncate">{title}</span>
            <ChevronDown size={13} className="shrink-0 text-dim" />
          </div>
          {current && (
            <div className="mono max-w-[18rem] truncate text-[10px] text-dim">{current}</div>
          )}
        </div>
      </button>

      {open && (
        <div className="absolute left-0 top-[calc(100%+4px)] z-50 w-[20rem] rounded-xl bg-card py-1 shadow-lift">
          <div className="px-3 pb-1 pt-1.5 text-[10px] font-medium uppercase tracking-wider text-dim">
            {tr("项目", "Projects")}
          </div>
          <ProjectList
            projects={projects}
            current={current}
            onPick={(cwd) => {
              setOpen(false);
              onPick(cwd);
            }}
            dense
          />
        </div>
      )}
    </div>
  );
}

/**
 * 项目列表，每行带团队目录的状态（几个目标 / 没初始化）。
 *
 * 状态是逐个异步查的：查的是磁盘上的 `.carter/`，项目多时一次性等全部回来会让
 * 菜单晚一拍才出现。先出名字，状态随后补上。
 */
export function ProjectList({
  projects,
  current,
  onPick,
  dense = false,
}: {
  projects: string[];
  current: string;
  onPick: (cwd: string) => void;
  dense?: boolean;
}) {
  const [status, setStatus] = useState<Record<string, TeamStatus | null>>({});
  useEffect(() => {
    let alive = true;
    for (const p of projects) {
      teamStatus(p)
        .then((st) => alive && setStatus((m) => ({ ...m, [p]: st })))
        .catch(() => alive && setStatus((m) => ({ ...m, [p]: null })));
    }
    return () => {
      alive = false;
    };
  }, [projects]);

  async function other() {
    const dir = await pickDirectory();
    if (dir) onPick(dir);
  }

  return (
    <div className={dense ? "max-h-80 overflow-y-auto" : ""}>
      {projects.length === 0 && (
        <div className="px-3 py-2 text-xs text-dim">
          {tr("还没有在任何项目里对过话。", "You have not chatted in any project yet.")}
        </div>
      )}
      {projects.map((p) => {
        const st = status[p];
        const active = p === current;
        return (
          <button
            key={p}
            onClick={() => onPick(p)}
            title={p}
            className={`flex w-full items-center gap-2 text-left transition-colors hover:bg-ink/5 ${
              dense ? "px-3 py-1.5" : "rounded-lg px-3 py-2"
            }`}
          >
            <Folder size={13} className={`shrink-0 ${st ? "text-tone-violet" : "text-dim"}`} />
            <div className="min-w-0 flex-1">
              <div
                className={`truncate text-xs ${active ? "font-medium text-ink" : "text-ink/90"}`}
              >
                {st?.name || baseName(p)}
              </div>
              <div className="mono truncate text-[10px] text-dim">{p}</div>
            </div>
            <span className="shrink-0 text-[10px] text-dim">
              {st === undefined
                ? ""
                : st
                  ? tr(`${st.goals} 个目标`, `${st.goals} goals`)
                  : tr("未初始化", "Not set up")}
            </span>
            {active && <Check size={12} className="shrink-0 text-ink" />}
          </button>
        );
      })}
      <div className="my-1 border-t border-edge" />
      <button
        onClick={() => void other()}
        className={`flex w-full items-center gap-2 text-left text-xs text-dim transition-colors hover:bg-ink/5 hover:text-ink ${
          dense ? "px-3 py-1.5" : "rounded-lg px-3 py-2"
        }`}
      >
        <FolderOpen size={13} className="shrink-0" />
        {tr("选择其他目录…", "Choose another directory…")}
      </button>
    </div>
  );
}

/** 还没挑过项目时的落地页：直接把项目列出来，一点就进。 */
export function ChooseProject({ onPick }: { onPick: (cwd: string) => void }) {
  const projects = useProjects();
  return (
    <div className="flex flex-1 items-center justify-center p-8">
      <div className="w-full max-w-lg rounded-2xl bg-card p-5 shadow-soft">
        <div className="mb-1 flex items-center gap-2 text-sm font-semibold">
          <Target size={15} className="text-tone-violet" />
          {tr("看哪个项目的目标与任务？", "Which project's goals and tasks?")}
        </div>
        <p className="mb-3 text-xs leading-relaxed text-dim">
          {tr(
            "目标、任务和看板跟着项目走，存在项目的 .carter/ 目录里，随 git 与团队同步。",
            "Goals, tasks and boards follow the project; they live in its .carter/ directory and sync with git and the team.",
          )}
        </p>
        <div className="-mx-2">
          <ProjectList projects={projects} current="" onPick={onPick} />
        </div>
      </div>
    </div>
  );
}

// ---------------------------------------------------------------------------
// 初始化
// ---------------------------------------------------------------------------

export function InitPanel({
  onInit,
  busy,
  cwd,
  recoverable,
  onRecover,
}: {
  onInit: () => void;
  busy: boolean;
  cwd: string;
  /** git 历史里还有团队目录的痕迹（`.carter/team.json` 等）。 */
  recoverable: boolean;
  onRecover: () => void;
}) {
  return (
    <div className="flex flex-1 items-center justify-center p-8">
      <div className="w-full max-w-lg rounded-2xl bg-card p-6 shadow-soft">
        <div className="mb-1 flex items-center gap-2 text-sm font-semibold">
          <Sparkles size={15} className="text-tone-violet" />
          {tr("这个项目还没有团队目录", "This project has no team directory yet")}
        </div>
        <p className="mb-4 text-xs leading-relaxed text-dim">
          {tr(
            "初始化会在项目里建一个 .carter/ 目录，用来记团队的目标、任务与回顾看板。它会：",
            "Setup creates a .carter/ directory in the project to hold the team's goals, tasks and review boards. It will:",
          )}
        </p>
        <ul className="mb-5 space-y-1.5 text-xs text-dim">
          {[
            tr(
              "确认项目在 git 管理下（没有就 git init）",
              "Make sure the project is under git (run git init if not)",
            ),
            tr(
              "建好目标 / 任务 / 看板的目录结构与内置技能",
              "Create the directory layout for goals / tasks / boards and the built-in skills",
            ),
            tr(
              "把这一份结构提交进 git，团队其他人 clone 下来就有",
              "Commit this structure so teammates get it when they clone",
            ),
            tr(
              "有远端时自动建一个同步观察源，由助理定时拉取",
              "With a remote, add a sync watch source the assistant polls",
            ),
          ].map((t) => (
            <li key={t} className="flex gap-2">
              <ArrowRight size={12} className="mt-0.5 shrink-0 text-dim" />
              {t}
            </li>
          ))}
        </ul>
        <div className="mono mb-4 truncate rounded-md bg-bubble px-2 py-1.5 text-[10px] text-dim">
          {cwd}
        </div>
        <button
          onClick={onInit}
          disabled={busy}
          className="flex w-full items-center justify-center gap-1.5 rounded-lg bg-ink py-2 text-sm font-medium text-[var(--accent-contrast)] transition-opacity hover:opacity-90 disabled:opacity-50"
        >
          {busy ? <LoaderCircle size={14} className="animate-spin" /> : <Plus size={14} />}
          {tr("初始化团队目录", "Set up team directory")}
        </button>
        {/* 团队目录被误删之后，这一页会退化成「还没初始化」—— 而丢掉的目标与任务
            很可能还在 git 历史里。这条是那种时候唯一能找回数据的路。 */}
        {recoverable && (
          <button
            onClick={onRecover}
            className="mt-2 w-full rounded-lg py-1.5 text-xs text-dim transition-colors hover:bg-ink/5 hover:text-ink"
          >
            {tr(
              "这个项目以前有团队目录？从 git 历史找回",
              "Did this project have a team directory before? Recover it from git history",
            )}
          </button>
        )}
      </div>
    </div>
  );
}
