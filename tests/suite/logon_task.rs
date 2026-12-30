//! The task that starts AetherRS at sign-in (src/logon_task.rs): only its text, nothing is created.

use aether_shell_core::takeover::logon_task::definition;

#[test]
fn it_runs_on_battery_without_a_limit_and_without_more_rights() {
    let x = definition(r"PC\Ann", r"C:\A\aetherboot.exe", r"C:\A");
    for part in [
        "<DisallowStartIfOnBatteries>false<",
        "<StopIfGoingOnBatteries>false<",
        "<ExecutionTimeLimit>PT0S<",
        "<Priority>4<",
        "<RunLevel>LeastPrivilege<",
        "<LogonType>InteractiveToken<",
        "<Arguments>--switch --login --task<",
    ] {
        assert!(x.contains(part), "{part}");
    }
    assert_eq!(x.matches(r"<UserId>PC\Ann</UserId>").count(), 2, "only this account starts it, and as itself");
}

#[test]
fn names_with_special_signs_stay_text() {
    let x = definition("PC\\R&D <x>", r"C:\R&D\aetherboot.exe", r"C:\R&D");
    assert!(x.contains(r"<Command>C:\R&amp;D\aetherboot.exe</Command>"));
    assert!(x.contains("PC\\R&amp;D &lt;x&gt;"));
}
