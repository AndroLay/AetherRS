//! Add-ons and their packages.

use crate::aether_settings::ui::*;

impl App {
    pub(crate) fn addon_remove(&mut self, i: usize) {
        let file = aether_shell_core::addons::file();
        let all = aether_shell_core::addons::programs(&file);
        if let Some(p) = all.get(i) {
            let _ = aether_shell_core::addons::remove(&file, &p.path);
            use aether_shell_core::addons::Extra;
            for key in [p.key(), Extra::Links.key(p), Extra::Alerts.key(p)] {
                let _ = self.store.set(aether_shell_core::addons::SECTION, &key, None);
            }
            self.changed(&format!("Removed add-on: {}", p.name));
        }
        if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
            self.pages[pg].items = model::addon_items();
        }
        self.rebuild();
    }

    pub(crate) fn store_install_catalog(&mut self, i: usize) {
        if let Some(item) = aether_shell_core::addons::addon_store::STORE_CATALOG.get(i) {
            match aether_shell_core::addons::addon_store::apply_catalog_item(item) {
                Ok(res) if res.starts_with("theme:") => {
                    let name = &res["theme:".len()..];
                    match model::themes::apply_theme_by_name(&self.store, name) {
                        Ok(say) if !say.is_empty() => self.changed(&say),
                        Ok(_) => {}
                        Err(e) => self.set_status(e, false),
                    }
                }
                Ok(msg) => {
                    self.store.clear_cache();
                    self.changed(&msg);
                    if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
                        self.pages[pg].items = model::addon_items();
                    }
                    self.rebuild();
                }
                Err(e) => self.set_status(e, false),
            }
        }
    }

    pub(crate) fn store_install_file(&mut self) {
        use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
        use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
        use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, SIGDN_FILESYSPATH};
        let picked: Option<std::path::PathBuf> = unsafe {
            let dlg: IFileOpenDialog = match CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) {
                Ok(d) => d,
                Err(_) => {
                    self.set_status("Could not open file picker".into(), false);
                    return;
                }
            };
            let _ = dlg.SetOptions(FOS_FORCEFILESYSTEM);
            let _ = dlg.SetTitle(w!("Install AetherRS Add-on (.aetheraddon)"));
            let spec = [
                COMDLG_FILTERSPEC { pszName: w!("AetherRS Add-on (*.aetheraddon)"), pszSpec: w!("*.aetheraddon") },
                COMDLG_FILTERSPEC { pszName: w!("All files (*.*)"), pszSpec: w!("*.*") },
            ];
            let _ = dlg.SetFileTypes(&spec);
            if dlg.Show(Some(self.h)).is_ok() {
                dlg.GetResult().ok().and_then(|it| {
                    let p = it.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
                    let s = p.to_string().ok();
                    windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
                    s.map(std::path::PathBuf::from)
                })
            } else {
                None
            }
        };
        if let Some(path) = picked {
            match std::fs::read(&path) {
                Ok(bytes) => {
                    match aether_shell_core::addons::addon_store::install_package_into(&bytes, &aether_shell_core::addons::addon_store::addons_root(), false) {
                        Ok(m) => {
                            self.changed(&format!("Installed {} v{} ({})", m.name, m.version, m.kind.label()));
                            if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
                                self.pages[pg].items = model::addon_items();
                            }
                            self.rebuild();
                        }
                        Err(e) => self.set_status(e, false),
                    }
                }
                Err(e) => self.set_status(format!("Cannot read package: {e}"), false),
            }
        }
    }

    pub(crate) fn store_uninstall_pkg(&mut self, i: usize) {
        let root = aether_shell_core::addons::addon_store::addons_root();
        let list = aether_shell_core::addons::addon_store::list_installed_in(&root);
        if let Some((m, _)) = list.get(i) {
            match aether_shell_core::addons::addon_store::uninstall_addon_in(&m.id, &root) {
                Ok(()) => {
                    self.changed(&format!("Uninstalled {}", m.name));
                    if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
                        self.pages[pg].items = model::addon_items();
                    }
                    self.rebuild();
                }
                Err(e) => self.set_status(e, false),
            }
        }
    }

    pub(crate) fn store_rollback_pkg(&mut self, i: usize) {
        let root = aether_shell_core::addons::addon_store::addons_root();
        let list = aether_shell_core::addons::addon_store::list_installed_in(&root);
        if let Some((m, _)) = list.get(i) {
            match aether_shell_core::addons::addon_store::rollback_addon_in(&m.id, &root) {
                Ok(prev) => {
                    self.changed(&format!("Rolled back {} to v{}", prev.name, prev.version));
                    if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
                        self.pages[pg].items = model::addon_items();
                    }
                    self.rebuild();
                }
                Err(e) => self.set_status(e, false),
            }
        }
    }

    pub(crate) fn store_report_pkg(&mut self, i: usize) {
        let root = aether_shell_core::addons::addon_store::addons_root();
        let list = aether_shell_core::addons::addon_store::list_installed_in(&root);
        if let Some((m, _)) = list.get(i) {
            let url = aether_shell_core::addons::addon_store::report_issue_url(&m.id, &m.version);
            let wurl = crate::wide::to_wide_z(&url);
            unsafe {
                let _ = windows::Win32::UI::Shell::ShellExecuteW(
                    Some(self.h),
                    w!("open"),
                    PCWSTR(wurl.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
                );
            }
            self.set_status("Opened report page in your browser (no personal data sent)".into(), true);
        }
    }

    pub(crate) fn rule_toggle(&mut self, i: usize) {
        let path = aether_shell_core::addons::addon_store::rules_path();
        let rules = aether_shell_core::addons::addon_store::load_rules(&path);
        if let Some(r) = rules.get(i) {
            if let Some(on) = aether_shell_core::addons::addon_store::toggle_rule(&r.id) {
                self.changed(&format!("{}: {}", r.name, if on { "Active" } else { "Off" }));
                if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
                    self.pages[pg].items = model::addon_items();
                }
                self.rebuild();
            }
        }
    }

    pub(crate) fn addon_safe_mode_toggle(&mut self) {
        let next = !aether_shell_core::addons::is_safe_mode();
        let _ = aether_shell_core::addons::set_safe_mode(next);
        self.changed(if next {
            "Add-ons Safe Mode enabled — all external add-ons paused"
        } else {
            "Add-ons Safe Mode disabled — external add-ons resumed"
        });
        if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
            self.pages[pg].items = model::addon_items();
        }
        self.rebuild();
    }

    pub(crate) fn addon_sandbox_probe(&mut self) {
        let p = aether_shell_core::addons::addon_sandbox::probe_appcontainer();
        self.set_status(
            format!(
                "AppContainer sandbox: {} ({})",
                if p.supported && p.profile_created && p.sid_derived { "Available" } else { "Unavailable" },
                p.notes
            ),
            p.supported && p.profile_created,
        );
    }
}
