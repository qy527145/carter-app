    use super::*;
    use crate::assistant::Rule;

    fn ticket() -> Ticket {
        let mut s = State::default();
        let id = s.open_ticket(
            &crate::assistant::tests::source(),
            "修 CI",
            "修主干 CI",
            "看日志修掉",
            vec!["CI failed on main".into()],
        );
        s.ticket(&id).unwrap().clone()
    }

    fn settings() -> Settings {
        Settings {
            rules: vec![Rule {
                id: "r1".into(),
                name: "修 CI".into(),
                instruction: "主干 CI 挂了就修".into(),
                enabled: true,
            }],
            ..Default::default()
        }
    }

    /// 结束的工单收不下自动事件：它不会再开工，塞进 `pending` 等于把事件丢掉。
    /// 用户自己写的（`Wake::Person`）仍然可以把它喊起来。
    #[test]
    fn an_ended_ticket_silently_refuses_automatic_events() {
        let dir = std::env::temp_dir().join(format!(
            "carter-deliver-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = super::super::AssistantStore::open(dir.join("assistant.json"));
        let shell = Arc::new(
            Arc::into_inner(AppShell::new(carter::config::Config::default()))
                .unwrap()
                .with_assistant(store.clone()),
        );
        let id = store
            .with(|s| s.open_ticket(&crate::assistant::tests::source(), "r", "a", "a", vec![]))
            .unwrap();

        for ended in [TicketStatus::Done, TicketStatus::Dropped] {
            store
                .with(|s| {
                    let t = s.ticket_mut(&id).unwrap();
                    t.status = ended;
                    t.pending.clear();
                })
                .unwrap();
            assert!(
                !deliver(&shell, &id, "新事件".into(), Wake::Automatic),
                "{ended:?}：自动事件不该送进去"
            );
            let t = store.read(|s| s.ticket(&id).cloned()).unwrap();
            assert!(t.pending.is_empty(), "{ended:?}：不许悄悄攒着");
            assert_eq!(t.status, ended, "{ended:?}：不许复活");

            assert!(
                deliver(&shell, &id, "用户问一句".into(), Wake::Person),
                "{ended:?}：用户自己写的还能叫醒它"
            );
            assert_eq!(
                store.read(|s| s.ticket(&id).map(|t| t.status)).unwrap(),
                TicketStatus::Queued
            );
        }
    }

    /// 叫停的工单不是终态：同一来源再来相关事件，仍然要把它唤醒接着做。
    #[test]
    fn a_stopped_ticket_wakes_on_relevant_events() {
        let dir =
            std::env::temp_dir().join(format!("carter-reopen-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = super::super::AssistantStore::open(dir.join("assistant.json"));
        let shell = Arc::new(
            Arc::into_inner(AppShell::new(carter::config::Config::default()))
                .unwrap()
                .with_assistant(store.clone()),
        );
        let id = store
            .with(|s| s.open_ticket(&crate::assistant::tests::source(), "r", "a", "a", vec![]))
            .unwrap();

        store
            .with(|s| {
                let t = s.ticket_mut(&id).unwrap();
                t.status = TicketStatus::Stopped;
                t.pending.clear();
                t.question = Some("还在问".into());
                t.options = vec!["a".into()];
            })
            .unwrap();

        assert!(deliver(
            &shell,
            &id,
            "同一来源的新事件".into(),
            Wake::Automatic
        ));
        let t = store.read(|s| s.ticket(&id).cloned()).unwrap();
        assert_eq!(t.status, TicketStatus::Queued, "叫停的应当被重新唤醒");
        assert!(
            t.pending.iter().any(|x| x.contains("之前被叫停")),
            "唤醒时要带上「先核对现状」的上下文：{:?}",
            t.pending
        );
        assert!(t.pending.iter().any(|x| x == "同一来源的新事件"));
        assert!(t.question.is_none() && t.options.is_empty(), "旧问题要清掉");
        assert!(t.resumed_at > 0, "唤醒要重置预算的分钟基准");
    }

    /// 带探测命令的工单：到点跑一次，新行直接送进工单并唤醒；连续失败三次也唤醒。
    #[cfg(unix)]
    #[tokio::test]
    async fn a_probe_wakes_the_ticket_on_new_lines_and_on_repeated_failure() {
        let dir = std::env::temp_dir().join(format!(
            "carter-runprobe-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = super::super::AssistantStore::open(dir.join("assistant.json"));
        let shell = Arc::new(
            Arc::into_inner(AppShell::new(carter::config::Config::default()))
                .unwrap()
                .with_assistant(store.clone()),
        );
        let mut source = crate::assistant::tests::source();
        source.cwd = dir.to_string_lossy().into_owned();
        let id = store
            .with(|s| {
                s.sources.push(source.clone());
                s.open_ticket(&source, "r", "a", "a", vec![])
            })
            .unwrap();
        let log = dir.join("log");
        std::fs::write(&log, "张三：老话\n").unwrap();
        let park = |probe: &str, state: Option<crate::assistant::SourceState>| {
            store
                .with(|s| {
                    let t = s.ticket_mut(&id).unwrap();
                    t.status = TicketStatus::Waiting;
                    t.pending.clear();
                    t.wait = Some(crate::assistant::Wait {
                        source_id: source.id.clone(),
                        keywords: vec![],
                        until: now_ms() + 3_600_000,
                        note: "张三的答复".into(),
                        probe: Some(probe.to_string()),
                        probe_state: state,
                    });
                })
                .unwrap();
        };

        // 没基线：第一拍只建基线，不唤醒。
        park("cat log", None);
        run_probes(&shell, now_ms()).await;
        let t = store.read(|s| s.ticket(&id).cloned()).unwrap();
        assert_eq!(t.status, TicketStatus::Waiting);
        let st = t.wait.as_ref().unwrap().probe_state.clone().unwrap();
        assert!(st.baselined);
        assert!(st.next_at > now_ms(), "下一次推到了 30 秒后");

        // 没到点：不跑。
        std::fs::write(&log, "张三：老话\n张三：回你了\n").unwrap();
        run_probes(&shell, now_ms()).await;
        assert_eq!(
            store.read(|s| s.ticket(&id).map(|t| t.status)).unwrap(),
            TicketStatus::Waiting
        );

        // 到点了：新行送进工单，唤醒。
        run_probes(
            &shell,
            now_ms() + super::super::source::URGENT_SECS * 1000 + 1,
        )
        .await;
        let t = store.read(|s| s.ticket(&id).cloned()).unwrap();
        assert_eq!(t.status, TicketStatus::Queued);
        assert!(t.wait.is_none());
        assert!(t.pending[0].contains("张三：回你了"), "{:?}", t.pending);
        assert!(t.pending[0].contains("探测命令"), "{:?}", t.pending);
        let d = store.read(|s| s.decisions[0].clone());
        assert_eq!(d.verdict, Verdict::Attach);
        assert!(d.source_name.contains("探测命令"));

        // 连续失败三次：叫醒它修命令。
        let mut broken = crate::assistant::SourceState {
            baselined: true,
            ..Default::default()
        };
        broken.failures = PROBE_FAILURES_TO_WAKE - 1;
        park("exit 7", Some(broken));
        run_probes(&shell, now_ms()).await;
        let t = store.read(|s| s.ticket(&id).cloned()).unwrap();
        assert_eq!(t.status, TicketStatus::Queued);
        assert!(t.pending[0].contains("连续失败"), "{:?}", t.pending);
        assert!(t.pending[0].contains("退出码 7"), "{:?}", t.pending);
    }

    /// 「跑完」= 这条工单对话退出、**且没有后台命令还在跑**。还有命令在跑时先不收尾：
    /// 否则会把还在干的活报成「跑完未汇报」，还会顺势关掉会话、连带杀掉那些命令。
    #[test]
    fn a_ticket_with_background_commands_is_not_finished_yet() {
        use TicketStatus::*;
        assert!(!should_settle(Working, None, 2), "还有命令在跑：不能算跑完");
        assert!(should_settle(Working, None, 0), "没有命令了才收尾");
        // 用户叫停之后要照常收掉，否则那几条命令会没人管地一直跑着。
        assert!(should_settle(Stopped, None, 3), "叫停的不等后台命令");
        assert!(should_settle(Done, None, 1));
        // 出错那一轮照旧判失败：错误这时已经被取走，拖到下一轮就丢了。
        assert!(should_settle(Working, Some("上游 500"), 2));
        // 已经汇报过的（待查看 / 等拍板 / 受阻 / 等回复）不再等命令。
        assert!(should_settle(Ready, None, 1));
        assert!(should_settle(NeedsUser, None, 1));
        assert!(should_settle(Blocked, None, 2));
        assert!(
            should_settle(Waiting, None, 1),
            "等回复的会话要关掉，不能靠后台命令撑着"
        );
    }

    /// 等回复的工单：自动事件能叫醒它（它就是在等这个），醒了 `wait` 清掉；
    /// 到期了也叫醒一次，带上等了多久。
    #[test]
    fn a_waiting_ticket_wakes_on_automatic_events_and_on_expiry() {
        let dir =
            std::env::temp_dir().join(format!("carter-wait-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = super::super::AssistantStore::open(dir.join("assistant.json"));
        let shell = Arc::new(
            Arc::into_inner(AppShell::new(carter::config::Config::default()))
                .unwrap()
                .with_assistant(store.clone()),
        );
        let source = crate::assistant::tests::source();
        let id = store
            .with(|s| {
                s.sources.push(source.clone());
                s.open_ticket(&source, "r", "a", "a", vec![])
            })
            .unwrap();
        let park = |until: u64| {
            store
                .with(|s| {
                    let t = s.ticket_mut(&id).unwrap();
                    t.status = TicketStatus::Waiting;
                    t.pending.clear();
                    t.updated_at = now_ms() - 5 * 60_000;
                    t.wait = Some(crate::assistant::Wait {
                        source_id: source.id.clone(),
                        keywords: vec!["张三".into()],
                        until,
                        note: "张三的答复".into(),
                        probe: None,
                        probe_state: None,
                    });
                })
                .unwrap();
        };

        // 没命中的行留给评估，工单不动。
        park(now_ms() + 60_000);
        let rest = wake_waiters(
            &shell,
            &source,
            vec!["李四：无关".into(), "张三：可以".into()],
        );
        assert_eq!(rest, vec!["李四：无关"]);
        let t = store.read(|s| s.ticket(&id).cloned()).unwrap();
        assert_eq!(t.status, TicketStatus::Queued, "命中就唤醒");
        assert!(t.wait.is_none(), "醒了就不再等");
        assert!(t.pending[0].contains("张三：可以"), "{:?}", t.pending);
        let d = store.read(|s| s.decisions[0].clone());
        assert_eq!(d.verdict, Verdict::Attach);
        assert_eq!(d.ticket_id.as_deref(), Some(id.as_str()));
        assert!(d.reason.contains("没有经过评估"), "{}", d.reason);

        // 到期：唤醒一次，说明等了多久。
        park(now_ms() - 1);
        expire_waiters(&shell, now_ms());
        let t = store.read(|s| s.ticket(&id).cloned()).unwrap();
        assert_eq!(t.status, TicketStatus::Queued);
        assert!(t.pending[0].contains("等了 5 分钟"), "{:?}", t.pending);
        assert!(t.pending[0].contains("张三的答复"), "{:?}", t.pending);

        // 没到期就不动。
        park(now_ms() + 60_000);
        expire_waiters(&shell, now_ms());
        assert_eq!(
            store.read(|s| s.ticket(&id).map(|t| t.status)).unwrap(),
            TicketStatus::Waiting
        );
    }

    /// 第一次开工发的是完整任务书：任务、依据、事件、约定、汇报要求一样不少。
    #[test]
    fn the_first_message_is_the_whole_brief() {
        let mut t = ticket();
        t.pending.push(RECOVERY.into());
        let m = compose(&settings(), &t, None);
        assert!(m.contains("#1 修主干 CI"));
        assert!(m.contains("看日志修掉"));
        assert!(m.contains("主干 CI 挂了就修"));
        assert!(m.contains("- CI failed on main"));
        assert!(m.contains("assistant_report"));
        assert!(m.contains("ask_user_question"));
        assert!(m.ends_with(RECOVERY), "攒下的消息接在任务书后面");
    }

    /// 助理指派的工单没有规则与事件：任务书不写空的「依据」，规矩照样带上。
    #[test]
    fn an_assigned_ticket_has_no_rule_section() {
        let mut s = State::default();
        let id = s.assign_ticket("/tmp", "修登录", "登录页 500，修掉并补测试");
        let m = compose(&settings(), s.ticket(&id).unwrap(), None);
        assert!(m.contains("#1 修登录") && m.contains("登录页 500"));
        assert!(m.contains("按用户的指派"));
        assert!(!m.contains("## 依据"), "{m}");
        assert!(m.contains("assistant_report") && m.contains("send_message(to=\"assistant\")"));
    }

    /// 派单时授予了 `config` 的工单，任务书里要写清它现在配得了；
    /// 没授予的一个字都不提 —— 写一条做不到的授权只会让它瞎试。
    #[test]
    fn a_config_grant_shows_up_in_the_task_book() {
        let mut s = State::default();
        let id = s.assign_ticket_with(
            "/tmp",
            "配钉钉观察源",
            "探明 dws 的输出形状并把源建好",
            vec!["源能跑出事件".into()],
            None,
            vec![TicketGrant::Config],
        );
        let m = compose(&settings(), s.ticket(&id).unwrap(), None);
        assert!(m.contains("## 你能直接配置"), "{m}");
        assert!(m.contains("assistant_source_save"), "{m}");
        assert!(m.contains("assistant_rule_save"), "{m}");

        let mut plain = ticket();
        plain.grants.clear();
        assert!(!compose(&settings(), &plain, None).contains("你能直接配置"));
    }

    const RECOVERY: &str = "恢复说明";

    #[test]
    fn a_playbook_is_offered_as_reference_not_as_the_task() {
        let mut t = ticket();
        t.rule = "修 CI".into();
        let pb = super::super::Playbook {
            rule: t.rule.clone(),
            title: "上次修主干 CI".into(),
            task: "先看日志，定位到具体用例，再改".into(),
            saved_at: 0,
        };
        let m = compose(&settings(), &t, Some(&pb));
        assert!(m.contains("上次同类工单的做法"), "{m}");
        assert!(m.contains("先看日志"), "{m}");
        assert!(m.contains("以这次的事件为准"), "{m}");
        // 没有 playbook 时不该凭空出现这一段。
        assert!(!compose(&settings(), &t, None).contains("上次同类工单的做法"));
    }

    #[test]
    fn only_a_ticket_the_user_finished_leaves_a_playbook() {
        let mut s = State::default();
        let mut t = ticket();
        t.rule = "修 CI".into();
        t.task = "定位并修好".into();
        s.remember_playbook(&t);
        assert_eq!(s.playbook_for("修 CI").map(|p| p.task.as_str()), Some("定位并修好"));
        // 同名规则覆盖，不追加第二份。
        t.task = "换了个做法".into();
        s.remember_playbook(&t);
        assert_eq!(s.playbooks.len(), 1);
        assert_eq!(s.playbook_for("修 CI").map(|p| p.task.as_str()), Some("换了个做法"));
        // 没有规则的工单不记 —— 用户直接指派的那句话不是可复用的做法。
        let mut loose = ticket();
        loose.rule.clear();
        s.remember_playbook(&loose);
        assert!(s.playbook_for("").is_none());
    }

    #[test]
    fn later_messages_are_only_what_was_waiting() {
        let mut t = ticket();
        t.runs = 1;
        t.pending = vec!["用户回复：好".into(), "新事件".into()];
        assert_eq!(compose(&settings(), &t, None), "用户回复：好\n\n新事件");
    }

    #[test]
    fn the_daily_cost_window_starts_at_local_midnight() {
        let now = 1_800_000_000_000u64;
        let start = local_midnight(now).expect("时区算得出来");
        assert!(start <= now);
        assert!(now - start < 24 * 60 * 60 * 1000);
        // 幂等：从 0 点再算一次还是它自己。
        assert_eq!(local_midnight(start), Some(start));
    }

    #[test]
    fn events_seen_recently_are_not_assessed_twice() {        let now = 1_000_000;
        let mut s = State::default();
        s.push_decision(Decision {
            id: "d".into(),
            at: now - 60_000,
            source_id: "ci".into(),
            source_name: "CI".into(),
            events: vec!["build failed on main".into(), "pr #7 needs review".into()],
            verdict: Verdict::WouldAccept,
            rule: None,
            reason: String::new(),
            title: None,
            task: None,
            ticket_id: None,
            dismissed: false,
        });
        // 两个来源盯同一件事：都看到同一行，只该有一份进入评估。
        let got = dedupe_recent(
            &s,
            vec![
                "build failed on main".into(),
                "  pr #7 needs review  ".into(),
                "new issue #9".into(),
            ],
            now,
        );
        assert_eq!(got, vec!["new issue #9".to_string()]);

        // 超出窗口的旧事件不再挡路。
        let later = now + DEDUPE_WINDOW_MS + 1;
        assert_eq!(
            dedupe_recent(&s, vec!["build failed on main".into()], later).len(),
            1
        );
    }

    #[test]
    fn attention_counts_what_waits_for_a_person() {
        let mut s = State::default();
        let a = s.open_ticket(&crate::assistant::tests::source(), "r", "a", "a", vec![]);
        s.ticket_mut(&a).unwrap().status = TicketStatus::NeedsUser;
        s.open_ticket(&crate::assistant::tests::source(), "r", "b", "b", vec![]);
        s.push_decision(Decision {
            id: "d".into(),
            at: 0,
            source_id: "x".into(),
            source_name: "x".into(),
            events: vec![],
            verdict: Verdict::WouldAccept,
            rule: None,
            reason: String::new(),
            title: None,
            task: None,
            ticket_id: None,
            dismissed: false,
        });
        let mut src = crate::assistant::tests::source();
        src.state.failures = 3;
        s.sources.push(src);
        assert_eq!(attention(&s), 3);
        s.decisions[0].dismissed = true;
        assert_eq!(attention(&s), 2);
        // 用户在助理对话里划掉那条汇报：看过了，但没回答也没结束 —— 不再算「等着我」。
        // 面板上那张卡片还在，只是角标少一个。
        s.ticket_mut(&a).unwrap().ignored = true;
        assert_eq!(attention(&s), 1);
        // 等回复的不算：它停着是在等对方，不是在等用户。
        let c = s.open_ticket(&crate::assistant::tests::source(), "r", "c", "c", vec![]);
        s.ticket_mut(&c).unwrap().status = TicketStatus::Waiting;
        assert_eq!(attention(&s), 1);
    }
