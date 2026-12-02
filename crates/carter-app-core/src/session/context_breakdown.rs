//! 上下文面板的「固定部分」：把每次请求都要带、但不属于历史的那一块按来源拆开。
//!
//! 面板要回答的是「这 400K 窗口里，到底是谁占了多少」—— 只给一个总数（百分比环）
//! 看不出是该关技能、该删记忆，还是该压历史。所以这里把系统提示与工具声明拆成
//! 人设 / 技能 / 记忆文件 / 长期记忆 / 工具 / MCP 六类，另外给出记忆文件与技能的
//! 逐条明细。
//!
//! ## 只算固定部分，消息与空闲交给前端
//!
//! `used` 以上游回报为准，每次主对话请求都会刷新一次。固定部分只在装配工具与系统
//! 提示时才变（每轮一次），所以随 `context` 事件下发一次就够；消息 = `used` 减去
//! 固定部分、空闲 = 窗口减 `used`，都由前端现算 —— 这样面板里的每一行加起来永远
//! 等于百分比环上那个数，不会出现「面板说占满了、环说还有一半」。
//!
//! ## 计数口径
//!
//! 与 [`Runner::measure_overhead`] 同一个 tokenizer、同一种「按文本数」。上游真实
//! 计费会因协议封包（tools 的 JSON 外层、system 的块结构）略有出入，面板不追求
//! 逐 token 对齐 —— 类目之间的相对大小才是要看的。

use super::{SegKind, SystemSeg};
use crate::protocol::{ContextBreakdown, ContextItem, ContextPart};

/// 工具名前缀：carter 的 MCP 工具统一暴露成 `mcp__{server}__{tool}`。
const MCP_PREFIX: &str = "mcp__";

/// 拆开系统提示与工具声明。返回（总 token 数，面板要的构成）。
///
/// 总数与旧口径一致：系统提示各段 + 工具声明的 JSON。类目里只放**非零**的行 ——
/// 一行「0」在面板上只是噪声。
pub(super) fn build(
    system: &[SystemSeg],
    tools: &carter::tools::ToolRegistry,
    tokenizer: &str,
) -> (u64, ContextBreakdown) {
    let count = |text: &str| carter::tokens::count_text(text, tokenizer);

    let mut system_tokens = 0;
    let mut skills_tokens = 0;
    let mut memory_tokens = 0;
    let mut app_memory_tokens = 0;
    let mut skills: Vec<ContextItem> = Vec::new();
    let mut memory_files: Vec<ContextItem> = Vec::new();

    for seg in system {
        let tokens = count(&seg.text);
        match seg.kind {
            SegKind::Persona
            | SegKind::Env
            | SegKind::Gui
            | SegKind::Assistant
            | SegKind::Goal
            | SegKind::Side => system_tokens += tokens,
            SegKind::Skills => {
                skills_tokens += tokens;
                // 目录里一条技能一行；正文不在这里（按需 `skill` 工具加载）。
                for (name, line) in skill_lines(&seg.text) {
                    skills.push(ContextItem {
                        label: name,
                        tokens: count(line),
                    });
                }
            }
            SegKind::MemoryFiles => {
                memory_tokens += tokens;
                memory_files = memory_sections(&seg.text, tokenizer);
            }
            SegKind::Memory => app_memory_tokens += tokens,
        }
    }

    let mut builtin_tools = 0;
    let mut mcp_tokens = 0;
    for spec in tools.specs() {
        let tokens = count(&serde_json::to_string(&spec).unwrap_or_default());
        if spec.name.starts_with(MCP_PREFIX) {
            mcp_tokens += tokens;
        } else {
            builtin_tools += tokens;
        }
    }

    let parts: Vec<ContextPart> = [
        ("system", "系统提示", system_tokens),
        ("skills", "技能", skills_tokens),
        ("memory", "记忆文件", memory_tokens),
        ("memory_app", "长期记忆", app_memory_tokens),
        ("tools", "工具", builtin_tools),
        ("mcp", "MCP 工具", mcp_tokens),
    ]
    .into_iter()
    .filter(|(_, _, tokens)| *tokens > 0)
    .map(|(id, label, tokens)| ContextPart {
        id: id.to_string(),
        label: label.to_string(),
        tokens,
    })
    .collect();

    let overhead = system_tokens
        + skills_tokens
        + memory_tokens
        + app_memory_tokens
        + builtin_tools
        + mcp_tokens;
    (
        overhead,
        ContextBreakdown {
            parts,
            memory_files,
            skills,
        },
    )
}

/// 技能目录里逐条 `- name: description`。目录本身有一行表头，跳过。
fn skill_lines(catalog: &str) -> impl Iterator<Item = (String, &str)> {
    catalog.lines().filter_map(|line| {
        let rest = line.strip_prefix("- ")?;
        let (name, _) = rest.split_once(':')?;
        Some((name.trim().to_string(), line))
    })
}

