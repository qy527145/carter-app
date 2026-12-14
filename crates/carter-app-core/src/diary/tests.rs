use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use super::distill::{self, Line};
use super::pending::{self, Record};

fn tmp() -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "carter-diary-{}-{}-{n}",
        std::process::id(),
        crate::protocol::now_ms()
    ))
}

fn rec(day: &str, ts: u64, turn: u32, user: &str) -> Record {
    Record {
        session: format!("s{turn}"),
        ticket: None,
        project: "carter-app".into(),
        day: day.into(),
        ts,
        turn,
        user: user.into(),
        reply: "好的".into(),
        corrections: Vec::new(),
    }
}

#[test]
fn only_days_that_have_passed_are_due() {
    let dir = tmp();
    pending::append(&dir, &rec("2026-12-12", 0, 1, "决定用 A 方案")).unwrap();
    pending::append(&dir, &rec("2026-12-13", 0, 2, "改成了 B 方案")).unwrap();
    pending::append(&dir, &rec("2026-12-14", 0, 3, "今天还在聊")).unwrap();
    assert_eq!(
        pending::due_days(&dir, "2026-12-14"),
        vec!["2026-12-12".to_string(), "2026-12-13".to_string()]
    );
    // 今天不切；跨到第二天才轮到它。
    assert_eq!(
        pending::due_days(&dir, "2026-12-15"),
        vec![
            "2026-12-12".to_string(),
            "2026-12-13".to_string(),
            "2026-12-14".to_string()
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn empty_records_are_not_stored() {
    let dir = tmp();
    let empty = Record {
        session: "s".into(),
        ticket: None,
        project: String::new(),
        day: "2026-12-14".into(),
        ts: 0,
        turn: 1,
        user: "   ".into(),
        reply: String::new(),
        corrections: Vec::new(),
    };
    assert!(!empty.has_substance());
    pending::append(&dir, &empty).unwrap();
    assert!(pending::load(&dir).is_empty());
    assert!(!dir.join("pending.jsonl").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_broken_line_does_not_discard_the_whole_file() {
    let dir = tmp();
    pending::append(&dir, &rec("2026-12-13", 0, 1, "用户说要重试")).unwrap();
    // 写一半断电留下的残行。
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(dir.join("pending.jsonl"))
        .unwrap();
    writeln!(f, "{{\"session\":\"x\"").unwrap();
    drop(f);
    pending::append(&dir, &rec("2026-12-13", 1, 2, "又一次")).unwrap();
    assert_eq!(pending::load(&dir).len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_line_without_a_valid_source_is_refused() {
    let answer = r#"{"lines":[
        {"text":"用户决定只做个人级记忆","src":0},
        {"text":"这条没有出处","src":9},
        {"text":"这条没填"},
        {"text":"用户决定只做个人级记忆","src":1},
        {"text":"用户定了按天写日记","src":1}
    ]}"#;
    let lines = distill::parse(answer, 2).unwrap();
    assert_eq!(
        lines,
        vec![
            Line {
                text: "用户决定只做个人级记忆".into(),
                src: 0
            },
            Line {
                text: "用户定了按天写日记".into(),
                src: 1
            },
        ]
    );
    assert!(distill::parse(r#"{"lines":[]}"#, 2).unwrap().is_empty());
    assert!(distill::parse("不是 JSON", 2).is_err());
}

#[test]
fn the_day_file_gets_a_header_and_an_anchor_per_line() {
    let dir = tmp();
    let records = vec![
        rec("2026-12-14", 1_000, 3, "先做个人级"),
        rec("2026-12-14", 2_000, 4, "按天写"),
    ];
    let lines = vec![
        Line {
            text: "用户决定先只做个人级记忆".into(),
            src: 0,
        },
        Line {
            text: "用户定了日记按天写".into(),
            src: 1,
        },
    ];
    assert_eq!(
        distill::append_lines(&dir, "2026-12-14", &records, &lines).unwrap(),
        2
    );
    let body = std::fs::read_to_string(dir.join("2026-12-14.md")).unwrap();
    assert!(body.starts_with("# 2026-12-14\n\n"));
    assert!(body.contains("[carter-app] 用户决定先只做个人级记忆 ^s:s3#3"));
    assert!(body.contains("^s:s4#4"));
    // 同样的内容再写一次不会重复。
    assert_eq!(
        distill::append_lines(&dir, "2026-12-14", &records, &lines).unwrap(),
        0
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_empty_day_leaves_no_file() {
    let dir = tmp();
    let records = vec![rec("2026-12-14", 1_000, 1, "hi")];
    assert_eq!(
        distill::append_lines(&dir, "2026-12-14", &records, &[]).unwrap(),
        0
    );
    assert!(!dir.join("2026-12-14.md").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_prompt_prints_the_absolute_index_and_the_correction() {
    let mut r = rec("2026-12-14", 0, 7, "不对，别自动建分支");
    r.corrections.push("用户要求别再自动建分支".into());
    let p = distill::prompt("2026-12-14", &[r], 5);
    assert!(p.contains("### 5 · "));
    assert!(p.contains("用户：不对，别自动建分支"));
    assert!(p.contains("纠正候选：用户要求别再自动建分支"));
}
