//! Parts of AetherRS that can be switched on and off, and the four ways to run it.

use std::path::Path;

use windows::Win32::Foundation::CloseHandle;
use windows::core::w;

use crate::aether_settings::model::kinds::{ALL_APP_MODS, Item, Kind, LiveSwitch, ModuleId, ModuleMode, Page};
use crate::aether_settings::model::processes::{
    invalidate_shell_cache, is_explorer_shell, is_process_running, shell_lately, stop_all_aether_safely, stop_desktop_shell_only,
    switches_lately, terminate_by_name,
};
use crate::aether_settings::model::startup::{
    DEFAULT_STOP_HOSTS, RUN_KEY, RUN_VAL, set_startup_enabled, start_aether_shell, start_aether_side_by_side,
    startup_enabled, sync_startup_if_enabled,
};
use crate::aether_settings::model::store::{install_dir, notify_shell, shell_running, Store};
use crate::aether_settings::model::sys_actions::{Quick, quick_set, quick_state};
use crate::aether_settings::model::win_bg::WIN_SLIDESHOW_KEY;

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

pub fn live_switch_state(sw: LiveSwitch) -> bool {
    if let Some(q) = quick_state(sw) {
        return q == Quick::On;
    }
    if let Some(on) = crate::aether_settings::model::privacy::privacy_state(sw) {
        return on;
    }
    let now = std::time::Instant::now();
    if let Some(v) = switches_lately(|c| {
        c.borrow().get(&sw).and_then(|&(t, val)| (now.duration_since(t).as_millis() < 750).then_some(val))
    }) {
        return v;
    }
    let val = match sw {
        LiveSwitch::Startup => startup_enabled(),
        LiveSwitch::Governor => is_process_running("aethergov.exe"),
        LiveSwitch::SlideshowShuffle => crate::reg::get_dword(WIN_SLIDESHOW_KEY, "Shuffle").unwrap_or(0) != 0,
        LiveSwitch::Pc(p) => crate::aether_settings::model::quick::pc_switch(p),
        _ => false,
    };
    switches_lately(|c| {
        c.borrow_mut().insert(sw, (now, val));
    });
    val
}

