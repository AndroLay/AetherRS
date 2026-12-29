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
            let cfg = crate::shell::cal_oauth::ensure_oauth_config_file(&dir);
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
                let _ = crate::shell::cal_oauth::remove_account(&dir, None);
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
            let all_ids = crate::shell::widgets::BUILTIN_IDS;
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
                    for d in crate::shell::widgets::BUILTIN_WIDGETS {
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

/// Windows folder picker starting in `start`. Returns the chosen file-system path.
pub fn pick_folder(title: &str, start: &str) -> Option<String> {
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS,
        SIGDN_FILESYSPATH,
    };
    let dlg = unsafe { CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let title_w: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    // SAFETY: title_w outlives SetTitle; the result string is freed with CoTaskMemFree.
    unsafe {
        if let Ok(o) = dlg.GetOptions() {
            let _ = dlg.SetOptions(o | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
        }
        let _ = dlg.SetTitle(windows::core::PCWSTR(title_w.as_ptr()));
        if std::path::Path::new(start).is_dir() {
            let it: windows::core::Result<IShellItem> = SHCreateItemFromParsingName(&windows::core::HSTRING::from(start), None);
            if let Ok(it) = it {
                let _ = dlg.SetFolder(&it);
            }
        }
        dlg.Show(None).ok()?;
        let p = dlg.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const std::ffi::c_void));
        s.filter(|s| !s.is_empty())
    }
}

