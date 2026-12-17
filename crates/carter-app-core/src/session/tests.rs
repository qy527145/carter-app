use super::runner::Runner;
use super::*;

/// 排队操作的结果必须能一眼看出来：插队要真的到队首，撤回要真的删掉，
/// 而且都不能误伤别的命令。
#[cfg(test)]
mod queue_tests {
    use super::*;

    pub(super) fn prompt(id: u64) -> Command {
        Command::SendPrompt {
            text: format!("m{id}"),
            id: Some(id),
            interject: false,
        }
    }

    pub(super) fn ids(q: &VecDeque<Command>) -> Vec<Option<u64>> {
        q.iter()
            .map(|c| match c {
                Command::SendPrompt { id, .. } => *id,
                _ => None,
            })
            .collect()
    }

    #[test]
    pub(super) fn promoting_moves_only_that_message_to_the_front() {
        let mut q = VecDeque::from(vec![prompt(1), Command::Cancel, prompt(2), prompt(3)]);
        promote(&mut q, 3);
        assert_eq!(ids(&q), vec![Some(3), Some(1), None, Some(2)]);
    }

    #[test]
    pub(super) fn dropping_removes_exactly_one_and_is_harmless_if_unknown() {
        let mut q = VecDeque::from(vec![prompt(1), prompt(2), prompt(3)]);
        drop_queued(&mut q, 2);
        assert_eq!(ids(&q), vec![Some(1), Some(3)]);
        // 已经开始跑（或已经撤回过）的编号再点一次不该出错。
        drop_queued(&mut q, 99);
        assert_eq!(ids(&q), vec![Some(1), Some(3)]);
    }
}

