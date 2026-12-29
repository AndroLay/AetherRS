//! Process lifecycle, settings.ini Store, Smart RAM Presets, startup registration, and Settings action dispatcher.

use crate::wide::{from_wide, pcw, to_wide_z};
use std::path::{Path, PathBuf};
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY,
    EnumWindows, FindWindowExW, FindWindowW, GetWindowThreadProcessId, PostMessageW, RegisterWindowMessageW,
    HWND_BROADCAST, HWND_MESSAGE, WM_CLOSE,
};

#[link(name = "kernel32")]
extern "system" {
    fn GetPrivateProfileStringW(app: *const u16, key: *const u16, def: *const u16, out: *mut u16, n: u32, file: *const u16) -> u32;
    fn WritePrivateProfileStringW(app: *const u16, key: *const u16, val: *const u16, file: *const u16) -> i32;
}

use super::schema::*;
use super::sys_actions::{open, quick_set, quick_state, set_power_plan, Quick};
use super::win_bg::{advance_background_now, pick_and_set_slideshow_folder, pick_and_set_wallpaper, WIN_SLIDESHOW_KEY};

const DEFAULT_STOP_HOSTS: &str =
    "SearchHost.exe,StartMenuExperienceHost.exe,ShellExperienceHost.exe,ShellHost.exe,CrossDeviceResume.exe,AppActions.exe";
pub fn install_dir() -> PathBuf {
    let own = crate::log::exe_dir();
    if own.join("settings.ini").is_file() || own.join("aethershell.exe").is_file() {
        return own;
    }
    running_shell_dir().unwrap_or(own)
}

fn running_shell_dir() -> Option<PathBuf> {
    // SAFETY: snapshot and process handles are closed; local buffer.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = None;
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                if from_wide(&pe.szExeFile).eq_ignore_ascii_case("aethershell.exe") {
                    if let Ok(hp) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pe.th32ProcessID) {
                        let mut buf = [0u16; 1024];
                        let mut n = buf.len() as u32;
                        if QueryFullProcessImageNameW(hp, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n).is_ok() {
                            found = Path::new(&String::from_utf16_lossy(&buf[..n as usize])).parent().map(Path::to_path_buf);
                        }
                        let _ = CloseHandle(hp);
                    }
                    if found.is_some() {
                        break;
                    }
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        found
    }
}

/// settings.ini access with an in-memory read cache so WM_PAINT never hits disk per frame,
/// plus a 30-step session undo stack (`71-14` / `G5`, Ctrl+Z in Settings).
pub struct Store {
    pub ini: PathBuf,
    cache: std::cell::RefCell<std::collections::HashMap<(String, String), Option<String>>>,
    undo: std::cell::RefCell<Vec<(String, String, Option<String>)>>,
}

impl Store {
    pub fn new() -> Self {
        Store {
            ini: install_dir().join("settings.ini"),
            cache: std::cell::RefCell::new(std::collections::HashMap::new()),
            undo: std::cell::RefCell::new(Vec::new()),
        }
    }

    /// Another file of the same kind.
    pub fn at(ini: PathBuf) -> Self {
        Store { ini, cache: Default::default(), undo: Default::default() }
    }

    pub fn clear_cache(&self) {
        self.cache.borrow_mut().clear();
    }

    pub fn get(&self, sec: &str, key: &str) -> Option<String> {
        let k_key = (sec.to_ascii_lowercase(), key.to_ascii_lowercase());
        if let Some(hit) = self.cache.borrow().get(&k_key) {
            return hit.clone();
        }
        if sec == super::windows::SECTION {
            let now = super::windows::get(key);
            self.cache.borrow_mut().insert(k_key, now.clone());
            return now;
        }
        let (s, k, f) = (to_wide_z(sec), to_wide_z(key), to_wide_z(&self.ini.to_string_lossy()));
        let marker = to_wide_z("\u{1}");
        let mut buf = vec![0u16; 2048];
        // SAFETY: all strings are NUL-terminated; buffer sized to n.
        let n = unsafe { GetPrivateProfileStringW(s.as_ptr(), k.as_ptr(), marker.as_ptr(), buf.as_mut_ptr(), buf.len() as u32, f.as_ptr()) };
        let v = String::from_utf16_lossy(&buf[..n as usize]);
        let out = (v != "\u{1}").then_some(v);
        self.cache.borrow_mut().insert(k_key, out.clone());
        out
    }

    pub fn set(&self, sec: &str, key: &str, val: Option<&str>) -> bool {
        let prev = self.get(sec, key);
        let ok = self.set_raw(sec, key, val);
        if ok && prev.as_deref() != val {
            let mut u = self.undo.borrow_mut();
            if u.len() >= 30 {
                u.remove(0);
            }
            u.push((sec.to_string(), key.to_string(), prev));
        }
        ok
    }

    /// Undo the most recent setting change in this session (`Ctrl+Z`, `71-14` / `G5`).
    pub fn undo_last(&self) -> Option<(String, String, Option<String>)> {
        let (sec, key, prev) = self.undo.borrow_mut().pop()?;
        if self.set_raw(&sec, &key, prev.as_deref()) {
            Some((sec, key, prev))
        } else {
            None
        }
    }

    pub fn undo_depth(&self) -> usize {
        self.undo.borrow().len()
    }

    fn set_raw(&self, sec: &str, key: &str, val: Option<&str>) -> bool {
        if sec == super::windows::SECTION {
            let ok = super::windows::set(key, val);
            self.cache.borrow_mut().insert((sec.to_ascii_lowercase(), key.to_ascii_lowercase()), super::windows::get(key));
            return ok;
        }
        let (s, k, f) = (to_wide_z(sec), to_wide_z(key), to_wide_z(&self.ini.to_string_lossy()));
        let v = val.map(to_wide_z);
        // SAFETY: NUL-terminated strings; a null value deletes the key.
        let ok = unsafe { WritePrivateProfileStringW(s.as_ptr(), k.as_ptr(), v.as_ref().map_or(std::ptr::null(), |x| x.as_ptr()), f.as_ptr()) != 0 };
        if ok {
            let k_key = (sec.to_ascii_lowercase(), key.to_ascii_lowercase());
            self.cache.borrow_mut().insert(k_key, val.map(str::to_string));
        }
        ok
    }

