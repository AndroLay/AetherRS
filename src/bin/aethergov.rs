//! AetherRS's resource guard: sets EcoQoS, memory priority and GPU priority of background processes when many
//! programs are open. No administrator rights: only this account's processes are changed; Windows refuses system
//! processes and they are skipped. Log: Documents\optimasi-backup\governor-log.txt
//! Usage: aethergov.exe [status|scan|test|apply|restore|run|install|uninstall]. `run --hidden` is what the sign-in
//! task uses (it hides the console window).

#![allow(non_snake_case, dead_code)]

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::mem::{size_of, zeroed};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM};
use windows::Win32::System::Console::GetConsoleWindow;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{
    GetPerformanceInfo, GetProcessMemoryInfo, PERFORMANCE_INFORMATION, PROCESS_MEMORY_COUNTERS,
    PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{
    GetProcessInformation, GetProcessTimes, OpenProcess, SetProcessInformation,
    MEMORY_PRIORITY, MEMORY_PRIORITY_INFORMATION, PROCESS_ACCESS_RIGHTS,
    PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_STATE, ProcessMemoryPriority,
    ProcessPowerThrottling,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, GetWindow, GetWindowThreadProcessId, IsWindowVisible,
    ShowWindow, GW_OWNER, SW_HIDE,
};

use aether_rs::gov_logic::{never_list, GovernorConfig, GovernorProfile, Work, GB};
use aether_rs::log::{exe_dir, timestamp};

// D3DKMT lives in gdi32.dll; the Wdk module is not enabled in Cargo.toml, so it is declared here.
#[link(name = "gdi32")]
extern "system" {
    fn D3DKMTSetProcessSchedulingPriorityClass(h: *mut c_void, class: i32) -> i32;
    fn D3DKMTGetProcessSchedulingPriorityClass(h: *mut c_void, class: *mut i32) -> i32;
}

const ACCESS: u32 = 0x1600; // SET_INFORMATION | QUERY_INFORMATION | QUERY_LIMITED_INFORMATION
const STEP_DOWN_AFTER: u32 = 3; // consecutive quiet rounds before stepping down
const TIER_NAMES: [&str; 3] = ["normal", "pressure", "emergency"];
const TASK_NAME: &str = "AetherRS-ResourceGovernor";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn ini_path() -> PathBuf {
    exe_dir().join("settings.ini")
}

fn load_config() -> GovernorConfig {
    GovernorConfig::load_from_ini(&ini_path())
}

fn is_fullscreen_busy() -> bool {
    use windows::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    unsafe {
        matches!(
            SHQueryUserNotificationState(),
            Ok(QUNS_RUNNING_D3D_FULL_SCREEN) | Ok(QUNS_BUSY)
        )
    }
}

// Never limited (process names in lower case, without .exe)
const EXEMPT: &[&str] = &[
    "explorer", "shellexperiencehost", "startmenuexperiencehost", "searchhost", "textinputhost",
    "applicationframehost", "sihost", "ctfmon", "audiodg", "aethershell", "aetherfiles",
    "aethertaskmgr", "aethersettings", "suhuaman",
    "robloxplayerbeta", "minecraft.windows", "powershell", "pwsh", "conhost", "windowsterminal",
    // Games, launchers and anti-cheat programs (vgc is Riot Vanguard). They never get EcoQoS or a low priority, not
    // even in the background (e.g. after Alt+Tab out of a game).
    "gamelaunchhelper", "robloxcrashhandler", "hyp", "hyphelper", "steam", "steamwebhelper", "prismlauncher",
    "javaw", "terraria", "wallpaper32", "wallpaper64", "vgc",
    // Printing: these hand pages of every program to the printer.
    "splwow64", "printisolationhost",
];

const TASK_TEMPLATE: &str = r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>AetherRS resource guard: EcoQoS, memory and GPU priority for background processes while many programs are open. Needs no administrator rights.</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>__USER__</UserId>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>__USER__</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
    <RestartOnFailure>
      <Interval>PT1M</Interval>
      <Count>3</Count>
    </RestartOnFailure>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>__EXE__</Command>
      <Arguments>run --hidden</Arguments>
    </Exec>
  </Actions>
</Task>
"#;

// ---------- helpers ----------

fn log_dir() -> PathBuf {
    let dir = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(exe_dir)
        .join("AetherRS")
        .join("logs");
    let _ = fs::create_dir_all(&dir);
    dir
}

fn note(text: &str) {
    if let Ok(mut f) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_dir().join("governor.log"))
    {
        let _ = writeln!(f, "{} | {}", timestamp(), text);
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn task_exists() -> bool {
    Command::new("schtasks")
        .args(["/Query", "/TN", TASK_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

// ---------- processes ----------

struct Proc {
    pid: u32,
    parent: u32,
    name: String, // lower case without .exe, like ProcessName in PowerShell
}

fn list_processes() -> Vec<Proc> {
    let mut found = Vec::new();
    unsafe {
        let snap = match CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            Ok(h) => h,
            Err(_) => return found,
        };
        let mut pe: PROCESSENTRY32W = zeroed();
        pe.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                let len = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
                let name = String::from_utf16_lossy(&pe.szExeFile[..len]).to_lowercase();
                let name = name.strip_suffix(".exe").unwrap_or(&name).to_string();
                found.push(Proc { pid: pe.th32ProcessID, parent: pe.th32ParentProcessID, name });
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    found.retain(|p| p.pid > 4);
    found
}

fn focused_name(procs: &[Proc]) -> String {
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid as *mut u32));
    }
    procs
        .iter()
        .find(|p| p.pid == pid)
        .map(|p| p.name.clone())
        .unwrap_or_default()
}

fn open_process(pid: u32) -> Option<HANDLE> {
    unsafe { OpenProcess(PROCESS_ACCESS_RIGHTS(ACCESS), false, pid).ok() }
}

fn close(h: HANDLE) {
    unsafe {
        let _ = CloseHandle(h);
    }
}

// The start time (FILETIME) is part of the cache key, so that a reused PID doesn't match by mistake
fn start_time(h: HANDLE) -> Option<u64> {
    let mut created: FILETIME = unsafe { zeroed() };
    let mut exited: FILETIME = unsafe { zeroed() };
    let mut kernel: FILETIME = unsafe { zeroed() };
    let mut user: FILETIME = unsafe { zeroed() };
    unsafe {
        GetProcessTimes(h, &mut created, &mut exited, &mut kernel, &mut user).ok()?;
    }
    Some(((created.dwHighDateTime as u64) << 32) | created.dwLowDateTime as u64)
}

// role: "background" = limited | "active" = has the focus or is exempt, not limited | anything else = back to the Windows default
fn set_state(h: HANDLE, role: &str, tier: usize, cfg: &GovernorConfig) -> bool {
    let (cm, sm, mem, gpu): (u32, u32, u32, i32) = match role {
        "background" => (
            if cfg.eco_qos { 1 } else { 0 },
            if cfg.eco_qos { 1 } else { 0 },
            if cfg.mem_priority { if tier >= 1 { 1 } else { 3 } } else { 5 },
            if cfg.gpu_priority { 1 } else { 2 },
        ),
        "active" => (1, 0, 5, 2),
        _ => (0, 0, 5, 2),
    };
    let ppt = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: cm,
        StateMask: sm,
    };
    let mi = MEMORY_PRIORITY_INFORMATION { MemoryPriority: MEMORY_PRIORITY(mem) };
    unsafe {
        if SetProcessInformation(
            h,
            ProcessPowerThrottling,
            &ppt as *const _ as *const c_void,
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
        .is_err()
        {
            return false;
        }
        let _ = SetProcessInformation(
            h,
            ProcessMemoryPriority,
            &mi as *const _ as *const c_void,
            size_of::<MEMORY_PRIORITY_INFORMATION>() as u32,
        );
        let _ = D3DKMTSetProcessSchedulingPriorityClass(h.0, gpu);
    }
    true
}

// Restores (EcoQoS, memory, GPU) for the test table
fn read_state(h: HANDLE) -> (String, u32, String) {
    let mut ppt = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, // has to be filled in when reading
        ControlMask: 0,
        StateMask: 0,
    };
    let mut mi = MEMORY_PRIORITY_INFORMATION { MemoryPriority: MEMORY_PRIORITY(0) };
    let mut g: i32 = -1;
    let (okp, rc) = unsafe {
        let okp = GetProcessInformation(
            h,
            ProcessPowerThrottling,
            &mut ppt as *mut _ as *mut c_void,
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
        .is_ok();
        let _ = GetProcessInformation(
            h,
            ProcessMemoryPriority,
            &mut mi as *mut _ as *mut c_void,
            size_of::<MEMORY_PRIORITY_INFORMATION>() as u32,
        );
        (okp, D3DKMTGetProcessSchedulingPriorityClass(h.0, &mut g as *mut i32))
    };
    let eco = if okp {
        format!("{}/{}", ppt.ControlMask, ppt.StateMask)
    } else {
        "failed".to_string()
    };
    let gpu = if rc == 0 { g.to_string() } else { format!("rc=0x{:08X}", rc as u32) };
    (eco, mi.MemoryPriority.0, gpu)
}

fn private_bytes(h: HANDLE) -> u64 {
    let mut pmc: PROCESS_MEMORY_COUNTERS_EX = unsafe { zeroed() };
    let cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    let ok = unsafe {
        GetProcessMemoryInfo(h, &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS, cb).is_ok()
    };
    if ok {
        pmc.PrivateUsage as u64
    } else {
        0
    }
}

// ---------- Memory and windows ----------

// Available memory = Standby + Free + Zero (what Task Manager calls "Available")
fn available_ram() -> Option<u64> {
    let mut pi: PERFORMANCE_INFORMATION = unsafe { zeroed() };
    let cb = size_of::<PERFORMANCE_INFORMATION>() as u32;
    pi.cb = cb;
    unsafe {
        GetPerformanceInfo(&mut pi as *mut _, cb).ok()?;
    }
    Some(pi.PhysicalAvailable as u64 * pi.PageSize as u64)
}

unsafe extern "system" fn collect_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let no_owner = GetWindow(hwnd, GW_OWNER).map(|o| o.0.is_null()).unwrap_or(true);
    if IsWindowVisible(hwnd).as_bool() && no_owner {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid as *mut u32));
        (*(lparam.0 as *mut HashSet<u32>)).insert(pid);
    }
    BOOL(1)
}

