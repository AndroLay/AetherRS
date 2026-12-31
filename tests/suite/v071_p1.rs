//! Integration & unit tests for AetherRS 0.7.1 P1 features:
//! - `B1` Advanced Copy Path (`CopyPathKind` / `format_path_as`)
//! - `B2` Batch Rename planner (`batch_rename_plan`)
//! - `B9` File Checksum (`aether_core::hash`)
//! - `C5` Privacy-safe diagnostic redaction (`aether_core::diag::redact_sensitive`)
//! - `E1`/`E3` Network diagnostic verdict formatting (`net_info::format_diag_verdict`)

use std::path::Path;

use aether_rs::aether_settings::model::net_info;
use aether_rs::files::commands::{CopyPathKind, format_path_as};
use aether_rs::files::ops::rename::batch_rename_plan;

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

#[test]
fn smart_address_bar_handles_home_uri_and_trash() {
    use aether_rs::files::nav::browse::resolve_smart_address;
    assert_eq!(resolve_smart_address("~", ""), "%USERPROFILE%");
    assert_eq!(resolve_smart_address("~/Documents/Notes", ""), r"%USERPROFILE%\Documents\Notes");
    assert_eq!(resolve_smart_address("file:///C:/My%20Files/test.txt", ""), r"C:\My Files\test.txt");
    assert!(resolve_smart_address("recycle bin", "").starts_with("shell:::"));
}

#[test]
fn smart_unit_converter_handles_valid_and_incompatible_units() {
    use aether_rs::features::start::query::w12_unit_convert;
    let lb = w12_unit_convert("150 kg to lb").unwrap();
    assert!((lb.starts_with("= 330.") || lb.starts_with("= 330,")) && lb.ends_with(" lb"), "got {lb}");
    assert_eq!(w12_unit_convert("25 C to F").unwrap(), "= 77 °F");
    assert_eq!(w12_unit_convert("1024 MB to GB").unwrap(), "= 1 GB");
    let bad = w12_unit_convert("150 kg to cm").unwrap();
    assert!(bad.contains("Incompatible units") && bad.contains("mass") && bad.contains("length"), "got {bad}");
    assert!(w12_unit_convert("hello world").is_none());
}

#[test]
fn privacy_activity_and_format_classifier_and_screenshot_name() {
    use aether_rs::aether_settings::model::privacy_activity::{
        format_activity_summary, friendly_consent_name, MediaActivity,
    };
    assert_eq!(friendly_consent_name("C:#Program Files#OBS#obs64.exe"), "obs64");
    assert_eq!(friendly_consent_name("Microsoft.WindowsCamera_8wekyb3d8bbwe"), "Microsoft.WindowsCamera");
    let s = format_activity_summary(&MediaActivity {
        camera_apps: vec!["Zoom".into()],
        mic_apps: vec![],
    });
    assert!(s.contains("Camera in use: Zoom") && s.contains("Microphone: idle"));

    let (blend_k, blend_h) = aether_rs::files::quick_look::classify_format(Path::new("scene.blend"));
    assert!(blend_k.contains("Blender") && blend_h.contains("Blender"));
    let (pdf_k, _) = aether_rs::files::quick_look::classify_format(Path::new("spec.pdf"));
    assert!(pdf_k.contains("PDF"));

    let shot = aether_rs::snip::default_screenshot_name();
    assert!(shot.starts_with("Screenshot-") && shot.ends_with(".png") && shot.len() == 32, "got {shot}");
}

#[test]
fn settings_store_undo_and_smart_dialog_placement() {
    use aether_rs::aether_settings::model::Store;
    use windows::Win32::Foundation::RECT;

    let dir = std::env::temp_dir().join("aetherrs_v071_undo_test");
    let _ = std::fs::create_dir_all(&dir);
    let ini = dir.join("settings.ini");
    let _ = std::fs::remove_file(&ini);
    let store = Store::at(ini);
    assert!(store.set("shell", "tb_midclick", Some("close")));
    assert_eq!(store.get("shell", "tb_midclick").as_deref(), Some("close"));
    assert_eq!(store.undo_depth(), 1);
    let undone = store.undo_last().unwrap();
    assert_eq!(undone.0, "shell");
    assert_eq!(undone.1, "tb_midclick");
    assert_eq!(store.get("shell", "tb_midclick"), None);
    let _ = std::fs::remove_dir_all(&dir);

    let wa = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
    let parent_near_edge = RECT { left: 1700, top: 800, right: 1920, bottom: 1040 };
    let dlg = aether_core::app_frame::smart_dialog_rect(parent_near_edge, 400, 300, wa);
    assert!(dlg.left >= wa.left && dlg.right <= wa.right && dlg.top >= wa.top && dlg.bottom <= wa.bottom);
}

