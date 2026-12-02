//! `save_memory` 的应用版：写进统一的长期记忆（`assistant.json`）。
//!
//! carter 自带的那个写 `CARTER.md` / `facts.md` / `profile.md`，在命令行下没问题；
//! 桌面里它是**第二套记忆**：主对话写进去，助理与工单读不到，用户也只能去仓库里翻文件。
//! 换成这一份之后，模型自己「顺手记一笔」、建议条上确认、助理对话里的 `assistant_memory`、
//! 工单复盘，四条路都落到同一张表，注入也只剩一个口子（见 `assistant/memory.rs`）。
//!
//! `CARTER.md` / `AGENTS.md` 仍然是**人写的项目文档**，由 carter 照常注入 —— 那不属于
//! 「学到的东西」，不该由模型自动改写。

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Value, json};

use carter::tools::{Tool, ToolResult};

use crate::assistant::{AssistantStore, memory};

pub struct RememberTool {
    store: Arc<AssistantStore>,
    /// 会话的工作目录：`scope=project` 时记到它名下。
    cwd: PathBuf,
}

impl RememberTool {
    pub fn new(store: Arc<AssistantStore>, cwd: PathBuf) -> Self {
        Self { store, cwd }
    }
}

const DESCRIPTION: &str = "\
把值得跨会话记住的信息写进持久记忆。这份记忆由所有会话共用（主对话、助理对话、派出去的工单），\
按项目过滤后每轮都会出现在系统提示里。

出现下面任一情况就应该调用（不必等用户说「记住」）：
- 用户纠正了你的做法，或者说了「以后」「别再」「每次都」「记住」「我习惯」之类的话
- 用户透露了自己的身份、角色、偏好、沟通习惯 → kind=profile
- 你试错后才搞清楚的构建 / 测试 / 运行命令、环境坑、项目约定 → kind=facts, scope=project
- 某条路走不通、下次怎么绕开 → kind=pitfall, scope=project
- 本机通用的环境事实（代理、包管理器偏好、工具路径）→ kind=facts, scope=user

不要记：一次性的任务细节、从代码或 git 历史里直接看得到的东西、密钥凭据。
内容写成一句能独立看懂的话，带上「为什么」更好。一次一条；记完在回复里用一句话告诉用户记了什么。";

#[async_trait::async_trait]
impl Tool for RememberTool {
    fn name(&self) -> &str {
        "save_memory"
    }

    fn description(&self) -> &str {
        DESCRIPTION
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "content": {
                    "type": "string",
                    "description": "要记住的内容：一句能脱离上下文看懂的话"
                },
                "kind": {
                    "type": "string",
                    "enum": ["facts", "profile", "pitfall"],
                    "description": "facts（默认）= 项目或环境事实；profile = 用户本人的身份与偏好（总是用户级）；\
                                    pitfall = 踩过的坑与下次怎么绕开（项目级，工单也读得到）"
                },
                "scope": {
                    "type": "string",
                    "enum": ["project", "user"],
                    "description": "仅 kind=facts 时生效：project（默认）= 只在当前项目里注入；\
                                    user = 跨项目。profile 恒为用户级，pitfall 恒为项目级"
                }
            },
            "required": ["content"]
        })
    }

    async fn execute(&self, args: Value) -> ToolResult {
        // `fact` 是旧版参数名。
        let content = args
            .get("content")
            .and_then(Value::as_str)
            .or_else(|| args.get("fact").and_then(Value::as_str))
            .map(str::trim)
            .unwrap_or("");
        if content.is_empty() {
            return ToolResult::err("save_memory: 缺少 content");
        }
        let (kind, audience, force_scope) = match args
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("facts")
            .trim()
            .to_lowercase()
            .as_str()
        {
            "profile" | "prefer" => (
                memory::Kind::Prefer,
                memory::Audience::Assistant,
                Some("user"),
            ),
            "pitfall" => (
                memory::Kind::Pitfall,
                memory::Audience::Worker,
                Some("project"),
            ),
            _ => (memory::Kind::Fact, memory::Audience::Worker, None),
        };
        let scope = force_scope
            .or_else(|| args.get("scope").and_then(Value::as_str))
            .unwrap_or("project");
        let project = match scope.trim() {
            "user" | "global" => None,
            _ => Some(memory::project_key(&self.cwd)),
        };
        let now = crate::protocol::now_ms();
        let m = memory::Memory {
            id: format!("mem_{now}_t"),
            text: content.to_string(),
            source: format!("{} · 对话里记下的", memory::day_of(now)),
            kind,
            audience,
            project: project.clone(),
            confidence: 100,
            evidence: Vec::new(),
            created_at: now,
            updated_at: now,
        };
        let written = match self.store.with(|s| memory::remember(&mut s.memories, m)) {
            Ok(v) => v,
            Err(e) => return ToolResult::err(format!("save_memory: 写盘失败：{e}")),
        };
        if !written {
            return ToolResult::ok("这条记忆已经有了，不用重复记。");
        }
        let place = match project {
            None => "所有项目".to_string(),
            Some(p) => format!("项目 {}", p),
        };
        ToolResult::ok(format!(
            "已记住（{}，{}）：{}",
            kind.label(),
            place,
            content
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(tag: &str) -> (Arc<AssistantStore>, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "carter-remember-{tag}-{}-{}",
            std::process::id(),
            crate::protocol::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        (AssistantStore::open(dir.join("assistant.json")), dir)
    }

    #[tokio::test]
    async fn facts_go_to_the_project_and_profile_goes_global() {
        let (store, dir) = temp_store("facts");
        let tool = RememberTool::new(store.clone(), dir.clone());

        let r = tool
            .execute(json!({"content": "跑测试前先 bun install", "kind": "facts"}))
            .await;
        assert!(r.ok, "{r:?}");
        let mem = store.read(|s| s.memories.clone());
        assert_eq!(mem.len(), 1);
        assert_eq!(mem[0].kind, memory::Kind::Fact);
        assert_eq!(
            mem[0].project.as_deref(),
            Some(memory::project_key(&dir).as_str())
        );

        let r = tool
            .execute(json!({"content": "回答简短点", "kind": "profile"}))
            .await;
        assert!(r.ok, "{r:?}");
        let mem = store.read(|s| s.memories.clone());
        assert!(
            mem.iter()
                .any(|m| m.kind == memory::Kind::Prefer && m.project.is_none())
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_pitfall_is_always_project_scoped_and_dedupes() {
        let (store, dir) = temp_store("pitfall");
        let tool = RememberTool::new(store.clone(), dir.clone());
        let args = json!({"content": "NSIS 下载哈希偶发不匹配，重试即可", "kind": "pitfall", "scope": "user"});
        assert!(tool.execute(args.clone()).await.ok);
        assert!(tool.execute(args).await.ok);
        let mem = store.read(|s| s.memories.clone());
        assert_eq!(mem.len(), 1, "同一条不重复写");
        assert_eq!(mem[0].kind, memory::Kind::Pitfall);
        assert!(mem[0].project.is_some(), "坑恒为项目级，scope 参数覆盖不了");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
