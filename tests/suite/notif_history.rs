//! Notification history file: encode/parse round trip, caps, damaged input and the atomic write
//! into a fresh temp folder. Run with `cargo test --test notif_history`.
use aether_rs::shell::notifications::{history_encode, history_parse, NotifRecord};
use std::path::PathBuf;

fn rec(i: u32, body: &str) -> NotifRecord {
    NotifRecord {
        id: 0,
        win_id: i,
        app: format!("App {i}"),
        source: "Toast".into(),
        title: format!("Title {i}"),
        body: body.into(),
        aumid: "Some.App!Id".into(),
        key: format!("key-{i}"),
        time: "12:34".into(),
        tick_ms: 1000 + i as u64,
        nl_source: i % 2 == 0,
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aether-hist-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn round_trip_keeps_order_and_special_characters() {
    let mut r = rec(1, "line one\nline two\twith tab \\ backslash\r");
    r.title = "C:\\path\\file".into();
    let text = history_encode(&[r.clone(), rec(2, "b")], &["dk-1".to_string()]);
    let back = history_parse(&text);
    assert_eq!(back.records.len(), 2);
    assert_eq!(back.records[0].body, r.body);
    assert_eq!(back.records[0].title, r.title);
    assert_eq!(back.records[0].tick_ms, r.tick_ms);
    assert_eq!(back.records[0].nl_source, r.nl_source);
    assert_eq!(back.records[1].win_id, 2);
    assert_eq!(back.dismissed, vec!["dk-1".to_string()]);
}

#[test]
fn history_is_capped_at_fifty() {
    let recs: Vec<NotifRecord> = (0..60).map(|i| rec(i, "b")).collect();
    let back = history_parse(&history_encode(&recs, &[]));
    assert_eq!(back.records.len(), 50);
    assert_eq!(back.records[0].win_id, 0, "newest entries are kept first");
}

#[test]
fn long_bodies_are_cut_on_save() {
    let long = "x".repeat(5000);
    let text = history_encode(&[rec(1, &long)], &[]);
    let back = history_parse(&text);
    assert!(back.records[0].body.chars().count() <= 403);
    assert!(back.records[0].body.ends_with("..."));
}

#[test]
fn damaged_input_is_tolerated() {
    assert!(history_parse("").records.is_empty());
    assert!(history_parse("not a history file\nH\t1\t2\t0\t1\t2\t3\t4\t5\t6\t7\n").records.is_empty());
    let good = history_encode(&[rec(7, "ok")], &[]);
    let mixed = format!("{good}H\tbad\t1\n\u{0}\u{1}junk\nH\tx\ty\t0\t1\t2\t3\t4\t5\t6\t7\n");
    let back = history_parse(&mixed);
    assert_eq!(back.records.len(), 1);
    assert_eq!(back.records[0].win_id, 7);
    // Truncated last line (crash mid-write) is skipped, earlier records survive.
    let cut = &good[..good.rfind('\t').unwrap()];
    assert!(history_parse(cut).records.is_empty());
}

#[test]
fn atomic_write_replaces_file_and_leaves_no_temp() {
    let dir = temp_dir("write");
    let path = dir.join("notif_history.txt");
    aether_core::save::write(&path, history_encode(&[rec(1, "first")], &[]).as_bytes()).unwrap();
    aether_core::save::write(&path, history_encode(&[rec(2, "second")], &["k".into()]).as_bytes()).unwrap();
    let back = history_parse(&std::fs::read_to_string(&path).unwrap());
    assert_eq!(back.records.len(), 1);
    assert_eq!(back.records[0].body, "second");
    assert_eq!(back.dismissed, vec!["k".to_string()]);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}
