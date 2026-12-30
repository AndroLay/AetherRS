//! Bounded dismissed-key store used by the notification center. Pure data logic only.
//! Run with `cargo test --test notif_dismiss`.
use aether_rs::shell::notifications::DismissedKeys;

#[test]
fn remembers_inserted_keys() {
    let mut d = DismissedKeys::default();
    d.insert("a".to_string());
    assert!(d.contains("a"));
    assert!(!d.contains("b"));
}

#[test]
fn ignores_empty_and_duplicate_keys() {
    let mut d = DismissedKeys::default();
    d.insert(String::new());
    d.insert("k".to_string());
    d.insert("k".to_string());
    assert_eq!(d.snapshot().len(), 1);
    assert!(!d.contains(""));
}

#[test]
fn drops_oldest_first_when_full() {
    let mut d = DismissedKeys::default();
    for i in 0..600 {
        d.insert(format!("key{i}"));
    }
    let snap = d.snapshot();
    assert_eq!(snap.len(), 512);
    assert!(!d.contains("key0"), "oldest entry must be evicted");
    assert!(!d.contains("key87"), "entries before the window must be evicted");
    assert!(d.contains("key88"), "oldest surviving entry");
    assert!(d.contains("key599"), "newest entry must be kept");
}

#[test]
fn reinserting_does_not_evict() {
    let mut d = DismissedKeys::default();
    for i in 0..512 {
        d.insert(format!("key{i}"));
    }
    d.insert("key5".to_string());
    assert_eq!(d.snapshot().len(), 512);
    assert!(d.contains("key0"));
}
