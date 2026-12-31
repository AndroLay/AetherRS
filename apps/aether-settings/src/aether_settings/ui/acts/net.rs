//! Network: Wi-Fi, cable, hotspot, proxy.

use crate::aether_settings::ui::*;

impl App {
    pub(crate) fn net_forget_profile(&mut self, idx: usize) {
        let profiles = model::net_info::snapshot().wifi_known;
        let Some(p) = profiles.get(idx) else {
            self.set_status("Wi-Fi profile list changed — refreshing".into(), true);
            model::net_info::refresh_async(true);
            return;
        };
        match model::net_info::forget_wifi_profile(p) {
            Ok(msg) => {
                self.set_status(msg, true);
                for id in ["net_wifi", "net_wifi_known"] {
                    if let Some(pg) = self.pages.iter().position(|pg| pg.id == id) {
                        self.pages[pg].items = if id == "net_wifi" {
                            model::wifi_page_items()
                        } else {
                            model::wifi_known_items()
                        };
                    }
                }
                self.rebuild();
                self.near_opened();
            }
            Err(e) => self.set_status(e, false),
        }
    }

    pub(crate) fn eth_edit_ip(&mut self) {
        let s = model::net_info::snapshot();
        let cur = if s.ethernet_dhcp || s.ethernet_ipv4.is_empty() {
            "dhcp".to_string()
        } else {
            format!("{} {} {}", s.ethernet_ipv4, s.ethernet_subnet, s.ethernet_gateway).trim().to_string()
        };
        if let Some(spec) = crate::app_frame::prompt_text(
            self.h,
            "Edit IP assignment",
            "Enter \"dhcp\" for Automatic, or \"<IPv4> <SubnetMask> [Gateway]\":",
            &cur,
        ) {
            let msg = model::net_info::apply_ethernet_ip(&spec);
            self.set_status(msg, true);
        }
    }

    pub(crate) fn eth_edit_dns(&mut self) {
        let s = model::net_info::snapshot();
        let cur = if s.ethernet_dns.is_empty() { "dhcp".to_string() } else { s.ethernet_dns };
        if let Some(spec) = crate::app_frame::prompt_text(
            self.h,
            "Edit DNS server assignment",
            "Enter \"dhcp\" for Automatic, or \"<PrimaryDNS> [SecondaryDNS]\" (e.g. 1.1.1.1 1.0.0.1):",
            &cur,
        ) {
            let msg = model::net_info::apply_ethernet_dns(&spec);
            self.set_status(msg, true);
        }
    }

    pub(crate) fn net_forget_wifi(&mut self) {
        let profiles = model::net_info::snapshot().wifi_known;
        if profiles.is_empty() {
            self.set_status("No saved Wi-Fi network profiles found".into(), true);
            return;
        }
        let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
        for (i, p) in profiles.iter().enumerate() {
            let w = crate::wide::to_wide_z(&format!("Forget {p}"));
            let _ = unsafe { AppendMenuW(menu, MF_STRING, 1 + i, crate::wide::pcw(&w)) };
        }
        let mut pt = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        let cmd = unsafe { TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None) }.0 as usize;
        let _ = unsafe { DestroyMenu(menu) };
        if let Some(p) = cmd.checked_sub(1).and_then(|i| profiles.get(i)) {
            match model::net_info::forget_wifi_profile(p) {
                Ok(msg) => self.set_status(msg, true),
                Err(e) => self.set_status(e, false),
            }
        }
    }

    pub(crate) fn hotspot_config(&mut self) {
        let h = aether_shell_core::quick::hotspot::hotspot();
        let Some(ssid) = crate::app_frame::prompt_text(
            self.h,
            "Mobile Hotspot network name",
            "Enter Wi-Fi hotspot SSID (1–32 characters):",
            &h.name,
        ) else {
            return;
        };
        let Some(pass) = crate::app_frame::prompt_text(
            self.h,
            "Mobile Hotspot password",
            "Enter Wi-Fi hotspot password (8–63 characters):",
            &h.password,
        ) else {
            return;
        };
        aether_shell_core::quick::hotspot::hotspot_name(ssid, pass);
        self.set_status("Updating Mobile Hotspot credentials\u{2026}".into(), true);
    }

    pub(crate) fn proxy_set_script(&mut self) {
        let cur = model::net_info::snapshot().proxy_script;
        if let Some(url) = crate::app_frame::prompt_text(
            self.h,
            "Proxy setup script",
            "Enter PAC script URL (leave empty to clear):",
            &cur,
        ) {
            let msg = model::net_info::set_proxy_script(&url);
            self.set_status(msg, true);
        }
    }

    pub(crate) fn proxy_set_manual(&mut self) {
        let cur = model::net_info::snapshot().proxy_server;
        if let Some(srv) = crate::app_frame::prompt_text(
            self.h,
            "Manual proxy server",
            "Enter proxy address and port (e.g. 127.0.0.1:8080):",
            &cur,
        ) {
            let on = !srv.trim().is_empty();
            let msg = model::net_info::set_proxy_manual(on, Some(&srv), None);
            self.set_status(msg, true);
        }
    }

    pub(crate) fn proxy_set_bypass(&mut self) {
        let cur = model::net_info::snapshot().proxy_bypass;
        if let Some(list) = crate::app_frame::prompt_text(
            self.h,
            "Proxy bypass list",
            "Semicolon-separated hosts to bypass proxy (e.g. localhost;127.0.0.1;<local>):",
            &cur,
        ) {
            let on = model::net_info::snapshot().proxy_manual_on;
            let msg = model::net_info::set_proxy_manual(on, None, Some(&list));
            self.set_status(msg, true);
        }
    }
}
