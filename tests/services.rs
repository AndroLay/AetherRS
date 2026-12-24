//! Services (src/admin/services.rs). Only reading: no test starts, stops, or changes a service.

use aether_rs::admin::services::*;

#[test]
fn the_program_is_found_in_its_command() {
    for (c, p) in [
        (r#""C:\Program Files\A b\s.exe" -run "x""#, r"C:\Program Files\A b\s.exe"),
        (r"C:\Windows\system32\svchost.exe -k netsvcs -p", r"C:\Windows\system32\svchost.exe"),
        (r"C:\Program Files\No marks\s.EXE /a", r"C:\Program Files\No marks\s.EXE"),
        ("", ""),
    ] {
        assert_eq!(program_of(c).to_string_lossy(), p);
    }
}

#[test]
fn changes_survive_being_written_down() {
    let c = Change { at: 1_798_081_221, name: "Spooler".into(), before: (2, true), after: (4, false) };
    assert_eq!(c.line(), "1798081221\tSpooler\t2L\t4");
    assert_eq!(Change::from_line(&c.line()), Some(c));
    for bad in ["", "x", "1\tSpooler\t2", "1\tSpooler\t0\t3", "1\t\t2\t3", "1\tA\t2\t3\t4"] {
        assert_eq!(Change::from_line(bad), None, "{bad}");
    }
}

#[test]
fn a_real_service_tells_about_itself() {
    let d = details("RpcSs").unwrap();
    assert!(!d.display.is_empty() && !d.about.is_empty());
    assert!(d.program.to_string_lossy().to_lowercase().ends_with("svchost.exe"));
    assert_eq!((d.start, d.state), (2, 4), "automatic and running");
    assert!(d.needed_by.len() > 10 && d.needs.iter().any(|n| n.eq_ignore_ascii_case("DcomLaunch")));
    assert!(details("No such service here").is_err());
}

#[test]
fn what_windows_needs_is_never_touched() {
    assert!(vital("RpcSs") && vital("usermanager") && !vital("Spooler"));
    assert!(stop("RpcSs").is_err());
    let file = std::env::temp_dir().join(format!("aether-services-{}.txt", std::process::id()));
    assert!(set_start("RpcSs", aether_rs::admin::data::StartType::Disabled, false, &file).is_err());
    assert!(!file.exists(), "nothing was even noted");
}
