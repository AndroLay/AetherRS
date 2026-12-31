//! Asks Windows about the Wi-Fi: the connection, the networks nearby, the address. Runs on the worker, except
//! `current_ssid`.

use std::cell::Cell;
use std::ffi::{CStr, c_void};
use windows::Win32::Globalization::{
    CP_ACP, CP_UTF8, MB_ERR_INVALID_CHARS, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar,
};
use windows::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GET_ADAPTERS_ADDRESSES_FLAGS,
    GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::NetworkManagement::WiFi::{
    DOT11_BSS_TYPE, DOT11_SSID, WLAN_AVAILABLE_NETWORK, WLAN_AVAILABLE_NETWORK_CONNECTED,
    WLAN_AVAILABLE_NETWORK_HAS_PROFILE, WLAN_AVAILABLE_NETWORK_LIST, WLAN_BSS_ENTRY, WLAN_BSS_LIST,
    WLAN_CONNECTION_ATTRIBUTES, WLAN_CONNECTION_PARAMETERS, WLAN_INTERFACE_INFO_LIST, WLAN_INTF_OPCODE,
    WLAN_NOTIFICATION_CALLBACK, WLAN_OPCODE_VALUE_TYPE, wlan_interface_state_connected,
    wlan_intf_opcode_current_connection,
};
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
use windows::Win32::System::Com::StringFromGUID2;
use aether_core::few::SortFew;
use aether_shell_rt::prelude::*;
use crate::sync::SyncCell;
use crate::wide::from_wide;
use super::portal::needs_sign_in;
use super::state::{Found, Net};

const MAX_NETS: usize = 24;

static G_WLAN: SyncCell<Cell<HMODULE>> = SyncCell::new(Cell::new(HMODULE(std::ptr::null_mut())));

crate::w12_lazy!(G_WLAN, "wlanapi.dll", "WlanOpenHandle", pub(super) fn wlan_open_handle(ver: u32, reserved: *const c_void, negotiated: *mut u32, handle: *mut HANDLE) -> u32, ERROR_NOT_SUPPORTED.0);
crate::w12_lazy!(G_WLAN, "wlanapi.dll", "WlanCloseHandle", pub(super) fn wlan_close_handle(handle: HANDLE, reserved: *const c_void) -> u32, ERROR_NOT_SUPPORTED.0);
crate::w12_lazy!(G_WLAN, "wlanapi.dll", "WlanEnumInterfaces", pub(super) fn wlan_enum_interfaces(handle: HANDLE, reserved: *const c_void, list: *mut *mut WLAN_INTERFACE_INFO_LIST) -> u32, ERROR_NOT_SUPPORTED.0);
crate::w12_lazy!(G_WLAN, "wlanapi.dll", "WlanQueryInterface", pub(super) fn wlan_query_interface(handle: HANDLE, guid: *const GUID, op: WLAN_INTF_OPCODE, reserved: *const c_void, size: *mut u32, data: *mut *mut c_void, vt: *mut WLAN_OPCODE_VALUE_TYPE) -> u32, ERROR_NOT_SUPPORTED.0);
crate::w12_lazy!(G_WLAN, "wlanapi.dll", "WlanGetNetworkBssList", pub(super) fn wlan_get_bss_list(handle: HANDLE, guid: *const GUID, ssid: *const DOT11_SSID, bss_type: DOT11_BSS_TYPE, security: BOOL, reserved: *const c_void, list: *mut *mut WLAN_BSS_LIST) -> u32, ERROR_NOT_SUPPORTED.0);
crate::w12_lazy!(G_WLAN, "wlanapi.dll", "WlanGetAvailableNetworkList", pub(super) fn wlan_get_available(handle: HANDLE, guid: *const GUID, flags: u32, reserved: *const c_void, list: *mut *mut WLAN_AVAILABLE_NETWORK_LIST) -> u32, ERROR_NOT_SUPPORTED.0);
crate::w12_lazy!(G_WLAN, "wlanapi.dll", "WlanRegisterNotification", pub(super) fn wlan_register_notification(handle: HANDLE, source: u32, ignore_dup: BOOL, cb: WLAN_NOTIFICATION_CALLBACK, ctx: *const c_void, reserved: *const c_void, prev: *mut u32) -> u32, ERROR_NOT_SUPPORTED.0);
crate::w12_lazy!(G_WLAN, "wlanapi.dll", "WlanConnect", pub(super) fn wlan_connect(handle: HANDLE, guid: *const GUID, params: *const WLAN_CONNECTION_PARAMETERS, reserved: *const c_void) -> u32, ERROR_NOT_SUPPORTED.0);
crate::w12_lazy!(G_WLAN, "wlanapi.dll", "WlanDisconnect", pub(super) fn wlan_disconnect(handle: HANDLE, guid: *const GUID, reserved: *const c_void) -> u32, ERROR_NOT_SUPPORTED.0);
crate::w12_lazy!(G_WLAN, "wlanapi.dll", "WlanScan", pub(super) fn wlan_scan(handle: HANDLE, guid: *const GUID, ssid: *const DOT11_SSID, raw: *const c_void, reserved: *const c_void) -> u32, ERROR_NOT_SUPPORTED.0);
crate::w12_lazy_void!(G_WLAN, "wlanapi.dll", "WlanFreeMemory", pub(super) fn wlan_free_memory(p: *const c_void));

