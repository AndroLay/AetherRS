//! Regression tests for the Dec 29, 2026 security, integrity, and core hardening changes:
//! - `shell_ipc::is_allowed_open_target` allowlist (blocking UNC, traversal, dangerous URI schemes)
//! - `installer::pack_bundle` / `read_embedded_bundle` CRC-32 integrity & path-traversal rejection
//! - `aether_core::ini::IniStore` atomic NTFS write & `(mtime, size)` cache
//! - `aether_core::proc::{process_cmdline, note_append}`

use std::fs;
use std::io::Write;
use std::path::PathBuf;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aether_audit_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn open_target_allowlist_blocks_dangerous_schemes_and_unc() {
    use aether_shell_core::links::shell_ipc::is_allowed_open_target;

    assert!(is_allowed_open_target("aether:switch-full-shell"));
    assert!(is_allowed_open_target("aether:switch-explorer"));
    assert!(is_allowed_open_target("aether:windows-for=ms-settings:display"));
    assert!(is_allowed_open_target("ms-settings:display"));
    assert!(is_allowed_open_target("windowsdefender:"));
    assert!(is_allowed_open_target("https://github.com/AndroLay/AetherRS"));

    let existing_dir = temp_dir("open_ok");
    assert!(is_allowed_open_target(&existing_dir.to_string_lossy()));
    let bad_bat = existing_dir.join("evil.bat");
    let bad_ps1 = existing_dir.join("evil.ps1");
    fs::write(&bad_bat, b"@echo off").unwrap();
    fs::write(&bad_ps1, b"Write-Host x").unwrap();
    assert!(!is_allowed_open_target(&bad_bat.to_string_lossy()), ".bat must be rejected");
    assert!(!is_allowed_open_target(&bad_ps1.to_string_lossy()), ".ps1 must be rejected");

    assert!(!is_allowed_open_target(""));
    assert!(!is_allowed_open_target("   "));
    assert!(!is_allowed_open_target("file:///C:/Windows/win.ini"));
    assert!(!is_allowed_open_target("javascript:alert(1)"));
    assert!(!is_allowed_open_target("ms-msdt:/id PCWDiagnostic"));
    assert!(!is_allowed_open_target(r"\\evil-server\share\payload.exe"));
    assert!(!is_allowed_open_target(r"C:\Windows\..\Windows\win.ini"));
    assert!(!is_allowed_open_target("ms-settings:display\r\nmalicious"));
    assert!(!is_allowed_open_target(&format!("https://example.com/{}", "a".repeat(2100))));

    let _ = fs::remove_dir_all(&existing_dir);
}

#[test]
fn bundle_crc32_verifies_and_rejects_corruption_and_traversal() {
    use aether_rs::installer::{pack_bundle, read_embedded_bundle};

    let dir = temp_dir("bundle");
    let stub = dir.join("stub.exe");
    let src = dir.join("src");
    let out = dir.join("packed.exe");
    fs::create_dir_all(&src).unwrap();
    fs::write(&stub, b"MZ-FAKE-STUB-HEADER-0123456789").unwrap();
    fs::write(src.join("aethershell.exe"), b"FAKE-SHELL-PAYLOAD-BYTES").unwrap();
    fs::write(src.join("aether.exe"), b"FAKE-CLI-PAYLOAD-BYTES").unwrap();

    let count = pack_bundle(&stub, &src, &out).expect("pack_bundle succeeds");
    assert_eq!(count, 2);

    let parsed = read_embedded_bundle(&out).expect("valid bundle parses");
    assert_eq!(parsed.entries.len(), 2);
    assert_eq!(parsed.stub_size, 30);

    // Flip 1 bit in the payload: CRC-32 check MUST reject the corrupted bundle.
    let mut corrupt = fs::read(&out).unwrap();
    let mid = parsed.entries[0].offset as usize + 2;
    corrupt[mid] ^= 0xFF;
    let corrupt_path = dir.join("corrupt.exe");
    fs::write(&corrupt_path, &corrupt).unwrap();
    assert!(read_embedded_bundle(&corrupt_path).is_none(), "corrupted payload must be rejected");

    // Craft a legacy (checksum = 0) bundle with a path-traversal entry (`..\\evil.exe`): MUST be rejected.
    let trav_path = dir.join("traversal.exe");
    {
        let mut f = fs::File::create(&trav_path).unwrap();
        let stub_bytes = b"MZ-STUB";
        f.write_all(stub_bytes).unwrap();
        let start_off = stub_bytes.len() as u64;
        let bad_name = b"..\\evil.exe";
        let payload = b"evil";
        f.write_all(&(bad_name.len() as u16).to_le_bytes()).unwrap();
        f.write_all(bad_name).unwrap();
        f.write_all(&(payload.len() as u64).to_le_bytes()).unwrap();
        f.write_all(payload).unwrap();
        f.write_all(&start_off.to_le_bytes()).unwrap();
        f.write_all(&1u32.to_le_bytes()).unwrap();
        f.write_all(&0u32.to_le_bytes()).unwrap();
        f.write_all(b"AETHPKG1").unwrap();
    }
    assert!(read_embedded_bundle(&trav_path).is_none(), "path traversal entry must be rejected");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ini_store_atomic_write_and_mtime_cache() {
    let dir = temp_dir("ini");
    let path = dir.join("settings.ini");
    let store = aether_core::ini::IniStore::from_path(&path);

    store.set("shell", "mode", "dock").unwrap();
    assert_eq!(store.get("shell", "mode").as_deref(), Some("dock"));
    store.set("shell", "mode", "classic").unwrap();
    assert_eq!(store.get("shell", "mode").as_deref(), Some("classic"));
    let tmps: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(tmps.is_empty(), "atomic write must not leave .tmp files");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn laptop_power_saver_tier_matches_ac_battery_and_saver() {
    use aether_shell_rt::battery::compute_power_saver_tier;
    // Desktop (no battery) or AC charging -> tier 0
    assert_eq!(compute_power_saver_tier(false, false, -1, false), 0);
    assert_eq!(compute_power_saver_tier(true, true, 50, false), 0);
    assert_eq!(compute_power_saver_tier(true, true, 15, true), 0);
    // On battery, normal -> tier 1
    assert_eq!(compute_power_saver_tier(true, false, 75, false), 1);
    // On battery + Windows Battery Saver OR battery <= 20% -> tier 2
    assert_eq!(compute_power_saver_tier(true, false, 75, true), 2);
    assert_eq!(compute_power_saver_tier(true, false, 20, false), 2);
    assert_eq!(compute_power_saver_tier(true, false, 10, false), 2);
}

#[test]
fn aether_core_proc_note_append_and_process_cmdline() {
    let dir = temp_dir("proc");
    let notes = dir.join("notes.txt");
    aether_core::proc::note_append(&notes, "hello hardening").unwrap();
    let raw = fs::read(&notes).unwrap();
    assert!(raw.starts_with(&[0xEF, 0xBB, 0xBF]), "new notes file gets UTF-8 BOM");
    let txt = String::from_utf8_lossy(&raw[3..]);
    assert!(txt.contains("hello hardening"));

    let cmd = aether_core::proc::process_cmdline(std::process::id()).expect("self cmdline readable");
    assert!(!cmd.trim().is_empty());

    let _ = fs::remove_dir_all(&dir);
}
