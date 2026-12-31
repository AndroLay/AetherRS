//! Choosing in a row: switches, lists, sliders, and what is said about it.

use super::*;

/// Button text of an action, or `None` for rows that simply open something.
pub(super) fn action_label(a: model::Act) -> Option<&'static str> {
    use model::Act::*;
    Some(match a {
        CheckUpdates => "Check now",
        UpdWindowsCheck => {
            return crate::updates::state::with(|s| match &s.win_step {
                Some(_) if s.win_paused => Some("Resume"),
                Some(w) => w.can_pause.then_some("Pause"),
                None => Some("Check now"),
            })
        }
        UpdAppsCheck => {
            return crate::updates::state::with(|s| if !s.busy() { Some("Check now") } else { (!s.pausable().is_empty()).then_some("Pause") })
        }
        UpdWindowsInstall | InstallPart(_) => "Install",
        UpdRestart => "Restart",
        UpdAppsAll => "Update all",
        UpdApp(i) => {
            use crate::updates::kinds::Step;
            return crate::updates::state::with(|s| {
                let id = s.app_list.get(i).map(|a| a.id.clone()).unwrap_or_default();
                match s.step(&id) {
                    Some(Step::Working(w)) => w.can_pause.then_some("Pause"),
                    Some(Step::Paused(_)) => Some("Resume"),
                    Some(Step::Done { .. }) => None,
                    Some(Step::Failed(_)) if s.can_close(&id) => Some("Close & retry"),
                    Some(Step::Failed(_)) => Some("Try again"),
                    None => Some("Update"),
                }
            });
        }
        GetApp(i) => {
            use crate::updates::bundle;
            use crate::updates::kinds::Step;
            use crate::updates::state::with;
            if bundle::done(i) {
                return None;
            }
            let id = bundle::at(i).map(|a| a.0).unwrap_or_default();
            return with(|s| match s.step(&id) {
                Some(Step::Working(w)) => w.can_pause.then_some("Pause"),
                Some(Step::Paused(_)) => Some("Resume"),
                Some(Step::Failed(_)) => Some("Try again"),
                _ => Some("Install"),
            });
        }
        OldApps => "Open",
        SpaceGo(model::spaces::HERE_NOW) => return None,
        SpaceGo(_) => "Go there",
        SpaceReady(_) | SpaceApp | SpaceNew => "Add",
        SpaceName => "Rename",
        CostStart => "Start",
        HistoryUndo(_) => "Undo",
        CrashCopy => "Copy",
        CrashShow | CrashSend => "Open",
        CrashClear => "Delete",
        SpaceDelete => "Delete",
        SpaceAppRemove(_) => "Remove",
        SpaceOpens => "Change",
        ApplyTheme(_) => "Use",
        KeyApp(_) | AccentPick | NotchAccent | NotchColor => "Choose",
        RuleRemove(_) | WindowsAppRemove(_) | NeverSlowRemove(_) => "Remove",
        NeverSlowAdd => "Add",
        SwitchToWindows => "Switch",
        SaveTheme => "Save",
        OpenTheme => "Open",
        ExportBackup => "Back up",
        ImportBackup => "Restore",
        ClearRunHistory | ClearStartHabits => "Clear",
        InstalledCheck => "Show",
        Uninstall(_) => "Uninstall",
        SetPowerPlan(_) | ApplyWidgetPreset(_) => "Apply",
        GovApplyNow => "Run now",
        GovRestore => "Undo",
        CalSignInGoogle | CalSignInMicrosoft => "Sign in",
        CalSignOut => "Sign out",
        OpenCalendarFeeds => "Add",
        SyncCalendars => "Sync",
        EditDesktopWidgets | ArrangeTaskbar => "Arrange",
        StartPicture | ChooseWallpaper | ChooseSlideshowFolder | ChooseLiveVideo | ChoosePhotoFolder => "Browse",
        ChooseScreenshotFolder => "Change",
        NextBackground | NextVideo => "Next",
        ResetScreenshotFolder => "Reset",
        DefaultApps(_) => "Set default",
        DefaultAppsPick(_) => "Change",
        DefaultAppsCustomExt => "Choose",
        DefaultAppsResetOverrides => "Reset",
        UpdHistoryRefresh => "Refresh",
        UpdHistoryItem(_) => "Details",
        NotchResetDefault => "Reset",
        DuplicateThemePreset => "Duplicate",
        DeleteThemePreset => "Delete",
        ConvertIconTheme => "Import",
        ExportOwnIcons => "Save",
        AddPrinterScan => "Search",
        AddPrinterIp => "Add by IP",
        WindowsAddPrinter | OpenDevicesDrivers => "Open",
        AddMiniPaper(_) => "Add size",
        TaskMgrIfeo => if aether_shell_core::takeover::apps_triggers::taskmgr_ifeo_enabled() { "Restore" } else { "Enable" },
        ToggleWinWidgets => match crate::win_widgets_policy::state() {
            crate::win_widgets_policy::PolicyState::ManagedByOrg(_) => "Managed",
            crate::win_widgets_policy::PolicyState::TurnedOffByAether => "Turn on",
            crate::win_widgets_policy::PolicyState::WindowsOn => "Turn off",
        },
        PrinterServerProps => "Open",
        PrinterVendorApps => "Show",
        StoreInstallCatalog(_) => "Install",
        StoreInstallFile => "Browse",
        StoreUninstallPkg(_) | AddonRemove(_) => "Remove",
        StoreRollbackPkg(_) => "Roll back",
        StoreReportPkg(_) => "Report",
        RuleToggle(_) => "Toggle",
        AddonSafeModeToggle => if aether_shell_core::addons::is_safe_mode() { "Resume" } else { "Pause all" },
        AddonSandboxProbe => "Check",
        GameBarToggle => if aether_shell_core::programs::gamebar::is_enabled() { "Disable" } else { "Enable" },
        GameBarAction => {
            if aether_shell_core::programs::gamebar::is_repairing() {
                return None;
            }
            match aether_shell_core::programs::gamebar::cached() {
                aether_shell_core::programs::gamebar::Status::Installed(_) if aether_shell_core::programs::gamebar::is_enabled() => "Open",
                aether_shell_core::programs::gamebar::Status::Installed(_) => "Enable",
                aether_shell_core::programs::gamebar::Status::NeedsRegistration(_) => "Repair",
                aether_shell_core::programs::gamebar::Status::NotInstalled => "Get from Store",
            }
        }
        _ => return None,
    })
}

