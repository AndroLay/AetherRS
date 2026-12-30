//! Source labels for notification rows and clipboard text. Pure string logic only.
//! Run with `cargo test --test notif_labels`.
use aether_rs::shell::notifications::{clean_source_label, format_notif_when};

#[test]
fn explicit_source_wins_and_is_trimmed() {
    assert_eq!(clean_source_label("Mail", "x.Mail", "  Calendar  "), "Calendar");
}

#[test]
fn nectarlink_is_detected_from_aumid_or_app() {
    assert_eq!(clean_source_label("", "NectarLink.Host", ""), "NectarLink");
    assert_eq!(clean_source_label("NectarLink", "", ""), "NectarLink");
}

#[test]
fn app_name_is_used_before_aumid() {
    assert_eq!(clean_source_label("  Teams ", "Microsoft.Teams_8wekyb3d8bbwe!App", ""), "Teams");
}

#[test]
fn package_aumid_gives_its_app_leaf() {
    assert_eq!(clean_source_label("", "Microsoft.WindowsStore_8wekyb3d8bbwe!App", ""), "App");
}

#[test]
fn exe_path_aumid_keeps_the_stem_not_the_extension() {
    assert_eq!(clean_source_label("", r"C:\Apps\Tool Box\toolbox.exe", ""), "toolbox");
    assert_eq!(clean_source_label("", "C:/Apps/Viewer.EXE", ""), "Viewer");
}

#[test]
fn empty_inputs_fall_back_to_windows() {
    assert_eq!(clean_source_label("", "", "   "), "Windows");
}

#[test]
fn non_ascii_aumid_does_not_panic() {
    assert_eq!(clean_source_label("", "C:\\Apps\\\u{00E9}\u{00E8}.exe", ""), "\u{00E9}\u{00E8}");
    assert_eq!(clean_source_label("", "\u{00E9}", ""), "\u{00E9}");
}

#[test]
fn zero_tick_keeps_the_stored_time_text() {
    assert_eq!(format_notif_when("09:41", 0), "09:41");
    assert_eq!(format_notif_when("", 0), "");
}