/// True when this process can create a file in `folder` (Windows Security's Controlled folder
/// access silently refuses writes from apps it doesn't trust).
fn folder_writable(folder: &str) -> bool {
    let probe = std::path::Path::new(folder).join(".aetherrs-write-check");
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

thread_local! {
    static LIVE_SW_CACHE: std::cell::RefCell<std::collections::HashMap<LiveSwitch, (std::time::Instant, bool)>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

pub fn live_switch_state(sw: LiveSwitch) -> bool {
    if let Some(q) = quick_state(sw) {
        return q == Quick::On;
    }
    if let Some(on) = super::privacy::privacy_state(sw) {
        return on;
    }
    let now = std::time::Instant::now();
    if let Some(v) = LIVE_SW_CACHE.with(|c| {
        c.borrow().get(&sw).and_then(|&(t, val)| (now.duration_since(t).as_millis() < 750).then_some(val))
    }) {
        return v;
    }
    let val = match sw {
        LiveSwitch::Startup => startup_enabled(),
        LiveSwitch::Governor => is_process_running("aethergov.exe"),
        LiveSwitch::SlideshowShuffle => crate::reg::get_dword(WIN_SLIDESHOW_KEY, "Shuffle").unwrap_or(0) != 0,
        LiveSwitch::Pc(p) => super::quick::pc_switch(p),
        _ => false,
    };
    LIVE_SW_CACHE.with(|c| {
        c.borrow_mut().insert(sw, (now, val));
    });
    val
}

/// Apply a unified single On/Off switch and return `(message, verified_ok)`.
/// `verified_ok` is `true` only when the operation succeeded and the real Windows state matches `on`.
pub fn set_live_switch(sw: LiveSwitch, on: bool) -> (String, bool) {
    LIVE_SW_CACHE.with(|c| c.borrow_mut().clear());
    if let Some(said) = super::privacy::set_privacy(sw, on) {
        let ok = super::privacy::privacy_state(sw).is_none_or(|v| v == on);
        return (said, ok);
    }
    let dir = install_dir();
    match sw {
        LiveSwitch::Wifi | LiveSwitch::Bluetooth | LiveSwitch::Sound => {
            let msg = quick_set(sw, on);
            let bad = msg.to_ascii_lowercase().contains("could not") || msg.to_ascii_lowercase().contains("failed");
            (msg, !bad)
        }
        LiveSwitch::Pc(p) => match super::quick::set_pc_switch(p, on) {
            None => (if on { "On" } else { "Off" }.into(), true),
            Some(err) => (err.into(), false),
        },
        LiveSwitch::Startup => {
            let msg = set_startup_enabled(on, &dir);
            (msg, startup_enabled() == on)
        }
        LiveSwitch::Governor => {
            let msg = set_governor_running(on, &dir);
            (msg, is_process_running("aethergov.exe") == on)
        }
        LiveSwitch::SlideshowShuffle => {
            crate::reg::set_dword(WIN_SLIDESHOW_KEY, "Shuffle", if on { 1 } else { 0 });
            let _ = notify_shell();
            let ok = (crate::reg::get_dword(WIN_SLIDESHOW_KEY, "Shuffle").unwrap_or(0) != 0) == on;
            (format!("Slideshow shuffle {}", if on { "On" } else { "Off" }), ok)
        }
        _ => (String::new(), true), // privacy switches, handled above
    }
}

thread_local! {
    static SHELL_RUN_CACHE: std::cell::Cell<(Option<std::time::Instant>, bool)> =
        const { std::cell::Cell::new((None, false)) };
}

fn invalidate_shell_cache() {
    SHELL_RUN_CACHE.with(|c| c.set((None, false)));
    LIVE_SW_CACHE.with(|c| c.borrow_mut().clear());
}

/// Live `(enabled, mode)` state of a smart module (`AetherRS only` vs `Side by Side` + `On/Off`).
pub fn module_state(store: &Store, m: ModuleId) -> (bool, ModuleMode) {
    match m {
        ModuleId::Shell => {
            let saved = ModuleMode::from_ini(store.get("shell", "shell_mode").as_deref());
            let now = std::time::Instant::now();
            let running = if let (Some(t), val) = SHELL_RUN_CACHE.with(|c| c.get()) {
                if now.duration_since(t).as_millis() < 750 {
                    val
                } else {
                    let v = shell_running()
                        || is_process_running("aethershell.exe")
                        || (saved == ModuleMode::Replace && is_process_running("aetherboot.exe"));
                    SHELL_RUN_CACHE.with(|c| c.set((Some(now), v)));
                    v
                }
            } else {
                let v = shell_running()
                    || is_process_running("aethershell.exe")
                    || (saved == ModuleMode::Replace && is_process_running("aetherboot.exe"));
                SHELL_RUN_CACHE.with(|c| c.set((Some(now), v)));
                v
            };
            let mode = if running {
                if !is_explorer_shell() || (saved == ModuleMode::Replace && is_process_running("aetherboot.exe")) {
                    ModuleMode::Replace
                } else {
                    ModuleMode::SideBySide
                }
            } else {
                saved
            };
            (running, mode)
        }
        ModuleId::Files => {
            let on = store
                .get("files", "own")
                .and_then(|v| v.trim().parse::<i32>().ok())
                .map(|n| n != 0)
                .unwrap_or(true);
            let mode = ModuleMode::from_ini(store.get("files", "mode").as_deref());
            (on, mode)
        }
        ModuleId::App(a) => {
            let on = store
                .get("apps", a.key())
                .and_then(|v| v.trim().parse::<i32>().ok())
                .map(|n| n != 0)
                .unwrap_or(true);
            let mode = ModuleMode::from_ini(store.get("apps", &format!("{}_mode", a.key())).as_deref());
            (on, mode)
        }
    }
}

/// Toggle a smart module On or Off without closing open user app windows or losing unsaved work.
pub fn set_module_enabled(store: &Store, m: ModuleId, on: bool) -> String {
    let dir = install_dir();
    match m {
        ModuleId::Shell => {
            invalidate_shell_cache();
            if on {
                let mode = ModuleMode::from_ini(store.get("shell", "shell_mode").as_deref());
                match mode {
                    ModuleMode::Replace => start_aether_shell(&dir),
                    ModuleMode::SideBySide => start_aether_side_by_side(&dir),
                }
            } else {
                stop_all_aether_safely(&dir)
            }
        }
        ModuleId::Files => {
            let _ = store.set("files", "own", Some(if on { "1" } else { "0" }));
            let desktop = shell_running() && !is_explorer_shell();
            crate::apps::sync();
            crate::handlers::sync(desktop);
            sync_apps_only_runtime(store);
            let _ = notify_shell();
            if on {
                let mode = ModuleMode::from_ini(store.get("files", "mode").as_deref());
                if mode == ModuleMode::Replace {
                    "File Explorer On (AetherRS only — replaces Windows Explorer)".into()
                } else {
                    "File Explorer On (Side by Side with Windows Explorer)".into()
                }
            } else {
                "File Explorer Off · using Windows File Explorer".into()
            }
        }
        ModuleId::App(a) => {
            let _ = store.set("apps", a.key(), Some(if on { "1" } else { "0" }));
            crate::apps::sync();
            sync_apps_only_runtime(store);
            let _ = notify_shell();
            if on {
                let mode = ModuleMode::from_ini(store.get("apps", &format!("{}_mode", a.key())).as_deref());
                if mode == ModuleMode::Replace {
                    format!("{} On (AetherRS only — replaces Windows app)", a.label())
                } else {
                    format!("{} On (Side by Side with Windows app)", a.label())
                }
            } else {
                format!("{} Off · using built-in Windows app", a.label())
            }
        }
    }
}

/// Switch a smart module between `AetherRS only` and `Side by Side` without closing open user windows.
pub fn set_module_mode(store: &Store, m: ModuleId, mode: ModuleMode) -> String {
    let dir = install_dir();
    match m {
        ModuleId::Shell => {
            invalidate_shell_cache();
            let full = mode == ModuleMode::Replace;
            let _ = store.set("shell", "shell_mode", Some(mode.as_ini()));
            let _ = store.set("shell", "startup_full", Some(if full { "1" } else { "0" }));
            sync_startup_if_enabled();
            let running = shell_running() || is_process_running("aethershell.exe");
            if running {
                if full {
                    start_aether_shell(&dir)
                } else {
                    start_aether_side_by_side(&dir)
                }
            } else {
                format!("Shell mode set to {} — turn switch On to start", mode.label())
            }
        }
        ModuleId::Files => {
            let _ = store.set("files", "mode", Some(mode.as_ini()));
            let (on, _) = module_state(store, ModuleId::Files);
            let desktop = shell_running() && !is_explorer_shell();
            crate::apps::sync();
            crate::handlers::sync(desktop);
            sync_apps_only_runtime(store);
            let _ = notify_shell();
            if on {
                format!("File Explorer: {}", mode.label())
            } else {
                format!("File Explorer mode: {} (turn switch On to activate)", mode.label())
            }
        }
        ModuleId::App(a) => {
            let mk = format!("{}_mode", a.key());
            let _ = store.set("apps", &mk, Some(mode.as_ini()));
            let (on, _) = module_state(store, ModuleId::App(a));
            crate::apps::sync();
            sync_apps_only_runtime(store);
            let _ = notify_shell();
            if on {
                format!("{}: {}", a.label(), mode.label())
            } else {
                format!("{} mode: {} (turn switch On to activate)", a.label(), mode.label())
            }
        }
    }
}

/// Keep HKCU folder handlers and the optional Apps-only trigger listener synced with `settings.ini`.
pub fn sync_apps_only_runtime(store: &Store) {
    let dir = install_dir();
    let apps_only = store
        .get("shell", "shell_mode")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("appsonly"));
    if apps_only {
        crate::handlers::sync(false);
        crate::apps_triggers::sync(&dir, startup_enabled());
    } else if !shell_running() {
        crate::apps_triggers::stop();
    }
}

/// Active index of the 1-click mode bar (`0` = Only AetherRS, `1` = Side by Side, `2` = Apps only, `3` = Windows only).
pub fn smart_preset_state(store: &Store) -> usize {
    let raw_mode = store.get("shell", "shell_mode").unwrap_or_default();
    if raw_mode.trim().eq_ignore_ascii_case("appsonly") && !shell_running() {
        return 2;
    }
    let (shell_on, shell_mode) = module_state(store, ModuleId::Shell);
    let (files_on, files_mode) = module_state(store, ModuleId::Files);
    if !shell_on && !files_on {
        return 3;
    }
    if !shell_on {
        return 2;
    }
    if shell_mode == ModuleMode::SideBySide || (files_on && files_mode == ModuleMode::SideBySide) {
        return 1;
    }
    0
}

/// Snapshot of shell/files/apps INI keys so a failed mode switch can roll back cleanly.
struct ModeSnapshot {
    entries: Vec<(String, String, Option<String>)>,
}

impl ModeSnapshot {
    fn capture(store: &Store) -> Self {
        let mut entries = Vec::with_capacity(4 + ALL_APP_MODS.len() * 2);
        for (sec, key) in [
            ("shell", "shell_mode"),
            ("shell", "startup_full"),
            ("shell", "stopHosts"),
            ("files", "own"),
            ("files", "mode"),
            ("governor", "profile"),
        ] {
            entries.push((sec.into(), key.into(), store.get(sec, key)));
        }
        for &a in ALL_APP_MODS {
            let k = a.key();
            let mk = format!("{k}_mode");
            entries.push(("apps".into(), k.into(), store.get("apps", k)));
            entries.push(("apps".into(), mk.clone(), store.get("apps", &mk)));
        }
        Self { entries }
    }

    fn restore(&self, store: &Store) {
        for (sec, key, val) in &self.entries {
            let _ = store.set(sec, key, val.as_deref());
        }
        store.clear_cache();
        crate::apps::sync();
        invalidate_shell_cache();
    }
}

/// Apply one of the 4 modes (`0` Only AetherRS, `1` Side by Side, `2` Apps only, `3` Windows only).
/// Never closes or terminates open user apps (Notepad, File Explorer, Copy Progress, Recorder, etc.)
/// and rolls back settings if the target desktop shell fails to come up.
pub fn apply_smart_preset(store: &Store, idx: usize) -> String {
    let dir = install_dir();
    let snap = ModeSnapshot::capture(store);
    invalidate_shell_cache();
    match idx {
        0 => {
            if !dir.join("aethershell.exe").is_file() {
                return format!("Could not switch mode — aethershell.exe not found in {}", dir.display());
            }
            crate::apps_triggers::remove_all();
            let _ = store.set("shell", "shell_mode", Some("replace"));
            let _ = store.set("shell", "startup_full", Some("1"));
            let _ = store.set("shell", "stopHosts", Some(DEFAULT_STOP_HOSTS));
            let _ = store.set("files", "own", Some("1"));
            let _ = store.set("files", "mode", Some("replace"));
            let _ = store.set("governor", "profile", Some("aggressive"));
            for &a in ALL_APP_MODS {
                let _ = store.set("apps", a.key(), Some("1"));
                let _ = store.set("apps", &format!("{}_mode", a.key()), Some("replace"));
            }
            crate::apps::sync();
            crate::handlers::sync(true);
            sync_startup_if_enabled();
            let _ = set_governor_running(true, &dir);
            let res = start_aether_shell(&dir);
            if res.contains("could not be started") || res.contains("not found") {
                snap.restore(store);
                crate::handlers::sync(false);
                return format!("Could not switch to AetherRS only — restored previous settings ({res})");
            }
            invalidate_shell_cache();
            "AetherRS now replaces the Windows desktop".into()
        }
        1 => {
            if !dir.join("aethershell.exe").is_file() {
                return format!("Could not switch mode — aethershell.exe not found in {}", dir.display());
            }
            crate::apps_triggers::remove_all();
            let res = start_aether_side_by_side(&dir);
            if res.contains("could not be started") || res.contains("not found") || res.starts_with("Could not ") {
                snap.restore(store);
                return res;
            }
            let _ = store.set("shell", "shell_mode", Some("sidebyside"));
            let _ = store.set("shell", "startup_full", Some("0"));
            let _ = store.set("files", "own", Some("1"));
            let _ = store.set("files", "mode", Some("sidebyside"));
            for &a in ALL_APP_MODS {
                let _ = store.set("apps", a.key(), Some("1"));
                let _ = store.set("apps", &format!("{}_mode", a.key()), Some("sidebyside"));
            }
            crate::apps::sync();
            crate::handlers::sync(false);
            sync_startup_if_enabled();
            let _ = notify_shell();
            invalidate_shell_cache();
            "AetherRS now runs beside the Windows desktop".into()
        }
        2 => {
            // Apps only: restore Windows desktop FIRST and stop only desktop shell daemons.
            // Open user apps (Notepad, File Explorer, Copy Progress, Sound Recorder, etc.) stay open.
            let was_startup = startup_enabled();
            let keep_livewall = store.get("livewall", "on").as_deref() == Some("1");
            let (_stopped, explorer_ok) = stop_desktop_shell_only(&dir, !keep_livewall);
            if !explorer_ok {
                // Never leave the user with an empty desktop: restore previous desktop shell & settings.
                snap.restore(store);
                let _ = start_aether_shell(&dir);
                return "Could not bring back the Windows desktop — kept previous mode so your desktop stays available".into();
            }
            let _ = store.set("shell", "shell_mode", Some("appsonly"));
            let _ = store.set("shell", "startup_full", Some("0"));
            let _ = store.set("files", "own", Some("1"));
            let _ = store.set("files", "mode", Some("replace"));
            for &a in ALL_APP_MODS {
                let _ = store.set("apps", a.key(), Some("1"));
                let _ = store.set("apps", &format!("{}_mode", a.key()), Some("replace"));
            }
            // Remove shell startup entries so aethershell/aetherboot never launch on sign-in.
            crate::reg::delete_value(RUN_KEY, RUN_VAL);
            crate::logon_task::remove();
            crate::apps::sync();
            crate::handlers::sync(false);
            crate::apps_triggers::sync(&dir, was_startup);
            invalidate_shell_cache();
            "Apps-only mode active — Windows keeps the desktop, your open apps stayed open".into()
        }
        _ => {
            // Windows only: restore Windows desktop FIRST and stop only desktop shell daemons.
            // Never kill or close open user apps (Notepad, File Explorer, Copy Progress, etc.).
            let taskmgr_ok = crate::apps_triggers::give_back_taskmgr(&dir);
            let (_stopped, explorer_ok) = stop_desktop_shell_only(&dir, true);
            if !explorer_ok {
                snap.restore(store);
                let _ = start_aether_shell(&dir);
                return "Could not bring back the Windows desktop — kept previous mode so your desktop stays available".into();
            }
            crate::apps_triggers::remove_all();
            let _ = store.set("shell", "shell_mode", Some("replace"));
            crate::to_windows::startup_off(); // "Windows only" also holds after the next sign-in
            crate::to_windows::leave_shortcuts();
            let _ = store.set("files", "own", Some("0"));
            for &a in ALL_APP_MODS {
                let _ = store.set("apps", a.key(), Some("0"));
            }
            crate::handlers::give_back();
            crate::apps::sync();
            invalidate_shell_cache();
            if taskmgr_ok {
                "AetherRS desktop is off. The Windows desktop is back and your open apps stayed open".into()
            } else {
                "The Windows desktop is back (Ctrl+Shift+Esc Task Manager redirect was kept because admin permission was cancelled)".into()
            }
        }
    }
}

/// Gracefully post `WM_CLOSE` to top-level windows belonging to `exe_name` so unsaved documents are never lost.
fn close_windows_for_exe(exe_name: &str, exclude_pid: Option<u32>) -> usize {
    let mut pids: Vec<u32> = Vec::new();
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            if Process32FirstW(snap, &mut pe).is_ok() {
                loop {
                    let pid = pe.th32ProcessID;
                    if exclude_pid != Some(pid) && from_wide(&pe.szExeFile).eq_ignore_ascii_case(exe_name) {
                        pids.push(pid);
                    }
                    if Process32NextW(snap, &mut pe).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
    }
    if pids.is_empty() {
        return 0;
    }
    struct Ctx {
        pids: Vec<u32>,
        closed: usize,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        let ctx = &mut *(lp.0 as *mut Ctx);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != 0 && ctx.pids.contains(&pid) {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            ctx.closed += 1;
        }
        BOOL(1)
    }
    let mut ctx = Ctx { pids, closed: 0 };
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut ctx as *mut Ctx as isize));
    }
    ctx.closed
}