/// The X beside the button of an app that downloads or is paused.
pub(super) const CANCEL: usize = 90;

/// What that X does, while there is something to cancel.
pub(super) fn cancel_of(a: model::Act) -> Option<model::Act> {
    crate::updates::state::with(|s| match a {
        model::Act::UpdApp(i) => s.app_list.get(i).is_some_and(|a| s.can_cancel(&a.id)).then_some(model::Act::UpdCancel(i)),
        model::Act::GetApp(i) => crate::updates::bundle::at(i).is_some_and(|a| s.can_cancel(&a.0)).then_some(model::Act::GetCancel(i)),
        model::Act::UpdAppsCheck => (s.busy() && !s.pausable().is_empty()).then_some(model::Act::UpdCancelAll),
        _ => None,
    })
}

/// Actions that remove or overwrite something ask for a second click.
pub(super) fn needs_confirm(a: model::Act) -> bool {
    use model::Act::*;
    matches!(a, UpdRestart | UpdAppsAll | CrashClear | ImportBackup | ClearRunHistory | ClearStartHabits | CalSignOut | ApplyWidgetPreset(_))
}

/// Whether a click anywhere on the row does something (not just on its control).
pub(super) fn row_clickable(it: &Item) -> bool {
    if let Kind::Action(a @ (model::Act::Tell | model::Act::SpaceGo(_) | model::Act::UpdInfo | model::Act::UpdApp(_) | model::Act::GetApp(_) | model::Act::UpdWindowsCheck | model::Act::UpdAppsCheck)) = it.kind {
        return action_label(a).is_some();
    }
    matches!(it.kind, Kind::Toggle { .. } | Kind::ListMember { .. } | Kind::LiveToggle(_) | Kind::Action(_) | Kind::Keys) || nearby::in_list(&it.kind)
}

impl App {
    /// Install an app after its terms were shown, or the apps of another PC.
    pub(super) fn get_app(&mut self, a: model::Act) {
        use crate::updates::bundle;
        use crate::updates::kinds::Step as Now;
        use crate::updates::state::with;
        let tr = crate::lang::tr;
        let line = |a: &str, b: &str| format!("{}\n{}", tr(a), tr(b));
        let model::Act::GetApp(i) = a else {
            let Some(file) = model::choose_backup(self.h) else { return };
            let Some(list) = model::apps_in_backup(&file) else {
                return self.set_status("This file has no list of apps. Back up the settings on the old PC again".into(), false);
            };
            let rows = bundle::take_over(&list);
            self.pages[self.page].items = model::setup::setup_items();
            self.rebuild_keep_scroll();
            if rows.is_empty() {
                return self.set_status("All apps in this list are on this PC already".into(), true);
            }
            let names: Vec<String> = rows.iter().filter_map(|i| bundle::at(*i)).map(|a| a.1).collect();
            let more = names.len().saturating_sub(12);
            let shown = names.iter().take(12).cloned().collect::<Vec<_>>().join(", ") + &if more > 0 { format!(" + {more}") } else { String::new() };
            let text = format!(
                "{shown}\n\n{}",
                tr("Passwords, accounts, and the files inside the apps do not come along. Each app has terms of its maker; by installing it you accept them.")
            );
            let title = tr("Install {} apps?").replace("{}", &names.len().to_string());
            let buttons = [
                (100, line("Install them all", "One after the other. You can go on working, and stop each of them")),
                (101, line("I choose myself", "They are listed here, each with a button")),
            ];
            if aether_shell_core::takeover::to_windows::dialog(&title, &text, &buttons, None).0 == 100 {
                bundle::get(&rows);
                self.set_status("Your apps are being installed".into(), true);
            }
            return;
        };
        let Some((id, name)) = bundle::at(i) else { return };
        // Pausing, going on, and trying again need no question.
        if with(|s| s.step(&id).is_some_and(|s| !matches!(s, Now::Done { .. }))) {
            return self.set_status(model::run_action(a), true);
        }
        let offer = bundle::OFFERS.get(i);
        let title = tr("Install {}?").replace("{}", &name);
        let text = tr("It comes from its maker, through the Windows Package Manager. By installing it you accept its terms.");
        // Several apps in a row: one click each, once the user has said so.
        while !(self.terms_ok && offer.is_some()) {
            let mut buttons = vec![(100, tr("Install").into_owned())];
            if offer.is_some() {
                buttons.push((101, tr("Read the terms first").into_owned()));
            }
            let (pressed, same) = aether_shell_core::takeover::to_windows::dialog(&title, &text, &buttons, Some(&tr("The same for the other apps in this list")));
            match pressed {
                100 => {
                    self.terms_ok = same;
                    break;
                }
                101 => {
                    model::open(offer.map_or("", |o| o.terms));
                }
                _ => return,
            }
        }
        let said = model::run_action(a);
        self.set_status(said, true);
    }

