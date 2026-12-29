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