fn start_aether_side_by_side(dir: &Path) -> String {
    let shell_exe = dir.join("aethershell.exe");
    if !shell_exe.is_file() {
        return format!("aethershell.exe not found in {}", dir.display());
    }
    crate::to_windows::came_back(true);
    sync_startup_if_enabled();

    // If currently in Full Shell mode (Explorer stopped), restore Windows Explorer AND wait for
    // aetherboot.exe to finish exiting cleanly BEFORE clearing StopRequested or starting aethershell.
    // Otherwise aetherboot can treat the quick shell exit as a failed start and take over again.
    if !explorer_taskbar_ready() || is_process_running("aetherboot.exe") {
        let (_stopped, explorer_ok) = stop_desktop_shell_only(dir, false);
        if !explorer_ok {
            return "Could not bring back the Windows desktop for Side by Side mode".into();
        }
    }

    if shell_running() || is_process_running("aethershell.exe") {
        invalidate_shell_cache();
        return "AetherRS is already running Side by Side with Windows Explorer".into();
    }
    match std::process::Command::new(&shell_exe).current_dir(dir).spawn() {
        Ok(_) => {
            invalidate_shell_cache();
            "AetherRS started Side by Side with Windows Explorer".into()
        }
        Err(_) => "AetherRS could not be started".into(),
    }
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VAL: &str = "AetherRS";

/// Pure helper: build the per-user `HKCU\...\Run\AetherRS` startup command line.
pub fn startup_command_for(dir: &Path, full_shell: bool) -> String {
    if full_shell {
        format!("\"{}\" --switch --login", dir.join("aetherboot.exe").display())
    } else {
        format!("\"{}\"", dir.join("aethershell.exe").display())
    }
}

/// Sync the existing `Run\AetherRS` startup entry when the user changes Shell mode.
pub fn sync_startup_if_enabled() {
    if crate::reg::get_string(RUN_KEY, RUN_VAL).is_some() {
        let dir = install_dir();
        let _ = set_startup_enabled(true, &dir);
    }
}

fn startup_enabled() -> bool {
    crate::reg::get_string(RUN_KEY, RUN_VAL).is_some_and(|v| !v.trim().is_empty())
        || crate::reg::get_string(RUN_KEY, "AetherRSTriggers").is_some_and(|v| !v.trim().is_empty())
}

fn set_startup_enabled(enable: bool, dir: &Path) -> String {
    if !enable {
        crate::logon_task::remove(); // without the Run entry it would do nothing anyway
        crate::reg::delete_value(RUN_KEY, "AetherRSTriggers");
        if crate::reg::delete_value(RUN_KEY, RUN_VAL) {
            return "AetherRS no longer starts when you sign in".into();
        }
        return "AetherRS does not start when you sign in".into();
    }
    let store = Store::new();
    if store.get("shell", "shell_mode").is_some_and(|v| v.trim().eq_ignore_ascii_case("appsonly")) {
        crate::reg::delete_value(RUN_KEY, RUN_VAL);
        crate::logon_task::remove();
        crate::apps_triggers::sync(dir, true);
        return "Apps-only triggers start when you sign in".into();
    }
    let full = ModuleMode::from_ini(store.get("shell", "shell_mode").as_deref()) == ModuleMode::Replace;
    let exe = dir.join(if full { "aetherboot.exe" } else { "aethershell.exe" });
    if !exe.is_file() {
        return format!("{} not found in {}", exe.file_name().and_then(|n| n.to_str()).unwrap_or("AetherRS"), dir.display());
    }
    let cmd = startup_command_for(dir, full);
    if crate::reg::set_string(RUN_KEY, RUN_VAL, &cmd) {
        if let Err(e) = crate::logon_task::create(dir) {
            crate::log::log(&format!("sign-in task: {e}; AetherRS starts with the other startup programs"));
        }
        if full {
            "AetherRS starts when you sign in".into()
        } else {
            "AetherRS starts beside Windows when you sign in".into()
        }
    } else {
        "The start with Windows could not be changed".into()
    }
}

fn start_aether_shell(dir: &Path) -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    if (shell_running() || is_process_running("aethershell.exe")) && !is_explorer_shell() {
        return "AetherRS is running already".into();
    }
    crate::to_windows::came_back(true);
    sync_startup_if_enabled();

    // Seed lightweight Windows background host trimming on first run (honors explicit user edits).
    let store = Store::new();
    if store.get("shell", "stopHosts").is_none() {
        let _ = store.set("shell", "stopHosts", Some(DEFAULT_STOP_HOSTS));
    }
    let _ = crate::reg::delete_value(crate::reg::OUR_KEY, "StopRequested");

    // Start background Resource Governor if configured and not already running.
    let gov_exe = dir.join("aethergov.exe");
    let gov_cfg = crate::gov_logic::GovernorConfig::load_from_ini(&dir.join("settings.ini"));
    if gov_exe.is_file()
        && gov_cfg.profile != crate::gov_logic::GovernorProfile::Off
        && !is_process_running("aethergov.exe")
    {
        let _ = std::process::Command::new(&gov_exe)
            .args(["run", "--hidden"])
            .current_dir(dir)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }

    // Prefer aetherboot.exe in Full Shell mode so Explorer and redundant Windows background hosts
    // are replaced cleanly for maximum RAM savings.
    let boot_exe = dir.join("aetherboot.exe");
    if boot_exe.is_file() {
        let arg = if is_explorer_shell() { "--switch" } else { "--no-startup" };
        return match std::process::Command::new(&boot_exe).arg(arg).current_dir(dir).spawn() {
            Ok(_) => "AetherRS is taking over the desktop…".into(),
            Err(_) => "AetherRS could not be started".into(),
        };
    }

    let shell_exe = dir.join("aethershell.exe");
    if !shell_exe.is_file() {
        return format!("aethershell.exe not found in {}", dir.display());
    }
    match std::process::Command::new(&shell_exe).current_dir(dir).spawn() {
        Ok(_) => "AetherRS started".into(),
        Err(_) => "AetherRS could not be started".into(),
    }
}