    /// Settings > Workspaces.
    pub(super) fn space(&mut self, a: model::Act) {
        use model::{spaces, Act};
        let tr = crate::lang::tr;
        let here = spaces::now(&self.store);
        let mine = here.clone().unwrap_or_default();
        let ask = |now: &str| crate::app_frame::prompt_text(self.h, &tr("Workspace"), &tr("Name"), now).map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
        let r = match a {
            Act::SpaceGo(i) => match spaces::names().get(i) {
                Some(n) => spaces::go(&self.store, n),
                None => return,
            },
            Act::SpaceReady(i) => match spaces::READY.get(i) {
                Some((n, colors, _)) => spaces::add(&self.store, &tr(n), colors),
                None => return,
            },
            Act::SpaceNew => match ask("") {
                Some(n) => spaces::add(&self.store, &n, ""),
                None => return,
            },
            Act::SpaceName => match ask(&mine) {
                Some(n) => spaces::rename(&self.store, &n),
                None => return,
            },
            Act::SpaceDelete => {
                let others: Vec<String> = spaces::names().into_iter().filter(|n| Some(n) != here.as_ref()).collect();
                let buttons: Vec<(i32, String)> = others.iter().enumerate().map(|(i, n)| (100 + i as i32, n.clone())).collect();
                let pressed = aether_shell_core::takeover::to_windows::dialog(&tr("Which workspace shall be deleted?"), &tr("Its look, widgets, and list of apps are gone then. Your files and the apps themselves stay."), &buttons, None).0;
                match others.get(usize::try_from(pressed - 100).unwrap_or(usize::MAX)) {
                    Some(n) if spaces::delete(&self.store, n) => Ok(format!("Deleted: {n}")),
                    Some(_) => Err("The workspace could not be deleted".into()),
                    None => return,
                }
            }
            Act::SpaceApp => match model::pick_program(self.h) {
                Some(p) if spaces::add_app(&mine, &p) => Ok("It opens with this workspace from now on".into()),
                Some(_) => Err("It is on the list already, or the list is full".into()),
                None => return,
            },
            Act::SpaceAppRemove(i) => {
                spaces::remove_app(&mine, i);
                Ok("Removed from the list".into())
            }
            _ => {
                spaces::set_opens_apps(&mine, !spaces::opens_apps(&mine));
                Ok(String::new())
            }
        };
        self.store.clear_cache();
        if let Some(p) = self.pages.iter().position(|p| p.id == "workspaces") {
            self.pages[p].items = spaces::items();
        }
        match r {
            Ok(s) if s.is_empty() => {}
            Ok(s) => self.changed(&s),
            Err(s) => self.set_status(s, false),
        }
        self.wallpaper.invalidate();
        self.rebuild_keep_scroll();
    }

    /// Keys pressed while a shortcut is being chosen. true = used.
    pub(super) fn record_keys(&mut self, vk: u16) -> bool {
        use aether_shell_core::personal_cfg::{keys_allowed, keys_text};
        let Some(e) = self.recording else { return false };
        let held = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
        if matches!(VIRTUAL_KEY(vk), VK_CONTROL | VK_MENU | VK_SHIFT | VK_LWIN | VK_RWIN) {
            return true; // more is coming
        }
        self.recording = None;
        let Some(Entry::Row(p, i)) = self.entries.get(e).cloned() else { return true };
        let it = self.item(p, i);
        let (sec, key, title) = (it.sec, it.key, it.title);
        let mods = [(VK_LWIN, 8), (VK_RWIN, 8), (VK_CONTROL, 2), (VK_MENU, 1), (VK_SHIFT, 4)].into_iter().filter(|k| held(k.0)).fold(0u32, |m, k| m | k.1);
        if mods == 0 && VIRTUAL_KEY(vk) == VK_ESCAPE {
            return true;
        }
        let value = if mods == 0 && matches!(VIRTUAL_KEY(vk), VK_BACK | VK_DELETE) {
            None
        } else {
            match keys_text(mods, u32::from(vk)).filter(|_| keys_allowed(mods, u32::from(vk))) {
                Some(t) => Some(t),
                None => {
                    self.set_status("Use the Windows key, or two of Ctrl, Alt, and Shift with another key".into(), false);
                    return true;
                }
            }
        };
        // The same keys can only do one thing (compare normalized chords).
        let norm_val = value.as_ref().map(|v| aether_schema::shortcuts::normalize_chord(v));
        let twin = norm_val.as_ref().and_then(|nv| {
            self.pages
                .iter()
                .flat_map(|p| &p.items)
                .find(|o| {
                    matches!(o.kind, Kind::Keys)
                        && o.key != key
                        && self
                            .store
                            .get(o.sec, o.key)
                            .is_some_and(|cur| aether_schema::shortcuts::normalize_chord(&cur).eq_ignore_ascii_case(nv))
                })
                .map(|o| o.title)
        });
        if let Some(o) = twin {
            self.set_status(format!("Already used for: {}", crate::lang::tr(o)), false);
            return true;
        }
        if value.is_some() {
            if let Some(msg) = aether_shell_core::personal_cfg::shortcut_conflict(mods, u32::from(vk)) {
                self.set_status(msg, false);
                return true;
            }
        }
        let stored = norm_val.as_deref().filter(|s| !s.is_empty()).or(value.as_deref());
        aether_shell_core::personal_cfg::shortcuts_set(key, stored);
        if self.store.set(sec, key, stored) {
            self.changed(&format!("{title}: {}", stored.unwrap_or("None")));
        }
        true
    }

