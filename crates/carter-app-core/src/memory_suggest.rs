//! 记忆建议：一轮结束后，从用户这句话里挑出值得长期记住的东西，交给用户点一下确认。
//!
//! 这是**所有会话共用的入口**：主对话、助理对话、工单执行对话都会走到这里。写进去的
//! 是同一份长期记忆（`assistant::memory`，存在 `assistant.json`），每一轮按 cwd 与
//! 会话类型过滤后注入所有 agent 循环。以前它写的是 `CARTER.md`，与助理那边的结构化
//! 记忆是两套，于是「记住的偏好」在工单里生效、在主对话里不生效，用户根本判断不了。
//!
//! ## 为什么不全靠模型自己调 `save_memory`
//!
//! 模型在干活时注意力全在任务上，「顺手记一笔」是它最容易漏掉的一步 —— 实测翻遍
//! 历史会话，`save_memory` 一次都没被调用过。提示词能把调用率往上推一点，但推不到
//! 「用户纠正过一次就不会再犯」。所以在轮末补一道：副模型专门看这一轮，提出候选，
//! 用户确认后才落盘。
//!
//! ## 纠正比「以后……」更重要
//!
//! 用户事后说「不对」「我说过」「谁让你……」的时候，最能看出他真正的工作习惯 ——
//! 那正是他忍不住要纠正的地方。这类话以前被排除在关键词之外，理由是「多数只针对
//! 这一次」。确实多数只针对这一次，所以这里仍然交给副模型判断：它要区分「这次结果
//! 不对」和「以后都别这么干」，只有后者才提候选。
//!
//! ## 为什么要用户确认
//!
//! 记忆每一轮都会进系统提示。记错一条的代价是之后**每一轮**都被它带偏，而且用户
//! 多半不知道它在那里。所以模型提的只是候选，写不写由人决定。
//!
//! ## 为什么先过关键词
//!
//! 绝大多数轮次（「帮我改个 bug」「跑一下测试」）里根本没有值得记的东西。每轮都调
//! 一次副模型，是为极少数轮次付全部轮次的钱。偏好与纠正几乎总带着几个固定说法
//! （「以后」「别再」「不对」…），先用它们筛一遍，漏掉的那些还有模型自己的
//! `save_memory` 兜着。

use std::path::Path;

use serde::{Deserialize, Serialize};

use futures::StreamExt;

use carter::provider::{
    Block, ChatRequest, LlmProvider, RequestMeta, RequestPurpose, Role, StreamChunk, WireMessage,
    WireRequest,
};
use carter::registry::ModelInfo;

use crate::assistant::{AssistantStore, memory};

/// 一条候选记忆（IPC 用）。字段与 `assistant_memory` 的参数同名同义。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryCandidate {
    pub content: String,
    /// `prefer` | `pitfall` | `fact`
    pub kind: String,
    /// `assistant` | `worker`。`pitfall` / `fact` 恒为 `worker`。
    pub audience: String,
    /// `project` | `user`
    pub scope: String,
}

/// 用户这句话里出现这些说法，才值得花一次副模型去看。
///
/// 收两类：表达长期意愿的说法，以及**纠正**。纠正单独列出来，是因为它最能体现
/// 用户的真实习惯；只是要由副模型判断这一句到底是不是「以后都别这样」。
const SIGNALS: &[&str] = &[
    "以后",
    "今后",
    "下次",
    "往后",
    "别再",
    "不要再",
    "每次",
    "总是",
    "一律",
    "永远",
    "始终",
    "一直用",
    "记住",
    "记一下",
    "记得",
    "我习惯",
    "我喜欢",
    "我偏好",
    "我更喜欢",
    "我不喜欢",
    "我讨厌",
    "我们团队",
    "我们项目",
    "我们这边",
    "约定",
    "规范是",
    "统一用",
    "优先用",
    "默认用",
    "不要用",
    "别用",
    "改用",
    "不对",
    "不是这样",
    "不是这个意思",
    "错了",
    "搞错",
    "我说过",
    "我说的是",
    "谁让你",
    "怎么又",
    "为什么又",
    "别这样",
    "重新来",
    "重来",
    "应该先",
    "应该是",
    "from now on",
    "always",
    "never",
    "remember",
    "i prefer",
    "don't ever",
    "that's wrong",
    "not what i",
];

/// 这一句像不像在纠正。交给副模型时附一句提示，帮它区分「这次结果不对」与
/// 「以后都别这么干」。
pub fn is_correction(user_text: &str) -> bool {
    let lower = user_text.to_lowercase();
    [
        "不对",
        "不是这样",
        "不是这个意思",
        "错了",
        "搞错",
        "我说过",
        "我说的是",
        "谁让你",
        "怎么又",
        "为什么又",
        "别这样",
        "重新来",
        "重来",
        "that's wrong",
        "not what i",
    ]
    .iter()
    .any(|s| lower.contains(s))
}