#[test]
fn bluetooth_pairing_api_loads_from_bthprops_never_error_127() {
    use aether_shell_core::quick::bluetooth::{bt_auth_dll_available, bt_error_text};
    assert!(
        bt_auth_dll_available(),
        "BluetoothAuthenticateDeviceEx must resolve from bthprops.cpl on Windows (prevents error 127)"
    );
    assert!(bt_error_text(1223).to_ascii_lowercase().contains("cancel"));
    assert!(bt_error_text(1244).to_ascii_lowercase().contains("pin"));
    assert!(bt_error_text(1460).to_ascii_lowercase().contains("timed out"));
}

#[test]
fn taskbar_preview_layout_photos_sort_and_action_history() {
    use aether_rs::photos::{sort_photo_list, SortMode};
    use aether_rs::features::taskbar_preview::{preview_layout, Sizes};

    // Part E3 / 71-19: Taskbar live preview caps visible DWM cards at 4 (scrollable up to 20 windows) and keeps close inside each card.
    let (tw, th, rects) = preview_layout(8, &Sizes::new(200, |v| v as i32));
    assert_eq!(rects.len(), 4);
    assert_eq!(tw, 10 * 2 + 4 * 200 + 3 * 8);
    assert_eq!(th, 10 * 2 + 150);
    for (card, close) in &rects {
        assert!(close.left >= card.left && close.right <= card.right);
        assert!(close.top >= card.top && close.bottom <= card.bottom);
    }

    // 71-22: Photos sort by name
    let mut names = vec!["C:\\z.png".into(), "C:\\a.png".into(), "C:\\m.png".into()];
    sort_photo_list(&mut names, SortMode::Name);
    assert_eq!(names, vec!["C:\\a.png", "C:\\m.png", "C:\\z.png"]);

    // 71-18: Recent Action History redacts tokens cleanly
    aether_core::diag::record_action("test", "ran with Bearer secret_tok_999");
    let hist = aether_core::diag::recent_actions();
    assert!(!hist.is_empty());
    assert!(!hist[0].contains("secret_tok_999"));
}

