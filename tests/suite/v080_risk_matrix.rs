//! Batch 0.8.0-G: Risk-Based Test Matrix
//!
//! Covers the 5 highest-risk fault surfaces:
//! 1. Corrupt inputs, zip-bomb streams, and path-traversal rejection (`aether-zip`, `AETHPKG2`, `aether-pack`, `IniStore`, `aether-ical`, `lang/*.txt`).
//! 2. Native Windows CNG `ECDSA_P256` + `SHA-256` valid & negative vectors (tampered payload, tampered sig, unknown key_id, anti-downgrade `published_at`).
//! 3. Kernel-authenticated Named Pipe IPC target allowlist (`shell_ipc::is_allowed_open_target`).
//! 4. HiDPI (100%–200%) & tiny/zero viewport bounds (`ScrollbarMetrics`, `clamp_f32_safe`, `MonitorRect`).
//! 5. Centralized `shortcuts.ini` normalization & conflict detection + `Save memory` OS snapshot helpers.

use std::path::Path;

#[test]
fn risk_1_zip_bomb_and_corrupt_deflate_rejected() {
    // 256 KiB of zeroes compresses down to < 300 bytes (> 800x ratio).
    let raw = vec![0u8; 256 * 1024];
    let comp = aether_zip::deflate_bytes(&raw).expect("deflate_bytes");
    assert!(comp.len() < 1024);

    // Must reject when ratio exceeds ceiling (40x over 64 KiB floor).
    let err = aether_zip::inflate_bytes_bounded(&comp, raw.len() as u64, 64 * 1024 * 1024, 40, 64 * 1024);
    assert!(err.is_err(), "expected zip-bomb ratio rejection");

    // Must reject when actual output exceeds forged small expected_raw.
    let err_forged = aether_zip::inflate_bytes_bounded(&comp, 128, 64 * 1024 * 1024, 1000, 64 * 1024);
    assert!(err_forged.is_err(), "expected forged-size deflate rejection");

    // Must reject corrupt / garbage deflate bytes.
    let err_corrupt = aether_zip::inflate_bytes_bounded(&[0xFF, 0x00, 0xDE, 0xAD], 32, 1024, 40, 64);
    assert!(err_corrupt.is_err(), "expected corrupt deflate rejection");

    // Valid bounded round-trip succeeds.
    let payload = b"AetherRS 0.8.0 AETHPKG2 payload verification sample";
    let comp_ok = aether_zip::deflate_bytes(payload).expect("deflate valid");
    let got = aether_zip::inflate_bytes_bounded(&comp_ok, payload.len() as u64, 1024 * 1024, 40, 64 * 1024)
        .expect("inflate valid");
    assert_eq!(got, payload);
}

#[test]
fn risk_1_bundle_names_and_corrupt_parsers_safe() {
    use aether_rs::installer::is_safe_bundle_name;

    assert!(is_safe_bundle_name("aethershell.exe"));
    assert!(is_safe_bundle_name("lang/en.txt"));
    assert!(is_safe_bundle_name("data/presets/default.ini"));

    for bad in [
        "",
        "../evil.exe",
        "..\\evil.exe",
        "lang/../../evil.exe",
        "C:\\Windows\\System32\\cmd.exe",
        "\\\\attacker\\share\\x.exe",
        "/etc/passwd",
        "bad\0name.txt",
        "bad\nname.txt",
    ] {
        assert!(!is_safe_bundle_name(bad), "bundle name should be rejected: {bad:?}");
    }

    // Corrupt iCalendar input never panics.
    let corrupt_ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nDTSTART:NOTADATE\r\nSUMMARY:\x00\x01\r\n";
    let _ = aether_ical::parse_ics(
        corrupt_ics,
        &|_| 0,
        aether_ical::CalDate::new(2026, 1, 1),
        aether_ical::CalDate::new(2026, 12, 31),
    );

    // Corrupt JSON never panics and returns Err.
    assert!(aether_json::Json::parse("{ \"broken\": [1, 2,").is_err());
    assert!(aether_json::Json::parse("").is_err());

    // All 6 translation files (+ built-in English = 7 languages) are valid UTF-8, non-empty, and free of mojibake.
    let lang_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lang");
    let entries: Vec<_> = std::fs::read_dir(&lang_dir)
        .expect("read lang dir")
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("txt"))
        .collect();
    assert_eq!(entries.len(), 6, "0.8.0 keeps 6 translation files (+ built-in English = 7 languages)");
    for e in entries {
        let text = std::fs::read_to_string(e.path()).expect("valid UTF-8 lang file");
        assert!(!text.is_empty());
        assert!(!text.contains("\u{00E2}\u{20AC}"), "mojibake detected in {:?}", e.path());
    }
}

