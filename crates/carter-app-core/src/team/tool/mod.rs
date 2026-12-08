//! `team`：让模型直接读写 `.carter/` 里的目标、任务、看板。
//!
//! 看板是一整页 HTML（见 `model.rs` 的 [`Board`]）：工具只负责发号、补标题与关联、
//! 原子写盘，版式全由模型决定。
//!
//! ## 为什么要有这个工具
//!
//! 技能里教模型「用 `.carter/bin/carter-team` 命令」，但那条路在三种情况下会断：
//! 用户机器上没有 `jq`、用的是 Windows 没有 `sh`、或者模型在描述里漏了参数。
//! 每次失败都是一次完整的模型往返。这里把同一批操作做成**原生工具**，跨平台、
//! 参数是结构化校验的，失败信息直接回灌给模型自己改。
//!
//! 脚本仍然保留：它是给人用的（`git log` 里看到团队数据怎么改的），也让
//! 「不进本应用、只 clone 了仓库」的人能操作。两条路改的是同一批文件。
//!
//! ## 为什么一个工具十几个 action，而不是十几个工具
//!
//! carter 的工具表是**每轮全量下发**的。多一个工具就多一段 description 占着
//! 系统提示的固定篇幅，而「新建任务」和「改任务状态」对模型来说本来就是同一个
//! 心智模型里的事。一个 `action` 枚举 + 按需给出的参数分支，比十几个互相引用的
//! 工具更好学，也更好在界面上归成一组卡片。
//!
//! ## 副作用边界
//!
//! * 所有写操作都**落盘并 `git add`**，但**不 commit** —— 提交由外层统一做
//!   （见 `session/events.rs` 的轮末钩子），否则一轮里改十个任务就是十条提交。
//! * 事件（`comment` / `mention` / `broadcast` / `assign` / `claim` …）例外：它们走
//!   独立的事件 ref（`refs/carter/events`，见 `events.rs`），写完立刻推送，不等轮末。
//!   `claim` 还要求推送成功 —— 推送成功才算认领成功。

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Value, json};

use carter::tools::{Tool, ToolResult};

use super::events::{self, Draft, EventKind};
use super::git;
use super::members::{self, Roster};
use super::model::*;
use super::store::Store;

pub struct TeamTool {
    /// 会话的工作目录。团队目录从它往上找 —— 与技能扫描同一套规则。
    cwd: PathBuf,
    /// 写事件时的 `via`。模型调用是 `carter`（界面上标「经卡特」）；界面上人自己点的
    /// 是 `None`。两条入口走同一份逻辑，只差这一个标记 —— 分两份写，迟早会出现
    /// 「界面上指派会发通知、让卡特指派却不发」这种不一致。
    via: Option<&'static str>,
}

impl TeamTool {
    pub fn new(cwd: PathBuf) -> Self {
        Self {
            cwd,
            via: Some("carter"),
        }
    }

    /// 界面上人自己操作用的。事件不带 `via`。
    pub fn for_person(cwd: PathBuf) -> Self {
        Self { cwd, via: None }
    }

    /// 给界面用的入口：参数与工具调用完全一样。
    pub fn act(&self, args: &Value) -> Result<String, String> {
        self.run(args)
    }

    fn store(&self) -> Result<Store, String> {
        Store::discover(&self.cwd).ok_or_else(|| {
            "这个项目还没有初始化团队目录。让用户在界面上点「初始化团队」，\
             或者在项目根上跑一次初始化。"
                .to_string()
        })
    }

    fn me(&self) -> Result<Identity, String> {
        let store = self.store()?;
        git::local_identity(store.project_root())
    }

    /// 本机在名单里的成员 id。还没加入时用 git 身份串顶上 —— 不阻止模型干活，
    /// 但写出去的引用是旧格式，等用户在界面上加入之后再写的就是 id 了。
    fn me_ref(&self, roster: &Roster) -> Result<String, String> {
        let me = self.me()?;
        Ok(roster
            .me(&me)
            .map(|m| m.id.clone())
            .unwrap_or_else(|| me.as_key()))
    }

    /// 把一个「人」的写法解析成成员 id。认不出就报错，并把名单列给模型 ——
    /// 让它自己挑一个对的，而不是写一个谁都匹配不上的名字进任务文件。
    fn person(&self, roster: &Roster, raw: &str) -> Result<String, String> {
        if let Some(m) = roster.resolve(raw) {
            return Ok(m.id.clone());
        }
        // 还没加入的人（新同事、名单为空）可以用 `名字 <邮箱>`：读的地方都认，
        // 他加入之后按邮箱就能对上。
        if let Some(i) = Identity::parse(raw).filter(|i| !i.email.is_empty()) {
            return Ok(i.as_key());
        }
        let names = roster
            .members
            .iter()
            .map(|m| format!("{}（{}）", m.name, m.id))
            .collect::<Vec<_>>()
            .join("、");
        Err(if names.is_empty() {
            format!("认不出「{raw}」是谁。团队里还没有人加入，写成 `名字 <邮箱>` 的形式。")
        } else {
            format!(
                "认不出「{raw}」是谁（重名时也认不出）。团队成员有：{names}。\
                 写成员 id，或者还没加入的人写 `名字 <邮箱>`。"
            )
        })
    }

    /// 写一条事件并尽量推送。推送失败只提示，不算失败 —— 事件已经在本地链上，
    /// 下一次推送会带上它。（认领例外，见 `task_claim`。）
    fn emit(&self, store: &Store, mut d: Draft) -> Result<String, String> {
        let roster = members::load_all(store);
        if d.from.is_none() {
            d.from = member_only(self.me_ref(&roster)?);
        }
        // 收件人同理：还没加入的人没有 id，`to=` 里写不了他。消息照样记下，
        // 他加入之后能在动态里看到，只是不会被单独提醒 —— 回灌里说清楚。
        let before = d.to.len();
        d.to.retain(|t| t == events::EVERYONE || members::valid_member_id(t));
        let dropped = before - d.to.len();
        // 模型调的工具一律标成「经卡特」：人发的和 agent 代发的要能一眼分开。
        if d.via.is_none() {
            d.via = self.via.map(str::to_string);
        }
        // 抬头里带上对象的标题。任务文件跟着分支走，收件人还没同步那个分支时只有
        // 事件、没有任务文件 —— 只写 id 的话他看到的是「指派 t-mw0j411z」，看不懂。
        if d.subject.trim().is_empty()
            && let Some(t) = d.target.as_deref()
            && let Some(title) = super::inbox::task_titles(store).get(t)
        {
            d.subject = format!("carter/{} {t} 「{title}」", d.kind);
        }
        let root = store.project_root();
        let (sha, eid) = events::append(root, &d)?;
        let pushed = match events::push(root) {
            Ok(true) => "已推送".to_string(),
            Ok(false) => "还没有远端，只记在本地".to_string(),
            Err(e) => format!("推送失败（下次会再推）：{e}"),
        };
        let note = if dropped > 0 {
            format!(" · {dropped} 个收件人还没加入团队，收不到提醒")
        } else {
            String::new()
        };
        Ok(format!("{sha} · {eid} · {pushed}{note}"))
    }