// PIDs (above 4) that own a visible top-level window. An approximation of MainWindowHandle.
fn open_windows() -> HashSet<u32> {
    let mut set: HashSet<u32> = HashSet::new();
    unsafe {
        let _ = EnumWindows(Some(collect_window), LPARAM(&mut set as *mut HashSet<u32> as isize));
    }
    set.retain(|&pid| pid > 4);
    set
}

fn tier_of(available: u64, window_count: usize, cfg: &GovernorConfig) -> usize {
    cfg.tier_for(available, window_count)
}

// ---------- one round ----------

struct RoundResult {
    tuned: u32,
    refused: u32,
}

/// What the programs are doing, from round to round.
struct Watch {
    seen: HashMap<(u32, u64), Work>,
    /// Programs that had the whole screen: games stay fast after Alt+Tab, whatever their name is.
    full_screen: HashSet<(u32, u64)>,
    never: Vec<String>,
    /// Names at work in this round.
    working: HashSet<String>,
}

fn load_never() -> Vec<String> {
    never_list(&aether_core::ini::IniStore::new().get("governor", "never").unwrap_or_default())
}

/// Does something ask Windows to keep the PC awake? Which program it is only an administrator can see.
fn kept_awake() -> bool {
    use windows::Win32::System::Power::{CallNtPowerInformation, SystemExecutionState, ES_SYSTEM_REQUIRED};
    let mut state = 0u32;
    // SAFETY: the answer is a ULONG with the stated size.
    let r = unsafe { CallNtPowerInformation(SystemExecutionState, None, 0, Some((&mut state as *mut u32).cast()), 4) };
    r.is_ok() && state & ES_SYSTEM_REQUIRED.0 != 0
}

