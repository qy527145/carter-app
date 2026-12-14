//! 整理器：读日记，改写档案目录里的 Markdown。
//!
//! 一次只处理「上次整理之后」的几天日记。整理本身是一条普通会话来做的 —— 它有
//! 通用的 `read_file` / `write_file` / `bash`，按 [`crate::memory::QUALITY`] 与
//! [`crate::memory::SHAPE`] 把几天的流水写成按领域成篇的自然语言。这里不解析模型
//! 输出、不校验每一行：格式由提示词和文件本身约束，效果由用户看得见（会话在侧栏）。
//!
//! 进度由会话在收尾时用 bash 写进 `memory/state.json`。写不进去（会话中断）就下次
//! 重来；重来是幂等的 —— 读一遍现有档案，没有新东西就不改。

use std::sync::Arc;

use crate::shell::AppShell;

/// 一次最多读几天的日记。积压太多时分几轮，别把一整年的原话塞进一次请求。
const MAX_DAYS: usize = 14;

/// 上次整理之后还没读过、且有日记的日子，旧的在前。
pub fn days_since(last_day: &str) -> Vec<String> {
    days_since_in(crate::diary::days(), last_day)
}

/// 纯函数版本：测试不碰真实目录。
pub(super) fn days_since_in(days: Vec<String>, last_day: &str) -> Vec<String> {
    // `crate::diary::days()` 新的在前；整理要按时间顺序读。
    let mut days: Vec<String> = days.into_iter().filter(|d| d.as_str() > last_day).collect();
    days.reverse();
    days.truncate(MAX_DAYS);
    days
}

/// 整理会话的固定 id：自动与手动都发到这一条里。
///
/// 用固定 id 而不是每次新开：整理是连续的事，模型看得到上一轮做了什么（尤其是
/// 「上一轮没整理完」）。会话本身是普通的对话，可以在侧栏里打开、追问、纠正。
pub const SESSION_ID: &str = "memory-curator";
pub const SESSION_TITLE: &str = "记忆整理";

/// 手动整理：把还没读过的日记交给整理会话。返回会话 id；没有新日记返回 `None`。
pub fn open(shell: &Arc<AppShell>) -> Result<Option<String>, String> {
    crate::memory::migrate_layout();
    let state = crate::memory::load_state();
    let days = days_since(&state.last_day);
    if days.is_empty() {
        return Ok(None);
    }
    send(shell, &days)?;
    Ok(Some(SESSION_ID.to_string()))
}

/// 自动触发：有新日记就把任务书投进整理会话。
pub async fn run_due(shell: &Arc<AppShell>) {
    crate::memory::migrate_layout();
    let state = crate::memory::load_state();
    let days = days_since(&state.last_day);
    if days.is_empty() {
        return;
    }
    if let Err(e) = send(shell, &days) {
        tracing::warn!(error = %e, "档案：整理会话没起来，下次再试");
    }
}

fn send(shell: &Arc<AppShell>, days: &[String]) -> Result<(), String> {
    // 上一轮还在整理：别把同一批日记再塞一遍。等它跑完，下一次启动 / 跨天再补。
    if shell.busy_sessions().iter().any(|id| id == SESSION_ID) {
        return Ok(());
    }
    let prompt = task_text(days);
    crate::session::start_task(
        shell.clone(),
        SESSION_ID,
        SESSION_TITLE,
        crate::paths::app_home(),
        prompt,
    )?;
    Ok(())
}

