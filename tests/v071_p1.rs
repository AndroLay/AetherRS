//! Integration & unit tests for AetherRS 0.7.1 P1 features:
//! - `B1` Advanced Copy Path (`CopyPathKind` / `format_path_as`)
//! - `B2` Batch Rename planner (`batch_rename_plan`)
//! - `B9` File Checksum (`aether_core::hash`)
//! - `C5` Privacy-safe diagnostic redaction (`aether_core::diag::redact_sensitive`)
//! - `E1`/`E3` Network diagnostic verdict formatting (`net_info::format_diag_verdict`)

use std::path::Path;

use aether_rs::aether_settings::model::net_info;
use aether_rs::files::extras::{format_path_as, CopyPathKind};
use aether_rs::files::ops::batch_rename_plan;

#[test]
fn b1_copy_path_formats_all_variants() {
    let p = Path::new(r"C:\Users\Dev\My Notes\report final.md");
    assert_eq!(format_path_as(p, CopyPathKind::Quoted), r#""C:\Users\Dev\My Notes\report final.md""#);
    assert_eq!(format_path_as(p, CopyPathKind::Unquoted), r"C:\Users\Dev\My Notes\report final.md");
    assert_eq!(format_path_as(p, CopyPathKind::FileName), "report final.md");
    assert_eq!(format_path_as(p, CopyPathKind::ParentDir), r"C:\Users\Dev\My Notes");
    assert_eq!(
        format_path_as(p, CopyPathKind::FileUri),
        "file:///C:/Users/Dev/My%20Notes/report%20final.md"
    );
    assert_eq!(
        format_path_as(p, CopyPathKind::WslPath),
        "/mnt/c/Users/Dev/My Notes/report final.md"
    );
}

#[test]
fn b2_batch_rename_patterns_and_collision_guard() {
    let files = vec![
        Path::new(r"C:\tmp\IMG_001.jpg").to_path_buf(),
        Path::new(r"C:\tmp\IMG_002.jpg").to_path_buf(),
    ];
    let numbered = batch_rename_plan(&files, "vacation_##").unwrap();
    assert_eq!(numbered[0].1, "vacation_01.jpg");
    assert_eq!(numbered[1].1, "vacation_02.jpg");

    let replaced = batch_rename_plan(&files, "s/IMG_/photo_/").unwrap();
    assert_eq!(replaced[0].1, "photo_001.jpg");
    assert_eq!(replaced[1].1, "photo_002.jpg");

    let lowered = batch_rename_plan(&files, "lower:").unwrap();
    assert_eq!(lowered[0].1, "img_001.jpg");

    let templated = batch_rename_plan(&files, "{name}_v{n}").unwrap();
    assert_eq!(templated[0].1, "IMG_001_v1.jpg");
    assert_eq!(templated[1].1, "IMG_002_v2.jpg");

    // Collision: find/replace mapping IMG_001.jpg -> IMG_002.jpg collides with IMG_002.jpg.
    let err = batch_rename_plan(&files, "s/001/002/").unwrap_err();
    assert!(err.to_ascii_lowercase().contains("duplicate") || err.to_ascii_lowercase().contains("collision"));

    // Invalid Windows filename character must be rejected.
    assert!(batch_rename_plan(&files, "bad:name#").is_err());
}

#[test]
fn b9_cng_hashing_matches_rfc_test_vectors() {
    let dir = std::env::temp_dir().join("aetherrs_v071_hash_test");
    let _ = std::fs::create_dir_all(&dir);
    let f = dir.join("abc.txt");
    std::fs::write(&f, b"abc").unwrap();

    let (sha256, sha1, md5) = aether_core::hash::hash_file_all(&f).unwrap();
    assert_eq!(std::fs::metadata(&f).unwrap().len(), 3);
    assert_eq!(sha256, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!(sha1, "a9993e364706816aba3e25717850c26c9cd0d89d");
    assert_eq!(md5, "900150983cd24fb0d6963f7d28e17f72");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn c5_diag_redaction_strips_secrets_and_profile() {
    let sample = "GET /api?client_secret=supersecret123&ok=1 Authorization: Bearer eyJhbGciOiJIUzI1NiJ9";
    let clean = aether_core::diag::redact_sensitive(sample);
    assert!(!clean.contains("supersecret123"));
    assert!(!clean.contains("eyJhbGciOiJIUzI1NiJ9"));
    assert!(clean.contains("<REDACTED>"));
    if let Ok(prof) = std::env::var("USERPROFILE") {
        let with_path = format!(r"Opened {prof}\Documents\secret.txt");
        let r = aether_core::diag::redact_sensitive(&with_path);
        assert!(!r.to_ascii_lowercase().contains(&prof.to_ascii_lowercase()));
        assert!(r.contains("<USERPROFILE>"));
    }
}

#[test]
fn e1_network_diag_verdict_covers_every_stage() {
    assert!(net_info::format_diag_verdict("Wi-Fi", "", "", "", false, false, false).contains("no IPv4"));
    assert!(net_info::format_diag_verdict("Wi-Fi", "169.254.12.34", "", "", false, false, false).contains("DHCP failed"));
    assert!(net_info::format_diag_verdict("Wi-Fi", "192.168.1.5", "192.168.1.1", "8.8.8.8", false, false, false).contains("Router/gateway"));
    assert!(net_info::format_diag_verdict("Wi-Fi", "192.168.1.5", "192.168.1.1", "8.8.8.8", true, false, false).contains("DNS lookup failed"));
    assert!(net_info::format_diag_verdict("Wi-Fi", "192.168.1.5", "192.168.1.1", "8.8.8.8", true, true, false).contains("timed out"));
    assert!(net_info::format_diag_verdict("Wi-Fi", "192.168.1.5", "192.168.1.1", "8.8.8.8", true, true, true).contains("Healthy"));
}