fn explorer_taskbar_ready() -> bool {
    if !is_explorer_shell() {
        return false;
    }
    let tray = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).unwrap_or_default() };
    !tray.0.is_null()
}

pub(crate) fn terminate_by_name(exe_name: &str) -> usize {
    use windows::Win32::System::Threading::{TerminateProcess, PROCESS_TERMINATE};
    let mut n = 0usize;
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            if Process32FirstW(snap, &mut pe).is_ok() {
                loop {
                    if from_wide(&pe.szExeFile).eq_ignore_ascii_case(exe_name) {
                        if let Ok(hp) = OpenProcess(PROCESS_TERMINATE, false, pe.th32ProcessID) {
                            if TerminateProcess(hp, 0).is_ok() {
                                n += 1;
                            }
                            let _ = CloseHandle(hp);
                        }
                    }
                    if Process32NextW(snap, &mut pe).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
    }
    n
}

/// Desktop shell / background daemon processes owned by the AetherRS desktop shell.
/// Strictly separate from user-facing apps (`USER_APP_PROCESSES`) so switching desktop modes
/// NEVER terminates user documents, file transfers, or recordings.
pub const DESKTOP_SHELL_PROCESSES: &[&str] = &[
    "aetherboot.exe",
    "aethershell.exe",
    "aetherguard.exe",
    "aethergov.exe",
    "aetherisland.exe",
    "aetherwidgets.exe",
];

/// User-facing AetherRS application processes `(exe, display_name)`.
/// Mode switches MUST NEVER close or kill these. Only explicit uninstallation may ask the user
/// to save & close them politely via `WM_CLOSE`.
pub const USER_APP_PROCESSES: &[(&str, &str)] = &[
    ("aetherfiles.exe", "AetherRS File Explorer"),
    ("aethernotepad.exe", "AetherRS Notepad"),
    ("aethercopy.exe", "AetherRS File Transfer"),
    ("aetherrecorder.exe", "AetherRS Sound Recorder"),
    ("aethercam.exe", "AetherRS Camera"),
    ("aetherphotos.exe", "AetherRS Photos"),
    ("aethermedia.exe", "AetherRS Media Player"),
    ("aethertaskmgr.exe", "AetherRS Task Manager"),
    ("aethercleanup.exe", "AetherRS Disk Cleanup"),
    ("aethertools.exe", "AetherRS Daily Tools"),
    ("aethercalc.exe", "AetherRS Calculator"),
    ("aetherclock.exe", "AetherRS Clock"),
    ("aethersnip.exe", "AetherRS Snipping Tool"),
    ("aethervolmixer.exe", "AetherRS Volume Mixer"),
    ("aetheradmin.exe", "AetherRS System Tools"),
    ("aethersearch.exe", "AetherRS Fast File Search"),
    ("aethersettings.exe", "AetherRS Settings"),
];

/// Returns `(exe, display_name)` for each user-facing AetherRS app currently running.
pub fn running_user_apps(exclude_self: bool) -> Vec<(&'static str, &'static str)> {
    let my_pid = std::process::id();
    let mut found: Vec<(&'static str, &'static str)> = Vec::new();
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            if Process32FirstW(snap, &mut pe).is_ok() {
                loop {
                    let pid = pe.th32ProcessID;
                    if !(exclude_self && pid == my_pid) {
                        let name = from_wide(&pe.szExeFile);
                        if let Some(&pair) = USER_APP_PROCESSES.iter().find(|(exe, _)| name.eq_ignore_ascii_case(exe)) {
                            if !found.iter().any(|(e, _)| e.eq_ignore_ascii_case(pair.0)) {
                                found.push(pair);
                            }
                        }
                    }
                    if Process32NextW(snap, &mut pe).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
    }
    found
}

/// Politely asks all open user-facing AetherRS apps to close via `WM_CLOSE` and waits up to
/// `timeout_ms`. NEVER calls `TerminateProcess` on user apps — returns whichever apps stayed open
/// (e.g. unsaved Notepad prompt or active File Transfer / Sound Recorder).
pub fn close_user_apps_gracefully(exclude_self: bool, timeout_ms: u64) -> Vec<(&'static str, &'static str)> {
    let skip_pid = exclude_self.then(std::process::id);
    let open = running_user_apps(exclude_self);
    if open.is_empty() {
        return open;
    }
    for (exe, _) in &open {
        let _ = close_windows_for_exe(exe, skip_pid);
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
    loop {
        let still = running_user_apps(exclude_self);
        if still.is_empty() || std::time::Instant::now() >= deadline {
            return still;
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
}

/// Restore normal Windows desktop & taskbar FIRST, then cleanly stop ONLY desktop shell daemons
/// (`aethershell`, `aetherboot`, `aetherisland`, `aetherwidgets`, `aethergov`, `aetherguard`, and
/// optionally `aetherwall`). Open user apps (`USER_APP_PROCESSES`) are NEVER closed or killed.
pub fn stop_desktop_shell_only(dir: &Path, stop_livewall: bool) -> (usize, bool) {
    use std::os::windows::process::CommandExt;
    use windows::Win32::System::Threading::{TerminateProcess, PROCESS_TERMINATE};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let my_pid = std::process::id();
    let mut stopped = 0usize;

    // Signal aetherboot.exe that this is an intentional stop so it immediately restores
    // Windows Explorer instead of treating a short session as a crash-restart.
    let _ = crate::reg::set_our_dword("StopRequested", 1);

    // 1. Release AetherRS shell cleanly first so "Progman" is freed for Windows explorer.exe
    //    (and aetherboot.exe immediately starts explorer.exe & waits for Shell_TrayWnd).
    let shell_exe = dir.join("aethershell.exe");
    if is_process_running("aethershell.exe") {
        if shell_exe.is_file() {
            if let Ok(mut child) = std::process::Command::new(&shell_exe)
                .arg("--exit")
                .current_dir(dir)
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
            {
                let _ = child.wait();
            }
            for _ in 0..25 {
                if !is_process_running("aethershell.exe") {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        }
        // Only if aethershell.exe hung while holding Progman, terminate it so explorer.exe can claim the desktop.
        if is_process_running("aethershell.exe") && !explorer_taskbar_ready() {
            let _ = terminate_by_name("aethershell.exe");
        }
        stopped += 1;
    }

    // 2. Restore normal Windows Explorer & wait until desktop + taskbar (Shell_TrayWnd) are visibly back
    //    BEFORE stopping any remaining AetherRS shell daemons. Retry once if Explorer was slow to claim Progman.
    if !explorer_taskbar_ready() {
        if is_process_running("aetherboot.exe") {
            for _ in 0..20 {
                if explorer_taskbar_ready() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        }
        for _attempt in 0..2 {
            if explorer_taskbar_ready() {
                break;
            }
            // If explorer.exe is already starting (e.g. launched by aetherboot.exe), wait for its
            // taskbar instead of spawning a second explorer.exe that opens a stray File Explorer window.
            if is_process_running("explorer.exe") {
                for _ in 0..25 {
                    std::thread::sleep(std::time::Duration::from_millis(160));
                    if explorer_taskbar_ready() {
                        break;
                    }
                }
                if explorer_taskbar_ready() {
                    break;
                }
            }
            let exp_path = std::env::var("SystemRoot")
                .map(|r| PathBuf::from(r).join("explorer.exe"))
                .ok()
                .filter(|p| p.is_file())
                .unwrap_or_else(|| PathBuf::from("explorer.exe"));
            let _ = std::process::Command::new(&exp_path).spawn();
            for _ in 0..40 {
                std::thread::sleep(std::time::Duration::from_millis(200));
                if explorer_taskbar_ready() {
                    break;
                }
            }
        }
    }
    let explorer_ok = explorer_taskbar_ready() || is_explorer_shell() || is_process_running("explorer.exe");

    // 3. Wait for aetherboot.exe to finish observing StopRequested=1 and exit cleanly BEFORE clearing
    //    StopRequested (prevents aetherboot from misinterpreting a fast mode switch as a crash-restart).
    for _ in 0..20 {
        if !is_process_running("aetherboot.exe") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }

    let gov_exe = dir.join("aethergov.exe");
    if is_process_running("aethergov.exe") && gov_exe.is_file() {
        let _ = std::process::Command::new(&gov_exe)
            .arg("restore")
            .current_dir(dir)
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }

    if stop_livewall && is_process_running("aetherwall.exe") {
        let _ = close_windows_for_exe("aetherwall.exe", Some(my_pid));
        for _ in 0..10 {
            if !is_process_running("aetherwall.exe") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(120));
        }
    }

    // Stop ONLY desktop shell daemons (never user apps!).
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            if Process32FirstW(snap, &mut pe).is_ok() {
                loop {
                    let pid = pe.th32ProcessID;
                    let name = from_wide(&pe.szExeFile);
                    let is_shell_daemon = DESKTOP_SHELL_PROCESSES.iter().any(|r| name.eq_ignore_ascii_case(r))
                        || (stop_livewall && name.eq_ignore_ascii_case("aetherwall.exe"));
                    if pid != my_pid && is_shell_daemon {
                        if let Ok(hp) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                            if TerminateProcess(hp, 0).is_ok() {
                                stopped += 1;
                            }
                            let _ = CloseHandle(hp);
                        }
                    }
                    if Process32NextW(snap, &mut pe).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
    }

    let _ = crate::reg::delete_value(crate::reg::OUR_KEY, "StopRequested");
    crate::apps_triggers::stop();
    invalidate_shell_cache();
    (stopped, explorer_ok)
}

/// Kept for compatibility with callers expecting the old name: stops desktop shell daemons only
/// (never force-kills user apps!). When `keep_self` is false, also politely asks Settings to close.
pub fn stop_all_aether_processes(dir: &Path, keep_self: bool) -> (usize, bool) {
    if !keep_self {
        let _ = close_windows_for_exe("aethersettings.exe", Some(std::process::id()));
    }
    stop_desktop_shell_only(dir, true)
}

fn stop_all_aether_safely(dir: &Path) -> String {
    let (stopped, explorer_ok) = stop_desktop_shell_only(dir, true);
    crate::to_windows::leave_shortcuts();
    let desk = if explorer_ok {
        "The Windows desktop is back"
    } else {
        "started Windows Explorer"
    };
    if stopped == 0 {
        format!("{desk} · AetherRS desktop was off already")
    } else {
        format!("{desk} · AetherRS desktop is off (open apps stayed open)")
    }
}

pub(crate) fn is_process_running(exe_name: &str) -> bool {
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return false;
        };
        let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = false;
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                if from_wide(&pe.szExeFile).eq_ignore_ascii_case(exe_name) {
                    found = true;
                    break;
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

fn is_explorer_shell() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};
    unsafe {
        let sw = GetShellWindow();
        if sw.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(sw, Some(&mut pid));
        if pid == 0 {
            return false;
        }
        let Ok(hp) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut buf = [0u16; 512];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(hp, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(hp);
        if !ok {
            return false;
        }
        let path = String::from_utf16_lossy(&buf[..n as usize]);
        path.rsplit('\\').next().is_some_and(|f| f.eq_ignore_ascii_case("explorer.exe"))
    }
}

fn set_governor_running(enable: bool, dir: &Path) -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let gov = dir.join("aethergov.exe");
    if !gov.is_file() {
        return "aethergov.exe not found in install folder".into();
    }
    if !enable {
        let _ = terminate_by_name("aethergov.exe");
        let _ = std::process::Command::new(&gov).arg("restore").current_dir(dir).creation_flags(CREATE_NO_WINDOW).output();
        return "The background app optimizer is off".into();
    }
    let store = Store::new();
    if store.get("governor", "profile").is_some_and(|v| v.trim().eq_ignore_ascii_case("off")) {
        let _ = store.set("governor", "profile", Some("balanced"));
    }
    if is_process_running("aethergov.exe") {
        return "The background app optimizer is on already".into();
    }
    match std::process::Command::new(&gov)
        .args(["run", "--hidden"])
        .current_dir(dir)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    {
        Ok(_) => "The background app optimizer is on".into(),
        Err(_) => "The background app optimizer could not be started".into(),
    }
}

fn gov_apply_now(dir: &Path) -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let gov = dir.join("aethergov.exe");
    if !gov.is_file() {
        return "aethergov.exe not found in install folder".into();
    }
    match std::process::Command::new(&gov).arg("apply").current_dir(dir).creation_flags(CREATE_NO_WINDOW).output() {
        Ok(o) => {
            let line = String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("Memory was freed").trim().to_string();
            if line.is_empty() { "Memory was freed".into() } else { line }
        }
        Err(_) => "Memory could not be freed".into(),
    }
}

fn gov_restore_now(dir: &Path) -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let gov = dir.join("aethergov.exe");
    if !gov.is_file() {
        return "aethergov.exe not found in install folder".into();
    }
    let ok = std::process::Command::new(&gov).arg("restore").current_dir(dir).creation_flags(CREATE_NO_WINDOW).status().is_ok_and(|s| s.success());
    if ok {
        "All apps run at normal speed again".into()
    } else {
        "The normal speed could not be brought back".into()
    }
}

fn parse_semver(s: &str) -> Option<(u32, u32, u32)> {
    let trimmed = s.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next().and_then(|p| p.parse::<u32>().ok()).unwrap_or(0);
    let patch = parts.next().and_then(|p| p.parse::<u32>().ok()).unwrap_or(0);
    Some((major, minor, patch))
}

fn extract_json_tag_name(body: &str) -> Option<String> {
    let key = "\"tag_name\"";
    let pos = body.find(key)?;
    let rest = &body[pos + key.len()..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    let after = after.strip_prefix('"')?;
    let end = after.find('"')?;
    let tag = after[..end].trim();
    (!tag.is_empty()).then(|| tag.to_string())
}

#[link(name = "urlmon")]
extern "system" {
    fn URLDownloadToFileW(
        caller: *mut std::ffi::c_void,
        sz_url: *const u16,
        sz_filename: *const u16,
        dw_reserved: u32,
        lpfn_cb: *mut std::ffi::c_void,
    ) -> i32;
}

/// One file from the internet to `dst`.
fn fetch(url: &str, dst: &std::path::Path) -> Result<(), String> {
    let _ = std::fs::remove_file(dst);
    let (url_w, dst_w) = (to_wide_z(url), to_wide_z(&dst.to_string_lossy()));
    // SAFETY: NUL-terminated UTF-16 strings live for the duration of the call.
    let hr = unsafe { URLDownloadToFileW(std::ptr::null_mut(), url_w.as_ptr(), dst_w.as_ptr(), 0, std::ptr::null_mut()) };
    if hr != 0 || !dst.is_file() {
        let _ = std::fs::remove_file(dst);
        return Err(format!("Failed to download {url} (0x{hr:08X})"));
    }
    Ok(())
}

/// Does `SHA256SUMS.txt` name this file with exactly this content?
fn is_listed(sums: &str, name: &str, file: &[u8]) -> bool {
    let have: String = crate::shell::cal_oauth::sha256(file).iter().map(|b| format!("{b:02x}")).collect();
    sums.lines().filter_map(|l| l.split_once(char::is_whitespace)).any(|(h, n)| n.trim().trim_start_matches('*') == name && h.trim_start_matches('\u{FEFF}').eq_ignore_ascii_case(&have))
}

/// Download `AetherRS-Setup.exe` for `tag` from GitHub Releases and launch it (silently if `silent == true`).
pub fn download_and_launch_update(tag: &str, silent: bool) -> Result<String, String> {
    let clean_tag = tag.trim().trim_matches('"');
    // The tag becomes part of an address and of a file name.
    if parse_semver(clean_tag).is_none() || !clean_tag.bytes().all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b)) {
        return Err("GitHub named a version that is none".into());
    }
    let from = format!("https://github.com/AndroLay/AetherRS/releases/download/{clean_tag}");
    let dst = std::env::temp_dir().join(format!("AetherRS-Update-{clean_tag}.exe"));
    let sums = dst.with_extension("sha256");
    let sig_file = dst.with_extension("sig");
    fetch(&format!("{from}/AetherRS-Setup.exe"), &dst)?;
    let list_bytes = fetch(&format!("{from}/SHA256SUMS.txt"), &sums)
        .and_then(|()| std::fs::read(&sums).map_err(|e| e.to_string()));
    let _ = std::fs::remove_file(&sums);
    let list = list_bytes
        .as_ref()
        .ok()
        .and_then(|b| std::str::from_utf8(b).ok())
        .map(str::to_string);

    // Optional/enforced Windows CNG ECDSA P-256 signature verification (`SHA256SUMS.sig`) + anti-downgrade.
    let sig_raw = fetch(&format!("{from}/SHA256SUMS.sig"), &sig_file)
        .and_then(|()| std::fs::read_to_string(&sig_file).map_err(|e| e.to_string()));
    let _ = std::fs::remove_file(&sig_file);
    if let Ok(sig_txt) = sig_raw {
        let env = aether_core::crypto::SigEnvelope::parse(&sig_txt).map_err(|e| {
            let _ = std::fs::remove_file(&dst);
            format!("Invalid release signature envelope for {clean_tag}: {e}")
        })?;
        let ini = crate::ini::IniStore::new();
        let min_ts = ini
            .get("updates", "last_published_at")
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(0);
        if aether_core::crypto::has_embedded_keys() {
            let payload = list_bytes.as_deref().unwrap_or(&[]);
            aether_core::crypto::verify_envelope(&env, payload, min_ts, &[]).map_err(|e| {
                let _ = std::fs::remove_file(&dst);
                format!("Rejected untrusted AetherRS {clean_tag} release signature: {e}")
            })?;
            let _ = ini.set("updates", "last_published_at", &env.published_at.to_string());
        }
    } else if aether_core::crypto::has_embedded_keys() {
        let _ = std::fs::remove_file(&dst);
        return Err(format!("Missing required CNG signature SHA256SUMS.sig for AetherRS {clean_tag}"));
    }

    // Half a file, or one that is not what was released, is never started.
    let file = std::fs::read(&dst).unwrap_or_default();
    let whole = file.len() > 256 * 1024 && list.is_some_and(|l| is_listed(&l, "AetherRS-Setup.exe", &file));
    if !whole {
        let _ = std::fs::remove_file(&dst);
        return Err(format!("The download of AetherRS {clean_tag} doesn't match its checksum"));
    }
    let mut cmd = std::process::Command::new(&dst);
    if silent {
        cmd.arg("--silent");
    }
    cmd.spawn().map_err(|e| format!("Failed to launch installer: {e}"))?;
    Ok(format!("Downloaded & launched AetherRS {clean_tag} updater"))
}

fn fetch_latest_github_tag() -> Option<String> {
    use windows::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
        WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    };

    const MAX_BYTES: usize = 32 * 1024;
    let cur = env!("CARGO_PKG_VERSION");
    let ua = crate::wide::to_wide_z(&format!("AetherRS/{cur}"));
    let host = crate::wide::to_wide_z("api.github.com");
    let path = crate::wide::to_wide_z("/repos/AndroLay/AetherRS/releases/latest");
    let verb = crate::wide::to_wide_z("GET");
    let hdr = crate::wide::to_wide_z("Accept: application/vnd.github+json\r\n");

    let mut body = Vec::with_capacity(4096);
    let ok = unsafe {
        let sess = WinHttpOpen(
            crate::wide::pcw(&ua),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if sess.is_null() {
            false
        } else {
            let _ = WinHttpSetTimeouts(sess, 4000, 4000, 4000, 4000);
            let conn = WinHttpConnect(sess, crate::wide::pcw(&host), 443, 0);
            let mut got = false;
            if !conn.is_null() {
                let req = WinHttpOpenRequest(
                    conn,
                    crate::wide::pcw(&verb),
                    crate::wide::pcw(&path),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    std::ptr::null(),
                    WINHTTP_FLAG_SECURE,
                );
                if !req.is_null() {
                    let sent = WinHttpSendRequest(
                        req,
                        Some(&hdr[..hdr.len() - 1]),
                        None,
                        0,
                        0,
                        0,
                    )
                    .is_ok();
                    if sent && WinHttpReceiveResponse(req, std::ptr::null_mut()).is_ok() {
                        got = true;
                        loop {
                            let mut avail: u32 = 0;
                            if WinHttpQueryDataAvailable(req, &mut avail).is_err() || avail == 0 {
                                break;
                            }
                            let to_read = (avail as usize).min(MAX_BYTES.saturating_sub(body.len()));
                            if to_read == 0 {
                                break;
                            }
                            let start = body.len();
                            body.resize(start + to_read, 0);
                            let mut read: u32 = 0;
                            if WinHttpReadData(req, body[start..].as_mut_ptr() as *mut _, to_read as u32, &mut read).is_err() {
                                body.truncate(start);
                                break;
                            }
                            body.truncate(start + read as usize);
                            if read == 0 || body.len() >= MAX_BYTES {
                                break;
                            }
                        }
                    }
                    let _ = WinHttpCloseHandle(req);
                }
                let _ = WinHttpCloseHandle(conn);
            }
            let _ = WinHttpCloseHandle(sess);
            got
        }
    };
    if !ok || body.is_empty() {
        return None;
    }
    extract_json_tag_name(&String::from_utf8_lossy(&body))
}

/// Non-blocking background auto-updater spawned at `aethershell` / `apps_triggers` startup.
/// Respects `[shell] autoupdate` (default `1`) and checks GitHub Releases at most once every 12 hours.
pub fn spawn_background_auto_update() {
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(18));
        run_background_auto_update_sync();
    });
}