    /// 指派 / 转交之后给新负责人发一条事件，返回附在回灌末尾的一句话。
    ///
    /// 失败不影响指派本身（任务文件已经写好了）：只是对方要等同步之后才在「我的」里
    /// 看到，不会收到提醒。把原因说出来，模型可以转告用户。
    fn notify(&self, store: &Store, task: &Task, to: &str, kind: &str, note: &str) -> String {
        let d = Draft {
            kind: kind.into(),
            target: Some(task.id.clone()),
            goal_id: Some(task.goal_id.clone()),
            to: vec![to.to_string()],
            body: note.to_string(),
            ..Default::default()
        };
        match self.emit(store, d) {
            Ok(out) => format!(" 已通知对方（{out}）。"),
            Err(e) => format!(" 但没能发出通知：{e}"),
        }
    }

    /// 新建 / 更新任务时顺手带上的指派通知。指派给自己不发 —— 自己不用提醒自己。
    fn notify_assign(&self, store: &Store, roster: &Roster, task: &Task, to: &str) -> String {
        match self.me_ref(roster) {
            Ok(me) if roster.same(&me, to) => String::new(),
            _ => self.notify(store, task, to, EventKind::ASSIGN, ""),
        }
    }

    /// 写完之后把 `.carter/` 放进暂存区，但不提交。
    ///
    /// 不提交的理由：一轮对话里模型可能建三个任务、改两个状态，那是**一件事**，
    /// 应该是一条提交。条数由会话层按轮收口，不由每次工具调用决定。
    fn stage(&self, store: &Store) {
        // 任务动过之后，自动看板跟着重排一次 —— 这是看板自动化的那一半：
        // 人手建的一次性页面不动，带 `carter-auto` 的每次写入都刷新。
        store.refresh_auto_boards();
        let root = store.project_root();
        if let Ok(rel) = team_rel(root, store.root()) {
            let _ = git::stage_team(root, &rel);
        }
    }

    fn goal_of(&self, store: &Store, id: &str) -> Result<Goal, String> {
        store.goal(id)
    }
}

