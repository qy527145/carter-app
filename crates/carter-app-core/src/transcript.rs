//! 会话文件 → 界面上的**完整**历史。
//!
//! 模型那边的历史会被上下文压缩改写：carter 的摘要压缩把历史重排成
//! `[首条, 摘要, 最近 8 条]`，并落一条 `Compacted` 全量快照。界面如果照着模型那份画，
//! 压缩之前的对话就整段消失了 —— 而用户要的是「压缩只是中间的一条波浪线」。
//!
//! 所以界面这一份**从会话文件重放**：`message` 记录是只追加的，压缩之前的原话一条都
//! 没丢。模型看不见它们，但人还能翻、还能从那儿重试。
//!
//! ## 两种全量快照，两种处理
//!
//! 会话文件里的 `Compacted` 有两种来源，界面上要区别对待：
//!
//! * **压缩**（tier `L2` / `L3`）：模型换了份更短的历史，但原话没有消失 —— 界面上
//!   一条都不删，只在当前位置插一条游标（摘要正文）。人滚到这里就知道「模型从这里
//!   看起，前面那段它只记得摘要」。
//! * **截断**（tier `fork` / `retry` / `episode` / `gc`）：历史是真的被回退了，
//!   界面上跟着删掉。回退有两种落法：从模型自身截尾（快照比当前模型短），
//!   或者从原始记录重建（重试压缩前那一轮时，快照比压缩后的模型还长）。
//!
//! 判据用 tier，不靠「快照是不是当前消息的前缀」：从原始记录重建的那种不是前缀，
//! 但它确实是一次截断。
//!
//! ## 轮次号
//!
//! 这里出来的轮次号是**全局**的（从会话的第一句话数起，压缩不让它重排）——
//! 界面上的「重试 / 编辑」拿它指名，后端据此找截断点（见 `history::TurnRequest`）。

use std::path::Path;

use carter::provider::{Block, WireMessage};
use carter::session::{Record, RecordKind};

use crate::view::{self, MessageView};

/// 压缩摘要那条消息的开头。与 carter 的 `agent/context.rs` 逐字对应，
/// 也与前端 `store/helpers.ts::SUMMARY_PREFIX` 对应。
const SUMMARY_PREFIX: &str = "【历史摘要·";

/// 这条快照是「压缩」（换掉中段、保留原话）还是「截断」（真的删）。
///
/// carter 的摘要压缩只产出 `L2` / `L3`；其余 tier 都是应用自己写的截断
/// （`history.rs` 的 `fork` / `retry`、助理换期的 `episode`、carter 的 `gc`）。
fn is_compaction(tier: &str) -> bool {
    matches!(tier, "L2" | "L3")
}

/// 快照里那条摘要（没有就 `None`）。压缩时把摘要原样画在游标的位置上：人点开就能
/// 看到「模型现在记得的版本」，而不是一句空话。
fn summary_of(messages: &[WireMessage]) -> Option<WireMessage> {
    messages
        .iter()
        .find(|m| text_of(m).is_some_and(|t| t.starts_with(SUMMARY_PREFIX)))
        .cloned()
}

fn text_of(msg: &WireMessage) -> Option<&str> {
    msg.content.iter().find_map(|b| match b {
        Block::Text { text, .. } => Some(text.as_str()),
        _ => None,
    })
}

/// 从会话文件里读出界面上完整的消息序列（含压缩游标位置的摘要那一条）。
///
/// 文件读不出来（还没建、或读到半行）就当空的：界面宁可少一段，也不要打不开。
pub fn replay(path: &Path) -> Vec<WireMessage> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut display: Vec<WireMessage> = Vec::new();
    // 模型那边的历史（与 `load` 的折叠完全一致）：只用来量「这次快照删掉了多少」。
    let mut model: Vec<WireMessage> = Vec::new();
    for line in raw.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(rec) = serde_json::from_str::<Record>(line) else {
            continue;
        };
        match rec.kind {
            RecordKind::Message(msg) => {
                display.push(msg.clone());
                model.push(msg);
            }
            RecordKind::Compacted { tier, messages } => {
                if is_compaction(&tier) {
                    // 压缩：原话一条不删，只在当下插一条游标。
                    if let Some(summary) = summary_of(&messages) {
                        display.push(summary);
                    }
                } else if messages.len() <= model.len() {
                    // 从模型自身截尾：把界面末尾对应的那几条也删掉。
                    let removed = model.len() - messages.len();
                    truncate_tail(&mut display, removed);
                } else {
                    // 从原始记录重建（重试压缩前的那一轮）：界面截到同一处。
                    let kept = truncate_to(&mut display, messages.len());
                    if kept < messages.len() {
                        // 文件被重写过（`gc`：只剩一条快照）—— 直接拿快照当历史。
                        display = messages.clone();
                    }
                }
                model = messages;
            }
            _ => {}
        }
    }
    display
}

/// 界面上这条会话的完整历史（轮次号从会话的第一轮数起）。
pub fn views(path: &Path) -> Vec<MessageView> {
    view::to_views(&replay(path))
}

/// 历史里有几轮用户输入。续接时用它把 `thread.user_turns` 接到全局序号上。
pub fn turn_count(messages: &[WireMessage]) -> u32 {
    view::user_turn_count(messages)
}

/// 第 `turn` 轮（全局号）**开始之前**的消息。
///
/// 重试压缩前的那一轮时用它重建历史：模型手里那份已经不含这些消息了。
/// 轮次号越界（历史比它短）时返回全部。
pub fn messages_before_turn(messages: &[WireMessage], turn: u32) -> Vec<WireMessage> {
    let mut seen = 0u32;
    for (i, msg) in messages.iter().enumerate() {
        if !view::is_turn_start(msg) {
            continue;
        }
        if seen == turn {
            return messages[..i].to_vec();
        }
        seen += 1;
    }
    messages.to_vec()
}