/// Synchronous body of the background GitHub Releases auto-update check (also invoked via `aethersettings.exe --bg-auto-update`).
pub fn run_background_auto_update_sync() {
    let st = Store::new();
    let enabled = st
        .get("shell", "autoupdate")
        .and_then(|v| v.trim().parse::<i32>().ok())
        .map(|n| n != 0)
        .unwrap_or(true);
    if !enabled {
        return;
    }
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let last = crate::reg::get_string(crate::reg::OUR_KEY, "LastAutoUpdateCheck")
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);
    if now_secs.saturating_sub(last) < 12 * 3600 {
        return;
    }
    // An update starts the desktop again: not in the middle of a game.
    while crate::shell::game::playing() {
        std::thread::sleep(std::time::Duration::from_secs(120));
    }
    let _ = crate::reg::set_string(crate::reg::OUR_KEY, "LastAutoUpdateCheck", &now_secs.to_string());
    let Some(latest_tag) = fetch_latest_github_tag() else {
        return;
    };
    if crate::version::is_newer_than_current(&latest_tag) {
        if crate::printers::has_active_print_jobs() {
            crate::log::log("auto-update deferred: active print job in progress");
            return;
        }
        let act = aether_island_sdk::Activity::new("aether:update", "AetherRS", format!("Updating to {latest_tag}..."))
            .subtitle("Downloading latest GitHub Release")
            .transient_ms(6000);
        let _ = aether_island_sdk::send_to_island(&aether_island_sdk::WireMessage::Upsert(act));
        let _ = download_and_launch_update(&latest_tag, true);
    }
}

