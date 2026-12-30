//! Network messages in the notch: Wi-Fi/Ethernet connected or disconnected, network lost, "connected, but no
//! internet" and "internet is back".
//! Where the state comes from:
//! - kind of connection: `net_update` (aether_shell_rt::network, NotifyIpInterfaceChange -> WM_NETCHG);
//! - internet: INetworkListManager::GetConnectivity (NCSI, the same as Windows' network icon), checked 5 s after a
//!   network change and then every 60 s (15 s while there is no internet).

use std::cell::Cell;
use windows::Win32::Networking::NetworkListManager::{
    INetworkListManager, NLM_CONNECTIVITY_IPV4_INTERNET, NLM_CONNECTIVITY_IPV6_INTERNET, NetworkListManager,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use aether_shell_rt::ids::T_NETCHK;
use aether_shell_rt::network::{NET, NET_BOTH, NET_ETH, NET_NONE, NET_WIFI};
use aether_shell_rt::win::set_timer;
use crate::log::log;
use crate::shell::notch::notch_alert;
use crate::sync::SyncCell;

const G_WIFI: u16 = 0xE701;
const G_ETH: u16 = 0xE839;
const G_GLOBE: u16 = 0xE774;
const G_WARN: u16 = 0xE7BA;

/// -1 not known yet, 0 no internet, 1 internet.
static INET: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

fn has_eth(k: i32) -> bool {
    k == NET_ETH || k == NET_BOTH
}

fn has_wifi(k: i32) -> bool {
    k == NET_WIFI || k == NET_BOTH
}

/// Starts the regular internet check (once, at the start; the first check isn't announced).
pub fn start() {
    set_timer(T_NETCHK, 4000);
}

/// Called on WM_NETCHG after `net_update()` reported a change. `was` = NET before the update.
pub fn on_change(was: i32) {
    let now = NET.get();
    if now == was {
        return;
    }
    let (we, ww, ne, nw) = (has_eth(was), has_wifi(was), has_eth(now), has_wifi(now));
    if now == NET_NONE {
        notch_alert("Network disconnected", G_WARN, true, 3500);
        // -1: after connecting again "Wi-Fi connected" is enough; only "no internet" is announced.
        INET.set(-1);
    } else if nw && !ww {
        let name = crate::features::wifi::current_ssid().unwrap_or_else(|| "Wi-Fi".to_string());
        notch_alert(&format!("Wi-Fi connected \u{00B7} {}", name), G_WIFI, false, 3000);
    } else if ne && !we {
        notch_alert("Ethernet connected", G_ETH, false, 3000);
    } else if !nw && ww {
        notch_alert("Wi-Fi disconnected \u{00B7} using Ethernet", G_WIFI, false, 3000);
    } else if !ne && we {
        notch_alert("Ethernet unplugged \u{00B7} using Wi-Fi", G_ETH, false, 3000);
    }
    log(&format!("network: {} -> {}", was, now));
    // NCSI needs a few seconds after an interface changed.
    set_timer(T_NETCHK, 5000);
}

fn connectivity() -> Option<bool> {
    // SAFETY: COM runs on the UI thread; the object is released at the end of the scope.
    let nlm: INetworkListManager = unsafe { CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL).ok()? };
    let c = unsafe { nlm.GetConnectivity().ok()? };
    Some((c.0 & (NLM_CONNECTIVITY_IPV4_INTERNET.0 | NLM_CONNECTIVITY_IPV6_INTERNET.0)) != 0)
}

/// Timer T_NETCHK: read the internet state, announce a change, plan the next check.
pub fn on_timer() {
    let prev = INET.get();
    let ok = connectivity();
    let next_ms = match ok {
        Some(true) => {
            if prev == 0 && NET.get() != NET_NONE {
                notch_alert("Internet connected", G_GLOBE, false, 2500);
                log("network: internet is back");
            }
            INET.set(1);
            60_000
        }
        Some(false) => {
            if prev != 0 && prev != -1 && NET.get() != NET_NONE {
                notch_alert("Connected, no internet access", G_WARN, true, 4500);
                log("network: connected without internet");
            } else if prev == -1 && NET.get() != NET_NONE {
                // at the start: only tell when there is a network without internet
                notch_alert("No internet access", G_WARN, true, 4000);
            }
            INET.set(0);
            15_000
        }
        None => 60_000,
    };
    set_timer(T_NETCHK, next_ms);
}