fn team_rel(repo_root: &std::path::Path, team_root: &std::path::Path) -> Result<String, String> {
    // 与 `init::relative_to` 同一个理由：git 给的仓库根是解析过符号链接的路径，
    // 团队目录是从 cwd 往上找到的，两边形态不一致，必须先各自解析再比。
    let canon = |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let (repo_root, team_root) = (canon(repo_root), canon(team_root));
    let rel = team_root
        .strip_prefix(&repo_root)
        .map_err(|_| "团队目录不在仓库里".to_string())?;
    Ok(rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/"))
}

/// 只有成员 id 才能进 trailer（`名字 <邮箱>` 里有空格）。还没加入的人不写 `from`，
/// 读的人按提交作者的邮箱去认（协议 3.4）。
fn member_only(r: String) -> Option<String> {
    members::valid_member_id(&r).then_some(r)
}

/// 这个任务上，排在**我最近那条认领之前**、最近的一条认领是不是别人的。是的话返回那人的名字。
///
/// 用来裁决「两个人同时认领」：推送之后链上的顺序就是全团队公认的顺序，排在我前面、
/// 中间又没有被释放的那条认领赢。排在我**后面**的认领是输家，与我无关。
///
/// 我还没认领过（认领前的预检）时，就看链上最近的一条：是别人的认领就说明已经被占了。
/// 顺序取链上的（[`events::chain`]），不按提交时间 —— 各人的本机时钟不可信。
fn claimed_by_other(
    root: &std::path::Path,
    task_id: &str,
    me: &str,
    roster: &Roster,
) -> Option<String> {
    let evs: Vec<_> = events::chain(root, 500)
        .into_iter()
        .filter(|e| e.target.as_deref() == Some(task_id))
        .collect();
    // 发出者：有成员 id 用 id；还没人加入时（没有 `from`）退回提交作者的 `名字 <邮箱>`，
    // 与 `me_ref` 在同样情况下给出的写法对得上。
    let from_of = |e: &events::Event| {
        super::inbox::sender(e, roster)
            .or_else(|| e.author.as_ref().map(|a| a.as_key()))
            .unwrap_or_default()
    };
    let is_mine = |e: &events::Event| {
        let f = from_of(e);
        f == me || roster.same(&f, me)
    };
    let start = evs
        .iter()
        .position(|e| e.kind.is(EventKind::CLAIM) && is_mine(e))
        .map(|i| i + 1)
        .unwrap_or(0);
    for e in &evs[start..] {
        if e.kind.is(EventKind::RELEASE) {
            return None;
        }
        if e.kind.is(EventKind::CLAIM) {
            return if is_mine(e) {
                None
            } else {
                Some(roster.display(&from_of(e)))
            };
        }
    }
    None
}

#[async_trait::async_trait]
impl Tool for TeamTool {
    fn name(&self) -> &str {
        "team"
    }

    fn description(&self) -> &str {
        "读写本项目的团队目录（`.carter/`）：目标、任务、看板。\n\
         \n\
         什么时候该用：用户问「有什么目标 / 我手上有什么任务 / 下一步做什么」，\
         或者要你把这件活记下来、更新进展、认领 / 指派任务、留评论、@ 某人、发广播。\n\
         \n\
         什么时候不该用：项目没有 `.carter/`（先让用户初始化）；只是聊天。\n\
         \n\
         规矩：\n\
         * id 一律由工具生成，不要自己编。\n\
         * 状态推进用 `task_status`，不要靠改文件。\n\
         * `claim` 会 push，被拒说明别人先占了 —— 换个任务，不要覆盖。\n\
         * 指派之前先 `members` 看有谁；拿不准派给谁就列出建议，让用户确认。\n\
         * 消息（comment / mention / broadcast / request）都会标成「经卡特」，\
           只在用户要你说、或者完成 / 受阻 / 改方案需要留个记录时才发。\n\
         * 依赖不能成环；工具会验，验不过就换种拆法。"
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": [
                        "overview", "my_tasks",
                        "goal_new", "goal_update",
                        "task_new", "task_update", "task_status", "task_claim", "task_release",
                        "assign", "members",
                        "comment", "mention", "broadcast", "request", "note", "inbox", "events",
                        "check", "sync",
                        "board_list", "board_new", "board_update", "board_render"
                    ],
                    "description": "要做什么。先看 action 的分组：读用 overview / my_tasks / events；目标用 goal_*；任务用 task_*；看板用 board_*。"
                },
                "goal_id": { "type": "string", "description": "目标 id（g- 开头）。goal_* 与 task_new 必填。" },
                "task_id": { "type": "string", "description": "任务 id（t- 开头）。task_* 必填。" },
                "board_id": { "type": "string", "description": "看板 id（boards/ 下的文件名，不带 .html）。board_update 必填；board_render 不给就按目标找已有的自动看板。" },
                "html": {
                    "type": "string",
                    "description": "看板的整页 HTML（board_new 必填；board_update 给了就整页替换）。自由排版，样式与脚本都内联；格式约定见 carter-board 技能。"
                },
                "title": { "type": "string", "description": "标题。goal_new / task_new 必填；*_update 用它改名。" },
                "description": { "type": "string", "description": "说明。目标写「为什么做、做到什么算完」，任务写做法。" },
                "status": {
                    "type": "string",
                    "description": "状态。task_status 用：todo / doing / blocked / done / dropped；goal_update 用：active / paused / done / archived。"
                },
                "priority": { "type": "string", "enum": ["P0", "P1", "P2", "P3"], "description": "优先级。" },
                "parent_id": { "type": "string", "description": "父任务 id。task_new 用它做成子任务。" },
                "depends_on": {
                    "type": "array", "items": { "type": "string" },
                    "description": "前置任务 id 列表（要等它们先完成）。与 parent_id 是两件事，别混。"
                },
                "assignee": { "type": "string", "description": "负责人：成员 id（m- 开头）或昵称，先用 members 看有谁。还没加入的人写 `名字 <邮箱>`。task_* 里是任务负责人，goal_update 里是目标负责人；传空串表示清掉。" },
                "to": {
                    "type": "array", "items": { "type": "string" },
                    "description": "收件人：成员 id 或昵称。mention / request 必填；comment 可选（顺带 @ 人）。broadcast 不用填（发给全员）。"
                },
                "due_at": { "type": "integer", "description": "期限（毫秒时间戳）。request 用。" },
                "reply_to": { "type": "string", "description": "回复哪条事件（事件的 eid，e- 开头）。" },
                "estimate_hours": { "type": "number", "description": "估时（小时）。" },
                "deliverable": { "type": "string", "description": "交付物：一句话说清交什么。" },
                "acceptance": {
                    "type": "array", "items": { "type": "string" },
                    "description": "验收标准，每条都要可验证（「cargo test 通过」而不是「质量好」）。"
                },
                "blocked_reason": { "type": "string", "description": "受阻原因。status = blocked 时填。" },
                "text": { "type": "string", "description": "消息正文（comment / mention / broadcast / request / note 必填）；assign 时是附言。卡片正文也用它（若有卡片）。" },
                "limit": { "type": "integer", "description": "events 取多少条，默认 30。" }
            },
            "required": ["action"]
        })
    }

    async fn execute(&self, args: Value) -> ToolResult {
        match self.run(&args) {
            Ok(msg) => ToolResult::ok(msg),
            Err(e) => ToolResult::err(e),
        }
    }
}