    /// Whether the row's condition is met (no condition = always).
    pub fn req_ok(&self, it: &Item) -> bool {
        let Some(r) = it.req else { return true };
        let v = self.get(r.sec, r.key).unwrap_or_else(|| r.def.to_string());
        let v = v.trim();
        // `!2` = anything but 2.
        if let Some(not) = r.want.strip_prefix('!') {
            return !v.eq_ignore_ascii_case(not);
        }
        // Toggle values: any non-zero number counts as "1".
        if r.want == "1" || r.want == "0" {
            if let Ok(n) = v.parse::<i32>() {
                return (n != 0) == (r.want == "1");
            }
        }
        v.eq_ignore_ascii_case(r.want)
    }

    pub fn toggle(&self, it: &Item) -> bool {
        match it.kind {
            Kind::Toggle { def } => match self.get(it.sec, it.key) {
                Some(v) => v.trim().parse::<i32>().map(|n| n != 0).unwrap_or(def),
                None => def,
            },
            Kind::ListMember { item } => self.list(it).iter().any(|x| x.eq_ignore_ascii_case(item)),
            _ => false,
        }
    }

    fn list(&self, it: &Item) -> Vec<String> {
        self.get(it.sec, it.key)
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    }

    pub fn set_toggle(&self, it: &Item, on: bool) -> bool {
        match it.kind {
            Kind::Toggle { .. } => self.set(it.sec, it.key, Some(if on { "1" } else { "0" })),
            Kind::ListMember { item } => {
                let mut l = self.list(it);
                l.retain(|x| !x.eq_ignore_ascii_case(item));
                if on {
                    l.push(item.to_string());
                }
                self.set(it.sec, it.key, Some(&l.join(",")))
            }
            _ => false,
        }
    }

    /// Index of the active option for `Choice` (unknown value = default).
    pub fn choice(&self, it: &Item) -> usize {
        let Kind::Choice { def, opts } = &it.kind else { return 0 };
        let cur = self.get(it.sec, it.key).unwrap_or_else(|| def.to_string());
        opts.iter()
            .position(|(v, _)| v.eq_ignore_ascii_case(cur.trim()))
            .or_else(|| opts.iter().position(|(v, _)| v == def))
            .unwrap_or(0)
    }

    pub fn set_choice(&self, it: &Item, idx: usize) -> bool {
        let Kind::Choice { opts, .. } = &it.kind else { return false };
        let Some((v, _)) = opts.get(idx) else { return false };
        // Empty value = delete the key so the shell uses its automatic behavior.
        self.set(it.sec, it.key, (!v.is_empty()).then_some(*v))
    }

    pub fn slider(&self, it: &Item) -> i32 {
        let Kind::Slider { def, min, max, .. } = &it.kind else { return 0 };
        self.get(it.sec, it.key)
            .and_then(|v| v.trim().parse::<i32>().ok())
            .unwrap_or(*def)
            .clamp(*min, *max)
    }

    pub fn set_slider(&self, it: &Item, val: i32) -> bool {
        let Kind::Slider { min, max, .. } = &it.kind else { return false };
        let clamped = val.clamp(*min, *max).to_string();
        self.set(it.sec, it.key, Some(&clamped))
    }

    /// Whether the row's value differs from its default.
    pub fn is_custom(&self, it: &Item) -> bool {
        match &it.kind {
            Kind::Toggle { def } => self.toggle(it) != *def,
            Kind::Choice { def, opts } => opts.get(self.choice(it)).is_some_and(|(v, _)| v != def),
            Kind::Slider { def, .. } => self.slider(it) != *def,
            Kind::Keys => self.get(it.sec, it.key).is_some_and(|v| !v.trim().is_empty()),
            Kind::Place { def, .. } => self.get(it.sec, it.key).unwrap_or_default().trim() != *def && self.get(it.sec, it.key).is_some(),
            Kind::SmartModule(m @ (ModuleId::Files | ModuleId::App(_))) => {
                let (on, mode) = module_state(self, *m);
                !on || mode != ModuleMode::Replace
            }
            _ => false,
        }
    }

    /// Reset all toggles, choices, sliders, and app/file smart modules on a page to default. Returns how many changed.
    pub fn reset_page(&self, page: &Page) -> usize {
        let mut n = 0;
        for it in page.items.iter().filter(|i| i.resettable()) {
            if self.is_custom(it) {
                let ok = match &it.kind {
                    Kind::Toggle { def } => self.set(it.sec, it.key, Some(if *def { "1" } else { "0" })),
                    Kind::Keys => self.set(it.sec, it.key, None),
                    Kind::Choice { def, .. } | Kind::Place { def, .. } => self.set(it.sec, it.key, (!def.is_empty()).then_some(*def)),
                    Kind::Slider { def, .. } => {
                        let s = def.to_string();
                        self.set(it.sec, it.key, Some(&s))
                    }
                    Kind::SmartModule(ModuleId::Files) => {
                        self.set("files", "own", Some("1")) && self.set("files", "mode", Some("replace"))
                    }
                    Kind::SmartModule(ModuleId::App(a)) => {
                        let mk = format!("{}_mode", a.key());
                        self.set("apps", a.key(), Some("1")) && self.set("apps", &mk, Some("replace"))
                    }
                    _ => false,
                };
                n += ok as usize;
            }
        }
        n
    }
}

