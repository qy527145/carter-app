//! 由任务生成看板。
//!
//! 手写看板 HTML（`board_new` / `board_update`）适合复盘、总结这类一次性页面；
//! 但「这张目标下现在有哪些活、卡在哪儿」是每天都会变的东西，靠人手一份 HTML
//! 必然过期。这里按任务状态生成一页看板，并在每次团队数据变化后自动刷新 ——
//! 页面上写着 `carter-auto`，人写的看板不会被碰。

use super::model::{Goal, Task, TaskStatus};

/// 「自动看板」的标记。有它才自动重写。
pub const AUTO_META: &str = "carter-auto";

/// 一张目标 + 它的任务 → 整页 HTML。
pub fn render(goal: &Goal, tasks: &[Task]) -> String {
    let mut columns: Vec<(&str, Vec<&Task>)> = vec![
        ("待办", Vec::new()),
        ("进行中", Vec::new()),
        ("受阻", Vec::new()),
        ("完成", Vec::new()),
    ];
    for task in tasks {
        // 不做的任务不占版面：它留在数据里是记录，不是现在的活。
        let idx = match task.status {
            TaskStatus::Todo => 0,
            TaskStatus::Doing => 1,
            TaskStatus::Blocked => 2,
            TaskStatus::Done => 3,
            TaskStatus::Dropped => continue,
        };
        columns[idx].1.push(task);
    }
    // 列内按 `order` 排，再按标题兜底 —— 生成的页面每次都要一样，git 才不会天天有噪声。
    for (_, list) in &mut columns {
        list.sort_by(|a, b| {
            a.order
                .total_cmp(&b.order)
                .then_with(|| a.title.cmp(&b.title))
        });
    }

    let mut body = String::new();
    for (title, list) in &columns {
        body.push_str(&format!(
            "<section class=\"col\"><h2>{} <span class=\"n\">{}</span></h2>",
            title,
            list.len()
        ));
        for task in list {
            let who = task
                .assignee
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(|s| format!("<span class=\"who\">{}</span>", escape(s)))
                .unwrap_or_default();
            body.push_str(&format!(
                "<article class=\"card\"><div class=\"t\">{}</div><div class=\"m\"><code>#{}</code>{}</div></article>",
                escape(&task.title),
                escape(&task.id),
                who
            ));
        }
        body.push_str("</section>");
    }

    format!(
        r#"<!doctype html>
<html lang="zh">
<head>
<meta charset="utf-8">
<title>{title}</title>
<meta name="carter-goal" content="{gid}">
<meta name="{auto}" content="1">
<style>
body{{font:14px/1.5 -apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif;margin:0;padding:24px;background:#faf9f7;color:#27251f}}
h1{{font-size:20px;margin:0 0 4px}}
.sub{{color:#8a857a;font-size:12px;margin-bottom:20px}}
.board{{display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:16px}}
.col h2{{font-size:13px;margin:0 0 8px;color:#5c574d}}
.n{{font-weight:400;color:#a19b8e}}
.card{{background:#fff;border:1px solid #e8e4db;border-radius:8px;padding:10px 12px;margin-bottom:8px}}
.t{{font-size:13px}}
.m{{margin-top:6px;display:flex;gap:8px;color:#a19b8e;font-size:11px}}
.who{{margin-left:auto}}
@media(max-width:720px){{.board{{grid-template-columns:1fr}}}}
</style>
</head>
<body>
<h1>{title}</h1>
<div class="sub">由任务自动生成 · {count} 个任务 · 改动任务后自动刷新</div>
<div class="board">{body}</div>
</body>
</html>
"#,
        title = escape(&goal.title),
        gid = escape(&goal.id),
        auto = AUTO_META,
        count = tasks
            .iter()
            .filter(|t| t.status != TaskStatus::Dropped)
            .count(),
        body = body
    )
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::model::Task;

    fn task(id: &str, title: &str, status: TaskStatus) -> Task {
        serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "kind": "task",
            "id": id,
            "goal_id": "g1",
            "title": title,
            "status": status,
        }))
        .unwrap()
    }

    fn goal(id: &str, title: &str) -> Goal {
        serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "kind": "goal",
            "id": id,
            "title": title,
        }))
        .unwrap()
    }

    #[test]
    fn tasks_land_in_the_column_matching_their_status() {
        let html = render(
            &goal("g1", "发布"),
            &[
                task("t1", "写文档", TaskStatus::Todo),
                task("t2", "改登录", TaskStatus::Doing),
                task("t3", "等审批", TaskStatus::Blocked),
                task("t4", "上线", TaskStatus::Done),
                task("t5", "不做了", TaskStatus::Dropped),
            ],
        );
        assert!(html.contains("待办 <span class=\"n\">1</span>"), "{html}");
        assert!(html.contains("进行中 <span class=\"n\">1</span>"));
        assert!(html.contains("受阻 <span class=\"n\">1</span>"));
        assert!(html.contains("完成 <span class=\"n\">1</span>"));
        assert!(!html.contains("不做了"), "放弃的任务不占版面");
        assert!(html.contains("由任务自动生成 · 4 个任务"));
    }

    /// 标题里的尖括号不能把页面结构咬坏 —— 任务标题是用户写的。
    #[test]
    fn titles_are_escaped() {
        let html = render(
            &goal("g1", "a < b"),
            &[task("t1", "<script>x</script>", TaskStatus::Todo)],
        );
        assert!(!html.contains("<script>x"));
        assert!(html.contains("&lt;script&gt;"));
    }
}
