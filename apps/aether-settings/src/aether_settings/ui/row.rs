//! One row: its icon, its texts, and what stands at its right.

use super::*;

/// How far the update of this row is (0..1), and whether it is paused.
fn update_part(it: &Item) -> Option<(f32, bool)> {
    use crate::updates::kinds::Step;
    use crate::updates::state::with;
    let Kind::Action(a) = it.kind else { return None };
    let of = |s: Option<&Step>| match s {
        Some(Step::Working(w)) => w.part.map(|p| (p as f32 / 1000.0, false)),
        Some(Step::Paused(p)) => p.map(|p| (p as f32 / 1000.0, true)),
        _ => None,
    };
    with(|s| match a {
        model::Act::UpdWindowsCheck => s.win_step.as_ref().and_then(|w| w.part).map(|p| (p as f32 / 1000.0, s.win_paused)),
        model::Act::UpdInfo => of(s.win_step_of(it.title)),
        model::Act::UpdApp(i) => of(s.app_list.get(i).and_then(|a| s.step(&a.id))),
        model::Act::GetApp(i) => of(crate::updates::bundle::at(i).and_then(|a| s.step(&a.0))),
        _ => None,
    })
}

/// `RRGGBB` or `R G B`.
pub(super) fn parse_color(v: &str) -> D2D1_COLOR_F {
    let dec: Vec<u8> = v.split(' ').filter_map(|x| x.parse().ok()).collect();
    if let [r, g, b] = dec[..] {
        return rgb(r, g, b);
    }
    let n = u32::from_str_radix(v, 16).unwrap_or(0);
    rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}

impl App {
    pub(super) fn row_icon(&self, it: &Item, x: f32, cy: f32, enabled: bool) {
        let exe = match it.kind {
            Kind::SmartModule(ModuleId::Shell) => Some("aethershell.exe"),
            Kind::SmartModule(ModuleId::Files) => Some("aetherfiles.exe"),
            Kind::SmartModule(ModuleId::App(a)) => Some(a.aether_exe()),
            Kind::Toggle { .. } if it.sec == "apps" && it.key == "calendar" => Some("aethercalendar.exe"),
            Kind::Toggle { .. } if it.sec == "apps" && it.key == "tools" => Some("aethertools.exe"),
            _ => None,
        };
        if let (Some(exe), Some(cv)) = (exe, &self.cv) {
            let h = self.app_icon(exe, 26.0);
            if !h.0.is_null() {
                cv.icon(h, x, cy - 13.0, 26.0, if enabled { 1.0 } else { 0.45 });
                return;
            }
        }
        // The app's own icon, once it was read.
        if let (Kind::Action(model::Act::UpdApp(_) | model::Act::GetApp(_) | model::Act::Uninstall(_)), Some(cv)) = (&it.kind, &self.cv) {
            if let Some(h) = crate::updates::installed::icon(it.title) {
                cv.icon(h, x - 1.0, cy - 14.0, 28.0, if enabled { 1.0 } else { 0.45 });
                return;
            }
        }
        let glyph = match (it.icon, &it.kind) {
            ('\0', Kind::SmartModule(_)) => '\u{E71D}',
            ('\0', Kind::ListMember { .. }) => '\u{E7E8}',
            ('\0', _) => '\u{E713}',
            (c, _) => c,
        };
        let c = if enabled { self.pal.text } else { self.pal.faint };
        self.text(&glyph.to_string(), &self.fonts.icon, rf(x, cy - 13.0, x + 26.0, cy + 13.0), c);
    }