/// (start time, processor time, bytes read and written)
fn work_of(h: HANDLE) -> Option<(u64, u64, u64)> {
    use windows::Win32::System::Threading::{GetProcessIoCounters, IO_COUNTERS};
    let (mut created, mut exited, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    let mut io = IO_COUNTERS::default();
    // SAFETY: every answer goes into our own variables.
    unsafe {
        GetProcessTimes(h, &mut created, &mut exited, &mut kernel, &mut user).ok()?;
        let _ = GetProcessIoCounters(h, &mut io);
    }
    let n = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
    Some((n(created), n(kernel) + n(user), io.ReadTransferCount + io.WriteTransferCount))
}

impl Watch {
    fn new() -> Self {
        Watch { seen: HashMap::new(), full_screen: HashSet::new(), never: load_never(), working: HashSet::new() }
    }

    fn look(&mut self, procs: &[Proc], secs: u64) {
        let awake = kept_awake();
        let mut fg = 0u32;
        if is_fullscreen_busy() {
            // SAFETY: a plain question to Windows.
            unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut fg)) };
        }
        let mut fresh = HashMap::with_capacity(self.seen.len() + 16);
        let mut full = HashSet::new();
        let before = std::mem::take(&mut self.working);
        for p in procs {
            let Some(h) = open_process(p.pid) else { continue };
            let found = work_of(h);
            close(h);
            let Some((start, cpu, disk)) = found else { continue };
            let key = (p.pid, start);
            // First seen: what it did before does not count.
            let w = self.seen.get(&key).copied().unwrap_or(Work { cpu, disk, ..Default::default() }).next(cpu, disk, secs, awake);
            if w.at_work() {
                self.working.insert(p.name.clone());
            }
            if p.pid == fg || self.full_screen.contains(&key) {
                full.insert(key);
            }
            fresh.insert(key, w);
        }
        self.seen = fresh;
        self.full_screen = full;
        let new: Vec<&str> = self.working.iter().filter(|n| !before.contains(*n)).map(String::as_str).collect();
        if !new.is_empty() {
            note(&format!("at work, not slowed down: {}", new.join(", ")));
        }
    }

    /// Programs of the same name work together, and a helper works for the program that started it.
    fn leave_alone(&self, p: &Proc, start: u64, procs: &HashMap<u32, String>) -> bool {
        let fast = |n: &str| self.working.contains(n) || self.never.iter().any(|x| x == n);
        fast(&p.name)
            || self.full_screen.contains(&(p.pid, start))
            || procs.get(&p.parent).is_some_and(|n| n != "explorer" && n != "aethershell" && fast(n))
    }
}

