// 团队页的任务图：目标卡片、依赖图、目标下的任务编排。
//
import { Plus, Sparkles, Target } from "lucide-react";
import { useMemo, useState } from "react";
import type { TeamGoal, TeamOverview, TeamTask } from "../../lib/api";
import { tNow } from "../../lib/i18n";
import { tr } from "../../lib/i18nContext";
import { formatContext } from "../../lib/promptContext";
import { newGoalHandoff, personName, priorityTone, statusTone } from "../../lib/teamUi";
import { DependencyGraph } from "./DependencyGraph";
import { BoardView, GRAPH_VIEWS, ListView, TimelineView, useGraphView } from "./GraphViews";
import { usePeople } from "./people";
import { PersonAvatar } from "./peopleUi";
import { Empty, FilterChip, Progress, Ring } from "./TeamBits";

// 从 `TeamPage.tsx` 拆出来 —— 图与看板是两种读法，各自的布局与交互都不小，
// 放在同一文件里时改目标的选中态要翻过整张看板。

// ---------------------------------------------------------------------------
// 任务图
// ---------------------------------------------------------------------------

export function GraphTab({
  cwd,
  data,
  goal,
  onPick,
  onAsk,
  onOpenTask,
  onChanged,
}: {
  cwd: string;
  data: TeamOverview;
  goal: TeamGoal | null;
  onPick: (id: string) => void;
  onAsk: (draft?: string) => void;
  onOpenTask: (goal: TeamGoal, task: TeamTask) => void;
  onChanged: () => void;
}) {
  if (data.goals.length === 0) {
    return (
      <Empty
        icon={<Target size={20} />}
        title={tr("还没有目标", "No goals yet")}
        hint={tr(
          "目标由卡特在对话里帮你建：说清要做成什么，它会拆成任务、理好先后。",
          "Carter builds goals with you in chat: say what needs to be done and it breaks it into tasks and orders them.",
        )}
        action={tr("让卡特建一个目标", "Have Carter create a goal")}
        onAction={() => onAsk(newGoalHandoff())}
      />
    );
  }

  return (
    <div className="flex min-h-0 flex-col lg:flex-row">
      {/* 目标列 */}
      <div className="w-full shrink-0 border-b border-edge p-3 lg:w-[15rem] lg:border-b-0 lg:border-r">
        <div className="mb-2 flex items-center justify-between px-1">
          <span className="text-[10px] font-medium uppercase tracking-wider text-dim">
            {tr(`目标 · ${data.goals.length}`, `Goals · ${data.goals.length}`)}
          </span>
          {/* 有目标之后也得能再加 —— 先开一条对话把「要做成什么」说清楚，让卡特建。 */}
          <button
            onClick={() => onAsk(newGoalHandoff())}
            title={tr("让卡特新建目标", "Have Carter create a goal")}
            aria-label={tr("让卡特新建目标", "Have Carter create a goal")}
            className="flex items-center gap-0.5 rounded-md px-1 py-0.5 text-[10px] text-dim transition-colors hover:bg-ink/5 hover:text-ink"
          >
            <Plus size={11} />
            {tr("新建", "New")}
          </button>
        </div>
        <div className="flex gap-1.5 overflow-x-auto lg:block lg:space-y-1.5 lg:overflow-visible">
          {data.goals.map((g) => (
            <GoalCard key={g.id} goal={g} active={goal?.id === g.id} onClick={() => onPick(g.id)} />
          ))}
        </div>
      </div>

      {/* 图 */}
      <div className="min-w-0 flex-1 p-5">
        {goal ? (
          <GoalGraph
            cwd={cwd}
            goal={goal}
            onAsk={onAsk}
            onOpenTask={onOpenTask}
            onChanged={onChanged}
          />
        ) : null}
      </div>
    </div>
  );
}

export function GoalCard({
  goal,
  active,
  onClick,
}: {
  goal: TeamGoal;
  active: boolean;
  onClick: () => void;
}) {
  const tone = statusTone(goal.status);
  return (
    <button
      onClick={onClick}
      className={`w-[14rem] shrink-0 rounded-xl p-2.5 text-left lg:w-full transition-colors ${
        active ? "bg-card shadow-soft" : "hover:bg-ink/[0.04]"
      }`}
    >
      <div className="mb-1 flex items-center gap-1.5">
        <span className="size-1.5 shrink-0 rounded-full" style={{ background: tone.fg }} />
        <span className="truncate text-xs font-medium">{goal.title}</span>
      </div>
      <div className="mb-1.5 flex items-center gap-1.5 text-[10px] text-dim">
        <span style={{ color: priorityTone(goal.priority).fg }}>{goal.priority}</span>
        <span>·</span>
        <span>{tone.label}</span>
        <span>·</span>
        <span className="tabular-nums">
          {goal.counts.done}/{goal.counts.total - goal.counts.dropped}
        </span>
      </div>
      <Progress value={goal.percent} tone={tone.fg} />
    </button>
  );
}

