//! Wi-Fi, Ethernet, VPN, hotspot, and proxy.

use crate::aether_settings::model::kinds::{
    act, Act, Item, item, keep, Kind, live, live_choice, LiveChoiceId, LiveSwitch, Page, pc,
};
use crate::aether_settings::model::quick::{PcChoice, PcSwitch};

pub(crate) fn page_net_wifi() -> Page {
    Page {
        id: "net_wifi",
        icon: '\u{E701}',
        tint: (20, 150, 200),
        section: 1,
        title: "Wi-Fi",
        subtitle: "Connect to wireless networks, inspect signal & security, and manage known networks",
        items: wifi_page_items(),
    }
}

pub(crate) fn page_net_wifi_known() -> Page {
    Page {
        id: "net_wifi_known",
        icon: '\u{E701}',
        tint: (20, 150, 200),
        section: 1,
        title: "Manage known networks",
        subtitle: "Saved Wi-Fi profiles on this PC — inspect or forget saved wireless networks",
        items: wifi_known_items(),
    }
}

pub(crate) fn page_net_ethernet() -> Page {
    Page {
        id: "net_ethernet",
        icon: '\u{E839}',
        tint: (32, 138, 196),
        section: 1,
        title: "Ethernet",
        subtitle: "Wired connection status, Public/Private profile, IP & DNS assignment, and hardware properties",
        items: vec![
            act(Act::NetInfo(1), "Ethernet status & link", "Reading Ethernet adapter status\u{2026}").i('\u{E839}').g("Connection"),
            act(Act::EthToggleProfile, "Network profile type", "Click to switch between Public (recommended) and Private network").i('\u{E83D}').g("Network profile"),
            act(Act::EthEditIp, "IP assignment", "Click to switch between Automatic (DHCP) or Manual IPv4/Subnet/Gateway").i('\u{E70F}').g("IP & DNS assignment"),
            act(Act::EthEditDns, "DNS server assignment", "Click to switch between Automatic (DHCP) or Manual Primary/Secondary DNS").i('\u{E774}').g("IP & DNS assignment"),
            act(Act::NetInfo(8), "Adapter properties (IPv4, Gateway, DNS, IPv6, MAC)", "Reading adapter properties\u{2026}").i('\u{E946}').g("Properties"),
            act(Act::EthCopyProps, "Copy Ethernet properties", "Copy adapter, IPv4, subnet, gateway, DNS, IPv6, and MAC address to clipboard").i('\u{E8C8}').g("Properties"),
            act(Act::LaunchTarget("ms-settings:network-ethernet"), "Metered connection for a cable", "Only Windows' own page can change this").i('\u{EC05}').g("Advanced"),
            act(Act::LaunchTarget("rundll32.exe shell32.dll,Control_RunDLL ncpa.cpl"), "Network adapters (ncpa.cpl)", "Classic adapter list for bindings and advanced NIC properties").i('\u{E839}').g("Advanced"),
        ],
    }
}

pub(crate) fn page_net_vpn() -> Page {
    Page {
        id: "net_vpn",
        icon: '\u{E705}',
        tint: (72, 132, 200),
        section: 3,
        title: "VPN",
        subtitle: "Connect, disconnect, and manage virtual private networks",
        items: vec![
            item("", "", "VPN connections", "Connect to or disconnect from VPN profiles", Kind::VpnList).i('\u{E705}').g("VPN"),
            act(Act::LaunchTarget("ms-settings:network-vpn"), "Add VPN & advanced VPN settings", "Create a VPN profile or configure roaming and metered VPN options").i('\u{E710}').g("Configuration"),
        ],
    }
}

pub(crate) fn page_net_hotspot() -> Page {
    Page {
        id: "net_hotspot",
        icon: '\u{E704}',
        tint: (24, 160, 180),
        section: 3,
        title: "Mobile hotspot",
        subtitle: "Share your internet connection over Wi-Fi with inline configuration & QR code",
        items: vec![
            pc(PcSwitch::Hotspot, "Mobile hotspot", "Share this PC's internet connection over Wi-Fi").i('\u{E704}').g("Mobile hotspot"),
            item("net", "hotspot_card", "Network configuration & QR code", "Scan QR or edit SSID, password, and Wi-Fi band directly below", Kind::HotspotCard).i('\u{ED14}').g("Properties & QR"),
            act(Act::LaunchTarget("ms-settings:network-mobilehotspot"), "Upstream connection & power saving", "Open Windows Mobile hotspot settings for shared adapter selection").i('\u{E713}').g("Advanced"),
        ],
    }
}

