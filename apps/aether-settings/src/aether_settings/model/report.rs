//! The report for a problem, without names of the user or the PC.

use std::path::Path;


use crate::aether_settings::model::backup::backup_file_path;
use crate::aether_settings::model::modules::live_status_signature;
use crate::aether_settings::model::store::Store;

/// Strip user profile paths, user name, and computer name from a diagnostic log line (U1).
pub fn sanitize_diag_line(line: &str, user: &str, computer: &str, profile: &str) -> String {
    let mut s = line.to_string();
    if !profile.is_empty() {
        s = replace_ci(&s, profile, "<USERPROFILE>");
    }
    if !user.is_empty() && user.len() >= 2 {
        s = replace_ci(&s, &format!("\\{user}\\"), "\\<USER>\\");
        s = replace_ci(&s, &format!("/{user}/"), "/<USER>/");
    }
    if !computer.is_empty() && computer.len() >= 2 {
        s = replace_ci(&s, computer, "<PC>");
    }
    aether_core::diag::redact_sensitive(&s)
}

fn replace_ci(haystack: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() {
        return haystack.to_string();
    }
    let low_h = haystack.to_ascii_lowercase();
    let low_n = needle.to_ascii_lowercase();
    let mut out = String::with_capacity(haystack.len());
    let mut i = 0;
    while let Some(pos) = low_h[i..].find(&low_n) {
        out.push_str(&haystack[i..i + pos]);
        out.push_str(replacement);
        i += pos + needle.len();
    }
    out.push_str(&haystack[i..]);
    out
}

fn process_memory_line(exe_name: &str) -> String {
    use windows::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: read-only process snapshot and memory counter query.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return format!("{exe_name}: unavailable");
        };
        if snap == INVALID_HANDLE_VALUE {
            return format!("{exe_name}: unavailable");
        }
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = Vec::new();
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                let n = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
                let name = String::from_utf16_lossy(&pe.szExeFile[..n]);
                if name.eq_ignore_ascii_case(exe_name) {
                    if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pe.th32ProcessID) {
                        let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
                            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                            ..Default::default()
                        };
                        if K32GetProcessMemoryInfo(h, (&raw mut pmc).cast(), pmc.cb).as_bool() {
                            found.push(format!(
                                "pid={} private={:.1}MB workingSet={:.1}MB",
                                pe.th32ProcessID,
                                pmc.PrivateUsage as f64 / (1024.0 * 1024.0),
                                pmc.WorkingSetSize as f64 / (1024.0 * 1024.0)
                            ));
                        }
                        let _ = CloseHandle(h);
                    }
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        if found.is_empty() {
            format!("{exe_name}: not running")
        } else {
            format!("{exe_name}: {}", found.join("; "))
        }
    }
}

pub(crate) fn export_diag_report(dir: &Path) -> String {
    if let Ok(zip) = aether_shell_core::takeover::diag_bundle::export_diagnostic_bundle(None) {
        return format!(
            "Saved privacy-safe diagnostic bundle to Desktop: {}",
            zip.file_name().unwrap_or_default().to_string_lossy()
        );
    }
    let user = std::env::var("USERNAME").unwrap_or_default();
    let computer = std::env::var("COMPUTERNAME").unwrap_or_default();
    let profile = std::env::var("USERPROFILE").unwrap_or_default();
    let store = Store::new();
    let mode = store.get("shell", "mode").unwrap_or_else(|| "aether".into());
    let stop_hosts = store.get("shell", "stopHosts").unwrap_or_default();
    let theme = store.get("shell", "theme").unwrap_or_default();
    let lang = store.get("shell", "lang").unwrap_or_default();
    let ver = crate::version::display_full();
    // SAFETY: GetSystemMetrics has no preconditions.
    let monitors = unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CMONITORS)
    };
    let mut report = String::new();
    report.push_str("AetherRS Privacy-Safe Diagnostic Report\n");
    report.push_str("=======================================\n");
    report.push_str("Note: Personal names, user profile paths, and computer name are redacted.\n");
    report.push_str("Nothing is sent automatically; review before sharing.\n\n");
    report.push_str(&format!("Version: {ver}\n"));
    report.push_str(&format!("Shell mode: {mode}\n"));
    report.push_str(&format!("Theme: {theme} | Language: {lang}\n"));
    report.push_str(&format!("Monitors: {monitors}\n"));
    let (sh_run, exp_run, _, _) = live_status_signature();
    report.push_str(&format!("Shell running: {sh_run} | Explorer running: {exp_run}\n"));
    report.push_str(&format!("Windows Widgets policy: {:?}\n", crate::win_widgets_policy::state()));
    report.push_str(&format!("Game Bar enabled: {}\n", aether_shell_core::programs::gamebar::is_enabled()));
    report.push_str(&format!("stopHosts: {stop_hosts}\n\n"));
    report.push_str("Memory snapshot (U2)\n--------------------\n");
    report.push_str(&format!("{}\n", process_memory_line("aethershell.exe")));
    report.push_str(&format!("{}\n", process_memory_line("aethersettings.exe")));
    report.push_str(&format!("{}\n\n", process_memory_line("aetherfiles.exe")));
    report.push_str("Recent boot.log (last 80 sanitized lines)\n-----------------------------------------\n");
    if let Ok(raw) = std::fs::read_to_string(dir.join("boot.log")) {
        let lines: Vec<&str> = raw.lines().collect();
        let start = lines.len().saturating_sub(80);
        for l in &lines[start..] {
            report.push_str(&sanitize_diag_line(l, &user, &computer, &profile));
            report.push('\n');
        }
    } else {
        report.push_str("(no boot.log found)\n");
    }
    let out = backup_file_path().parent().unwrap_or(dir).join("AetherRS-diagnostic.txt");
    match std::fs::write(&out, report) {
        Ok(()) => format!("Saved privacy-safe report to Desktop: {}", out.file_name().unwrap_or_default().to_string_lossy()),
        Err(e) => format!("Could not save diagnostic report: {e}"),
    }
}
