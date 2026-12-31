//! Programs: shortcuts, rules, what opens what, terminals, installing and removing.

use crate::aether_settings::ui::*;

impl App {
    pub(crate) fn keys_reset(&mut self) {
        for (id, _) in aether_shell_core::personal_cfg::ACTIONS {
            let _ = self.store.set("keys", id, None);
            aether_shell_core::personal_cfg::shortcuts_set(id, None);
        }
        for n in 1..=aether_shell_core::personal_cfg::APP_SLOTS {
            let k = format!("app{n}");
            let _ = self.store.set("keys", &k, None);
            aether_shell_core::personal_cfg::shortcuts_set(&k, None);
        }
        self.changed("All custom shortcuts reset to default");
    }

    pub(crate) fn rule_remove(&mut self, i: usize) {
        let mut r = aether_shell_core::personal_cfg::rules_load();
        if i < r.len() {
            let name = r.remove(i).exe;
            if aether_shell_core::personal_cfg::rules_save(&r) {
                self.changed(&format!("Removed: {name}"));
            }
        }
        if let Some(p) = self.pages.iter().position(|p| p.id == "windows") {
            self.pages[p].items = model::window_items();
        }
        self.rebuild();
    }

    pub(crate) fn never_slow_add(&mut self, a: model::Act) {
        let mut v = model::never_slow();
        if let model::Act::NeverSlowRemove(i) = a {
            if i < v.len() {
                v.remove(i);
            }
        } else if let Some(p) = model::pick_program(self.h) {
            let link = p.to_ascii_lowercase().ends_with(".lnk");
            let p = if link { aether_shell_core::files::file_ops::shell_link_target(&p).unwrap_or_default() } else { p };
            let n = crate::gov_logic::never_name(&p);
            if !n.is_empty() && !v.contains(&n) {
                v.push(n);
            }
        } else {
            return;
        }
        if self.store.set("governor", "never", Some(&v.join("|"))) {
            self.changed("Saved");
        }
        if let Some(p) = self.pages.iter().position(|p| p.id == "performance") {
            self.pages[p].items = model::performance_items();
        }
        self.rebuild();
    }

    pub(crate) fn windows_app_remove(&mut self, i: usize) {
        if let Some(t) = aether_shell_core::takeover::to_windows::always_list().get(i) {
            if aether_shell_core::takeover::to_windows::set_always(t, false) {
                self.changed(&format!("Removed: {}", aether_shell_core::takeover::to_windows::always_name(t)));
            }
        }
        if let Some(p) = self.pages.iter().position(|p| p.id == "windows") {
            self.pages[p].items = model::window_items();
        }
        self.rebuild();
    }

    pub(crate) fn key_app(&mut self, n: usize) {
        if let Some(p) = model::pick_program(self.h) {
            if self.store.set("keys", &format!("app{n}path"), Some(&p)) {
                self.changed(&format!("App {n}: {}", p.rsplit('\\').next().unwrap_or(&p)));
            }
        }
    }

    pub(crate) fn install_app_winget(&mut self) {
        if let Some(pkg) = crate::app_frame::prompt_text(
            self.h,
            "Install application (WinGet)",
            "Enter an exact WinGet package ID (e.g. Mozilla.Firefox, 7zip.7zip, Git.Git):",
            "",
        ) {
            let pkg = pkg.trim().to_string();
            if !pkg.is_empty() {
                let ask = crate::wide::to_wide_z(&format!(
                    "Install '{pkg}' from Windows Package Manager (WinGet)?\n\nBy continuing you accept the publisher's package terms."
                ));
                let yes = unsafe {
                    MessageBoxW(Some(self.h), PCWSTR(ask.as_ptr()), w!("Aether App Manager"), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2)
                } == IDYES;
                if yes {
                    self.set_status(format!("Installing {pkg} via WinGet\u{2026}"), true);
                    crate::updates::installed::install_winget(pkg, |said| crate::log::log(&format!("app manager: {said}")));
                }
            }
        }
    }