#[test]
fn risk_2_cng_ecdsa_p256_valid_and_negative_vectors() {
    use aether_core::crypto::{
        decode_hex_64, generate_p256_keypair, sign_envelope, verify_envelope, SigEnvelope,
    };

    let kp = generate_p256_keypair().expect("Windows CNG P-256 keygen");
    let pub_xy = decode_hex_64(&kp.pub_xy_hex).expect("decode 64-byte pubkey");
    let payload = b"sha256sums-for-aetherrs-0.8.0\n";

    // Valid sign + envelope format/parse + verify.
    let env = sign_envelope("k1", 1_767_000_000, &kp.priv_blob_b64, payload).expect("sign_envelope");
    let serialized = env.format();
    let parsed = SigEnvelope::parse(&serialized).expect("parse SigEnvelope");
    assert_eq!(parsed, env);
    verify_envelope(&parsed, payload, 1_767_000_000, &[("k1", pub_xy)]).expect("valid sig must verify");

    // Negative 1: tampered payload fails.
    let mut bad_payload = payload.to_vec();
    bad_payload[0] ^= 0x01;
    assert!(
        verify_envelope(&parsed, &bad_payload, 1_767_000_000, &[("k1", pub_xy)]).is_err(),
        "tampered payload must fail"
    );

    // Negative 2: tampered signature fails.
    let mut bad_sig_env = parsed.clone();
    let mut raw_sig = aether_core::base64::decode(&bad_sig_env.sig_b64).expect("b64 decode sig");
    raw_sig[0] ^= 0x80;
    bad_sig_env.sig_b64 = aether_core::base64::encode(&raw_sig);
    assert!(
        verify_envelope(&bad_sig_env, payload, 1_767_000_000, &[("k1", pub_xy)]).is_err(),
        "tampered signature must fail"
    );

    // Negative 3: unknown key_id fails.
    let mut wrong_key_env = parsed.clone();
    wrong_key_env.key_id = "k99".into();
    assert!(
        verify_envelope(&wrong_key_env, payload, 1_767_000_000, &[("k1", pub_xy)]).is_err(),
        "unknown key_id must fail"
    );

    // Negative 4: anti-downgrade (published_at < min_published_at) fails.
    assert!(
        verify_envelope(&parsed, payload, 1_767_000_001, &[("k1", pub_xy)]).is_err(),
        "downgraded published_at must fail"
    );

    // Negative 5: key substitution (same sig, different key_id) fails because key_id is signed.
    let mut sub_key_env = parsed.clone();
    sub_key_env.key_id = "k2".into();
    assert!(
        verify_envelope(&sub_key_env, payload, 1_767_000_000, &[("k2", pub_xy)]).is_err(),
        "key_id substitution must fail domain-separated verification"
    );
}