/// The shell's message window (class `AetherRSShellMsg`), if the shell is running.
fn shell_window() -> Option<HWND> {
    // SAFETY: only looks up a window by class name.
    unsafe {
        // What is asked of it next may open a window, which should come to the front.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let h = FindWindowExW(Some(HWND_MESSAGE), None, w!("AetherRSShellMsg"), PCWSTR::null()).unwrap_or_default();
        if !h.0.is_null() {
            return Some(h);
        }
        let h = FindWindowW(w!("AetherRSShellMsg"), PCWSTR::null()).unwrap_or_default();
        (!h.0.is_null()).then_some(h)
    }
}

pub fn shell_running() -> bool {
    shell_window().is_some()
}

/// Zero-snapshot check for `aethergov.exe` via its named mutex (O(1) kernel object lookup).
pub fn governor_running() -> bool {
    use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
    let h = unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, w!("Local\\AetherRS-ResourceGovernor-Running")) };
    if let Ok(m) = h {
        unsafe { let _ = CloseHandle(m); }
        true
    } else {
        false
    }
}

/// Compact live-state snapshot for zero-overhead UI auto-refresh on Home / Performance pages.
/// Uses O(1) FindWindowW + OpenMutexW instead of CreateToolhelp32Snapshot.
pub fn live_status_signature() -> (bool, bool, bool, bool) {
    (
        shell_running(),
        is_explorer_shell(),
        startup_enabled(),
        governor_running(),
    )
}

/// Broadcast `AetherRS.SettingsChanged` to the running shell, live wallpaper, and every open AetherRS app.
/// Returns false when the shell itself is not running.
pub fn notify_shell() -> bool {
    let shell_ok = shell_window().is_some();
    // SAFETY: static message name; PostMessageW does not wait.
    let msg = unsafe { RegisterWindowMessageW(w!("AetherRS.SettingsChanged")) };
    if msg != 0 {
        // Every AetherRS top-level window (including AetherRSShellMsg and AetherRSWall) listens for this message.
        // SAFETY: non-blocking broadcast of a registered message without pointers.
        let _ = unsafe { PostMessageW(Some(HWND_BROADCAST), msg, WPARAM(0), LPARAM(0)) };
    }
    if !shell_ok {
        sync_livewall_standalone();
    }
    shell_ok
}

/// Start `aetherwall.exe` directly when live wallpaper is switched on while the AetherRS desktop shell is off.
fn sync_livewall_standalone() {
    let store = Store::new();
    let on = store.get("livewall", "on").is_some_and(|v| v.trim() == "1");
    let allow = store.get("shell", "wallpaperapps").map_or(true, |v| v.trim() != "0");
    if !on || !allow {
        return;
    }
    // SAFETY: static class/title lookup.
    let running = unsafe { FindWindowW(w!("AetherRSWall"), w!("AetherRS live wallpaper")) }
        .ok()
        .is_some_and(|h| !h.0.is_null());
    if running {
        return;
    }
    let exe = install_dir().join("aetherwall.exe");
    if exe.is_file() {
        let _ = std::process::Command::new(exe).current_dir(install_dir()).spawn();
    }
}