/// 整理任务书：读哪几天的日记、写哪些目录、最后怎么记进度。
///
/// 任务书把「怎么写」讲透：上一版只说了「一条一行、80 字、带锚点」，模型能做的
/// 只是把日记原句搬进档案 —— 结构上就注定了流水账。现在改用普通文件工具直接写成篇
/// 的文章，提示词里就得把准入标准、成篇方式、合并方式一次讲清。
pub fn task_text(days: &[String]) -> String {
    let last = days.last().cloned().unwrap_or_default();
    let root = crate::memory::dir();
    let mut s = String::new();
    s.push_str("【整理记忆】把下面这几天的新日记并进个人档案。\n\n");
    s.push_str(&format!("档案目录：{}\n\n", root.display()));
    s.push_str(
        "这次要做的是把几天的流水压成结论，不是把日记搬进档案。读完先在心里回答：\
         这几天真正定下来的东西是什么？哪些只是一次性的事？只留前者。\n\n\
         ## 目录\n",
    );
    for d in crate::memory::DOMAINS {
        s.push_str(&format!("- `{}/{}`：{}\n", root.display(), d.dir, d.hint));
    }
    s.push_str(&format!(
        "- `{}/state.json`：整理进度（最后一步写）\n\n",
        root.display()
    ));

    s.push_str("## 步骤\n");
    s.push_str(&format!(
        "1. 看现状：`bash` 里 `find \"{}\" -name '*.md'`（或 `ls -R`），然后把已有的\
         文件逐个读完。每个领域可能有 `旧记忆.md` —— 那是上一版一条一行的旧记录，能并进\
         文章的并进去，并完把该文件删掉。\n",
        root.display()
    ));
    s.push_str("2. 读下面这几天的日记原文，每行末尾的 `^s:` 是它来自哪句话。\n");
    s.push_str(
        "3. 先提炼、再动笔：列出「这几天改变了什么」—— 新出现的偏好与边界、新的纠正、\
         定下来的决定、放弃的方案。与已有档案重复的、只在这一天成立的，全部划掉。\n",
    );
    s.push_str(
        "4. 合并：新东西能并进已有文章的就改写那一段；只有确实是新主题才新建文件。同一主题\
         的几条要压成一段结论，不要并排堆着。被推翻、过时的段落删掉。\n",
    );
    s.push_str(
        "5. 写：用 `write_file` 覆盖整篇（新目录先 `mkdir -p`）。一篇一个主题，第一行\
         `# 标题`，正文用 `##` 分小节。\n",
    );
    s.push_str(
        "6. 自查：随机挑三段问「下一次对话会用上吗」，答不上来就删；有没有一段在叙述某天\
         发生了什么，有就删；有没有两段说同一件事，有就合并。\n",
    );
    s.push_str(&format!(
        "7. 四个目录都改完后，用 bash 记进度：\n   `printf '%s' '{{\"last_day\":\"{last}\"}}' > \"{}/state.json\"`\n\n",
        root.display()
    ));

    s.push_str(crate::memory::QUALITY);
    s.push('\n');
    s.push_str(crate::memory::SHAPE);
    s.push('\n');

    s.push_str("## 这几天没有值得记的东西？\n");
    s.push_str(
        "那就不要写文件，只在最后执行第 7 步的进度命令，然后回一句「这几天没有值得进档案的\
         内容」。不要为了显得有产出而硬凑。\n\n\
         ## 收尾\n\
         用一段话汇报：读了哪几天、每个领域改了/新建了哪些文件、合并或删掉了什么。\n\n\
         ## 要整理的日记\n\n",
    );
    for d in days {
        s.push_str(&format!("- {d}：{}\n", crate::diary::day_path(d).display()));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_days_after_the_last_run_are_read_in_order() {
        let days = vec![
            "2026-12-15".to_string(),
            "2026-12-14".to_string(),
            "2026-12-10".to_string(),
            "2026-12-09".to_string(),
        ];
        assert_eq!(
            days_since_in(days.clone(), "2026-12-10"),
            vec!["2026-12-14".to_string(), "2026-12-15".to_string()]
        );
        assert!(days_since_in(days, "2026-12-15").is_empty());
    }

    /// 任务书要把三件事说清楚：写到哪个目录、几天日记在哪、最后怎么记进度。
    /// 换了写法之后，这些是模型唯一能看到的「口径」。
    #[test]
    fn the_task_text_names_the_dirs_the_days_and_the_progress_command() {
        let days = vec!["2026-12-13".to_string(), "2026-12-14".to_string()];
        let t = task_text(&days);
        assert!(t.contains("档案目录："));
        for d in crate::memory::DOMAINS {
            assert!(t.contains(d.dir), "缺少领域目录 {}", d.dir);
        }
        assert!(t.contains("2026-12-13"));
        assert!(t.contains("2026-12-14"));
        assert!(t.contains("\"last_day\":\"2026-12-14\""), "进度命令没写对");
        assert!(t.contains("什么值得写"), "没有带上准入标准");
        assert!(t.contains("一篇一个主题"), "没有带上成篇的写法");
    }
}
