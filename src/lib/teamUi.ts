// 目标 / 任务 / 看板的共用工具：状态色、进度环、时间的说法。
//
// 这些是**纯函数与常量**，单独放一个文件是为了让三个地方（主页面、消息框下方的
// 待办条、任务详情抽屉）说的是同一套话。状态色散落三处时，最容易出现「同一件事
// 在列表里是橙色、在抽屉里是蓝色」—— 那不叫设计，那叫没设计。

import type { TeamEvent, TeamGoal, TeamMember, TeamPeople, TeamTask, TeamTodo } from "./api";
import { tr } from "./i18nContext";
import { formatContext, type PromptContext } from "./promptContext";

/**
 * 一个任务 → 一枚上下文卡片。
 *
 * 待办条上的勾选和看板上的「交给卡特」都走这里：它们摆进输入框的是同一件事，
 * 身份（`ref`）和模型收到的内容都该一样，否则同一个任务能在框里摆出两张。
 */
export function taskCard(
  t: Pick<
    TeamTodo,
    "id" | "title" | "status_label" | "blocked_reason" | "waiting_on" | "goal_id" | "goal_title"
  >,
): PromptContext {
  return {
    kind: "task",
    // 身份用任务 id，不用正文：正文里有「当前状态」，任务一推进就会变。
    ref: t.id,
    title: t.title,
    body: tr(
      `接着做这个任务：\n\n` +
        `- 任务：${t.title}\n` +
        `- 任务 id：${t.id}\n` +
        `- 所属目标：${t.goal_title}（${t.goal_id}）\n` +
        `- 当前状态：${t.status_label}\n` +
        (t.blocked_reason ? `- 受阻原因：${t.blocked_reason}\n` : "") +
        (t.waiting_on > 0 ? `- 还有 ${t.waiting_on} 个前置没完成\n` : "") +
        `\n先看一眼任务的具体要求（acceptance 里写了验收标准），再动手。`,
      `Continue with this task:\n\n` +
        `- Task: ${t.title}\n` +
        `- Task id: ${t.id}\n` +
        `- Goal: ${t.goal_title} (${t.goal_id})\n` +
        `- Status: ${t.status_label}\n` +
        (t.blocked_reason ? `- Blocked: ${t.blocked_reason}\n` : "") +
        (t.waiting_on > 0 ? `- ${t.waiting_on} prerequisites not done yet\n` : "") +
        `\nRead the task's requirements first (acceptance holds the acceptance criteria), then start.`,
    ),
  };
}

/** 「把这个任务交给卡特」带上的上下文。 */
export function taskHandoff(goal: TeamGoal, task: TeamTask): string {
  return formatContext(
    taskCard({
      ...task,
      waiting_on: task.waiting_on.length,
      goal_id: goal.id,
      goal_title: goal.title,
    }),
  );
}

/**
 * 「让卡特建一块看板」。
 *
 * 走上下文卡片而不是裸一句话：卡片那头带着「要建的是看板」这个类型，输入框里是
 * 一枚能一眼认出形状的标签，模型收到的也是一段结构化的说明。以前这里传的是普通
 * 字符串，于是同一个入口在空状态和侧栏里长得不一样 —— 一处是卡片，一处是裸文本。
 */
export function newBoardHandoff(boards: { title: string }[]): string {
  return formatContext({
    kind: "board",
    title: tr("新建看板", "New board"),
    body: tr(
      `帮我建一块看板。\n\n` +
        (boards.length > 0
          ? `目前已经有 ${boards.length} 块：${boards
              .slice(0, 5)
              .map((b) => `「${b.title}」`)
              .join("、")}${boards.length > 5 ? " 等" : ""}，新建的要和它们不重复。\n`
          : "") +
        `\n先用 board_list 看一眼现有的，再想清楚这一块要回答什么问题，然后 board_new 建出来。` +
        `\n内容我在这条消息里补：要回顾哪一段、想看清什么。`,
      `Create a board for me.\n\n` +
        (boards.length > 0
          ? `There are already ${boards.length}: ${boards
              .slice(0, 5)
              .map((b) => `“${b.title}”`)
              .join(
                ", ",
              )}${boards.length > 5 ? " and more" : ""}; the new one should not overlap.\n`
          : "") +
        `\nLook at the existing ones with board_list first, decide what question this board answers, then create it with board_new.` +
        `\nI will fill in the content in this message: which period to review, what I want to see clearly.`,
    ),
  });
}

