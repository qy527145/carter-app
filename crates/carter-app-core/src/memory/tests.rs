use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;

fn tmp() -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "carter-memory-{}-{}-{n}",
        std::process::id(),
        crate::protocol::now_ms()
    ))
}

/// 一篇有标题、有正文的文章。
fn doc(title: &str, body: &str) -> String {
    format!("# {title}\n\n{body}\n")
}

#[test]
fn documents_are_listed_per_domain_with_titles_and_sizes() {
    let root = tmp();
    write_doc_at(
        &root,
        "preferences",
        "提交与测试.md",
        &doc("提交与测试", "测试先跑 bun run check。"),
    )
    .unwrap();
    write_doc_at(
        &root,
        "preferences",
        "对外沟通.md",
        &doc("对外沟通", "对外消息结论先行。"),
    )
    .unwrap();
    let rows = list_at(&root);
    assert_eq!(rows.len(), DOMAINS.len(), "四个领域一个不少");
    let prefs = rows.iter().find(|r| r.dir == "preferences").unwrap();
    assert_eq!(prefs.docs.len(), 2);
    assert_eq!(prefs.docs[0].title, "对外沟通", "按文件名排");
    assert_eq!(prefs.docs[0].file, "对外沟通.md");
    assert!(prefs.docs[0].preview.contains("结论先行"));
    assert!(prefs.chars > 0);
    for r in rows.iter().filter(|r| r.dir != "preferences") {
        assert!(r.docs.is_empty(), "{} 不该有内容", r.dir);
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_file_name_cannot_escape_its_domain() {
    let root = tmp();
    write_doc_at(&root, "preferences", "a.md", "# A\n\n正文\n").unwrap();
    assert!(read_doc_at(&root, "preferences", "a.md").is_ok());
    // 路径穿越、隐藏文件、非 md 一律拒绝。
    assert!(read_doc_at(&root, "preferences", "../preferences/a.md").is_err());
    assert!(read_doc_at(&root, "preferences", "../../etc/passwd").is_err());
    assert!(read_doc_at(&root, "preferences", ".hidden.md").is_err());
    assert!(read_doc_at(&root, "preferences", "a.txt").is_err());
    assert!(read_doc_at(&root, "nope", "a.md").is_err());
    assert!(write_doc_at(&root, "preferences", "x/y.md", "x").is_err());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_old_flat_files_move_into_their_domain_folders() {
    let root = tmp();
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("preferences.md"),
        "# 偏好\n\n- 回复用中文。 ^m:m1\n",
    )
    .unwrap();
    std::fs::write(
        root.join("work.md"),
        "# 手头的事\n\n- [carter-app] 在做日记。 ^s:a#1\n",
    )
    .unwrap();
    migrate_layout_at(&root);
    assert!(!root.join("preferences.md").exists(), "旧文件应当搬走");
    let moved = read_doc_at(&root, "preferences", "旧记忆.md").unwrap();
    assert!(moved.starts_with("# 旧记忆"));
    assert!(moved.contains("回复用中文。 ^m:m1"));
    let work = read_doc_at(&root, "work", "旧记忆.md").unwrap();
    assert!(work.contains("在做日记"));
    // 再跑一次什么都不做（旧文件已经不在）。
    migrate_layout_at(&root);
    assert!(read_doc_at(&root, "preferences", "旧记忆.md").is_ok());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn chat_sees_all_four_domains_and_a_ticket_skips_the_profile() {
    let root = tmp();
    write_doc_at(
        &root,
        "profile",
        "身份.md",
        &doc("身份", "后端出身，做桌面端。"),
    )
    .unwrap();
    write_doc_at(
        &root,
        "preferences",
        "提交.md",
        &doc("提交", "提交信息用中文。"),
    )
    .unwrap();
    let chat = inject_at(&root, Surface::Chat);
    assert!(chat.starts_with("## 记住的事"));
    assert!(chat.contains("### 画像"));
    assert!(chat.contains("#### 身份"));
    assert!(chat.contains("后端出身"));
    assert!(chat.contains("### 偏好"));
    assert!(chat.contains("提交信息用中文"));
    let ticket = inject_at(&root, Surface::Ticket);
    assert!(!ticket.contains("后端出身"), "工单不带个人画像");
    assert!(ticket.contains("提交信息用中文"));
    assert!(ticket.contains("#### 提交"), "小组标题要带上");
    // 空目录不给空标题。
    let empty = tmp();
    assert!(inject_at(&empty, Surface::Chat).is_empty());
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&empty);
}

#[test]
fn the_injection_stops_at_the_budget_without_cutting_a_line() {
    let root = tmp();
    let mut body = String::from("# 很长的偏好\n\n");
    for i in 0..80 {
        body.push_str(&format!(
            "{i:02}{}{{END}}\n\n",
            "一条挺长的结论。".repeat(8)
        ));
    }
    write_doc_at(&root, "preferences", "长文.md", &body).unwrap();
    let text = inject_at(&root, Surface::Chat);
    assert!(
        text.chars().count() <= INJECT_BUDGET + 400,
        "预算之外只允许标题"
    );
    for line in text
        .lines()
        .filter(|l| l.chars().next().is_some_and(|c| c.is_ascii_digit()))
    {
        assert!(line.contains("{END}"), "行被截断了：{line}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// 预算按领域均分：画像写得很长时，后面的偏好不能整段消失。
#[test]
fn a_long_profile_does_not_starve_the_other_domains() {
    let root = tmp();
    let mut profile = String::from("# 画像\n\n");
    for i in 0..30 {
        profile.push_str(&format!("第{i}段画像。{}\n\n", "反复的细节。".repeat(20)));
    }
    write_doc_at(&root, "profile", "画像.md", &profile).unwrap();
    write_doc_at(
        &root,
        "preferences",
        "提交.md",
        &doc("提交", "提交信息用中文。"),
    )
    .unwrap();
    let text = inject_at(&root, Surface::Chat);
    assert!(text.contains("提交信息用中文"), "偏好被画像挤没了");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_state_round_trips() {
    let root = tmp();
    assert_eq!(load_state_at(&root).last_day, "");
    save_state_at(
        &root,
        &State {
            last_day: "2026-12-14".into(),
        },
    )
    .unwrap();
    assert_eq!(load_state_at(&root).last_day, "2026-12-14");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn mentions_finds_text_anywhere_in_the_archive() {
    let root = tmp();
    write_doc_at(
        &root,
        "work",
        "carter-app.md",
        &doc("carter-app", "在改记忆的整理器。"),
    )
    .unwrap();
    assert!(mentions_at(&root, "记忆的整理器"));
    assert!(!mentions_at(&root, "不存在的事"));
    assert!(!mentions_at(&root, "   "), "空串不该命中一切");
    let _ = std::fs::remove_dir_all(&root);
}
