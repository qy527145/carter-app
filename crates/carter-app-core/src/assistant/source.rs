//! 观察源：定时跑一条命令，输出里**新出现的行**就是事件。
//!
//! ## 为什么是「命令 + 按行比对」
//!
//! 原型里每种来源（GitHub、飞书）各是一个插件，各写一套读接口、游标与去重。桌面上
//! 用户已经有现成的 CLI：`gh` 能列通知与 PR，`git` 能看提交，钉钉连接器装好了 `dws`。
//! 一条命令 + 一份「见过哪些行」就能覆盖它们，用户也看得懂自己配的是什么 ——
//! 想换个过滤条件，改的是一条自己会在终端里试的命令，不是一份插件配置。
//!
//! 命令的输出该是**一行一件事**（`gh ... --jq '.[] | "..."'` 这种）。一整段 JSON 的话
//! 每一行都是半个对象，模型照样读得懂，只是噪音大 —— 设置页的示例给的都是逐行的写法。
//!
//! ## 基线
//!
//! 第一次成功轮询只记下现有的行，不产生事件：原型的「重启不能重放事件」。不然
//! 新建一个「看 GitHub 通知」的来源，就会把积压的几十条通知一次性当成新事件。
//!
//! ## 指纹
//!
//! 存的是每行（去掉首尾空白之后）的 64 位哈希，不存原文 —— 原文可能很长，还可能带
//! 私人内容，没必要落盘第二份。最多留 [`MAX_SEEN`] 条，按最近出现的顺序淘汰。
//!
//! 八段格式的行（`来源|时间|会话|发送者|摘要|消息 id|发送者 id|会话 id`）**额外按消息 id
//! 记一份指纹**：同一个消息 id 在两次轮询里可能带着不同的字段回来（会话名掉了、正文空
//! 了），只按原文比会把它当成两件事。见 [`identity`]。

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use super::{Source, SourceState};
use crate::platform;
use crate::protocol::now_ms;

/// 指纹最多留多少条。
pub const MAX_SEEN: usize = 2000;
/// 一次轮询最多交给评估的新行。再多就是命令写得太宽了（或者第一次跑命令改了没重建
/// 基线），截断并在事件末尾说明，免得一次把几百行塞进评估请求。
pub const MAX_NEW_PER_POLL: usize = 20;
/// 单行最长保留多少字符。
const MAX_LINE_CHARS: usize = 500;
/// 命令最多跑多久。
const TIMEOUT: Duration = Duration::from_secs(60);
/// 连续失败几次才算「来源出问题」。
pub const FAILURES_TO_SHOW: u32 = 3;

pub fn fingerprint(line: &str) -> u64 {
    let mut h = DefaultHasher::new();
    line.trim().hash(&mut h);
    h.finish()
}

/// 一行的**消息身份**：八段格式里第六段那个消息 id。
///
/// 观察源的命令约定是「一行一件事」，盯消息的来源还会写成
/// `来源|时间|会话|发送者|摘要|消息 id|发送者 id|会话 id`（见用户脚本的注释）。同一个
/// 消息 id 在两次轮询里可能带着不同的字段回来 —— 会话名掉了、正文空了 —— 只按原文比
/// 就会把它当成两件新事，各评估一次、各开一张工单。取第六段当身份就是为了挡住这种。
///
/// 只认「像 id」的第六段：不含空白、至少 8 个字符、同时有字母和数字。纯日期、纯数字、
/// 中文名字、`main` 这类都落不进来；不足八段的行（普通命令输出）没有身份，退回按原文比。
pub fn identity(line: &str) -> Option<&str> {
    let mut parts = line.split('|');
    let id = parts.nth(5)?.trim();
    // 第六段后面还得有发送者 id 与会话 id 两段：不足八段的不是这种格式。
    if parts.count() < 2 {
        return None;
    }
    let alnum = id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"+/=_-".contains(&b));
    if id.len() < 8
        || !alnum
        || !id.bytes().any(|b| b.is_ascii_digit())
        || !id.bytes().any(|b| b.is_ascii_alphabetic())
    {
        return None;
    }
    Some(id)
}