/** 「让卡特建一个目标」。与看板同理：走卡片，不走裸文本。 */
export function newGoalHandoff(): string {
  return formatContext({
    kind: "goal",
    title: tr("新建目标", "New goal"),
    body: tr(
      `帮我在团队目录里建一个目标。\n\n` +
        `先把要做成什么说清楚（我在这条消息里补），再拆成任务、理好依赖。` +
        `\n任务要具体到「谁做完算完」，验收标准写进 acceptance。`,
      `Create a goal in the team directory for me.\n\n` +
        `First spell out what "done" looks like (I will fill it in this message), then break it into tasks and wire up dependencies.` +
        `\nTasks must be specific about who finishing means done; put acceptance criteria in acceptance.`,
    ),
  });
}

/** 任务 / 目标状态 → 语义色。用 body 上的 CSS 变量，两套主题各自成立。 */
export function statusTone(status: string): {
  fg: string;
  bg: string;
  label: string;
} {
  switch (status) {
    case "doing":
    case "active":
      return {
        fg: "var(--tone-blue)",
        bg: "var(--tone-blue-soft)",
        label: tr("进行中", "In progress"),
      };
    case "blocked":
      return {
        fg: "var(--tone-orange)",
        bg: "var(--tone-orange-soft)",
        label: tr("受阻", "Blocked"),
      };
    case "done":
      return { fg: "var(--tone-green)", bg: "var(--tone-green-soft)", label: tr("已完成", "Done") };
    case "dropped":
      return { fg: "var(--text-dim)", bg: "var(--bubble)", label: tr("已放弃", "Dropped") };
    case "archived":
      return { fg: "var(--text-dim)", bg: "var(--bubble)", label: tr("已归档", "Archived") };
    case "paused":
      return {
        fg: "var(--tone-violet)",
        bg: "var(--tone-violet-soft)",
        label: tr("搁置", "On hold"),
      };
    default:
      return { fg: "var(--text-dim)", bg: "var(--bubble)", label: tr("待办", "To do") };
  }
}

/** 优先级 → 色。P0 用红（真会烧起来的那种），P1 橙，其余中性。 */
export function priorityTone(p: string): { fg: string } {
  switch (p) {
    case "P0":
      return { fg: "var(--danger)" };
    case "P1":
      return { fg: "var(--tone-orange)" };
    case "P2":
      return { fg: "var(--tone-blue)" };
    default:
      return { fg: "var(--text-dim)" };
  }
}

/**
 * 从 `名字 <邮箱>` 里取显示名。
 *
 * 团队成员的身份就是 git 提交里的那一串，界面上一律只显示名字 —— 邮箱在
 * 悬浮提示里给。邮箱全露出来会让一行字长得不像人名。
 */
export function displayName(identity: string | null | undefined): string {
  if (!identity) return "";
  const at = identity.indexOf("<");
  return (at > 0 ? identity.slice(0, at) : identity).trim() || identity.trim();
}

/** 同一个人在两台机器上配的邮箱大小写可能不一样，比较时统一小写。 */
export function samePerson(a: string | null | undefined, b: string | null | undefined): boolean {
  if (!a || !b) return false;
  return a.trim().toLowerCase() === b.trim().toLowerCase();
}