impl TeamTool {
    fn run(&self, args: &Value) -> Result<String, String> {
        let action = args
            .get("action")
            .and_then(Value::as_str)
            .ok_or("缺少 action")?
            .trim()
            .to_string();

        // 不认识的参数直接报错，不静默忽略。
        //
        // 拼错一个字段（`prioirty`、`depend_on`）时，忽略它等于这次调用「成功了但没做
        // 那件事」—— 模型会以为优先级已经改了，而它根本没被读到。合法的名字取自
        // `parameters()` 那份 schema，加字段只改一处。
        if let Some(obj) = args.as_object() {
            let schema = self.parameters();
            let known = schema
                .get("properties")
                .and_then(Value::as_object)
                .ok_or("team 工具的参数表坏了")?;
            let unknown: Vec<&str> = obj
                .keys()
                .map(String::as_str)
                .filter(|k| !known.contains_key(*k))
                .collect();
            if !unknown.is_empty() {
                let mut legal: Vec<&str> = known.keys().map(String::as_str).collect();
                legal.sort_unstable();
                return Err(format!(
                    "不认识的参数：{}。这次调用没有执行。合法的参数有：{}",
                    unknown.join("、"),
                    legal.join(" / ")
                ));
            }
        }

        let s = args.get("status").and_then(Value::as_str);
        let title = args.get("title").and_then(Value::as_str);
        let desc = args.get("description").and_then(Value::as_str);
        let goal_id = args.get("goal_id").and_then(Value::as_str);
        let task_id = args.get("task_id").and_then(Value::as_str);
        let board_id = args.get("board_id").and_then(Value::as_str);
        let html = args.get("html").and_then(Value::as_str);
        let text = args.get("text").and_then(Value::as_str);

        match action.as_str() {
            "overview" => {
                let store = self.store()?;
                Ok(self.overview(&store))
            }

            "check" => {
                let store = self.store()?;
                Ok(super::validate::check_store(&store).render())
            }

            "sync" => {
                // 同步做成一个工具动作，而不是只留着 `carter-team sync` 脚本：
                // 那个脚本是 POSIX sh + jq，Windows 上跑不起来。工具这条路
                // 三平台都一样，模型在任何系统上都能真的把远端拉下来。
                let store = self.store()?;
                let root = store.project_root();
                if !git::has_remote(root) {
                    return Ok(
                        "还没有配远端，团队数据目前只在本地。让用户在界面上点「配远端」填一个仓库地址。"
                            .into(),
                    );
                }
                git::sync(root)
            }

            "my_tasks" => {
                let store = self.store()?;
                let me = self.me()?;
                let roster = members::load_all(&store);
                let me_key = roster
                    .me(&me)
                    .map(|m| m.id.clone())
                    .unwrap_or_else(|| me.as_key());
                let mut out = Vec::new();
                for goal in store.goals().items {
                    if !goal.status.is_live() {
                        continue;
                    }
                    for t in store.tasks(&goal.id).items {
                        if t.assignee
                            .as_deref()
                            .is_some_and(|a| roster.same(a, &me_key))
                            && t.status.is_open()
                        {
                            out.push(format!(
                                "- [{}] {}  ({})  目标：{}",
                                t.status.label(),
                                t.title,
                                t.id,
                                goal.title
                            ));
                        }
                    }
                }
                Ok(if out.is_empty() {
                    "你名下没有未完成的任务。".to_string()
                } else {
                    format!("你名下 {} 件：\n{}", out.len(), out.join("\n"))
                })
            }

            "goal_new" => {
                let store = self.store()?;
                let me = self.me()?;
                let title = title.ok_or("goal_new 需要 title")?;
                if title.trim().is_empty() {
                    return Err("title 不能为空".into());
                }
                let mut goal = Goal::new(title.trim(), &me);
                goal.description = desc.unwrap_or("").trim().to_string();
                if let Some(p) = args.get("priority").and_then(Value::as_str) {
                    goal.priority = Priority::parse(p).ok_or(format!("认不出优先级 `{p}`"))?;
                }
                // 排在现有目标之后。
                goal.order = store
                    .goals()
                    .items
                    .iter()
                    .map(|g| g.order)
                    .fold(0.0f64, f64::max)
                    + 1.0;
                self.check_goal(&store, &goal)?;
                store.save_goal(&goal)?;
                self.stage(&store);
                Ok(format!(
                    "已新建目标「{}」。\nid = {}\n接下来用 task_new 往这个目标下面拆任务。",
                    goal.title, goal.id
                ))
            }

            "goal_update" => {
                let store = self.store()?;
                let me = self.me()?;
                let id = goal_id.ok_or("goal_update 需要 goal_id")?;
                let mut goal = self.goal_of(&store, id)?;
                if let Some(t) = title.filter(|t| !t.trim().is_empty()) {
                    goal.title = t.trim().to_string();
                }
                if let Some(d) = desc {
                    goal.description = d.trim().to_string();
                }
                if let Some(p) = args.get("priority").and_then(Value::as_str) {
                    goal.priority = Priority::parse(p).ok_or(format!("认不出优先级 `{p}`"))?;
                }
                if let Some(s) = s {
                    goal.status = GoalStatus::parse(s).ok_or(format!(
                        "状态只能是 active / paused / done / archived，收到 `{s}`"
                    ))?;
                }
                // 负责人：与任务的 assignee 同一个写法（成员 id / 昵称 / `名字 <邮箱>`），空串 = 清掉。
                if let Some(o) = args.get("assignee").and_then(Value::as_str) {
                    goal.owner = if o.trim().is_empty() {
                        None
                    } else {
                        Some(self.person(&members::load_all(&store), o)?)
                    };
                }
                goal.touch(&me);
                self.check_goal(&store, &goal)?;
                store.save_goal(&goal)?;
                self.stage(&store);
                Ok(format!(
                    "目标「{}」已更新（{} / {}）。",
                    goal.title,
                    goal.status.label(),
                    goal.priority.as_str()
                ))
            }

            "task_new" => {
                let store = self.store()?;
                let me = self.me()?;
                let gid = goal_id.ok_or("task_new 需要 goal_id")?;
                let title = title.ok_or("task_new 需要 title")?;
                if title.trim().is_empty() {
                    return Err("title 不能为空".into());
                }
                // 先确认目标在，否则任务会变成一个挂在不存在目录上的孤儿。
                store.goal(gid)?;

                let mut task = Task::new(gid, title.trim(), &me);
                task.description = desc.unwrap_or("").trim().to_string();
                if let Some(p) = args.get("priority").and_then(Value::as_str) {
                    task.priority = Priority::parse(p).ok_or(format!("认不出优先级 `{p}`"))?;
                }
                if let Some(parent) = args.get("parent_id").and_then(Value::as_str) {
                    let parent = parent.trim();
                    if !parent.is_empty() {
                        let p = store.task(gid, parent)?;
                        if p.goal_id != gid {
                            return Err("parent_id 指向的任务属于别的目标".into());
                        }
                        task.parent_id = Some(p.id.clone());
                    }
                }
                if let Some(deps) = args.get("depends_on").and_then(Value::as_array) {
                    task.depends_on = deps
                        .iter()
                        .filter_map(Value::as_str)
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                }
                let roster = members::load_all(&store);
                if let Some(a) = args
                    .get("assignee")
                    .and_then(Value::as_str)
                    .filter(|a| !a.trim().is_empty())
                {
                    task.assignee = Some(self.person(&roster, a)?);
                }
                if let Some(h) = args.get("estimate_hours").and_then(Value::as_f64) {
                    task.estimate_hours = Some(h);
                }
                if let Some(d) = args.get("deliverable").and_then(Value::as_str) {
                    task.deliverable = d.trim().to_string();
                }
                if let Some(a) = args.get("acceptance").and_then(Value::as_array) {
                    task.acceptance = a
                        .iter()
                        .filter_map(Value::as_str)
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                }
                if let Some(r) = args.get("blocked_reason").and_then(Value::as_str) {
                    task.blocked_reason = r.trim().to_string();
                }
                // 排在兄弟节点之后：同一个父任务下的新任务排最后。
                task.order = store
                    .tasks(gid)
                    .items
                    .iter()
                    .filter(|t| t.parent_id == task.parent_id)
                    .map(|t| t.order)
                    .fold(0.0f64, f64::max)
                    + 1.0;

                self.check_task(&store, &task)?;
                store.save_task(&task)?;
                self.stage(&store);

                // `id = …` 必须**单独一行**：技能让模型从回灌里取这一行拿到新 id，
                // 后面再跟半句说明就会一起被取走。
                let mut msg = format!("已新建任务「{}」。\nid = {}\n", task.title, task.id);
                if !task.depends_on.is_empty() {
                    msg.push_str(&format!(
                        "要等 {} 完成才能开始。\n",
                        task.depends_on.join("、")
                    ));
                }
                if let Some(a) = task.assignee.clone() {
                    msg.push_str(self.notify_assign(&store, &roster, &task, &a).trim_start());
                }
                Ok(msg.trim_end().to_string())
            }

            "task_update" => {
                let store = self.store()?;
                let me = self.me()?;
                let (gid, mut task) = self.locate_task(&store, args)?;
                if let Some(t) = title.filter(|t| !t.trim().is_empty()) {
                    task.title = t.trim().to_string();
                }
                if let Some(d) = desc {
                    task.description = d.trim().to_string();
                }
                if let Some(p) = args.get("priority").and_then(Value::as_str) {
                    task.priority = Priority::parse(p).ok_or(format!("认不出优先级 `{p}`"))?;
                }
                let roster = members::load_all(&store);
                let before = task.assignee.clone();
                if let Some(a) = args.get("assignee").and_then(Value::as_str) {
                    task.assignee = if a.trim().is_empty() {
                        None
                    } else {
                        Some(self.person(&roster, a)?)
                    };
                }
                if let Some(h) = args.get("estimate_hours").and_then(Value::as_f64) {
                    task.estimate_hours = Some(h);
                }
                if let Some(d) = args.get("deliverable").and_then(Value::as_str) {
                    task.deliverable = d.trim().to_string();
                }
                if let Some(a) = args.get("acceptance").and_then(Value::as_array) {
                    task.acceptance = a
                        .iter()
                        .filter_map(Value::as_str)
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                }
                if let Some(deps) = args.get("depends_on").and_then(Value::as_array) {
                    task.depends_on = deps
                        .iter()
                        .filter_map(Value::as_str)
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                }
                if let Some(parent) = args.get("parent_id").and_then(Value::as_str) {
                    task.parent_id = if parent.trim().is_empty() {
                        None
                    } else {
                        Some(parent.trim().to_string())
                    };
                }
                if let Some(p) = task.parent_id.as_deref() {
                    // 不能让任务成为自己的祖先：否则算进度时无限递归。
                    if p == task.id {
                        return Err("任务不能以自己的父任务".into());
                    }
                    store.task(&gid, p)?;
                }
                task.touch(&me);
                self.check_task(&store, &task)?;
                store.save_task(&task)?;
                self.stage(&store);
                let mut msg = format!("任务「{}」已更新。", task.title);
                if task.assignee != before
                    && let Some(a) = task.assignee.clone()
                {
                    msg.push_str(&self.notify_assign(&store, &roster, &task, &a));
                }
                Ok(msg)
            }

            "task_status" => {
                let store = self.store()?;
                let me = self.me()?;
                let s = s.ok_or("task_status 需要 status")?;
                let new = TaskStatus::parse(s).ok_or(format!(
                    "状态只能是 todo / doing / blocked / done / dropped，收到 `{s}`"
                ))?;
                let (_, mut task) = self.locate_task(&store, args)?;
                task.status = new;
                if let Some(r) = args.get("blocked_reason").and_then(Value::as_str) {
                    task.blocked_reason = r.trim().to_string();
                }
                if new == TaskStatus::Blocked && task.blocked_reason.trim().is_empty() {
                    return Err("status = blocked 时要用 blocked_reason 说清卡在哪".into());
                }
                task.touch(&me);
                store.save_task(&task)?;
                self.stage(&store);

                // 完成时顺手报一下「谁在等它」—— 模型下一步就知道该去推什么。
                let mut msg = format!("任务「{}」现在是「{}」。", task.title, new.label());
                if new == TaskStatus::Done {
                    let v = store.goal_view(&task.goal_id)?;
                    let unblocked: Vec<_> = v
                        .tasks
                        .iter()
                        .filter(|t| t.waiting_on.is_empty() && t.ready)
                        .map(|t| format!("{}（{}）", t.task.title, t.task.id))
                        .collect();
                    if !unblocked.is_empty() {
                        msg.push_str(&format!("\n现在可以开工：{}", unblocked.join("、")));
                    }
                }
                Ok(msg)
            }

            "task_claim" | "task_release" => {
                let store = self.store()?;
                let me = self.me()?;
                let roster = members::load_all(&store);
                let me_ref = self.me_ref(&roster)?;
                let (_, mut task) = self.locate_task(&store, args)?;
                let claiming = action == "task_claim";
                let root = store.project_root();

                // 别人认领过就不抢：覆盖别人的认领在 git 里看不出来（那是「最后写入赢」），
                // 而后果是两个人同时在改同一件事。
                if claiming
                    && let Some(a) = task.assignee.as_deref()
                    && !a.trim().is_empty()
                    && !roster.same(a, &me_ref)
                {
                    return Err(format!(
                        "「{}」已经被 {} 认领了。换个任务，或者先问一句（mention）。",
                        task.title,
                        roster.display(a)
                    ));
                }
                if !git::in_repo(root) {
                    return Err("这个目录不是 git 仓库，认领无处可记".into());
                }

                // 认领的裁决者是**事件链**的推送：两个人同时认领，链上排在前面的那条赢。
                // 先拉一次，有人刚抢先一步的话直接说，不必再写一条注定作废的认领。
                if claiming && git::has_remote(root) {
                    let _ = events::fetch(root);
                    if let Some(who) = claimed_by_other(root, &task.id, &me_ref, &roster) {
                        return Err(format!(
                            "「{}」已经被 {who} 认领了（远端事件里有）。换个任务，或者先问一句。",
                            task.title
                        ));
                    }
                }

                let original = task.clone();
                task.assignee = if claiming { Some(me_ref.clone()) } else { None };
                task.touch(&me);
                store.save_task(&task)?;
                self.stage(&store);

                let kind = if claiming {
                    EventKind::CLAIM
                } else {
                    EventKind::RELEASE
                };
                events::append(
                    root,
                    &Draft {
                        kind: kind.into(),
                        target: Some(task.id.clone()),
                        goal_id: Some(task.goal_id.clone()),
                        from: member_only(me_ref.clone()),
                        via: self.via.map(str::to_string),
                        ..Default::default()
                    },
                )?;

                if claiming && git::has_remote(root) {
                    // 推送成功、而且链上排在我前面的没有别人的认领，才算认领成功。
                    let lost = match events::push(root) {
                        Ok(_) => claimed_by_other(root, &task.id, &me_ref, &roster)
                            .map(|who| format!("{who} 先认领了")),
                        Err(e) => Some(format!("推送失败（{e}）")),
                    };
                    if let Some(why) = lost {
                        // **本地也要退回去。** 文件里写着自己、远端却是别人，两人各自看
                        // 自己那份都是对的，这种不一致没有任何地方会报出来。
                        let _ = store.save_task(&original);
                        self.stage(&store);
                        return Err(format!(
                            "认领没有生效：{why}「{}」。本地改动已撤回，换一个任务吧。",
                            task.title
                        ));
                    }
                } else {
                    let _ = events::push(root);
                }
                Ok(if claiming {
                    format!("已认领「{}」。做完记得 task_status 改成 done。", task.title)
                } else {
                    format!("已释放「{}」。", task.title)
                })
            }

            "assign" => {
                let store = self.store()?;
                let me = self.me()?;
                let roster = members::load_all(&store);
                let (_, mut task) = self.locate_task(&store, args)?;
                let who = args
                    .get("assignee")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("assign 需要 assignee（成员 id 或昵称）")?;
                let to = self.person(&roster, who)?;
                let previous = task.assignee.clone();
                task.assignee = Some(to.clone());
                task.touch(&me);
                self.check_task(&store, &task)?;
                store.save_task(&task)?;
                self.stage(&store);
                // 从别人手里转过来的是「转交」，空着派出去的是「指派」—— 收件人那边看到的话不一样。
                let handoff = previous
                    .as_deref()
                    .is_some_and(|p| !p.trim().is_empty() && !roster.same(p, &to));
                let kind = if handoff {
                    EventKind::HANDOFF
                } else {
                    EventKind::ASSIGN
                };
                let tail = self.notify(&store, &task, &to, kind, text.unwrap_or("").trim());
                Ok(format!(
                    "「{}」已{}给 {}。{tail}",
                    task.title,
                    if handoff { "转交" } else { "指派" },
                    roster.display(&to)
                ))
            }

            "comment" | "mention" | "broadcast" | "request" | "note" => {
                let store = self.store()?;
                let roster = members::load_all(&store);
                let body = text.ok_or(format!("{action} 需要 text"))?.trim();
                if body.is_empty() {
                    return Err("text 不能为空".into());
                }
                // 对象：任务优先（任务 id 能推出目标），其次目标。
                let (target, goal) = if let Some(tid) = task_id.filter(|t| !t.trim().is_empty()) {
                    let (gid, t) = self.locate_task(&store, &json!({ "task_id": tid }))?;
                    (Some(t.id), Some(gid))
                } else if let Some(gid) = goal_id.filter(|g| !g.trim().is_empty()) {
                    let g = store.goal(gid)?;
                    (Some(g.id.clone()), Some(g.id))
                } else {
                    (None, None)
                };
                if action == "comment" && target.is_none() {
                    return Err("comment 需要 task_id 或 goal_id；要对全员说话用 broadcast".into());
                }
                let mut to: Vec<String> = Vec::new();
                if action == "broadcast" {
                    to.push(events::EVERYONE.into());
                } else if let Some(list) = args.get("to").and_then(Value::as_array) {
                    for v in list.iter().filter_map(Value::as_str) {
                        to.push(self.person(&roster, v)?);
                    }
                }
                if matches!(action.as_str(), "mention" | "request") && to.is_empty() {
                    return Err(format!("{action} 需要 to（收件人的成员 id 或昵称列表）"));
                }
                let out = self.emit(
                    &store,
                    Draft {
                        kind: action.clone(),
                        target,
                        goal_id: goal,
                        to: to.clone(),
                        due: args.get("due_at").and_then(Value::as_u64),
                        reply_to: args
                            .get("reply_to")
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                            .map(str::to_string),
                        body: body.to_string(),
                        ..Default::default()
                    },
                )?;
                let who = to
                    .iter()
                    .map(|t| {
                        if t == events::EVERYONE {
                            "全员".to_string()
                        } else {
                            roster.display(t)
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("、");
                Ok(if who.is_empty() {
                    format!("已记录（{out}）。")
                } else {
                    format!("已发给 {who}（{out}）。")
                })
            }

            "members" => {
                let store = self.store()?;
                let roster = members::load_all(&store);
                let me_id = self
                    .me()
                    .ok()
                    .and_then(|m| roster.me(&m).map(|x| x.id.clone()));
                let mut out: Vec<String> = roster
                    .members
                    .iter()
                    .map(|m| {
                        let mark = if Some(&m.id) == me_id.as_ref() {
                            "（我）"
                        } else {
                            ""
                        };
                        let role = if m.role.trim().is_empty() {
                            String::new()
                        } else {
                            format!(" · {}", m.role)
                        };
                        format!("- {}{mark}  {}{role}", m.name, m.id)
                    })
                    .collect();
                if out.is_empty() {
                    out.push("还没有人加入这个团队。".into());
                }
                if me_id.is_none() {
                    out.push("\n本机还不在名单里：让用户在团队页里点一下「加入团队」。".into());
                }
                let pending = members::git_candidates(store.project_root(), &roster);
                if !pending.is_empty() {
                    out.push(format!(
                        "\n提交过代码、但还没加入的人（要指派给他们就写 `名字 <邮箱>`）：{}",
                        pending
                            .iter()
                            .take(10)
                            .map(|i| i.as_key())
                            .collect::<Vec<_>>()
                            .join("、")
                    ));
                }
                Ok(out.join("\n"))
            }

            "inbox" => {
                let store = self.store()?;
                let me = self.me()?;
                let _ = events::fetch(store.project_root());
                let roster = members::load_all(&store);
                let titles = super::inbox::task_titles(&store);
                let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize;
                let items = super::inbox::read(&store, &me, limit);
                if items.is_empty() {
                    return Ok("没有跟你有关的消息。".into());
                }
                Ok(items
                    .iter()
                    .map(|i| format!("- {}", super::inbox::line(i, &roster, &titles)))
                    .collect::<Vec<_>>()
                    .join("\n"))
            }

            "events" => {
                let store = self.store()?;
                let root = store.project_root();
                let _ = events::fetch(root);
                let roster = members::load_all(&store);
                let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(30) as usize;
                let evs = events::read(root, limit);
                if evs.is_empty() {
                    return Ok("还没有任何团队事件。".into());
                }
                let mut out = Vec::new();
                for e in evs {
                    let who = super::inbox::sender(&e, &roster)
                        .map(|id| roster.display(&id))
                        .or_else(|| e.author.as_ref().map(|a| a.short().to_string()))
                        .unwrap_or_default();
                    let target = e.target.as_deref().unwrap_or("-");
                    let to = if e.to.is_empty() {
                        String::new()
                    } else {
                        format!(
                            " → {}",
                            e.to.iter()
                                .map(|t| if t == events::EVERYONE {
                                    "全员".into()
                                } else {
                                    roster.display(t)
                                })
                                .collect::<Vec<_>>()
                                .join("、")
                        )
                    };
                    let body = if e.body.trim().is_empty() {
                        String::new()
                    } else {
                        format!("：{}", e.body.replace('\n', " "))
                    };
                    out.push(format!(
                        "- {} {} {} ({who}){to}{body}  #{}",
                        e.sha,
                        e.kind.label(),
                        target,
                        e.eid
                    ));
                }
                Ok(out.join("\n"))
            }

            "board_list" => {
                let store = self.store()?;
                let boards = store.boards();
                let mut out: Vec<String> = boards
                    .items
                    .iter()
                    .map(|b| {
                        let goal = b
                            .goal_id
                            .as_deref()
                            .map(|g| format!(" · 关联 {g}"))
                            .unwrap_or_default();
                        format!("- {}  ({}){goal}  boards/{}.html", b.title, b.id, b.id)
                    })
                    .collect();
                if out.is_empty() {
                    out.push("还没有看板。用 board_new 建一块。".into());
                }
                for (p, why) in &boards.issues {
                    out.push(format!("（{p} 读不出来：{why}）"));
                }
                Ok(out.join("\n"))
            }

            "board_new" => {
                let store = self.store()?;
                let title = title
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .ok_or("board_new 需要 title")?;
                let body = html
                    .map(str::trim)
                    .filter(|h| !h.is_empty())
                    .ok_or("board_new 需要 html：整页内容由你来写（格式见 carter-board 技能）")?;
                let goal = goal_id.map(str::trim).filter(|g| !g.is_empty());
                if let Some(g) = goal {
                    store.goal(g)?;
                }
                let id = new_id(Kind::Board);
                store.save_board(&id, &stamp_board(body, Some(title), goal))?;
                self.stage(&store);
                Ok(format!(
                    "已新建看板「{title}」。\nid = {id}\n文件：.carter/boards/{id}.html"
                ))
            }

            "board_render" => {
                // 由任务生成一张看板：目标下每天都有新内容，让人手写 HTML 必然过期。
                // 已有的自动看板就地刷新；没有就建一块新的。
                let store = self.store()?;
                let gid = goal_id
                    .map(str::trim)
                    .filter(|g| !g.is_empty())
                    .ok_or("board_render 需要 goal_id：看板是按目标生成的")?;
                let goal = store.goal(gid)?;
                let tasks = store.tasks(gid).items;
                let html = crate::team::board::render(&goal, &tasks);
                let marker = format!("name=\"{}\"", crate::team::board::AUTO_META);
                let existing = store
                    .boards()
                    .items
                    .into_iter()
                    .find(|b| b.goal_id.as_deref() == Some(gid) && b.html.contains(&marker));
                let (id, verb) = match existing {
                    Some(b) => (b.id, "已刷新"),
                    None => (new_id(Kind::Board), "已生成"),
                };
                store.save_board(&id, &html)?;
                self.stage(&store);
                Ok(format!(
                    "{verb}看板「{}」。\nid = {id}\n{} 个任务\n文件：.carter/boards/{id}.html",
                    goal.title,
                    tasks
                        .iter()
                        .filter(|t| t.status != crate::team::model::TaskStatus::Dropped)
                        .count()
                ))
            }

            "board_update" => {
                let store = self.store()?;
                let bid = board_id.ok_or("board_update 需要 board_id")?.trim();
                let old = store.board(bid)?;
                let goal = goal_id.map(str::trim).filter(|g| !g.is_empty());
                if let Some(g) = goal {
                    store.goal(g)?;
                }
                let new_title = title.map(str::trim).filter(|t| !t.is_empty());
                if html.is_none() && new_title.is_none() && goal.is_none() {
                    return Err("board_update 至少要给 html / title / goal_id 之一".into());
                }
                let body = match html.map(str::trim) {
                    Some("") => return Err("html 不能是空的；要删看板请让用户直接删文件".into()),
                    Some(h) => h.to_string(),
                    None => old.html.clone(),
                };
                // 换了整页却漏写 <title> / 关联：沿用旧的，免得看板名字退化成 id、关联悄悄丢掉。
                // 新页面自己写了的，以新页面为准。
                let replaced = html.is_some();
                let keep_title =
                    (replaced && html_title(&body).is_none()).then_some(old.title.as_str());
                let keep_goal = (replaced && html_meta(&body, "carter-goal").is_none())
                    .then_some(old.goal_id.as_deref())
                    .flatten();
                let goal = goal.or(keep_goal);
                store.save_board(&old.id, &stamp_board(&body, new_title.or(keep_title), goal))?;
                self.stage(&store);
                Ok(format!(
                    "看板「{}」已更新。",
                    new_title.unwrap_or(&old.title)
                ))
            }

            other => Err(format!(
                "不认识的 action `{other}`。可用的：overview / my_tasks / goal_new / goal_update / \
                 task_new / task_update / task_status / task_claim / task_release / assign / members / \
                 comment / mention / broadcast / request / note / inbox / events / check / sync / board_*"
            )),
        }
    }

    /// 按 `task_id` 找到任务，返回 `(goal_id, task)`。
    ///
    /// 不要求调用方同时给 `goal_id`：任务 id 全局唯一，而让模型多填一个字段就多一次
    /// 填错的机会。给 `goal_id` 也能用 —— 那样会在目标里找，找不到再全局找。
    fn locate_task(&self, store: &Store, args: &Value) -> Result<(String, Task), String> {
        let id = args
            .get("task_id")
            .and_then(Value::as_str)
            .ok_or("需要 task_id")?
            .trim();
        if id.is_empty() {
            return Err("task_id 不能为空".into());
        }
        if let Some(g) = args.get("goal_id").and_then(Value::as_str)
            && let Ok(t) = store.task(g.trim(), id)
        {
            return Ok((t.goal_id.clone(), t));
        }
        for goal in store.goals().items {
            if let Ok(t) = store.task(&goal.id, id) {
                return Ok((t.goal_id.clone(), t));
            }
        }
        Err(format!("找不到任务 {id}"))
    }

    /// 写之前的统一闸门：把校验器的话原样回灌给模型。
    ///
    /// 回灌的不是「失败了」，而是**具体哪里不对、该怎么改**（见 `validate::Issue`）。
    /// 差别很实际：只说「失败」时模型会原样重试一次，再失败一次，第三次开始瞎猜；
    /// 说了「owner 得是 `名字 <邮箱>` 的形式」它一次就能改对。
    ///
    /// 错误里带上原来的参数形状，模型不需要回头翻自己上一条调用。
    fn gate(&self, issues: Vec<super::validate::Issue>) -> Result<(), String> {
        if issues.is_empty() {
            return Ok(());
        }
        let mut out = String::from("这次改动没有写进文件，先按下面的说明改：");
        for (i, issue) in issues.iter().enumerate() {
            out.push_str(&format!("\n{}. {}", i + 1, issue.render()));
        }
        Err(out)
    }

    fn check_goal(&self, _store: &Store, goal: &Goal) -> Result<(), String> {
        self.gate(super::validate::check_goal("", goal))
    }

    /// 任务：单体征 + 跨任务（依赖成环、指向不存在的任务）。
    ///
    /// 跨任务那部分必须在**写之前**做：成环一旦落盘，`ready` 会永远算成「等着」，
    /// 界面上表现为任务永远开不了工，而且看不出原因。
    fn check_task(&self, store: &Store, task: &Task) -> Result<(), String> {
        let mut issues = super::validate::check_task("", task);
        // 候选版本一起参与跨任务检查：新增 / 改动的依赖要和不写下去的现状一起验。
        let mut peers: Vec<Task> = store
            .tasks(&task.goal_id)
            .items
            .into_iter()
            .filter(|t| t.id != task.id)
            .collect();
        peers.push(task.clone());
        issues.extend(super::validate::check_task_set(&task.goal_id, &peers));
        // 没有文件路径可指的那些（`path` 为空）对模型没用，统一挂在当前这次改动上。
        self.gate(issues)
    }

    /// 全景：目标 + 每个目标的任务树 + 进度。
    ///
    /// 输出是**给模型读的**，比 JSON 省掉大量 token，也比 JSON 好判断「下一步该做什么」。
    fn overview(&self, store: &Store) -> String {
        let goals = store.goals();
        let roster = members::load_all(store);
        let mut out = Vec::new();
        if goals.items.is_empty() {
            let mut s = "还没有任何目标。用 goal_new 建一个，再用 task_new 往下拆。".to_string();
            if !goals.issues.is_empty() {
                s.push_str(&format!(
                    "\n（有 {} 个目标文件读不出来）",
                    goals.issues.len()
                ));
            }
            return s;
        }
        for goal in &goals.items {
            out.push(format!(
                "## {}  [{}] {}  ({})",
                goal.title,
                goal.status.label(),
                goal.priority.as_str(),
                goal.id
            ));
            if !goal.description.trim().is_empty() {
                out.push(format!("   {}", goal.description.trim()));
            }
            match store.goal_view(&goal.id) {
                Err(e) => out.push(format!("   （读不出来：{e}）")),
                Ok(v) => {
                    let c = v.counts;
                    out.push(format!(
                        "   完成 {}/{}（{}%），进行中 {}，受阻 {}",
                        c.done,
                        c.total.saturating_sub(c.dropped),
                        c.percent(),
                        c.doing,
                        c.blocked
                    ));
                    // 按父子排成缩进树。
                    let by_id: std::collections::HashMap<&str, &TaskView> =
                        v.tasks.iter().map(|t| (t.task.id.as_str(), t)).collect();
                    fn walk(
                        id: &str,
                        depth: usize,
                        by_id: &std::collections::HashMap<&str, &TaskView>,
                        roster: &Roster,
                        out: &mut Vec<String>,
                    ) {
                        let Some(tv) = by_id.get(id) else { return };
                        let t = &tv.task;
                        let who = t
                            .assignee
                            .as_deref()
                            .map(|a| format!(" @{}", roster.display(a)))
                            .unwrap_or_default();
                        let waiting = if tv.waiting_on.is_empty() {
                            String::new()
                        } else {
                            format!(" 等：{}", tv.waiting_on.join(","))
                        };
                        let reason = if t.blocked_reason.trim().is_empty() {
                            String::new()
                        } else {
                            format!(" 原因：{}", t.blocked_reason.trim())
                        };
                        out.push(format!(
                            "{}{}- [{}] {}  ({}){}{}{}",
                            "   ".repeat(depth + 1),
                            if tv.ready { "▶ " } else { "" },
                            t.status.label(),
                            t.title,
                            t.id,
                            who,
                            waiting,
                            reason
                        ));
                        for c in &tv.children {
                            walk(c, depth + 1, by_id, roster, out);
                        }
                    }
                    for root in &v.roots {
                        walk(root, 0, &by_id, &roster, &mut out);
                    }
                }
            }
        }
        if !goals.issues.is_empty() {
            out.push(format!(
                "\n有 {} 个目标文件读不出来：{}",
                goals.issues.len(),
                goals
                    .issues
                    .iter()
                    .map(|(p, _)| p.as_str())
                    .collect::<Vec<_>>()
                    .join("、")
            ));
        }
        out.join("\n")
    }
}

/// 装团队工具。
///
/// **恒常挂上，不预先探测有没有 `.carter/`。** 两个理由：
///
/// 1. 工具表一变，请求前缀就变（与 `goal.rs` 模块头关于 cache 的说明同一个约束）。
///    如果有没有团队目录决定挂不挂，那么用户点一次「初始化团队」，同一条对话的
///    工具表就变了 —— 缓存全废，而且模型会重新打量整个工具列表。
/// 2. 更实际的问题：工具池在会话起的时候装配一次。初始化完团队目录之后，
///    当前这条对话里根本拿不到这个工具，用户得重开对话才生效 —— 没人会预期到。
///
/// 所以恒常挂上，由工具自己在没有团队目录时给出「先去初始化」的明确错误。
///
/// 只挂**主对话**：侧边聊天（`/btw`）不挂 —— 它是一个不落盘的临时抽屉，在里面
/// 改团队数据等于「问个问题顺手改了账本」。子 agent 也不挂 —— 它们拿的是主对话
/// 工具表的快照，而快照是在这一处之前取的（见 `tools/mod.rs`）。
pub fn attach(cwd: &std::path::Path) -> Arc<dyn Tool> {
    Arc::new(TeamTool::new(cwd.to_path_buf()))
}

#[cfg(test)]
mod tests;
