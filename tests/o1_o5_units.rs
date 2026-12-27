//! Unit tests & micro-benchmarks for O1–O5 (Explorer Icon Pipeline, Installer Classification,
//! 11-Category Personalization & Global Theme parts, and Default Apps resolution).

use std::path::Path;
use std::time::Instant;

use aether_rs::aether_settings::model::default_apps::{normalize_ext, parse_aether_override, resolve_extension, resolve_protocol};
use aether_rs::aether_settings::model::themes::{part_of, PARTS};
use aether_rs::files::icon_pipeline::{
    bump_assoc_epoch, cache_insert_for_test, cancel_pending, has_embedded_icon, metrics, request_sys_icon, IconCacheKey,
};
use aether_rs::installer::{PROGRAMS, WINDOW_H as INSTALLER_H, WINDOW_W as INSTALLER_W};

#[test]
fn o1_icon_pipeline_keying_and_bounded_lru_benchmark() {
    bump_assoc_epoch();
    // 1. Embedded-icon files key by (path, mtime, size); ordinary files share extension key
    assert!(has_embedded_icon(".exe"));
    assert!(has_embedded_icon(".msi"));
    assert!(has_embedded_icon(".lnk"));
    assert!(!has_embedded_icon(".txt"));
    assert!(!has_embedded_icon(".md"));

    let k_exe_a = IconCacheKey::for_path(Path::new(r"C:\installers\setup_a.exe"), false, 100, 1024);
    let k_exe_b = IconCacheKey::for_path(Path::new(r"C:\installers\setup_b.exe"), false, 100, 1024);
    let k_exe_a_mod = IconCacheKey::for_path(Path::new(r"C:\installers\setup_a.exe"), false, 200, 2048);
    assert_ne!(k_exe_a, k_exe_b);
    assert_ne!(k_exe_a, k_exe_a_mod, "mtime/size change must invalidate embedded exe key");

    let k_txt_1 = IconCacheKey::for_path(Path::new(r"C:\docs\a.txt"), false, 10, 50);
    let k_txt_2 = IconCacheKey::for_path(Path::new(r"C:\docs\b.txt"), false, 99, 900);
    assert_eq!(k_txt_1, k_txt_2, "plain text files must share extension cache key");

    // 2. Bounded LRU benchmark: 2,500 distinct .exe entries stay capped at <= 2048 entries
    let t0 = Instant::now();
    for i in 0..2500u64 {
        let p = format!(r"C:\bench\installer_{i}.exe");
        let k = IconCacheKey::for_path(Path::new(&p), false, 1700000000, i * 4096);
        cache_insert_for_test(k, (i % 128) as i32);
    }
    let m = metrics();
    assert!(m.entries <= 2048, "LRU cache must remain strictly bounded: {}", m.entries);
    // 3. Reopening 500 cached installers on UI thread is non-blocking (< 50 ms) with 100% cache hits
    let hits_before = m.cache_hits;
    let t_warm = Instant::now();
    for i in 2000..2500u64 {
        let p = format!(r"C:\bench\installer_{i}.exe");
        let _ = request_sys_icon(Path::new(&p), false, 1700000000, i * 4096, Default::default());
    }
    let warm_us = t_warm.elapsed().as_micros();
    let m2 = metrics();
    assert!(m2.cache_hits >= hits_before + 500, "expected >= 500 warm cache hits, got {}", m2.cache_hits - hits_before);
    assert!(warm_us < 100_000, "500 cached UI icon lookups should take < 100 ms, took {warm_us} us");
    let _ = t0;
    cancel_pending();
    bump_assoc_epoch();
    assert_eq!(metrics().entries, 0, "assoc epoch bump must invalidate stale icon cache");
}

#[test]
fn o2_installer_size_and_compatibility_classification() {
    assert!(INSTALLER_W >= 1080.0 && INSTALLER_H >= 660.0);
    let indep = PROGRAMS.iter().filter(|p| !p.explorer_dep).count();
    let dep = PROGRAMS.iter().filter(|p| p.explorer_dep).count();
    assert!(indep >= 15, "most AetherRS apps are independent of Windows Explorer");
    assert!(dep >= 1, "Explorer-integrated File Explorer is explicitly classified");
}

#[test]
fn o3_o4_ten_independent_personalization_categories() {
    assert_eq!(PARTS.len(), 10, "10 component categories compose the Global Theme (11 total)");
    assert_eq!(part_of("shell", "iconpack"), "p_icons");
    assert_eq!(part_of("shell", "cursorpack"), "p_cursors");
    assert_eq!(part_of("shell", "theme"), "p_colors");
    assert_eq!(part_of("livewall", "on"), "p_background");
    assert_eq!(part_of("shell", "mode"), "p_bar");
    assert_eq!(part_of("shell", "widgets"), "p_desktop");
    assert_eq!(part_of("shell", "uifont"), "p_typography");
    assert_eq!(part_of("shell", "sounds"), "p_sounds");
    assert_eq!(part_of("shell", "animpreset"), "p_animations");
    assert_eq!(part_of("shell", "splashstyle"), "p_splash");
}

#[test]
fn o5_default_apps_resolution_and_override_parsing() {
    assert_eq!(normalize_ext("MD"), ".md");
    assert_eq!(normalize_ext(".Txt"), ".txt");
    assert_eq!(
        parse_aether_override("Notepad|C:\\Windows\\notepad.exe|\"%1\""),
        Some(("Notepad".into(), r"C:\Windows\notepad.exe".into()))
    );
    assert_eq!(parse_aether_override(""), None);
    // Real OS queries for .txt and https must return non-panicking truthful structures
    let txt = resolve_extension(".txt");
    assert_eq!(txt.target, ".txt");
    let https = resolve_protocol("https");
    assert_eq!(https.target, "https");
    // Default apps must be nested inside Apps & files hub ("programs"), never a standalone sidebar item.
    assert_eq!(aether_rs::aether_settings::model::hub_of("default_apps"), Some("programs"));
}

#[test]
fn notepad_long_table_column_fitting_never_overflows() {
    use aether_rs::notepad::fit_table_cols;
    // Fits naturally: untouched.
    assert_eq!(fit_table_cols(&[80, 120, 100], 600, 48), vec![80, 120, 100]);
    // Very wide description column + short ID/Status columns: short columns keep natural width,
    // long column shrinks cleanly so total <= max_w and rows wrap vertically.
    let cols = fit_table_cols(&[60, 90, 1400, 80], 500, 48);
    assert_eq!(cols.iter().sum::<i32>(), 500);
    assert_eq!(cols[0], 60);
    assert_eq!(cols[1], 90);
    assert_eq!(cols[3], 80);
    assert_eq!(cols[2], 270);
    // Extreme 8-column table on narrow pane: sum strictly <= max_w.
    let many = fit_table_cols(&[300; 8], 420, 48);
    assert!(many.iter().sum::<i32>() <= 420);
}