/**
 * 头像色：从邮箱哈希出一个稳定的色相。
 *
 * 不用随机数、不用顺序索引 —— 同一个人在任何地方、任何时候都该是同一个颜色，
 * 否则「那个蓝色的谁」这种说法在团队里就失效了。
 */
export function avatarHue(identity: string | null | undefined): number {
  const s = (identity ?? "").trim().toLowerCase();
  let h = 0;
  for (let i = 0; i < s.length; i++) {
    h = (h * 31 + s.charCodeAt(i)) % 360;
  }
  return h;
}

/** 相对时间。团队成员看的是「三小时前」，不是「2026-11-03 09:12」。 */
export function since(ms: number | null | undefined, now = Date.now()): string {
  if (!ms) return "";
  const d = now - ms;
  if (d < 0) return tr("刚刚", "just now");
  const min = Math.floor(d / 60_000);
  if (min < 1) return tr("刚刚", "just now");
  if (min < 60) return tr(`${min} 分钟前`, `${min} min ago`);
  const h = Math.floor(min / 60);
  if (h < 24) return tr(`${h} 小时前`, `${h} h ago`);
  const days = Math.floor(h / 24);
  if (days < 30) return tr(`${days} 天前`, `${days} d ago`);
  const months = Math.floor(days / 30);
  if (months < 12) return tr(`${months} 个月前`, `${months} mo ago`);
  return tr(`${Math.floor(months / 12)} 年前`, `${Math.floor(months / 12)} y ago`);
}

/**
 * 一个任务在画图上属于哪一「层」：沿着 `depends_on` 往上走，最长的链就是层号。
 *
 * 这是把依赖图排成横向泳道的关键 —— 没有它，所有任务挤在一列，箭头全是交叉线。
 * 用记忆化避免 O(n²)，并**守住环**（数据被手改坏时不能把界面卡死）。
 */
export function layerize(tasks: TeamTask[]): Map<string, number> {
  const byId = new Map(tasks.map((t) => [t.id, t]));
  const memo = new Map<string, number>();
  const limit = tasks.length + 1;

  function depth(id: string, seen: Set<string>): number {
    const hit = memo.get(id);
    if (hit !== undefined) return hit;
    if (seen.has(id) || seen.size > limit) return 0;
    const t = byId.get(id);
    if (!t) return 0;
    seen.add(id);
    let d = 0;
    for (const dep of t.depends_on) {
      d = Math.max(d, depth(dep, seen) + 1);
    }
    seen.delete(id);
    memo.set(id, d);
    return d;
  }

  for (const t of tasks) depth(t.id, new Set());
  return memo;
}

/**
 * 依赖图在**某一层内**的排列顺序 —— 让每件事尽量落在它前置的正对面。
 *
 * 只按层号分桶是不够的：桶里的顺序还是后端的 `order`，于是一个等着第 0 层那张
 * 卡的节点可能被排到最下面，读的人要在两列之间来回跳。这里用两个互相补的启发式：
 *
 * 1. **重心**（barycenter）从上往下过两三遍 —— 每个节点取前置节点平均名次，
 *    按它重排。这是 Sugiyama 分层画图的标准做法，几十行就够，不需要布局引擎。
 * 2. **相邻交换** —— 重心之后同一层里如果交换两个邻居能少几根交叉线，就交换。
 *    重心是贪心的，会留下局部最优；换一轮能把剩下的顺手抹掉。
 *
 * 返回的 id 数组就是最终的纵向次序（层号由 [`layerize`] 单独给）。
 */
