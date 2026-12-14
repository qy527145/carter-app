use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use super::consolidate;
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

#[test]
fn a_fact_without_an_anchor_is_refused() {
    assert_eq!(
        clean_line("- 回复一律用中文。 ^s:abc#3"),
        Some("回复一律用中文。 ^s:abc#3".into())
    );
    assert_eq!(clean_line("回复一律用中文。"), None, "没有出处不能进档案");
    assert_eq!(
        clean_line("- 迁移来的旧条目 ^m:mem_1"),
        Some("迁移来的旧条目 ^m:mem_1".into())
    );
    // 太长的一行不要：档案一行只说一件事。
    let long = format!("{} ^s:a#1", "很长的句子".repeat(40));
    assert_eq!(clean_line(&long), None);
    assert_eq!(clean_line("   "), None);
}

#[test]
fn the_model_cannot_write_files_outside_the_four_domains() {
    let answer = r#"{
      "files": {
        "preferences.md": ["回复用中文。 ^s:a#1", "回复用中文。 ^s:b#2", "这条没出处"],
        "../evil.md": ["不该被收 ^s:a#1"],
        "profile.md": ["后端出身，前端不熟。 ^s:a#3"]
      }
    }"#;
    let (files, dropped) = consolidate::parse(answer).unwrap();
    assert_eq!(files.len(), 2, "只认已知的领域文件");
    assert!(!files.contains_key("../evil.md"));
    assert_eq!(
        files["preferences.md"],
        vec!["回复用中文。 ^s:a#1".to_string()],
        "同一件事换个锚点也只留一条"
    );
    assert_eq!(
        files["profile.md"],
        vec!["后端出身，前端不熟。 ^s:a#3".to_string()]
    );
    assert_eq!(dropped, 3, "重复、没出处、越界各一条");
}

#[test]
fn only_days_after_the_last_run_are_read_in_order() {
    let days = vec![
        "2026-12-15".to_string(),
        "2026-12-14".to_string(),
        "2026-12-10".to_string(),
        "2026-12-09".to_string(),
    ];
    assert_eq!(
        consolidate::days_since_in(days.clone(), "2026-12-10"),
        vec!["2026-12-14".to_string(), "2026-12-15".to_string()]
    );
    assert!(consolidate::days_since_in(days, "2026-12-15").is_empty());
}

#[test]
fn writing_a_file_keeps_a_backup_and_skips_unchanged_writes() {
    let root = tmp();
    let one = vec!["回复用中文。 ^s:a#1".to_string()];
    assert_eq!(write_file_at(&root, "preferences.md", &one).unwrap(), 1);
    assert_eq!(
        read_file_at(&root, "preferences.md").unwrap(),
        "# 偏好\n\n- 回复用中文。 ^s:a#1\n"
    );
    // 内容没变：不写、不备份。
    assert_eq!(write_file_at(&root, "preferences.md", &one).unwrap(), 1);
    assert!(!root.join(".versions").exists());
    // 内容变了：先留旧版。
    let two = vec!["回复用中文，先给结论。 ^s:a#1".to_string()];
    write_file_at(&root, "preferences.md", &two).unwrap();
    assert_eq!(
        std::fs::read_dir(root.join(".versions")).unwrap().count(),
        1
    );
    // 不认识的文件名写不出去。
    assert!(write_file_at(&root, "secrets.md", &one).is_err());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_list_shows_all_four_domains_even_when_empty() {
    let root = tmp();
    let rows = list_at(&root);
    assert_eq!(rows.len(), DOMAINS.len());
    assert!(rows.iter().all(|r| r.lines == 0));
    write_file_at(&root, "work.md", &["[carter-app] 在做日记。 ^s:a#7".into()]).unwrap();
    let rows = list_at(&root);
    let work = rows.iter().find(|r| r.file == "work.md").unwrap();
    assert_eq!(work.lines, 1);
    assert!(work.preview.contains("carter-app"));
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
