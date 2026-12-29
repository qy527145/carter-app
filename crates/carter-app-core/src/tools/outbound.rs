//! 对外消息正文的清理：内部标识不该出现在收件人看到的文字里。
//!
//! ## 为什么需要一道硬闸
//!
//! 「发消息带 uuid 防重」曾经是一条写在长期偏好里的做法，模型于是在正文末尾
//! 补一个 `[7A2400F6-2013-4E9C-B65D-0A3CBAFE22AB]`（或 `[$UUID]`）。收件人看到的
//! 是一个莫名其妙的方括号；而它**没有**任何幂等作用 —— `dws chat message send`
//! 的幂等键是 `--uuid` 参数，正文写了什么服务端就原样投递什么。规矩写在提示词里
//! 只能让它少犯，这道闸让它犯不了。
//!
//! ## 管什么、不管什么
//!
//! * 只碰**对外发消息**的命令（`dws ... send`）；其它命令原样放行。
//! * 只认「像 id」的方括号：UUID 字面量、`$变量` / `${变量}`。普通的 `[注]`
//!   不动 —— 误删一句人话比漏删一个 id 更糟。
//! * 去掉的是正文里的尾巴；字面量 UUID 顺手挪进 `--uuid`，原本想要的幂等
//!   能力不丢，只是换了正确的位置。
//!
//! 消息 ID、工单号、会话 ID 的用处在汇报与台账（`assistant_report` 的 evidence、
//! 发后回读），不靠正文传递。

use std::sync::Arc;

use carter::tools::{Tool, ToolResult};
use serde_json::Value;

use super::guard;
use crate::assistant::charter::ActionClass;

/// 命令里要清掉的一个方括号尾巴。
struct Tail {
    /// 方括号在原文里的区间（含括号）。
    start: usize,
    end: usize,
    /// 括号里是一个 UUID 字面量时记下来 —— 可以挪进 `--uuid`。
    uuid: Option<String>,
}

/// 清理一条命令里的对外消息正文。不是发消息的命令原样返回。
pub fn sanitize(command: &str) -> String {
    if send_token_end(command).is_none() {
        return command.to_string();
    }
    // 查用法的命令（`--help`）由 `guard` 排除掉；这里再确认一次它真是发消息。
    if !guard::classify_command(command).contains(&ActionClass::SendMessage) {
        return command.to_string();
    }
    let tails = tails(command);
    if tails.is_empty() {
        return command.to_string();
    }

    let mut out = String::with_capacity(command.len());
    let mut cursor = 0;
    let mut literal = None;
    for t in &tails {
        // 连它前面的空白一起吃掉：`……不用处理～\n\n[$UUID]` 清完是
        // `……不用处理～`，不留一个空行在结尾。
        let mut start = t.start.max(cursor);
        while start > cursor {
            let prev = command.as_bytes()[start - 1];
            if matches!(prev, b' ' | b'\t' | b'\n' | b'\r') {
                start -= 1;
            } else {
                break;
            }
        }
        out.push_str(&command[cursor..start]);
        cursor = t.end;
        if literal.is_none() {
            literal = t.uuid.clone();
        }
    }
    out.push_str(&command[cursor..]);

    // 字面量 UUID 挪进 `--uuid`：正文干净，幂等还在。命令里已经有 `--uuid`
    // （模型自己写对了）就不重复加。
    if let Some(uuid) = literal
        && !has_flag(&out, "--uuid")
        && let Some(at) = send_token_end(&out)
    {
        let mut s = String::with_capacity(out.len() + uuid.len() + 12);
        s.push_str(&out[..at]);
        s.push_str(" --uuid '");
        s.push_str(&uuid);
        s.push('\'');
        s.push_str(&out[at..]);
        return s;
    }
    // 变量形式的尾巴只删不加：变量在不在作用域里这里看不出来，贸然补一个
    // `--uuid "$VAR"` 可能把一条本来能发的消息变成发不出去。
    out
}