/// 候选最多几条。一轮话里能提炼出的长期规矩不会多，多了基本是噪音。
const MAX_CANDIDATES: usize = 3;
/// 给副模型看的：用户原话、助手回答、已有记忆各自的上限（字符）。
const MAX_USER_CHARS: usize = 4000;
const MAX_REPLY_CHARS: usize = 2000;
const MAX_EXISTING_CHARS: usize = 8000;
/// 推理模型先思考再输出、两边共用这一个数（见 `title.rs`）。
const MAX_TOKENS: u32 = 2048;

/// 这句话值不值得去提取。
pub fn worth_checking(user_text: &str) -> bool {
    let lower = user_text.to_lowercase();
    SIGNALS.iter().any(|s| lower.contains(s))
}

/// 这一轮里模型是不是已经自己记过了。记过就不再提建议 —— 同一件事问两遍是打扰。
///
/// `assistant_memory` 是助理对话那一侧的写法，与 `save_memory` 落的是同一张表。
pub fn saved_in(messages: &[WireMessage]) -> bool {
    messages.iter().any(|m| {
        m.role == Role::Assistant
            && m.content.iter().any(
                |b| matches!(b, Block::ToolUse { name, .. } if name == "save_memory" || name == "assistant_memory"),
            )
    })
}

/// 这一轮助手说的话（只取正文，不要思考与工具往返）。
pub fn reply_text(messages: &[WireMessage]) -> String {
    let mut out = String::new();
    for m in messages.iter().filter(|m| m.role == Role::Assistant) {
        for b in &m.content {
            if let Block::Text { text, .. } = b {
                out.push_str(text);
                out.push('\n');
            }
        }
    }
    out.trim().to_string()
}

const SYSTEM: &str = "\
你负责给一个编程助手维护长期记忆。下面是用户在一轮对话里说的话、助手的回答，以及已有的记忆。\
判断用户这句话里有没有**以后每次都该遵守**的东西，有就提炼出来。

用户这一轮可能在**纠正**助手（「不对」「我说过」「谁让你……」）。纠正最能说明用户的真实习惯：\
先判断它是不是针对**这一次的结果**（改错了文件、跑错了命令）—— 那种不记；\
只有他其实在立一条以后也适用的规矩时才记。

值得记的：
- 用户对做事方式的长期要求或纠正（「以后提交信息用中文」「别再自动建分支」）→ kind=prefer；\
只对这个项目成立的 scope=project，到哪都成立的 scope=user
- 用户本人的身份、角色、偏好、沟通习惯（「我是后端，前端不熟」「回答简短点」）→ kind=prefer, scope=user
- 用户告诉你的项目约定、命令、环境事实 → kind=fact, scope=project
- 用户说的某个坑 / 某条路走不通（「这个仓库别用 npm」「NSIS 下载会偶发哈希不匹配」）→ kind=pitfall, scope=project

audience 表示这条该在哪儿生效：
- worker：派出去干活的工单也要遵守（对外发消息的口吻、做事方式、底线）。kind=pitfall / fact 恒为 worker。
- assistant：只管跟助手说话时（回答长短、什么时候别打扰）。
- 拿不准选 worker —— 它在两边都读得到。

不值得记的：只针对这一次任务的要求、已有记忆里说过的、从代码里就看得出的、密钥凭据、你的猜测。\
拿不准就不记 —— 宁可漏，不可错。

每条写成一句能脱离这段对话看懂的话，用用户的语言，带上原因更好。最多 3 条。
只回一个 JSON 对象，不要代码块、不要解释：
{\"memories\": [{\"content\": \"…\", \"kind\": \"prefer\" | \"pitfall\" | \"fact\", \"audience\": \"assistant\" | \"worker\", \"scope\": \"project\" | \"user\"}]}
没有值得记的就回 {\"memories\": []}。";

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max).collect();
    out.push_str("…（已截断）");
    out
}