pub(crate) fn page_net_proxy() -> Page {
    Page {
        id: "net_proxy",
        icon: '\u{E774}',
        tint: (88, 124, 178),
        section: 3,
        title: "Proxy, Flight Mode & Diagnostics",
        subtitle: "Proxy server, Flight Mode, Dial-up, Nearby sharing, and live network diagnostics",
        items: vec![
            act(Act::NetInfo(2), "Flight Mode", "Reading current Flight Mode status\u{2026}").i('\u{E709}').g("Flight Mode"),
            act(Act::NetInfo(4), "Proxy status", "Reading current Windows proxy configuration\u{2026}").i('\u{E774}').g("Proxy"),
            act(Act::ProxyToggleAuto, "Automatically detect proxy settings", "Toggle WPAD automatic proxy discovery").i('\u{E895}').g("Proxy"),
            act(Act::ProxySetScript, "Use setup script (PAC URL)", "Configure an automatic proxy configuration script URL").i('\u{E8A5}').g("Proxy"),
            act(Act::ProxyToggleManual, "Manual proxy server", "Turn manual HTTP/HTTPS proxy server on or off").i('\u{E774}').g("Proxy"),
            act(Act::ProxySetManual, "Edit manual proxy address & port", "Set host:port (for example 127.0.0.1:8080)").i('\u{E70F}').g("Proxy"),
            act(Act::ProxySetBypass, "Proxy bypass list", "Addresses that bypass the manual proxy (semicolon-separated)").i('\u{E8FD}').g("Proxy"),
            act(Act::NetInfo(3), "Dial-up", "Reading available dial-up connections\u{2026}").i('\u{E717}').g("Dial-up"),
            act(Act::LaunchTarget("ms-settings:network-dialup"), "Add or manage dial-up connections", "Configure dial-up credentials, properties, and connections in Windows Settings").i('\u{E717}').g("Dial-up"),
            act(Act::NetInfo(5), "Run network & Wi-Fi diagnostics", "Check adapter, IPv4/DHCP, gateway, DNS, and internet reachability on demand").i('\u{E9D9}').g("Diagnostics"),
            act(Act::NetInfo(6), "Copy network details", "Copy Wi-Fi, Ethernet, IPv4, DNS, proxy, and adapter summary to clipboard").i('\u{E8C8}').g("Diagnostics"),
            live_choice(LiveChoiceId::Pc(PcChoice::Nearby), crate::aether_settings::model::quick::NEARBY_OPTS, "Nearby sharing", "Who may send files to this PC").i('\u{E72D}').g("More"),
            act(Act::LaunchTarget("ms-settings:network"), "More Network Options (Windows Settings)", "Open native Windows Network & Internet settings").i('\u{E713}').g("More"),
        ],
    }
}

/// Build the dedicated Windows 11-style Wi-Fi subpage items (`Network & internet > Wi-Fi`).
/// Saved network management lives in its own nested subpage `net_wifi_known` (Part H1).
pub fn wifi_page_items() -> Vec<Item> {
    let n_known = crate::aether_settings::model::net_info::snapshot().wifi_known.len();
    let known_sub = if n_known == 0 {
        "No saved Wi-Fi networks yet"
    } else {
        "View saved Wi-Fi profiles and forget networks you no longer use"
    };
    vec![
        live(LiveSwitch::Wifi, "Wi-Fi", "Turn wireless internet radio on or off").i('\u{E701}').g("Wi-Fi"),
        act(Act::NetInfo(0), "Wi-Fi status & security", "Reading Wi-Fi adapter status\u{2026}").i('\u{E701}').g("Wi-Fi"),
        item("", "", "Show available networks", "Connect, disconnect, or inspect nearby Wi-Fi networks", Kind::WifiList).i('\u{E774}').g("Available networks"),
        pc(PcSwitch::Metered, "Metered connection", "Programs load less over the Wi-Fi network you use now").i('\u{EC05}').g("Known networks"),
        act(Act::OpenPage("net_wifi_known"), "Manage known networks", known_sub).i('\u{E839}').g("Known networks"),
        act(Act::NetInfo(5), "Run Wi-Fi diagnostics", "Check adapter, IPv4/DHCP, gateway, DNS, and internet reachability").i('\u{E9D9}').g("Diagnostics"),
    ]
}

/// Build the nested `Network & internet > Wi-Fi > Manage known networks` page items (Part H1).
pub fn wifi_known_items() -> Vec<Item> {
    let mut v = Vec::new();
    let known = crate::aether_settings::model::net_info::snapshot().wifi_known;
    if known.is_empty() {
        v.push(
            act(Act::NetInfo(0), "No saved Wi-Fi networks found", "Networks you connect to are stored here; click to refresh")
                .i('\u{E701}')
                .g("Known networks"),
        );
    } else {
        for (i, ssid) in known.iter().enumerate() {
            v.push(
                act(Act::NetForgetProfile(i), keep(ssid), "Saved Wi-Fi profile · Click to forget this network")
                    .i('\u{E74D}')
                    .g("Known networks"),
            );
        }
    }
    v
}