/// Headless background helper commands run by `aethersettings.exe` on behalf of `aethershell.exe`,
/// keeping the Settings schema, theme engine, workspace manager, and update client out of `aethershell.exe`.
pub fn run_bg_command() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let first = args.first()?.as_str();
    match first {
        "--bg-auto-update" => {
            run_background_auto_update_sync();
            Some(0)
        }
        "--bg-app-updates" => {
            if let Some((title, body)) = crate::updates::check_reminder_once() {
                let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
                crate::reg::set_string(
                    crate::reg::OUR_KEY,
                    "PendingAppUpdateNotice",
                    &format!("{}\t{}", clean(&title), clean(&body)),
                );
            }
            Some(0)
        }
        "--bg-theme" => {
            let name = args.get(1).map(String::as_str).unwrap_or("");
            let ok = !name.is_empty() && super::themes::use_named(&Store::new(), name);
            Some(if ok { 0 } else { 1 })
        }
        "--bg-theme-back" => {
            let ok = super::themes::go_back(&Store::new());
            Some(if ok { 0 } else { 1 })
        }
        "--bg-space" | "--bg-space-next" => {
            let store = Store::new();
            let r = if first == "--bg-space" {
                let name = args.get(1).map(String::as_str).unwrap_or("");
                super::spaces::go(&store, name)
            } else {
                super::spaces::next(&store).unwrap_or_else(|| Err("Add workspaces in Settings first".into()))
            };
            let msg = r.unwrap_or_else(|e| e);
            if !msg.is_empty() {
                crate::reg::set_string(crate::reg::OUR_KEY, "SpaceSaid", &msg);
            }
            notify_shell();
            Some(0)
        }
        _ => None,
    }
}