/// Run a button action. Returns a status message to display.
pub fn run_action(a: Act) -> String {
    let dir = install_dir();
    match a {
        Act::ClearRunHistory => {
            if crate::reg::delete_value(crate::reg::OUR_KEY, "RunHistory") {
                "Run history cleared".into()
            } else {
                "Run history is already empty".into()
            }
        }
        Act::OpenInstallFolder => {
            open(&dir.to_string_lossy());
            "Install folder opened".into()
        }
        Act::SwitchToWindows => {
            if crate::to_windows::possible() {
                crate::to_windows::ask();
                String::new()
            } else {
                "The Windows desktop is there already".into()
            }
        }
        Act::Licenses => {
            let f = dir.join("THIRD_PARTY_NOTICES.txt");
            if f.is_file() {
                open(&f.to_string_lossy());
                return String::new();
            }
            "The licenses could not be found. Install AetherRS again".into()
        }
        Act::OpenLog => {
            let log = dir.join("boot.log");
            if log.is_file() {
                open(&log.to_string_lossy());
                "boot.log opened".into()
            } else {
                "boot.log not found".into()
            }
        }
        Act::ExportDiagReport => export_diag_report(&dir),
        Act::DefaultAppsResetOverrides => super::default_apps::clear_aether_overrides(),
        Act::DefaultAppsPick(target) => {
            open("ms-settings:defaultapps");
            format!("Opened Windows Default Apps for {target}")
        }
        Act::DefaultAppsCustomExt
        | Act::UpdHistoryRefresh
        | Act::UpdHistoryItem(_)
        | Act::NotchResetDefault
        | Act::DuplicateThemePreset
        | Act::DeleteThemePreset => String::new(),
        Act::DefaultApps(key) => {
            crate::apps::sync();
            let app = crate::apps::APPS.iter().copied().find(|a| a.key == key).unwrap_or(&crate::apps::PHOTOS);
            let uri = crate::apps::default_apps_uri(app);
            if !crate::shell_ipc::ask_shell_open(&uri) {
                open(&uri);
            }
            "Default apps opened".into()
        }
        Act::OpenWindowsSettings => {
            // In full shell mode only the shell can open the Settings app (through its UWP host).
            if !crate::shell_ipc::ask_shell_open("ms-settings:") {
                open("ms-settings:");
            }
            "Windows Settings opened".into()
        }
        Act::GameBarAction => {
            if crate::gamebar::is_repairing() {
                return "Registering Game Bar for this account\u{2026}".into();
            }
            match crate::gamebar::detect() {
                crate::gamebar::Status::Installed(_) => {
                    if !crate::gamebar::is_enabled() {
                        if crate::gamebar::set_enabled(true) {
                            return "Xbox Game Bar enabled — press Win+G".into();
                        }
                        return "Could not enable Xbox Game Bar in Windows settings".into();
                    }
                    match crate::gamebar::launch_overlay() {
                        Ok(()) => "Opening Xbox Game Bar".into(),
                        Err(e) => {
                            if !crate::shell_ipc::ask_shell_open("ms-gamebar:") {
                                open("ms-gamebar:");
                            }
                            e
                        }
                    }
                }
                crate::gamebar::Status::NeedsRegistration(manifest) => {
                    crate::gamebar::start_repair(manifest);
                    "Registering Game Bar for this account\u{2026}".into()
                }
                crate::gamebar::Status::NotInstalled => {
                    if !crate::shell_ipc::ask_shell_open(crate::gamebar::STORE_URI) {
                        open(crate::gamebar::STORE_URI);
                    }
                    "Opened Microsoft Store for Xbox Game Bar".into()
                }
            }
        }
        Act::GameBarToggle => {
            let now = crate::gamebar::is_enabled();
            if crate::gamebar::set_enabled(!now) {
                if !now {
                    "Xbox Game Bar enabled".into()
                } else {
                    "Xbox Game Bar disabled".into()
                }
            } else {
                "Could not update Xbox Game Bar setting".into()
            }
        }
        Act::PrinterServerProps => match crate::printers::open_print_server_properties() {
            Ok(()) => "Opened Print Server Properties".into(),
            Err(e) => e,
        },
        Act::OpenPage(_) | Act::Tell => String::new(),
        Act::LaunchTarget(target) => {
            if target.ends_with(".exe") {
                let exe = dir.join(target);
                if exe.is_file() {
                    let _ = std::process::Command::new(exe).spawn();
                    return format!("Opened {target}");
                }
            }
            if !crate::shell_ipc::ask_shell_open(target) {
                open(target);
            }
            format!("Opened {target}")
        }
        Act::SetPowerPlan(plan) => set_power_plan(plan),
        Act::InstalledCheck => {
            crate::updates::installed::look();
            String::new()
        }
        Act::Uninstall(_) => String::new(), // asked for in ui.rs, which has the window
        Act::GovApplyNow => gov_apply_now(&dir),
        Act::GovRestore => gov_restore_now(&dir),
        Act::CheckUpdates => check_aether_updates(),
        Act::UpdWindowsCheck if crate::updates::with(|s| s.win_step.is_some()) => {
            let on = crate::updates::with(|s| !s.win_paused);
            crate::updates::pause_windows(on);
            if on { "Pausing Windows updates".into() } else { "Windows updates continue".into() }
        }
        Act::UpdAppsCheck if crate::updates::with(|s| s.busy()) => {
            crate::updates::pause_apps(&crate::updates::with(|s| s.pausable()));
            "Pausing app updates".into()
        }
        Act::UpdWindowsCheck => {
            crate::updates::check_windows();
            "Asking Windows Update".into()
        }
        Act::UpdWindowsInstall => {
            // SAFETY: finds our own window; it receives the progress.
            let h = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow() };
            crate::updates::install_windows(h);
            "Installing Windows updates".into()
        }
        Act::UpdRestart => {
            if crate::printers::has_active_print_jobs() {
                "A print job is in progress — wait until printing finishes before restarting".into()
            } else if crate::updates::pending::shut_down(true) {
                "Restarting".into()
            } else {
                "Windows couldn't restart the PC. Use Start > Power.".into()
            }
        }
        Act::UpdInfo => String::new(),
        Act::UpdAppsCheck => {
            crate::updates::check_apps();
            "Checking your apps".into()
        }
        Act::UpdAppsAll => {
            let ids = crate::updates::with(|s| s.open_ids());
            crate::updates::update_apps(ids);
            "Updating your apps".into()
        }
        Act::UpdApp(i) => {
            let Some(a) = crate::updates::with(|s| s.app_list.get(i).cloned()) else { return String::new() };
            if crate::updates::with(|s| s.can_pause(&a.id)) {
                crate::updates::pause_apps(&[a.id]);
                return format!("Pausing {}", a.name);
            }
            if crate::updates::with(|s| s.can_close(&a.id)) {
                crate::updates::close_and_retry(a.id);
                return format!("Closing {}", a.name);
            }
            // V12: detect if the target app is currently running BEFORE starting the update,
            // warn about unsaved work, and let the user choose Close & Update, Continue, or Defer.
            if !crate::updates::apps::find_running_pids(&a).is_empty() {
                use windows::Win32::UI::WindowsAndMessaging::{
                    GetForegroundWindow, IDNO, IDYES, MB_DEFBUTTON3, MB_ICONWARNING, MB_YESNOCANCEL,
                };
                let prompt = crate::lang::tr(
                    "{} is currently running.\n\nSave your work first to avoid losing unsaved changes.\n\n• Yes: Close {} safely and update\n• No: Try updating without closing it\n• Cancel: Defer this update for later",
                )
                .replace("{}", &a.name);
                let title = crate::lang::tr("Application is running");
                let pw = crate::wide::to_wide_z(&prompt);
                let tw = crate::wide::to_wide_z(&title);
                let owner = unsafe { GetForegroundWindow() };
                let ans = unsafe {
                    crate::lang::MessageBoxW(
                        Some(owner),
                        crate::wide::pcw(&pw),
                        crate::wide::pcw(&tw),
                        MB_YESNOCANCEL | MB_ICONWARNING | MB_DEFBUTTON3,
                    )
                };
                if ans == IDYES {
                    crate::log::log(&format!("app update: user chose safe close + update for {}", a.id));
                    crate::updates::close_and_retry(a.id);
                    return format!("Closing {} to update\u{2026}", a.name);
                } else if ans != IDNO {
                    crate::log::log(&format!("app update: user deferred update for running app {}", a.id));
                    return format!("Update deferred for {}", a.name);
                }
            }
            crate::log::log(&format!("app update: starting update for {} ({} -> {})", a.id, a.from, a.to));
            crate::updates::update_apps(vec![a.id]);
            format!("Updating {}", a.name)
        }
        Act::GetApp(i) => {
            let Some((id, name)) = crate::updates::bundle::at(i) else { return String::new() };
            if crate::updates::with(|s| s.can_pause(&id)) {
                crate::updates::pause_apps(&[id]);
                return format!("Pausing {name}");
            }
            crate::updates::bundle::get(&[i]);
            format!("Installing: {name}")
        }
        Act::GetCancel(i) => {
            let Some((id, name)) = crate::updates::bundle::at(i) else { return String::new() };
            crate::updates::cancel_apps(&[id]);
            format!("Cancelled: {name}")
        }
        Act::ShowGuide(_) | Act::OldApps | Act::SpaceGo(_) | Act::SpaceReady(_) | Act::SpaceNew | Act::SpaceName | Act::SpaceDelete | Act::SpaceApp | Act::SpaceAppRemove(_) | Act::SpaceOpens => String::new(), // the window does it
        Act::UpdCancel(i) => {
            let Some(a) = crate::updates::with(|s| s.app_list.get(i).cloned()) else { return String::new() };
            crate::updates::cancel_apps(&[a.id]);
            format!("Cancelled: {}", a.name)
        }
        Act::UpdCancelAll => {
            crate::updates::cancel_apps(&crate::updates::with(|s| s.pausable()));
            "App updates cancelled".into()
        }
        Act::ThemeFolder => {
            let _ = std::fs::create_dir_all(super::themes::folder());
            open(&super::themes::folder().to_string_lossy());
            "Opened the themes folder".into()
        }
        Act::KeyApp(_) | Act::RuleRemove(_) | Act::WindowsAppRemove(_) | Act::NeverSlowAdd | Act::NeverSlowRemove(_) | Act::AccentPick | Act::NotchAccent | Act::NotchColor | Act::AddPrinterScan | Act::AddPrinterIp | Act::TaskMgrIfeo | Act::ToggleWinWidgets | Act::PrinterVendorApps | Act::PickDefaultTerminal | Act::AddCustomTerminal | Act::RemoveCustomTerminal => String::new(), // also the window's work
        Act::PerfMetric(kind) => {
            let launch_app = |exe_name: &str, arg: Option<&str>, ok_msg: &str| {
                let exe = dir.join(exe_name);
                if exe.is_file() {
                    let mut cmd = std::process::Command::new(exe);
                    if let Some(a) = arg {
                        cmd.arg(a);
                    }
                    let _ = cmd.spawn();
                    ok_msg.to_string()
                } else {
                    open("taskmgr.exe");
                    "Opened Task Manager".to_string()
                }
            };
            match kind {
                0 | 1 => launch_app("aethertaskmgr.exe", Some("--page=perf"), "Opened Performance in Task Manager"),
                2 => {
                    open("ms-settings:display-advancedgraphics");
                    "Opened Graphics settings".into()
                }
                3 => launch_app("aethercleanup.exe", None, "Opened Storage & Disk Cleanup"),
                4 | 6 => launch_app("aethertaskmgr.exe", Some("--page=procs"), "Opened Processes in Task Manager"),
                5 => {
                    open("ms-settings:startupapps");
                    "Opened Startup apps".into()
                }
                _ => String::new(),
            }
        }
        Act::StorageNextDrive => super::storage::next_drive(),
        Act::StorageScan => {
            super::storage::scan_async();
            "Scanning storage and cleanup categories\u{2026}".into()
        }
        Act::StorageToggle(id) => match super::storage::toggle_category(id) {
            Some((name, true)) => format!("{name}: selected for cleanup"),
            Some((name, false)) => format!("{name}: skipped"),
            None => "Scan storage first to inspect this category".into(),
        },
        Act::StorageOverview(0) => {
            super::storage::scan_async();
            "Refreshing storage category breakdown\u{2026}".into()
        }
        Act::StorageOverview(_)
        | Act::StorageClean
        | Act::NotifSoundPick
        | Act::NotifSoundReset
        | Act::NotchEditEnter
        | Act::NotchEditApply
        | Act::NotchEditCancel
        | Act::NotchPageReorder
        | Act::NotchPageRename
        | Act::NotchPageAdd
        | Act::NotchPageRemove
        | Act::InstallAppWinget
        | Act::NetForgetWifi
        | Act::NetForgetProfile(_)
        | Act::EthEditIp
        | Act::EthEditDns
        | Act::HotspotConfig
        | Act::ProxySetScript
        | Act::ProxySetManual
        | Act::ProxySetBypass
        | Act::AboutRenamePc
        | Act::AboutCopy
        | Act::KeysReset
        | Act::AddonRemove(_)
        | Act::ConvertIconTheme
        | Act::StoreInstallCatalog(_)
        | Act::StoreInstallFile
        | Act::StoreUninstallPkg(_)
        | Act::StoreRollbackPkg(_)
        | Act::StoreReportPkg(_)
        | Act::RuleToggle(_)
        | Act::AddonSafeModeToggle
        | Act::AddonSandboxProbe => String::new(),
        Act::AboutField(_) => {
            super::about_info::refresh_async(true);
            super::net_info::refresh_async(true);
            "Refreshed device specifications".into()
        }
        Act::EthToggleProfile => {
            let cur = super::net_info::snapshot().ethernet_private_profile;
            super::net_info::set_active_profile_private(!cur)
        }
        Act::EthCopyProps => {
            let s = super::net_info::snapshot();
            let txt = super::net_info::ethernet_properties_copy(&s);
            if super::about_info::copy_to_clipboard(&txt) {
                "Copied Ethernet properties to clipboard".into()
            } else {
                "Could not copy Ethernet properties".into()
            }
        }
        Act::OpenEnvVars => match crate::admin::control::open_environment() {
            Ok(()) => "Opened Windows Environment Variables".into(),
            Err(e) => e.into(),
        },
        Act::Parity(key) => {
            use super::win_parity as wp;
            if let Some(cap) = key.strip_prefix("cap:") {
                wp::toggle_consent(cap)
            } else {
                match key {
                    "dynamic_lock" => wp::toggle_dynamic_lock(),
                    "game_mode" => wp::toggle_game_mode(),
                    "game_bar" => wp::toggle_game_bar(),
                    "autoplay" => wp::toggle_autoplay(),
                    "usb_notify" => wp::toggle_usb_notify(),
                    "ad_id" => wp::toggle_advertising_id(),
                    "track_apps" => wp::toggle_track_app_launches(),
                    "text_scale" => wp::cycle_text_scale(),
                    "scrollbars" => wp::toggle_always_show_scrollbars(),
                    "mono_audio" => wp::toggle_mono_audio(),
                    "cursor_size" => wp::cycle_cursor_size(),
                    "captures" => {
                        let p = std::env::var("USERPROFILE").map(|u| format!("{u}\\Videos\\Captures")).unwrap_or_default();
                        if !p.is_empty() {
                            let _ = std::fs::create_dir_all(&p);
                            open(&p);
                        }
                        wp::captures_folder_summary()
                    }
                    "defender" => {
                        open("windowsdefender:");
                        wp::defender_summary()
                    }
                    "account_info" => {
                        let a = wp::query_account();
                        format!("{} ({}) · {}", a.username, a.computer, if a.is_admin { "Administrator" } else { "Standard user" })
                    }
                    "open_user_profile" => {
                        let dir = wp::query_account().profile_dir;
                        if !dir.is_empty() {
                            let fm = crate::log::exe_dir().join("aetherfiles.exe");
                            if fm.exists() {
                                let _ = std::process::Command::new(fm).arg(&dir).spawn();
                            } else {
                                open(&dir);
                            }
                            format!("Opened {dir}")
                        } else {
                            "User profile folder not available".into()
                        }
                    }
                    "open_account_pictures" => {
                        let dir = std::env::var("APPDATA")
                            .map(|a| format!("{a}\\Microsoft\\Windows\\AccountPictures"))
                            .unwrap_or_default();
                        if !dir.is_empty() {
                            let _ = std::fs::create_dir_all(&dir);
                            let fm = crate::log::exe_dir().join("aetherfiles.exe");
                            if fm.exists() {
                                let _ = std::process::Command::new(fm).arg(&dir).spawn();
                            } else {
                                open(&dir);
                            }
                            "Opened AccountPictures folder".into()
                        } else {
                            "AccountPictures folder not available".into()
                        }
                    }
                    "open_aether_store" => {
                        let store = crate::log::exe_dir().join("aetherstore.exe");
                        if store.exists() {
                            let _ = std::process::Command::new(store).spawn();
                            "Opened AetherRS Store (Preview)".into()
                        } else {
                            "AetherRS Store binary not found in install folder".into()
                        }
                    }
                    "reset_dock_mag" => {
                        let st = Store::new();
                        for (k, v) in [
                            ("barzoom", "1"),
                            ("bariconsize", "100"),
                            ("barzoom_max", "160"),
                            ("barzoom_radius", "26"),
                            ("barzoom_curve", "0"),
                            ("barzoom_speed", "100"),
                            ("barzoom_lift", "10"),
                            ("barzoom_neighbor", "100"),
                            ("barzoom_len", "1"),
                            ("barzoom_sens", "100"),
                        ] {
                            let _ = st.set("shell", k, Some(v));
                        }
                        notify_shell();
                        "Dock magnification restored to defaults".into()
                    }
                    "hags" => wp::hags_status().into(),
                    "wu_active_hours" => format!("Active hours: {}", wp::wu_active_hours_summary()),
                    "wu_pause" => wp::wu_pause_summary(),
                    "wu_delivery" => format!("Delivery Optimisation: {}", wp::wu_delivery_opt_summary()),
                    _ => String::new(),
                }
            }
        }
        Act::NetInfo(kind) => match kind {
            0 => {
                super::net_info::refresh_async(true);
                "Refreshing Wi-Fi status\u{2026}".into()
            }
            1 | 8 => {
                super::net_info::refresh_async(true);
                "Refreshing Ethernet properties\u{2026}".into()
            }
            2 => {
                open("ms-settings:network-airplanemode");
                "Opened Flight Mode settings".into()
            }
            3 => {
                open("rasphone.exe");
                "Opened Dial-up connections".into()
            }
            5 => super::net_info::run_wifi_diagnostics(),
            6 => {
                let s = super::net_info::snapshot();
                let txt = super::net_info::quick_copy_summary(&s);
                if super::about_info::copy_to_clipboard(&txt) {
                    "Copied network details to clipboard".into()
                } else {
                    "Could not copy network details to clipboard".into()
                }
            }
            7 => {
                let act = super::privacy_activity::query_active_media();
                super::privacy_activity::format_activity_summary(&act)
            }
            _ => {
                super::net_info::refresh_async(true);
                "Refreshed network configuration".into()
            }
        },
        Act::HotspotQr => "QR code is shown inline on Network & internet > Mobile hotspot".into(),
        Act::ProxyToggleAuto => {
            let cur = super::net_info::snapshot().proxy_auto_detect;
            super::net_info::set_proxy_auto_detect(!cur)
        }
        Act::ProxyToggleManual => {
            let cur = super::net_info::snapshot().proxy_manual_on;
            super::net_info::set_proxy_manual(!cur, None, None)
        }
        Act::NotchPreview => {
            if super::notch_editor::trigger_live_preview() {
                "Toggled live Notch preview on screen".into()
            } else {
                "Start AetherRS shell to see the live Notch preview on screen".into()
            }
        }
        Act::NotifSoundPlay => {
            let store = Store::new();
            let muted = store.get("shell", "notifsound").is_some_and(|v| v.trim() == "0");
            let vol = store
                .get("shell", "soundvol")
                .and_then(|v| v.trim().parse::<u32>().ok())
                .unwrap_or(60)
                .min(100);
            let theme = store.get("shell", "sounds").unwrap_or_else(|| "windows".into());
            let choice = store.get("shell", "notifsound_general").unwrap_or_else(|| "default".into());
            let custom = store.get("shell", "notifsound_custom").unwrap_or_default();
            if muted {
                "Notification sounds are muted".into()
            } else if vol == 0 {
                "Notification volume is 0%".into()
            } else if crate::tones::play_notification(&choice, &custom, &theme, "note", vol, false) {
                format!("Playing notification preview ({vol}%)")
            } else {
                "Notification sound is set to muted".into()
            }
        }
        Act::NotifSoundStop => {
            crate::tones::stop();
            "Stopped sound preview".into()
        }
        Act::WindowsAddPrinter => match crate::printers::open_windows_add_printer() {
            Ok(()) => "Opened Windows Add Printer wizard".into(),
            Err(e) => e,
        },
        Act::OpenDevicesDrivers => {
            let exe = dir.join("aetheradmin.exe");
            if exe.is_file() {
                let _ = std::process::Command::new(exe).arg("--page=devices").spawn();
                "Opened Devices & drivers".into()
            } else {
                open("devmgmt.msc");
                "Opened Device Manager".into()
            }
        }
        Act::AddMiniPaper(preset_id) => {
            let Some(preset) = crate::printers::MINI_PAPER_PRESETS.iter().find(|p| p.id == preset_id) else {
                return "Unknown paper size".into();
            };
            let target = crate::printers::default_printer_name();
            if target.is_empty() {
                return "Set a default printer first".into();
            }
            match crate::printers::add_custom_form(&target, preset.form_name, preset.width_mm, preset.height_mm) {
                Ok(()) => format!("Added {} to {target}", preset.label),
                Err(e) => e,
            }
        }
        Act::ApplyTheme(_)
        | Act::SaveTheme
        | Act::OpenTheme
        | Act::ExportThemePreset
        | Act::RestorePrevTheme
        | Act::ResetThemeDefault => String::new(), // handled in Settings UI with live Store
        Act::ExportBackup => export_aether_backup(dir),
        Act::ImportBackup => import_aether_backup(&dir),
        Act::CalSignInGoogle => {
            let mut sent = false;
            unsafe {
                let m = RegisterWindowMessageW(w!("AetherRS.SettingsChanged"));
                if m != 0 {
                    if let Some(h) = shell_window() {
                        sent |= PostMessageW(Some(h), m, WPARAM(0x4347), LPARAM(0)).is_ok();
                    }
                }
            }
            if sent {
                "Opening the Google sign-in…".into()
            } else {
                "Turn on the AetherRS desktop first".into()
            }
        }
        Act::CalSignInMicrosoft => {
            let mut sent = false;
            unsafe {
                let m = RegisterWindowMessageW(w!("AetherRS.SettingsChanged"));
                if m != 0 {
                    if let Some(h) = shell_window() {
                        sent |= PostMessageW(Some(h), m, WPARAM(0x434D), LPARAM(0)).is_ok();
                    }
                }
            }
            if sent {
                "Opening the Microsoft sign-in…".into()
            } else {
                "Turn on the AetherRS desktop first".into()
            }
        }
        Act::OpenCalendarOAuth => {
            let cfg = crate::cal_oauth::ensure_oauth_config_file(&dir);
            if !crate::apps::edit_text(&cfg.to_string_lossy()) {
                open(&cfg.to_string_lossy());
            }
            "calendar-login.ini opened — paste Google/Microsoft Client ID and save".into()
        }
        Act::CalSignOut => {
            let mut sent = false;
            unsafe {
                let m = RegisterWindowMessageW(w!("AetherRS.SettingsChanged"));
                if m != 0 {
                    if let Some(h) = shell_window() {
                        sent |= PostMessageW(Some(h), m, WPARAM(0x4358), LPARAM(0)).is_ok();
                    }
                }
            }
            if !sent {
                let _ = crate::cal_oauth::remove_account(&dir, None);
            }
            "Signed out of your calendar accounts".into()
        }
        Act::OpenCalendarFeeds => {
            let feeds = dir.join("calendars.txt");
            if !feeds.is_file() {
                let tpl = "\
# AetherRS Calendar Feeds (Google Calendar, Microsoft Outlook/365, Apple iCloud, Nextcloud, or local .ics)\r\n\
# Paste one HTTPS iCal (.ics) link or local .ics file path per line. Lines starting with # are ignored.\r\n\
#\r\n\
# How to get your private iCal link (stays 100% local on your PC):\r\n\
# - Google Calendar: Settings -> your calendar -> Integrate calendar -> Secret address in iCal format\r\n\
# - Microsoft Outlook / 365: Settings -> Calendar -> Shared calendars -> Publish a calendar -> ICS link\r\n\
# - Apple iCloud / Nextcloud / Fastmail: Calendar share -> Public/Private Webcal (.ics) URL\r\n\
#\r\n\
# After saving this file, click 'Sync calendars now' in AetherRS Settings (or wait for auto-sync).\r\n\
\r\n";
                let _ = std::fs::write(&feeds, tpl);
            }
            if !crate::apps::edit_text(&feeds.to_string_lossy()) {
                open(&feeds.to_string_lossy());
            }
            "calendars.txt opened — paste Google/Outlook/iCloud .ics URL and save".into()
        }
        Act::SyncCalendars => {
            let sent = unsafe {
                let m = RegisterWindowMessageW(w!("AetherRS.SettingsChanged"));
                m != 0 && shell_window().is_some_and(|h| PostMessageW(Some(h), m, WPARAM(0x4359), LPARAM(0)).is_ok())
            };
            if sent {
                "Calendar sync triggered in AetherRS shell".into()
            } else {
                "Start AetherRS shell to sync calendars".into()
            }
        }
        Act::ArrangeTaskbar => {
            // SAFETY: a registered message to the shell's own window.
            let sent = unsafe {
                let m = RegisterWindowMessageW(w!("AetherRS.SettingsChanged"));
                m != 0 && shell_window().is_some_and(|h| PostMessageW(Some(h), m, WPARAM(0x5748), LPARAM(0)).is_ok())
            };
            if sent { "Drag things on the taskbar, then choose Done" } else { "Start AetherRS first to arrange the taskbar" }.into()
        }
        Act::ClockSync => super::clock::sync_now(),
        // SAFETY: a question for our own active window.
        Act::ClockSet => super::clock::set_by_hand(unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow() }),
        Act::NightLight => match shell_window() {
            // SAFETY: a message to the desktop, which shows its own window.
            Some(h) if unsafe { PostMessageW(Some(h), RegisterWindowMessageW(w!("AetherRS.SettingsChanged")), WPARAM(0x5749), LPARAM(0)) }.is_ok() => String::new(),
            _ => "The night light belongs to the AetherRS desktop, which is not running".into(),
        },
        Act::EditDesktopWidgets => {
            let mut sent = false;
            unsafe {
                let m = RegisterWindowMessageW(w!("AetherRS.SettingsChanged"));
                if m != 0 {
                    if let Some(h) = shell_window() {
                        sent |= PostMessageW(Some(h), m, WPARAM(0x5747), LPARAM(0)).is_ok();
                    }
                    if let Ok(wh) = FindWindowW(w!("AetherRSStandaloneWidgets"), PCWSTR::null()) {
                        if !wh.0.is_null() {
                            sent |= PostMessageW(Some(wh), m, WPARAM(0x5747), LPARAM(0)).is_ok();
                        }
                    }
                }
            }
            if sent {
                "Toggled Desktop Widget Edit Mode — drag/resize on desktop, then click Done".into()
            } else {
                "Start AetherRS Shell or Standalone Widgets first to edit desktop widgets".into()
            }
        }
        Act::OpenWidgetsIni => {
            let ini = dir.join("widgets.ini");
            if !ini.is_file() {
                let mut board = crate::widget_sdk::WidgetBoard::new();
                board.ensure("system", true);
                board.ensure("calendar", true);
                let _ = std::fs::write(&ini, board.format_ini());
            }
            if !crate::apps::edit_text(&ini.to_string_lossy()) {
                open(&ini.to_string_lossy());
            }
            "widgets.ini opened — save changes and reload settings".into()
        }
        Act::ApplyWidgetPreset(preset) => {
            let ini = dir.join("widgets.ini");
            let all_ids = aether_schema::widget_catalog::BUILTIN_IDS;
            let mut board = match std::fs::read_to_string(&ini) {
                Ok(text) => crate::widget_sdk::WidgetBoard::parse_ini(&text),
                Err(_) => crate::widget_sdk::WidgetBoard::new(),
            };
            let msg = match preset {
                "minimal" => {
                    board.apply_preset(crate::widget_sdk::LayoutPreset::Minimal, all_ids);
                    "Applied Minimal widget layout"
                }
                "productivity" => {
                    board.apply_preset(crate::widget_sdk::LayoutPreset::Productivity, all_ids);
                    "Applied Productivity widget layout"
                }
                "power" => {
                    board.apply_preset(crate::widget_sdk::LayoutPreset::Power, all_ids);
                    "Applied Power widget layout"
                }
                _ => {
                    board = crate::widget_sdk::WidgetBoard::new();
                    for d in aether_schema::widget_catalog::BUILTIN_WIDGETS {
                        board.ensure(d.id, d.default_enabled);
                    }
                    "Desktop widget layout reset to defaults"
                }
            };
            let _ = std::fs::write(&ini, board.format_ini());
            let _ = notify_shell();
            msg.into()
        }
        Act::StartPicture => super::start_pic::choose(),
        Act::ChooseWallpaper => super::gallery::add(crate::wall_library::Of::Pictures),
        Act::ChooseSlideshowFolder => pick_and_set_slideshow_folder(),
        Act::ChooseLiveVideo => super::gallery::add(crate::wall_library::Of::Videos),
        Act::NextVideo => match crate::wall_library::next_video() {
            Some(p) => {
                let _ = notify_shell();
                format!("Now: {}", p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
            }
            None => "Add more videos first".into(),
        },
        Act::ChoosePhotoFolder => {
            let store = Store::new();
            let Some(folder) = pick_folder("Choose the pictures for the Photos widget", &store.get("widgets", "photos").unwrap_or_default()) else {
                return "Photo folder unchanged".into();
            };
            if !store.set("widgets", "photos", Some(&folder)) {
                return "Could not save the setting".into();
            }
            let _ = notify_shell();
            format!("The Photos widget shows pictures from {folder}")
        }
        Act::NextBackground => advance_background_now(),
        Act::ChooseScreenshotFolder => {
            let store = Store::new();
            let cur = crate::snip::screenshot_dir(&store.get("capture", "folder").unwrap_or_default());
            let Some(folder) = pick_folder("Choose where screenshots are saved", &cur) else {
                return "Screenshot folder unchanged".into();
            };
            if !folder_writable(&folder) {
                return format!(
                    "Windows Security blocks AetherRS from saving in {folder}. Choose another folder, or allow AetherRS under Controlled folder access."
                );
            }
            store.set("capture", "folder", Some(&folder));
            let _ = notify_shell();
            format!("Screenshots will be saved to {folder}")
        }
        Act::OpenScreenshotFolder => {
            let folder = crate::snip::screenshot_dir(&Store::new().get("capture", "folder").unwrap_or_default());
            let _ = std::fs::create_dir_all(&folder);
            open(&folder);
            format!("Opened {folder}")
        }
        Act::ResetScreenshotFolder => {
            Store::new().set("capture", "folder", None);
            let _ = notify_shell();
            format!("Screenshots will be saved to {}", crate::snip::screenshot_dir(""))
        }
    }
}


include!("runtime.rs");
include!("updates.rs");
