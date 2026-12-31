//! This PC: its name, printers, storage, the history of updates, the sound of notifications.

use crate::aether_settings::ui::*;

impl App {
    /// Settings > Problem reports.
    pub(crate) fn crash_act(&mut self, a: model::Act) {
        use crate::aether_settings::model::crashes;
        let said = match a {
            model::Act::CrashCopy => crashes::copy(),
            model::Act::CrashShow => crashes::show(),
            model::Act::CrashSend => crashes::send(),
            _ => crashes::clear(),
        };
        let ok = said.is_ok();
        if a == model::Act::CrashClear {
            self.crashes_opened();
            self.rebuild();
        }
        self.set_status(said.unwrap_or_else(|e| e), ok);
    }

    /// The rows are what is written down now.
    pub(crate) fn crashes_opened(&mut self) {
        if let Some(p) = self.pages.iter_mut().find(|p| p.id == model::crashes::PAGE) {
            p.items = model::crashes::items();
        }
    }

    /// Settings > What changed.
    pub(crate) fn history_opened(&mut self) {
        let items = model::history::items(&self.store, &self.pages);
        if let Some(p) = self.pages.iter_mut().find(|p| p.id == model::history::PAGE) {
            p.items = items;
        }
    }

    pub(crate) fn history_undo(&mut self, at: u64) {
        let said = model::history::put_back(&self.store, at);
        let ok = said.is_ok();
        self.history_opened();
        self.rebuild();
        self.set_status(said.unwrap_or_else(|e| e), ok);
    }

    /// Settings > What AetherRS uses.
    pub(crate) fn cost_start(&mut self) {
        let said = model::cost::start();
        let ok = said.is_ok();
        self.cost_changed();
        self.rebuild();
        self.set_status(said.unwrap_or_else(|e| e), ok);
    }

    pub(crate) fn cost_changed(&mut self) {
        if let Some(p) = self.pages.iter_mut().find(|p| p.id == model::cost::PAGE) {
            p.items = model::cost::items();
        }
    }

    pub(crate) fn about_rename_pc(&mut self) {
        let cur = crate::about_info::snapshot()
            .map(|s| s.device_name)
            .unwrap_or_default();
        if let Some(name) = crate::app_frame::prompt_text(
            self.h,
            "Rename this PC",
            "Enter a new PC name (1–15 letters, numbers, or hyphens; restart required):",
            &cur,
        ) {
            match crate::about_info::rename_pc(self.h, &name) {
                Ok(msg) => self.set_status(msg, true),
                Err(e) => self.set_status(e, false),
            }
        }
    }

    pub(crate) fn about_copy(&mut self) {
        if let Some(s) = crate::about_info::snapshot() {
            let net = model::net_info::snapshot().adapters_short;
            let text = crate::about_info::copyable_summary(&s, &net);
            if crate::about_info::copy_to_clipboard(&text) {
                self.set_status("Copied device and Windows specifications to clipboard".into(), true);
            } else {
                self.set_status("Could not copy specifications to clipboard".into(), false);
            }
        } else {
            crate::about_info::refresh_async(true);
            self.set_status("Still loading device specifications\u{2026}".into(), true);
        }
    }

    pub(crate) fn add_printer_scan(&mut self) {
        self.trigger_printer_scan();
        self.set_status("Searching USB, Wi-Fi, Bluetooth, and 3D printers…".into(), true);
    }

    pub(crate) fn add_printer_ip(&mut self) {
        if let Some(ip) = crate::app_frame::prompt_text(
            self.h,
            "Add printer by IP address",
            "Enter the printer's IP address (for example 192.168.1.50)",
            "",
        ) {
            let ip = ip.trim().to_string();
            if !ip.is_empty() {
                match aether_shell_core::devices::printers::add_network_printer_ip(&ip, "") {
                    Ok(msg) => {
                        self.refresh_printers_now();
                        self.set_status(msg, true);
                    }
                    Err(e) => self.set_status(e, false),
                }
            }
        }
    }

    pub(crate) fn toggle_win_widgets(&mut self) {
        use crate::win_widgets_policy::{self, PolicyState};
        match win_widgets_policy::state() {
            PolicyState::ManagedByOrg(_) => {
                self.set_status("Windows Widgets is managed by your administrator or organization.".into(), false);
            }
            PolicyState::TurnedOffByAether => match win_widgets_policy::set_via_uac(self.h, false) {
                Ok(()) => self.set_status("Windows built-in widgets turned back on (sign out and back in if needed)".into(), true),
                Err(e) => self.set_status(e, false),
            },
            PolicyState::WindowsOn => match win_widgets_policy::set_via_uac(self.h, true) {
                Ok(()) => self.set_status("Windows built-in widgets turned off for all accounts on this PC".into(), true),
                Err(e) => self.set_status(e, false),
            },
        }
    }