export function orderByBarycenter(tasks: TeamTask[], layers: Map<string, number>): string[] {
  const byId = new Map(tasks.map((t) => [t.id, t]));
  const buckets: (string[] | undefined)[] = [];
  for (const t of tasks) {
    const l = layers.get(t.id) ?? 0;
    buckets[l] ??= [];
    buckets[l].push(t.id);
  }
  // 层号是「最长链」，中间可能出现没有任务的层（比如 A→B→C 里 B 被放弃了）。
  // 空洞留着会让 `for...of` 和下标访问都出问题，这里压成连续的数组 ——
  // 每个有任务的层仍然连续排列，只是不再保证下标 === 层号。
  const layerList = buckets.filter((b): b is string[] => b !== undefined);

  // 入边与出边都建好：往下看前置，回推时看出边，两个方向都要用。
  const preds = new Map<string, string[]>();
  const succs = new Map<string, string[]>();
  for (const t of tasks) {
    preds.set(
      t.id,
      t.depends_on.filter((d) => byId.has(d)),
    );
    succs.set(t.id, []);
  }
  for (const t of tasks) {
    for (const d of t.depends_on) {
      if (!byId.has(d)) continue;
      succs.get(d)?.push(t.id);
    }
  }

  /** 每个节点在它自己那一层里的名次。 */
  const rank = new Map<string, number>();
  const reindex = (layer: string[]) => {
    for (const [i, id] of layer.entries()) rank.set(id, i);
  };
  for (const layer of layerList) reindex(layer);

  /** 用一组参考节点（前置或后继）的平均名次重排一层；没有参考的留在原位。 */
  function sweep(layer: string[], ref: Map<string, string[]>) {
    const keyed = layer.map((id, i) => {
      const rs = (ref.get(id) ?? []).map((r) => rank.get(r)).filter((r) => r !== undefined);
      const k = rs.length > 0 ? rs.reduce((a, b) => a + b, 0) / rs.length : i;
      return { id, k, i };
    });
    // 平均名次相同时按原位置排 —— 加权的稳定排序，避免每次刷新都换一个顺序。
    keyed.sort((a, b) => a.k - b.k || a.i - b.i);
    const next = keyed.map((x) => x.id);
    layer.splice(0, layer.length, ...next);
    reindex(layer);
  }

  /**
   * 这一层里有多少对边交叉。只数**相邻层之间**的边：跨层的边是绕图外侧走的，
   * 不参与列内排序的取舍。上下两侧都算 —— 只盯着后继，会把回推那一遍的收益
   * 又换回去。
   */
  function crossingsOf(layer: string[]): number {
    let n = 0;
    for (const dir of ["down", "up"] as const) {
      const ref = dir === "down" ? succs : preds;
      const at = (id: string) => {
        const base = layers.get(id) ?? 0;
        return (ref.get(id) ?? []).filter(
          (x) => layers.get(x) === base + (dir === "down" ? 1 : -1),
        );
      };
      for (let i = 0; i < layer.length; i++) {
        for (let j = i + 1; j < layer.length; j++) {
          for (const u of at(layer[i])) {
            const ru = rank.get(u);
            if (ru === undefined) continue;
            for (const v of at(layer[j])) {
              const rv = rank.get(v);
              if (rv !== undefined && ru > rv) n++;
            }
          }
        }
      }
    }
    return n;
  }

  // 两遍下推 + 一遍回推。再多迭代在这类规模（几十个节点）上没有可感知的收益，
  // 反而会让「同一个项目两次打开顺序不同」的风险变大 —— 这里没有随机性，但少即是稳。
  for (let round = 0; round < 2; round++) {
    for (let l = 1; l < layerList.length; l++) sweep(layerList[l], preds);
  }
  for (let l = layerList.length - 2; l >= 0; l--) sweep(layerList[l], succs);

  // 相邻交换：只看同层，直到一轮下来一次都换不动为止（上限防死循环）。
  for (const layer of layerList) {
    for (let pass = 0; pass < layer.length; pass++) {
      let swapped = false;
      for (let i = 0; i + 1 < layer.length; i++) {
        const before = crossingsOf(layer);
        [layer[i], layer[i + 1]] = [layer[i + 1], layer[i]];
        if (crossingsOf(layer) < before) {
          swapped = true;
        } else {
          [layer[i], layer[i + 1]] = [layer[i + 1], layer[i]];
        }
      }
      if (!swapped) break;
    }
    reindex(layer);
  }

  return layerList.flat();
}