/// 消息身份在 `seen` 里的指纹。加前缀是为了不与「某一行原文恰好等于这个 id」撞上。
fn identity_fingerprint(id: &str) -> u64 {
    fingerprint(&format!("\u{0}id:{id}"))
}

/// 拿这一次的输出和见过的比，返回新行，并更新 `state.seen` / `baselined`。
///
/// 纯函数（除了改 `state`），轮询与测试共用。
pub fn diff(state: &mut SourceState, output: &str) -> Vec<String> {
    let mut fresh = Vec::new();
    let mut current: Vec<u64> = Vec::new();
    for line in output.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let fp = fingerprint(line);
        // 有消息 id 的再按 id 记一份：同一个 id 换了一种文本回来也算见过。
        // 原文指纹照样记 —— 老版本盘上只有原文指纹，一升级就全变「新行」是不行的。
        let id_fp = identity(line).map(identity_fingerprint);
        if current.contains(&fp) || id_fp.is_some_and(|k| current.contains(&k)) {
            continue; // 同一次输出里重复的行（或同一个消息 id）只算一次
        }
        let known = state.seen.contains(&fp) || id_fp.is_some_and(|k| state.seen.contains(&k));
        current.push(fp);
        if let Some(k) = id_fp {
            current.push(k);
        }
        if state.baselined && !known {
            fresh.push(clip(line));
        }
    }

    // 这一次见到的排到最后（最「新」），淘汰从最前面开始。
    state.seen.retain(|fp| !current.contains(fp));
    state.seen.extend(current);
    if state.seen.len() > MAX_SEEN {
        let extra = state.seen.len() - MAX_SEEN;
        state.seen.drain(..extra);
    }
    state.baselined = true;

    if fresh.len() > MAX_NEW_PER_POLL {
        let more = fresh.len() - MAX_NEW_PER_POLL;
        fresh.truncate(MAX_NEW_PER_POLL);
        fresh.push(format!(
            "（还有 {more} 条新行没有列出 —— 命令的范围可能太宽了）"
        ));
    }
    fresh
}

pub(super) fn clip(line: &str) -> String {
    if line.chars().count() <= MAX_LINE_CHARS {
        return line.to_string();
    }
    let mut s: String = line.chars().take(MAX_LINE_CHARS).collect();
    s.push('…');
    s
}

/// 内置命令的前缀。以它开头的「命令」不交给 shell，由应用自己执行。
///
/// 团队消息的送达（`carter:team-inbox`）就是这样一条：它要读 git 的事件链、对照成员
/// 名单，用 shell 拼的话得依赖 `jq`，而 Windows 上通常没有 —— 那正是上一版
/// `carter-team` 脚本在 Windows 上起不来的原因。做成内置命令，三平台行为一致，
/// 输出照样是「一行一件事」，观察源其余的机制（基线、去重、评估）一点不用改。
pub const BUILTIN_PREFIX: &str = "carter:";

/// 团队收件箱：拉取事件、筛出跟本机有关的，每条一行。
pub const TEAM_INBOX: &str = "carter:team-inbox";

/// 团队同步：拉消息、推消息、推分支、能快进就快进。后台静默跑的。
pub const TEAM_SYNC: &str = "carter:team-sync";