    pub(crate) fn printer_vendor_apps(&mut self) {
        let apps = aether_shell_core::devices::printers::detect_vendor_apps();
        let prev = aether_shell_core::devices::printers::list_previous_printers();
        if apps.is_empty() && prev.is_empty() {
            self.set_status("No printer vendor apps (Epson, HP, Canon, Brother) or disconnected printers detected".into(), true);
        } else if !apps.is_empty() {
            let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
            for (idx, (name, _)) in apps.iter().enumerate() {
                let w = crate::wide::to_wide_z(name);
                let _ = unsafe { AppendMenuW(menu, MF_STRING, idx + 1, crate::wide::pcw(&w)) };
            }
            if !prev.is_empty() {
                let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
                let lbl = crate::wide::to_wide_z(&format!("Previously used (disconnected): {}", prev.len()));
                let _ = unsafe { AppendMenuW(menu, MF_STRING | MF_GRAYED, 900, crate::wide::pcw(&lbl)) };
                for (p_name, p_mfg) in prev.iter().take(6) {
                    let txt = if p_mfg.is_empty() { p_name.clone() } else { format!("{p_name} ({p_mfg})") };
                    let w = crate::wide::to_wide_z(&txt);
                    let _ = unsafe { AppendMenuW(menu, MF_STRING | MF_GRAYED, 901, crate::wide::pcw(&w)) };
                }
            }
            let mut pt = POINT::default();
            let _ = unsafe { GetCursorPos(&mut pt) };
            let cmd = unsafe { TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None) }.0 as usize;
            let _ = unsafe { DestroyMenu(menu) };
            if cmd >= 1 && cmd <= apps.len() {
                let (ref name, ref path) = apps[cmd - 1];
                let pw = crate::wide::to_wide_z(&path.to_string_lossy());
                let _ = unsafe {
                    windows::Win32::UI::Shell::ShellExecuteW(
                        Some(self.h),
                        w!("open"),
                        crate::wide::pcw(&pw),
                        PCWSTR::null(),
                        PCWSTR::null(),
                        SW_SHOWNORMAL,
                    )
                };
                self.set_status(format!("Opened {name}"), true);
            }
        } else {
            let names: Vec<String> = prev.iter().take(5).map(|(n, _)| n.clone()).collect();
            self.set_status(format!("Previously used (disconnected): {}", names.join(", ")), true);
        }
    }

    pub(crate) fn upd_history_refresh(&mut self) {
        crate::updates::system::refresh_history();
        self.set_status("Refreshing Windows Update history\u{2026}".into(), true);
    }

    pub(crate) fn upd_history_item(&mut self, idx: usize) {
        let info = crate::updates::state::with(|s| s.win_history.get(idx).cloned());
        if let Some(h) = info {
            let details = format!(
                "{}\n\nDate: {}\nStatus: {}",
                h.title,
                if h.date.is_empty() { "Unknown" } else { h.date.as_str() },
                h.status
            );
            let w_msg = crate::wide::to_wide_z(&details);
            unsafe {
                let _ = MessageBoxW(Some(self.h), PCWSTR(w_msg.as_ptr()), w!("Update details"), MB_OK | MB_ICONINFORMATION);
            }
        }
    }

    pub(crate) fn notif_sound_pick(&mut self) {
        use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
        use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
        use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
        let mut picked: Option<String> = None;
        // SAFETY: standard COM FileOpenDialog on STA UI thread.
        unsafe {
            if let Ok(dlg) = CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) {
                let filt = [COMDLG_FILTERSPEC { pszName: w!("WAV audio (*.wav)"), pszSpec: w!("*.wav") }];
                let _ = dlg.SetFileTypes(&filt);
                let _ = dlg.SetTitle(w!("Choose notification sound (.wav)"));
                if dlg.Show(Some(self.h)).is_ok() {
                    if let Ok(si) = dlg.GetResult() {
                        if let Ok(p) = si.GetDisplayName(SIGDN_FILESYSPATH) {
                            if !p.0.is_null() {
                                let mut n = 0usize;
                                while *p.0.add(n) != 0 {
                                    n += 1;
                                }
                                picked = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p.0, n)));
                                CoTaskMemFree(Some(p.0 as *const std::ffi::c_void));
                            }
                        }
                    }
                }
            }
        }
        if let Some(path) = picked {
            let valid = std::fs::read(&path).ok().and_then(|b| aether_shell_core::media::tones::quieter(b, 100)).is_some();
            if !valid {
                self.set_status("Could not read WAV file (only valid PCM WAV files are supported).".into(), false);
                return;
            }
            if self.store.set("shell", "notifsound_custom", Some(&path)) {
                let name = path.rsplit('\\').next().unwrap_or(&path);
                self.changed(&format!("Custom notification sound: {name}"));
            }
        }
    }

    pub(crate) fn notif_sound_reset(&mut self) {
        aether_shell_core::media::tones::stop();
        let _ = self.store.set("shell", "notifsound", Some("1"));
        let _ = self.store.set("shell", "soundvol", Some("60"));
        let _ = self.store.set("shell", "sounds", Some("windows"));
        for k in ["notifsound_general", "notifsound_msg", "notifsound_mail", "notifsound_alert", "notifsound_custom"] {
            let _ = self.store.set("shell", k, None);
        }
        self.changed("Notification sounds reset to defaults");
    }

    pub(crate) fn storage_overview(&mut self) {
        if let Some(p) = self.pages.iter().position(|p| p.id == "installed") {
            self.set_page(p);
        }
    }

    pub(crate) fn storage_clean(&mut self) {
        let Some((cnt, bytes, files, summary)) = model::storage::preview_selected() else {
            self.set_status("Scan storage and select at least one cleanup category first.".into(), false);
            return;
        };
        let est = aether_shell_core::files::cleanup_scan::fmt_bytes(bytes);
        let ask = format!(
            "Clean {cnt} selected categories (~{est} across {files} files)?\n\n{summary}\n\nPersonal documents, photos, and application configurations are never deleted. Files currently in use will be skipped safely."
        );
        let ask_w = crate::wide::to_wide_z(&ask);
        // SAFETY: our own window; text lives for the duration of MessageBoxW.
        let yes = unsafe {
            MessageBoxW(
                Some(self.h),
                PCWSTR(ask_w.as_ptr()),
                w!("Storage & Disk Cleanup"),
                MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
            )
        } == IDYES;
        if yes {
            if model::storage::clean_confirmed_async() {
                self.set_status("Cleaning selected temporary files\u{2026}".into(), true);
            } else {
                self.set_status("A storage scan or cleanup is already running.".into(), false);
            }
        }
    }
}