fn run_round(cache: &mut HashMap<(u32, u64), (u8, u8, u8)>, tier: usize, cfg: &GovernorConfig, watch: &mut Watch, secs: u64) -> RoundResult {
    let procs = list_processes();
    watch.look(&procs, secs);
    let names: HashMap<u32, String> = procs.iter().map(|p| (p.pid, p.name.clone())).collect();
    let focus = focused_name(&procs);
    let me = std::process::id();
    let mut fresh: HashMap<(u32, u64), (u8, u8, u8)> = HashMap::with_capacity(cache.len().max(32));
    let mut found = RoundResult { tuned: 0, refused: 0 };
    let flags_bits: u8 = (cfg.eco_qos as u8) | ((cfg.mem_priority as u8) << 1) | ((cfg.gpu_priority as u8) << 2);
    for p in procs.iter().filter(|p| p.pid != me) {
        let Some(h) = open_process(p.pid) else {
            found.refused += 1;
            continue;
        };
        let Some(started) = start_time(h) else {
            close(h);
            continue;
        };
        let key = (p.pid, started);
        // The app in use, what has or had the whole screen, programs at work, and the list above.
        let is_active = p.name == focus || EXEMPT.contains(&p.name.as_str()) || watch.leave_alone(p, started, &names);
        let role = if is_active { "active" } else { "background" };
        let want = (u8::from(is_active), tier as u8, flags_bits);
        let same = cache.get(&key) == Some(&want);
        fresh.insert(key, want);
        if !same {
            if set_state(h, role, tier, cfg) {
                found.tuned += 1;
            } else {
                found.refused += 1;
            }
        }
        close(h);
    }
    *cache = fresh;
    found
}