/// 记忆段里逐份文件的 token。
///
/// carter 把各层记忆渲染成 `## [label]` 一节一节；开头那段「往哪写」的说明不属于
/// 任何文件，但确实占了上下文 —— 单独记成一枚「说明」。解析失败（格式变了）时
/// 退回一整段，宁可粒度粗，也不让面板凭空少一块。
fn memory_sections(text: &str, tokenizer: &str) -> Vec<ContextItem> {
    let mut items = Vec::new();
    let mut marks: Vec<(usize, usize)> = Vec::new(); // (段起点, 标签结束位置)
    let mut search = 0;
    while let Some(off) = text[search..].find("\n## [") {
        let start = search + off;
        let label_start = start + "\n## [".len();
        let Some(close) = text[label_start..].find(']') else {
            break;
        };
        marks.push((start, label_start + close));
        search = label_start + close;
    }
    if marks.is_empty() {
        return vec![ContextItem {
            label: "记忆段".to_string(),
            tokens: carter::tokens::count_text(text, tokenizer),
        }];
    }

    let preamble = &text[..marks[0].0];
    let tokens = carter::tokens::count_text(preamble, tokenizer);
    if tokens > 0 {
        items.push(ContextItem {
            label: "公共说明".to_string(),
            tokens,
        });
    }
    for (i, &(start, label_end)) in marks.iter().enumerate() {
        let end = marks.get(i + 1).map(|m| m.0).unwrap_or(text.len());
        let label = friendly_memory_label(&text[label_start_of(start)..label_end]);
        items.push(ContextItem {
            label,
            tokens: carter::tokens::count_text(&text[start..end], tokenizer),
        });
    }
    items
}

/// `"\n## ["` 之后第一个字符的位置。
fn label_start_of(section_start: usize) -> usize {
    section_start + "\n## [".len()
}

/// `global` / `global-facts` / `global-profile` 换成能认出来的文件名；项目层本来就
/// 是绝对路径，原样留着（面板会把中段省略，悬停能看全）。
fn friendly_memory_label(raw: &str) -> String {
    match raw {
        "global" => "全局 CARTER.md".to_string(),
        "global-facts" => "全局 facts.md".to_string(),
        "global-profile" => "全局 profile.md".to_string(),
        _ => raw.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(kind: SegKind, text: &str) -> SystemSeg {
        SystemSeg::new(kind, text)
    }

    #[test]
    fn splits_skills_and_memory_into_items() {
        let system = vec![
            seg(SegKind::Persona, "人设"),
            seg(
                SegKind::Skills,
                "可用 Skills：\n- pdf: 处理 PDF\n- web: 查网页\n",
            ),
            seg(
                SegKind::MemoryFiles,
                "# 记忆（分层）\n往哪写\n\n## [global]\n全局事实\n\n## [/repo/AGENTS.md]\n项目约定\n",
            ),
            seg(SegKind::Env, "环境"),
        ];
        let tools = carter::tools::ToolRegistry::empty();
        let (_, b) = build(&system, &tools, "cl100k");

        let ids: Vec<&str> = b.parts.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["system", "skills", "memory"]);
        assert!(b.skills.iter().any(|i| i.label == "pdf"));
        assert!(b.skills.iter().any(|i| i.label == "web"));
        assert!(b.memory_files.iter().any(|i| i.label == "全局 CARTER.md"));
        assert!(b.memory_files.iter().any(|i| i.label == "/repo/AGENTS.md"));
        // 逐条明细加起来不会超过类目总数。
        let skill_floor: u64 = b.skills.iter().map(|i| i.tokens).sum();
        let skill_total = b.parts.iter().find(|p| p.id == "skills").unwrap().tokens;
        assert!(skill_floor <= skill_total);
    }

    #[test]
    fn takes_long_term_memory_and_app_memory_as_separate_rows() {
        let system = vec![
            seg(SegKind::MemoryFiles, "# 记忆\n\n## [global]\n全局"),
            seg(SegKind::Memory, "## 长期记忆\n- 用户喜欢中文"),
        ];
        let (_, b) = build(&system, &carter::tools::ToolRegistry::empty(), "cl100k");
        let ids: Vec<&str> = b.parts.iter().map(|p| p.id.as_str()).collect();
        assert!(ids.contains(&"memory"));
        assert!(ids.contains(&"memory_app"));
    }

    #[test]
    fn memory_without_sections_falls_back_to_one_item() {
        let items = memory_sections("全部记忆", "cl100k");
        assert_eq!(items.len(), 1);
        assert!(items[0].tokens > 0);
    }

    #[test]
    fn zero_rows_are_dropped() {
        let (_, b) = build(
            &[seg(SegKind::Persona, "")],
            &carter::tools::ToolRegistry::empty(),
            "cl100k",
        );
        assert!(b.parts.is_empty());
    }
}