/// 删掉末尾 `n` 条**消息**（游标那条摘要不算：它是压缩留下的标记，不属于模型历史）。
fn truncate_tail(display: &mut Vec<WireMessage>, n: usize) {
    if n == 0 {
        return;
    }
    let mut left = n;
    while left > 0 {
        let Some(pos) = display
            .iter()
            .rposition(|m| !text_of(m).is_some_and(|t| t.starts_with(SUMMARY_PREFIX)))
        else {
            return;
        };
        display.remove(pos);
        left -= 1;
    }
}

/// 只留下前 `n` 条消息，返回实际留下的条数（游标摘要原样留在原位）。
fn truncate_to(display: &mut Vec<WireMessage>, n: usize) -> usize {
    let mut seen = 0usize;
    let mut cut = display.len();
    for (i, m) in display.iter().enumerate() {
        if text_of(m).is_some_and(|t| t.starts_with(SUMMARY_PREFIX)) {
            continue;
        }
        if seen == n {
            cut = i;
            break;
        }
        seen += 1;
    }
    display.truncate(cut);
    // 尾巴上挂着的游标摘要属于**已经不存在的**那次压缩：模型那边回到了原始记录，
    // 这些摘要不在它的历史里了。
    while display
        .last()
        .is_some_and(|m| text_of(m).is_some_and(|t| t.starts_with(SUMMARY_PREFIX)))
    {
        display.pop();
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;
    use carter::provider::Role;
    use carter::session::Recorder;

    fn temp(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "carter-transcript-{tag}-{}.jsonl",
            crate::protocol::now_ms()
        ))
    }

    fn user(s: &str) -> WireMessage {
        WireMessage::new(Role::User, vec![Block::text(s)])
    }

    fn assistant(s: &str) -> WireMessage {
        WireMessage::new(Role::Assistant, vec![Block::text(s)])
    }

    fn summary() -> WireMessage {
        WireMessage::new(
            Role::Assistant,
            vec![Block::text(format!("{SUMMARY_PREFIX}L3】内测摘要"))],
        )
    }

    #[test]
    fn replay_keeps_original_messages_across_a_compaction() {
        let path = temp("compact");
        let rec = Recorder::open(&path).unwrap();
        rec.record(RecordKind::Message(user("第一问")));
        rec.record(RecordKind::Message(assistant("第一答")));
        rec.record(RecordKind::Message(user("第二问")));
        rec.record(RecordKind::Message(assistant("第二答")));
        // 压缩：head(第一问) + 摘要 + 最近两条
        rec.record(RecordKind::Compacted {
            tier: "L3".into(),
            messages: vec![user("第一问"), summary(), assistant("第二答")],
        });
        rec.record(RecordKind::Message(user("第三问")));

        let all = replay(&path);
        let texts: Vec<String> = all
            .iter()
            .filter_map(|m| text_of(m).map(str::to_string))
            .collect();
        assert_eq!(
            texts,
            vec![
                "第一问",
                "第一答",
                "第二问",
                "第二答",
                "【历史摘要·L3】内测摘要",
                "第三问"
            ],
            "压缩不该删掉原话，只该在压缩点插一条摘要"
        );
        assert_eq!(turn_count(&all), 3);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_retry_truncates_the_display() {
        let path = temp("retry");
        let rec = Recorder::open(&path).unwrap();
        rec.record(RecordKind::Message(user("第一问")));
        rec.record(RecordKind::Message(assistant("第一答")));
        rec.record(RecordKind::Message(user("第二问")));
        rec.record(RecordKind::Message(assistant("第二答")));
        // 从模型自身截尾到「第一轮」
        rec.record(RecordKind::Compacted {
            tier: "retry".into(),
            messages: vec![user("第一问"), assistant("第一答")],
        });
        rec.record(RecordKind::Message(user("换个问法")));

        let all = replay(&path);
        let texts: Vec<String> = all
            .iter()
            .filter_map(|m| text_of(m).map(str::to_string))
            .collect();
        assert_eq!(texts, vec!["第一问", "第一答", "换个问法"]);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn rebuilding_from_raw_records_truncates_to_the_same_point() {
        let path = temp("rebuild");
        let rec = Recorder::open(&path).unwrap();
        rec.record(RecordKind::Message(user("第一问")));
        rec.record(RecordKind::Message(assistant("第一答")));
        rec.record(RecordKind::Message(user("第二问")));
        rec.record(RecordKind::Message(assistant("第二答")));
        // 压缩走一遍
        rec.record(RecordKind::Compacted {
            tier: "L3".into(),
            messages: vec![user("第一问"), summary(), assistant("第二答")],
        });
        // 再「重试压缩前那一轮」：快照是原始记录的前缀，比压缩后的模型更长
        rec.record(RecordKind::Compacted {
            tier: "retry".into(),
            messages: vec![
                user("第一问"),
                assistant("第一答"),
                user("第二问"),
                assistant("第二答"),
            ],
        });

        let all = replay(&path);
        let texts: Vec<String> = all
            .iter()
            .filter_map(|m| text_of(m).map(str::to_string))
            .collect();
        assert_eq!(texts, vec!["第一问", "第一答", "第二问", "第二答"]);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn messages_before_turn_cuts_at_the_question() {
        let all = vec![user("一"), assistant("答一"), user("二"), assistant("答二")];
        let cut = messages_before_turn(&all, 1);
        assert_eq!(cut.len(), 2);
        assert_eq!(turn_count(&cut), 1);
        // 越界时原样返回，调用方据此判断「这条历史里没有这一轮」
        assert_eq!(messages_before_turn(&all, 9).len(), 4);
    }
}