    pub(super) fn draw_row(&self, e: usize, pi: usize, ii: usize, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let it = self.item(pi, ii);
        if matches!(it.kind, Kind::SmartPreset) {
            return self.draw_mode_cards(e, x0, x1, y);
        }
        if matches!(it.kind, Kind::HotspotCard) {
            return self.draw_hotspot_card(e, x0, x1, y);
        }
        if matches!(it.kind, Kind::AccountHero) {
            return self.draw_account_hero(e, x0, x1, y);
        }
        if nearby::in_list(&it.kind) && self.near_page() {
            return self.draw_near(e, &it.kind, x0, x1, y);
        }
        let rh = self.heights[e];
        let enabled = self.store.req_ok(it);
        let hot = enabled && matches!(self.hot, Some(Hit::Row(j)) | Some(Hit::Opt(j, _)) | Some(Hit::Drop(j)) if j == e);
        let warm = self.ease((ROW, e, 0), f32::from(hot && row_clickable(it)), 18.0);
        self.fill(rf(x0 + 4.0, y + 4.0, x1 - 4.0, y + rh - 4.0), 10.0, alpha(p.hover, warm));
        if self.guide_target_entry() == Some(e) {
            self.fill(rf(x0 + 3.0, y + 3.0, x1 - 3.0, y + rh - 3.0), 10.0, alpha(p.accent, if self.dark { 0.14 } else { 0.09 }));
            self.stroke(rf(x0 + 3.0, y + 3.0, x1 - 3.0, y + rh - 3.0), 10.0, p.accent, 2.0);
        } else if self.kb_focus && self.focus == Some(e) {
            self.stroke(rf(x0 + 3.0, y + 3.0, x1 - 3.0, y + rh - 3.0), 8.0, p.accent, 2.0);
        }
        self.push_hit(Hit::Row(e), rf(x0, y, x1, y + rh));

        let gallery = matches!(it.kind, Kind::Gallery | Kind::Videos);
        let tiles = it.look == Look::SwitchTiles || gallery;
        let cy = y + if tiles { ROW_H * 0.5 } else { rh * 0.5 };
        let right = x1 - 18.0;
        let look = if let Kind::Action(model::Act::ApplyTheme(i)) = it.kind { Some(i) } else { None };
        match look {
            Some(i) => self.draw_look(i, x0 + 14.0, y + (rh - LOOK_W * 9.0 / 16.0) * 0.5),
            None => self.row_icon(it, x0 + 16.0, cy, enabled),
        }

        // The control is drawn first so the text knows how much room is left.
        let left = if tiles { right } else { self.draw_control(e, it, right, cy, enabled, hot) };
        let tx0 = x0 + if look.is_some() { LOOK_W + 32.0 } else { 58.0 };
        let tw = (left - 16.0 - tx0).max(60.0);
        let (tc, dc) = if enabled { (p.text, p.sub) } else { (p.faint, p.faint) };
        let desc = if enabled { self.row_desc(it) } else { self.req_reason(it) };
        let (d1, d2) = self.wrap2(&desc, &self.fonts.small, tw);
        let bar = if d2.is_none() { update_part(it) } else { None };
        let ty = cy - if d2.is_some() { 28.0 } else if bar.is_some() { 25.0 } else if d1.is_empty() { 11.0 } else { 20.0 };
        // Names of apps and Windows updates stay as they are.
        let name = matches!(it.kind, Kind::Action(model::Act::UpdApp(_) | model::Act::GetApp(_) | model::Act::SpaceGo(_) | model::Act::SpaceAppRemove(_) | model::Act::UpdInfo | model::Act::Uninstall(_))).then(crate::lang::raw);
        self.text(it.title, &self.fonts.group, rf(tx0, ty, tx0 + tw, ty + 21.0), tc);
        drop(name);
        if enabled && self.store.is_custom(it) {
            // "Changed from default" marker.
            let w = self.text_w(it.title, &self.fonts.group);
            if w + 14.0 < tw {
                self.circle(tx0 + w + 9.0, ty + 11.0, 2.5, p.accent);
            }
        }
        if let Some(look) = look.and_then(model::look) {
            // How much it asks of the PC, beside its name.
            let (word, c) = match look.weight {
                0 => ("Light on the PC", rgb(46, 176, 110)),
                1 => ("Medium", p.sub),
                _ => ("Heavy on the PC", rgb(224, 138, 40)),
            };
            let l = tx0 + self.text_w(it.title, &self.fonts.group) + 12.0;
            let w = self.text_w(word, &self.fonts.small) + 16.0;
            if l + w < tx0 + tw {
                self.fill(rf(l, ty + 2.0, l + w, ty + 20.0), 9.0, alpha(c, 0.16));
                self.text(word, &self.fonts.small, rf(l + 8.0, ty + 2.0, l + w, ty + 20.0), c);
            }
        }
        self.text(&d1, &self.fonts.small, rf(tx0, ty + 21.0, tx0 + tw, ty + 38.0), dc);
        if let Some(d2) = d2 {
            self.text(&d2, &self.fonts.small, rf(tx0, ty + 37.0, tx0 + tw, ty + 54.0), dc);
        }
        if let Some((part, paused)) = bar {
            // The bar glides from one report to the next.
            let part = self.ease_from((BAR, e, 0), 0.0, part, 7.0);
            let (l, r, t) = (tx0, tx0 + tw - 8.0, ty + 43.0);
            self.fill(rf(l, t, r, t + 4.0), 2.0, p.track);
            let done = rf(l, t, l + ((r - l) * part).max(4.0), t + 4.0);
            let live = self.ease((BAR, e, 1), f32::from(!paused), 8.0);
            self.fill(done, 2.0, alpha(p.faint, 1.0 - live));
            self.glow(done, 2.0, live);
        }
        if gallery {
            self.draw_gallery(e, &it.kind, tx0, right, y + ROW_H);
        } else if tiles {
            self.draw_tiles(e, it, tx0, right, y + ROW_H, enabled);
        }
    }

