//! What each button does.


use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, RegisterWindowMessageW};
use windows::core::{PCWSTR, w};

use crate::aether_settings::model::backup::{export_aether_backup, import_aether_backup};
use crate::aether_settings::model::kinds::Act;
use crate::aether_settings::model::modules::{gov_apply_now, gov_restore_now};
use crate::aether_settings::model::report::export_diag_report;
use crate::updates::aetherrs::check_aether_updates;
use crate::aether_settings::model::store::{install_dir, notify_shell, shell_window, Store};
use crate::aether_settings::model::sys_actions::{could_not_open, launch_target, set_power_plan};
use crate::os::open;
use crate::aether_settings::model::win_bg::{advance_background_now, pick_and_set_slideshow_folder};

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
        Act::ClearStartHabits => {
            for value in ["StartHabits", "StartUsed"] {
                crate::reg::delete_value(crate::reg::OUR_KEY, value);
            }
            "Start has forgotten what you opened".into()
        }
        Act::OpenInstallFolder => {
            open(&dir.to_string_lossy());
            "Install folder opened".into()
        }
        Act::SwitchToWindows => {
            if aether_shell_core::takeover::to_windows::possible() {
                aether_shell_core::takeover::to_windows::ask();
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
        Act::DefaultAppsResetOverrides => crate::aether_settings::model::default_apps::clear_aether_overrides(),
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
            aether_shell_core::programs::apps::sync();
            let app = aether_shell_core::programs::apps::APPS.iter().copied().find(|a| a.key == key).unwrap_or(&aether_shell_core::programs::apps::PHOTOS);
            let uri = aether_shell_core::programs::apps::default_apps_uri(app);
            if !aether_shell_core::links::shell_ipc::ask_shell_open(&uri) {
                open(&uri);
            }
            "Default apps opened".into()
        }
        Act::OpenWindowsSettings => {
            // In full shell mode only the shell can open the Settings app (through its UWP host).
            if !aether_shell_core::links::shell_ipc::ask_shell_open("ms-settings:") {
                open("ms-settings:");
            }
            "Windows Settings opened".into()
        }
        Act::GameBarAction => {
            if aether_shell_core::programs::gamebar::is_repairing() {
                return "Registering Game Bar for this account\u{2026}".into();
            }
            match aether_shell_core::programs::gamebar::detect() {
                aether_shell_core::programs::gamebar::Status::Installed(_) => {
                    if !aether_shell_core::programs::gamebar::is_enabled() {
                        if aether_shell_core::programs::gamebar::set_enabled(true) {
                            return "Xbox Game Bar enabled — press Win+G".into();
                        }
                        return "Could not enable Xbox Game Bar in Windows settings".into();
                    }
                    match aether_shell_core::programs::gamebar::launch_overlay() {
                        Ok(()) => "Opening Xbox Game Bar".into(),
                        Err(e) => {
                            if !aether_shell_core::links::shell_ipc::ask_shell_open("ms-gamebar:") {
                                open("ms-gamebar:");
                            }
                            e
                        }
                    }
                }
                aether_shell_core::programs::gamebar::Status::NeedsRegistration(manifest) => {
                    aether_shell_core::programs::gamebar::start_repair(manifest);
                    "Registering Game Bar for this account\u{2026}".into()
                }
                aether_shell_core::programs::gamebar::Status::NotInstalled => {
                    if !aether_shell_core::links::shell_ipc::ask_shell_open(aether_shell_core::programs::gamebar::STORE_URI) {
                        open(aether_shell_core::programs::gamebar::STORE_URI);
                    }
                    "Opened Microsoft Store for Xbox Game Bar".into()
                }
            }
        }
        Act::GameBarToggle => {
            let now = aether_shell_core::programs::gamebar::is_enabled();
            if aether_shell_core::programs::gamebar::set_enabled(!now) {
                if !now {
                    "Xbox Game Bar enabled".into()
                } else {
                    "Xbox Game Bar disabled".into()
                }
            } else {
                "Could not update Xbox Game Bar setting".into()
            }
        }
        Act::PrinterServerProps => match aether_shell_core::devices::printers::open_print_server_properties() {
            Ok(()) => "Opened Print Server Properties".into(),
            Err(e) => e,
        },
        Act::OpenPage(_) | Act::Tell => String::new(),
        Act::LaunchTarget(target) => launch_target(target),
        Act::SetPowerPlan(plan) => set_power_plan(plan),
        Act::InstalledCheck => {
            crate::updates::installed::look();
            String::new()
        }
        Act::Uninstall(_) => String::new(), // asked for in ui.rs, which has the window
        Act::GovApplyNow => gov_apply_now(&dir),
        Act::GovRestore => gov_restore_now(&dir),
        Act::CheckUpdates => check_aether_updates(),
        Act::UpdWindowsCheck if crate::updates::state::with(|s| s.win_step.is_some()) => {
            let on = crate::updates::state::with(|s| !s.win_paused);
            crate::updates::system::pause_windows(on);
            if on { "Pausing Windows updates".into() } else { "Windows updates continue".into() }
        }
        Act::UpdAppsCheck if crate::updates::state::with(|s| s.busy()) => {
            crate::updates::programs::pause_apps(&crate::updates::state::with(|s| s.pausable()));
            "Pausing app updates".into()
        }
        Act::UpdWindowsCheck => {
            crate::updates::system::check_windows();
            "Asking Windows Update".into()
        }
        Act::UpdWindowsInstall => {
            // SAFETY: finds our own window; it receives the progress.
            let h = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow() };
            crate::updates::system::install_windows(h);
            "Installing Windows updates".into()
        }
        Act::UpdRestart => {
            if aether_shell_core::devices::printers::has_active_print_jobs() {
                "A print job is in progress — wait until printing finishes before restarting".into()
            } else if crate::updates::pending::shut_down(true) {
                "Restarting".into()
            } else {
                "Windows couldn't restart the PC. Use Start > Power.".into()
            }
        }
        Act::UpdInfo => String::new(),
        Act::UpdAppsCheck => {
            crate::updates::programs::check_apps();
            "Checking your apps".into()
        }
        Act::UpdAppsAll => {
            let ids = crate::updates::state::with(|s| s.open_ids());
            crate::updates::programs::update_apps(ids);
            "Updating your apps".into()
        }
        Act::UpdApp(i) => {
            let Some(a) = crate::updates::state::with(|s| s.app_list.get(i).cloned()) else { return String::new() };
            if crate::updates::state::with(|s| s.can_pause(&a.id)) {
                crate::updates::programs::pause_apps(&[a.id]);
                return format!("Pausing {}", a.name);
            }
            if crate::updates::state::with(|s| s.can_close(&a.id)) {
                crate::updates::programs::close_and_retry(a.id);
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
                    crate::updates::programs::close_and_retry(a.id);
                    return format!("Closing {} to update\u{2026}", a.name);
                } else if ans != IDNO {
                    crate::log::log(&format!("app update: user deferred update for running app {}", a.id));
                    return format!("Update deferred for {}", a.name);
                }
            }
            crate::log::log(&format!("app update: starting update for {} ({} -> {})", a.id, a.from, a.to));
            crate::updates::programs::update_apps(vec![a.id]);
            format!("Updating {}", a.name)
        }
        Act::GetApp(i) => {
            let Some((id, name)) = crate::updates::bundle::at(i) else { return String::new() };
            if crate::updates::state::with(|s| s.can_pause(&id)) {
                crate::updates::programs::pause_apps(&[id]);
                return format!("Pausing {name}");
            }
            crate::updates::bundle::get(&[i]);
            format!("Installing: {name}")
        }
        Act::GetCancel(i) => {
            let Some((id, name)) = crate::updates::bundle::at(i) else { return String::new() };
            crate::updates::programs::cancel_apps(&[id]);
            format!("Cancelled: {name}")
        }
        Act::ShowGuide(_) | Act::OldApps | Act::SpaceGo(_) | Act::SpaceReady(_) | Act::SpaceNew | Act::SpaceName | Act::SpaceDelete | Act::SpaceApp | Act::SpaceAppRemove(_) | Act::SpaceOpens => String::new(), // the window does it
        Act::UpdCancel(i) => {
            let Some(a) = crate::updates::state::with(|s| s.app_list.get(i).cloned()) else { return String::new() };
            crate::updates::programs::cancel_apps(&[a.id]);
            format!("Cancelled: {}", a.name)
        }
        Act::UpdCancelAll => {
            crate::updates::programs::cancel_apps(&crate::updates::state::with(|s| s.pausable()));
            "App updates cancelled".into()
        }
        Act::ThemeFolder => {
            let _ = std::fs::create_dir_all(crate::aether_settings::model::themes::folder());
            open(&crate::aether_settings::model::themes::folder().to_string_lossy());
            "Opened the themes folder".into()
        }
        Act::HistoryUndo(_) | Act::CostStart | Act::CrashCopy | Act::CrashShow | Act::CrashSend | Act::CrashClear | Act::KeyApp(_) | Act::RuleRemove(_) | Act::WindowsAppRemove(_) | Act::NeverSlowAdd | Act::NeverSlowRemove(_) | Act::AccentPick | Act::NotchAccent | Act::NotchColor | Act::AddPrinterScan | Act::AddPrinterIp | Act::TaskMgrIfeo | Act::ToggleWinWidgets | Act::PrinterVendorApps | Act::PickDefaultTerminal | Act::AddCustomTerminal | Act::RemoveCustomTerminal => String::new(), // also the window's work
        Act::PerfMetric(kind) => {
            let launch_app = |exe_name: &str, arg: Option<&str>, ok_msg: &str| {
                let exe = dir.join(exe_name);
                if exe.is_file() {
                    if !aether_core::proc::run(None, &exe, arg.as_slice()) {
                        return could_not_open(exe_name);
                    }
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
        Act::StorageNextDrive => crate::aether_settings::model::storage::next_drive(),
        Act::StorageScan => {
            crate::aether_settings::model::storage::scan_async();
            "Scanning storage and cleanup categories\u{2026}".into()
        }
        Act::StorageToggle(id) => match crate::aether_settings::model::storage::toggle_category(id) {
            Some((name, true)) => format!("{name}: selected for cleanup"),
            Some((name, false)) => format!("{name}: skipped"),
            None => "Scan storage first to inspect this category".into(),
        },
        Act::StorageOverview(0) => {
            crate::aether_settings::model::storage::scan_async();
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
            crate::about_info::refresh_async(true);
            crate::aether_settings::model::net_info::refresh_async(true);
            "Refreshed device specifications".into()
        }
        Act::EthToggleProfile => {
            let cur = crate::aether_settings::model::net_info::snapshot().ethernet_private_profile;
            crate::aether_settings::model::net_info::set_active_profile_private(!cur)
        }
        Act::EthCopyProps => {
            let s = crate::aether_settings::model::net_info::snapshot();
            let txt = crate::aether_settings::model::net_info::ethernet_properties_copy(&s);
            if crate::about_info::copy_to_clipboard(&txt) {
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
            use crate::aether_settings::model::win_parity as wp;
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
                            if !fm.exists() || !aether_core::proc::run(None, &fm, &[&dir]) {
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
                            if !fm.exists() || !aether_core::proc::run(None, &fm, &[&dir]) {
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
                            if !aether_core::proc::run(None, &store, &aether_core::proc::PLAIN) {
                                return could_not_open("aetherstore.exe");
                            }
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
                            ("barzoom_lift", "0"),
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
                crate::aether_settings::model::net_info::refresh_async(true);
                "Refreshing Wi-Fi status\u{2026}".into()
            }
            1 | 8 => {
                crate::aether_settings::model::net_info::refresh_async(true);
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
            5 => crate::aether_settings::model::net_info::run_wifi_diagnostics(),
            6 => {
                let s = crate::aether_settings::model::net_info::snapshot();
                let txt = crate::aether_settings::model::net_info::quick_copy_summary(&s);
                if crate::about_info::copy_to_clipboard(&txt) {
                    "Copied network details to clipboard".into()
                } else {
                    "Could not copy network details to clipboard".into()
                }
            }
            7 => {
                let act = crate::aether_settings::model::privacy_activity::query_active_media();
                crate::aether_settings::model::privacy_activity::format_activity_summary(&act)
            }
            _ => {
                crate::aether_settings::model::net_info::refresh_async(true);
                "Refreshed network configuration".into()
            }
        },
        Act::HotspotQr => "QR code is shown inline on Network & internet > Mobile hotspot".into(),
        Act::ProxyToggleAuto => {
            let cur = crate::aether_settings::model::net_info::snapshot().proxy_auto_detect;
            crate::aether_settings::model::net_info::set_proxy_auto_detect(!cur)
        }
        Act::ProxyToggleManual => {
            let cur = crate::aether_settings::model::net_info::snapshot().proxy_manual_on;
            crate::aether_settings::model::net_info::set_proxy_manual(!cur, None, None)
        }
        Act::NotchPreview => {
            if crate::aether_settings::model::notch_editor::trigger_live_preview() {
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
            } else if aether_shell_core::media::tones::play_notification(&choice, &custom, &theme, "note", vol, false) {
                format!("Playing notification preview ({vol}%)")
            } else {
                "Notification sound is set to muted".into()
            }
        }
        Act::NotifSoundStop => {
            aether_shell_core::media::tones::stop();
            "Stopped sound preview".into()
        }
        Act::WindowsAddPrinter => match aether_shell_core::devices::printers::open_windows_add_printer() {
            Ok(()) => "Opened Windows Add Printer wizard".into(),
            Err(e) => e,
        },
        Act::OpenDevicesDrivers => {
            let exe = dir.join("aetheradmin.exe");
            if exe.is_file() {
                if !aether_core::proc::run(None, &exe, &["--page=devices"]) {
                    return could_not_open("aetheradmin.exe");
                }
                "Opened Devices & drivers".into()
            } else {
                open("devmgmt.msc");
                "Opened Device Manager".into()
            }
        }
        Act::AddMiniPaper(preset_id) => {
            let Some(preset) = aether_shell_core::devices::printers::MINI_PAPER_PRESETS.iter().find(|p| p.id == preset_id) else {
                return "Unknown paper size".into();
            };
            let target = aether_shell_core::devices::printers::default_printer_name();
            if target.is_empty() {
                return "Set a default printer first".into();
            }
            match aether_shell_core::devices::printers::add_custom_form(&target, preset.form_name, preset.width_mm, preset.height_mm) {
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
            let cfg = aether_shell_core::agenda::cal_oauth::ensure_oauth_config_file(&dir);
            if !aether_shell_core::programs::apps::edit_text(&cfg.to_string_lossy()) {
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
                let _ = aether_shell_core::agenda::cal_oauth::remove_account(&dir, None);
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
                aether_core::save::keep(&feeds, tpl);
            }
            if !aether_shell_core::programs::apps::edit_text(&feeds.to_string_lossy()) {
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
        Act::ClockSync => crate::aether_settings::model::clock::sync_now(),
        // SAFETY: a question for our own active window.
        Act::ClockSet => crate::aether_settings::model::clock::set_by_hand(unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow() }),
        Act::ShowScreens => {
            super::identify::show();
            String::new()
        }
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
                aether_core::save::keep(&ini, board.format_ini());
            }
            if !aether_shell_core::programs::apps::edit_text(&ini.to_string_lossy()) {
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
            if !aether_core::save::keep(&ini, board.format_ini()) {
                return format!("Could not write {}", ini.display());
            }
            let _ = notify_shell();
            msg.into()
        }
        Act::StartPicture => crate::aether_settings::model::start_pic::choose(),
        Act::ChooseWallpaper => crate::aether_settings::model::gallery::add(aether_shell_core::media::wall_library::Of::Pictures),
        Act::ChooseSlideshowFolder => pick_and_set_slideshow_folder(),
        Act::ChooseLiveVideo => crate::aether_settings::model::gallery::add(aether_shell_core::media::wall_library::Of::Videos),
        Act::NextVideo => match aether_shell_core::media::wall_library::next_video() {
            Some(p) => {
                let _ = notify_shell();
                format!("Now: {}", p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
            }
            None => "Add more videos first".into(),
        },
        Act::ChoosePhotoFolder => {
            let store = Store::new();
            let Some(folder) = aether_core::dialogs::pick_folder("Choose the pictures for the Photos widget", &store.get("widgets", "photos").unwrap_or_default()) else {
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
            let Some(folder) = aether_core::dialogs::pick_folder("Choose where screenshots are saved", &cur) else {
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

/// True when this process can create a file in `folder` (Windows Security's Controlled folder
/// access silently refuses writes from apps it doesn't trust).
fn folder_writable(folder: &str) -> bool {
    let probe = std::path::Path::new(folder).join(".aetherrs-write-check");
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}
