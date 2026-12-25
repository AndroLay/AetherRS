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

#[test]
fn v31_command_template_expansion_and_openwith_loop_guard() {
    use aether_rs::files::openwith::{
        expand_command_template, is_looping_openwith_target, should_show_openwith_submenu,
    };

    let csv = Path::new(r"C:\Users\tester\Documents\sales report.csv");
    // Standard Office/Excel style command with flags + quoted "%1"
    let (exe, args) = expand_command_template(
        r#""C:\Program Files\Microsoft Office\root\Office16\EXCEL.EXE" /e "%1""#,
        csv,
    )
    .expect("Office command must expand");
    assert_eq!(exe, r"C:\Program Files\Microsoft Office\root\Office16\EXCEL.EXE");
    assert_eq!(args, r#"/e "C:\Users\tester\Documents\sales report.csv""#);

    // Unquoted path with %L placeholder
    let (exe2, args2) = expand_command_template(r"C:\Windows\System32\notepad.exe %L", csv).unwrap();
    assert_eq!(exe2, r"C:\Windows\System32\notepad.exe");
    assert_eq!(args2, r#""C:\Users\tester\Documents\sales report.csv""#);

    // Command without placeholder appends quoted file path cleanly
    let (exe3, args3) = expand_command_template(r#""C:\Program Files\App\viewer.exe" --new-window"#, csv).unwrap();
    assert_eq!(exe3, r"C:\Program Files\App\viewer.exe");
    assert_eq!(args3, r#"--new-window "C:\Users\tester\Documents\sales report.csv""#);

    // Loop guards: NEVER allow OpenWith.exe, OpenAs_RunDLL, or aetherfiles --openwith to self-loop!
    assert!(is_looping_openwith_target(r"C:\Windows\System32\OpenWith.exe"));
    assert!(is_looping_openwith_target(r"rundll32.exe shell32.dll,OpenAs_RunDLL %1"));
    assert!(is_looping_openwith_target(r#""C:\Users\tester\AppData\Local\AetherRS\aetherfiles.exe" --openwith "%1""#));
    assert_eq!(expand_command_template(r"C:\Windows\System32\OpenWith.exe %1", csv), None);
    assert_eq!(expand_command_template(r"rundll32.exe shell32.dll,OpenAs_RunDLL %1", csv), None);
    assert_eq!(
        expand_command_template(r#""C:\AetherRS\aetherfiles.exe" --openwith "%1""#, csv),
        None
    );

    // Submenu visibility rule: unknown extension with zero compatible apps -> no flyout (opens dialog directly)
    let unknown = Path::new(r"C:\test\sample.aetherunknown999xyz");
    assert!(!should_show_openwith_submenu(unknown, &[]));
}