/// MultiByteToWideChar in two steps (measure, then fill). None on failure.
fn mb_to_wide(cp: u32, flags: u32, bytes: &[u8]) -> Option<Vec<u16>> {
    let fl = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(flags);
    let need = unsafe { MultiByteToWideChar(cp, fl, bytes, None) };
    if need <= 0 {
        return None;
    }
    let mut out = vec![0u16; need as usize];
    let got = unsafe { MultiByteToWideChar(cp, fl, bytes, Some(&mut out[..])) };
    if got <= 0 {
        return None;
    }
    out.truncate(got as usize);
    Some(out)
}

/// SSID: strict UTF-8 first (MB_ERR_INVALID_CHARS), then ANSI. Empty when both fail.
fn ssid_text(s: &DOT11_SSID) -> String {
    let n = (s.uSSIDLength as usize).min(32);
    if n == 0 {
        return String::new();
    }
    let bytes = &s.ucSSID[..n];
    match mb_to_wide(CP_UTF8, MB_ERR_INVALID_CHARS.0, bytes).or_else(|| mb_to_wide(CP_ACP, 0, bytes)) {
        Some(w) => from_wide(&w),
        None => String::new(),
    }
}

/// Is this ASCII C string the same as `name`, case ignored?
unsafe fn pstr_eq_ci(p: *const u8, name: &str) -> bool {
    if p.is_null() {
        return false;
    }
    let c = unsafe { CStr::from_ptr(p.cast()) };
    c.to_bytes().eq_ignore_ascii_case(name.as_bytes())
}

/// The adapter's IPv4 address. AdapterName = the interface GUID "{...}". Empty when there is none.
fn ip_of(g: &GUID) -> String {
    let mut gw = [0u16; 40];
    let glen = unsafe { StringFromGUID2(g, &mut gw[..]) };
    if glen <= 0 {
        return String::new();
    }
    // StringFromGUID2 counts the final NUL; adapter names are ASCII.
    let guid_name = from_wide(&gw[..(glen as usize).saturating_sub(1)]);
    let mut len: u32 = 16384;
    for _ in 0..3 {
        // A Vec<u64> gives the alignment IP_ADAPTER_ADDRESSES_LH needs.
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        let aa = buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        let flags = GET_ADAPTERS_ADDRESSES_FLAGS(
            GAA_FLAG_SKIP_ANYCAST.0 | GAA_FLAG_SKIP_MULTICAST.0 | GAA_FLAG_SKIP_DNS_SERVER.0,
        );
        let r = unsafe { GetAdaptersAddresses(AF_INET.0 as u32, flags, None, Some(aa), &mut len) };
        if WIN32_ERROR(r) == ERROR_SUCCESS {
            let mut cur = aa;
            while !cur.is_null() {
                // SAFETY: an entry of the list that Windows wrote into the buffer; the last one points to nothing.
                let a = unsafe { &*cur };
                if unsafe { pstr_eq_ci(a.AdapterName.0, &guid_name) } {
                    let mut u = a.FirstUnicastAddress;
                    while !u.is_null() {
                        // SAFETY: an address in the same buffer; the last one points to nothing.
                        let ua = unsafe { &*u };
                        let sa = ua.Address.lpSockaddr;
                        // SAFETY: every address begins with its family.
                        if !sa.is_null() && unsafe { (*sa).sa_family.0 } == AF_INET.0 {
                            let sin = sa.cast::<SOCKADDR_IN>();
                            // SAFETY: the family says that it is a SOCKADDR_IN.
                            let b = unsafe {
                                std::ptr::addr_of!((*sin).sin_addr).cast::<[u8; 4]>().read_unaligned()
                            };
                            return format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3]);
                        }
                        u = ua.Next;
                    }
                    return String::new();
                }
                cur = a.Next;
            }
            return String::new();
        }
        if WIN32_ERROR(r) != ERROR_BUFFER_OVERFLOW {
            return String::new();
        }
    }
    String::new()
}

