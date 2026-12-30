//! Verification tests for AetherRS 0.8.0 Phase 0-3 foundations:
//! - Media Player v2.1 smart indexer (`.ts` sync-byte check & dev directory exclusion)
//! - Photos v2 passive aspect ratio detector, real-photo filter preview thumbnails,
//!   dominant palette extraction, and GUID/system folder exclusion
//! - Backward-compatible INI config migration (`0.7.1 -> 0.8.0`).

use aether_rs::media::meta::{is_excluded_media_dir, is_valid_mpeg_ts};
use aether_rs::photos::edit::{
    detect_passive_ratio, extract_dominant_palette, generate_filter_previews, FILTER_NAMES,
};
use aether_rs::photos::img::is_hidden_or_guid_folder;

#[test]
fn media_smart_indexer_excludes_dev_and_guid_dirs() {
    assert!(is_excluded_media_dir("node_modules"));
    assert!(is_excluded_media_dir(".git"));
    assert!(is_excluded_media_dir("target"));
    assert!(is_excluded_media_dir("dist"));
    assert!(is_excluded_media_dir("__pycache__"));
    assert!(is_excluded_media_dir("{8A5923A1-1234-5678-90AB-CDEF12345678}"));
    assert!(!is_excluded_media_dir("Movies"));
    assert!(!is_excluded_media_dir("Screen Recordings"));
}

#[test]
fn media_mpeg_ts_rejects_typescript_and_accepts_sync_bytes() {
    let dir = std::env::temp_dir().join("aether_v080_ts_test");
    let _ = std::fs::create_dir_all(&dir);

    let ts_src = dir.join("app.ts");
    std::fs::write(&ts_src, b"export const answer: number = 42;\nconsole.log(answer);\n").unwrap();
    assert!(!is_valid_mpeg_ts(&ts_src), "TypeScript source file must NOT pass MPEG-TS check");

    let mut mpeg = vec![0u8; 188 * 3];
    mpeg[0] = 0x47;
    mpeg[188] = 0x47;
    mpeg[376] = 0x47;
    let ts_vid = dir.join("broadcast.ts");
    std::fs::write(&ts_vid, &mpeg).unwrap();
    assert!(is_valid_mpeg_ts(&ts_vid), "Valid 188-byte sync 0x47 MPEG-TS packet stream must pass");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn photos_excludes_guid_and_system_folders() {
    assert!(is_hidden_or_guid_folder("{01234567-89AB-CDEF-0123-456789ABCDEF}"));
    assert!(is_hidden_or_guid_folder(".thumbnails"));
    assert!(is_hidden_or_guid_folder("node_modules"));
    assert!(is_hidden_or_guid_folder("AppData"));
    assert!(!is_hidden_or_guid_folder("Wallpapers"));
    assert!(!is_hidden_or_guid_folder("Camera Roll"));
}

#[test]
fn photos_passive_aspect_ratio_detector() {
    let r16_9 = detect_passive_ratio(1920.0, 1080.0, 1920.0, 1080.0).unwrap();
    assert_eq!(r16_9.label, "16:9");
    assert!(r16_9.exact);

    let r1_1 = detect_passive_ratio(1000.0, 1000.0, 1920.0, 1080.0).unwrap();
    assert_eq!(r1_1.label, "1:1");
    assert!(r1_1.exact);

    let r4_3 = detect_passive_ratio(1600.0, 1200.0, 1920.0, 1080.0).unwrap();
    assert_eq!(r4_3.label, "4:3");

    let r_approx = detect_passive_ratio(1900.0, 1080.0, 1920.0, 1080.0).unwrap();
    assert_eq!(r_approx.label, "16:9");
    assert!(!r_approx.exact);

    let r_weird = detect_passive_ratio(1000.0, 317.0, 1920.0, 1080.0);
    assert!(r_weird.is_none());
}

#[test]
fn photos_real_filter_thumbnails_and_palette() {
    // 240x160 PBGRA test image with blue-left / warm-orange-right halves.
    let (w, h) = (240u32, 160u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            if x < w / 2 {
                px[i] = 220;     // B
                px[i + 1] = 110; // G
                px[i + 2] = 40;  // R
            } else {
                px[i] = 40;      // B
                px[i + 1] = 150; // G
                px[i + 2] = 240; // R
            }
            px[i + 3] = 255;
        }
    }

    let thumbs = generate_filter_previews(&px, w, h);
    assert_eq!(thumbs.len(), FILTER_NAMES.len());
    for (data, tw, th) in &thumbs {
        assert!(*tw <= 120 && *th <= 120 && *tw > 0 && *th > 0);
        assert_eq!(data.len(), (*tw * *th * 4) as usize);
    }
    // Filter 7 (B&W) should differ from Filter 0 (None).
    assert_ne!(thumbs[0].0, thumbs[7].0);

    let pal = extract_dominant_palette(&px, 8);
    assert!(pal.len() >= 2 && pal.len() <= 8);
}

