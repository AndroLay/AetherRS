//! Tes dari `w12ui_logic_test.cpp` (baris 1–141) untuk helper UI murni: warna, pintasan Win/Start, pil, baterai, teks USB. Status: ditulis; hasil uji ada di laporan.
//! Dijalankan dengan `cargo test --test ui_logic`.
use aether_rs::ui_logic::{
    w12_average_rgb, w12_battery_alert, w12_can_capture_win_key, w12_can_trim_native_start_working_set,
    w12_decode_windows_accent, w12_should_show_pill, w12_start_context_from_hit, w12_start_shortcut_action,
    w12_tint_surface, w12_usb_eject_fail_text, W12Rgb8, W12StartContextRef, W12_CTX_APP, W12_CTX_NONE,
    W12_CTX_SEARCH_RESULT, W12_STARTKEY_NONE, W12_STARTKEY_SEARCH, W12_STARTKEY_TOGGLE,
};

/// Mengubah buffer UTF-16 ber-NUL menjadi `String` (sampai NUL pertama atau akhir buffer).
fn wide_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

#[test]
fn windows_accent_urutan_byte() {
    // DWORD 0xAABBGGRR: 0xFFD47800 menjadi r=0, g=120, b=212.
    assert_eq!(w12_decode_windows_accent(0xFFD4_7800), W12Rgb8 { r: 0, g: 120, b: 212 });
}

#[test]
fn tint_wallpaper_menjaga_kecerahan_tema() {
    let dark = w12_tint_surface(W12Rgb8 { r: 18, g: 22, b: 50 }, W12Rgb8 { r: 152, g: 184, b: 208 }, 72);
    assert_eq!(dark, W12Rgb8 { r: 56, g: 68, b: 95 });
    assert!(dark.r < 100 && dark.g < 100 && dark.b < 110);

    let light = w12_tint_surface(W12Rgb8 { r: 252, g: 251, b: 255 }, W12Rgb8 { r: 152, g: 184, b: 208 }, 32);
    assert_eq!(light, W12Rgb8 { r: 239, g: 243, b: 249 });
    assert!(light.r > 220 && light.g > 220 && light.b > 220);

    let untouched = w12_tint_surface(W12Rgb8 { r: 18, g: 22, b: 50 }, W12Rgb8 { r: 152, g: 184, b: 208 }, 0);
    assert_eq!(untouched, W12Rgb8 { r: 18, g: 22, b: 50 });
}

#[test]
fn rata_rata_wallpaper() {
    assert_eq!(w12_average_rgb(300, 600, 750, 3), W12Rgb8 { r: 100, g: 200, b: 250 });
}

#[test]
fn tombol_win_termasuk_layar_penuh() {
    assert!(w12_can_capture_win_key(true, true, true, false, true));
    assert!(w12_can_capture_win_key(true, true, false, false, true));
    assert!(!w12_can_capture_win_key(false, true, true, false, true));
    assert!(!w12_can_capture_win_key(true, false, true, false, true));
    assert!(!w12_can_capture_win_key(true, true, true, true, true));
    assert!(!w12_can_capture_win_key(true, true, true, false, false));
}

#[test]
fn pintasan_start_diarahkan_ke_aether() {
    assert_eq!(w12_start_shortcut_action(true, false, false, true, false, true), W12_STARTKEY_TOGGLE);
    assert_eq!(w12_start_shortcut_action(false, true, false, true, false, true), W12_STARTKEY_SEARCH);
    assert_eq!(w12_start_shortcut_action(false, false, true, true, false, true), W12_STARTKEY_TOGGLE);
    assert_eq!(w12_start_shortcut_action(false, false, false, true, false, true), W12_STARTKEY_NONE);
    assert_eq!(w12_start_shortcut_action(false, true, false, false, false, true), W12_STARTKEY_NONE);
    assert_eq!(w12_start_shortcut_action(false, false, true, true, true, true), W12_STARTKEY_NONE);
    assert_eq!(w12_start_shortcut_action(true, false, false, true, false, false), W12_STARTKEY_NONE);
}

#[test]
fn trim_start_native_hanya_saat_aether_memiliki_pintasan() {
    assert!(!w12_can_trim_native_start_working_set(false, true, false, true));
    assert!(!w12_can_trim_native_start_working_set(true, false, false, true));
    assert!(!w12_can_trim_native_start_working_set(true, true, true, true));
    assert!(!w12_can_trim_native_start_working_set(true, true, false, false));
    assert!(w12_can_trim_native_start_working_set(true, true, false, true));
}

#[test]
fn pil_layar_penuh_hanya_saat_peek_start() {
    assert!(w12_should_show_pill(true, false, false, true));
    assert!(!w12_should_show_pill(true, true, false, true));
    assert!(w12_should_show_pill(true, true, true, true));
    assert!(!w12_should_show_pill(true, true, true, false));
    assert!(!w12_should_show_pill(false, true, true, true));
}

