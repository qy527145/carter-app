// 团队协作页：我的 → 任务图 → 看板 → 动态。
//
// ## 四个视图的选择理由
//
// * **我的**（默认）—— 开发成员打开这一页的第一个问题是「我现在该做什么、谁在找我」，
//   不是「整个项目长什么样」。详见 `MineAndLog.tsx`。
// * **任务图** —— 目标是「一件事怎么拆开、谁等谁」，这本质上是一张 DAG。
//   用横向泳道（层 = 依赖深度）而不是纵树：依赖是「从左往右推进」的，横向读起来
//   与「进度条」是同一个方向。父子的缩进画在节点标题上，不参与泳道计算 ——
//   父子是「拆解」，依赖是「先后」，两套约束不该抢同一个轴。
// * **看板** —— 回顾、小结这类一次性的产物。每块是卡特写的一整页 HTML，版式随内容，
//   不再是固定的「几列卡片」；在沙箱里渲染（见 BoardFrame.tsx）。
// * **动态** —— 空提交那条通道的原始记录：谁认领了、谁说了什么。它是唯一一处
//   能看到「为什么这么改」的地方，所以单独给一屏，而不是塞在侧栏角落里。
//
// ## 为什么不用图形库
//
// 节点位置全是确定的（泳道 + 序号），连线是正交折线，用 SVG 画几十条路径比引一个
// 布局引擎更可控，也不会为了「力导向好看」把顺序抖动掉 —— 团队图每次打开都长得
// 不一样，人就记不住东西在哪。