    /// Row description; a few rows show their live value instead.
    pub(super) fn row_desc(&self, it: &Item) -> String {
        match it.kind {
            Kind::Place { .. } if self.store.get(it.sec, it.key).is_some_and(|v| v.trim() == aether_shell_core::places::AUTO) => {
                match aether_shell_core::places::last() {
                    Some((p, aether_shell_core::places::From::Position)) => format!("{} \u{2014} from Windows Location", p.name),
                    Some((p, aether_shell_core::places::From::TimeZone)) => {
                        if aether_shell_core::places::location_consent_off() {
                            format!("Estimated from time zone ({}) \u{2014} Windows Location is off in Privacy. Turn it on or pick your city.", p.name)
                        } else {
                            format!("Estimated from time zone ({}) \u{2014} Windows gave no position. Pick your city or enable Location.", p.name)
                        }
                    }
                    None => "Looking for where you are\u{2026}".into(),
                }
            }
            Kind::Action(model::Act::ChooseScreenshotFolder) => {
                crate::snip::screenshot_dir(&self.store.get("capture", "folder").unwrap_or_default())
            }
            Kind::Action(model::Act::KeyApp(n)) => {
                let p = self.store.get("keys", &format!("app{n}path")).unwrap_or_default();
                p.rsplit('\\').next().filter(|n| !n.is_empty()).map_or_else(|| it.desc.to_string(), str::to_string)
            }
            Kind::Action(model::Act::LaunchTarget("ms-settings:display")) => model::display_text(),
            Kind::Action(model::Act::LaunchTarget("ms-settings:batterysaver-usagedetails")) => aether_shell_core::devices::battery::health().map(|h| h.text()).unwrap_or_default(),
            Kind::LiveChoice { id: model::LiveChoiceId::PowerPlan, .. } => {
                model::battery_text().map_or_else(|| it.desc.to_string(), |b| format!("Battery: {b}"))
            }
            Kind::Toggle { .. } if it.sec == "livewall" && it.key == "on" => self.live_note.unwrap_or(it.desc).to_string(),
            Kind::LiveToggle(sw) if model::locked(sw) => "Your organization or this PC's administrator decides this".to_string(),
            Kind::Action(model::Act::UpdWindowsCheck) => {
                let restart = crate::updates::pending::ready();
                crate::updates::state::with(|s| crate::updates::texts::win_text(s, restart))
            }
            Kind::Action(model::Act::UpdInfo) => crate::updates::state::with(|s| crate::updates::texts::win_item_text(s, it.title, it.desc)),
            Kind::Action(model::Act::UpdAppsCheck) => crate::updates::state::with(|s| crate::updates::texts::apps_text(s)),
            Kind::Action(model::Act::UpdApp(i)) => {
                crate::updates::state::with(|s| s.app_list.get(i).map(|a| crate::updates::texts::app_text(s, a)).unwrap_or_default())
            }
            Kind::Action(model::Act::GetApp(i)) => crate::updates::bundle::text(i),
            Kind::Action(model::Act::GameBarAction) => {
                if aether_shell_core::programs::gamebar::is_repairing() {
                    "Registering Game Bar for this account\u{2026}".into()
                } else {
                    match aether_shell_core::programs::gamebar::cached() {
                        aether_shell_core::programs::gamebar::Status::Installed(_) if aether_shell_core::programs::gamebar::is_enabled() => {
                            "Ready \u{2014} press Win+G to open the overlay".into()
                        }
                        aether_shell_core::programs::gamebar::Status::Installed(_) => {
                            "Installed, currently disabled \u{2014} click Enable to turn on Win+G".into()
                        }
                        aether_shell_core::programs::gamebar::Status::NeedsRegistration(_) => {
                            "Installed on this PC, but not registered for this account".into()
                        }
                        aether_shell_core::programs::gamebar::Status::NotInstalled => "Not installed \u{2014} get it from Microsoft Store".into(),
                    }
                }
            }
            Kind::Action(model::Act::GameBarToggle) => {
                if aether_shell_core::programs::gamebar::is_enabled() {
                    "Enabled \u{2014} Win+G and Game Bar capture are allowed".into()
                } else {
                    "Disabled \u{2014} Game Bar is turned off in Windows settings".into()
                }
            }
            Kind::Action(model::Act::ToggleWinWidgets) => match crate::win_widgets_policy::state() {
                crate::win_widgets_policy::PolicyState::WindowsOn => {
                    "On \u{2014} Windows' own Widgets panel is allowed".into()
                }
                crate::win_widgets_policy::PolicyState::TurnedOffByAether => {
                    "Off \u{2014} Turned off by AetherRS policy (all accounts)".into()
                }
                crate::win_widgets_policy::PolicyState::ManagedByOrg(_) => {
                    "Managed by your administrator or organization (not modified by AetherRS)".into()
                }
            },
            Kind::Action(model::Act::CheckUpdates) => {
                format!("{} \u{00B7} {}", crate::version::display_full(), crate::lang::tr("Check for a newer release on GitHub"))
            }
            Kind::Action(model::Act::PerfMetric(k)) => match model::perf_stats::snapshot() {
                Some(s) => match k {
                    0 => s.cpu_text,
                    1 => s.ram_text,
                    2 => s.gpu_text,
                    3 => s.disk_text,
                    4 => s.procs_text,
                    5 => s.startup_text,
                    6 => s.aether_text,
                    _ => it.desc.to_string(),
                },
                None => {
                    model::perf_stats::refresh_async();
                    it.desc.to_string()
                }
            },
            Kind::Action(model::Act::NetInfo(k)) => {
                let s = model::net_info::snapshot();
                match k {
                    0 => s.wifi_summary,
                    1 => format!("{} \u{00B7} {}", s.ethernet_summary, s.ethernet_details),
                    2 => match s.flight_mode {
                        Some(true) => "On \u{2014} Wireless radios disabled (click to manage in Windows Settings)".into(),
                        Some(false) => "Off \u{2014} Normal wireless operation (click to toggle in Windows Settings)".into(),
                        None => "Status unavailable on this PC (click to open Windows Flight Mode)".into(),
                    },
                    3 => {
                        if s.dialup_profiles.is_empty() {
                            "No dial-up connections configured (click to open Dial-up)".into()
                        } else {
                            format!("{} profile(s): {}", s.dialup_profiles.len(), s.dialup_profiles.join(", "))
                        }
                    }
                    5 => it.desc.to_string(),
                    6 => format!("{} \u{00B7} {}", s.wifi_summary, s.ethernet_summary),
                    7 => {
                        let a = model::privacy_activity::query_active_media();
                        model::privacy_activity::format_activity_summary(&a)
                    }
                    8 => {
                        let mut p = Vec::new();
                        if !s.ethernet_desc.is_empty() { p.push(s.ethernet_desc); }
                        if !s.ethernet_ipv4.is_empty() { p.push(format!("IPv4 {}", s.ethernet_ipv4)); }
                        if !s.ethernet_gateway.is_empty() { p.push(format!("GW {}", s.ethernet_gateway)); }
                        if !s.ethernet_dns.is_empty() { p.push(format!("DNS {}", s.ethernet_dns)); }
                        if !s.ethernet_mac.is_empty() { p.push(format!("MAC {}", s.ethernet_mac)); }
                        if p.is_empty() { "No active Ethernet adapter properties".into() } else { p.join(" · ") }
                    }
                    _ => model::net_info::proxy_summary(&s),
                }
            }
            Kind::Action(model::Act::EthToggleProfile) => {
                if model::net_info::snapshot().ethernet_private_profile {
                    "Private network (discoverable on trusted LAN) · Click to switch to Public".into()
                } else {
                    "Public network (recommended, hidden from other devices) · Click to switch to Private".into()
                }
            }
            Kind::Action(model::Act::EthEditIp) => {
                let s = model::net_info::snapshot();
                if s.ethernet_dhcp {
                    format!("Automatic (DHCP){}", if s.ethernet_ipv4.is_empty() { String::new() } else { format!(" · {}", s.ethernet_ipv4) })
                } else {
                    format!("Manual · {}", s.ethernet_ipv4)
                }
            }
            Kind::Action(model::Act::EthEditDns) => {
                let s = model::net_info::snapshot();
                if s.ethernet_dns.is_empty() {
                    "Automatic (DHCP) · Click to configure custom DNS".into()
                } else {
                    format!("Current DNS: {} · Click to edit", s.ethernet_dns)
                }
            }
            Kind::Action(model::Act::Parity(key)) => {
                use model::win_parity as wp;
                if let Some(cap) = key.strip_prefix("cap:") {
                    if wp::consent_allowed(cap) { "Allowed · Click to deny".into() } else { "Denied · Click to allow".into() }
                } else {
                    match key {
                        "defender" => wp::defender_summary(),
                        "account_info" => {
                            let a = wp::query_account();
                            format!("{} · {} · {}", a.username, a.computer, if a.is_admin { "Administrator" } else { "Standard user" })
                        }
                        "dynamic_lock" => if wp::query_account().dynamic_lock { "On".into() } else { "Off".into() },
                        "game_mode" => if wp::game_mode_on() { "On — PC optimised for play".into() } else { "Off".into() },
                        "game_bar" => if wp::game_bar_on() { "On".into() } else { "Off".into() },
                        "captures" => wp::captures_folder_summary(),
                        "hags" => wp::hags_status().into(),
                        "autoplay" => if wp::autoplay_on() { "On".into() } else { "Off".into() },
                        "usb_notify" => if wp::usb_notify_on() { "On".into() } else { "Off".into() },
                        "ad_id" => if wp::advertising_id_on() { "On".into() } else { "Off".into() },
                        "track_apps" => if wp::track_app_launches_on() { "On".into() } else { "Off".into() },
                        "text_scale" => format!("{}% · Click to cycle", wp::text_scale_pct()),
                        "scrollbars" => if wp::always_show_scrollbars_on() { "On".into() } else { "Off".into() },
                        "mono_audio" => if wp::mono_audio_on() { "On".into() } else { "Off".into() },
                        "cursor_size" => format!("{} px · Click to cycle", wp::cursor_size_px()),
                        "wu_active_hours" => wp::wu_active_hours_summary(),
                        "wu_pause" => wp::wu_pause_summary(),
                        "wu_delivery" => wp::wu_delivery_opt_summary(),
                        _ => it.desc.to_string(),
                    }
                }
            }
            Kind::Action(model::Act::HotspotConfig) => model::net_info::hotspot_summary(),
            Kind::Action(model::Act::ProxyToggleAuto) => {
                if model::net_info::snapshot().proxy_auto_detect { "On — WPAD automatic detection enabled".into() } else { "Off".into() }
            }
            Kind::Action(model::Act::ProxySetScript) => {
                let u = model::net_info::snapshot().proxy_script;
                if u.is_empty() { "Not configured (click to set a PAC script URL)".into() } else { u }
            }
            Kind::Action(model::Act::ProxyToggleManual) => {
                let s = model::net_info::snapshot();
                if s.proxy_manual_on {
                    if s.proxy_server.is_empty() { "On (no server address set)".into() } else { format!("On — {}", s.proxy_server) }
                } else {
                    "Off".into()
                }
            }
            Kind::Action(model::Act::ProxySetBypass) => {
                let b = model::net_info::snapshot().proxy_bypass;
                if b.is_empty() { "None (click to add exceptions)".into() } else { b }
            }
            Kind::Action(model::Act::AboutField(k)) => {
                if let Some(s) = crate::about_info::snapshot() {
                    match k {
                        0 => s.card_cpu,
                        1 => s.card_ram,
                        2 => s.card_gpu,
                        3 => s.card_storage,
                        4 => s.device_name,
                        5 => s.device_id_masked,
                        6 => s.product_id_masked,
                        7 => s.system_type,
                        8 => s.pen_and_touch,
                        9 => s.win_edition,
                        10 => s.win_version,
                        11 => s.win_installed_on,
                        12 => s.win_os_build,
                        13 => s.win_experience_pack,
                        14 => s.bios_uefi,
                        15 => s.motherboard,
                        16 => s.manufacturer,
                        17 => s.system_model,
                        18 => s.disks,
                        19 => model::net_info::snapshot().adapters_short,
                        20 => s.display_adapters,
                        21 => s.display_info,
                        22 => s.directx_version,
                        23 => s.tpm_status,
                        24 => s.secure_boot,
                        _ => s.activation_status,
                    }
                } else {
                    it.desc.to_string()
                }
            }
            Kind::Action(model::Act::NotchPageReorder) => model::notch_editor::pages_summary(&self.store),
            Kind::Action(model::Act::NotifSoundPick) => {
                let p = self.store.get("shell", "notifsound_custom").unwrap_or_default();
                let trimmed = p.trim();
                if trimmed.is_empty() {
                    it.desc.to_string()
                } else {
                    let name = trimmed.rsplit('\\').next().unwrap_or(trimmed);
                    format!("Active custom file: {name}")
                }
            }
            Kind::Action(model::Act::StorageNextDrive) => model::storage::overview_drive_text(),
            Kind::Action(model::Act::StorageOverview(0)) => model::storage::buckets_summary_text(),
            Kind::Action(model::Act::StorageOverview(1)) => model::storage::apps_summary_text(),
            Kind::Action(model::Act::StorageClean) => model::storage::clean_button_text(),
            Kind::Action(model::Act::StorageToggle(id)) => model::storage::category_row_text(id),
            Kind::Action(model::Act::TaskMgrIfeo) => {
                if aether_shell_core::takeover::apps_triggers::taskmgr_ifeo_enabled() {
                    "Active — Ctrl+Shift+Esc opens AetherRS Task Manager (click to restore Windows)".into()
                } else {
                    it.desc.to_string()
                }
            }
            Kind::LiveToggle(sw) if model::quick_state(sw) == Some(model::Quick::Missing) => "Not found on this PC".to_string(),
            _ => it.desc.to_string(),
        }
    }