/// 拼给副模型的用户消息。
pub fn prompt(user_text: &str, reply: &str, existing: &str) -> String {
    let correction = if is_correction(user_text) {
        "\n\n（这一句像是在纠正助手：先分清是针对这一次的结果，还是以后都要这样。）"
    } else {
        ""
    };
    format!(
        "## 已有记忆\n\n{}\n\n## 用户这一轮说的\n\n{}{}\n\n## 助手的回答\n\n{}",
        if existing.trim().is_empty() {
            "（没有）".to_string()
        } else {
            clip(existing, MAX_EXISTING_CHARS)
        },
        clip(user_text, MAX_USER_CHARS),
        correction,
        if reply.is_empty() {
            "（没有正文）".to_string()
        } else {
            clip(reply, MAX_REPLY_CHARS)
        },
    )
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Raw {
    memories: Vec<RawItem>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawItem {
    content: String,
    kind: String,
    audience: String,
    scope: String,
}

/// 解析副模型的回答，并把说不通的条目丢掉。
///
/// 模型给的 kind/scope 不认识时按最保守的落点处理（项目事实）：那是影响范围最小的地方。
pub fn parse(text: &str) -> Result<Vec<MemoryCandidate>, String> {
    let start = text.find('{').ok_or("回答里没有 JSON 对象")?;
    let end = text.rfind('}').ok_or("回答里的 JSON 不完整")?;
    if end < start {
        return Err("回答里的 JSON 不完整".into());
    }
    let raw: Raw = serde_json::from_str(&text[start..=end])
        .map_err(|e| format!("回答不是合法的 JSON：{e}"))?;
    let mut out: Vec<MemoryCandidate> = Vec::new();
    for item in raw.memories {
        let content = item
            .content
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if content.is_empty() || out.iter().any(|c| c.content == content) {
            continue;
        }
        let kind = match item.kind.trim() {
            "pitfall" | "pitfalls" | "trap" | "lesson" => "pitfall",
            "fact" | "facts" | "project" | "convention" | "env" => "fact",
            _ => "prefer",
        };
        // 坑与事实是项目知识，只在那个项目里生效、只该带给干活的工单；偏好按模型
        // 的判断，没说时按 worker 收（多带一层，比悄悄失效强）。
        let (audience, scope) = match kind {
            "pitfall" | "fact" => ("worker", "project"),
            _ => match item.audience.trim() {
                "assistant" | "chat" => ("assistant", item.scope.trim()),
                _ => ("worker", item.scope.trim()),
            },
        };
        let scope = match (kind, scope) {
            ("pitfall" | "fact", _) => "project",
            (_, "user" | "global") => "user",
            _ => "project",
        };
        out.push(MemoryCandidate {
            content,
            kind: kind.into(),
            audience: audience.into(),
            scope: scope.into(),
        });
        if out.len() >= MAX_CANDIDATES {
            break;
        }
    }
    Ok(out)
}

/// 问一次副模型，拿回候选。`existing` 是当前生效的记忆全文（拿来去重）。
///
/// `turn` 是这次建议**针对哪一轮用户输入**。抓包面板按轮分组，不带的话它会落在
/// 第 0 轮 —— 会话跑到第 7 轮时，列表里凭空多出一条「第 0 轮」的请求，还把那一组
/// 拆成两段（分组按「同轮连续」切）。
pub async fn suggest(
    provider: &dyn LlmProvider,
    model: &ModelInfo,
    session_id: &str,
    turn: u32,
    user_text: &str,
    reply: &str,
    existing: &str,
) -> Result<Vec<MemoryCandidate>, String> {
    let mut wire = WireRequest::new(model.api_name.clone());
    wire.system = vec![Block::text(SYSTEM)];
    wire.messages = vec![WireMessage::user_text(prompt(user_text, reply, existing))];
    wire.max_tokens = Some(MAX_TOKENS.min(model.max_output_tokens.max(1)));
    // 带上会话 id：网关靠它把这次请求归进同一条对话。
    wire.meta = RequestMeta {
        session_id: Some(session_id.to_string()),
        turn,
        round: 0,
        // 与主对话同用途：它确实是「一轮对话的附带调用」，而且 `RequestPurpose`
        // 没有更贴切的变体（见 llm_adapt_core 的枚举）。
        purpose: RequestPurpose::MainTurn,
        ..Default::default()
    };
    let req = ChatRequest {
        protocol: None,
        wire,
    };
    let mut stream = provider.stream(req).await.map_err(|e| e.to_string())?;
    let mut text = String::new();
    while let Some(ev) = stream.next().await {
        if let StreamChunk::TextDelta { text: t, .. } = ev.map_err(|e| e.to_string())? {
            text.push_str(&t);
        }
    }
    parse(&text)
}

/// 把用户确认过的一条写进长期记忆（`assistant.json`，所有会话共用同一份）。
///
/// 以前这里写 `cwd/CARTER.md`：那是另一套存储，只进普通会话，助理与工单看不到。
/// 用户在建议条上点「记住」，最直觉的预期是「以后你说过的地方都按这个来」，而不是
/// 「只记进这个仓库的一个 markdown 文件」。
pub fn accept(store: &AssistantStore, cwd: &Path, c: &MemoryCandidate) -> Result<String, String> {
    let kind = memory::Kind::parse(&c.kind).ok_or_else(|| format!("未知的记忆类别：{}", c.kind))?;
    let audience = memory::Audience::parse(&c.audience).unwrap_or_default();
    let project = match c.scope.trim() {
        "user" | "global" => None,
        _ => Some(memory::project_key(cwd)),
    };
    let now = crate::protocol::now_ms();
    let m = memory::Memory {
        id: format!("mem_{now}_c"),
        text: c.content.trim().to_string(),
        source: format!("{} · 对话里确认的", memory::day_of(now)),
        kind,
        audience,
        project,
        confidence: 100,
        evidence: Vec::new(),
        created_at: now,
        updated_at: now,
    };
    let written = store.with(|s| memory::remember(&mut s.memories, m))?;
    if written {
        Ok("已记住，以后的对话和工单都会按它来".into())
    } else {
        Ok("这条已经记过了".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_long_term_phrasing_triggers() {
        assert!(worth_checking("以后提交信息都用中文"));
        assert!(worth_checking("别再给我建新分支了"));
        assert!(worth_checking("我习惯用 bun"));
        assert!(worth_checking("From now on use tabs"));
        assert!(!worth_checking("帮我修一下这个 bug"));
        // 纠正也要触发：它最能说明用户的真实习惯，交给副模型分清是不是「以后都这样」。
        assert!(worth_checking("不对，是另一个文件"));
    }

    #[test]
    fn detects_save_memory_in_turn() {
        let used = vec![WireMessage::new(
            Role::Assistant,
            vec![Block::ToolUse {
                id: "1".into(),
                name: "save_memory".into(),
                input: json!({}),
                cache: None,
            }],
        )];
        assert!(saved_in(&used));
        let other = vec![WireMessage::new(Role::Assistant, vec![Block::text("好的")])];
        assert!(!saved_in(&other));
    }

    #[test]
    fn parse_normalizes_and_caps() {
        let text = r#"好的：{"memories":[
            {"content":"提交信息用中文","kind":"prefer","audience":"worker","scope":"user"},
            {"content":"  提交信息用中文 ","kind":"prefer","scope":"user"},
            {"content":"我是后端","kind":"prefer","audience":"assistant","scope":"user"},
            {"content":"这个仓库别用 npm","kind":"pitfall","scope":"user"},
            {"content":"测试用 nextest","kind":"fact","scope":"user"},
            {"content":"第四条","kind":"weird","scope":"weird"}
        ]}"#;
        let out = parse(text).unwrap();
        assert_eq!(out.len(), 3, "去重后再截到 3 条：{out:?}");
        assert_eq!(
            (out[0].kind.as_str(), out[0].scope.as_str()),
            ("prefer", "user")
        );
        assert_eq!(
            (out[1].kind.as_str(), out[1].audience.as_str()),
            ("prefer", "assistant")
        );
        // 坑与事实是项目知识：不管模型怎么写，一律落到 worker + project。
        assert_eq!(
            (
                out[2].kind.as_str(),
                out[2].audience.as_str(),
                out[2].scope.as_str()
            ),
            ("pitfall", "worker", "project")
        );
    }

    #[test]
    fn parse_empty_and_garbage() {
        assert!(parse(r#"{"memories":[]}"#).unwrap().is_empty());
        assert!(parse("没有").is_err());
    }

    /// 纠正也要能触发：用户事后说「不对 / 我说过」的时候，最能看出他的习惯。
    #[test]
    fn corrections_are_worth_checking() {
        assert!(is_correction("不对，你应该先跑测试"));
        assert!(is_correction("我说过多少遍了，别自动建分支"));
        assert!(worth_checking("不对，是另一个文件"));
        assert!(worth_checking("谁让你改这个的"));
        assert!(&prompt("我说过别用 npm", "", "").contains("像是在纠正"));
        assert!(!prompt("帮我看看这个", "", "").contains("像是在纠正"));
    }

    /// 用户确认后落进 `assistant.json` 的统一记忆：项目范围带 cwd，全局的不带。
    #[test]
    fn accept_writes_into_the_shared_memory_store() {
        let dir =
            std::env::temp_dir().join(format!("carter-app-memsug-{}", crate::protocol::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = AssistantStore::open(dir.join("assistant.json"));
        let c = MemoryCandidate {
            content: "这个项目用 bun 不用 npm".into(),
            kind: "fact".into(),
            audience: "worker".into(),
            scope: "project".into(),
        };
        accept(&store, &dir, &c).unwrap();
        let mem = store.read(|s| s.memories.clone());
        assert_eq!(mem.len(), 1);
        assert_eq!(mem[0].kind, memory::Kind::Fact);
        assert!(mem[0].applies_to(&dir.to_string_lossy()));
        // 同一条再来一次不重复写。
        accept(&store, &dir, &c).unwrap();
        assert_eq!(store.read(|s| s.memories.len()), 1);

        let global = MemoryCandidate {
            content: "回答简短点".into(),
            kind: "prefer".into(),
            audience: "assistant".into(),
            scope: "user".into(),
        };
        accept(&store, &dir, &global).unwrap();
        assert!(store.read(|s| s.memories[1].project.is_none()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