#[test]
fn konteks_menunjuk_item_start_yang_ada() {
    assert_eq!(
        w12_start_context_from_hit(1003, 1000, 2000, 3000, 8, 4),
        W12StartContextRef { kind: W12_CTX_APP, index: 3 }
    );
    assert_eq!(
        w12_start_context_from_hit(2005, 1000, 2000, 3000, 8, 4),
        W12StartContextRef { kind: W12_CTX_APP, index: 5 }
    );
    assert_eq!(
        w12_start_context_from_hit(3002, 1000, 2000, 3000, 8, 4),
        W12StartContextRef { kind: W12_CTX_SEARCH_RESULT, index: 2 }
    );
    assert_eq!(
        w12_start_context_from_hit(3004, 1000, 2000, 3000, 8, 4),
        W12StartContextRef { kind: W12_CTX_NONE, index: -1 }
    );
    assert_eq!(
        w12_start_context_from_hit(999, 1000, 2000, 3000, 8, 4),
        W12StartContextRef { kind: W12_CTX_NONE, index: -1 }
    );
}

#[test]
fn peringatan_baterai_sekali_per_ambang() {
    let mut armed = 100;
    assert_eq!(w12_battery_alert(25, false, Some(&mut armed)), 0);
    assert_eq!(w12_battery_alert(20, false, Some(&mut armed)), 20);
    assert_eq!(armed, 20);
    assert_eq!(w12_battery_alert(19, false, Some(&mut armed)), 0);
    assert_eq!(w12_battery_alert(10, false, Some(&mut armed)), 10);
    assert_eq!(armed, 10);
    assert_eq!(w12_battery_alert(4, false, Some(&mut armed)), 5);
    assert_eq!(armed, 5);
    assert_eq!(w12_battery_alert(4, true, Some(&mut armed)), 0);
    assert_eq!(armed, 100);
    assert_eq!(w12_battery_alert(21, false, Some(&mut armed)), 0);
    assert_eq!(w12_battery_alert(20, false, Some(&mut armed)), 20);
    // pulih sampai armed + 5 (tanpa mengisi daya) mengatur ulang dulu, lalu pembacaan yang sama dievaluasi
    // ulang: 10 sudah di ambang dan belum diperingatkan setelah reset, jadi peringatan 10 tampil lagi
    armed = 5;
    assert_eq!(w12_battery_alert(10, false, Some(&mut armed)), 10);
    assert_eq!(armed, 10);
    // pembacaan tidak valid (-1) tidak mengubah apa pun
    armed = 100;
    assert_eq!(w12_battery_alert(-1, false, Some(&mut armed)), 0);
    assert_eq!(armed, 100);
}

#[test]
fn teks_gagal_usb_menyebut_pengambil_veto() {
    let mut t = [0u16; 128];
    w12_usb_eject_fail_text(true, 0x17, Some("Explorer"), &mut t);
    assert_eq!(wide_to_string(&t), "Device is in use by Explorer");
    w12_usb_eject_fail_text(true, 0x17, Some(""), &mut t);
    assert_eq!(wide_to_string(&t), "Device is in use");
    w12_usb_eject_fail_text(false, 31, None, &mut t);
    assert_eq!(wide_to_string(&t), "Failed to eject (CM 31)");
}

#[test]
fn wallpaper_accent_dominan_mengikuti_warna() {
    let make_bgra = |r: u8, g: u8, b: u8, n: usize| -> Vec<u8> {
        let mut px = Vec::with_capacity(n * 4);
        for _ in 0..n {
            px.extend_from_slice(&[b, g, r, 255]);
        }
        px
    };
    // Blue-dominant wallpaper (even with dark areas) -> blue dominant
    let mut blue_px = make_bgra(25, 115, 235, 70);
    blue_px.extend(make_bgra(15, 15, 18, 30));
    let (br, bg, bb) = aether_rs::app_frame::dominant_wallpaper_rgb(&blue_px, (0, 0, 0)).unwrap();
    assert!(bb > br && bb > bg, "expected blue dominant, got ({br},{bg},{bb})");
    let (hr, hg, hb) = aether_rs::app_frame::harmonize_accent(br, bg, bb, true);
    assert!(hb > hr && hb >= hg);

    // Red-dominant wallpaper -> red dominant
    let red_px = make_bgra(210, 42, 48, 100);
    let (rr, rg, rb) = aether_rs::app_frame::dominant_wallpaper_rgb(&red_px, (0, 0, 0)).unwrap();
    assert!(rr > rg && rr > rb, "expected red dominant, got ({rr},{rg},{rb})");

    // Purple-dominant wallpaper -> purple (R & B > G)
    let purp_px = make_bgra(150, 55, 220, 100);
    let (pr, pg, pb) = aether_rs::app_frame::dominant_wallpaper_rgb(&purp_px, (0, 0, 0)).unwrap();
    assert!(pb > pg && pr > pg, "expected purple dominant, got ({pr},{pg},{pb})");

    // Neutral gray wallpaper -> None (falls back to Windows system accent)
    let gray_px = make_bgra(80, 82, 84, 100);
    assert!(aether_rs::app_frame::dominant_wallpaper_rgb(&gray_px, (0, 0, 0)).is_none());

    // High contrast foreground text check
    assert_eq!(aether_rs::app_frame::contrast_on_accent(220, 220, 255), (0, 0, 0));
    assert_eq!(aether_rs::app_frame::contrast_on_accent(30, 50, 140), (255, 255, 255));
}