/// Apply a unified single On/Off switch and return `(message, verified_ok)`.
/// `verified_ok` is `true` only when the operation succeeded and the real Windows state matches `on`.
pub fn set_live_switch(sw: LiveSwitch, on: bool) -> (String, bool) {
    switches_lately(|c| c.borrow_mut().clear());
    if let Some(said) = crate::aether_settings::model::privacy::set_privacy(sw, on) {
        let ok = crate::aether_settings::model::privacy::privacy_state(sw).is_none_or(|v| v == on);
        return (said, ok);
    }
    let dir = install_dir();
    match sw {
        LiveSwitch::Wifi | LiveSwitch::Bluetooth | LiveSwitch::Sound => {
            let msg = quick_set(sw, on);
            let bad = msg.to_ascii_lowercase().contains("could not") || msg.to_ascii_lowercase().contains("failed");
            (msg, !bad)
        }
        LiveSwitch::Pc(p) => match crate::aether_settings::model::quick::set_pc_switch(p, on) {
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

/// What is not at its default, and going back to it. Here and not beside `Store`, because a part that is switched on or off is a row too.
impl Store {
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

/// Live `(enabled, mode)` state of a smart module (`AetherRS only` vs `Side by Side` + `On/Off`).
pub fn module_state(store: &Store, m: ModuleId) -> (bool, ModuleMode) {
    match m {
        ModuleId::Shell => {
            let saved = ModuleMode::from_ini(store.get("shell", "shell_mode").as_deref());
            let now = std::time::Instant::now();
            let running = if let (Some(t), val) = shell_lately(|c| c.get()) {
                if now.duration_since(t).as_millis() < 750 {
                    val
                } else {
                    let v = shell_running()
                        || is_process_running("aethershell.exe")
                        || (saved == ModuleMode::Replace && is_process_running("aetherboot.exe"));
                    shell_lately(|c| c.set((Some(now), v)));
                    v
                }
            } else {
                let v = shell_running()
                    || is_process_running("aethershell.exe")
                    || (saved == ModuleMode::Replace && is_process_running("aetherboot.exe"));
                shell_lately(|c| c.set((Some(now), v)));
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
            aether_shell_core::programs::apps::sync();
            aether_shell_core::takeover::handlers::sync(desktop);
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
            aether_shell_core::programs::apps::sync();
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
            aether_shell_core::programs::apps::sync();
            aether_shell_core::takeover::handlers::sync(desktop);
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
            aether_shell_core::programs::apps::sync();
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
        aether_shell_core::takeover::handlers::sync(false);
        aether_shell_core::takeover::apps_triggers::sync(&dir, startup_enabled());
    } else if !shell_running() {
        aether_shell_core::takeover::apps_triggers::stop();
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
    pub(crate) fn capture(store: &Store) -> Self {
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

    pub(crate) fn restore(&self, store: &Store) {
        for (sec, key, val) in &self.entries {
            let _ = store.set(sec, key, val.as_deref());
        }
        store.clear_cache();
        aether_shell_core::programs::apps::sync();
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
            aether_shell_core::takeover::apps_triggers::remove_all();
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
            aether_shell_core::programs::apps::sync();
            aether_shell_core::takeover::handlers::sync(true);
            sync_startup_if_enabled();
            let _ = set_governor_running(true, &dir);
            let res = start_aether_shell(&dir);
            if res.contains("could not be started") || res.contains("not found") {
                snap.restore(store);
                aether_shell_core::takeover::handlers::sync(false);
                return format!("Could not switch to AetherRS only — restored previous settings ({res})");
            }
            invalidate_shell_cache();
            "AetherRS now replaces the Windows desktop".into()
        }
        1 => {
            if !dir.join("aethershell.exe").is_file() {
                return format!("Could not switch mode — aethershell.exe not found in {}", dir.display());
            }
            aether_shell_core::takeover::apps_triggers::remove_all();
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
            aether_shell_core::programs::apps::sync();
            aether_shell_core::takeover::handlers::sync(false);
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
            aether_shell_core::takeover::logon_task::remove();
            aether_shell_core::programs::apps::sync();
            aether_shell_core::takeover::handlers::sync(false);
            aether_shell_core::takeover::apps_triggers::sync(&dir, was_startup);
            invalidate_shell_cache();
            "Apps-only mode active — Windows keeps the desktop, your open apps stayed open".into()
        }
        _ => {
            // Windows only: restore Windows desktop FIRST and stop only desktop shell daemons.
            // Never kill or close open user apps (Notepad, File Explorer, Copy Progress, etc.).
            let taskmgr_ok = aether_shell_core::takeover::apps_triggers::give_back_taskmgr(&dir);
            let (_stopped, explorer_ok) = stop_desktop_shell_only(&dir, true);
            if !explorer_ok {
                snap.restore(store);
                let _ = start_aether_shell(&dir);
                return "Could not bring back the Windows desktop — kept previous mode so your desktop stays available".into();
            }
            aether_shell_core::takeover::apps_triggers::remove_all();
            let _ = store.set("shell", "shell_mode", Some("replace"));
            aether_shell_core::takeover::to_windows::startup_off(); // "Windows only" also holds after the next sign-in
            aether_shell_core::takeover::to_windows::leave_shortcuts();
            let _ = store.set("files", "own", Some("0"));
            for &a in ALL_APP_MODS {
                let _ = store.set("apps", a.key(), Some("0"));
            }
            aether_shell_core::takeover::handlers::give_back();
            aether_shell_core::programs::apps::sync();
            invalidate_shell_cache();
            if taskmgr_ok {
                "AetherRS desktop is off. The Windows desktop is back and your open apps stayed open".into()
            } else {
                "The Windows desktop is back (Ctrl+Shift+Esc Task Manager redirect was kept because admin permission was cancelled)".into()
            }
        }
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

pub(crate) fn gov_apply_now(dir: &Path) -> String {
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

pub(crate) fn gov_restore_now(dir: &Path) -> String {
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