    /// Draw the control at the right edge. Returns its left edge.
    pub(super) fn draw_control(&self, e: usize, it: &Item, right: f32, cy: f32, enabled: bool, hot: bool) -> f32 {
        let p = self.pal;
        match &it.kind {
            Kind::Toggle { .. } | Kind::ListMember { .. } => self.draw_switch(e, self.store.toggle(it), enabled, right, cy),
            Kind::LiveToggle(sw) => self.draw_switch(e, model::live_switch_state(*sw), enabled, right, cy),
            Kind::SmartModule(m) => {
                let (on, mode) = model::module_state(&self.store, *m);
                let l = self.draw_switch(e, on, enabled, right, cy);
                if on {
                    self.draw_combo(e, MODE_LABELS[mode.as_index()], &MODE_LABELS, l - 14.0, cy, enabled)
                } else {
                    l
                }
            }
            Kind::Choice { opts, .. } | Kind::LiveChoice { opts, .. } => {
                let cur = self.cur_choice(it);
                if it.look == Look::Swatches {
                    return self.draw_swatches(e, opts, cur, right, cy, enabled);
                }
                let labels: Vec<&'static str> = opts.iter().map(|(_, l)| *l).collect();
                if uses_dropdown(it) {
                    let own = match (&it.kind, labels.get(cur)) {
                        (_, Some(l)) => l.to_string(),
                        (Kind::LiveChoice { id: model::LiveChoiceId::PowerPlan, .. }, None) => model::active_power_plan_name(),
                        (Kind::LiveChoice { id: model::LiveChoiceId::Power(v), .. }, None) => model::power_label(*v),
                        _ => "Choose".into(),
                    };
                    self.draw_combo(e, &own, &labels, right, cy, enabled)
                } else {
                    self.draw_segments(e, &labels, cur, right, cy, enabled)
                }
            }
            Kind::Zone => {
                let name = model::clock::zone_name();
                let _own = crate::lang::raw(); // Windows has it in its own language
                self.draw_combo(e, &name, &[], right, cy, enabled)
            }
            Kind::Place { def, .. } => {
                let v = self.store.get(it.sec, it.key).unwrap_or_else(|| def.to_string());
                self.draw_combo(e, &place_label(&v), &[], right, cy, enabled)
            }
            Kind::Gallery | Kind::Videos => right,
            Kind::Keys => {
                let v = self.store.get(it.sec, it.key).filter(|v| !v.trim().is_empty());
                let live = self.recording == Some(e);
                let _own = v.as_ref().filter(|_| !live).map(|_| crate::lang::raw());
                let label = if live { "Press the keys\u{2026}" } else { v.as_deref().unwrap_or("None") };
                let w = (self.text_w(label, &self.fonts.center) + 32.0).max(96.0);
                let r = rf(right - w, cy - 16.0, right, cy + 16.0);
                let hk = self.ease((ROW, e, 1), f32::from(hot || live), 18.0);
                self.fill(r, 8.0, mix(p.btn, p.btn_hot, hk));
                let bd = if live { p.accent } else { mix(p.line, alpha(p.accent, 0.45), hk) };
                self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 7.5, bd, if live { 1.5 } else { 1.0 });
                self.text(label, &self.fonts.center, r, if v.is_some() || live { p.text } else { p.sub });
                r.left
            }
            Kind::Folders(_) | Kind::WifiList | Kind::BtList | Kind::VpnList | Kind::OutList | Kind::PrinterList | Kind::PrinterFoundList => right,
            Kind::Slider { def, min, max, unit } => {
                let val = match self.drag_val {
                    Some((j, v)) if j == e => v,
                    _ => self.store.slider(it),
                };
                let frac = ((val - *min) as f32 / (*max - *min).max(1) as f32).clamp(0.0, 1.0);

                // Precision Numeric Stepper stays right-anchored so dragging NEVER shifts the track!
                let btn_w = 26.0;
                let val_w = 64.0;
                let plus_r = rf(right - btn_w, cy - 14.0, right, cy + 14.0);
                let box_r = rf(plus_r.left - val_w, cy - 14.0, plus_r.left, cy + 14.0);
                let minus_r = rf(box_r.left - btn_w, cy - 14.0, box_r.left, cy + 14.0);
                let pill_r = rf(minus_r.left, cy - 14.0, plus_r.right, cy + 14.0);
                let editing = matches!(self.num_edit, Some((j, _)) if j == e);
                self.fill(pill_r, 8.0, p.btn);
                self.stroke(rf(pill_r.left + 0.5, pill_r.top + 0.5, pill_r.right - 0.5, pill_r.bottom - 0.5), 7.5, if editing { p.accent } else { p.line }, if editing { 1.5 } else { 1.0 });

                let mk = if enabled && val > *min { self.heat(Hit::NumStep(e, -1)) } else { 0.0 };
                if mk > 0.01 { self.fill(minus_r, 6.0, alpha(p.btn_hot, mk)); }
                self.text("\u{2212}", &self.fonts.center, minus_r, if enabled && val > *min { p.text } else { p.faint });
                if enabled && val > *min { self.push_hit(Hit::NumStep(e, -1), minus_r); }

                let pk = if enabled && val < *max { self.heat(Hit::NumStep(e, 1)) } else { 0.0 };
                if pk > 0.01 { self.fill(plus_r, 6.0, alpha(p.btn_hot, pk)); }
                self.text("+", &self.fonts.center, plus_r, if enabled && val < *max { p.text } else { p.faint });
                if enabled && val < *max { self.push_hit(Hit::NumStep(e, 1), plus_r); }

                self.line(minus_r.right, pill_r.top + 5.0, minus_r.right, pill_r.bottom - 5.0, alpha(p.line, 0.8), 1.0);
                self.line(plus_r.left, pill_r.top + 5.0, plus_r.left, pill_r.bottom - 5.0, alpha(p.line, 0.8), 1.0);

                let disp = if let Some((j, ref buf)) = self.num_edit {
                    if j == e { format!("{buf}|") } else { format!("{val}{unit}") }
                } else {
                    format!("{val}{unit}")
                };
                self.text(&disp, &self.fonts.center, box_r, if enabled { p.text } else { p.faint });
                if enabled { self.push_hit(Hit::NumEdit(e), box_r); }

                // Companion visual slider to the left of the stepper (fixed coordinates during drag!)
                let track_r = minus_r.left - 12.0;
                let track_l = track_r - 128.0;
                let kx = track_l + (track_r - track_l) * frac;
                self.fill(rf(track_l, cy - 2.0, track_r, cy + 2.0), 2.0, p.track);
                let done = rf(track_l, cy - 2.0, kx.max(track_l + 4.0), cy + 2.0);
                if enabled {
                    self.glow(done, 2.0, 1.0);
                } else {
                    self.fill(done, 2.0, p.faint);
                }
                let live = enabled
                    && (matches!(self.hot, Some(Hit::Slider(j, _, _)) if j == e)
                        || matches!(self.drag_slider, Some((j, _, _)) if j == e));
                let live_k = self.ease((KNOB, e, 0), f32::from(live), 20.0);
                if enabled && live_k > 0.01 {
                    self.circle(kx, cy, 12.5, alpha(p.accent, 0.22 * live_k));
                }
                self.circle(kx, cy, 9.0, p.knob);
                self.stroke(rf(kx - 9.0, cy - 9.0, kx + 9.0, cy + 9.0), 9.0, mix(p.line, alpha(p.accent, 0.65), live_k), 1.0);
                let big = 5.0 + 1.8 * live_k;
                self.circle(kx, cy, big, if enabled { p.accent } else { p.faint });
                if enabled {
                    self.push_hit(Hit::Slider(e, track_l, track_r), rf(track_l - 8.0, cy - 16.0, track_r + 8.0, cy + 16.0));
                }

                // Reset-to-default micro button sits to the LEFT of the slider track so it never shifts the track!
                let mut left_edge = track_l - 8.0;
                if enabled && val != *def {
                    let rst_r = rf(left_edge - 26.0, cy - 13.0, left_edge, cy + 13.0);
                    let hk = self.heat(Hit::NumReset(e));
                    self.fill(rst_r, 6.0, mix(p.btn, p.btn_hot, hk));
                    self.stroke(rf(rst_r.left + 0.5, rst_r.top + 0.5, rst_r.right - 0.5, rst_r.bottom - 0.5), 5.5, mix(p.line, alpha(p.accent, 0.45), hk), 1.0);
                    self.text("\u{E72C}", &self.fonts.icon_s, rst_r, mix(p.sub, p.text, hk));
                    self.push_hit(Hit::NumReset(e), rst_r);
                    left_edge = rst_r.left - 6.0;
                }
                left_edge
            }
            Kind::HotspotCard | Kind::AccountHero => right,
            Kind::Action(a) => {
                let armed = self.arm == Some((e, 0));
                let label = if armed { Some("Click again") } else { action_label(*a) };
                let Some(label) = label else {
                    if matches!(a, model::Act::Tell | model::Act::SpaceGo(_) | model::Act::UpdInfo | model::Act::UpdApp(_) | model::Act::GetApp(_) | model::Act::UpdWindowsCheck | model::Act::UpdAppsCheck) {
                        return right; // only information, or already at work
                    }
                    // Rows that only open something get a quiet arrow instead of a button.
                    let r = rf(right - 24.0, cy - 12.0, right, cy + 12.0);
                    let sign = if matches!(a, model::Act::OpenPage(_)) { "\u{E76C}" } else { "\u{E8A7}" };
                    self.text(sign, &self.fonts.icon_s, r, mix(p.sub, p.text, self.ease((ROW, e, 1), f32::from(hot), 18.0)));
                    return r.left;
                };
                let (mut right, mut hot) = (right, hot);
                if cancel_of(*a).is_some() {
                    let r = rf(right - 32.0, cy - 16.0, right, cy + 16.0);
                    let ck = self.heat(Hit::Opt(e, CANCEL));
                    self.fill(r, 8.0, mix(p.btn, p.btn_hot, ck));
                    self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 7.5, mix(p.line, alpha(p.accent, 0.45), ck), 1.0);
                    self.text("\u{E711}", &self.fonts.icon_s, r, if enabled { p.text } else { p.faint });
                    self.push_hit(Hit::Opt(e, CANCEL), r);
                    right = r.left - 8.0;
                    hot &= self.hot != Some(Hit::Opt(e, CANCEL));
                }
                // As on every player: two bars and a triangle say it in any language.
                let sign = match label {
                    "Pause" => Some("\u{E769}"),
                    "Resume" => Some("\u{E768}"),
                    _ => None,
                };
                let w = if sign.is_some() { 32.0 } else { (self.text_w(label, &self.fonts.center) + 32.0).max(84.0) };
                let br = rf(right - w, cy - 16.0, right, cy + 16.0);
                let hk = self.ease((ROW, e, 1), f32::from(hot), 18.0);
                if armed {
                    self.fill(br, 8.0, alpha(p.bad, 0.16 + 0.06 * hk));
                    self.stroke(rf(br.left + 0.5, br.top + 0.5, br.right - 0.5, br.bottom - 0.5), 7.5, alpha(p.bad, 0.65), 1.0);
                } else {
                    self.fill(br, 8.0, mix(p.btn, p.btn_hot, hk));
                    self.stroke(rf(br.left + 0.5, br.top + 0.5, br.right - 0.5, br.bottom - 0.5), 7.5, mix(p.line, alpha(p.accent, 0.45), hk), 1.0);
                }
                let font = if sign.is_some() { &self.fonts.icon_s } else { &self.fonts.center };
                let fg = if !enabled { p.faint } else if armed { p.bad } else { p.text };
                self.text(sign.unwrap_or(label), font, br, fg);
                br.left
            }
            Kind::SmartPreset => right,
        }
    }

    pub(super) fn draw_switch(&self, e: usize, on: bool, enabled: bool, right: f32, cy: f32) -> f32 {
        let p = self.pal;
        let r = rf(right - 42.0, cy - 11.0, right, cy + 11.0);
        let hot = enabled && matches!(self.hot, Some(Hit::Row(j)) | Some(Hit::Opt(j, 100 | 101)) if j == e);
        let hot_k = self.ease((KNOB, e, 0), f32::from(hot), 20.0);
        // 0 = off, 1 = on, and between them on the way.
        let k = self.ease((SWITCH, e, 0), f32::from(on), 17.0);
        if k < 1.0 {
            self.fill(r, 11.0, p.field);
            let bd = mix(p.faint, p.text, 0.35 * hot_k);
            self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 10.5, alpha(bd, 1.0 - k), 1.2);
        }
        if k > 0.0 {
            if enabled {
                self.glow(r, 11.0, k);
            } else {
                self.fill(r, 11.0, alpha(p.faint, 0.45));
            }
        }
        let kx = r.left + 11.0 + (r.right - r.left - 22.0) * k;
        let kc = if !enabled { p.faint } else { mix(mix(p.sub, p.text, 0.35 * hot_k), p.on_accent, k) };
        // It stretches a little while it moves, and grows under the pointer.
        let (big, long) = (6.3 + 0.7 * k + 0.9 * hot_k, 2.6 * (1.0 - (2.0 * k - 1.0).abs()));
        self.fill(rf(kx - big - long, cy - big, kx + big + long, cy + big), big, kc);
        // As wide as the longer of the two words, whatever the language.
        let word = self.text_w("On", &self.fonts.center).max(self.text_w("Off", &self.fonts.center));
        let l = r.left - 10.0 - (word + 2.0).max(24.0);
        let state_c = if !enabled { p.faint } else if on { p.text } else { p.sub };
        self.text(if on { "On" } else { "Off" }, &self.fonts.center, rf(l, cy - 12.0, r.left - 6.0, cy + 12.0), state_c);
        if enabled {
            self.push_hit(Hit::Opt(e, if on { 101 } else { 100 }), rf(l, cy - 16.0, r.right, cy + 16.0));
        }
        l
    }

    pub(super) fn draw_segments(&self, e: usize, labels: &[&'static str], cur: usize, right: f32, cy: f32, enabled: bool) -> f32 {
        let p = self.pal;
        let widths: Vec<f32> = labels.iter().map(|l| (self.text_w(l, &self.fonts.center) + 26.0).max(56.0)).collect();
        let mut x = right - widths.iter().sum::<f32>() - 6.0;
        let left = x;
        let track_r = rf(left, cy - 17.0, right, cy + 17.0);
        self.fill(track_r, 10.0, p.field);
        self.stroke(rf(track_r.left + 0.5, track_r.top + 0.5, track_r.right - 0.5, track_r.bottom - 0.5), 9.5, p.line, 1.0);
        x += 3.0;
        if cur < labels.len() {
            // The light glides from one choice to the next.
            let to = widths[..cur].iter().sum::<f32>();
            let l = x + self.ease((CHOICE, e, 0), to, 19.0);
            let lamp = rf(l, cy - 14.0, l + self.ease((CHOICE, e, 1), widths[cur], 19.0), cy + 14.0);
            if enabled {
                self.glow(rf(lamp.left - 0.5, lamp.top + 1.5, lamp.right + 0.5, lamp.bottom + 2.5), 8.0, 0.16);
                self.glow(lamp, 7.0, 1.0);
            } else {
                self.fill(lamp, 7.0, alpha(p.faint, 0.35));
            }
        }
        for (o, label) in labels.iter().enumerate() {
            let r = rf(x, cy - 14.0, x + widths[o], cy + 14.0);
            let sel = self.ease((CHOICE, e, 10 + o), f32::from(o == cur), 19.0);
            if enabled {
                self.fill(r, 7.0, alpha(p.hover, self.heat(Hit::Opt(e, o)) * (1.0 - sel)));
            }
            self.text(label, &self.fonts.center, r, if enabled { mix(p.text, p.on_accent, sel) } else { p.faint });
            if enabled {
                self.push_hit(Hit::Opt(e, o), r);
            }
            x += widths[o];
        }
        left
    }

    /// Dropdown button. Its rectangle anchors the open list.
    pub(super) fn draw_combo(&self, e: usize, label: &str, labels: &[&'static str], right: f32, cy: f32, enabled: bool) -> f32 {
        let p = self.pal;
        let widest = labels.iter().map(|l| self.text_w(l, &self.fonts.body)).fold(self.text_w(label, &self.fonts.body), f32::max).min(240.0);
        let r = rf(right - (widest + 52.0).max(120.0), cy - 16.0, right, cy + 16.0);
        let open = self.drop.is_some_and(|d| d.0 == e);
        let hot = if open { 1.0 } else if enabled { self.heat(Hit::Drop(e)) } else { 0.0 };
        self.fill(r, 8.0, mix(p.btn, p.btn_hot, hot));
        let bd = if open { p.accent } else { mix(p.line, alpha(p.accent, 0.45), hot) };
        self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 7.5, bd, if open { 1.4 } else { 1.0 });
        self.text(label, &self.fonts.body, rf(r.left + 12.0, r.top, r.right - 30.0, r.bottom), if enabled { p.text } else { p.faint });
        self.text("\u{E70D}", &self.fonts.icon_s, rf(r.right - 30.0, r.top, r.right - 6.0, r.bottom), p.sub);
        if open {
            self.drop_at.set(r);
        }
        if enabled {
            self.push_hit(Hit::Drop(e), r);
        }
        r.left
    }

    pub(super) fn draw_swatches(&self, e: usize, opts: &'static [(&'static str, &'static str)], cur: usize, right: f32, cy: f32, enabled: bool) -> f32 {
        let p = self.pal;
        let step = 36.0;
        let left = right - step * opts.len() as f32;
        // The hovered (or selected) color is named left of the dots.
        let named = match self.hot {
            Some(Hit::Opt(j, o)) if j == e => o,
            _ => cur,
        };
        for (o, (v, _)) in opts.iter().enumerate() {
            let cx = left + step * (o as f32 + 0.5);
            let c = parse_color(v);
            self.circle(cx, cy, 13.0, p.line);
            self.circle(cx, cy, 12.0, if enabled { c } else { alpha(c, 0.35) });
            if o == cur && enabled {
                self.stroke(rf(cx - 15.5, cy - 15.5, cx + 15.5, cy + 15.5), 15.5, p.accent, 2.0);
            }
            if enabled {
                self.push_hit(Hit::Opt(e, o), rf(cx - step * 0.5, cy - 18.0, cx + step * 0.5, cy + 18.0));
            }
        }
        let name = opts.get(named).map_or("", |(_, l)| *l);
        let nw = opts.iter().map(|(_, l)| self.text_w(l, &self.fonts.small)).fold(0.0, f32::max);
        let w = self.text_w(name, &self.fonts.small);
        self.text(name, &self.fonts.small, rf(left - 10.0 - w, cy - 10.0, left - 6.0, cy + 10.0), if enabled { p.sub } else { p.faint });
        left - nw - 12.0
    }
}