fn restore_all() -> u32 {
    let cfg = GovernorConfig::default();
    let me = std::process::id();
    let mut n = 0;
    for p in list_processes().iter().filter(|p| p.pid != me) {
        if let Some(h) = open_process(p.pid) {
            if set_state(h, "restored", 0, &cfg) {
                n += 1;
            }
            close(h);
        }
    }
    n
}

// ---------- commands ----------

fn cmd_status() {
    let cfg = load_config();
    let Some(available) = available_ram() else {
        println!("RAM: GetPerformanceInfo failed");
        return;
    };
    let window_count = open_windows().len();
    let t = tier_of(available, window_count, &cfg);
    println!("Profile                    : {}", cfg.profile.label());
    println!("Available RAM (incl. standby): {:.2} GB", available as f64 / GB as f64);
    println!("Open windows               : {window_count} (limit {})", cfg.window_threshold);
    println!("Current tier               : {}", TIER_NAMES[t]);
    println!(
        "Controls                   : EcoQoS={} Mem={} GPU={} Interval={}s",
        cfg.eco_qos, cfg.mem_priority, cfg.gpu_priority, cfg.interval_sec
    );
    let task_state = if task_exists() { "installed" } else { "not installed" };
    println!("Task at sign-in            : {task_state}");
    if let Ok(log) = fs::read_to_string(log_dir().join("governor.log")) {
        let rows: Vec<&str> = log.lines().collect();
        if !rows.is_empty() {
            println!("Latest log lines:");
            for b in &rows[rows.len().saturating_sub(5)..] {
                println!("{b}");
            }
        }
    }
}

fn cmd_scan() {
    let procs = list_processes();
    let focus = focused_name(&procs);
    let window_count = open_windows();
    let mut rows: Vec<(u64, u32, String)> = Vec::new();
    for p in &procs {
        let bytes = match open_process(p.pid) {
            Some(h) => {
                let m = private_bytes(h);
                close(h);
                m
            }
            None => 0,
        };
        rows.push((bytes, p.pid, p.name.clone()));
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0));
    println!("{:<28} {:>7} {:>7}  {:<7} {}", "Name", "PID", "MB", "Window", "Role");
    for (bytes, pid, name) in rows.iter().take(25) {
        let role = if *name == focus {
            "focus"
        } else if EXEMPT.contains(&name.as_str()) {
            "exempt"
        } else {
            "background"
        };
        let shown = if window_count.contains(pid) { "yes" } else { "-" };
        println!("{:<28} {:>7} {:>7}  {:<7} {}", name, pid, bytes / (1024 * 1024), shown, role);
    }
}