#[test]
fn jam_universal_zona_dan_format() {
    use aether_rs::ui_logic::{w12_format_time, w12_parse_win_time_fmt, w12_tz_label};

    // Indonesian locale/geo keeps familiar WIB/WITA/WIT even with English Windows UI
    assert_eq!(w12_tz_label("SE Asia Standard Time", false, 420, "id-ID", "ID", 0), "WIB");
    assert_eq!(w12_tz_label("SE Asia Standard Time", false, 420, "en-US", "ID", 0), "WIB");
    assert_eq!(w12_tz_label("Singapore Standard Time", false, 480, "id-ID", "ID", 0), "WITA");
    assert_eq!(w12_tz_label("Tokyo Standard Time", false, 540, "id-ID", "ID", 0), "WIT");

    // International users on the exact same UTC+7/+8/+9 offsets get their own abbreviations (zero collision!)
    assert_eq!(w12_tz_label("SE Asia Standard Time", false, 420, "th-TH", "TH", 0), "ICT");
    assert_eq!(w12_tz_label("Singapore Standard Time", false, 480, "en-SG", "SG", 0), "SGT");
    assert_eq!(w12_tz_label("Singapore Standard Time", false, 480, "ms-MY", "MY", 0), "MYT");
    assert_eq!(w12_tz_label("China Standard Time", false, 480, "zh-CN", "CN", 0), "CST");
    assert_eq!(w12_tz_label("China Standard Time", false, 480, "zh-HK", "HK", 0), "HKT");
    assert_eq!(w12_tz_label("Tokyo Standard Time", false, 540, "ja-JP", "JP", 0), "JST");
    assert_eq!(w12_tz_label("Korea Standard Time", false, 540, "ko-KR", "KR", 0), "KST");

    // Worldwide DST-aware zones
    assert_eq!(w12_tz_label("Eastern Standard Time", false, -300, "en-US", "US", 0), "EST");
    assert_eq!(w12_tz_label("Eastern Standard Time", true, -240, "en-US", "US", 0), "EDT");
    assert_eq!(w12_tz_label("Pacific Standard Time", false, -480, "en-US", "US", 0), "PST");
    assert_eq!(w12_tz_label("GMT Standard Time", false, 0, "en-GB", "GB", 0), "GMT");
    assert_eq!(w12_tz_label("GMT Standard Time", true, 60, "en-GB", "GB", 0), "BST");
    assert_eq!(w12_tz_label("W. Europe Standard Time", false, 60, "de-DE", "DE", 0), "CET");
    assert_eq!(w12_tz_label("W. Europe Standard Time", true, 120, "de-DE", "DE", 0), "CEST");
    assert_eq!(w12_tz_label("India Standard Time", false, 330, "en-IN", "IN", 0), "IST");

    // Explicit UTC offset & Hidden modes
    assert_eq!(w12_tz_label("SE Asia Standard Time", false, 420, "id-ID", "ID", 1), "UTC+7");
    assert_eq!(w12_tz_label("India Standard Time", false, 330, "en-IN", "IN", 1), "UTC+5:30");
    assert_eq!(w12_tz_label("UTC", false, 0, "en-US", "US", 1), "UTC");
    assert_eq!(w12_tz_label("SE Asia Standard Time", false, 420, "id-ID", "ID", 2), "");

    // Time format parsing & formatting (System / 24h / 12h + optional seconds)
    assert_eq!(w12_parse_win_time_fmt("HH.mm"), (true, "."));
    assert_eq!(w12_parse_win_time_fmt("h:mm tt"), (false, ":"));
    assert_eq!(w12_format_time(14, 5, 9, 0, false, true, "."), "14.05");
    assert_eq!(w12_format_time(14, 5, 9, 1, false, false, "."), "14:05");
    assert_eq!(w12_format_time(14, 5, 9, 1, true, false, ":"), "14:05:09");
    assert_eq!(w12_format_time(14, 5, 9, 2, false, true, ":"), "2:05 PM");
    assert_eq!(w12_format_time(0, 5, 9, 2, true, true, ":"), "12:05:09 AM");
}

#[test]
fn appbar_tanpa_autohide_tidak_dobel_ruang() {
    use aether_rs::ui_logic::w12_appbar_bottom_span;
    // Default Windows taskbar (non-autohide, 72px) + 84px AetherRS dock -> adds only 12px delta (total 84px)
    assert_eq!(w12_appbar_bottom_span(1200, 1128, 84), (1116, 1128));
    // Default Windows taskbar (72px) + compact 64px AetherRS dock -> adds 0px (no double reservation)
    assert_eq!(w12_appbar_bottom_span(1200, 1128, 64), (1128, 1128));
    // User already enabled Windows autohide (0px) + 84px AetherRS dock -> reserves full 84px
    assert_eq!(w12_appbar_bottom_span(1200, 1200, 84), (1116, 1200));
}