import {
  CircleAlert,
  GitBranch,
  GitMerge,
  Kanban,
  LayoutGrid,
  Link2,
  ListChecks,
  LoaderCircle,
  MessageSquare,
  Plus,
  RefreshCw,
  Sparkles,
  UserRound,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import {
  type TeamBoard,
  type TeamGoal,
  type TeamHealth,
  type TeamOverview,
  type TeamTask,
  teamBoardHtml,
  teamHealth,
  teamInitialize,
  teamOverview,
  teamSetRemote,
  teamSync,
} from "../../lib/api";
import { launchFlight, leaveMain } from "../../lib/flight";
import { baseName } from "../../lib/format";
import { tr } from "../../lib/i18nContext";
import { isImeComposing } from "../../lib/ime";
import { contextSummary, formatContext } from "../../lib/promptContext";
import { openProjectChat, startProjectChat } from "../../lib/sessionOps";
import { newBoardHandoff, taskHandoff } from "../../lib/teamUi";
import { toastError, toastOk } from "../../lib/toast";
import { useStore } from "../../store";
import { BoardFrame } from "./BoardFrame";
import { LogTab, MineTab, markSeen, readSeen, useInbox } from "./MineAndLog";
import { PeopleProvider, usePeople } from "./people";
import { IdentityChip, JoinDialog } from "./peopleUi";
import { TaskDrawer } from "./TaskDrawer";
import { Count, Dot, Empty, HealthChip, IconAction, TabButton } from "./TeamBits";
import { GraphTab } from "./TeamGraphTab";
import { TeamHealthDrawer } from "./TeamHealth";
import { ChooseProject, InitPanel, ProjectSwitcher } from "./TeamProjectPick";

type Tab = "mine" | "graph" | "board" | "log";

export function TeamPage() {
  const cwd = useStore((s) => s.teamCwd);
  // 名单随全景一起刷新：别人的加入是随 git 同步过来的，重读全景时名单也该重读。
  const [nonce, setNonce] = useState(0);
  const bump = useCallback(() => setNonce((n) => n + 1), []);
  return (
    <PeopleProvider cwd={cwd} nonce={nonce}>
      <TeamPageBody onReloaded={bump} />
    </PeopleProvider>
  );
}

function TeamPageBody({ onReloaded }: { onReloaded: () => void }) {
  const cwd = useStore((s) => s.teamCwd);
  const setTeamCwd = useStore((s) => s.setTeamCwd);
  const { people } = usePeople();
  const [data, setData] = useState<TeamOverview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [loading, setLoading] = useState(false);
  const [tab, setTab] = useState<Tab>("mine");
  /** 抽屉里打开的任务（存 id，数据刷新后跟着最新那份走）。 */
  const [opened, setOpened] = useState<{ goal: string; task: string } | null>(null);
  const [joining, setJoining] = useState(false);
  /** 收件箱跟着全景刷新；`fetchInbox` 只在第一次与手动刷新时拉远端，别的时候读本地。 */
  const [inboxNonce, setInboxNonce] = useState(0);
  const [fetchInbox, setFetchInbox] = useState(true);
  const inbox = useInbox(cwd, inboxNonce, fetchInbox);
  const [seen, setSeen] = useState(() => readSeen(cwd));
  const [picked, setPicked] = useState<string | null>(null);
  /** 正在编辑远端地址。`null` = 没打开。 */
  const [remoteDraft, setRemoteDraft] = useState<string | null>(null);
  /** 就绪状态抽屉。 */
  const [healthOpen, setHealthOpen] = useState(false);
  /** header 角标用的那份（只用到计数，不必等全景）。 */
  const [health, setHealth] = useState<TeamHealth | null>(null);

  // 只认最后一次请求的结果：快速换项目时，慢的那个回来不能把新项目的数据盖掉。
  const seq = useRef(0);
  const load = useCallback(async () => {
    if (!cwd) return;
    const mine = ++seq.current;
    setLoading(true);
    // 就绪状态与全景各走各的：`.carter/` 被删掉时全景会失败，而就绪状态恰恰要
    // 在那时告诉人「能找回」。所以它不能跟在 `teamOverview` 的成败后面。
    teamHealth(cwd)
      .then((h) => {
        if (mine === seq.current) setHealth(h);
      })
      .catch(() => {
        if (mine === seq.current) setHealth(null);
      });
    try {
      const next = await teamOverview(cwd);
      if (mine !== seq.current) return;
      setData(next);
      setError(null);
      onReloaded();
      setInboxNonce((n) => n + 1);
    } catch (e) {
      if (mine !== seq.current) return;
      setData(null);
      setError(String(e));
    } finally {
      if (mine === seq.current) setLoading(false);
    }
  }, [cwd, onReloaded]);

  // 换项目：先清掉旧的，别让上一个项目的目标在新标题下闪一帧。
  useEffect(() => {
    setData(null);
    setError(null);
    setPicked(null);
    setRemoteDraft(null);
    setOpened(null);
    setFetchInbox(true);
    setSeen(readSeen(cwd));
    void load();
  }, [load, cwd]);

  // 第一次在这个团队里、git 身份也配好了、还不在名单里：问一次要不要加入。
  // 只问一次（按项目记在本机），点了「以后再说」就不再自动弹 —— 右上角一直有入口。
  useEffect(() => {
    if (!people || people.me || !people.identity || !data) return;
    const key = `carter.team.joinAsked:${cwd}`;
    try {
      if (localStorage.getItem(key)) return;
      localStorage.setItem(key, "1");
    } catch {
      return;
    }
    setJoining(true);
  }, [people, data, cwd]);

  // 看过「我的」或「动态」就算读过：把已读游标推到最新一条。
  useEffect(() => {
    if ((tab !== "mine" && tab !== "log") || inbox.length === 0) return;
    const latest = Math.max(...inbox.map((i) => i.at));
    // 延迟一下再标：刚打开时那几条「新」要让人看见高亮。
    const t = setTimeout(() => {
      markSeen(cwd, latest);
      setSeen(latest);
    }, 4000);
    return () => clearTimeout(t);
  }, [tab, inbox, cwd]);

  const unread = inbox.filter((i) => i.at > seen).length;

  // 团队数据在磁盘上，别处（对话里的模型、git pull）随时会改。回到窗口时对一次。
  useEffect(() => {
    const onFocus = () => void load();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [load]);

  // 「初始化」只在真的没有团队目录时出现 —— 那时后端会拒绝 overview。
  const needsInit =
    error !== null && (error.includes("还没有初始化") || error.includes("初始化过"));

  async function doInit() {
    if (!cwd) return;
    setBusy(true);
    try {
      const out = await teamInitialize(cwd, null);
      const detail = [
        ...out.steps,
        out.commit ? tr(`提交 ${out.commit}`, `Commit ${out.commit}`) : null,
        out.sync_source ? tr("已建同步观察源", "Sync watch source created") : null,
        ...out.warnings,
      ]
        .filter(Boolean)
        .join(" · ");
      toastOk(tr(`团队目录已就绪：${detail}`, `Team directory ready: ${detail}`));
      await load();
    } catch (e) {
      toastError(e);
    } finally {
      setBusy(false);
    }
  }

  async function doSync() {
    setBusy(true);
    try {
      toastOk(await teamSync(cwd));
      // 同步本身已经拉过事件，收件箱读本地即可。
      setFetchInbox(false);
      await load();
    } catch (e) {
      toastError(e);
    } finally {
      setBusy(false);
    }
  }

  async function doSetRemote() {
    if (!cwd || remoteDraft === null) return;
    setBusy(true);
    try {
      toastOk(await teamSetRemote(cwd, remoteDraft));
      setRemoteDraft(null);
      await load();
    } catch (e) {
      toastError(e);
    } finally {
      setBusy(false);
    }
  }

  const activeGoal = useMemo(() => {
    if (!data) return null;
    return data.goals.find((g) => g.id === picked) ?? data.goals[0] ?? null;
  }, [data, picked]);

  const openTask = useCallback((goal: TeamGoal, task: TeamTask) => {
    setOpened({ goal: goal.id, task: task.id });
  }, []);
  const drawer = useMemo(() => {
    if (!opened || !data) return null;
    const goal = data.goals.find((g) => g.id === opened.goal);
    const task = goal?.tasks.find((t) => t.id === opened.task);
    return goal && task ? { goal, task } : null;
  }, [opened, data]);

  // 最后点下的按钮：卡片从它身上飞出去。这样十来个入口都不用各自往外传位置。
  const lastPressed = useRef<Element | null>(null);

  /** 带话 → 在这个项目里开新对话并摆进输入框；不带话 → 回到最近那条。 */
  const askCarter = useCallback(
    (draft?: string) => {
      if (!cwd) return;
      if (draft === undefined) {
        leaveMain(() => void openProjectChat(cwd));
        return;
      }
      launchFlight(lastPressed.current, contextSummary(draft));
      leaveMain(() => void startProjectChat(cwd, draft));
    },
    [cwd],
  );

  return (
    <div
      className="flex min-h-0 flex-1 flex-col"
      onClickCapture={(e) => {
        lastPressed.current = (e.target as Element).closest("button");
      }}
    >
      <header className="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-2 border-b border-edge px-5 py-2.5">
        <ProjectSwitcher current={cwd} teamName={data?.name} onPick={setTeamCwd} />

        {data && (
          <div className="flex items-center gap-1 rounded-lg bg-card p-0.5">
            <TabButton
              active={tab === "mine"}
              onClick={() => setTab("mine")}
              icon={<UserRound size={12} />}
            >
              {tr("我的", "Mine")}
              {unread > 0 && <Dot n={unread} />}
            </TabButton>
            <TabButton
              active={tab === "graph"}
              onClick={() => setTab("graph")}
              icon={<GitBranch size={12} />}
            >
              {tr("任务图", "Tasks")}
            </TabButton>
            <TabButton
              active={tab === "board"}
              onClick={() => setTab("board")}
              icon={<Kanban size={12} />}
            >
              {tr("看板", "Boards")}
              {data.boards.length > 0 && <Count n={data.boards.length} />}
            </TabButton>
            <TabButton
              active={tab === "log"}
              onClick={() => setTab("log")}
              icon={<ListChecks size={12} />}
            >
              {tr("动态", "Activity")}
            </TabButton>
          </div>
        )}

        <div className="ml-auto flex items-center gap-1.5">
          {cwd && (
            <HealthChip
              health={health}
              onClick={() => setHealthOpen(true)}
              onJoining={health?.team_root === null && needsInit}
            />
          )}
          {data &&
            (data.remote ? (
              <button
                onClick={() => setRemoteDraft(data.remote ?? "")}
                title={`${data.remote}\n${tr("点击修改", "Click to edit")}`}
                className="mono hidden max-w-[16rem] truncate text-[10px] text-dim transition-colors hover:text-ink xl:block"
              >
                {data.remote}
              </button>
            ) : (
              <button
                onClick={() => setRemoteDraft("")}
                title={tr(
                  "团队数据目前只在本地。填一个仓库地址，别人就能同步到了。",
                  "Team data is local-only for now. Add a repository URL so others can sync.",
                )}
                className="flex items-center gap-1 rounded-full bg-tone-orange-soft px-2 py-1 text-[10px] text-tone-orange transition-opacity hover:opacity-80"
              >
                <Link2 size={11} />
                {tr("配远端", "Set remote")}
              </button>
            ))}
          {data && <IdentityChip cwd={cwd} onJoin={() => setJoining(true)} />}
          {data && (
            <>
              <IconAction
                onClick={() => {
                  setFetchInbox(true);
                  void load();
                }}
                title={tr("重新读取（顺带拉一次新消息）", "Reload (and pull new messages)")}
              >
                <RefreshCw size={13} className={loading ? "animate-spin" : ""} />
              </IconAction>
              <IconAction
                onClick={() => void doSync()}
                title={
                  data.remote
                    ? tr(
                        `同步远端 ${data.remote}（只做快进）`,
                        `Sync remote ${data.remote} (fast-forward only)`,
                      )
                    : tr("同步远端（还没配远端）", "Sync remote (none configured)")
                }
              >
                <GitMerge size={13} className={busy ? "animate-pulse" : ""} />
              </IconAction>
            </>
          )}
          {cwd && (
            <button
              onClick={() => askCarter()}
              title={tr(
                `打开 ${baseName(cwd)} 最近的一条对话`,
                `Open the latest chat in ${baseName(cwd)}`,
              )}
              className="flex items-center gap-1 rounded-md px-2 py-1 text-xs text-dim transition-colors hover:bg-ink/5 hover:text-ink"
            >
              <MessageSquare size={12} />
              {tr("去对话", "To chat")}
            </button>
          )}
        </div>
      </header>

      {!cwd ? (
        <ChooseProject onPick={setTeamCwd} />
      ) : needsInit ? (
        <InitPanel
          onInit={doInit}
          busy={busy}
          cwd={cwd}
          recoverable={(health?.checks.find((c) => c.id === "files")?.paths.length ?? 0) > 0}
          onRecover={() => setHealthOpen(true)}
        />
      ) : error ? (
        <div className="p-6 text-sm text-danger">{error}</div>
      ) : !data ? (
        <div className="flex flex-1 items-center justify-center text-sm text-dim">
          <LoaderCircle size={14} className="mr-2 animate-spin" />
          {tr(
            `正在读取 ${baseName(cwd)} 的团队目录…`,
            `Reading the team directory in ${baseName(cwd)}…`,
          )}
        </div>
      ) : (
        <div className="min-h-0 flex-1 overflow-y-auto">
          {remoteDraft !== null && (
            <div className="mx-5 mt-4 rounded-xl bg-card p-3 shadow-soft">
              <div className="mb-1.5 flex items-center gap-1.5 text-xs font-medium">
                <Link2 size={12} />
                {tr("团队同步的远端仓库", "Remote repository for team sync")}
              </div>
              <p className="mb-2 text-[11px] leading-relaxed text-dim">
                {tr(
                  "所有人指向同一个 git 仓库，目标与任务才能互相同步。远端不必叫 origin，已有的任何一个都会被用上；配好之后会立刻把当前分支推上去。",
                  "Everyone points at the same git repository so goals and tasks stay in sync. It need not be called origin — any existing remote is used; the current branch is pushed right after saving.",
                )}
              </p>
              <div className="flex gap-1.5">
                <input
                  autoFocus
                  value={remoteDraft}
                  onChange={(e) => setRemoteDraft(e.target.value)}
                  onKeyDown={(e) => {
                    if (isImeComposing(e)) return;
                    if (e.key === "Enter") void doSetRemote();
                    if (e.key === "Escape") setRemoteDraft(null);
                  }}
                  placeholder="git@github.com:acme/team.git"
                  className="mono min-w-0 flex-1 rounded-md bg-bubble px-2 py-1.5 text-[11px] outline-none"
                />
                <button
                  onClick={() => void doSetRemote()}
                  disabled={busy || remoteDraft.trim() === ""}
                  className="shrink-0 rounded-md bg-ink px-3 py-1.5 text-[11px] font-medium text-[var(--accent-contrast)] transition-opacity hover:opacity-90 disabled:opacity-40"
                >
                  {tr("保存并推送", "Save and push")}
                </button>
                <button
                  onClick={() => setRemoteDraft(null)}
                  className="shrink-0 rounded-md px-2 py-1.5 text-[11px] text-dim transition-colors hover:bg-ink/5 hover:text-ink"
                >
                  {tr("取消", "Cancel")}
                </button>
              </div>
            </div>
          )}

          {data.warnings.length > 0 && (
            <div className="mx-5 mt-4 rounded-lg bg-warn-bg px-3 py-2 text-[11px] text-ink">
              <div className="mb-0.5 flex items-center gap-1.5 font-medium">
                <CircleAlert size={12} />
                {tr(
                  `${data.warnings.length} 个文件读不出来`,
                  `${data.warnings.length} files could not be read`,
                )}
              </div>
              {data.warnings.map((w) => (
                <div key={w} className="mono truncate text-dim">
                  {w}
                </div>
              ))}
            </div>
          )}

          {tab === "mine" && (
            <MineTab
              data={data}
              inbox={inbox}
              seen={seen}
              onOpenTask={openTask}
              onHandoff={(g, t) => askCarter(taskHandoff(g, t))}
              onJoin={() => setJoining(true)}
            />
          )}
          {tab === "graph" && (
            <GraphTab
              cwd={cwd}
              data={data}
              goal={activeGoal}
              onPick={setPicked}
              onAsk={askCarter}
              onOpenTask={openTask}
              onChanged={() => void load()}
            />
          )}
          {tab === "board" && (
            <BoardTab cwd={cwd} boards={data.boards} version={data} onAsk={askCarter} />
          )}
          {tab === "log" && (
            <LogTab
              cwd={cwd}
              data={data}
              inbox={inbox}
              seen={seen}
              onChanged={() => void load()}
              onOpenTask={openTask}
              onNeedJoin={() => setJoining(true)}
            />
          )}
        </div>
      )}

      {drawer && data && (
        <TaskDrawer
          cwd={cwd}
          task={drawer.task}
          goal={drawer.goal}
          events={data.events}
          onClose={() => setOpened(null)}
          onChanged={() => void load()}
          onAsk={askCarter}
          onNeedJoin={() => setJoining(true)}
        />
      )}
      {joining && <JoinDialog cwd={cwd} onClose={() => setJoining(false)} />}
      {healthOpen && cwd && (
        <TeamHealthDrawer
          cwd={cwd}
          onClose={() => setHealthOpen(false)}
          onRepaired={() => void load()}
          onConfigureRemote={() => setRemoteDraft(data?.remote ?? "")}
        />
      )}
    </div>
  );
}

// ---------------------------------------------------------------------------
// 看板
// ---------------------------------------------------------------------------

/**
 * 看板：左边一列看板名，右边是选中那一块的整页 HTML（沙箱里渲染，见 BoardFrame）。
 *
 * 正文按需取：全景里只有元信息。`version` 跟着全景刷新变 —— 回到窗口、同步之后
 * 全景会重拉一次，正文也跟着重读，别人刚推上来的改动立刻能看到。
 */
function BoardTab({
  cwd,
  boards,
  version,
  onAsk,
}: {
  cwd: string;
  boards: TeamBoard[];
  version: unknown;
  onAsk: (draft?: string) => void;
}) {
  const [picked, setPicked] = useState<string | null>(null);
  const active = boards.find((b) => b.id === picked) ?? boards[boards.length - 1] ?? null;
  const [page, setPage] = useState<{ id: string; html: string } | null>(null);
  const [error, setError] = useState<string | null>(null);

  // version：团队数据每次重读全景时 +1，看板内容可能刚被别人改过。
  // biome-ignore lint/correctness/useExhaustiveDependencies: version 是重读的触发器，正文只认 active.id
  useEffect(() => {
    if (!active) return;
    let live = true;
    teamBoardHtml(cwd, active.id)
      .then((html) => {
        if (!live) return;
        // 内容没变就不换对象：srcdoc 一变 iframe 就重载，滚动位置与页面状态全丢。
        setPage((prev) =>
          prev?.id === active.id && prev.html === html ? prev : { id: active.id, html },
        );
        setError(null);
      })
      .catch((e) => live && setError(String(e)));
    return () => {
      live = false;
    };
  }, [cwd, active?.id, version]);

  if (!active) {
    return (
      <Empty
        icon={<LayoutGrid size={20} />}
        title={tr("还没有看板", "No boards yet")}
        hint={tr(
          "看板是一整页由卡特排版的页面：回顾、阶段小结、风险盘点、方案对比都行。",
          "A board is a full page laid out by Carter: a review, a phase summary, a risk rundown, an option comparison.",
        )}
        action={tr("让卡特建一块看板", "Have Carter create a board")}
        onAction={() => onAsk(newBoardHandoff(boards))}
      />
    );
  }
  return (
    <div className="flex min-h-full flex-col gap-4 p-5 lg:flex-row">
      <div className="w-full shrink-0 space-y-0.5 lg:w-[12rem]">
        {[...boards].reverse().map((b) => (
          <button
            key={b.id}
            onClick={() => setPicked(b.id)}
            className={`block w-full rounded-lg px-2.5 py-1.5 text-left transition-colors ${
              b.id === active.id ? "bg-card shadow-soft" : "hover:bg-ink/[0.04]"
            }`}
          >
            <div className="truncate text-xs font-medium">{b.title}</div>
            <div className="mono truncate text-[10px] text-dim">
              {b.id}
              {b.goal_id && ` · ${b.goal_id}`}
            </div>
          </button>
        ))}
        <button
          onClick={() =>
            onAsk(
              formatContext({
                kind: "board",
                title: active.title,
                body: tr(
                  `帮我改一下看板「${active.title}」（${active.id}）。`,
                  `Please edit the board "${active.title}" (${active.id}).`,
                ),
              }),
            )
          }
          className="mt-2 flex w-full items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-[11px] text-dim transition-colors hover:bg-ink/[0.04] hover:text-ink"
        >
          <Sparkles size={12} />
          {tr("让卡特改这块看板", "Have Carter edit this board")}
        </button>
        <button
          onClick={() => onAsk(newBoardHandoff(boards))}
          className="flex w-full items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-[11px] text-dim transition-colors hover:bg-ink/[0.04] hover:text-ink"
        >
          <Plus size={12} />
          {tr("新建看板", "New board")}
        </button>
      </div>
      <div className="min-w-0 flex-1">
        {error ? (
          <div className="rounded-xl bg-card p-4 text-xs text-danger">{error}</div>
        ) : page?.id === active.id ? (
          <BoardFrame html={page.html} title={active.title} />
        ) : (
          <div className="flex items-center justify-center py-24 text-xs text-dim">
            <LoaderCircle size={14} className="mr-2 animate-spin" />
            {tr("正在读取看板…", "Reading the board…")}
          </div>
        )}
      </div>
    </div>
  );
}

// ---------------------------------------------------------------------------
// 动态
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// 小件
// ---------------------------------------------------------------------------

/** 空状态：说清这里会放什么，并给一个能直接把事办了的按钮。 */