fn trial_on(h: HANDLE) -> String {
    let cfg = GovernorConfig::default();
    let mut out = String::from("Stage      Set    EcoQoS    Memory  GPU\n");
    let before = read_state(h);
    out += &format!("{:<10} {:<6} {:<9} {:<7} {}\n", "before", "-", before.0, before.1, before.2);
    for (stage, role) in [("background", "background"), ("active", "active"), ("restored", "restored")] {
        let set = set_state(h, role, 1, &cfg);
        let k = read_state(h);
        out += &format!("{:<10} {:<6} {:<9} {:<7} {}\n", stage, set, k.0, k.1, k.2);
    }
    out += "Expected: background 1/1, 1, 1 | active 1/0, 5, 2 | restored 0/0, 5, 2 (EcoQoS, Memory, GPU)\n";
    out
}

fn cmd_test() {
    // Our own dummy process (ping), ended after the test
    let mut child = match Command::new("ping")
        .args(["-n", "120", "127.0.0.1"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    {
        Ok(a) => a,
        Err(e) => {
            println!("The test process could not be started: {e}");
            return;
        }
    };
    sleep(Duration::from_millis(1500));
    match open_process(child.id()) {
        Some(h) => {
            print!("{}", trial_on(h));
            close(h);
        }
        None => println!("OpenProcess was refused for the test process"),
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn cmd_apply() {
    let cfg = load_config();
    if cfg.profile == GovernorProfile::Off {
        let n = restore_all();
        println!("Profile: Off | restored: {n} processes");
        return;
    }
    let Some(available) = available_ram() else {
        println!("GetPerformanceInfo failed");
        return;
    };
    let t = tier_of(available, open_windows().len(), &cfg);
    // Two looks: the first one only shows what the programs have done until now.
    let mut watch = Watch::new();
    watch.look(&list_processes(), 1);
    sleep(Duration::from_secs(1));
    watch.look(&list_processes(), 1);
    sleep(Duration::from_secs(1));
    let r = run_round(&mut HashMap::new(), t, &cfg, &mut watch, 1);
    println!("Profile: {} | Tier: {} | tuned: {} | skipped: {}", cfg.profile.label(), TIER_NAMES[t], r.tuned, r.refused);
}

fn cmd_restore() {
    let n = restore_all();
    note("Manual restore");
    println!("Restored: {n} processes");
}

fn hide_console() {
    unsafe {
        let _ = ShowWindow(GetConsoleWindow(), SW_HIDE);
    }
}

fn cmd_run(hidden: bool) {
    if hidden {
        hide_console();
    }
    // Single-instance mutex (also probed cheaply via OpenMutexW from AetherRS Settings).
    let _gov_mutex = unsafe {
        let name: Vec<u16> = "Local\\AetherRS-ResourceGovernor-Running\0".encode_utf16().collect();
        let h = windows::Win32::System::Threading::CreateMutexW(None, false, windows::core::PCWSTR(name.as_ptr()));
        if windows::Win32::Foundation::GetLastError() == windows::Win32::Foundation::ERROR_ALREADY_EXISTS {
            if let Ok(m) = h {
                let _ = CloseHandle(m);
            }
            return;
        }
        h.ok()
    };
    note(&format!("Run started (PID {})", std::process::id()));
    let mut tier = 0usize;
    let mut quiet_rounds = 0u32;
    let mut last_error = String::new();
    let mut cache: HashMap<(u32, u64), (u8, u8, u8)> = HashMap::new();
    let mut cfg = load_config();
    let mut watch = Watch::new();
    let mut last_ini_mtime = fs::metadata(ini_path()).and_then(|m| m.modified()).ok();
    loop {
        let cur_mtime = fs::metadata(ini_path()).and_then(|m| m.modified()).ok();
        if cur_mtime != last_ini_mtime {
            last_ini_mtime = cur_mtime;
            cfg = load_config();
            watch.never = load_never();
        }
        if cfg.profile == GovernorProfile::Off {
            if !cache.is_empty() {
                let n = restore_all();
                cache.clear();
                watch.seen.clear();
                tier = 0;
                quiet_rounds = 0;
                note(&format!("profile Off: restored {n} processes"));
            }
            sleep(Duration::from_secs(cfg.interval_sec));
            continue;
        }
        match available_ram() {
            Some(available) => {
                let window_count = open_windows().len();
                let raw_tier = tier_of(available, window_count, &cfg);
                let gb = available as f64 / GB as f64;
                if raw_tier > tier {
                    tier = raw_tier;
                    quiet_rounds = 0;
                    note(&format!("tier up: {} (available {gb:.2} GB, windows {window_count})", TIER_NAMES[raw_tier]));
                } else if raw_tier < tier {
                    quiet_rounds += 1;
                    if quiet_rounds >= STEP_DOWN_AFTER {
                        tier = raw_tier;
                        quiet_rounds = 0;
                        note(&format!("tier down: {} (available {gb:.2} GB, windows {window_count})", TIER_NAMES[raw_tier]));
                    }
                } else {
                    quiet_rounds = 0;
                }
                run_round(&mut cache, tier, &cfg, &mut watch, cfg.interval_sec);
            }
            None => {
                let message = "GetPerformanceInfo failed";
                if last_error != message {
                    note(&format!("error: {message}"));
                    last_error = message.to_string();
                }
            }
        }
        sleep(Duration::from_secs(cfg.interval_sec));
    }
}

fn cmd_install() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let user = format!(
        "{}\\{}",
        std::env::var("USERDOMAIN").unwrap_or_default(),
        std::env::var("USERNAME").unwrap_or_default()
    );
    let xml = TASK_TEMPLATE
        .replace("__USER__", &xml_escape(&user))
        .replace("__EXE__", &xml_escape(&exe.to_string_lossy()));
    // schtasks /XML takes UTF-16 LE with a BOM
    let mut bytes: Vec<u8> = vec![0xFF, 0xFE];
    for u in xml.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    let file = log_dir().join("governor-task.xml");
    fs::write(&file, &bytes).map_err(|e| e.to_string())?;
    let out = Command::new("schtasks")
        .args(["/Create", "/TN", TASK_NAME, "/XML"])
        .arg(&file)
        .arg("/F")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "schtasks code {:?}: {}{}",
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).trim(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    note(&format!("Install: task {TASK_NAME} registered (account {})", std::env::var("USERNAME").unwrap_or_default()));
    println!("Task {TASK_NAME} registered. It starts at the next sign-in.");
    println!("To start it now: schtasks /Run /TN {TASK_NAME}");
    Ok(())
}

fn cmd_uninstall() {
    if task_exists() {
        let _ = Command::new("schtasks")
            .args(["/Delete", "/TN", TASK_NAME, "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
    let me = std::process::id();
    for p in list_processes().iter().filter(|p| p.name == "aethergov" && p.pid != me) {
        let pid_text = p.pid.to_string();
        let _ = Command::new("taskkill")
            .args(["/PID", pid_text.as_str(), "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
    let n = restore_all();
    note(&format!("Uninstall: task removed, loop stopped, {n} processes restored"));
    println!("Task removed, loop stopped, {n} processes restored to their defaults.");
}

fn main() {
    aether_rs::crash::install_crash_hook("aethergov");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map(|s| s.as_str()).unwrap_or("status");
    let hidden = args.iter().any(|a| a == "--hidden" || a == "--tersembunyi" /* older sign-in tasks */);
    match command {
        "status" => cmd_status(),
        "scan" => cmd_scan(),
        "test" => cmd_test(),
        "apply" => cmd_apply(),
        "restore" => cmd_restore(),
        "run" => cmd_run(hidden),
        "install" => {
            if let Err(e) = cmd_install() {
                println!("The task could not be installed: {e}");
            }
        }
        "uninstall" => cmd_uninstall(),
        _ => println!("Usage: aethergov [status|scan|test|apply|restore|run|install|uninstall]"),
    }
}