#[test]
fn ini_071_to_080_backward_compatible_migration() {
    let dir = std::env::temp_dir().join("aether_v080_ini_mig");
    let _ = std::fs::create_dir_all(&dir);
    let p = dir.join("settings.ini");
    std::fs::write(&p, "[shell]\ntheme=dark\naccent=#8B5CF6\n").unwrap();

    let ini = aether_core::ini::IniStore::from_path(&p);
    assert_eq!(ini.schema_version(), 1);
    assert!(ini.ensure_compatible_migration().unwrap());
    assert_eq!(ini.schema_version(), aether_core::ini::CONFIG_SCHEMA_VERSION);
    assert_eq!(ini.get("shell", "theme").as_deref(), Some("dark"));
    assert_eq!(ini.get("shell", "accent").as_deref(), Some("#8B5CF6"));
    // Second call is idempotent.
    assert!(!ini.ensure_compatible_migration().unwrap());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn spotlight_converter_handles_base_percent_timezone_currency_and_units() {
    use aether_rs::features::start::query::w12_spotlight_answer;

    // Base / Programmer
    assert_eq!(w12_spotlight_answer("255 to hex").as_deref(), Some("= 0xFF"));
    assert_eq!(w12_spotlight_answer("0xff to dec").as_deref(), Some("= 255"));
    assert_eq!(w12_spotlight_answer("22 to bin").as_deref(), Some("= 0b10110"));
    assert_eq!(w12_spotlight_answer("0b10110 to dec").as_deref(), Some("= 22"));

    // Percentage
    assert_eq!(w12_spotlight_answer("15% of 2400").as_deref(), Some("= 360"));
    assert_eq!(w12_spotlight_answer("20% off 150000").as_deref(), Some("= 120000"));
    assert_eq!(w12_spotlight_answer("100 + 11%").as_deref(), Some("= 111"));

    // Timezone
    assert_eq!(w12_spotlight_answer("14:00 utc to wib").as_deref(), Some("= 21:00 WIB"));
    assert_eq!(w12_spotlight_answer("22:00 utc to tokyo").as_deref(), Some("= 07:00 JST/WIT (+1d)"));

    // Currency (offline baseline or cached rates)
    let idr = w12_spotlight_answer("100 usd to idr").expect("currency conversion");
    assert!(idr.starts_with("= ") && idr.ends_with(" IDR"), "got {idr}");

    // Units fallthrough
    assert_eq!(w12_spotlight_answer("0 c to f").as_deref(), Some("= 32 °F"));
}

#[test]
fn photos_straighten_preserves_dimensions_and_fills_corners() {
    use aether_rs::photos::edit::{rotate_straighten_pbgra, AdjustKey, EditParams};
    let (w, h) = (80u32, 60u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    for chunk in px.chunks_exact_mut(4) {
        chunk.copy_from_slice(&[200, 140, 80, 255]);
    }
    let rot15 = rotate_straighten_pbgra(&px, w, h, 15);
    assert_eq!(rot15.len(), px.len());
    // Inscribed auto-zoom keeps all four corners filled with source color (no black triangles).
    assert_eq!(rot15[3], 255);
    assert_eq!(rot15[rot15.len() - 1], 255);
    assert!(rot15[0] > 180 && rot15[1] > 120 && rot15[2] > 60);

    let mut params = EditParams::default();
    assert!(!params.has_pixel_edits());
    params.set(AdjustKey::Straighten, -60); // clamps to -45
    assert_eq!(params.straighten, -45);
    assert!(params.has_pixel_edits());
}