export function GoalGraph({
  cwd,
  goal,
  onAsk,
  onOpenTask,
  onChanged,
}: {
  cwd: string;
  goal: TeamGoal;
  onAsk: (draft?: string) => void;
  onOpenTask: (goal: TeamGoal, task: TeamTask) => void;
  /** 在图上直接改了状态之后让团队页重读（看板拖拽、清单勾选）。 */
  onChanged: () => void;
}) {
  const { people } = usePeople();
  // 按人筛：只看某个人的任务（其余的在依赖图上淡出而不是藏起来 —— 依赖关系还要
  // 看得见；另外三种视图里直接藏起来，因为它们本来就是一列一列过一遍用的）。
  // `null` = 全部，`""` = 没人负责的。
  const [who, setWho] = useState<string | null>(null);
  const [view, setView] = useGraphView();
  const assignees = useMemo(() => {
    const seen = new Map<string, number>();
    for (const t of goal.tasks)
      if (t.assignee) seen.set(t.assignee, (seen.get(t.assignee) ?? 0) + 1);
    return [...seen];
  }, [goal.tasks]);

  return (
    <div className="min-w-0">
      <div className="mb-3 flex flex-wrap items-end justify-between gap-2">
        <div className="min-w-0">
          <h2 className="truncate text-[16px] font-semibold tracking-tight">{goal.title}</h2>
          {goal.description && (
            <p className="mt-0.5 max-w-2xl text-xs leading-relaxed text-dim">{goal.description}</p>
          )}
        </div>
        <div className="flex items-center gap-2 text-[11px] text-dim">
          <Ring value={goal.percent} />
          <span className="tabular-nums">
            {tr(
              `${goal.counts.done}/${goal.counts.total - goal.counts.dropped} 完成`,
              `${goal.counts.done}/${goal.counts.total - goal.counts.dropped} done`,
            )}
          </span>
          {goal.counts.blocked > 0 && (
            <span style={{ color: "var(--tone-orange)" }}>
              {tr(`${goal.counts.blocked} 受阻`, `${goal.counts.blocked} blocked`)}
            </span>
          )}
          {goal.counts.doing > 0 && (
            <span style={{ color: "var(--tone-blue)" }}>
              {tr(`${goal.counts.doing} 进行中`, `${goal.counts.doing} in progress`)}
            </span>
          )}
          <button
            onClick={() =>
              onAsk(
                formatContext({
                  kind: "goal",
                  title: goal.title,
                  body:
                    goal.tasks.length === 0
                      ? tr(
                          `把目标「${goal.title}」（${goal.id}）拆成任务，理好依赖。`,
                          `Break the goal "${goal.title}" (${goal.id}) into tasks and wire up the dependencies.`,
                        )
                      : tr(
                          `看一下目标「${goal.title}」（${goal.id}）的进展，接下来该推进哪件？`,
                          `Look at the progress of the goal "${goal.title}" (${goal.id}) — what should we push next?`,
                        ),
                }),
              )
            }
            className="ml-1 flex items-center gap-1 rounded-md bg-ink/5 px-2 py-1 text-[11px] text-dim transition-colors hover:bg-ink/10 hover:text-ink"
          >
            <Sparkles size={11} />
            {goal.tasks.length === 0
              ? tr("让卡特拆解", "Let Carter break it down")
              : tr("问问卡特", "Ask Carter")}
          </button>
        </div>
      </div>

      {/* 视图切换。四种排法回答四个不同的问题（见 GraphViews.tsx 开头），
          放在按人筛上面一行：先定「怎么看」，再定「看谁」。 */}
      {goal.tasks.length > 0 && (
        <div className="mb-3 flex flex-wrap items-center gap-2">
          <div
            className="flex items-center gap-0.5 rounded-lg bg-card p-0.5"
            role="tablist"
            aria-label={tr("任务图视图", "Task graph view")}
          >
            {GRAPH_VIEWS.map((v) => {
              const Icon = v.icon;
              const active = view === v.id;
              return (
                <button
                  key={v.id}
                  role="tab"
                  aria-selected={active}
                  onClick={() => setView(v.id)}
                  className={`carter-press flex items-center gap-1 rounded-md px-2 py-1 text-[11px] transition-colors ${
                    active
                      ? "bg-elevated font-medium text-ink shadow-soft"
                      : "text-dim hover:text-ink"
                  }`}
                >
                  <Icon size={11} />
                  {tNow(v.label)}
                </button>
              );
            })}
          </div>
        </div>
      )}

      {assignees.length > 0 && (
        <div className="mb-3 flex flex-wrap items-center gap-1 text-[11px]">
          <span className="mr-1 text-[10px] text-dim">{tr("按人看", "By person")}</span>
          <FilterChip active={who === null} onClick={() => setWho(null)}>
            {tr("全部", "All")}
          </FilterChip>
          {assignees.map(([a, n]) => (
            <FilterChip key={a} active={who === a} onClick={() => setWho(who === a ? null : a)}>
              <PersonAvatar person={a} size={13} />
              {people?.me === a ? tr("我", "Me") : personName(people, a)}
              <span className="tabular-nums opacity-60">{n}</span>
            </FilterChip>
          ))}
          <FilterChip active={who === ""} onClick={() => setWho(who === "" ? null : "")}>
            {tr("没人负责", "Unassigned")}
          </FilterChip>
        </div>
      )}

      {goal.tasks.length === 0 ? (
        <div className="rounded-xl bg-card p-6 text-center text-xs text-dim">
          {tr(
            "这个目标还没有任务。点右上角「让卡特拆解」，它会开一条新对话拆好。",
            "This goal has no tasks yet. Use “Let Carter break it down” at the top right and it works it out in a new chat.",
          )}
        </div>
      ) : view === "lanes" ? (
        <DependencyGraph goal={goal} who={who} onOpen={(t) => onOpenTask(goal, t)} onAsk={onAsk} />
      ) : view === "board" ? (
        <BoardView
          cwd={cwd}
          goal={goal}
          who={who}
          onOpen={(t) => onOpenTask(goal, t)}
          onChanged={onChanged}
          onAsk={onAsk}
        />
      ) : view === "list" ? (
        <ListView
          cwd={cwd}
          goal={goal}
          who={who}
          onOpen={(t) => onOpenTask(goal, t)}
          onAsk={onAsk}
          onChanged={onChanged}
        />
      ) : (
        <TimelineView goal={goal} who={who} onOpen={(t) => onOpenTask(goal, t)} onAsk={onAsk} />
      )}
    </div>
  );
}