fn check_aether_updates() -> String {
    let full = crate::version::display_full();
    let Some(latest_tag) = fetch_latest_github_tag() else {
        return format!("Could not reach GitHub Releases (current: v{full}). Check your internet connection.");
    };
    if crate::version::is_newer_than_current(&latest_tag) {
        match download_and_launch_update(&latest_tag, false) {
            Ok(msg) => format!("Update {latest_tag} found (current: v{full}) — {msg}"),
            Err(_) => {
                open("https://github.com/AndroLay/AetherRS/releases/latest");
                format!("Update available: {latest_tag} (installed: v{full}) — opened Releases page")
            }
        }
    } else {
        format!("AetherRS v{full} is up to date (latest release: {latest_tag})")
    }
}

fn backup_file_path() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(|u| PathBuf::from(u).join("Desktop").join("AetherRS-Backup.aether"))
        .unwrap_or_else(|| install_dir().join("AetherRS-Backup.aether"))
}

const BACKUP_FILES: &[&str] = &[
    "settings.ini",
    "widgets.ini",
    "file-tags.ini",
    "start-links.ini",
    "files-session.txt",
];

/// The apps of this PC as `updates::bundle` writes them. Never a file of AetherRS.
const APP_LIST: &str = "apps.txt";
/// Before the name of a theme, and of a theme with icons; the second is written in base64.
const THEME: &str = "themes/";
const PACK: &str = "packs/";
/// How a workspace looks. The programs it opens stay out: a file must not bring something that is started later.
const SPACE: &str = "workspaces/";
/// Themes with pictures can be large; what does not fit is left out, and said.
const MOST_THEMES: usize = 60 << 20;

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

