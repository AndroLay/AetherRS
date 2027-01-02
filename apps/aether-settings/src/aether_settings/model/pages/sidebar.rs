//! The order of the pages, and which ones share an entry in the sidebar.

use crate::aether_settings::model::kinds::{act, Act, Page};
use crate::aether_settings::model::pages::addons::page_addons;
use crate::aether_settings::model::pages::devices::{page_devices_usb, page_input, page_net_bluetooth, page_printers};
use crate::aether_settings::model::pages::dock::page_dock;
use crate::aether_settings::model::pages::home::{page_guide, page_home, page_news, page_setup};
use crate::aether_settings::model::pages::look::{page_appearance, page_background, page_themes, page_workspaces};
use crate::aether_settings::model::pages::multitasking::page_windows;
use crate::aether_settings::model::pages::network::{
    page_net_ethernet, page_net_hotspot, page_net_proxy, page_net_vpn, page_net_wifi, page_net_wifi_known,
};
use crate::aether_settings::model::pages::notch::{page_notch, page_notch_edit};
use crate::aether_settings::model::pages::pc::{
    page_about, page_display, page_performance, page_storage, page_system, page_winall,
};
use crate::aether_settings::model::pages::people::{
    page_acc_your_info, page_access, page_accounts, page_gaming, page_privacy, page_time,
};
use crate::aether_settings::model::pages::programs::{page_apps, page_default_apps, page_files, page_installed};
use crate::aether_settings::model::pages::start::page_search;
use crate::aether_settings::model::pages::updates::{page_update_history, page_updates};
use crate::aether_settings::model::pages::widgets::{page_calendar, page_widgets};

/// All pages. The order defines the left navigation. Each setting lives on exactly one page, except the
/// essentials repeated on Home.
pub fn pages() -> Vec<Page> {
    let mut all = all_pages();
    let mut out = Vec::with_capacity(all.len() + HUBS.len());
    let mut take = |id: &str| all.iter().position(|p| p.id == id).map(|i| all.remove(i));
    for (id, section) in SIDEBAR {
        let Some(h) = HUBS.iter().find(|h| h.id == id) else {
            out.extend(take(id).map(|p| Page { section, ..p }));
            if id == "home" {
                out.extend(take("setup").map(|p| Page { section, ..p }));
                out.extend(take("guide").map(|p| Page { section, ..p }));
                out.extend(take("news").map(|p| Page { section, ..p }));
            } else if id == "updates" {
                out.extend(take("update_history").map(|p| Page { section, ..p }));
            } else if id == "accounts" {
                out.extend(take("acc_your_info").map(|p| Page { section, ..p }));
            }
            continue;
        };
        let inside: Vec<Page> = h.pages.iter().filter_map(|p| take(p)).map(|p| Page { section, ..p }).collect();
        out.push(Page {
            id: h.id,
            icon: h.icon,
            tint: h.tint,
            section,
            title: h.title,
            subtitle: h.subtitle,
            items: inside
                .iter()
                .filter(|p| hub_of(p.id) == Some(h.id))
                .map(|p| act(Act::OpenPage(p.id), p.title, p.subtitle).i(p.icon))
                .collect(),
        });
        out.extend(inside);
    }
    // Pages that open from a row of another page: they belong to the place in the sidebar where that page is.
    for p in all {
        debug_assert!(hub_of(p.id).is_some(), "a page without a place in the sidebar: {:?}", p.id);
        let section = SIDEBAR.iter().find(|s| s.0 == sidebar_root(p.id)).map_or(p.section, |s| s.1);
        out.push(Page { section, ..p });
    }
    out
}

/// Pages that belong together share one entry in the sidebar; opening it shows them as a list.
pub struct Hub {
    pub id: &'static str,
    icon: char,
    tint: (u8, u8, u8),
    title: &'static str,
    subtitle: &'static str,
    pub pages: &'static [&'static str],
}