/// 跑一次来源的命令，返回标准输出。非零退出码算失败，错误里带上 stderr 的末尾。
pub async fn run_command(command: &str, cwd: &Path) -> Result<String, String> {
    if !cwd.is_dir() {
        return Err(format!("工作目录 {} 不存在", cwd.display()));
    }
    if let Some(rest) = command.trim().strip_prefix(BUILTIN_PREFIX) {
        return run_builtin(rest.trim(), cwd).await;
    }
    let shell = platform::detect_shell();
    let mut cmd = tokio::process::Command::new(&shell.program);
    cmd.arg(shell.flag)
        .arg(command)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    platform::hide_console_async(&mut cmd);

    let out = match tokio::time::timeout(TIMEOUT, cmd.output()).await {
        Err(_) => return Err(format!("命令超过 {} 秒没跑完", TIMEOUT.as_secs())),
        Ok(Err(e)) => return Err(format!("命令启动失败：{e}")),
        Ok(Ok(o)) => o,
    };
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let tail: String = err
            .trim()
            .lines()
            .rev()
            .take(3)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" / ");
        return Err(match out.status.code() {
            Some(c) if tail.is_empty() => format!("命令退出码 {c}"),
            Some(c) => format!("命令退出码 {c}：{tail}"),
            None => format!("命令被信号终止：{tail}"),
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// 下一次该什么时候跑。`urgent` 时取 [`URGENT_SECS`] 与用户配置里更短的那个：有人
/// 在等就别按十分钟一次的节奏耗着，但用户自己配得比 30 秒更密时尊重用户的。
pub fn interval_ms(source: &Source, urgent: bool) -> u64 {
    let configured = source.every_minutes.max(super::MIN_POLL_MINUTES) * 60_000;
    if urgent {
        configured.min(URGENT_SECS * 1000)
    } else {
        configured
    }
}

/// 连续失败后的退避上限。一个挂掉的 `gh` 不该按原节奏一直烧 —— 但也不能退到
/// 「半天才试一次」，用户修好命令之后要能较快恢复。
const MAX_BACKOFF_MS: u64 = 2 * 60 * 60 * 1000;
/// 有人在等这条来源时，退避得短一些：对方可能已经回了，只是命令坏了。
const MAX_URGENT_BACKOFF_MS: u64 = 5 * 60 * 1000;

/// 失败后的下一次间隔：按 2 的失败次数次方退避，封顶见上。
///
/// `failures = 0` 时就是正常间隔 —— 成功一次就把节奏还回去。
pub fn backoff_ms(source: &Source, failures: u32, urgent: bool) -> u64 {
    let base = interval_ms(source, urgent);
    if failures == 0 {
        return base;
    }
    let cap = if urgent {
        MAX_URGENT_BACKOFF_MS
    } else {
        MAX_BACKOFF_MS
    };
    let shift = failures.min(8);
    base.saturating_mul(1u64 << shift).min(cap)
}

async fn run_builtin(name: &str, cwd: &Path) -> Result<String, String> {
    match name {
        "team-inbox" => {
            let cwd = cwd.to_path_buf();
            // git 是阻塞调用；放进阻塞线程池，别卡住轮询它的那个运行时。
            tokio::task::spawn_blocking(move || crate::team::inbox::observe(&cwd, 50))
                .await
                .map_err(|e| format!("团队收件箱没跑完：{e}"))?
        }
        // 同步失败（离线、分叉）不是「来源坏了」，所以这里永不返回 Err：那会让界面
        // 给这条源标红。原因作为一行输出说出去，用户需要时看得见。
        "team-sync" => {
            let cwd = cwd.to_path_buf();
            tokio::task::spawn_blocking(move || Ok(crate::team::git::background_sync(&cwd)))
                .await
                .map_err(|e| format!("团队同步没跑完：{e}"))?
        }
        other => Err(format!("不认识的内置命令 `{BUILTIN_PREFIX}{other}`")),
    }
}

/// 有人在等回复时，这个来源的轮询间隔（秒）。见 `runtime::tick`。
///
/// 取 30 秒而不是更短：调度本身 10 秒一拍，再密下去只是让命令反复跑；要真做到「推」
/// 就配触发命令（`trigger`），那里不靠轮询。
pub const URGENT_SECS: u64 = 30;

/// 轮询一次：跑命令、比对、把结果记进 `state`。返回新事件。
///
/// 下一次的时间在这里推：失败也推，否则一个坏掉的命令每 10 秒跑一次。`urgent` 为真时
/// 按 [`URGENT_SECS`] 推 —— 有工单在等这个来源的回复。
pub async fn poll(source: &Source, urgent: bool) -> (SourceState, Result<Vec<String>, String>) {
    let mut state = source.state.clone();
    let now = now_ms();
    state.last_polled_at = Some(now);
    match run_command(&source.command, Path::new(&source.cwd)).await {
        Ok(out) => {
            let fresh = diff(&mut state, &out);
            state.last_new = fresh.len() as u32;
            state.last_error = None;
            state.failures = 0;
            state.next_at = now + interval_ms(source, urgent);
            (state, Ok(fresh))
        }
        Err(e) => {
            state.last_new = 0;
            state.failures += 1;
            state.last_error = Some(e.clone());
            state.next_at = now + backoff_ms(source, state.failures, urgent);
            (state, Err(e))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 有人在等时压到 30 秒；用户本来就配得比这更密时按用户的。
    #[test]
    fn urgent_polling_is_30_seconds_but_never_slower_than_config() {
        let mut src = super::super::tests::source();
        src.every_minutes = 10;
        assert_eq!(interval_ms(&src, false), 600_000);
        assert_eq!(interval_ms(&src, true), URGENT_SECS * 1000);
        src.every_minutes = super::super::MIN_POLL_MINUTES;
        assert_eq!(
            interval_ms(&src, true),
            URGENT_SECS * 1000,
            "1 分钟也压到 30 秒 —— 加密就是加密"
        );
    }

    /// 失败一次就退，成功一次就回到原节奏；有人等的时候退得短一些。
    #[test]
    fn a_broken_source_backs_off_but_recovers_immediately() {
        let mut src = super::super::tests::source();
        src.every_minutes = 10;
        let base = interval_ms(&src, false);
        assert_eq!(backoff_ms(&src, 0, false), base, "没失败时不该退");
        assert_eq!(backoff_ms(&src, 1, false), base * 2);
        assert_eq!(backoff_ms(&src, 2, false), base * 4);
        // 一直失败也不会超过上限。
        assert_eq!(backoff_ms(&src, 99, false), MAX_BACKOFF_MS);
        // 有人在等：退避上限压到 5 分钟，但不会比正常间隔更快。
        assert!(backoff_ms(&src, 99, true) <= MAX_URGENT_BACKOFF_MS);
        assert!(backoff_ms(&src, 99, true) >= interval_ms(&src, true));
    }

    /// 第一次只建基线：已有的东西不算新事件。
    #[test]
    fn the_first_poll_only_records_a_baseline() {
        let mut st = SourceState::default();
        assert!(diff(&mut st, "a\nb\nc\n").is_empty());
        assert!(st.baselined);
        assert_eq!(st.seen.len(), 3);
    }

    #[test]
    fn only_new_lines_come_out_afterwards() {
        let mut st = SourceState::default();
        diff(&mut st, "a\nb\n");
        assert_eq!(diff(&mut st, "a\nb\nc\n"), vec!["c".to_string()]);
        // 已经见过的再出现不算新的；消失再回来也不算（还在指纹里）。
        assert!(diff(&mut st, "c\n").is_empty());
        assert!(diff(&mut st, "a\n").is_empty());
    }

    /// 同一个消息 id 换了文本回来（接口字段抖动），不能当成两件事。
    #[test]
    fn the_same_message_id_in_two_shapes_is_one_event() {
        let mut st = SourceState::default();
        diff(&mut st, "");
        let first = "钉钉特别关注|2026-12-08 20:40|胡剑|胡剑|怎么还不下班|msg1CBZI687dz43SfXvZjhBSw==|DiSx||cid";
        assert_eq!(diff(&mut st, first).len(), 1, "第一次见到算新行");
        let degraded =
            "钉钉特别关注|2026-12-08 20:40|单聊|胡剑||msg1CBZI687dz43SfXvZjhBSw==|DiSx||";
        assert!(
            diff(&mut st, degraded).is_empty(),
            "同一个消息 id 换了文本回来不算新事件"
        );
        // 别的消息照常算新行。
        let other =
            "钉钉特别关注|2026-12-08 20:41|胡剑|胡剑|下班没|msgOTHER4343SfXvZjhBSw==|DiSx||";
        assert_eq!(diff(&mut st, other).len(), 1);
    }

    /// 只有「像 id」的第六段才算身份：日期、纯数字、名字、少一段的行都退回按原文比。
    #[test]
    fn only_id_like_sixth_fields_count_as_identity() {
        assert_eq!(
            identity("钉钉|2026-12-08 20:40|胡剑|胡剑|在吗|msg1CBZI687dz43SfXvZjhBSw==|u|c"),
            Some("msg1CBZI687dz43SfXvZjhBSw==")
        );
        assert_eq!(identity("a|b|c|d|e|2026-12-08|f|g"), None, "纯日期不是 id");
        assert_eq!(identity("a|b|c|d|e|12345678|f|g"), None, "纯数字不是 id");
        assert_eq!(identity("a|b|c|d|e|main|f|g"), None, "单词不是 id");
        assert_eq!(identity("a|b|c|d|e||f|g"), None);
        assert_eq!(
            identity("a|b|c|d|e|msg1CBZI687dz43SfXvZjhBSw=="),
            None,
            "不足八段不是这种格式"
        );
        assert_eq!(identity("build failed on main"), None);
    }

    /// 老盘上只有原文指纹：升级后的第一轮不能把已经在看的行全当成新事件。
    #[test]
    fn an_old_baseline_still_matches_the_original_text() {
        let line = "钉钉|2026-12-08 20:40|胡剑|胡剑|在吗|msg1CBZI687dz43SfXvZjhBSw==|u|c";
        let mut st = SourceState {
            seen: vec![fingerprint(line)],
            baselined: true,
            ..SourceState::default()
        };
        assert!(diff(&mut st, line).is_empty());
        // 之后同一个 id 换了文本，也认得出是见过的。
        st.seen = vec![
            fingerprint(line),
            identity_fingerprint(identity(line).unwrap()),
        ];
        assert!(
            diff(
                &mut st,
                "钉钉|2026-12-08 20:40|单聊|胡剑||msg1CBZI687dz43SfXvZjhBSw==|u|"
            )
            .is_empty()
        );
    }

    #[test]
    fn blank_lines_and_surrounding_spaces_are_ignored() {
        let mut st = SourceState::default();
        diff(&mut st, "  a  \n\n");
        assert!(diff(&mut st, "a\n   \n").is_empty());
        assert_eq!(
            diff(&mut st, "a\n x \n x\n"),
            vec!["x".to_string()],
            "同一次里重复的只算一次"
        );
    }

    #[test]
    fn a_flood_is_truncated_with_an_explanation() {
        let mut st = SourceState::default();
        diff(&mut st, "");
        let many: String = (0..50).map(|i| format!("line {i}\n")).collect();
        let fresh = diff(&mut st, &many);
        assert_eq!(fresh.len(), MAX_NEW_PER_POLL + 1);
        assert!(fresh.last().unwrap().contains("30"));
    }

    #[test]
    fn the_fingerprint_list_is_bounded() {
        let mut st = SourceState::default();
        let many: String = (0..(MAX_SEEN + 100)).map(|i| format!("{i}\n")).collect();
        diff(&mut st, &many);
        assert_eq!(st.seen.len(), MAX_SEEN);
        // 留下的是最近的：最后一行还在。
        assert!(
            st.seen
                .contains(&fingerprint(&format!("{}", MAX_SEEN + 99)))
        );
    }

    #[test]
    fn long_lines_are_clipped() {
        let mut st = SourceState::default();
        diff(&mut st, "");
        let long = "字".repeat(MAX_LINE_CHARS + 10);
        let out = diff(&mut st, &long);
        assert_eq!(out[0].chars().count(), MAX_LINE_CHARS + 1);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_command_runs_in_its_directory() {
        let dir = std::env::temp_dir();
        let out = run_command("pwd", &dir).await.unwrap();
        let got = std::fs::canonicalize(out.trim()).unwrap();
        assert_eq!(got, std::fs::canonicalize(&dir).unwrap());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_failing_command_reports_its_stderr() {
        let err = run_command("echo boom >&2; exit 3", &std::env::temp_dir())
            .await
            .unwrap_err();
        assert!(err.contains("3") && err.contains("boom"), "{err}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn polling_advances_the_clock_even_on_failure() {
        let mut s = super::super::tests::source();
        s.command = "exit 1".into();
        s.cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let (st, res) = poll(&s, false).await;
        assert_eq!(
            st.next_at - st.last_polled_at.unwrap(),
            600_000,
            "失败一次，下一次按两倍间隔退避"
        );
        let (st, _) = poll(&s, true).await;
        assert_eq!(
            st.next_at - st.last_polled_at.unwrap(),
            URGENT_SECS * 1000 * 2,
            "有人在等时本来就会加密，失败也按两倍退"
        );
        assert!(res.is_err());
        assert_eq!(st.failures, 1);
        assert!(st.next_at > now_ms());
    }
}
