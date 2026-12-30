//! Pure geometry checks for V3 work-area & window refit on theme switch, bar edge change,
//! auto-hide toggle, DPI/resolution change, multi-monitor, and fullscreen preservation.

use aether_rs::features::dock::fit::{is_fullscreen_rect, is_fullscreen_window, refit_maximized_rect, refit_restored_frame};
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::WindowsAndMessaging::{WS_OVERLAPPEDWINDOW, WS_POPUP};

fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT { left, top, right, bottom }
}

#[test]
fn theme_switch_clamps_restored_window_covered_by_taller_dock() {
    let mon = r(0, 0, 1920, 1080);
    // Old work area had auto-hide (2 px reserved) or a 40 px classic bar; new theme has a 74 px dock.
    let old = r(0, 0, 1920, 1078);
    let new = r(0, 0, 1920, 1006);
    // Restored window sitting near the bottom edge (flush with old work area).
    let win = r(200, 300, 1400, 1078);
    let out = refit_restored_frame(win, old, new, mon, true).expect("must refit");
    assert_eq!(out.bottom, 1006);
    assert_eq!(out.left, 200);
    assert_eq!(out.right, 1400);

    // Even when a restored window was slightly below `old` (e.g. from a previous theme glitch where cur == new),
    // forced clamp pulls it cleanly above the dock!
    let stuck = r(200, 300, 1400, 1070);
    let out2 = refit_restored_frame(stuck, new, new, mon, true).expect("forced clamp must lift window off dock");
    assert!(out2.bottom <= new.bottom, "window must not stay under dock: {out2:?}");
    assert_eq!(out2.bottom - out2.top, stuck.bottom - stuck.top, "window height preserved when it fits");
}

#[test]
fn theme_switch_handles_top_bar_left_bar_and_right_bar() {
    let mon = r(0, 0, 1920, 1080);
    // Bottom dock -> Top bar (44 px) + Dock (72 px)
    let old = r(0, 0, 1920, 1020);
    let new = r(0, 44, 1920, 1008);
    let win = r(100, 0, 1000, 1020);
    let out = refit_restored_frame(win, old, new, mon, true).expect("must fit between top bar and dock");
    assert_eq!(out.top, 44);
    assert_eq!(out.bottom, 1008);

    // Left bar (56 px): window on left edge shifts right cleanly.
    let left_new = r(56, 0, 1920, 1080);
    let out_l = refit_restored_frame(r(0, 100, 800, 700), r(0, 0, 1920, 1080), left_new, mon, true).unwrap();
    assert_eq!(out_l.left, 56);
    assert!(out_l.right <= 1920);
}

#[test]
fn fullscreen_windows_are_never_touched() {
    let mon = r(0, 0, 1920, 1080);
    let fs = r(0, 0, 1920, 1080);
    let old = r(0, 0, 1920, 1080);
    let new = r(0, 0, 1920, 1006);
    assert!(is_fullscreen_rect(fs, mon));
    assert!(is_fullscreen_window(WS_POPUP.0, false, fs, mon), "borderless fullscreen game");
    assert!(is_fullscreen_window(WS_POPUP.0, true, fs, mon), "F11 fullscreen without caption/thickframe");
    assert!(!is_fullscreen_window(WS_OVERLAPPEDWINDOW.0, true, fs, mon), "maximized normal app under auto-hide");
    assert_eq!(refit_restored_frame(fs, old, new, mon, true), None);
    assert_eq!(refit_maximized_rect(fs, fs, old, new, mon, true), None);
}

#[test]
fn maximized_window_refits_on_work_area_change_and_forced_repair() {
    let mon = r(0, 0, 1920, 1080);
    let old = r(0, 0, 1920, 1040);
    let new = r(0, 0, 1920, 1004);
    // Typical Win32 maximized window with 8 px invisible resize border on every side.
    let rc = r(-8, -8, 1928, 1048);
    let frame = r(0, 0, 1920, 1040);
    let out = refit_maximized_rect(rc, frame, old, new, mon, false).expect("maximized must shrink to new work area");
    assert_eq!(out, r(-8, -8, 1928, 1012));

    // Maximized window coming out of auto-hide (`frame == mon` or `mon - 2px`) MUST refit to new work area!
    let autohide_rc = r(-8, -8, 1928, 1088);
    let autohide_frame = r(0, 0, 1920, 1080);
    let split_new = r(0, 48, 1920, 1004);
    let out_ah = refit_maximized_rect(autohide_rc, autohide_frame, mon, split_new, mon, false)
        .expect("maximized app from auto-hide must shrink between top bar and dock");
    assert_eq!(out_ah, r(-8, 40, 1928, 1012));

    // True fullscreen stays untouched; stuck maximized window covering dock gets repaired even when `old == new`.
    assert_eq!(refit_maximized_rect(autohide_rc, autohide_frame, new, new, mon, true), None, "true fullscreen stays untouched");
    let stuck_rc2 = r(-8, -8, 1928, 1048);
    let stuck_frame2 = r(0, 0, 1920, 1040);
    let repaired = refit_maximized_rect(stuck_rc2, stuck_frame2, new, new, mon, false).expect("stuck maximized repaired");
    assert_eq!(repaired, r(-8, -8, 1928, 1012));
}

#[test]
fn secondary_monitor_negative_coords_supported() {
    let mon2 = r(-1920, 0, 0, 1080);
    let old2 = r(-1920, 0, 0, 1080);
    let new2 = r(-1920, 0, 0, 1010);
    let win2 = r(-1600, 200, -400, 1060);
    let out = refit_restored_frame(win2, old2, new2, mon2, true).expect("secondary monitor window clamped");
    assert_eq!(out.bottom, 1010);
    assert_eq!(out.left, -1600);
}