pub const HUBS: [Hub; 5] = [
    Hub {
        id: "pc",
        icon: '\u{E770}',
        tint: (100, 116, 139),
        title: "System",
        subtitle: "Display, sound, notifications, power, storage, multitasking, performance, and about",
        pages: &["system", "display", "storage", "windows", "performance", "about", "winall", "crashes"],
    },
    Hub {
        id: "devices",
        icon: '\u{E702}',
        tint: (38, 128, 224),
        title: "Bluetooth & devices",
        subtitle: "Bluetooth, printers & scanners, mouse, keyboard, touchpad, mobile devices, and USB",
        pages: &["net_bluetooth", "printers", "input", "devices_usb"],
    },
    Hub {
        id: "network",
        icon: '\u{E701}',
        tint: (20, 150, 200),
        title: "Network & internet",
        subtitle: "Wi-Fi, Ethernet, VPN, Mobile hotspot, Flight mode, Proxy, Dial-up, and Diagnostics",
        pages: &["net_wifi", "net_wifi_known", "net_ethernet", "net_vpn", "net_hotspot", "net_proxy"],
    },
    Hub {
        id: "personal",
        icon: '\u{E771}',
        tint: (168, 85, 247),
        title: "Personalisation",
        subtitle: "Background, themes, colors, Start, taskbar, notch, widgets, and workspaces",
        pages: &["background", "themes", "appearance", "search", "dock", "notch", "notch_edit", "widgets", "calendar", "workspaces"],
    },
    Hub {
        id: "programs",
        icon: '\u{E71D}',
        tint: (236, 140, 60),
        title: "Apps",
        subtitle: "Installed apps, Default apps, System Apps, File Explorer, and Store & Add-ons",
        pages: &["installed", "default_apps", "apps", "files", "addons"],
    },
];

/// The 12 Windows 11 Settings top-level sidebar categories (`spek settings aetherrs.md`).
const SIDEBAR: [(&str, u8); 12] = [
    ("home", 0),
    ("pc", 1),
    ("devices", 1),
    ("network", 1),
    ("personal", 2),
    ("programs", 2),
    ("accounts", 2),
    ("time", 3),
    ("gaming", 3),
    ("access", 3),
    ("privacy", 3),
    ("updates", 3),
];

/// Direct parent page id for hierarchical breadcrumbs (`Network & internet > Wi-Fi > Manage known networks`).
pub fn hub_of(page: &str) -> Option<&'static str> {
    if page == crate::aether_settings::model::setup::PAGE || page == "guide" || page == "news" {
        return Some("home");
    }
    if page == "update_history" {
        return Some("updates");
    }
    if page == "acc_your_info" {
        return Some("accounts");
    }
    if page == "net_wifi_known" {
        return Some("net_wifi");
    }
    if page == crate::aether_settings::model::crashes::PAGE {
        return Some("windows");
    }
    if page == crate::aether_settings::model::cost::PAGE {
        return Some("performance");
    }
    if page == crate::aether_settings::model::history::PAGE {
        return Some("home");
    }
    if page == "notch_edit" {
        return Some("notch");
    }
    HUBS.iter().find(|h| h.pages.contains(&page)).map(|h| h.id)
}

/// Top-level sidebar category owning `page` (walks `hub_of` up to root).
pub fn sidebar_root(mut page: &str) -> &str {
    for _ in 0..6 {
        let Some(p) = hub_of(page) else { break };
        page = p;
    }
    page
}

/// All pages, in no particular order: `pages` puts them where the sidebar wants them.
fn all_pages() -> Vec<Page> {
    vec![
        page_home(), page_setup(), page_guide(), page_news(), page_appearance(), page_background(), page_workspaces(), page_addons(),
        page_themes(), page_dock(), page_notch(), page_notch_edit(), page_widgets(), page_calendar(), page_search(),
        page_windows(), page_files(), page_default_apps(), page_apps(), page_performance(), page_installed(),
        page_updates(), page_update_history(), page_system(), page_about(), page_privacy(), page_accounts(),
        page_acc_your_info(), page_gaming(), page_devices_usb(), page_storage(), page_display(), page_time(),
        page_input(), page_access(), page_winall(), page_net_wifi(), page_net_wifi_known(), page_net_ethernet(),
        page_net_bluetooth(), page_net_vpn(), page_net_hotspot(), page_net_proxy(), page_printers(),
        crate::aether_settings::model::crashes::page_crashes(), crate::aether_settings::model::cost::page_cost(),
        crate::aether_settings::model::history::page_history(),
    ]
}

#[cfg(test)]
mod tests {
    use super::pages;
    use crate::aether_settings::model::pages::devices::input_page;
    use crate::aether_settings::model::windows;

    /// Every row of the pages exists in the table of `windows`, and the other way round. Also on a PC without a
    /// touchpad, where the page leaves those rows out.
    #[test]
    fn pages_and_table_agree() {
        let pages = pages();
        let has_touchpad = crate::aether_settings::model::touchpad::there();
        let rows: Vec<_> = pages.iter().flat_map(|p| &p.items).filter(|i| i.sec == windows::SECTION).map(|i| i.key).collect();
        for r in &rows {
            assert!(windows::usual(r).is_some(), "{r}");
        }
        for key in windows::keys() {
            // Touchpad settings rows are intentionally omitted on desktops/VMs without a touchpad (`devices::with_touchpad`).
            if !has_touchpad && key.starts_with("pad") {
                continue;
            }
            assert!(rows.contains(&key), "{key} is on no page");
        }
    }
}
