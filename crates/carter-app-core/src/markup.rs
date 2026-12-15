//! 消息里的界面标记：`<carter-context>` 卡片与 `<carter-quote>` 引文。
//!
//! 前端把「交给卡特」的卡片、用户圈出的一段引文直接写进消息正文（见
//! `src/lib/promptContext.ts` 与 `src/lib/quote.ts`）。这是对的：会话文件只有纯文本，
//! 只有写进正文，重开、重试、分叉、导出才都认得回来。模型看到的是标签里的材料，
//! 人看到的是一枚小卡片。
//!
//! 出问题的是这段带标签的正文**再往下用一次**。摘录历史对话、写日记纪要，都是拿
//! 用户原话当材料 —— 而那些原话里可能正躺着一枚卡片。原样嵌进生成的提示词，界面
//! 又会把这行文本重新解析成卡片：一次「建立个人档案」的消息顶上凭空多出一张
//! 「新建目标」，可谁也没建过那个目标；写进纪要的话，标签会跟着变成档案正文。
//!
//! 所以「把消息当材料用」的地方统一走这里：
//!
//! - **卡片整块删掉**。标签体是机器摆进去的说明（任务、目标、文档全文），不是这个
//!   人说的话。
//! - **引文只留标签里那段话**。那正是他自己圈出来的原文。

/// 上下文卡片：`<carter-context kind="…">…</carter-context>`。
const CARD: &str = "carter-context";
/// 引用片段：`<carter-quote>…</carter-quote>`。
const QUOTE: &str = "carter-quote";

/// 剥掉消息里的界面标记，只留人说的话。
pub fn strip(text: &str) -> String {
    keep_bodies(&drop_blocks(text, CARD), QUOTE)
}

/// 一块标记在文本里的三个部分。
struct Block<'a> {
    before: &'a str,
    body: &'a str,
    after: &'a str,
}

/// 找第一块 `tag`，切成「块前 / 标签体 / 块后」。
fn split<'a>(s: &'a str, tag: &str) -> Option<Block<'a>> {
    let start = s.find(&format!("<{tag}"))?;
    // 属性里的 `<` `>` 前端都转义成实体了，第一个 `>` 就是开标签的结束。
    let body_start = start + s[start..].find('>')? + 1;
    let close = format!("</{tag}>");
    let body_end = s[body_start..].find(&close);
    Some(match body_end {
        Some(i) => Block {
            before: &s[..start],
            body: &s[body_start..body_start + i],
            after: &s[body_start + i + close.len()..],
        },
        // 没有闭合（写坏的消息、被人手截断的历史）：从开标签起整段丢掉。
        // 把半截标签带进下一层，比少几行材料糟得多 —— 那正是这张卡片跑到
        // 一条无关消息顶上去的路。
        None => Block {
            before: &s[..start],
            body: "",
            after: "",
        },
    })
}

/// 整块删掉（连同标签与标签体）。
fn drop_blocks(s: &str, tag: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(b) = split(rest, tag) {
        out.push_str(b.before);
        rest = b.after;
    }
    out.push_str(rest);
    out
}

/// 去掉标签、留下标签体。
fn keep_bodies(s: &str, tag: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(b) = split(rest, tag) {
        out.push_str(b.before);
        out.push_str(b.body);
        rest = b.after;
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARD_TEXT: &str = "<carter-context kind=\"goal\" title=\"新建目标\">\n\
                             帮我在团队目录里建一个目标。\n\
                             </carter-context>";

    #[test]
    fn nothing_to_strip_is_returned_as_is() {
        assert_eq!(strip("把那个 bug 修一下"), "把那个 bug 修一下");
        assert_eq!(strip(""), "");
    }

    #[test]
    fn a_card_hanging_off_the_end_of_a_message_leaves_only_the_words() {
        // 真实形态：用户打了半句，从团队页摆进一枚卡片。
        let text = format!("新建一个目标并创建几个测试用的任务\n{CARD_TEXT}");
        assert_eq!(strip(&text).trim(), "新建一个目标并创建几个测试用的任务");
    }

    #[test]
    fn a_card_in_the_middle_does_not_eat_its_neighbours() {
        let text = format!("前一句\n{CARD_TEXT}\n后一句");
        // 有三段空白（卡前后各一个换行、卡自己末尾一个），只验证字都在。
        let out = strip(&text);
        assert!(out.contains("前一句"));
        assert!(out.contains("后一句"));
        assert!(!out.contains("<carter-context"));
    }

    #[test]
    fn a_message_that_was_only_a_card_strips_to_nothing() {
        // 「交给卡特」摆进输入框、一个字没补就发出去的形态。
        assert_eq!(strip(CARD_TEXT).trim(), "");
        assert_eq!(
            strip(&format!("{CARD_TEXT}\n{CARD_TEXT}")).trim(),
            "",
            "连着两张也一样"
        );
    }

    #[test]
    fn quotes_keep_their_words_and_lose_their_tags() {
        let text = "圈出来的原文\n<carter-quote>\n这一段是用户自己选的\n</carter-quote>";
        let out = strip(text);
        assert!(
            out.contains("这一段是用户自己选的"),
            "引文里的话是用户的原话"
        );
        assert!(!out.contains("carter-quote"));
    }

    #[test]
    fn a_card_quoted_inside_a_quote_is_dropped_all_the_same() {
        // 圈出来的那段话里带着一枚卡片（用户在讲这个标签本身）。卡片的内容是机器
        // 摆进去的说明，不是他说的话 —— 一样删掉，但引文里其余的字要留着。
        let text =
            format!("<carter-quote>\n看看这段：\n{CARD_TEXT}\n怎么回事\n</carter-quote>\n讲一下");
        let out = strip(&text);
        assert!(out.contains("看看这段"));
        assert!(out.contains("怎么回事"));
        assert!(out.contains("讲一下"));
        assert!(!out.contains("carter-context"), "标签不能留到下一层");
        assert!(
            !out.contains("帮我在团队目录里建一个目标"),
            "卡片正文是机器写的"
        );
    }

    #[test]
    fn an_unterminated_block_is_dropped_to_the_end() {
        let text = "说了一半\n<carter-context kind=\"goal\" title=\"目标\">\n被截断的正文";
        assert_eq!(strip(text).trim(), "说了一半");
    }

    #[test]
    fn an_escaped_angle_bracket_in_an_attribute_does_not_confuse_the_split() {
        let text = "<carter-context title=\"a &gt; b\">\n正文\n</carter-context>尾巴";
        assert_eq!(strip(text).trim(), "尾巴");
    }
}
