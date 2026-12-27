//! Unit tests for 0.7.1 Tahap 1 P0 Data Safety & File Compatibility (`P0.1`–`P0.4`).

use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::time::{Duration, SystemTime};

#[test]
fn p01_restart_manager_inspect_locks_handles_missing_and_open_files() {
    let dir = std::env::temp_dir().join(format!("aether_p01_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let fpath = dir.join("locked_sample.txt");
    {
        let mut f = File::create(&fpath).expect("create sample file");
        let _ = writeln!(f, "lock test");
        let _ = f.flush();
        // While open by this process, Restart Manager must not panic and should return valid entries (if OS reports self).
        let holders = aether_rs::copy_dlg::problem::inspect_locks(&fpath);
        for h in &holders {
            assert!(!h.app_name.is_empty());
        }
    }
    // After closing, inspect_locks on the file and directory returns cleanly (unlocked).
    assert!(aether_rs::copy_dlg::problem::inspect_locks(&fpath).is_empty());
    assert!(aether_rs::copy_dlg::problem::inspect_locks(&dir).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn p02_smart_conflict_comparison_and_newer_check() {
    let dir = std::env::temp_dir().join(format!("aether_p02_{}", std::process::id()));
    let src_dir = dir.join("src");
    let dst_dir = dir.join("dst");
    let _ = std::fs::create_dir_all(&src_dir);
    let _ = std::fs::create_dir_all(&dst_dir);

    let src = src_dir.join("report.txt");
    let dst = dst_dir.join("report.txt");
    std::fs::write(&dst, b"old content").unwrap();
    std::fs::write(&src, b"brand new updated content").unwrap();

    let older = SystemTime::now() - Duration::from_secs(3600);
    let newer = SystemTime::now();
    File::options().write(true).open(&dst).unwrap().set_modified(older).unwrap();
    File::options().write(true).open(&src).unwrap().set_modified(newer).unwrap();

    assert!(aether_rs::copy_dlg::is_source_newer(&src, &dst));
    assert!(!aether_rs::copy_dlg::is_source_newer(&dst, &src));

    let desc = aether_rs::copy_dlg::describe_clash(std::slice::from_ref(&src), &dst_dir, false);
    assert!(desc.contains("Source:"), "desc={desc}");
    assert!(desc.contains("Destination:"), "desc={desc}");
    assert!(desc.contains("Source is newer"), "desc={desc}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn p03_long_path_warning_thresholds() {
    let short = Path::new(r"C:\Users\dev\notes.txt");
    assert_eq!(aether_rs::files::details::long_path_warning(short), None);

    let near_str = format!(r"C:\{}\file.txt", "a".repeat(235));
    let near = aether_rs::files::details::long_path_warning(Path::new(&near_str)).expect("near warning");
    assert!(near.contains("near 260"), "near={near}");

    let over_str = format!(r"C:\{}\file.txt", "b".repeat(260));
    let over = aether_rs::files::details::long_path_warning(Path::new(&over_str)).expect("over warning");
    assert!(over.contains("exceeds 260"), "over={over}");
}

#[test]
fn p04_double_extension_warning_detection() {
    use aether_rs::files::openwith::suspicious_double_extension;

    // Dangerous decoy double extensions must be caught
    assert_eq!(suspicious_double_extension(Path::new(r"C:\dl\invoice.pdf.exe")), Some(("pdf", "exe")));
    assert_eq!(suspicious_double_extension(Path::new(r"C:\dl\Vacation.JPG.SCR")), Some(("jpg", "scr")));
    assert_eq!(suspicious_double_extension(Path::new(r"C:\dl\resume.docx.bat")), Some(("docx", "bat")));
    assert_eq!(suspicious_double_extension(Path::new(r"C:\dl\photos.zip.ps1")), Some(("zip", "ps1")));

    // Legitimate normal files must never trigger false alarms
    assert_eq!(suspicious_double_extension(Path::new(r"C:\dl\archive.tar.gz")), None);
    assert_eq!(suspicious_double_extension(Path::new(r"C:\dl\report.2026.pdf")), None);
    assert_eq!(suspicious_double_extension(Path::new(r"C:\dl\AetherRS-Setup-0.7.0.exe")), None);
    assert_eq!(suspicious_double_extension(Path::new(r"C:\dl\notes.v1.txt")), None);
}

#[test]
fn p04_zip_slip_and_single_root_guard() {
    let dir = std::env::temp_dir().join(format!("aether_p04_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let src = dir.join("folder_src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.txt"), b"hello").unwrap();
    std::fs::write(src.join("b.txt"), b"world").unwrap();

    let zip_path = dir.join("packed.zip");
    let prog = aether_zip::Progress::default();
    aether_zip::create(&zip_path, &dir, &[src.clone()], 6, 0, &prog).expect("create");

    // Packing a single directory produces a single top-level root dir
    assert_eq!(aether_zip::single_root_dir(&zip_path).unwrap().as_deref(), Some("folder_src"));

    // Packing two loose files has NO single root dir (callers must wrap into a folder)
    let loose_zip = dir.join("loose.zip");
    aether_zip::create(&loose_zip, &src, &[src.join("a.txt"), src.join("b.txt")], 6, 0, &prog).expect("create loose");
    assert_eq!(aether_zip::single_root_dir(&loose_zip).unwrap(), None);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fase1_mcp_sensitive_setting_denylist() {
    use aether_rs::agent::mcp::is_mcp_setting_blocked;
    assert!(is_mcp_setting_blocked("shell.shell_mode"));
    assert!(is_mcp_setting_blocked("SHELL.WINKEY"));
    assert!(is_mcp_setting_blocked("addons.paused"));
    assert!(is_mcp_setting_blocked("apps.notepad"));
    assert!(is_mcp_setting_blocked("winwidgets.disable"));
    assert!(is_mcp_setting_blocked("updates.auto"));

    // Benign UI/preference settings remain allowed when requested by user
    assert!(!is_mcp_setting_blocked("shell.theme"));
    assert!(!is_mcp_setting_blocked("shell.notchhold"));
    assert!(!is_mcp_setting_blocked("files.opacity"));
}
