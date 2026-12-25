//! Pure unit tests for Tahap 1 V1 (process separation & startup command) and V4 (livewall perf/pause logic).

use aether_rs::aether_settings::model::{
    startup_command_for, DESKTOP_SHELL_PROCESSES, USER_APP_PROCESSES,
};
use aether_rs::livewall::rest::{rest_with, PauseAction, PauseMode, PerfMode, Seen, Why};
use std::path::Path;

#[test]
fn v1_shell_daemons_and_user_apps_never_overlap() {
    for &daemon in DESKTOP_SHELL_PROCESSES {
        for &(app, _) in USER_APP_PROCESSES {
            assert!(
                !daemon.eq_ignore_ascii_case(app),
                "process {daemon} must not be in both DESKTOP_SHELL_PROCESSES and USER_APP_PROCESSES"
            );
        }
    }
    assert!(USER_APP_PROCESSES.iter().any(|(e, _)| e.eq_ignore_ascii_case("aethernotepad.exe")));
    assert!(USER_APP_PROCESSES.iter().any(|(e, _)| e.eq_ignore_ascii_case("aetherfiles.exe")));
    assert!(USER_APP_PROCESSES.iter().any(|(e, _)| e.eq_ignore_ascii_case("aethercopy.exe")));
    assert!(USER_APP_PROCESSES.iter().any(|(e, _)| e.eq_ignore_ascii_case("aetherrecorder.exe")));
}

#[test]
fn v1_startup_command_matches_shell_mode() {
    let dir = Path::new(r"C:\AetherRS");
    assert_eq!(
        startup_command_for(dir, true),
        r#""C:\AetherRS\aetherboot.exe" --switch --login"#
    );
    assert_eq!(
        startup_command_for(dir, false),
        r#""C:\AetherRS\aethershell.exe""#
    );
}

#[test]
fn v4_perf_and_focus_pause_modes() {
    assert_eq!(PerfMode::parse("ram"), PerfMode::RamEfficient);
    assert_eq!(PerfMode::parse("balanced"), PerfMode::Balanced);
    assert_eq!(PerfMode::parse("gpu"), PerfMode::GpuAccelerated);
    assert_eq!(PauseMode::parse("focus"), PauseMode::AppFocused);
    assert_eq!(PauseMode::parse("explorer"), PauseMode::ExplorerFocused);
    assert_eq!(PauseMode::parse("fullscreen"), PauseMode::FullscreenOnly);
    assert_eq!(PauseMode::parse("idle"), PauseMode::Idle);
    assert_eq!(PauseAction::parse("sleep"), PauseAction::Sleep);
    assert_eq!(PauseAction::parse("freeze"), PauseAction::Freeze);

    let mut s = Seen::default();
    s.app_focused = true;
    assert_eq!(rest_with(&s, false, PauseMode::AppFocused), Some(Why::AppFocused));
    assert_eq!(rest_with(&s, false, PauseMode::FullscreenOnly), None);

    s.explorer_focused = true;
    assert_eq!(rest_with(&s, false, PauseMode::ExplorerFocused), Some(Why::ExplorerFocused));

    s.app_focused = false;
    s.explorer_focused = false;
    s.idle = true;
    assert_eq!(rest_with(&s, false, PauseMode::Idle), Some(Why::Idle));
    assert_eq!(rest_with(&s, false, PauseMode::Always), None);
}