    /// Settings > Windows & shortcuts, and the accent color: rows that need a dialog or the list of rules.
    /// What a row of a page does itself. Each line is a function in `ui/acts/`.
    pub(super) fn own(&mut self, a: model::Act) {
        match a {
            model::Act::CostStart => self.cost_start(),
            model::Act::HistoryUndo(at) => self.history_undo(at),
            model::Act::CrashCopy | model::Act::CrashShow | model::Act::CrashSend | model::Act::CrashClear => self.crash_act(a),
            model::Act::AddonRemove(i) => self.addon_remove(i),
            model::Act::StoreInstallCatalog(i) => self.store_install_catalog(i),
            model::Act::StoreInstallFile => self.store_install_file(),
            model::Act::StoreUninstallPkg(i) => self.store_uninstall_pkg(i),
            model::Act::StoreRollbackPkg(i) => self.store_rollback_pkg(i),
            model::Act::StoreReportPkg(i) => self.store_report_pkg(i),
            model::Act::RuleToggle(i) => self.rule_toggle(i),
            model::Act::AddonSafeModeToggle => self.addon_safe_mode_toggle(),
            model::Act::AddonSandboxProbe => self.addon_sandbox_probe(),
            model::Act::KeysReset => self.keys_reset(),
            model::Act::RuleRemove(i) => self.rule_remove(i),
            model::Act::NeverSlowAdd | model::Act::NeverSlowRemove(_) => self.never_slow_add(a),
            model::Act::WindowsAppRemove(i) => self.windows_app_remove(i),
            model::Act::KeyApp(n) => self.key_app(n),
            model::Act::InstallAppWinget => self.install_app_winget(),
            model::Act::Uninstall(name) => self.uninstall(name),
            model::Act::TaskMgrIfeo => self.task_mgr_ifeo(),
            model::Act::PickDefaultTerminal => self.pick_default_terminal(),
            model::Act::AddCustomTerminal => self.add_custom_terminal(),
            model::Act::DefaultAppsPick(target) => self.default_apps_pick(target),
            model::Act::DefaultAppsCustomExt => self.default_apps_custom_ext(),
            model::Act::RemoveCustomTerminal => self.remove_custom_terminal(),
            model::Act::NetForgetProfile(idx) => self.net_forget_profile(idx),
            model::Act::EthEditIp => self.eth_edit_ip(),
            model::Act::EthEditDns => self.eth_edit_dns(),
            model::Act::NetForgetWifi => self.net_forget_wifi(),
            model::Act::HotspotConfig => self.hotspot_config(),
            model::Act::ProxySetScript => self.proxy_set_script(),
            model::Act::ProxySetManual => self.proxy_set_manual(),
            model::Act::ProxySetBypass => self.proxy_set_bypass(),
            model::Act::AboutRenamePc => self.about_rename_pc(),
            model::Act::AboutCopy => self.about_copy(),
            model::Act::AddPrinterScan => self.add_printer_scan(),
            model::Act::AddPrinterIp => self.add_printer_ip(),
            model::Act::ToggleWinWidgets => self.toggle_win_widgets(),
            model::Act::PrinterVendorApps => self.printer_vendor_apps(),
            model::Act::UpdHistoryRefresh => self.upd_history_refresh(),
            model::Act::UpdHistoryItem(idx) => self.upd_history_item(idx),
            model::Act::NotifSoundPick => self.notif_sound_pick(),
            model::Act::NotifSoundReset => self.notif_sound_reset(),
            model::Act::StorageOverview(1) => self.storage_overview(),
            model::Act::StorageClean => self.storage_clean(),
            model::Act::ConvertIconTheme => self.convert_icon_theme(),
            model::Act::ExportOwnIcons => self.export_own_icons(),
            model::Act::NotchAccent | model::Act::NotchColor => self.notch_accent(a),
            model::Act::NotchEditEnter => self.notch_edit_enter(),
            model::Act::NotchEditApply => self.notch_edit_apply(),
            model::Act::NotchEditCancel => self.notch_edit_cancel(),
            model::Act::NotchPageReorder => self.notch_page_reorder(),
            model::Act::NotchPageRename => self.notch_page_rename(),
            model::Act::NotchPageAdd | model::Act::NotchPageRemove => self.notch_page_add(a),
            model::Act::NotchResetDefault => self.notch_reset_default(),
            model::Act::Parity("reset_dock_mag") => self.reset_dock_mag(),
            _ => self.accent_pick(),
        }
    }

