//! stopHosts= in [shell] of settings.ini: only in shell mode, called every 10 s from the T_STATUS timer.
use windows::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{GetCurrentProcessId, OpenProcess, PROCESS_TERMINATE, TerminateProcess};
use aether_shell_rt::prefs::ini_string;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{SHELL_MODE, explorer_up};
use crate::stophosts::{
    W12STOP_COUNT, W12STOP_DISABLE, W12STOP_LIMIT, W12STOP_TERMINATE, W12StopState, w12_stop_decide, w12_stop_index,
    w12_stop_name, w12_stop_parse, w12_stop_reset,
};

/// The first `W12StopState`; a constant, so that it can be used in a static.
const STOP_EMPTY: W12StopState = W12StopState {
    at: [[0; W12STOP_LIMIT]; W12STOP_COUNT],
    used: [0; W12STOP_COUNT],
    off: [false; W12STOP_COUNT],
};

// The names accepted, their number, their state, and whether they were loaded.
static STOP_IDX: SyncCell<Cell<[i32; W12STOP_COUNT]>> = SyncCell::new(Cell::new([0; W12STOP_COUNT]));
static STOP_N: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static STOP_ST: SyncCell<Cell<W12StopState>> = SyncCell::new(Cell::new(STOP_EMPTY));
static STOP_LOADED: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static STOP_RAW: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));

/// Is stopHosts= different from the last look?
fn names_changed(raw_str: &str) -> bool {
    let mut prev = STOP_RAW.borrow_mut();
    if *prev != raw_str {
        *prev = raw_str.to_string();
        return true;
    }
    false
}

/// Number of names accepted from stopHosts= (at most W12STOP_COUNT).
fn stop_count() -> usize {
    (STOP_N.get().max(0) as usize).min(W12STOP_COUNT)
}

/// Is whitelist entry `idx` one of the accepted names?
fn stop_listed(idx: i32) -> bool {
    let n = stop_count();
    let arr = STOP_IDX.get();
    arr[..n].contains(&idx)
}

/// Looks at the processes of this session; `None` when the session or the snapshot can't be read. While an Office
/// program that uses SDXHelper runs, SDXHelper isn't ended.
const OFFICE_APPS: [&str; 8] = [
    "winword.exe", "excel.exe", "powerpnt.exe", "outlook.exe", "onenote.exe", "msaccess.exe", "mspub.exe", "olk.exe",
];

fn stop_scan() -> Option<([[u32; 16]; W12STOP_COUNT], [usize; W12STOP_COUNT], bool)> {
    let mut pids = [[0u32; 16]; W12STOP_COUNT];
    let mut hit_n = [0usize; W12STOP_COUNT];
    let mut office = false;
    unsafe {
        let mut my_sess = 0u32;
        ProcessIdToSessionId(GetCurrentProcessId(), &mut my_sess).ok()?;
        let snap = match CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            Ok(h) if h != INVALID_HANDLE_VALUE => h,
            _ => return None,
        };
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                if !office {
                    let n = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
                    let exe = String::from_utf16_lossy(&pe.szExeFile[..n]).to_ascii_lowercase();
                    office = OFFICE_APPS.contains(&exe.as_str());
                }
                let idx = w12_stop_index(&pe.szExeFile);
                let ix = idx as usize;
                if idx >= 0 && ix < W12STOP_COUNT && stop_listed(idx) && hit_n[ix] < 16 {
                    let mut s = 0u32;
                    if ProcessIdToSessionId(pe.th32ProcessID, &mut s).is_ok() && s == my_sess {
                        pids[ix][hit_n[ix]] = pe.th32ProcessID;
                        hit_n[ix] += 1;
                    }
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        Some((pids, hit_n, office))
    }
}

/// `false` when the process can't be opened or ended.
fn stop_kill(pid: u32) -> bool {
    unsafe {
        match OpenProcess(PROCESS_TERMINATE, false, pid) {
            Ok(h) => {
                let ok = TerminateProcess(h, 1).is_ok();
                let _ = CloseHandle(h);
                ok
            }
            Err(_) => false,
        }
    }
}

/// Every 10 s from the T_STATUS timer; does nothing outside shell mode.
pub fn tick() {
    // The UWP host's hidden Explorer restarts these hosts; stopping them would only make it loop.
    if explorer_up() {
        return;
    }
    if !SHELL_MODE.get() {
        return;
    }
    const DEFAULT_STOP_HOSTS: &str = "SearchHost.exe,StartMenuExperienceHost.exe,ShellExperienceHost.exe,ShellHost.exe,CrossDeviceResume.exe,AppActions.exe";
    let raw_str = ini_string("shell", "stopHosts", DEFAULT_STOP_HOSTS, 512);
    let changed = names_changed(&raw_str);
    if !STOP_LOADED.get() || changed {
        STOP_LOADED.set(true);
        let mut st = STOP_ST.get();
        w12_stop_reset(&mut st);
        STOP_ST.set(st);
        let raw = to_wide_z(&raw_str);
        let mut idx = [0i32; W12STOP_COUNT];
        let mut rej = 0i32;
        let n = w12_stop_parse(&raw, &mut idx, Some(&mut rej));
        STOP_IDX.set(idx);
        STOP_N.set(n);
        if rej > 0 {
            log("stopHosts: names outside the allowed list are ignored");
        }
        if n > 0 {
            log(&format!("stopHosts active (shell mode): {} names", n));
        }
    }
    let n = stop_count();
    if n == 0 {
        return;
    }
    let idxs = STOP_IDX.get();
    let mut st = STOP_ST.get();
    if !idxs[..n].iter().any(|&ix| !st.off[ix as usize]) {
        return; // every name is switched off: nothing to look for
    }
    let Some((pids, hit_n, office)) = stop_scan() else {
        return;
    };
    let now = unsafe { GetTickCount64() };
    for &idx in &idxs[..n] {
        let ix = idx as usize;
        if hit_n[ix] == 0 {
            continue;
        }
        let name = w12_stop_name(idx).unwrap_or("");
        if office && name == "SDXHelper.exe" {
            continue; // Office is in use: leave its helper alone
        }
        let act = w12_stop_decide(&mut st, idx, now);
        if act == W12STOP_TERMINATE {
            for &pid in &pids[ix][..hit_n[ix]] {
                let ok = stop_kill(pid);
                log(&format!(
                    "stopHosts: {} pid {} {}",
                    name,
                    pid,
                    if ok { "stopped" } else { "could not be stopped" }
                ));
            }
        } else if act == W12STOP_DISABLE {
            log(&format!(
                "stopHosts: {} appeared {} times in 10 minutes; this name is off until the next sign-in",
                name, W12STOP_LIMIT
            ));
        }
    }
    STOP_ST.set(st);
}