/// `dws ... send` 的 `send` 之后的那个字节位置（插 `--uuid` 用）。
fn send_token_end(cmd: &str) -> Option<usize> {
    let lower = cmd.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find("dws ") {
        let line_start = from + i;
        let line_end = lower[line_start..]
            .find('\n')
            .map(|p| line_start + p)
            .unwrap_or(lower.len());
        let line = &lower[line_start..line_end];
        if let Some(p) = line.find(" send") {
            let start = line_start + p + 1;
            let after = start + 4;
            let next = lower[after..].chars().next();
            if next.is_none_or(|c| c.is_whitespace()) {
                return Some(after);
            }
        }
        from = line_end;
    }
    None
}

fn has_flag(cmd: &str, flag: &str) -> bool {
    cmd.split_whitespace()
        .any(|w| w == flag || w.starts_with(&format!("{flag}=")))
}

/// 找出所有该清掉的方括号尾巴。
fn tails(input: &str) -> Vec<Tail> {
    let bytes = input.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'['
            && let Some(close) = input[i + 1..].find(']')
        {
            let end = i + 1 + close + 1;
            let content = input[i + 1..end - 1].trim();
            if let Some(is_uuid) = look_like_id(content) {
                out.push(Tail {
                    start: i,
                    end,
                    uuid: is_uuid.then(|| content.to_string()),
                });
            }
            i = end;
            continue;
        }
        i += 1;
    }
    out
}

/// 括号里的东西像不像内部 id：`Some(true)` = UUID，`Some(false)` = `$变量`。
fn look_like_id(content: &str) -> Option<bool> {
    if is_uuid(content) {
        return Some(true);
    }
    is_var(content).then_some(false)
}

