//! Unit tests for Tahap 5 (V25, V26, U1) and N1–N5 (Save memory Opt-In).

use aether_rs::aether_settings::model::report::sanitize_diag_line;
use aether_shell_core::places::parse_nominatim_place;
use aether_rs::stophosts::{w12_stop_allowed, w12_stop_parse, W12STOP_COUNT};
use aether_rs::updates::windows_update::format_ole_date;
use aether_shell_core::takeover::win_components::parse_snapshot_value;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

#[test]
fn v25_nominatim_extracts_subdistrict_without_fabricating() {
    let tikala = r#"{"address":{"suburb":"Tikala","city":"Manado","state":"North Sulawesi","country":"Indonesia"}}"#;
    assert_eq!(
        parse_nominatim_place(tikala),
        Some(("Tikala, Manado".into(), "North Sulawesi, Indonesia".into()))
    );
    let tokyo = r#"{"address":{"city_district":"Shibuya","city":"Tokyo","country":"Japan"}}"#;
    assert_eq!(parse_nominatim_place(tokyo), Some(("Shibuya, Tokyo".into(), "Japan".into())));
    let city_only = r#"{"address":{"city":"Manado","state":"North Sulawesi","country":"Indonesia"}}"#;
    assert_eq!(parse_nominatim_place(city_only), Some(("Manado".into(), "North Sulawesi, Indonesia".into())));
    assert_eq!(parse_nominatim_place(r#"{"address":{}}"#), None);
}

#[test]
fn v26_ole_automation_date_formats_cleanly() {
    assert_eq!(format_ole_date(25_569.0), "1970-01-01");
    assert_eq!(format_ole_date(46_000.5), "2025-12-09");
    assert_eq!(format_ole_date(0.0), "");
    assert_eq!(format_ole_date(f64::NAN), "");
}

#[test]
fn u1_diag_sanitizer_redacts_user_and_computer() {
    let line = r"2026-12-27 opened C:\Users\Alice\Desktop\notes.md on ALICE-PC";
    let clean = sanitize_diag_line(line, "Alice", "ALICE-PC", r"C:\Users\Alice");
    assert!(!clean.contains("Alice"));
    assert!(!clean.contains("ALICE-PC"));
    assert!(clean.contains("<USERPROFILE>"));
    assert!(clean.contains("<PC>"));
}

#[test]
fn n1_n4_stophosts_whitelist_includes_optin_components_only() {
    assert!(w12_stop_allowed(&wide("Copilot.exe")));
    assert!(w12_stop_allowed(&wide("WidgetService.exe")));
    assert!(w12_stop_allowed(&wide("PhoneExperienceHost.exe")));
    assert!(!w12_stop_allowed(&wide("MsMpEng.exe"))); // Defender never allowed
    assert!(!w12_stop_allowed(&wide("spoolsv.exe"))); // Print Spooler never allowed
    let mut out = [0i32; W12STOP_COUNT];
    let mut rej = 0i32;
    let n = w12_stop_parse(&wide("Copilot.exe,WidgetService.exe,MsMpEng.exe"), &mut out, Some(&mut rej));
    assert_eq!(n, 2);
    assert_eq!(rej, 1);
    assert_eq!(parse_snapshot_value("missing"), None);
    assert_eq!(parse_snapshot_value("1"), Some(1));
    assert_eq!(parse_snapshot_value("0"), Some(0));
}