    /// Use, save, or open a theme, then show the list as it is now.
    pub(super) fn theme(&mut self, a: model::Act) {
        self.shown = None;
        let r = match a {
            model::Act::ApplyTheme(i) if self.setting_up() => model::themes::use_whole(&self.store, i),
            model::Act::ApplyTheme(i) => model::apply_theme(&self.store, i),
            model::Act::SaveTheme => model::save_theme(&self.store),
            model::Act::ExportThemePreset => model::themes::export_current_preset(&self.store),
            model::Act::DuplicateThemePreset => model::themes::duplicate_preset_dialog(self.h),
            model::Act::DeleteThemePreset => model::themes::delete_preset_dialog(self.h),
            model::Act::RestorePrevTheme => model::themes::restore_previous_look(&self.store),
            model::Act::ResetThemeDefault => model::themes::reset_to_default_look(&self.store),
            _ => {
                match model::open_theme() {
                    Ok(None) => {}
                    Ok(Some((said, i))) => {
                        self.themes_opened();
                        self.rebuild(); // from the top: that is where it is seen
                        self.shown = Some(i);
                        self.set_status(said, true);
                    }
                    Err(s) => self.set_status(s, false),
                }
                return;
            }
        };
        match r {
            Ok(s) if s.is_empty() => {} // the file dialog was closed
            Ok(s) => self.changed(&s),
            Err(s) => self.set_status(s, false),
        }
        self.thumbs.forget(); // "Previous look" may have another picture now
        self.themes_opened();
        if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
            self.pages[pg].items = model::addon_items();
        }
        self.rebuild();
        self.scroll = self.scroll.min(self.max_scroll());
        self.scroll_to = self.scroll;
        self.focus = self.focus.filter(|&f| f < self.entries.len());
    }

    pub(super) fn set_status(&mut self, s: String, ok: bool) {
        if s.is_empty() {
            return; // a dialog was closed: nothing happened
        }
        // A slider says the same thing with another number many times: the message stays and only its number changes.
        let same = self.toast_on && self.status_ok == ok && s.split(": ").next() == self.status.split(": ").next();
        self.status = s;
        self.status_ok = ok;
        self.toast_on = true;
        if !same {
            self.toast_at = std::time::Instant::now();
            self.eased.borrow_mut().retain(|k, _| k.0 != TOAST);
        }
        // SAFETY: timer owned by this window.
        unsafe {
            let _ = SetTimer(Some(self.h), T_STATUS, if ok { 3600 } else { 7000 }, None);
        }
        self.kick_anim();
    }

    /// After writing settings.ini: apply live locally and notify the shell and all open AetherRS apps.
    pub(super) fn changed(&mut self, what: &str) {
        self.changed_from(None, what);
    }

    /// Like `changed()`, but also knows the owning page of the modified item (essential when
    /// editing a setting from Search while `self.page` still points to another page).
    pub(super) fn changed_from(&mut self, source_page: Option<&str>, what: &str) {
        if let Some(ap) = self.store.get("shell", "animpreset") {
            aether_core::anim::set_preset_str(&ap);
        }
        let old_corners = aether_core::corners::part();
        aether_core::corners::set_str(&self.store.get("shell", "corners").unwrap_or_default());
        let corners_changed = aether_core::corners::part() != old_corners;
        crate::app_frame::publish_accent_choice(&self.store.get("shell", "accent").unwrap_or_default());
        let lang_changed = crate::lang::start();
        if lang_changed {
            crate::lang::title(self.h, "AetherRS");
            self.rebuild_keep_scroll();
        }
        let active_id = self.pages[self.page].id;
        let touch_installed = active_id == "installed" || source_page == Some("installed") || self.search_has_page("installed");
        let touch_bg = active_id == "background" || source_page == Some("background") || self.search_has_page("background");
        let touch_themes = active_id == "themes" || source_page == Some("themes") || self.search_has_page("themes");
        if touch_installed {
            self.installed_changed();
        }
        if touch_bg {
            self.refresh_background(false);
        }
        if touch_themes {
            self.themes_opened();
        }
        model::sync_apps_only_runtime(&self.store);
        self.shell_ok = model::notify_shell();
        let msg = if self.shell_ok || aether_shell_core::programs::apps::apps_only_mode() {
            crate::lang::tr(what).into_owned()
        } else {
            format!("{}. {}", crate::lang::tr(what), crate::lang::tr("Takes effect when AetherRS is running"))
        };
        self.set_status(msg, true);
        let dark = want_dark(&self.store);
        if dark != self.dark || corners_changed {
            self.dark = dark;
            self.pal = palette(dark);
            apply_frame(self.h, dark, &self.pal);
        }
        // Rows that only now do something come, others go.
        if self.arranged() != self.entries {
            self.rebuild_keep_scroll();
        }
    }

    /// Activate entry `e` (toggle flipped, action run). `opt` = the clicked choice option.
    pub(super) fn activate(&mut self, e: usize, opt: Option<usize>) {
        let (p, i) = match self.entries.get(e) {
            Some(Entry::Row(p, i)) => (*p, *i),
            Some(Entry::Reset) => return self.reset(),
            Some(Entry::Steps) => return self.step_to(STEP_NEXT),
            _ => return,
        };
        if self.store.req_ok(self.item(p, i)) && !self.confirmed(e, p, i, opt) {
            return;
        }
        let target_page_id = self.pages[p].id;
        let was_on = self.switch_on(p, i);
        let mut bg_refresh: Option<bool> = None;
        // Ok(Some(text)) = saved; Ok(None) = unchanged; Err((text, ok)) = status only.
        let res: Result<Option<String>, (String, bool)> = {
            let it = self.item(p, i);
            let title = it.title;
            if !self.store.req_ok(it) {
                Err((self.req_reason(it), false))
            } else {
                match &it.kind {
                    Kind::Toggle { .. } | Kind::ListMember { .. } => {
                        let cur = self.store.toggle(it);
                        let on = match opt {
                            Some(100) => true,
                            Some(101) => false,
                            _ => !cur,
                        };
                        if on == cur {
                            Ok(None)
                        } else if self.store.set_toggle(it, on) {
                            match it.sec {
                                "apps" => aether_shell_core::programs::apps::sync(),
                                // Another list of names is needed.
                                "search" => crate::pcindex::build_aside(),
                                _ => {}
                            }
                            Ok(Some(format!("{title}: {}", if on { "on" } else { "off" })))
                        } else {
                            Err((format!("Could not write {}", self.store.ini.display()), false))
                        }
                    }
                    Kind::LiveToggle(sw) => {
                        let cur = model::live_switch_state(*sw);
                        let next = match opt {
                            Some(100) => true,
                            Some(101) => false,
                            _ => !cur,
                        };
                        if next == cur {
                            Ok(None)
                        } else {
                            let (msg, ok) = model::set_live_switch(*sw, next);
                            Err((msg, ok))
                        }
                    }
                    Kind::SmartModule(m) => {
                        let (cur_on, _) = model::module_state(&self.store, *m);
                        match opt {
                            Some(0 | 1) => {
                                let mode = model::ModuleMode::from_index(opt.unwrap_or(0));
                                Err((model::set_module_mode(&self.store, *m, mode), true))
                            }
                            Some(100) => {
                                if cur_on { Ok(None) } else { Err((model::set_module_enabled(&self.store, *m, true), true)) }
                            }
                            Some(101) => {
                                if !cur_on { Ok(None) } else { Err((model::set_module_enabled(&self.store, *m, false), true)) }
                            }
                            _ => Err((model::set_module_enabled(&self.store, *m, !cur_on), true)),
                        }
                    }
                    Kind::SmartPreset => {
                        let cur = model::smart_preset_state(&self.store);
                        let next = opt.unwrap_or((cur + 1) % MODE_CARDS.len());
                        Err((model::apply_smart_preset(&self.store, next), true))
                    }
                    Kind::Choice { opts, .. } => {
                        let cur = self.store.choice(it);
                        let next = opt.unwrap_or((cur + 1) % opts.len());
                        if next == cur {
                            Ok(None)
                        } else if self.store.set_choice(it, next) {
                            Ok(Some(format!("{title}: {}", opts[next].1)))
                        } else {
                            Err((format!("Could not write {}", self.store.ini.display()), false))
                        }
                    }
                    Kind::Place { .. } | Kind::Zone => return self.open_picker(e),
                    // Found by the search: the list itself is on its page.
                    Kind::Folders(_) | Kind::WifiList | Kind::BtList | Kind::VpnList | Kind::OutList | Kind::PrinterList | Kind::PrinterFoundList => return self.set_page(p),
                    Kind::Videos => {
                        let Some(file) = opt.and_then(|o| self.videos.get(o)).cloned() else { return };
                        let (said, ok) = (model::use_video(&file), file.is_file());
                        self.refresh_background(false);
                        self.shell_ok = model::shell_running();
                        if self.arranged() != self.entries {
                            self.rebuild_keep_scroll();
                        }
                        return self.set_status(said, ok);
                    }
                    Kind::Gallery => {
                        let Some(file) = opt.and_then(|o| self.gallery.get(o)).cloned() else { return };
                        let said = model::use_gallery_picture(&file);
                        let ok = file.is_file();
                        // The order stays while the page is open, so nothing jumps under the mouse.
                        self.wallpaper.invalidate();
                        if !ok {
                            self.refresh_background(true);
                        } else {
                            self.in_use = self.gallery.iter().position(|p| model::in_use(p));
                        }
                        self.shell_ok = model::shell_running();
                        if self.arranged() != self.entries {
                            self.rebuild_keep_scroll();
                        }
                        return self.set_status(said, ok);
                    }
                    Kind::LiveChoice { id, opts } => {
                        let id = *id;
                        let cur = model::live_choice_state(id);
                        let next = opt.unwrap_or((cur + 1) % opts.len());
                        let said = model::set_live_choice(id, next);
                        if matches!(
                            id,
                            model::LiveChoiceId::BackgroundType
                                | model::LiveChoiceId::WallpaperFit
                                | model::LiveChoiceId::SolidBgColor
                                | model::LiveChoiceId::SlideshowInterval
                        ) {
                            bg_refresh = Some(false);
                        }
                        let ok = !said.starts_with("Invalid ") && !said.starts_with("Could not ");
                        Err((if matches!(id, model::LiveChoiceId::Power(_)) { format!("{title}: {said}") } else { said }, ok))
                    }
                    Kind::Slider { min, max, unit, .. } => {
                        let cur = self.store.slider(it);
                        let next = opt.map(|v| v as i32).unwrap_or(cur).clamp(*min, *max);
                        if next == cur {
                            Ok(None)
                        } else if self.store.set_slider(it, next) {
                            Ok(Some(format!("{title}: {next}{unit}")))
                        } else {
                            Err((format!("Could not write {}", self.store.ini.display()), false))
                        }
                    }
                    Kind::Action(model::Act::OpenPage(id)) => {
                        let id = *id;
                        if let Some(p) = self.pages.iter().position(|p| p.id == id) {
                            self.set_page(p);
                        }
                        return;
                    }
                    Kind::Action(a @ (model::Act::ApplyTheme(_) | model::Act::SaveTheme | model::Act::OpenTheme | model::Act::ExportThemePreset | model::Act::DuplicateThemePreset | model::Act::DeleteThemePreset | model::Act::RestorePrevTheme | model::Act::ResetThemeDefault)) => return self.theme(*a),
                    Kind::Action(a @ (model::Act::HistoryUndo(_) | model::Act::CostStart | model::Act::CrashCopy | model::Act::CrashShow | model::Act::CrashSend | model::Act::CrashClear | model::Act::KeyApp(_) | model::Act::RuleRemove(_) | model::Act::WindowsAppRemove(_) | model::Act::NeverSlowAdd | model::Act::NeverSlowRemove(_) | model::Act::AccentPick | model::Act::NotchAccent | model::Act::NotchColor | model::Act::Uninstall(_) | model::Act::AddPrinterScan | model::Act::AddPrinterIp | model::Act::TaskMgrIfeo | model::Act::ToggleWinWidgets | model::Act::PrinterVendorApps | model::Act::PickDefaultTerminal | model::Act::AddCustomTerminal | model::Act::RemoveCustomTerminal | model::Act::StorageClean | model::Act::StorageOverview(1) | model::Act::NotifSoundPick | model::Act::NotifSoundReset | model::Act::NotchEditEnter | model::Act::NotchEditApply | model::Act::NotchEditCancel | model::Act::NotchPageReorder | model::Act::NotchPageRename | model::Act::NotchPageAdd | model::Act::NotchPageRemove | model::Act::NotchResetDefault | model::Act::Parity("reset_dock_mag") | model::Act::DefaultAppsPick(_) | model::Act::DefaultAppsCustomExt | model::Act::UpdHistoryRefresh | model::Act::UpdHistoryItem(_) | model::Act::InstallAppWinget | model::Act::NetForgetWifi | model::Act::NetForgetProfile(_) | model::Act::EthEditIp | model::Act::EthEditDns | model::Act::HotspotConfig | model::Act::ProxySetScript | model::Act::ProxySetManual | model::Act::ProxySetBypass | model::Act::AboutRenamePc | model::Act::AboutCopy | model::Act::KeysReset | model::Act::AddonRemove(_) | model::Act::ConvertIconTheme | model::Act::StoreInstallCatalog(_) | model::Act::StoreInstallFile | model::Act::StoreUninstallPkg(_) | model::Act::StoreRollbackPkg(_) | model::Act::StoreReportPkg(_) | model::Act::RuleToggle(_) | model::Act::AddonSafeModeToggle | model::Act::AddonSandboxProbe)) => return self.own(*a),
                    Kind::Action(a @ (model::Act::GetApp(_) | model::Act::OldApps)) if opt != Some(CANCEL) => return self.get_app(*a),
                    Kind::Action(a @ (model::Act::SpaceGo(_) | model::Act::SpaceReady(_) | model::Act::SpaceNew | model::Act::SpaceName | model::Act::SpaceDelete | model::Act::SpaceApp | model::Act::SpaceAppRemove(_) | model::Act::SpaceOpens)) => return self.space(*a),
                    Kind::Action(model::Act::ShowGuide(i)) => {
                        if let Some(g) = aether_shell_core::guide::ALL.get(*i) {
                            aether_shell_core::guide::show(self.h, g.id);
                        }
                        return;
                    }
                    Kind::Keys => {
                        // The next keys pressed are the shortcut (`key`). A second click gives up.
                        self.recording = if self.recording == Some(e) { None } else { Some(e) };
                        return;
                    }
                    Kind::HotspotCard | Kind::AccountHero => Ok(None),
                    Kind::Action(a) => {
                        let act = if opt == Some(CANCEL) { cancel_of(*a).unwrap_or(*a) } else { *a };
                        let said = model::run_action(act);
                        if matches!(
                            act,
                            model::Act::ChooseWallpaper
                                | model::Act::ChooseSlideshowFolder
                                | model::Act::ChooseLiveVideo
                                | model::Act::NextBackground
                                | model::Act::NextVideo
                        ) {
                            bg_refresh = Some(true);
                        }
                        let ok = !said.starts_with("Could not ")
                            && !said.starts_with("Windows Security blocks")
                            && !said.contains("did not open")
                            && !said.starts_with("Windows could not ")
                            && !said.starts_with("Switch background to ")
                            && !said.starts_with("Turn on the AetherRS desktop");
                        Err((said, ok))
                    }
                }
            }
        };
        if let Some(forget_thumbs) = bg_refresh {
            self.refresh_background(forget_thumbs);
        }
        match res {
            Ok(Some(s)) => self.changed_from(Some(target_page_id), &s),
            Ok(None) => {}
            Err((s, ok)) => {
                self.store.clear_cache();
                if ok && bg_refresh.is_none() && (target_page_id == "background" || self.search_has_page("background")) {
                    self.refresh_background(false);
                }
                let dark = want_dark(&self.store);
                if dark != self.dark {
                    self.dark = dark;
                    self.pal = palette(dark);
                    apply_frame(self.h, dark, &self.pal);
                }
                self.shell_ok = model::shell_running();
                if matches!(self.item(p, i).kind, Kind::SmartPreset | Kind::SmartModule(ModuleId::Shell)) {
                    self.rebuild();
                } else if self.arranged() != self.entries {
                    self.rebuild_keep_scroll();
                }
                self.set_status(s, ok);
            }
        }
        if was_on.is_some() && self.switch_on(p, i) != was_on {
            self.kick_anim();
        }
    }

    /// State of the row's On/Off switch, if it has one.
    pub(super) fn switch_on(&self, p: usize, i: usize) -> Option<bool> {
        let it = self.item(p, i);
        match &it.kind {
            Kind::Toggle { .. } | Kind::ListMember { .. } => Some(self.store.toggle(it)),
            Kind::LiveToggle(sw) => Some(model::live_switch_state(*sw)),
            Kind::SmartModule(m) => Some(model::module_state(&self.store, *m).0),
            _ => None,
        }
    }

    /// Turning AetherRS off, and actions that remove something, need a second click within 4 seconds.
    pub(super) fn confirmed(&mut self, e: usize, p: usize, i: usize, opt: Option<usize>) -> bool {
        let (key, msg) = match &self.item(p, i).kind {
            Kind::Action(a) if needs_confirm(*a) => ((e, 0), "Click again to confirm"),
            Kind::SmartPreset => {
                let cur = model::smart_preset_state(&self.store);
                let next = opt.unwrap_or((cur + 1) % MODE_CARDS.len());
                if next != 3 || cur == 3 {
                    self.arm = None;
                    return true;
                }
                ((e, 3), "Click again to turn AetherRS off")
            }
            Kind::SmartModule(ModuleId::Shell) if !matches!(opt, Some(0 | 1 | 100)) && self.switch_on(p, i) == Some(true) => {
                ((e, 101), "Click again to turn the AetherRS desktop off")
            }
            _ => {
                self.arm = None;
                return true;
            }
        };
        if self.arm.take() == Some(key) {
            return true;
        }
        self.arm = Some(key);
        self.set_status(msg.into(), false);
        // SAFETY: timer owned by this window.
        unsafe {
            let _ = SetTimer(Some(self.h), T_ARM, 4000, None);
        }
        false
    }

    /// Reset the page to defaults: the first click asks for confirmation, the second click (<= 4 s) runs it.
    pub(super) fn reset(&mut self) {
        let pg = &self.pages[self.page];
        let title = pg.title;
        let custom = pg.items.iter().filter(|it| self.store.is_custom(it)).count();
        if custom == 0 {
            self.reset_armed = false;
            self.set_status(format!("{title} is already set to defaults"), true);
            return;
        }
        if !self.reset_armed {
            self.reset_armed = true;
            // SAFETY: timer owned by this window.
            unsafe {
                let _ = SetTimer(Some(self.h), T_ARM, 4000, None);
            }
            return;
        }
        self.reset_armed = false;
        let n = self.store.reset_page(&self.pages[self.page]);
        if self.pages[self.page].id == "apps" {
            aether_shell_core::programs::apps::sync();
        }
        self.changed(&format!("{title} was reset ({n} changed)"));
    }

    pub(super) fn step_choice(&mut self, e: usize, delta: i32) {
        if self.entries.get(e) == Some(&Entry::Steps) {
            return self.step_to(if delta < 0 { STEP_BACK } else { STEP_NEXT });
        }
        let Some(Entry::Row(p, i)) = self.entries.get(e).cloned() else { return };
        match &self.item(p, i).kind {
            Kind::Choice { opts, .. } => {
                if opts.is_empty() { return; }
                let n = opts.len() as i32;
                let cur = self.store.choice(self.item(p, i)) as i32;
                let next = aether_core::clamp_i32_safe(cur + delta, 0, n - 1) as usize;
                self.activate(e, Some(next));
            }
            Kind::LiveChoice { id, opts } => {
                if opts.is_empty() { return; }
                let n = opts.len() as i32;
                let cur = model::live_choice_state(*id) as i32;
                let next = aether_core::clamp_i32_safe(cur + delta, 0, n - 1) as usize;
                self.activate(e, Some(next));
            }
            Kind::SmartModule(m) => {
                let (_, mode) = model::module_state(&self.store, *m);
                let next = aether_core::clamp_i32_safe(mode.as_index() as i32 + delta, 0, 1) as usize;
                self.activate(e, Some(next));
            }
            Kind::SmartPreset => {
                if MODE_CARDS.is_empty() { return; }
                let cur = model::smart_preset_state(&self.store) as i32;
                let next = aether_core::clamp_i32_safe(cur + delta, 0, (MODE_CARDS.len() - 1) as i32) as usize;
                self.activate(e, Some(next));
            }
            Kind::Slider { min, max, .. } => {
                let cur = self.store.slider(self.item(p, i));
                let next = aether_core::clamp_i32_safe(cur + delta * 5, *min, *max) as usize;
                self.activate(e, Some(next));
            }
            _ => {}
        }
    }

    pub(super) fn commit_num_edit(&mut self) {
        let Some((e, raw)) = self.num_edit.take() else { return };
        let Some(&Entry::Row(p, i)) = self.entries.get(e) else { return };
        let Kind::Slider { min, max, unit, .. } = self.item(p, i).kind else { return };
        let title = self.item(p, i).title;
        match raw.trim().parse::<i32>() {
            Ok(v) => {
                let clamped = v.clamp(min, max);
                self.activate(e, Some(clamped as usize));
                if clamped != v {
                    self.set_status(format!("{title} clamped to valid range ({min}–{max}{unit}): {clamped}{unit}"), true);
                }
            }
            Err(_) => {
                self.set_status(format!("Invalid number for {title} (expected {min}–{max}{unit})"), false);
            }
        }
    }

    pub(super) fn preview_slider_x(&mut self, e: usize, l: f32, r: f32, x: f32) {
        let Some(&Entry::Row(p, i)) = self.entries.get(e) else { return };
        let Kind::Slider { min, max, .. } = self.item(p, i).kind else { return };
        let t = ((x - l) / (r - l).max(1.0)).clamp(0.0, 1.0);
        let val = (min as f32 + t * (max - min) as f32).round() as i32;
        self.drag_val = Some((e, val.clamp(min, max)));
    }

    pub(super) fn commit_slider_drag(&mut self) {
        if let Some((e, val)) = self.drag_val.take() {
            self.activate(e, Some(val as usize));
        }
    }

    pub(super) fn wheel_slider(&mut self, e: usize, dir: i32, shift: bool) -> bool {
        let Some(&Entry::Row(p, i)) = self.entries.get(e) else { return false };
        let Kind::Slider { min, max, .. } = self.item(p, i).kind else { return false };
        let cur = self.store.slider(self.item(p, i));
        let span = (max - min).max(1);
        let step = if shift {
            if span >= 80 { 10 } else { 5 }
        } else if span >= 80 {
            5
        } else {
            1
        };
        let next = (cur + dir * step).clamp(min, max);
        if next != cur {
            self.activate(e, Some(next as usize));
        }
        true
    }

    pub(super) fn cur_choice(&self, it: &Item) -> usize {
        match &it.kind {
            Kind::LiveChoice { id, .. } => model::live_choice_state(*id),
            _ => self.store.choice(it),
        }
    }
}