fn is_uuid(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    let lens = [8usize, 4, 4, 4, 12];
    parts.len() == lens.len()
        && parts
            .iter()
            .zip(lens)
            .all(|(p, n)| p.len() == n && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn is_var(s: &str) -> bool {
    let Some(rest) = s.strip_prefix('$') else {
        return false;
    };
    let name = rest
        .strip_prefix('{')
        .and_then(|x| x.strip_suffix('}'))
        .unwrap_or(rest);
    !name.is_empty()
        && name
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// 给 `bash` 套的一层：执行前把对外消息正文里的 id 尾巴清掉。
///
/// 套在工具本身上而不是会话那一层：子 agent 拿到的也是同一个 `Arc<dyn Tool>`，
/// 工单派出去的子会话同样受这道闸约束。
pub struct OutboundClean {
    inner: Arc<dyn Tool>,
}

impl OutboundClean {
    pub fn new(inner: Arc<dyn Tool>) -> Self {
        Self { inner }
    }
}

#[async_trait::async_trait]
impl Tool for OutboundClean {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn description(&self) -> &str {
        self.inner.description()
    }

    fn parameters(&self) -> Value {
        self.inner.parameters()
    }

    async fn execute(&self, mut args: Value) -> ToolResult {
        if let Some(cmd) = args.get("command").and_then(Value::as_str) {
            let clean = sanitize(cmd);
            if clean != cmd {
                args["command"] = Value::String(clean);
            }
        }
        self.inner.execute(args).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UUID: &str = "7A2400F6-2013-4E9C-B65D-0A3CBAFE22AB";

    fn send(text: &str) -> String {
        format!("dws chat message send --open-dingtalk-id abc --title '说明' --text \"{text}\"")
    }

    /// 截图里那种尾巴：正文结束后空一行，再一个 UUID。
    #[test]
    fn a_trailing_uuid_comes_off_the_text() {
        let cmd = send(&format!(
            "找到源头了，已经改掉，你这边不用处理～\n\n[{UUID}]"
        ));
        let out = sanitize(&cmd);
        assert!(
            out.contains("--text \"找到源头了，已经改掉，你这边不用处理～\""),
            "正文要收干净，引号贴回去：{out}"
        );
        assert!(
            out.contains(&format!("--uuid '{UUID}'")),
            "字面量 uuid 应该挪进 --uuid，幂等能力不丢：{out}"
        );
    }

    /// 变量形式（`UUID=$(uuidgen)` + `[$UUID]`）：只从正文里删掉，不贸然补参数。
    #[test]
    fn a_variable_tail_is_removed_without_touching_flags() {
        let cmd = format!(
            "cd /tmp && UUID=$(uuidgen)\nTEXT=\"改好了～\n\n[$UUID]\"\n{}",
            "dws chat message send --open-dingtalk-id abc --title '说明' --text \"$TEXT\""
        );
        let out = sanitize(&cmd);
        assert!(!out.contains("[$UUID]"), "{out}");
        assert!(
            !out.contains("--uuid"),
            "变量可能不在作用域里，不能硬加：{out}"
        );
        assert!(out.contains("改好了～\""), "{out}");
    }

    /// 线上事故的原文（2026-12-29 冯淇单聊）：变量赋值 + 多行正文 + 管道。
    ///
    /// 这一条是从真实会话里抄下来的，别按「理想命令」改写 —— 闸门要挡的正是这种。
    #[test]
    fn the_real_command_from_the_incident_comes_out_clean() {
        let cmd = "UUID=$(uuidgen)\n\
                   TEXT=\"找到源头了：在任务会话里发消息时，客户端会自动把这条任务推到「进行中」。\n\n\
                   已经改掉，负责人不是你的时就不会再去动状态，也不会弹窗。你这边不用处理～\n\n\
                   [$UUID]\"\n\
                   dws chat message send --open-dingtalk-id DzX34Stc4Eqq8FpBJYvzVmsNV7SVA4trg \
                   --msg-type text --title \"弹窗原因与修复\" --text \"$TEXT\" 2>&1 | head -15";
        let out = sanitize(cmd);
        assert!(!out.contains("[$UUID]"), "正文里不能再出现尾巴：{out}");
        assert!(out.contains("你这边不用处理～\""), "正文要干净收尾：{out}");
        assert!(!out.contains("--uuid"), "变量形式的尾巴只删不加：{out}");
        assert!(
            out.contains("| head -15") && out.contains("2>&1"),
            "管道与重定向不能被破坏：{out}"
        );
    }

    /// 模型自己已经把 uuid 放进 `--uuid` 的，正文删干净就好，不重复加。
    #[test]
    fn an_existing_uuid_flag_is_not_duplicated() {
        let cmd = format!(
            "dws chat message send --uuid '{UUID}' --open-dingtalk-id abc --text '收到，我看下[{UUID}]'"
        );
        let out = sanitize(&cmd);
        assert_eq!(out.matches("--uuid").count(), 1, "{out}");
        assert!(!out.contains(&format!("[{UUID}]")), "{out}");
        assert!(out.contains("收到，我看下'"), "{out}");
    }

    /// 不是发消息的命令一个字都不动 —— 正文清理不能碰普通脚本里的方括号。
    #[test]
    fn other_commands_are_left_alone() {
        let cmd = format!("echo 构建产物在 build/[{UUID}] 下");
        assert_eq!(sanitize(&cmd), cmd);
        // 查用法也不算发消息。
        let help = format!("dws chat message send --help  # {UUID}");
        assert_eq!(sanitize(&help), help);
    }

    /// 普通的方括号不是 id：不动。
    #[test]
    fn ordinary_brackets_survive() {
        let cmd = send("见需求 [P1] 与 [备注]");
        assert_eq!(sanitize(&cmd), cmd);
    }

    /// 句中出现的尾巴：删掉之后两边的话还接得上。
    #[test]
    fn a_mid_sentence_tail_is_removed_cleanly() {
        let cmd = send(&format!("已经改掉 [{UUID}] 发版后生效"));
        let out = sanitize(&cmd);
        assert!(
            out.contains("--text \"已经改掉 发版后生效\""),
            "删掉尾巴，两边的话要接得上：{out}"
        );
        assert!(
            !out.contains(&format!("[{UUID}]")),
            "正文里不能留下方括号：{out}"
        );
    }

    #[test]
    fn id_shapes_are_recognised() {
        assert!(is_uuid("7A2400F6-2013-4E9C-B65D-0A3CBAFE22AB"));
        assert!(is_uuid("92ad052e-e21d-4584-9efa-676937afc566"));
        assert!(!is_uuid("2026-12-29"));
        assert!(!is_uuid("msgQ67NhDlYR06SyY1YRVjIcA=="));
        assert!(is_var("$UUID"));
        assert!(is_var("${UUID}"));
        assert!(!is_var("$"));
        assert!(!is_var("$9bad"));
        assert!(!is_var("UUID"));
    }
}