    pub(crate) fn uninstall(&mut self, name: &'static str) {
        use crate::updates::installed;
        let Some(app) = installed::list().and_then(|l| l.into_iter().find(|a| a.name == name)) else { return };
        let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
        const CMD_UNINST: usize = 1;
        const CMD_MODIFY: usize = 2;
        const CMD_REPAIR: usize = 3;
        const CMD_TERM: usize = 4;
        const CMD_LOC: usize = 5;
        const CMD_WIN_ADV: usize = 6;
        let add = |id: usize, txt: &str| {
            let w = crate::wide::to_wide_z(&crate::lang::tr(txt));
            let _ = unsafe { AppendMenuW(menu, MF_STRING, id, crate::wide::pcw(&w)) };
        };
        if app.modify_cmd.is_some() {
            add(CMD_MODIFY, "Modify");
        }
        if app.can_repair {
            add(CMD_REPAIR, if app.is_packaged() { "Repair / Reset (Windows Settings)" } else { "Repair" });
        }
        if app.is_running() {
            add(CMD_TERM, "Terminate running process");
        }
        if !app.location.is_empty() && std::path::Path::new(&app.location).is_dir() {
            add(CMD_LOC, "Open installation location");
        }
        if app.is_packaged() {
            add(CMD_WIN_ADV, "Advanced options / Move / Background permissions");
        }
        add(CMD_UNINST, "Uninstall");
        let mut pt = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        let cmd = unsafe { TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None) }.0 as usize;
        let _ = unsafe { DestroyMenu(menu) };
        match cmd {
            CMD_UNINST => {
                let ask = crate::wide::to_wide_z(&crate::lang::tr("Remove {}?\n\nIts own uninstaller does the work. Save your work in the app first.").replace("{}", name));
                let yes = unsafe { MessageBoxW(Some(self.h), PCWSTR(ask.as_ptr()), w!("AetherRS"), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) } == IDYES;
                if yes {
                    self.set_status(crate::lang::tr("Removing: {}").replace("{}", name), true);
                    installed::remove(app, |said| crate::log::log(&format!("installed apps: {said}")));
                }
            }
            CMD_MODIFY => {
                self.set_status(crate::lang::tr("Starting Modify for {}\u{2026}").replace("{}", name), true);
                installed::modify(app, |said| crate::log::log(&format!("installed apps: {said}")));
            }
            CMD_REPAIR => {
                self.set_status(crate::lang::tr("Starting Repair for {}\u{2026}").replace("{}", name), true);
                installed::repair(app, |said| crate::log::log(&format!("installed apps: {said}")));
            }
            CMD_TERM => {
                let ask = crate::wide::to_wide_z(&format!("Terminate running processes for {name}? Unsaved work in the app may be lost."));
                let yes = unsafe { MessageBoxW(Some(self.h), PCWSTR(ask.as_ptr()), w!("Aether App Manager"), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) } == IDYES;
                if yes {
                    match installed::terminate(&app) {
                        Ok(n) => self.set_status(format!("Terminated {n} process(es) for {name}"), true),
                        Err(e) => self.set_status(e, false),
                    }
                }
            }
            CMD_LOC => {
                model::open(&app.location);
                self.set_status(format!("Opened folder for {name}"), true);
            }
            CMD_WIN_ADV => {
                model::open("ms-settings:appsfeatures");
                self.set_status(format!("Opened Windows Settings for {name}"), true);
            }
            _ => {}
        }
    }

    pub(crate) fn task_mgr_ifeo(&mut self) {
        let dir = model::install_dir();
        let said = aether_shell_core::takeover::apps_triggers::toggle_taskmgr_ifeo_with_uac(self.h, &dir);
        let ok = !said.starts_with("Cancelled") && !said.starts_with("Administrator permission was");
        self.set_status(said, ok);
    }

    pub(crate) fn pick_default_terminal(&mut self) {
        let list = aether_shell_core::programs::terminal_shell::detect_all();
        let cur = aether_shell_core::programs::terminal_shell::selected_external_id();
        let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
        let auto_w = crate::wide::to_wide_z(&crate::lang::tr("Automatic"));
        let auto_f = if cur.is_empty() { MF_STRING | MF_CHECKED } else { MF_STRING };
        let _ = unsafe { crate::lang::AppendMenuW(menu, auto_f, 1, crate::wide::pcw(&auto_w)) };
        for (i, t) in list.iter().enumerate() {
            let w = crate::wide::to_wide_z(&t.label);
            let f = if cur.eq_ignore_ascii_case(&t.id) { MF_STRING | MF_CHECKED } else { MF_STRING };
            let _ = unsafe { AppendMenuW(menu, f, 2 + i, crate::wide::pcw(&w)) };
        }
        let mut pt = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        let cmd = unsafe {
            TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None)
        };
        let _ = unsafe { DestroyMenu(menu) };
        if cmd.0 == 1 {
            let _ = self.store.set("files", "ext_terminal", None);
            self.changed(&format!("Default terminal: {}", aether_shell_core::programs::terminal_shell::selected_external_label()));
        } else if cmd.0 >= 2 {
            if let Some(t) = list.get((cmd.0 - 2) as usize) {
                let _ = self.store.set("files", "ext_terminal", Some(&t.id));
                self.changed(&format!("Default terminal: {}", t.label));
            }
        }
    }

    pub(crate) fn add_custom_terminal(&mut self) {
        if let Some(exe) = model::pick_program(self.h) {
            let def_name = std::path::Path::new(&exe)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Custom Terminal")
                .to_string();
            if let Some(name) = crate::app_frame::prompt_text(
                self.h,
                "Add custom terminal",
                "Display name for this terminal:",
                &def_name,
            ) {
                let args = crate::app_frame::prompt_text(
                    self.h,
                    "Terminal arguments (optional)",
                    "Optional startup arguments (use {dir} for the folder path):",
                    "",
                )
                .unwrap_or_default();
                match aether_shell_core::programs::terminal_shell::add_custom_terminal(&name, &exe, &args) {
                    Ok(id) => {
                        let _ = self.store.set("files", "ext_terminal", Some(&id));
                        self.changed(&format!("Default terminal: {}", name.trim()));
                    }
                    Err(e) => self.set_status(e, false),
                }
            }
        }
    }

    pub(crate) fn default_apps_pick(&mut self, target: &'static str) {
        if target.starts_with('.') {
            match model::default_apps::show_default_app_picker(self.h, target) {
                Ok(Some(msg)) => {
                    if let Some(pg) = self.pages.iter().position(|pg| pg.id == "default_apps") {
                        self.pages[pg].items = model::default_apps_items();
                    }
                    self.rebuild();
                    self.set_status(msg, true);
                }
                Ok(None) => {}
                Err(e) => self.set_status(e, false),
            }
        } else if target.eq_ignore_ascii_case("https") || target.eq_ignore_ascii_case("http") {
            match model::default_apps::show_default_browser_picker(self.h) {
                Ok(Some(msg)) => {
                    if let Some(pg) = self.pages.iter().position(|pg| pg.id == "default_apps") {
                        self.pages[pg].items = model::default_apps_items();
                    }
                    self.rebuild();
                    self.set_status(msg, true);
                }
                Ok(None) => {}
                Err(e) => self.set_status(e, false),
            }
        } else {
            if !aether_shell_core::links::shell_ipc::ask_shell_open("ms-settings:defaultapps") {
                let wuri = crate::wide::to_wide_z("ms-settings:defaultapps");
                unsafe {
                    let _ = windows::Win32::UI::Shell::ShellExecuteW(
                        Some(self.h),
                        w!("open"),
                        PCWSTR(wuri.as_ptr()),
                        PCWSTR::null(),
                        PCWSTR::null(),
                        SW_SHOWNORMAL,
                    );
                }
            }
            self.set_status(format!("Opened Windows Default Apps to change {target}"), true);
        }
    }

    pub(crate) fn default_apps_custom_ext(&mut self) {
        if let Some(raw) = crate::app_frame::prompt_text(
            self.h,
            "Choose file extension",
            "Enter a file extension (for example .md, .svg, .log, .docx):",
            ".md",
        ) {
            let ext = model::default_apps::normalize_ext(&raw);
            if ext.len() >= 2 && ext[1..].chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                match model::default_apps::show_default_app_picker(self.h, &ext) {
                    Ok(Some(msg)) => {
                        if let Some(pg) = self.pages.iter().position(|pg| pg.id == "default_apps") {
                            self.pages[pg].items = model::default_apps_items();
                        }
                        self.rebuild();
                        self.set_status(msg, true);
                    }
                    Ok(None) => {}
                    Err(e) => self.set_status(e, false),
                }
            } else {
                self.set_status("Please enter a valid extension such as .md or .svg".into(), false);
            }
        }
    }

    pub(crate) fn remove_custom_terminal(&mut self) {
        let custom = aether_shell_core::programs::terminal_shell::load_custom_terminals();
        if custom.is_empty() {
            self.set_status("No custom terminals have been added yet.".into(), false);
            return;
        }
        let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
        for (i, t) in custom.iter().enumerate() {
            let w = crate::wide::to_wide_z(&t.label);
            let _ = unsafe { AppendMenuW(menu, MF_STRING, 1 + i, crate::wide::pcw(&w)) };
        }
        let mut pt = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        let cmd = unsafe {
            TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None)
        };
        let _ = unsafe { DestroyMenu(menu) };
        if cmd.0 >= 1 {
            if let Some(t) = custom.get((cmd.0 - 1) as usize) {
                if aether_shell_core::programs::terminal_shell::remove_custom_terminal(&t.label) {
                    if aether_shell_core::programs::terminal_shell::selected_external_id().eq_ignore_ascii_case(&t.id) {
                        let _ = self.store.set("files", "ext_terminal", None);
                    }
                    self.changed(&format!("Removed custom terminal: {}", t.label));
                }
            }
        }
    }
}