#[test]
fn risk_3_ipc_open_target_allowlist() {
    use aether_shell_core::links::shell_ipc::is_allowed_open_target;

    // Allowed safe targets
    assert!(is_allowed_open_target("aether:switch-full-shell"));
    assert!(is_allowed_open_target("aether:switch-explorer"));
    assert!(is_allowed_open_target("ms-settings:display"));
    assert!(is_allowed_open_target("windowsdefender:"));
    assert!(is_allowed_open_target("https://github.com/AndroLay/AetherRS"));

    // Rejected dangerous targets
    for blocked in [
        "",
        "   ",
        "\\\\evil-server\\share\\dropper.exe",
        "file:///C:/Windows/System32/cmd.exe",
        "javascript:alert(1)",
        "C:\\Windows\\..\\Windows\\System32\\cmd.exe",
        "cmd.exe",
        "powershell.exe",
        "ms-settings:display\r\n--evil",
    ] {
        assert!(!is_allowed_open_target(blocked), "target must be blocked: {blocked:?}");
    }
}

#[test]
fn risk_4_hidpi_and_tiny_zero_viewport_bounds() {
    use aether_core::scroll_math::{clamp_f32_safe, clamp_i32_safe, ScrollbarMetrics};
    use aether_shell_core::{dip_to_px, dpi_scale, px_to_dip, MonitorRect};

    // Inverted/NaN clamps never panic.
    assert_eq!(clamp_f32_safe(50.0, 100.0, 20.0), 20.0);
    assert_eq!(clamp_f32_safe(f32::NAN, 0.0, 10.0), 0.0);
    assert_eq!(clamp_i32_safe(50, 100, 20), 20);

    // Zero, negative, tiny, and huge viewports never panic.
    for &(track, vp, content, scroll) in &[
        (0.0, 0.0, 0.0, 0.0),
        (-5.0, 100.0, 500.0, 10.0),
        (10.0, 0.0, 500.0, 0.0),
        (10.0, 80.0, 5000.0, 99999.0),
        (24.0, 100.0, 500.0, -50.0),
        (1080.0, 1080.0, 1080.0, 0.0),
        (1080.0, 600.0, 50_000.0, 25_000.0),
    ] {
        let _ = ScrollbarMetrics::compute(0.0, track, vp, content, scroll, 36.0);
        let _ = ScrollbarMetrics::compute_i32(0, track as i32, vp as i32, content as i32, scroll as i32, 24);
    }

    // HiDPI scaling across 100%..200% and multi-monitor negative coordinates.
    for dpi in [96u32, 120, 144, 168, 192] {
        let s = dpi_scale(dpi);
        assert!(s >= 1.0 && s <= 2.5);
        let px = dip_to_px(100.0, dpi);
        let back = px_to_dip(px, dpi);
        assert!((back - 100.0).abs() <= 1.0);
    }
    let left_mon = MonitorRect { left: -1920, top: 0, right: 0, bottom: 1080 };
    assert_eq!(left_mon.clamp_rect(-2000, -50, 400, 300), (-1920, 0));
    let zero_mon = MonitorRect { left: 0, top: 0, right: 0, bottom: 0 };
    assert_eq!(zero_mon.clamp_rect(10, 10, 400, 300), (0, 0));
}

#[test]
fn risk_5_shortcuts_and_win_components_invariants() {
    use aether_schema::shortcuts::{detect_conflicts, normalize_chord};
    assert_eq!(normalize_chord("shift+ctrl+alt+k"), "Ctrl+Alt+Shift+K");
    let c = detect_conflicts(
        &[("a".into(), "Alt+Ctrl+X".into()), ("b".into(), "ctrl+alt+x".into())],
        &[("Win+S", "Search")],
    );
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].action_id, "b");

    // Snapshot parser helper handles missing sentinel & DWORD values cleanly.
    assert_eq!(aether_shell_core::takeover::win_components::parse_snapshot_value("missing"), None);
    assert_eq!(aether_shell_core::takeover::win_components::parse_snapshot_value("1"), Some(1));
    assert_eq!(aether_shell_core::takeover::win_components::parse_snapshot_value("0"), Some(0));
}