/// Text from a UTF-16 buffer, up to its first NUL.
fn wide_z(w: &[u16]) -> String {
    let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    from_wide(&w[..end])
}

/// A copy of a DOT11_SSID.
fn ssid_copy(s: &DOT11_SSID) -> DOT11_SSID {
    DOT11_SSID {
        uSSIDLength: s.uSSIDLength,
        ucSSID: s.ucSSID,
    }
}

/// The SSID of the connected Wi-Fi (for the notch, net_watch.rs). None when not connected or without WLAN.
pub fn current_ssid() -> Option<String> {
    let mut neg = 0u32;
    let mut h = HANDLE(std::ptr::null_mut());
    // SAFETY: all pointers point to local variables; the handle is closed at the end.
    if unsafe { wlan_open_handle(2, std::ptr::null(), &mut neg, &mut h) } != 0 || h.0.is_null() {
        return None;
    }
    let mut out = None;
    let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
    // SAFETY: WlanEnumInterfaces fills list, and WlanFreeMemory frees it.
    unsafe {
        if wlan_enum_interfaces(h, std::ptr::null(), &mut list) == 0 && !list.is_null() {
            let n = (*list).dwNumberOfItems as usize;
            let base = (*list).InterfaceInfo.as_ptr();
            for i in 0..n {
                let info = &*base.add(i);
                let mut sz = 0u32;
                let mut vt = WLAN_OPCODE_VALUE_TYPE(0);
                let mut data: *mut c_void = std::ptr::null_mut();
                let rc = wlan_query_interface(
                    h,
                    &info.InterfaceGuid,
                    wlan_intf_opcode_current_connection,
                    std::ptr::null(),
                    &mut sz,
                    &mut data,
                    &mut vt,
                );
                if rc == 0 && !data.is_null() {
                    let ca = data.cast::<WLAN_CONNECTION_ATTRIBUTES>();
                    if (*ca).isState.0 == wlan_interface_state_connected.0 {
                        let cs = ssid_copy(&(*ca).wlanAssociationAttributes.dot11Ssid);
                        out = Some(ssid_text(&cs));
                    }
                    wlan_free_memory(data);
                }
                if out.is_some() {
                    break;
                }
            }
            wlan_free_memory(list as *const c_void);
        }
        let _ = wlan_close_handle(h, std::ptr::null());
    }
    out.filter(|s: &String| !s.is_empty())
}