// ---------------------------------------------------------------------------
// 成员
// ---------------------------------------------------------------------------

/**
 * 把一个「人」的引用解析成成员。任务里的 `assignee` 可能是成员 id（v1）、也可能是
 * `名字 <邮箱>`（v0 留下的），两种都认 —— 与后端 `Roster::resolve` 同一套规则。
 */
export function findMember(
  people: TeamPeople | null,
  raw: string | null | undefined,
): TeamMember | null {
  if (!people || !raw) return null;
  const r = raw.trim();
  if (r.startsWith("m-")) return people.members.find((m) => m.id === r) ?? null;
  const email = /<([^>]+)>/.exec(r)?.[1] ?? (r.includes("@") ? r : null);
  if (email) {
    const e = email.trim().toLowerCase();
    return people.members.find((m) => m.emails.some((x) => x.toLowerCase() === e)) ?? null;
  }
  return null;
}

/** 给人看的名字：成员的昵称，认不出就从 `名字 <邮箱>` 里取名字。 */
export function personName(people: TeamPeople | null, raw: string | null | undefined): string {
  if (!raw) return "";
  return findMember(people, raw)?.name ?? displayName(raw);
}

/** 头像配色用的稳定键：成员用 id，认不出的用原串。同一个人换了邮箱颜色不变。 */
export function personKey(people: TeamPeople | null, raw: string | null | undefined): string {
  return findMember(people, raw)?.id ?? raw ?? "";
}

/** 这个引用是不是本机这个人。 */
export function isMe(people: TeamPeople | null, raw: string | null | undefined): boolean {
  if (!people?.me || !raw) return false;
  return findMember(people, raw)?.id === people.me || raw === people.me;
}

/** 事件是谁发的：v1 看 `from`，v0 按作者邮箱认。返回成员 id 或 `名字 <邮箱>`。 */
export function eventSender(e: TeamEvent): string | null {
  if (e.from) return e.from;
  return e.author ? `${e.author.name} <${e.author.email}>` : null;
}

/** 事件种类 → 动词。不认识的原样给出去（协议：不认识的种类也要显示）。 */
export function eventVerb(kind: string): string {
  return (
    (
      {
        comment: tr("评论", "commented"),
        mention: tr("提到", "mentioned"),
        broadcast: tr("广播", "broadcast"),
        request: tr("请求", "requested"),
        assign: tr("指派", "assigned"),
        handoff: tr("转交", "handed off"),
        claim: tr("认领", "claimed"),
        release: tr("释放", "released"),
        join: tr("加入了团队", "joined the team"),
        note: tr("更新进展", "updated progress"),
        sync: tr("同步", "synced"),
      } as Record<string, string>
    )[kind] ?? kind
  );
}

/**
 * 正文里的 `@昵称` → 成员 id。发消息时用：协议规定收件人只看 `to=`，不从正文里猜，
 * 所以这一步在发送前做，用户看到的是 `@小张`，发出去的是 id。
 *
 * 昵称里可能有空格以外的任何字符，按名单里的名字**从长到短**去匹配，避免「小张」
 * 把「小张三」截成两半。重名的不解析（不知道是哪个）。
 */
export function mentionsIn(text: string, people: TeamPeople | null): string[] {
  if (!people) return [];
  const counts = new Map<string, number>();
  for (const m of people.members) counts.set(m.name, (counts.get(m.name) ?? 0) + 1);
  const named = people.members
    .filter((m) => counts.get(m.name) === 1)
    .sort((a, b) => b.name.length - a.name.length);
  const out = new Set<string>();
  let rest = text;
  for (const m of named) {
    const tag = `@${m.name}`;
    if (rest.includes(tag)) {
      out.add(m.id);
      rest = rest.split(tag).join(" ");
    }
  }
  return [...out];
}
