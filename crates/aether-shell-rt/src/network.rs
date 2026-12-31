//! Wi-Fi or cable, and the name of the network.

use std::ffi::c_void;
use windows::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
    GET_ADAPTERS_ADDRESSES_FLAGS, GetAdaptersAddresses, IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211,
    IP_ADAPTER_ADDRESSES_LH, MIB_IPINTERFACE_ROW, MIB_NOTIFICATION_TYPE, NotifyIpInterfaceChange,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, AF_UNSPEC, SOCKADDR_IN};
use crate::ids::WM_NETCHG;
use crate::paths::copy_wide;
use crate::prelude::*;
use crate::win::MSG;

/// Wi-Fi quality: 100 with a Wi-Fi adapter, 0 without one.
pub static WIFI_Q: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// There is an active Wi-Fi adapter with a gateway.
pub static NET_WIFI_OK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// NotifyIpInterfaceChange callback: sends WM_NETCHG to the main window.
pub(super) unsafe extern "system" fn net_changed(
    _ctx: *const c_void,
    _row: *const MIB_IPINTERFACE_ROW,
    _kind: MIB_NOTIFICATION_TYPE,
) {
    let h = MSG.get();
    if !h.0.is_null() {
        let _ = unsafe { PostMessageW(Some(h), WM_NETCHG, WPARAM(0), LPARAM(0)) };
    }
}

/// Asks for a message when an IP address changes.
pub fn net_init() {
    let mut h = HANDLE(std::ptr::null_mut());
    let _ = unsafe {
        NotifyIpInterfaceChange(AF_UNSPEC, Some(net_changed), None, false, &mut h)
    };
    NET_NOTIFY.set(h);
}

/// Reads the network adapters and updates the state. True when something changed (the cable's description is not
/// compared).
pub fn net_update() -> bool {
    let mut has_eth = false;
    let mut has_wifi = false;
    let mut wifi_name = String::new();
    let mut eth_name = String::new();
    let mut eth_desc = String::new();
    let mut eth_ip = String::new();
    let mut eth_speed: u32 = 0;
    let mut sz: u32 = 16384;
    for _ in 0..2 {
        // Buffer for the adapters: a Vec<u64> gives the 8-byte alignment. Stop when there is no memory.
        let words = (sz as usize).div_ceil(8);
        let mut buf: Vec<u64> = Vec::new();
        if buf.try_reserve_exact(words).is_err() {
            break;
        }
        buf.resize(words, 0);
        let head = buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
        let flags = GET_ADAPTERS_ADDRESSES_FLAGS(
            GAA_FLAG_INCLUDE_GATEWAYS.0
                | GAA_FLAG_SKIP_ANYCAST.0
                | GAA_FLAG_SKIP_MULTICAST.0
                | GAA_FLAG_SKIP_DNS_SERVER.0,
        );
        let r = unsafe { GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(head), &mut sz) };
        if r == NO_ERROR.0 {
            let mut a = head;
            while !a.is_null() {
                // SAFETY: an entry of the list that Windows wrote into `buf`; the last one points to nothing.
                let ad = unsafe { &*a };
                a = ad.Next;
                if ad.OperStatus != IfOperStatusUp || ad.FirstGatewayAddress.is_null() {
                    continue;
                }
                if ad.IfType == IF_TYPE_ETHERNET_CSMACD {
                    has_eth = true;
                    if eth_name.is_empty() {
                        eth_name = copy_wide(&unsafe { from_pcwstr(ad.FriendlyName.0) }, 64);
                    }
                    if eth_desc.is_empty() {
                        eth_desc = copy_wide(&unsafe { from_pcwstr(ad.Description.0) }, 128);
                    }
                    if eth_speed == 0 && ad.TransmitLinkSpeed > 0 {
                        eth_speed = (ad.TransmitLinkSpeed / 1_000_000) as u32;
                    }
                    if eth_ip.is_empty() {
                        let mut u = ad.FirstUnicastAddress;
                        while !u.is_null() {
                            // SAFETY: an address in the same buffer; the last one points to nothing.
                            let ua = unsafe { &*u };
                            u = ua.Next;
                            let sa = ua.Address.lpSockaddr;
                            // SAFETY: every address begins with its family.
                            if !sa.is_null() && unsafe { (*sa).sa_family } == AF_INET {
                                let sin = sa as *const SOCKADDR_IN;
                                // SAFETY: the family says that it is a SOCKADDR_IN.
                                let base = unsafe { std::ptr::addr_of!((*sin).sin_addr) }.cast::<u8>();
                                // SAFETY: an IPv4 address has four bytes.
                                let b = unsafe { std::slice::from_raw_parts(base, 4) };
                                eth_ip = copy_wide(
                                    &format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3]),
                                    48,
                                );
                                break;
                            }
                        }
                    }
                } else if ad.IfType == IF_TYPE_IEEE80211 {
                    has_wifi = true;
                    if wifi_name.is_empty() {
                        wifi_name = copy_wide(&unsafe { from_pcwstr(ad.FriendlyName.0) }, 64);
                    }
                }
            }
        }
        if r != ERROR_BUFFER_OVERFLOW.0 {
            break;
        }
    }

    let net = if has_eth && has_wifi {
        NET_BOTH
    } else if has_eth {
        NET_ETH
    } else if has_wifi {
        NET_WIFI
    } else {
        NET_NONE
    };
    let ch = net != NET.get()
        || has_eth != NET_ETH_OK.get()
        || has_wifi != NET_WIFI_OK.get()
        || wifi_name != *SSID.borrow()
        || eth_name != *ETH_NAME.borrow()
        || eth_ip != *ETH_IP.borrow()
        || eth_speed != ETH_SPEED.get();

    NET.set(net);
    NET_ETH_OK.set(has_eth);
    NET_WIFI_OK.set(has_wifi);
    WIFI_Q.set(if has_wifi { 100 } else { 0 });
    *SSID.borrow_mut() = wifi_name;
    *ETH_NAME.borrow_mut() = eth_name;
    *ETH_DESC.borrow_mut() = eth_desc;
    *ETH_IP.borrow_mut() = eth_ip;
    ETH_SPEED.set(eth_speed);
    ch
}

pub const NET_NONE: i32 = 0;
pub const NET_WIFI: i32 = 1;
pub const NET_ETH: i32 = 2;
pub const NET_BOTH: i32 = 3;
pub static NET: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(NET_NONE));
/// NET_ETH is a constant (= 2), hence this name.
pub static NET_ETH_OK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static SSID: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static ETH_NAME: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static ETH_DESC: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static ETH_IP: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static ETH_SPEED: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0));
pub static NET_NOTIFY: SyncCell<Cell<HANDLE>> = SyncCell::new(Cell::new(HANDLE(std::ptr::null_mut())));