#[test]
fn optical_icon_crop_and_dock_wave_and_studio_layout() {
    use aether_shell_rt::icons::optical_crop_box;
    use aether_rs::shell::widgets::{studio_compute_layout, studio_stage_pose};
    use windows::Win32::Foundation::RECT;

    // 1. Optical icon crop trims excessive transparent padding around a tiny centered icon.
    let (w, h) = (64u32, 64u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 16..48 {
        for x in 16..48 {
            let idx = ((y * w + x) * 4) as usize;
            px[idx] = 255;
            px[idx + 1] = 200;
            px[idx + 2] = 100;
            px[idx + 3] = 255;
        }
    }
    let crop = optical_crop_box(&px, w, h).expect("padded icon should be cropped");
    assert_eq!(crop, (16, 16, 32, 32));

    // Full-bleed icon spans the entire canvas; completely transparent image returns None.
    let full = vec![255u8; (w * h * 4) as usize];
    assert_eq!(optical_crop_box(&full, w, h), Some((0, 0, w, h)));
    let empty = vec![0u8; (w * h * 4) as usize];
    assert!(optical_crop_box(&empty, w, h).is_none());

    // 2. The dock under the pointer: the icon there grows most, and the point under the pointer stays where it is.
    use aether_schema::dock_wave::{Cell, Spread, Wave};
    let wave = Wave { peak: 0.6, reach: 2.6, curve: 0, beside: 1.0 };
    let cells = || (0..7).map(|i| Cell { at: 100.0 + 50.0 * i as f32, len: 50.0, grows: i != 6 }).collect::<Vec<_>>();
    let mid: Vec<_> = Spread::new(cells(), 225.0, 50.0, &wave).grown().collect();
    assert!((mid[2].by - 0.6).abs() < 1e-4 && mid[1].by > 0.1 && mid[1].by < 0.6 && (mid[1].by - mid[3].by).abs() < 1e-4);
    assert_eq!((mid[5].by, mid[6].by), (0.0, 0.0));
    let room = wave.room(50.0);
    for x in (900..5000).map(|x| x as f32 / 10.0) {
        let s = Spread::new(cells(), x, 50.0, &wave);
        let g: Vec<_> = s.grown().collect();
        assert!((s.moved(x) - x).abs() < 0.01, "the pointer slipped at {x}");
        assert!(g.windows(2).all(|w| (w[0].at + w[0].len - w[1].at).abs() < 0.01), "icons overlap at {x}");
        // What is hit at rest is also what is seen there.
        let rest = cells().iter().position(|c| x >= c.at + 0.01 && x < c.at + c.len - 0.01);
        assert!(rest.is_none_or(|i| x >= g[i].at && x <= g[i].at + g[i].len));
        assert!(100.0 - g[0].at <= room + 0.5 && g[6].at + g[6].len - 450.0 <= room + 0.5, "{x} needs more room");
    }

    // 3. Desktop 3-Panel Studio layout is strictly non-overlapping on 1920x1080 and 1280x720.
    for (mw, mh) in [(1920.0f32, 1080.0f32), (1280.0, 720.0)] {
        let lay = studio_compute_layout(mw, mh);
        assert!(lay.left.right < lay.stage_box.left);
        assert!(lay.stage_box.right < lay.right.left);
        assert!(lay.top.bottom < lay.left.top);
        assert!(lay.stage_box.bottom < lay.footer.top);
        let mon = RECT { left: 0, top: 0, right: mw as i32, bottom: mh as i32 };
        let (ox, oy, sc) = studio_stage_pose(&mon, 1.0);
        assert!(sc > 0.25 && sc < 0.85, "stage scale {sc}");
        assert!(ox >= lay.left.right && oy >= lay.top.bottom);
    }
}

#[test]
fn default_apps_override_format_parity_and_volume_tick_and_gallery_month() {
    use aether_rs::aether_settings::model::default_apps::parse_aether_override;
    use aether_rs::photos::month_from_unix;
    use aether_shell_core::media::tones::volume_tick_wav;

    // Canonical openwith.rs format: exe_path|ui_name|aumid|cmd_template
    let (name, target) = parse_aether_override(r"C:\Program Files\Markpad\markpad.exe|Markpad").unwrap();
    assert_eq!(name, "Markpad");
    assert_eq!(target, r"C:\Program Files\Markpad\markpad.exe");

    // Packaged UWP/Store app format: |ui_name|aumid
    let (uwp_name, uwp_aumid) = parse_aether_override("|Photos|Microsoft.Windows.Photos_8wekyb3d8bbwe!App").unwrap();
    assert_eq!(uwp_name, "Photos");
    assert_eq!(uwp_aumid, "Microsoft.Windows.Photos_8wekyb3d8bbwe!App");

    // Legacy backwards-compatible format: app_name|exe_path
    let (leg_name, leg_exe) = parse_aether_override(r"VS Code|C:\Users\dev\Code.exe").unwrap();
    assert_eq!(leg_name, "VS Code");
    assert_eq!(leg_exe, r"C:\Users\dev\Code.exe");

    // Volume change WAV tick generates a valid RIFF WAVE header and returns None when muted (0).
    let wav = volume_tick_wav(50, 60).expect("volume tick should synthesize WAV bytes");
    assert!(wav.len() > 44 && &wav[0..4] == b"RIFF" && &wav[8..12] == b"WAVE");
    assert!(volume_tick_wav(50, 0).is_none());

    // Gallery month grouping computes exact civil month/year from Unix timestamps.
    assert_eq!(month_from_unix(1_735_689_600), (202501, "January 2025".to_string())); // 2025-01-01T00:00:00Z
    assert_eq!(month_from_unix(0), (0, "Unknown date".to_string()));
}