fn export_diag_report(dir: &Path) -> String {
    if let Ok(zip) = crate::diag_bundle::export_diagnostic_bundle(None) {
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
    report.push_str(&format!("Game Bar enabled: {}\n", crate::gamebar::is_enabled()));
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

/// Path inside the user's Desktop folder for exports/presets.
pub fn backup_file_path_desktop(file_name: &str) -> PathBuf {
    backup_file_path().parent().unwrap_or_else(|| Path::new(".")).join(file_name)
}

/// First without the list of apps, so that there is a file even when the window is closed; then again with it.
fn export_aether_backup(dir: PathBuf) -> String {
    let (bundle, count, left_out) = bundle_of(&dir);
    if count == 0 {
        return "No configuration files found to export.".into();
    }
    let out = backup_file_path();
    if let Err(e) = std::fs::write(&out, &bundle) {
        return format!("Failed to write backup: {e}");
    }
    crate::updates::bundle::beside(move || {
        let Some(apps) = crate::updates::bundle::written() else {
            return ("Your settings and themes are saved. The list of your apps could not be read".into(), false);
        };
        let mut all = bundle;
        add_part(&mut all, APP_LIST, &apps);
        let new = out.with_extension("aether.new");
        if std::fs::write(&new, all).and_then(|()| std::fs::rename(&new, &out)).is_err() {
            return ("Your settings and themes are saved. The list of your apps could not be written".into(), false);
        }
        match left_out {
            0 => ("Saved on the desktop: your settings, themes, and the list of your apps".into(), true),
            n => (format!("Saved on the desktop. Themes too large for the file: {n}"), true),
        }
    });
    "Saving. Your apps are listed too, that takes a moment".into()
}

fn add_part(bundle: &mut String, name: &str, text: &str) {
    bundle.push_str(&format!("===FILE:{name}:{}===\n", text.len()));
    bundle.push_str(text);
    if !text.ends_with('\n') {
        bundle.push('\n');
    }
}

/// The backup without the apps, how many parts it has, and how many themes were left out.
fn bundle_of(dir: &Path) -> (String, usize, usize) {
    let mut bundle = String::from("AETHER_BACKUP_V1\n");
    let (mut count, mut left_out, mut room) = (0, 0, MOST_THEMES);
    for name in BACKUP_FILES {
        if let Ok(text) = std::fs::read_to_string(dir.join(name)) {
            add_part(&mut bundle, name, &text);
            count += 1;
        }
    }
    let start_pic_path = dir.join(super::start_pic::FILE);
    if let Ok(meta) = std::fs::metadata(&start_pic_path) {
        if meta.len() > 0 && meta.len() <= 2 * 1024 * 1024 {
            if let Ok(bytes) = std::fs::read(&start_pic_path) {
                let b64 = super::win_bg::base64_encode(&bytes);
                add_part(&mut bundle, "start-button.png.b64", &b64);
                count += 1;
            }
        }
    }
    let themes = super::themes::folder();
    for (sub, before, ends) in [(themes.clone(), THEME, super::themes::EXTENSION), (super::spaces::folder(), SPACE, super::themes::EXTENSION), (themes.join(".packs"), PACK, crate::themepack::EXTENSION)] {
        for e in std::fs::read_dir(sub).into_iter().flatten().flatten() {
            let (p, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
            let own = p.extension().is_some_and(|x| x.eq_ignore_ascii_case(ends)) && part_ok(&format!("{before}{name}"));
            if !own {
                continue;
            }
            let size = e.metadata().map_or(0, |m| m.len() as usize);
            if size > room {
                left_out += 1;
                continue;
            }
            let text = if before == PACK { std::fs::read(&p).ok().map(|b| super::win_bg::base64_encode(&b)) } else { std::fs::read_to_string(&p).ok() };
            if let Some(t) = text {
                room -= size;
                add_part(&mut bundle, &format!("{before}{name}"), &t);
                count += 1;
            }
        }
    }
    (bundle, count, left_out)
}

/// A part a backup may have. A theme is only a name, never a way to another folder.
fn part_ok(name: &str) -> bool {
    let theme = |n: &str, ends: &str| {
        let stem = n.len().checked_sub(ends.len() + 1).filter(|&at| n.is_char_boundary(at) && n[at..].eq_ignore_ascii_case(&format!(".{ends}"))).map(|at| &n[..at]);
        stem.is_some_and(|s| !s.is_empty() && super::themes::file_name(s) == s)
    };
    BACKUP_FILES.contains(&name)
        || name == APP_LIST
        || name == "start-button.png.b64"
        || name.strip_prefix(THEME).is_some_and(|n| theme(n, super::themes::EXTENSION))
        || name.strip_prefix(SPACE).is_some_and(|n| theme(n, super::themes::EXTENSION))
        || name.strip_prefix(PACK).is_some_and(|n| theme(n, crate::themepack::EXTENSION))
}

/// The list of apps in the backup at `p`.
pub fn apps_in_backup(p: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(p).ok()?;
    read_backup(&raw)?.into_iter().find(|f| f.0 == APP_LIST).map(|f| f.1.to_string())
}

/// The backup on the desktop, or the one the user points at.
pub fn choose_backup(owner: windows::Win32::Foundation::HWND) -> Option<PathBuf> {
    let usual = backup_file_path();
    if usual.is_file() { Some(usual) } else { crate::tools::img::open_file_dialog(owner, "AetherRS backup", "*.aether") }
}

/// The files in a backup. Nothing is given back when any part of it is not as it should be.
fn read_backup(raw: &str) -> Option<Vec<(&str, &str)>> {
    let mut rest = raw.strip_prefix("AETHER_BACKUP_V1\n")?;
    let mut out = Vec::new();
    while !rest.trim().is_empty() {
        let (head, body) = rest.split_once("===\n")?;
        let (name, len) = head.strip_prefix("===FILE:")?.rsplit_once(':')?;
        let text = body.get(..len.parse().ok()?)?;
        if !part_ok(name) || text.contains('\0') || out.iter().any(|(n, _)| *n == name) {
            return None;
        }
        out.push((name, text));
        rest = &body[text.len()..];
        rest = rest.strip_prefix('\n').unwrap_or(rest);
    }
    (!out.is_empty()).then_some(out)
}

/// Themes of a backup come beside those that are here; one with the same name stays as it is.
fn bring_themes(all: &[(&str, &str)]) {
    let to = super::themes::folder();
    for (name, text) in all {
        let place = name.strip_prefix(THEME).map(|n| (&to, n));
        let spaces = super::spaces::folder();
        if let Some((dir, n)) = place.or_else(|| name.strip_prefix(SPACE).map(|n| (&spaces, n))) {
            let p = dir.join(n);
            if !p.exists() && super::themes::read(text).is_some() {
                let _ = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&p, text));
            }
        } else if let Some(n) = name.strip_prefix(PACK) {
            let own = to.join(Path::new(n).file_stem().unwrap_or_default());
            let kept = to.join(".packs").join(n);
            let bytes = crate::shell::slideshow::base64_decode(text.as_bytes()).filter(|_| !own.exists());
            // Read and checked like a pack somebody gives away.
            if let Some((b, pack)) = bytes.and_then(|b| crate::themepack::read(&b).ok().map(|p| (b, p))) {
                let _ = std::fs::create_dir_all(to.join(".packs")).and_then(|()| std::fs::write(&kept, &b));
                let _ = crate::themepack::install(&pack, &own);
            }
        }
    }
}

fn import_aether_backup(dir: &Path) -> String {
    let Some(src) = choose_backup(windows::Win32::Foundation::HWND::default()) else { return String::new() };
    let Ok(raw) = std::fs::read_to_string(&src) else {
        return format!("Backup file not found at {}", src.display());
    };
    let Some(all) = read_backup(&raw) else { return "This backup is damaged. Nothing was changed.".into() };
    let files: Vec<_> = all.iter().copied().filter(|f| BACKUP_FILES.contains(&f.0)).collect();
    // What is there now is kept, and comes back when something can't be written.
    let kept = dir.join("backup").join("settings-before-restore");
    let _ = std::fs::remove_dir_all(&kept);
    if std::fs::create_dir_all(&kept).is_err() {
        return "The settings of today could not be saved first. Nothing was changed.".into();
    }
    for (name, _) in &files {
        let now = dir.join(name);
        if now.exists() && std::fs::copy(&now, kept.join(name)).is_err() {
            return "The settings of today could not be saved first. Nothing was changed.".into();
        }
    }
    let put = |name: &str, text: &str| {
        let new = dir.join(format!("{name}.new"));
        std::fs::write(&new, text).and_then(|()| std::fs::rename(&new, dir.join(name)))
    };
    for (i, (name, text)) in files.iter().enumerate() {
        if put(name, text).is_err() {
            for (n, _) in &files[..i] {
                if std::fs::copy(kept.join(n), dir.join(n)).is_err() {
                    let _ = std::fs::remove_file(dir.join(n));
                }
            }
            return "The settings could not be written. Everything is as it was.".into();
        }
    }
    bring_themes(&all);
    if let Some((_, b64)) = all.iter().find(|f| f.0 == "start-button.png.b64") {
        if let Some(bytes) = crate::shell::slideshow::base64_decode(b64.as_bytes()) {
            const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
            if bytes.len() <= 2 * 1024 * 1024 && bytes.starts_with(PNG_MAGIC) {
                let dst = dir.join(super::start_pic::FILE);
                let tmp = dst.with_extension("new");
                if std::fs::write(&tmp, &bytes).and_then(|()| std::fs::rename(&tmp, &dst)).is_err() {
                    let _ = std::fs::remove_file(&tmp);
                }
            }
        }
    }
    let more = all.iter().find(|f| f.0 == APP_LIST).is_some_and(|f| !crate::updates::bundle::take_over(f.1).is_empty());
    notify_shell();
    if more {
        return "Restored. The apps of your old PC are under Set up AetherRS".into();
    }
    format!("Restored {} config files from {} (reloaded)", files.len(), src.display())
}

#[cfg(test)]
mod backup_tests {
    #[test]
    fn a_damaged_backup_changes_nothing() {
        let good = "AETHER_BACKUP_V1\n===FILE:settings.ini:9===\ntheme=\u{e9}\n\n===FILE:widgets.ini:2===\nab\n";
        assert_eq!(super::read_backup(good).unwrap(), [("settings.ini", "theme=\u{e9}\n"), ("widgets.ini", "ab")]);
        for bad in ["", "AETHER_BACKUP_V1\n", "AETHER_BACKUP_V1\n===FILE:settings.ini:900===\nab\n", "AETHER_BACKUP_V1\n===FILE:..\\x.exe:2===\nab\n", "AETHER_BACKUP_V1\n===FILE:settings.ini:7===\ntheme=\u{e9}\n"] {
            assert!(super::read_backup(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_theme_in_a_backup_stays_in_its_folder() {
        for ok in ["apps.txt", "themes/Paper.aethertheme", "packs/My look.aetherpack"] {
            assert!(super::part_ok(ok), "{ok}");
        }
        for bad in ["themes/../x.aethertheme", "themes/a\\b.aethertheme", "themes/.aethertheme", "packs/x.exe", "x.aethertheme", "themes/a.aethertheme/b"] {
            assert!(!super::part_ok(bad), "{bad}");
        }
        for b in [&b""[..], b"a", b"ab", b"abc", b"abcd"] {
            assert_eq!(crate::shell::slideshow::base64_decode(super::super::win_bg::base64_encode(b).as_bytes()).unwrap(), b);
        }
    }
}

#[cfg(test)]
mod update_tests {
    use super::*;

    #[test]
    fn semver_and_tag_parsing() {
        assert_eq!(parse_semver("v0.4.1"), Some((0, 4, 1)));
        assert_eq!(parse_semver("1.0.0-rc1"), Some((1, 0, 0)));
        assert!(parse_semver("v1.0.0").unwrap() > parse_semver("0.4.1").unwrap());
        // An update is only started when GitHub's list of checksums names it.
        let abc = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD";
        assert!(super::is_listed(&format!("{abc}  AetherRS-Setup.exe\n"), "AetherRS-Setup.exe", b"abc"));
        assert!(!super::is_listed(&format!("{abc}  AetherRS-Setup.exe\n"), "AetherRS-Setup.exe", b"abd"));
        assert!(!super::is_listed(&format!("{abc}  other.exe\n"), "AetherRS-Setup.exe", b"abc"));
        assert!(!super::is_listed("", "AetherRS-Setup.exe", b""));
        let sample = r#"{"url":"https://api.github.com/...","tag_name":"v0.4.1","draft":false}"#;
        assert_eq!(extract_json_tag_name(sample).as_deref(), Some("v0.4.1"));
    }

    #[test]
    fn shell_daemons_and_user_apps_never_overlap() {
        for &shell in DESKTOP_SHELL_PROCESSES {
            assert!(
                !USER_APP_PROCESSES.iter().any(|(u, _)| u.eq_ignore_ascii_case(shell)),
                "desktop daemon {shell} must not be in USER_APP_PROCESSES"
            );
        }
        for app in crate::apps::ALL_APPS {
            assert!(
                USER_APP_PROCESSES.iter().any(|(u, _)| u.eq_ignore_ascii_case(app.exe)),
                "user app {} missing from USER_APP_PROCESSES",
                app.exe
            );
            assert!(
                !DESKTOP_SHELL_PROCESSES.iter().any(|s| s.eq_ignore_ascii_case(app.exe)),
                "user app {} must NEVER be in DESKTOP_SHELL_PROCESSES",
                app.exe
            );
        }
        for must_keep in ["aetherfiles.exe", "aethertools.exe", "aethersettings.exe", "aethernotepad.exe", "aethercopy.exe", "aetherrecorder.exe"] {
            assert!(USER_APP_PROCESSES.iter().any(|(u, _)| u.eq_ignore_ascii_case(must_keep)));
            assert!(!DESKTOP_SHELL_PROCESSES.iter().any(|s| s.eq_ignore_ascii_case(must_keep)));
        }
    }
}