#[cfg(test)]
mod live_close {
    use super::*;
    use std::time::{Duration, Instant};

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    pub(super) async fn live_close_kills_a_running_bash_promptly() {
        assert!(std::env::var_os("CARTER_HOME").is_some());
        let shell = AppShell::new(carter::config::Config::load().unwrap());
        let dir =
            std::env::temp_dir().join(format!("carter-live-close-{}", crate::protocol::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut rx = shell.subscribe();
        let started = start_session(
            shell.clone(),
            SessionOptions {
                cwd: dir.clone(),
                model: None,
                resume_latest: false,
                resume_id: None,
                new_id: None,
                title: None,
            },
        )
        .unwrap();
        let id = started.handle.id.clone();
        started.handle.send(Command::SendPrompt {
            text: "用 bash 工具执行 `sleep 40 && echo done`，前台执行，不要后台。".into(),
            id: None,
            interject: false,
        });
        loop {
            match tokio::time::timeout(Duration::from_secs(60), rx.recv())
                .await
                .unwrap()
                .unwrap()
            {
                AppEvent::Session {
                    event: SessionEvent::ToolStarted { name, .. },
                    ..
                } if name == "bash" => break,
                _ => {}
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
        let t = Instant::now();
        shell.close_session(&id).await;
        let waited = t.elapsed();
        println!(
            "close_session 返回用了 {waited:?}，done={}",
            started.handle.done.is_cancelled()
        );
        let t = Instant::now();
        while !started.handle.done.is_cancelled() && t.elapsed() < Duration::from_secs(60) {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        println!("runner 真正退出又过了 {:?}", t.elapsed());
        assert!(started.handle.done.is_cancelled());
        assert!(
            waited < Duration::from_secs(5),
            "关会话要在 5 秒内收掉正在跑的 bash"
        );
    }
}

#[cfg(test)]
mod start_session_tests {
    use super::*;

    /// 同步上下文里调用 `start_session` 必须拿到一句能读懂的错，而不是 panic。
    ///
    /// 这条守的是一个真实踩过的坑：Tauri 的**同步**命令跑在主线程上、没有 tokio
    /// runtime，而 `start_session` 要 spawn 会话任务。当时的表现是窗口一亮就闪退，
    /// panic 信息是 "there is no reactor running" —— 从现象完全看不出是命令该写成
    /// async。加这道检查后，同样的错误会自己说清楚。
    ///
    /// 用普通 `#[test]` 而不是 `#[tokio::test]`：前者没有 runtime 上下文，正是要测的场景。
    #[test]
    pub(super) fn start_session_without_a_runtime_says_so_instead_of_panicking() {
        let shell = AppShell::new(carter::config::Config::default());
        let opts = SessionOptions {
            cwd: std::path::PathBuf::from("."),
            model: None,
            resume_latest: false,
            resume_id: None,
            new_id: None,
            title: None,
        };
        // 不用 `expect_err`：`StartedSession` 没实现 Debug，而且这里关心的是「返回 Err」。
        let msg = match start_session(shell, opts) {
            Ok(_) => panic!("没有 runtime 时应当报错而不是成功"),
            Err(e) => e.to_string(),
        };
        assert!(
            msg.contains("tokio runtime"),
            "错误信息要指明根因，实际是：{msg}"
        );
    }

    /// 动作在当前状态下没有意义时，提示必须说清是哪种「没意义」。
    #[test]
    pub(super) fn a_goal_no_op_explains_itself() {
        let none = goal_noop_note(&GoalCommand::Pause, None);
        assert!(none.contains("/goal"), "要告诉用户怎么设：{none}");

        let g = Goal::new("x");
        assert!(goal_noop_note(&GoalCommand::Pause, Some(&g)).contains("不在进行中"));
        let paused = {
            let mut g = g.clone();
            g.status = GoalStatus::Paused;
            g
        };
        assert!(goal_noop_note(&GoalCommand::Resume, Some(&paused)).contains("已经在推进"));
    }

    /// 续接历史会话时按会话自己记的目录跑；目录没了就退回请求里的 cwd。
    ///
    /// 不这么做的话，从「会话」页点开一条别的项目下的会话，会拿家目录去当工作目录 ——
    /// 工具、系统提示、git 快照全错位，而且界面上只表现为「工作目录跳了」。
    #[test]
    pub(super) fn a_resumed_session_keeps_its_own_directory_and_falls_back_when_its_gone() {
        let mine = std::env::temp_dir().join(format!(
            "carter-app-resume-cwd-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&mine).unwrap();

        let requested = std::path::Path::new("/definitely/not/here");
        let recorded = mine.to_string_lossy().to_string();
        assert_eq!(resumed_cwd(&recorded, requested), mine);

        // 记下来的目录已经不在了：别把会话卡死，退回去继续能用。
        let gone = mine.join("deleted-just-now");
        assert_eq!(
            resumed_cwd(&gone.to_string_lossy(), requested),
            requested.to_path_buf()
        );

        std::fs::remove_dir_all(&mine).unwrap();
    }

    /// 一次工具调用只能画**一张**卡，编号用模型给的那个。
    ///
    /// 守的是「明明只调了一次，界面上却有两行一模一样的 `bash`」那个 bug：工具池与
    /// 回调层各套一层 `Recorded` 的话，同一句命令会画两张卡，一张用模型的 `call_id`、
    /// 一张用现编的号，两张还都能拿到结果、都打勾。主会话只在 `wrap_recorded` 这一处
    /// 套（`build_tools` 返回的是裸工具），所以这里数一遍就够。
    #[tokio::test]
    pub(super) async fn one_dispatch_draws_exactly_one_card() {
        struct Echo;
        #[async_trait::async_trait]
        impl Tool for Echo {
            fn name(&self) -> &str {
                "bash"
            }
            fn description(&self) -> &str {
                "echo"
            }
            fn parameters(&self) -> serde_json::Value {
                serde_json::json!({"type": "object"})
            }
            async fn execute(&self, _args: serde_json::Value) -> carter::tools::ToolResult {
                carter::tools::ToolResult::ok("ok")
            }
        }

        let mut bare = carter::tools::ToolRegistry::empty();
        bare.push(Arc::new(Echo));
        let (tx, mut rx) = mpsc::unbounded_channel();
        let sink: crate::tools::record::ToolTx = Arc::new(move |ev| {
            let _ = tx.send(ev);
        });
        let pool = wrap_recorded(
            bare,
            sink,
            None,
            None,
            Arc::new(AtomicU32::new(0)),
            Arc::new(crate::changes::ToolEdits::new(std::path::Path::new("."))),
        );
        assert_eq!(pool.tools().len(), 1, "一个工具只该被套一层");
        let _ = pool.dispatch("bash", serde_json::json!({})).await;

        let mut started = Vec::new();
        let mut finished = 0;
        while let Ok(ev) = rx.try_recv() {
            match ev {
                ToolEvent::Started { call_id, .. } => started.push(call_id),
                ToolEvent::Finished { .. } => finished += 1,
                ToolEvent::Output { .. } => {}
            }
        }
        assert_eq!(started.len(), 1, "一次调用只该画一张卡：{started:?}");
        assert_eq!(finished, 1);
    }
}

#[cfg(test)]
mod no_turn_cap {
    /// 一轮里能调多少次模型，不该由配置拍脑袋定：翻几十个文档的工单很容易超过
    /// carter 默认的 50，撞上之后剩下的工具一条都不执行。
    ///
    /// 现在不再自己驱动循环，这条守的是「交给 carter 的上限被抬掉了」。
    #[test]
    pub(super) fn the_running_loop_has_no_model_call_cap() {
        let src = include_str!("turn.rs");
        let body = src
            .split("async fn run_one_turn(")
            .nth(1)
            .and_then(|s| s.split("async fn drive_goal(").next())
            .expect("找得到 run_one_turn");
        assert!(
            body.contains("agent.max_turns = u32::MAX"),
            "交给 carter 的 agent 配置必须把轮数上限抬掉"
        );
        assert!(
            !body.contains("self.ctx.config.agent.max_turns"),
            "run_one_turn 里不该读配置里的上限"
        );
    }
}
#[cfg(test)]
mod live_commands {
    use super::*;
    use crate::protocol::ToolActionKind;

    /// 一条能调 [`handle_live_command`] 的最小会话上下文：不碰网络、不建工具池。
    pub(super) fn live_ctx() -> SessionCtx {
        struct Quiet;
        #[async_trait::async_trait]
        impl carter::provider::LlmProvider for Quiet {
            async fn stream(
                &self,
                _req: carter::provider::ChatRequest,
            ) -> carter::Result<carter::provider::EventStream> {
                unreachable!("这条测试不发请求")
            }
        }

        let dir = std::env::temp_dir();
        let model = carter::registry::ModelInfo {
            key: "k".into(),
            provider: "p".into(),
            api_name: "m".into(),
            context_window: 100_000,
            max_output_tokens: 8_000,
            tokenizer: "cl100k".into(),
            capabilities: vec![],
            pricing: carter::registry::Pricing {
                input: 0.0,
                output: 0.0,
                cache_write: None,
                cache_read: None,
            },
            default_reasoning: None,
        };
        let (cmd_tx, _cmd_rx) = mpsc::unbounded_channel();
        let tool_edits = Arc::new(crate::changes::ToolEdits::new(&dir));
        let handle = SessionHandle::new(
            "live-cmd-test".into(),
            dir.clone(),
            model.clone(),
            None,
            cmd_tx,
        );
        SessionCtx {
            shell: AppShell::new(Config::default()),
            handle: handle.clone(),
            model,
            provider: Arc::new(Quiet),
            config: Arc::new(Config::default()),
            settings: AppSettings::default(),
            resumed: false,
            cwd: dir.clone(),
            unsupported_server_tools: Vec::new(),
            capture: None,
            include_task: false,
            helpers: Default::default(),
            shells: handle.background.clone(),
            shell_cwd: carter::tools::ShellCwd::new(dir),
            running: crate::tools::control::RunningTools::new(),
            tool_edits,
            pending_model: std::sync::Mutex::new(None),
        }
    }

    pub(super) fn prompt(id: u64, interject: bool) -> Command {
        Command::SendPrompt {
            text: format!("m{id}"),
            id: Some(id),
            interject,
        }
    }

    pub(super) fn ids(q: &VecDeque<Command>) -> Vec<Option<u64>> {
        q.iter()
            .map(|c| match c {
                Command::SendPrompt { id, .. } => *id,
                _ => None,
            })
            .collect()
    }

    /// 这一条守的就是「界面上点『转后台』没反应」：在**一轮正在跑**的时候把命令
    /// 送进 `handle_live_command`，它必须当场打到那条正在执行的工具调用上。
    #[tokio::test]
    pub(super) async fn a_tool_action_mid_turn_reaches_the_running_call() {
        let ctx = live_ctx();
        let (tx, rx) = tokio::sync::oneshot::channel();

        let running = ctx.running.clone();
        let task = tokio::spawn(async move {
            running
                .scope("call_1", None, async move {
                    let control = crate::tools::control::current().expect("scope 里应有控制句柄");
                    tx.send(()).ok();
                    control.backgrounded().await;
                    control.call_id().to_string()
                })
                .await
        });

        // 等工具真的注册进去，再按按钮 —— 与界面上那条命令跑起来之后才出现按钮一样。
        rx.await.unwrap();
        let mut queued = VecDeque::new();
        let (mut goal, mut changes) = (None, None);
        let cancellable = handle_live_command(
            Command::ToolAction {
                call_id: "call_1".into(),
                action: ToolActionKind::Background,
            },
            &ctx,
            &mut queued,
            &mut goal,
            &mut changes,
            0,
        );

        assert_eq!(task.await.unwrap(), "call_1", "按钮要打到正在跑的那一条上");
        assert!(!cancellable, "工具操作不是「停下这一轮」");
        assert!(queued.is_empty(), "工具操作不该进排队");
    }

    /// 找不到对应调用的按钮不算错误：用户点下去与命令结束可能撞在同一毫秒。
    #[test]
    pub(super) fn a_tool_action_for_a_finished_call_is_dropped_quietly() {
        let ctx = live_ctx();
        let mut queued = VecDeque::new();
        let (mut goal, mut changes) = (None, None);
        handle_live_command(
            Command::ToolAction {
                call_id: "never-existed".into(),
                action: ToolActionKind::Interrupt,
            },
            &ctx,
            &mut queued,
            &mut goal,
            &mut changes,
            0,
        );
        assert!(queued.is_empty());
    }

    /// 生成中点「停止」要立刻断流（置取消标记），不能等这一轮跑完。
    #[test]
    pub(super) fn cancel_mid_turn_sets_the_token_immediately() {
        let ctx = live_ctx();
        assert!(!ctx.handle.cancel.is_cancelled());
        let mut queued = VecDeque::new();
        let (mut goal, mut changes) = (None, None);
        let cancellable = handle_live_command(
            Command::Cancel,
            &ctx,
            &mut queued,
            &mut goal,
            &mut changes,
            0,
        );
        assert!(cancellable, "停止是「停下这一轮」");
        assert!(ctx.handle.cancel.is_cancelled());
        assert!(queued.is_empty(), "取消不是一条要排队的消息");
    }

    fn steered(ctx: &SessionCtx) -> Vec<(u64, String)> {
        ctx.handle
            .steer
            .drain()
            .into_iter()
            .map(|p| (p.id, p.raw))
            .collect()
    }

    /// 生成中换模型：不打断这一轮、也不排到轮末，而是记成「这一轮结束后切换」。
    ///
    /// 之前它走兜底分支进 `queued` 队尾 —— 一条跑几分钟的工具链会把切换压到最后，
    /// 用户点完菜单看着标签没变，以为切换坏了。
    #[test]
    pub(super) fn a_model_switch_mid_turn_waits_for_the_turn_boundary() {
        let ctx = live_ctx();
        ctx.handle.steer.set_open(true);
        let mut queued = VecDeque::new();
        let (mut goal, mut changes) = (None, None);
        let stop = handle_live_command(
            Command::SetModel {
                model: "other/model".into(),
            },
            &ctx,
            &mut queued,
            &mut goal,
            &mut changes,
            0,
        );
        assert!(!stop, "换模型不该打断这一轮");
        assert!(queued.is_empty(), "也不该排到轮末等整条任务跑完");
        assert_eq!(
            take_pending_model(&ctx).as_deref(),
            Some("other/model"),
            "记在轮次边界取走的位置上"
        );
    }

    /// 又选回正在用的那个：挂起的切换撤掉，不会在轮末白切一次。
    #[test]
    pub(super) fn picking_the_current_model_again_drops_the_pending_switch() {
        let ctx = live_ctx();
        ctx.handle.steer.set_open(true);
        let mut queued = VecDeque::new();
        let (mut goal, mut changes) = (None, None);
        handle_live_command(
            Command::SetModel {
                model: "other/model".into(),
            },
            &ctx,
            &mut queued,
            &mut goal,
            &mut changes,
            0,
        );
        handle_live_command(
            Command::SetModel {
                model: ctx.model.key.clone(),
            },
            &ctx,
            &mut queued,
            &mut goal,
            &mut changes,
            0,
        );
        assert_eq!(take_pending_model(&ctx), None);
    }

    /// `run_turn` 跑着时，用户发的消息作为插话等下一次请求带走 —— 不排到轮末，也不打断。
    #[test]
    pub(super) fn a_prompt_mid_turn_steers_the_next_request() {
        let ctx = live_ctx();
        ctx.handle.steer.set_open(true);
        let mut queued = VecDeque::new();
        let (mut goal, mut changes) = (None, None);
        let cancellable = handle_live_command(
            prompt(1, false),
            &ctx,
            &mut queued,
            &mut goal,
            &mut changes,
            0,
        );
        assert!(!cancellable, "插话不打断这一轮");
        assert!(queued.is_empty(), "插话不进轮末的队列");
        assert!(!ctx.handle.cancel.is_cancelled());
        let pending = ctx.handle.steer.drain();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].raw, "m1", "界面显示的是原文");
        assert!(crate::steer::is_steer(&pending[0].text), "发给模型的带抬头");
    }

    /// 没编号的（系统送进来的）、没有 `run_turn` 在跑时（压缩中）到的，照旧排到轮末。
    #[test]
    pub(super) fn system_prompts_and_closed_doors_still_queue() {
        let ctx = live_ctx();
        let mut queued = VecDeque::new();
        let (mut goal, mut changes) = (None, None);
        let system = Command::SendPrompt {
            text: "【后台命令】结束了".into(),
            id: None,
            interject: false,
        };
        ctx.handle.steer.set_open(true);
        handle_live_command(system, &ctx, &mut queued, &mut goal, &mut changes, 0);
        ctx.handle.steer.set_open(false);
        handle_live_command(
            prompt(2, false),
            &ctx,
            &mut queued,
            &mut goal,
            &mut changes,
            0,
        );
        assert_eq!(ids(&queued), vec![None, Some(2)]);
        assert!(steered(&ctx).is_empty());
    }

    /// 插话还没被带走时：撤回就删掉；提到最前 = 停下这一轮，它作为下一轮先跑。
    #[test]
    pub(super) fn a_pending_steer_can_be_dropped_or_promoted() {
        let ctx = live_ctx();
        ctx.handle.steer.set_open(true);
        let mut queued = VecDeque::from(vec![prompt(9, false)]);
        let (mut goal, mut changes) = (None, None);
        for id in [1, 2, 3] {
            handle_live_command(
                prompt(id, false),
                &ctx,
                &mut queued,
                &mut goal,
                &mut changes,
                0,
            );
        }
        handle_live_command(
            Command::DropPrompt { id: 2 },
            &ctx,
            &mut queued,
            &mut goal,
            &mut changes,
            0,
        );
        let stop = handle_live_command(
            Command::PromotePrompt { id: 3 },
            &ctx,
            &mut queued,
            &mut goal,
            &mut changes,
            0,
        );
        assert!(stop, "提到最前要停下这一轮");
        assert!(ctx.handle.cancel.is_cancelled());
        // 提的那条最先，其余插话按原顺序跟着，之前就排着的在最后。
        assert_eq!(ids(&queued), vec![Some(3), Some(1), Some(9)]);
        assert!(steered(&ctx).is_empty());
    }

    /// 插队 = 中断本轮 + 排到队首；还没带走的插话跟在它后面。
    #[test]
    pub(super) fn interjecting_cancels_and_jumps_the_queue() {
        let ctx = live_ctx();
        let mut queued = VecDeque::from(vec![prompt(1, false)]);
        let (mut goal, mut changes) = (None, None);

        let cancellable = handle_live_command(
            prompt(2, true),
            &ctx,
            &mut queued,
            &mut goal,
            &mut changes,
            0,
        );
        assert!(cancellable, "插队要打断这一轮");
        assert_eq!(ids(&queued), vec![Some(2), Some(1)]);
        assert!(ctx.handle.cancel.is_cancelled());

        // 已经有插话在等：插队那条最先，插话按原顺序跟着，之前就排着的在最后。
        ctx.handle.cancel.reset();
        ctx.handle.steer.set_open(true);
        let mut queued = VecDeque::from(vec![prompt(1, false)]);
        for id in [3, 4] {
            handle_live_command(
                prompt(id, false),
                &ctx,
                &mut queued,
                &mut goal,
                &mut changes,
                0,
            );
        }
        assert!(!ctx.handle.cancel.is_cancelled(), "普通发送不该打断这一轮");
        handle_live_command(
            prompt(5, true),
            &ctx,
            &mut queued,
            &mut goal,
            &mut changes,
            0,
        );
        assert_eq!(ids(&queued), vec![Some(5), Some(3), Some(4), Some(1)]);
        assert!(steered(&ctx).is_empty());
    }

    /// 其它命令（压缩、开新一期…）照旧排队，等这一轮跑完再处理。
    #[test]
    pub(super) fn everything_else_waits_for_the_turn_to_end() {
        let ctx = live_ctx();
        let mut queued = VecDeque::new();
        let (mut goal, mut changes) = (None, None);
        handle_live_command(
            Command::Compact,
            &ctx,
            &mut queued,
            &mut goal,
            &mut changes,
            0,
        );
        assert!(matches!(queued.front(), Some(Command::Compact)));
    }

    /// 生成中渠道改名：标签当场换成新渠道名（实际请求名不变），按新名字重新解析
    /// 挂到下一个轮次边界 —— 这一轮接着用手上的 provider，不被打断。
    #[test]
    pub(super) fn a_provider_rename_mid_turn_renames_the_label_and_waits_for_the_boundary() {
        let mut ctx = live_ctx();
        ctx.model.key = "old/sonnet".into();
        ctx.model.provider = "old".into();
        ctx.model.api_name = "claude-sonnet".into();
        let mut events = ctx.shell.subscribe();
        let mut queued = VecDeque::new();
        let (mut goal, mut changes) = (None, None);

        let stop = handle_live_command(
            Command::ProviderRenamed {
                from: "old".into(),
                to: "new".into(),
            },
            &ctx,
            &mut queued,
            &mut goal,
            &mut changes,
            0,
        );
        assert!(!stop, "渠道改名不是停下这一轮");
        assert!(
            queued.is_empty(),
            "不排进轮末队列：/goal 连着跑多轮时排队要等整串结束，挂起切换每轮开头就会取走"
        );
        assert_eq!(
            take_pending_model(&ctx).as_deref(),
            Some("new/sonnet"),
            "按新渠道名挂到下一个轮次边界"
        );
        let mut got = None;
        while let Ok(ev) = events.try_recv() {
            if let AppEvent::Session {
                event: SessionEvent::ModelChanged { model, model_ref },
                ..
            } = ev
            {
                got = Some((model, model_ref));
            }
        }
        assert_eq!(
            got,
            Some(("claude-sonnet".to_string(), "new/sonnet".to_string())),
            "标签当场换成新引用，实际请求名不变"
        );
    }

    /// 生成中已经挂着一个换模型（选的是旧渠道下的另一个模型）：渠道改名时它的
    /// 名字也要跟着改 —— 否则到边界时旧渠道已经不在配置里，那次切换只会报找不到渠道。
    #[test]
    pub(super) fn a_provider_rename_mid_turn_renames_an_already_pending_switch() {
        let mut ctx = live_ctx();
        ctx.model.key = "old/sonnet".into();
        ctx.model.provider = "old".into();
        let mut queued = VecDeque::new();
        let (mut goal, mut changes) = (None, None);
        handle_live_command(
            Command::SetModel {
                model: "old/opus".into(),
            },
            &ctx,
            &mut queued,
            &mut goal,
            &mut changes,
            0,
        );
        handle_live_command(
            Command::ProviderRenamed {
                from: "old".into(),
                to: "new".into(),
            },
            &ctx,
            &mut queued,
            &mut goal,
            &mut changes,
            0,
        );
        assert_eq!(take_pending_model(&ctx).as_deref(), Some("new/opus"));
    }

    /// 别的渠道改名，这条会话不动。
    #[test]
    pub(super) fn a_provider_rename_for_another_channel_leaves_the_session_alone() {
        let ctx = live_ctx();
        let mut queued = VecDeque::new();
        let (mut goal, mut changes) = (None, None);
        handle_live_command(
            Command::ProviderRenamed {
                from: "other".into(),
                to: "renamed".into(),
            },
            &ctx,
            &mut queued,
            &mut goal,
            &mut changes,
            0,
        );
        assert_eq!(take_pending_model(&ctx), None);
    }
}

/// 渠道改名会改写开着的会话句柄上的模型引用（见 `session::follow_provider_rename`）。
#[cfg(test)]
mod provider_rename {
    use super::*;

    fn info(key: &str, provider: &str) -> ModelInfo {
        ModelInfo {
            key: key.into(),
            provider: provider.into(),
            api_name: key
                .split_once('/')
                .map(|(_, m)| m.to_string())
                .unwrap_or_else(|| key.into()),
            context_window: 100_000,
            max_output_tokens: 8_000,
            tokenizer: "cl100k".into(),
            capabilities: vec![],
            pricing: carter::registry::Pricing {
                input: 0.0,
                output: 0.0,
                cache_write: None,
                cache_read: None,
            },
            default_reasoning: None,
        }
    }

    /// 改渠道名要**立刻**改掉开着的会话句柄上的模型引用：
    ///
    /// * 界面标签靠会话自己报的引用 —— 不改就一直写着旧渠道名；
    /// * `/btw` 按父会话句柄上的引用去新配置里解析 —— 不改就报找不到渠道。
    ///
    /// 重新解析交给会话任务（`Command::ProviderRenamed`），句柄先换。
    #[test]
    pub(super) fn renaming_a_provider_rewrites_open_handles_immediately() {
        let shell = AppShell::new(Config::default());
        let dir = std::env::temp_dir();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let handle = SessionHandle::new(
            "rename-live".into(),
            dir.clone(),
            info("old/sonnet", "old"),
            None,
            tx,
        );
        shell.sessions.insert(handle.id.clone(), handle.clone());

        let (tx2, mut rx2) = mpsc::unbounded_channel();
        let other = SessionHandle::new(
            "rename-other".into(),
            dir,
            info("other/opus", "other"),
            None,
            tx2,
        );
        shell.sessions.insert(other.id.clone(), other.clone());

        crate::session::follow_provider_rename(&shell, "old", "new");

        let m = handle.model.load_full();
        assert_eq!(m.key, "new/sonnet");
        assert_eq!(m.provider, "new");
        assert_eq!(m.api_name, "sonnet", "模型本身不变");
        match rx.try_recv() {
            Ok(Command::ProviderRenamed { from, to }) => {
                assert_eq!((from.as_str(), to.as_str()), ("old", "new"));
            }
            _ => panic!("会话任务应当收到 ProviderRenamed"),
        }
        assert!(rx2.try_recv().is_err(), "别的渠道的会话不该被动");
        assert_eq!(other.model.load().key, "other/opus");
    }
}

#[cfg(test)]
mod live_turn {
    //! 一轮**真的在跑**的时候，界面上的命令要当场生效。
    //!
    //! 这里驱动的是完整的 `run_one_turn`（内部就是 carter 的 `run_turn`），只是不走
    //! `run_sequence` —— 于是不碰标题、`prompts/`、`timeline/` 这些落盘的东西，测试
    //! 可以随便跑，也不会在用户机器上留下文件。
    //!
    //! 守的是「点『转后台』没反应」：那条命令必须打到正在跑的工具调用上，工具立刻
    //! 返回 `shell_id` 而不是等满整条命令。

    use super::*;
    use carter::provider::{ChatRequest, EventStream, FinishReason, StreamChunk};
    use std::time::Duration;

    /// 第一次请求：让模型调 `bash` 跑一条很久的命令。第二次：说一句话收尾。
    /// 每次请求的消息都记下来，供断言「哪句话在哪一次请求里」。
    #[derive(Default)]
    struct Scripted(
        std::sync::atomic::AtomicUsize,
        std::sync::Mutex<Vec<Vec<carter::provider::WireMessage>>>,
    );

    #[async_trait::async_trait]
    impl carter::provider::LlmProvider for Scripted {
        async fn stream(&self, req: ChatRequest) -> carter::Result<EventStream> {
            use std::sync::atomic::Ordering;
            self.1.lock().unwrap().push(req.wire.messages.clone());
            let n = self.0.fetch_add(1, Ordering::SeqCst);
            let chunks: Vec<carter::Result<StreamChunk>> = if n == 0 {
                vec![
                    Ok(StreamChunk::ToolCallDelta {
                        index: 0,
                        id: "call_from_model".into(),
                        name_delta: Some("bash".into()),
                        arguments_delta: Some(
                            serde_json::json!({ "command": "sleep 60", "timeout": 120 })
                                .to_string(),
                        ),
                    }),
                    Ok(StreamChunk::Finish {
                        reason: FinishReason::ToolCall,
                    }),
                ]
            } else {
                vec![
                    Ok(StreamChunk::text("好了")),
                    Ok(StreamChunk::Finish {
                        reason: FinishReason::Stop,
                    }),
                ]
            };
            Ok(Box::pin(futures::stream::iter(chunks)))
        }
    }

    pub(super) fn model() -> ModelInfo {
        ModelInfo {
            key: "k".into(),
            provider: "p".into(),
            api_name: "m".into(),
            context_window: 100_000,
            max_output_tokens: 8_000,
            tokenizer: "cl100k".into(),
            capabilities: vec![carter::registry::Capability::Tools],
            pricing: carter::registry::Pricing {
                input: 0.0,
                output: 0.0,
                cache_write: None,
                cache_read: None,
            },
            default_reasoning: None,
        }
    }

    /// 等一条事件，超时就失败 —— 卡住的测试要自己说清卡在哪一步。
    pub(super) async fn wait_for(
        events: &mut tokio::sync::broadcast::Receiver<AppEvent>,
        what: &str,
        mut hit: impl FnMut(&SessionEvent) -> bool,
    ) -> SessionEvent {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            let ev = tokio::time::timeout(left, events.recv())
                .await
                .unwrap_or_else(|_| panic!("等「{what}」超时"))
                .expect("事件通道关了");
            if let AppEvent::Session { event, .. } = ev
                && hit(&event)
            {
                return event;
            }
        }
    }

    struct Fixture {
        runner: Runner,
        handle: Arc<SessionHandle>,
        events: tokio::sync::broadcast::Receiver<AppEvent>,
        provider: Arc<Scripted>,
        dir: std::path::PathBuf,
    }

    /// 测试期间的 `CARTER_APP_HOME`：drop 时恢复原值并放锁。
    ///
    /// 会话跑一轮会把用量写进 `usage/`（见 [`crate::usage::record`]）。不隔离的话
    /// 这些账会落在用户真实的 `~/.carter-app/usage/` 里 —— 用量页上那行
    /// 「`m` · 0 token · $0」就是这么来的：`m` 是 [`model`] 那个假模型的
    /// `api_name`，`*-test` 是这些测试的会话 id。
    ///
    /// 环境变量是进程级的，必须拿着 [`crate::paths::ENV_LOCK`] 过完整个测试，
    /// 否则并行的其它测试会把 `CARTER_APP_HOME` 顶掉、账又漏回去。
    pub(super) struct EnvHome {
        prev: Option<std::ffi::OsString>,
        _lock: std::sync::MutexGuard<'static, ()>,
    }

    impl Drop for EnvHome {
        fn drop(&mut self) {
            match self.prev.take() {
                // SAFETY: 锁还在这条 guard 手里，与其它改环境变量的测试串行。
                Some(v) => unsafe { std::env::set_var("CARTER_APP_HOME", v) },
                None => unsafe { std::env::remove_var("CARTER_APP_HOME") },
            }
        }
    }

    /// 把 `CARTER_APP_HOME` 指到 `dir`，数据目录（`usage/`、`timeline/` 等）跟着落进临时目录。
    pub(super) fn isolate_home(dir: &std::path::Path) -> EnvHome {
        let lock = crate::paths::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var_os("CARTER_APP_HOME");
        // SAFETY: 与其它改进程级环境变量的测试共用 `paths::ENV_LOCK`。
        unsafe { std::env::set_var("CARTER_APP_HOME", dir) };
        EnvHome { prev, _lock: lock }
    }

    /// 一条会话：历史里一句「跑一条很久的命令」，模型第一下就调 `sleep 60`。
    ///
    /// 返回的 [`EnvHome`] 要在测试里绑一个名字拿住（`let (fixture, _env) = …`）：
    /// 它一 drop，`CARTER_APP_HOME` 就恢复原值了。
    fn fixture(tag: &str) -> (Fixture, EnvHome) {
        use std::sync::atomic::AtomicU32;

        let dir = std::env::temp_dir().join(format!(
            "carter-app-{tag}-{}-{}",
            std::process::id(),
            crate::protocol::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let env = isolate_home(&dir);

        let shell = AppShell::new(Config::default());
        let events = shell.subscribe();
        let provider = Arc::new(Scripted::default());
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let m = model();
        let handle =
            SessionHandle::new(format!("{tag}-test"), dir.clone(), m.clone(), None, cmd_tx);

        let ctx = SessionCtx {
            shell: shell.clone(),
            handle: handle.clone(),
            model: m.clone(),
            provider: provider.clone(),
            config: Arc::new(Config::default()),
            settings: AppSettings::default(),
            resumed: false,
            cwd: dir.clone(),
            unsupported_server_tools: Vec::new(),
            capture: None,
            include_task: false,
            helpers: Default::default(),
            shells: handle.background.clone(),
            shell_cwd: carter::tools::ShellCwd::new(dir.clone()),
            running: crate::tools::control::RunningTools::new(),
            tool_edits: Arc::new(crate::changes::ToolEdits::new(&dir)),
            pending_model: std::sync::Mutex::new(None),
        };
        let mut thread = Thread::new_empty();
        thread.append_user("跑一条很久的命令");
        let meta = session::SessionMeta {
            id: handle.id.clone(),
            format_version: session::CURRENT_FORMAT_VERSION,
            parent_id: None,
            forked_from: None,
            cwd: dir.to_string_lossy().to_string(),
            git: None,
            title: Some("测试".into()),
            carter_version: env!("CARGO_PKG_VERSION").to_string(),
            model: m.key.clone(),
            created_at: crate::protocol::now_ms(),
        };
        let runner = Runner {
            ctx,
            thread,
            meta,
            cmd_rx,
            tool_tx: Some(emit_tool_event(shell.clone(), handle.id.clone())),
            ask_tx: None,
            mcp_tools: Vec::new(),
            activity: Arc::new(AtomicU32::new(0)),
            goal_signal: Arc::new(GoalSignal::default()),
            goal: None,
            downgraded_goal: false,
            queued: VecDeque::new(),
            // 固定系统提示：不去读用户机器上的 `~/.carter/system.md` / 技能目录。
            fixed_system: Some(vec![crate::session::SystemSeg::new(
                crate::session::SegKind::Persona,
                "测试系统提示",
            )]),
            title_pending: false,
            title_seed: None,
            last_message_at: None,
            changes: None,
            changes_turn: 0,
            model_unsaved: false,
            overhead: 0,
            breakdown: None,
            reported: Arc::default(),
        };
        (
            Fixture {
                runner,
                handle,
                events,
                provider,
                dir,
            },
            env,
        )
    }

    #[tokio::test(flavor = "multi_thread")]
    pub(super) async fn a_background_action_reaches_the_command_running_inside_the_turn() {
        let (
            Fixture {
                mut runner,
                handle,
                mut events,
                dir,
                ..
            },
            _env,
        ) = fixture("live-turn");
        let turn = tokio::spawn(async move { runner.run_one_turn(None).await });

        // 工具卡片上的编号必须是**模型给的**那个 —— 界面靠它把按钮送回后端。
        let started = wait_for(&mut events, "工具开始", |e| {
            matches!(e, SessionEvent::ToolStarted { .. })
        })
        .await;
        let SessionEvent::ToolStarted { call_id, name, .. } = started else {
            unreachable!()
        };
        assert_eq!(name, "bash");
        assert_eq!(call_id, "call_from_model", "卡片编号要用模型给的那个");

        // 界面上就是这一刻点「转后台」。
        assert!(handle.send(Command::ToolAction {
            call_id: call_id.clone(),
            action: crate::protocol::ToolActionKind::Background,
        }));

        let finished = wait_for(&mut events, "工具结束", |e| {
            matches!(e, SessionEvent::ToolFinished { .. })
        })
        .await;
        let SessionEvent::ToolFinished {
            call_id: done_id,
            content,
            ..
        } = finished
        else {
            unreachable!()
        };
        assert_eq!(done_id, call_id);
        assert!(content.contains("shell_id="), "应当转成后台：{content}");

        // 这一轮照常收尾（模型拿到了结果、说了最后一句话）。
        let result = tokio::time::timeout(Duration::from_secs(30), turn)
            .await
            .expect("转后台之后这一轮应当立刻收尾")
            .unwrap();
        assert!(!result.failed, "转后台不该把这一轮弄失败");
        assert!(result.used_tools);

        // 用量账要落在隔离的数据目录里（`CARTER_APP_HOME` 已指到 `dir`）。
        // 漏回去的话，用户真实账本会多出「m」那行假模型 —— 用量页上就是这么冒出来的。
        assert!(
            dir.join("usage").join("log.jsonl").is_file(),
            "这一轮的用量明细该记在临时数据目录，而不是 ~/.carter-app"
        );

        handle.background.kill_all();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 后台任务条上的「终止」：会话把它当「用户终止」，模型会收到与「自己跑完」不同的通知。
    #[tokio::test(flavor = "multi_thread")]
    pub(super) async fn the_terminate_button_kills_a_background_command_as_the_user() {
        let (
            Fixture {
                mut runner,
                handle,
                mut events,
                dir,
                ..
            },
            _env,
        ) = fixture("kill-bg");
        let mut done = handle.background.subscribe();
        let turn = tokio::spawn(async move {
            let r = runner.run_one_turn(None).await;
            (r, runner)
        });
        let started = wait_for(&mut events, "工具开始", |e| {
            matches!(e, SessionEvent::ToolStarted { .. })
        })
        .await;
        let SessionEvent::ToolStarted { call_id, .. } = started else {
            unreachable!()
        };
        assert!(handle.send(Command::ToolAction {
            call_id,
            action: crate::protocol::ToolActionKind::Background,
        }));
        let (_, mut runner) = tokio::time::timeout(Duration::from_secs(30), turn)
            .await
            .expect("这一轮应当收尾")
            .unwrap();

        let running = handle.background.running();
        assert_eq!(running.len(), 1);
        assert_eq!(running[0].origin, carter::tools::Origin::User);
        let id = running[0].id.clone();

        // 空闲时按「终止」走的是 runner 的命令分发。
        runner
            .handle_command(Command::KillShell {
                shell_id: id.clone(),
            })
            .await;
        assert!(handle.background.running().is_empty());
        let got = tokio::time::timeout(Duration::from_secs(5), done.recv()).await;
        assert_eq!(got.ok().flatten().as_deref(), Some(id.as_str()));
        let text = handle
            .background
            .completion(&id)
            .expect("用户终止要通知模型");
        assert!(text.contains("已被用户终止"), "{text}");

        std::fs::remove_dir_all(&dir).ok();
    }

    /// 工具还在跑时用户发了一句：工具结果回灌的**那一次**请求就带上它，不等这一轮结束；
    /// 它进了历史但不算新的一轮，界面收到 `prompt_injected`。
    #[tokio::test(flavor = "multi_thread")]
    pub(super) async fn a_prompt_sent_mid_turn_rides_the_next_request() {
        let (
            Fixture {
                mut runner,
                handle,
                mut events,
                provider,
                dir,
            },
            _env,
        ) = fixture("steer-turn");
        let turn = tokio::spawn(async move {
            let r = runner.run_one_turn(None).await;
            (r, runner)
        });

        let started = wait_for(&mut events, "工具开始", |e| {
            matches!(e, SessionEvent::ToolStarted { .. })
        })
        .await;
        let SessionEvent::ToolStarted { call_id, .. } = started else {
            unreachable!()
        };
        // 工具跑着的时候说一句，再让工具收尾（转后台立刻返回）。
        assert!(handle.send(Command::SendPrompt {
            text: "顺便把测试也跑一下".into(),
            id: Some(7),
            interject: false,
        }));
        // 命令通道是会话任务在 select 里读的：等它真的进了插话队列再放工具走，
        // 否则工具可能先返回、下一次请求在插话到之前就发出去了。
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while handle.steer.drain_peek_len() == 0 {
            assert!(tokio::time::Instant::now() < deadline, "插话没进队列");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(handle.send(Command::ToolAction {
            call_id,
            action: crate::protocol::ToolActionKind::Background,
        }));

        let injected = wait_for(&mut events, "插话送达", |e| {
            matches!(e, SessionEvent::PromptInjected { .. })
        })
        .await;
        let SessionEvent::PromptInjected { prompt_id, prompt } = injected else {
            unreachable!()
        };
        assert_eq!(prompt_id, 7);
        assert_eq!(prompt, "顺便把测试也跑一下", "界面拿到的是原文");

        let (result, runner) = tokio::time::timeout(Duration::from_secs(30), turn)
            .await
            .expect("这一轮应当收尾")
            .unwrap();
        assert!(!result.failed);

        let reqs = provider.1.lock().unwrap().clone();
        assert_eq!(
            reqs.len(),
            2,
            "插话搭工具结果那一次请求走，不多发也不另起一轮"
        );
        let last = reqs[1].last().unwrap();
        assert!(
            last.concat_text().ends_with("顺便把测试也跑一下"),
            "第二次请求的最后一条就是插话：{:?}",
            last.concat_text()
        );
        assert!(crate::steer::is_steer(&last.concat_text()));
        // 进了历史、但不算新的一轮。
        assert_eq!(crate::view::user_turn_count(&runner.thread.messages), 1);
        assert!(runner.queued.is_empty(), "已经送达的不该再排到轮末");

        handle.background.kill_all();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 目标模式自动继续之前要让路：用户在等的话（排着的消息、工单面板上的答复）
    /// 先送进去，而不是一直续到目标跑完 —— 那就是「答了选择题没反应，强制停止才发出去」。
    #[test]
    pub(super) fn goal_auto_continue_yields_to_someone_waiting() {
        let (
            Fixture {
                mut runner,
                handle,
                dir,
                ..
            },
            _env,
        ) = fixture("goal-yield");
        assert!(!runner.someone_waiting(), "没人等就照常继续");

        // 轮间到达、还在命令通道里的用户消息：收进队列，并让路。
        assert!(handle.send(Command::SendPrompt {
            text: "选 B".into(),
            id: Some(7),
            interject: false,
        }));
        assert!(runner.someone_waiting());
        assert!(
            matches!(
                runner.queued.front(),
                Some(Command::SendPrompt { id: Some(7), .. })
            ),
            "那条消息要排在队里等着跑：{:?}",
            runner.queued.len()
        );
        runner.queued.clear();

        // 换模型这类命令不让路：它跑完不会再把目标推起来。
        runner.queued.push_back(Command::Compact);
        assert!(!runner.someone_waiting());
        runner.queued.clear();

        // 轮间按了停止：当场生效，不再继续。
        assert!(handle.send(Command::Cancel));
        assert!(runner.someone_waiting());
        runner.ctx.handle.cancel.reset();

        // 工单还在「进行中」时面板上的答复进 `pending`，只在 Idle 时才送：要让路。
        let store = crate::assistant::AssistantStore::open(dir.join("assistant.json"));
        let shell = Arc::new(
            Arc::into_inner(AppShell::new(Config::default()))
                .unwrap()
                .with_assistant(store.clone()),
        );
        runner.ctx.shell = shell;
        let tid = store
            .with(|s| s.open_ticket(&crate::assistant::tests::source(), "r", "a", "a", vec![]))
            .unwrap();
        store
            .with(|s| {
                let t = s.ticket_mut(&tid).unwrap();
                t.session_id = Some(handle.id.clone());
                t.status = crate::assistant::TicketStatus::Working;
            })
            .unwrap();
        assert!(!runner.someone_waiting(), "工单没攒着话就不让路");
        store
            .with(|s| {
                s.ticket_mut(&tid)
                    .unwrap()
                    .pending
                    .push("用户回复：选 B".into())
            })
            .unwrap();
        assert!(runner.someone_waiting());

        std::fs::remove_dir_all(&dir).ok();
    }

    /// 历史自愈：只发出、没收到结果的工具调用要补成一对事件。界面上那张卡片
    /// 会一直转，直到这里把它画完整 —— 而磁盘上的历史也必须跟着补，否则下次
    /// 打开会话时它又消失一次。
    #[tokio::test(flavor = "multi_thread")]
    pub(super) async fn settling_history_draws_cards_for_interrupted_tools() {
        use carter::provider::{Block, Role, WireMessage};

        let (
            Fixture {
                mut runner,
                mut events,
                dir,
                ..
            },
            _env,
        ) = fixture("settle-history");

        runner.thread.messages.push(WireMessage::new(
            Role::Assistant,
            vec![Block::ToolUse {
                id: "call-orphan".into(),
                name: "bash".into(),
                input: serde_json::json!({"command": "sleep 9"}),
                cache: None,
            }],
        ));

        runner.settle_history();

        let started = wait_for(&mut events, "工具开始", |e| {
            matches!(e, SessionEvent::ToolStarted { .. })
        })
        .await;
        let SessionEvent::ToolStarted { call_id, .. } = started else {
            unreachable!()
        };
        assert_eq!(call_id, "call-orphan", "补的必须是那一条没结果的调用");

        let finished = wait_for(&mut events, "工具结束", |e| {
            matches!(e, SessionEvent::ToolFinished { .. })
        })
        .await;
        let SessionEvent::ToolFinished { ok, content, .. } = finished else {
            unreachable!()
        };
        assert!(!ok, "被中断的调用不能标成成功");
        assert!(content.contains("中断") || !content.is_empty());

        std::fs::remove_dir_all(&dir).ok();
    }

    /// 还没说过话的新会话换模型 / 渠道改名：不先往会话文件里写 `SessionMeta` ——
    /// 惰性 Recorder 会因此把文件建出来，一条空会话就出现在侧栏里。
    /// 第一条消息落盘后由 `flush_model` 补写，文件最后那份 `SessionMeta` 是新模型。
    #[test]
    pub(super) fn a_model_change_before_the_first_message_waits_for_the_file_to_exist() {
        let (
            Fixture {
                mut runner, dir, ..
            },
            _env,
        ) = fixture("unsent-model");
        let path = dir.join("unsent.jsonl");
        let header = carter::session::Record::new(carter::session::RecordKind::SessionMeta(
            runner.meta.clone(),
        ));
        let mut thread = Thread::new_empty();
        thread.set_recorder(Arc::new(carter::session::Recorder::deferred(
            &path, &header,
        )));
        runner.thread = thread;
        runner.ctx.model.key = "new/sonnet".into();
        runner.ctx.model.provider = "new".into();

        runner.persist_model();
        assert!(!path.exists(), "一句没发的新会话不该因为换模型落到盘上");

        runner.thread.append_user("第一句话");
        runner.flush_model();
        assert!(path.exists(), "第一条消息落盘后文件才建出来");
        assert_eq!(
            crate::transcript::model_ref(&path).as_deref(),
            Some("new/sonnet"),
            "欠着的那条 SessionMeta 要补在文件里"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 空闲时收到渠道改名：按新名字重新解析出 provider（`provider` 字段也换到新渠道，
    /// 起标题、代理、抓包查的都是它），模型本身与连接信息不变，并通知界面换标签。
    #[test]
    pub(super) fn following_a_provider_rename_rebinds_an_idle_session_to_the_new_name() {
        let (
            Fixture {
                mut runner,
                handle,
                mut events,
                dir,
                ..
            },
            _env,
        ) = fixture("provider-rename");
        // 隔离模型缓存目录：`catalog::read_cache` 缺缓存时会写一份内置快照。
        let prev = std::env::var_os("CARTER_HOME");
        let home = dir.join("carter-home");
        std::fs::create_dir_all(&home).unwrap();
        // SAFETY: `fixture` 返回的 `EnvHome` 攥着 `paths::ENV_LOCK`，别的测试进不来。
        unsafe { std::env::set_var("CARTER_HOME", &home) };

        let mut config = Config::default();
        let mut models = std::collections::HashMap::new();
        models.insert(
            "m".to_string(),
            carter::config::ModelEntry {
                meta: "local/m".into(),
                api_name: Some("m-upstream".into()),
                default_reasoning: None,
            },
        );
        config.providers.insert(
            "new".into(),
            carter::config::ProviderConfig {
                kind: "openai_chat".into(),
                api_key: Some("sk-test".into()),
                base_url: Some("http://127.0.0.1:9/v1".into()),
                models,
                ..Default::default()
            },
        );
        runner.ctx.shell.config.store(Arc::new(config));
        runner.ctx.model = ModelInfo {
            key: "old/m".into(),
            provider: "old".into(),
            api_name: "m".into(),
            ..runner.ctx.model.clone()
        };
        handle.model.store(Arc::new(runner.ctx.model.clone()));

        runner.follow_provider_rename("old", "new");
        match prev {
            Some(v) => unsafe { std::env::set_var("CARTER_HOME", v) },
            None => unsafe { std::env::remove_var("CARTER_HOME") },
        }

        assert_eq!(runner.ctx.model.key, "new/m");
        assert_eq!(
            runner.ctx.model.provider, "new",
            "provider 查配置要认新渠道"
        );
        assert_eq!(runner.ctx.model.api_name, "m-upstream");
        assert_eq!(handle.model.load().key, "new/m");
        let mut got = None;
        while let Ok(ev) = events.try_recv() {
            if let AppEvent::Session {
                event: SessionEvent::ModelChanged { model_ref, .. },
                ..
            } = ev
            {
                got = Some(model_ref);
            }
        }
        assert_eq!(got.as_deref(), Some("new/m"), "界面标签要跟着换");
        std::fs::remove_dir_all(&dir).ok();
    }
}

/// 后台子 agent 表与会话的接法：起一组 → 提醒条看得到 → 跑完发完成通知、提醒条清空、
/// 通知正文以 `AGENT_DONE_MARK` 开头带结论（runner 空闲时把它当一条消息唤醒新一轮）。
///
/// 走**真的** `TaskTool`（一个立刻回话的假 provider），不去戳登记表的私有方法：
/// 界面接的就是这条公开的路。
#[cfg(test)]
mod background_agents {
    use super::*;
    use carter::provider::{ChatRequest, EventStream, FinishReason, StreamChunk};
    use std::time::Duration;

    struct Fixed;
    #[async_trait::async_trait]
    impl carter::provider::LlmProvider for Fixed {
        async fn stream(&self, _req: ChatRequest) -> carter::Result<EventStream> {
            Ok(Box::pin(futures::stream::iter(vec![
                Ok(StreamChunk::text("结论甲")),
                Ok(StreamChunk::Finish {
                    reason: FinishReason::Stop,
                }),
            ])))
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_background_group_shows_on_the_bar_then_wakes_the_session() {
        let shell = AppShell::new(Config::default());
        let (cmd_tx, _cmd_rx) = mpsc::unbounded_channel();
        let handle = SessionHandle::new(
            "bg-agents-test".into(),
            std::env::temp_dir(),
            live_turn::model(),
            None,
            cmd_tx,
        );
        shell.sessions.insert(handle.id.clone(), handle.clone());
        let mut events = shell.subscribe();
        super::watch_background(&shell, &handle);
        let mut done = handle.background_agents.subscribe();

        let factory: carter::agent::ToolFactory = Arc::new(Vec::new);
        let task = carter::agent::TaskTool::new(
            Arc::new(Fixed),
            live_turn::model(),
            carter::config::AgentConfig::default(),
            "system".into(),
            carter::agent::CancelToken::new(),
            factory,
            0,
        )
        .with_background(handle.background_agents.clone());
        let res = task
            .execute(serde_json::json!({
                "tasks": [{ "description": "查依赖", "prompt": "a" }],
                "run_in_background": true
            }))
            .await;
        assert!(res.ok, "{}", res.content);
        let id = res
            .content
            .lines()
            .next()
            .and_then(|l| l.strip_prefix("task_id="))
            .expect("第一行是 task_id")
            .to_string();

        // 起一组：提醒条那条事件带上它，行里有 id 与描述。
        let ev = live_turn::wait_for(
            &mut events,
            "后台子 agent 表",
            |e| matches!(e, SessionEvent::BackgroundAgents { groups } if !groups.is_empty()),
        )
        .await;
        let SessionEvent::BackgroundAgents { groups } = ev else {
            unreachable!()
        };
        assert_eq!(groups[0].id, id);
        assert_eq!(groups[0].agents[0].description, "查依赖");
        assert!(!groups[0].agents[0].id.is_empty());

        // 跑完：完成通知到达，提醒条清空，通知正文带标记与结论。
        let got = tokio::time::timeout(Duration::from_secs(10), done.recv())
            .await
            .unwrap();
        assert_eq!(got.as_deref(), Some(id.as_str()));
        live_turn::wait_for(
            &mut events,
            "提醒条清空",
            |e| matches!(e, SessionEvent::BackgroundAgents { groups } if groups.is_empty()),
        )
        .await;
        let text = handle.background_agents.completion(&id).unwrap();
        assert!(text.starts_with(carter::agent::AGENT_DONE_MARK), "{text}");
        assert!(text.contains("结论甲"), "{text}");
        assert!(handle.background_agents.running().is_empty());
    }
}

/// 子 agent 的进度表留在句柄上，接回时能拿到；轮末随 `live` 一起清。
#[cfg(test)]
mod agent_progress_snapshot {
    use super::*;

    #[tokio::test]
    async fn progress_is_kept_on_the_handle_until_the_turn_ends() {
        let shell = AppShell::new(Config::default());
        let (cmd_tx, _cmd_rx) = mpsc::unbounded_channel();
        let handle = SessionHandle::new(
            "ap-test".into(),
            std::env::temp_dir(),
            live_turn::model(),
            None,
            cmd_tx,
        );
        let (tx, rx) = mpsc::unbounded_channel();
        let fwd = tokio::spawn(forward_events(
            shell.clone(),
            handle.id.clone(),
            handle.clone(),
            rx,
        ));
        tx.send(carter::agent::UiEvent::AgentProgress {
            call_id: "c1".into(),
            agents: vec![carter::agent::AgentRun {
                id: "a1".into(),
                description: "查依赖".into(),
                status: "running".into(),
                steps: 1,
                tool: Some("bash".into()),
                text: String::new(),
            }],
        })
        .unwrap();
        drop(tx);
        fwd.await.unwrap();

        let snap = handle.agent_progress_snapshot();
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].call_id, "c1");
        assert_eq!(snap[0].agents[0].id, "a1");
        assert_eq!(snap[0].agents[0].tool.as_deref(), Some("bash"));

        handle.publish_history(&[]);
        assert!(handle.agent_progress_snapshot().is_empty());
    }
}