/// Reads the active connection and the networks into `r`.
pub(super) fn read(h: HANDLE, g: &GUID, r: &mut Found) {
    let mut cs = DOT11_SSID {
        uSSIDLength: 0,
        ucSSID: [0u8; 32],
    };
    let mut sz: u32 = 0;
    let mut vt = WLAN_OPCODE_VALUE_TYPE(0);
    let mut data: *mut c_void = std::ptr::null_mut();
    let rc = unsafe {
        wlan_query_interface(
            h,
            g,
            wlan_intf_opcode_current_connection,
            std::ptr::null(),
            &mut sz,
            &mut data,
            &mut vt,
        )
    };
    if WIN32_ERROR(rc) == ERROR_SUCCESS && !data.is_null() {
        let ca = data.cast::<WLAN_CONNECTION_ATTRIBUTES>();
        // SAFETY: Windows' own lists, with the number of entries they say; each is freed once.
        unsafe {
            if (*ca).isState.0 == wlan_interface_state_connected.0 {
                let assoc = &(*ca).wlanAssociationAttributes;
                cs = ssid_copy(&assoc.dot11Ssid);
                r.con = true;
                r.con_ssid = ssid_text(&cs);
                r.con_sig = assoc.wlanSignalQuality as i32;
                r.con_mbps = (assoc.ulRxRate / 1000) as i32; // kbps -> Mbps
                r.con_sec = (*ca).wlanSecurityAttributes.bSecurityEnabled.0 != 0;
                r.need_login = !r.con_sec || needs_sign_in();

                // the band, from the connected access point's frequency
                let mut bl: *mut WLAN_BSS_LIST = std::ptr::null_mut();
                let e = wlan_get_bss_list(
                    h,
                    g,
                    &cs,
                    DOT11_BSS_TYPE(assoc.dot11BssType.0),
                    BOOL(i32::from(r.con_sec)),
                    std::ptr::null(),
                    &mut bl,
                );
                if WIN32_ERROR(e) == ERROR_SUCCESS && !bl.is_null() {
                    let n = (*bl).dwNumberOfItems as usize;
                    let entries = std::slice::from_raw_parts(
                        std::ptr::addr_of!((*bl).wlanBssEntries).cast::<WLAN_BSS_ENTRY>(),
                        n,
                    );
                    if let Some(en) = entries.iter().find(|en| en.dot11Bssid == assoc.dot11Bssid) {
                        let f = en.ulChCenterFrequency; // kHz
                        r.con_band = if f < 3_000_000 {
                            24
                        } else if f < 5_925_000 {
                            5
                        } else {
                            6
                        };
                    }
                    wlan_free_memory(bl as *const c_void);
                }
                r.ip = ip_of(g);
            }
            wlan_free_memory(ca as *const c_void);
        }
    }

    let mut al: *mut WLAN_AVAILABLE_NETWORK_LIST = std::ptr::null_mut();
    let e = WIN32_ERROR(unsafe { wlan_get_available(h, g, 0, std::ptr::null(), &mut al) });
    if e != ERROR_SUCCESS || al.is_null() {
        r.err = if e != ERROR_SUCCESS { e } else { ERROR_GEN_FAILURE };
        return;
    }
    // SAFETY: Windows' own list, with the number of entries it says; it is freed once.
    unsafe {
        let n = (*al).dwNumberOfItems as usize;
        let items = std::slice::from_raw_parts(
            std::ptr::addr_of!((*al).Network).cast::<WLAN_AVAILABLE_NETWORK>(),
            n,
        );
        for a in items {
            if a.dot11Ssid.uSSIDLength == 0 {
                continue; // a hidden network
            }
            if (a.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED) != 0 {
                continue; // shown in the connection card already
            }
            let len = (cs.uSSIDLength as usize).min(32);
            if r.con
                && a.dot11Ssid.uSSIDLength == cs.uSSIDLength
                && a.dot11Ssid.ucSSID[..len] == cs.ucSSID[..len]
            {
                continue;
            }
            let s = ssid_text(&a.dot11Ssid);
            // entries per profile and per SSID become one row
            let pos = r.net.iter().position(|x| x.ssid == s);
            let j = match pos {
                Some(j) => j,
                None => {
                    if r.net.len() >= MAX_NETS {
                        continue;
                    }
                    r.net.push(Net {
                        ssid: s,
                        prof: String::new(),
                        sig: -1,
                        bss: a.dot11BssType.0,
                        sec: false,
                        saved: false,
                    });
                    r.net.len() - 1
                }
            };
            let x = &mut r.net[j];
            let q = a.wlanSignalQuality as i32;
            if q > x.sig {
                x.sig = q;
            }
            if a.bSecurityEnabled.0 != 0 {
                x.sec = true;
            }
            if (a.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE) != 0 && a.strProfileName[0] != 0 && !x.saved {
                x.saved = true;
                x.prof = wide_z(&a.strProfileName);
                x.bss = a.dot11BssType.0;
            }
        }
        wlan_free_memory(al as *const c_void);
    }
    // strongest first (a stable sort)
    r.net.sort_few_by(|a, b| b.sig.cmp(&a.sig));
}
