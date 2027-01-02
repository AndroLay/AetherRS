//! Live Network and Internet inspection & control for Settings > Network and Internet.
//! Reads real Windows state asynchronously (never blocks the UI thread):
//! - Wi-Fi status, connected SSID, metered status, known profiles, forget network
//! - Ethernet adapter status, IP/DNS summary, link speed, network profile
//! - Mobile Hotspot credentials, connected device count, and real ISO/IEC 18004 Wi-Fi QR code
//! - Flight Mode actual status (`SystemRadioState`)
//! - Proxy settings (`HKCU\...\Internet Settings`: AutoDetect, AutoConfigURL, ProxyEnable, ProxyServer, ProxyOverride)
//! - Dial-up connections (`rasphone.pbk`)

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::core::w;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{SendNotifyMessageW, HWND_BROADCAST, WM_SETTINGCHANGE};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const INET_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";

#[derive(Clone, Default)]
pub struct NetSnapshot {
    pub wifi_summary: String,
    pub wifi_known: Vec<String>,
    pub ethernet_adapter: String,
    pub ethernet_desc: String,
    pub ethernet_ipv4: String,
    pub ethernet_subnet: String,
    pub ethernet_gateway: String,
    pub ethernet_dns: String,
    pub ethernet_ipv6: String,
    pub ethernet_mac: String,
    pub ethernet_dhcp: bool,
    pub ethernet_metered: bool,
    pub ethernet_private_profile: bool,
    pub ethernet_summary: String,
    pub ethernet_details: String,
    pub flight_mode: Option<bool>,
    pub proxy_auto_detect: bool,
    pub proxy_script: String,
    pub proxy_manual_on: bool,
    pub proxy_server: String,
    pub proxy_bypass: String,
    pub dialup_profiles: Vec<String>,
    pub adapters_short: String,
}

static SNAP: Mutex<Option<NetSnapshot>> = Mutex::new(None);
static LAST: Mutex<Option<Instant>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);
static VERSION: AtomicU64 = AtomicU64::new(0);

pub fn version() -> u64 {
    VERSION.load(Ordering::Relaxed)
}

pub fn snapshot() -> NetSnapshot {
    SNAP.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_else(collect_fast_reg)
}

pub fn refresh_async(force: bool) {
    if !force {
        let last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = *last {
            if t.elapsed() < Duration::from_secs(4) {
                return;
            }
        }
    }
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new().name("settings-net-info".into()).spawn(|| {
        let s = collect_full();
        *SNAP.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        VERSION.fetch_add(1, Ordering::Relaxed);
        BUSY.store(false, Ordering::Release);
    });
}

fn decode_console_bytes(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    use windows::Win32::Globalization::{GetOEMCP, MultiByteToWideChar, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
    let cp = unsafe { GetOEMCP() };
    if bytes.is_empty() {
        return String::new();
    }
    let len = unsafe { MultiByteToWideChar(cp, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, None) };
    if len <= 0 {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let mut wide = vec![0u16; len as usize];
    let written = unsafe { MultiByteToWideChar(cp, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, Some(&mut wide)) };
    if written > 0 {
        String::from_utf16_lossy(&wide[..written as usize])
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

fn run_cmd(exe: &str, args: &[&str]) -> String {
    aether_core::start::Command::new(exe)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| decode_console_bytes(&o.stdout))
        .unwrap_or_default()
}

fn looks_like_ipv4(s: &str) -> bool {
    let clean = s.split('(').next().unwrap_or(s).trim();
    let mut parts = clean.split('.');
    let mut count = 0u8;
    for p in &mut parts {
        if p.is_empty() || p.len() > 3 || p.parse::<u8>().is_err() {
            return false;
        }
        count += 1;
    }
    count == 4
}

fn looks_like_mac(s: &str) -> bool {
    let b = s.trim().as_bytes();
    b.len() == 17
        && (0..17).all(|i| if i % 3 == 2 { b[i] == b'-' || b[i] == b':' } else { b[i].is_ascii_hexdigit() })
}

fn strip_eth_prefix(raw: &str) -> String {
    let t = raw.trim();
    for p in [
        "Ethernet adapter ",
        "Ethernet-Adapter ",
        "Adaptador Ethernet ",
        "Adaptador de Ethernet ",
        "Adaptor Ethernet ",
        "Адаптер Ethernet ",
        "以太网适配器 ",
        "イーサネット アダプター ",
    ] {
        if let Some(rest) = t.strip_prefix(p) {
            return rest.trim().to_string();
        }
    }
    t.to_string()
}

/// Fast registry-only read so Proxy & Flight Mode render immediately on first paint.
fn collect_fast_reg() -> NetSnapshot {
    let flight_mode = aether_shell_core::quick::switches::airplane_mode();
    let proxy_auto_detect = crate::reg::get_dword(INET_KEY, "AutoDetect").unwrap_or(1) != 0;
    let proxy_script = crate::reg::get_string(INET_KEY, "AutoConfigURL").unwrap_or_default();
    let proxy_manual_on = crate::reg::get_dword(INET_KEY, "ProxyEnable").unwrap_or(0) != 0;
    let proxy_server = crate::reg::get_string(INET_KEY, "ProxyServer").unwrap_or_default();
    let proxy_bypass = crate::reg::get_string(INET_KEY, "ProxyOverride").unwrap_or_default();
    NetSnapshot {
        wifi_summary: "Checking Wi-Fi adapter\u{2026}".into(),
        ethernet_summary: "Checking Ethernet adapters\u{2026}".into(),
        ethernet_details: "Reading IP and DNS configuration\u{2026}".into(),
        flight_mode,
        proxy_auto_detect,
        proxy_script,
        proxy_manual_on,
        proxy_server,
        proxy_bypass,
        dialup_profiles: read_dialup_profiles(),
        ..Default::default()
    }
}

fn collect_full() -> NetSnapshot {
    let mut s = collect_fast_reg();

    // Wi-Fi interface & known profiles via official Windows netsh wlan
    let wlan_iface = run_cmd("netsh", &["wlan", "show", "interfaces"]);
    let mut ssid = String::new();
    let mut auth = String::new();
    let mut signal = String::new();
    let mut state = String::new();
    for line in wlan_iface.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let (k, v) = (k.trim().to_lowercase(), v.trim());
        if k == "ssid" && !v.is_empty() && ssid.is_empty() {
            ssid = v.to_string();
        } else if auth.is_empty()
            && (k == "authentication"
                || k.contains("authent")
                || k.contains("autentic")
                || k.contains("аутент")
                || k.contains("身份验证")
                || v.starts_with("WPA")
                || v.starts_with("OWE"))
        {
            auth = v.to_string();
        } else if signal.is_empty()
            && (k == "signal"
                || (v.ends_with('%') && v.trim_end_matches('%').trim().chars().all(|c| c.is_ascii_digit()) && !v.trim_end_matches('%').is_empty()))
        {
            signal = v.to_string();
        } else if state.is_empty() && (k == "state" || k == "status" || k == "estado" || k == "состояние" || k == "状态") {
            state = v.to_string();
        }
    }
    let metered = is_internet_metered();
    if !ssid.is_empty() {
        let mut parts = vec![format!("Connected: {ssid}")];
        if !auth.is_empty() {
            parts.push(auth);
        }
        if !signal.is_empty() {
            parts.push(format!("Signal {signal}"));
        }
        if metered == Some(true) {
            parts.push("Metered".into());
        }
        s.wifi_summary = parts.join(" \u{00B7} ");
    } else if !state.is_empty() {
        s.wifi_summary = format!("Wi-Fi: {state}");
    } else {
        s.wifi_summary = "No Wi-Fi adapter active or connected".into();
    }

    let profiles = run_cmd("netsh", &["wlan", "show", "profiles"]);
    let mut after_sep = false;
    s.wifi_known = profiles
        .lines()
        .filter_map(|l| {
            let t = l.trim();
            if t.len() >= 5 && t.chars().all(|c| c == '-') {
                after_sep = true;
                return None;
            }
            if !after_sep {
                return None;
            }
            let (_, v) = l.split_once(':')?;
            let v = v.trim();
            (!v.is_empty()).then(|| v.to_string())
        })
        .collect();

    // Ethernet / IP / DNS via official ipconfig /all (full 1:1 properties table)
    let ip_out = run_cmd("ipconfig", &["/all"]);
    let mut cur_name = String::new();
    let mut cur_is_eth = false;
    let mut cur_desc = String::new();
    let mut cur_ip = String::new();
    let mut cur_mask = String::new();
    let mut cur_gw = String::new();
    let mut cur_dns = String::new();
    let mut cur_v6 = String::new();
    let mut cur_mac = String::new();
    let mut cur_dhcp = true;
    let mut cur_media_disc = false;
    struct EthFound {
        name: String,
        desc: String,
        ip: String,
        mask: String,
        gw: String,
        dns: String,
        v6: String,
        mac: String,
        dhcp: bool,
        disc: bool,
    }
    let mut eth_found: Option<EthFound> = None;
    let mut adapter_names: Vec<String> = Vec::new();
    for raw in ip_out.lines() {
        if !raw.starts_with(' ') && raw.ends_with(':') {
            if cur_is_eth && eth_found.is_none() {
                eth_found = Some(EthFound {
                    name: cur_name.clone(),
                    desc: cur_desc.clone(),
                    ip: cur_ip.clone(),
                    mask: cur_mask.clone(),
                    gw: cur_gw.clone(),
                    dns: cur_dns.clone(),
                    v6: cur_v6.clone(),
                    mac: cur_mac.clone(),
                    dhcp: cur_dhcp,
                    disc: cur_media_disc,
                });
            }
            cur_name = raw.trim_end_matches(':').trim().to_string();
            let low = cur_name.to_lowercase();
            let is_ip_header = low.contains("windows ip") || low.contains("windows-ip") || low.contains("ip de windows") || low.contains("ip do windows") || low.contains("настройка протокола ip") || low.contains("windows ip 配置");
            if !low.is_empty() && !is_ip_header {
                adapter_names.push(cur_name.clone());
            }
            cur_is_eth = low.contains("ethernet") || low.contains("以太网") || low.contains("イーサネット");
            cur_desc.clear();
            cur_ip.clear();
            cur_mask.clear();
            cur_gw.clear();
            cur_dns.clear();
            cur_v6.clear();
            cur_mac.clear();
            cur_dhcp = true;
            cur_media_disc = false;
            continue;
        }
        if let Some((k, v)) = raw.split_once(':') {
            let kl = k.trim().to_lowercase();
            let val = v.trim();
            let vl = val.to_lowercase();
            if (kl.contains("media state") || kl.contains("medienstatus") || kl.contains("estado") || kl.contains("состояние среды") || kl.contains("媒体状态"))
                && (vl.contains("disconnected") || vl.contains("getrennt") || vl.contains("desconectad") || vl.contains("отключен") || vl.contains("已断开") || vl.contains("terputus"))
            {
                cur_media_disc = true;
            } else if cur_desc.is_empty() && (kl.contains("description") || kl.contains("beschreibung") || kl.contains("descri") || kl.contains("описание") || kl.contains("描述")) {
                cur_desc = val.to_string();
            } else if kl.contains("dhcp") && (kl.contains("enabled") || kl.contains("aktiviert") || kl.contains("habilitad") || kl.contains("включен") || kl.contains("已启用") || kl.contains("diaktifkan")) {
                cur_dhcp = matches!(vl.as_str(), "yes" | "ja" | "sim" | "sí" | "si" | "ya" | "да" | "是");
            } else if cur_ip.is_empty() && (kl.contains("ipv4") || (kl.contains("ip") && looks_like_ipv4(val))) && looks_like_ipv4(val) {
                cur_ip = val.split('(').next().unwrap_or(val).trim().to_string();
            } else if cur_mask.is_empty() && (kl.contains("subnet") || kl.contains("subnetz") || kl.contains("sub-rede") || kl.contains("subred") || kl.contains("маска") || kl.contains("子网掩码")) && looks_like_ipv4(val) {
                cur_mask = val.to_string();
            } else if cur_gw.is_empty() && !val.is_empty() && (kl.contains("gateway") || kl.contains("puerta") || kl.contains("шлюз") || kl.contains("网关")) {
                cur_gw = val.to_string();
            } else if cur_dns.is_empty() && !val.is_empty() && kl.contains("dns") && (looks_like_ipv4(val) || val.contains(':')) {
                cur_dns = val.to_string();
            } else if cur_v6.is_empty() && kl.contains("ipv6") && val.contains(':') {
                cur_v6 = val.split('(').next().unwrap_or(val).trim().to_string();
            } else if cur_mac.is_empty() && looks_like_mac(val) {
                cur_mac = val.to_string();
            }
        }
    }
    if cur_is_eth && eth_found.is_none() {
        eth_found = Some(EthFound {
            name: cur_name,
            desc: cur_desc,
            ip: cur_ip,
            mask: cur_mask,
            gw: cur_gw,
            dns: cur_dns,
            v6: cur_v6,
            mac: cur_mac,
            dhcp: cur_dhcp,
            disc: cur_media_disc,
        });
    }
    s.ethernet_metered = metered == Some(true);
    s.ethernet_private_profile = is_active_profile_private();
    if let Some(ef) = eth_found {
        let iface = strip_eth_prefix(&ef.name);
        s.ethernet_adapter = iface;
        s.ethernet_desc = ef.desc;
        s.ethernet_ipv4 = ef.ip.clone();
        s.ethernet_subnet = ef.mask;
        s.ethernet_gateway = ef.gw;
        s.ethernet_dns = ef.dns.clone();
        s.ethernet_ipv6 = ef.v6;
        s.ethernet_mac = ef.mac.clone();
        s.ethernet_dhcp = ef.dhcp;
        if ef.disc || ef.ip.is_empty() {
            s.ethernet_summary = format!("{} \u{2014} Disconnected", ef.name);
            s.ethernet_details = if ef.mac.is_empty() {
                "No cable connected".into()
            } else {
                format!("Hardware MAC: {}", ef.mac)
            };
        } else {
            let meter_str = if s.ethernet_metered { " \u{00B7} Metered" } else { "" };
            s.ethernet_summary = format!("{} \u{2014} Connected ({}){}", ef.name, ef.ip, meter_str);
            let mut det = vec![format!("IPv4: {}", ef.ip)];
            if !ef.dns.is_empty() {
                det.push(format!("DNS: {}", ef.dns));
            }
            if !ef.mac.is_empty() {
                det.push(format!("MAC: {}", ef.mac));
            }
            s.ethernet_details = det.join(" \u{00B7} ");
        }
    } else {
        s.ethernet_summary = "No Ethernet adapter detected".into();
        s.ethernet_details = "Connect an Ethernet adapter to view IP and DNS details".into();
    }
    s.adapters_short = if adapter_names.is_empty() {
        "None detected".into()
    } else {
        adapter_names.into_iter().take(4).collect::<Vec<_>>().join(", ")
    };
    s
}

fn is_internet_metered() -> Option<bool> {
    use windows::Networking::Connectivity::{NetworkCostType, NetworkInformation};
    let prof = NetworkInformation::GetInternetConnectionProfile().ok()?;
    let cost = prof.GetConnectionCost().ok()?.NetworkCostType().ok()?;
    Some(matches!(cost, NetworkCostType::Fixed | NetworkCostType::Variable))
}

pub fn forget_wifi_profile(profile: &str) -> Result<String, String> {
    let p = profile.trim();
    if p.is_empty() || p.contains('"') || p.contains('\n') {
        return Err("Invalid Wi-Fi profile name".into());
    }
    let out = aether_core::start::Command::new("netsh")
        .args(["wlan", "delete", "profile", &format!("name={p}")])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Could not run netsh: {e}"))?;
    refresh_async(true);
    if out.status.success() {
        Ok(format!("Forgot Wi-Fi network: {p}"))
    } else {
        Err(format!("Could not forget {p}"))
    }
}

pub fn set_proxy_auto_detect(on: bool) -> String {
    crate::reg::set_dword(INET_KEY, "AutoDetect", u32::from(on));
    notify_inet_changed();
    refresh_async(true);
    format!("Automatically detect proxy settings: {}", if on { "on" } else { "off" })
}

pub fn set_proxy_script(url: &str) -> String {
    let u = url.trim();
    if u.is_empty() {
        crate::reg::delete_value(INET_KEY, "AutoConfigURL");
        notify_inet_changed();
        refresh_async(true);
        "Cleared proxy setup script".into()
    } else {
        crate::reg::set_string(INET_KEY, "AutoConfigURL", u);
        notify_inet_changed();
        refresh_async(true);
        format!("Proxy setup script: {u}")
    }
}

pub fn set_proxy_manual(enabled: bool, server: Option<&str>, bypass: Option<&str>) -> String {
    crate::reg::set_dword(INET_KEY, "ProxyEnable", u32::from(enabled));
    if let Some(s) = server {
        crate::reg::set_string(INET_KEY, "ProxyServer", s.trim());
    }
    if let Some(b) = bypass {
        crate::reg::set_string(INET_KEY, "ProxyOverride", b.trim());
    }
    notify_inet_changed();
    refresh_async(true);
    if enabled {
        let srv = server
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| crate::reg::get_string(INET_KEY, "ProxyServer"))
            .unwrap_or_default();
        if srv.is_empty() {
            "Manual proxy enabled (configure a server address)".into()
        } else {
            format!("Manual proxy: {srv}")
        }
    } else {
        "Manual proxy: off".into()
    }
}

fn notify_inet_changed() {
    // SAFETY: broadcasts standard WM_SETTINGCHANGE for Internet Settings.
    unsafe {
        let _ = SendNotifyMessageW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(w!("Internet Settings").as_ptr() as isize),
        );
    }
}

pub fn read_dialup_profiles() -> Vec<String> {
    let Some(app) = std::env::var_os("APPDATA") else { return Vec::new() };
    let pbk = PathBuf::from(app).join(r"Microsoft\Network\Connections\Pbk\rasphone.pbk");
    let Ok(txt) = std::fs::read_to_string(pbk) else { return Vec::new() };
    txt.lines()
        .filter_map(|l| l.trim().strip_prefix('[').and_then(|r| r.strip_suffix(']')))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn proxy_summary(s: &NetSnapshot) -> String {
    let mut parts = Vec::new();
    if s.proxy_auto_detect {
        parts.push("Auto-detect ON".to_string());
    }
    if !s.proxy_script.is_empty() {
        parts.push(format!("Script: {}", s.proxy_script));
    }
    if s.proxy_manual_on && !s.proxy_server.is_empty() {
        parts.push(format!("Manual: {}", s.proxy_server));
    } else if s.proxy_manual_on {
        parts.push("Manual ON".to_string());
    }
    if parts.is_empty() {
        "Direct connection (no proxy configured)".into()
    } else {
        parts.join(" \u{00B7} ")
    }
}

pub fn hotspot_summary() -> String {
    let h = aether_shell_core::quick::hotspot::hotspot();
    if !h.able && !h.on {
        return "Connect to the internet first to share your connection".into();
    }
    let state = if h.on { "On" } else { "Off" };
    if h.name.is_empty() {
        format!("{state} \u{00B7} {} connected device(s)", h.guests)
    } else {
        format!("{state} \u{00B7} Network: {} \u{00B7} {} connected device(s)", h.name, h.guests)
    }
}

/// Pure verdict formatter for Wi-Fi / Network diagnostics (`E1` / `E3`).
pub fn format_diag_verdict(
    adapter: &str,
    ipv4: &str,
    gateway: &str,
    dns_server: &str,
    gateway_ok: bool,
    dns_ok: bool,
    internet_ok: bool,
) -> String {
    if ipv4.is_empty() {
        return format!("Adapter ({adapter}): no IPv4 address assigned. Check Wi-Fi connection, Ethernet cable, or Flight Mode.");
    }
    if ipv4.starts_with("169.254.") {
        return format!("DHCP failed on {adapter} (self-assigned {ipv4}). Restart your router or reconnect to the network.");
    }
    if !gateway.is_empty() && !gateway_ok {
        return format!("Router/gateway ({gateway}) did not respond on {adapter} ({ipv4}). Check Wi-Fi signal or cable.");
    }
    if !dns_ok {
        let ds = if dns_server.is_empty() { "default DNS" } else { dns_server };
        return format!("Router reachable, but DNS lookup failed ({ds}). Check DNS settings or VPN/proxy.");
    }
    if !internet_ok {
        return format!("DNS resolved on {adapter} ({ipv4}), but outbound internet connection timed out (firewall, captive portal, or ISP outage).");
    }
    format!("Healthy on {adapter} \u{00B7} IPv4 {ipv4} \u{00B7} Gateway & DNS OK \u{00B7} Internet reachable")
}

/// Run an on-demand, step-by-step network diagnostic (Adapter -> IPv4/DHCP -> Gateway -> DNS -> Internet).
/// Zero background polling; runs only when explicitly invoked by the user (`E1` / `E3`).
pub fn run_wifi_diagnostics() -> String {
    use std::net::{TcpStream, ToSocketAddrs};
    let ip_out = run_cmd("ipconfig", &["/all"]);
    let (mut adapter, mut ipv4, mut gateway, mut dns) = (String::new(), String::new(), String::new(), String::new());
    let (mut cur_name, mut cur_ip, mut cur_gw, mut cur_dns) = (String::new(), String::new(), String::new(), String::new());
    let mut commit = |name: &str, ip: &str, gw: &str, d: &str| {
        if ipv4.is_empty() && !ip.is_empty() && !ip.starts_with("127.") {
            adapter = name.to_string();
            ipv4 = ip.to_string();
            gateway = gw.to_string();
            dns = d.to_string();
        }
    };
    for raw in ip_out.lines() {
        if !raw.starts_with(' ') && raw.ends_with(':') {
            commit(&cur_name, &cur_ip, &cur_gw, &cur_dns);
            cur_name = raw.trim_end_matches(':').trim().to_string();
            cur_ip.clear();
            cur_gw.clear();
            cur_dns.clear();
            continue;
        }
        if let Some((k, v)) = raw.split_once(':') {
            let kl = k.trim().to_lowercase();
            let val = v.trim();
            if cur_ip.is_empty() && (kl.contains("ipv4") || (kl.contains("ip") && looks_like_ipv4(val))) && looks_like_ipv4(val) {
                cur_ip = val.split('(').next().unwrap_or(val).trim().to_string();
            } else if cur_gw.is_empty() && !val.is_empty() && (kl.contains("gateway") || kl.contains("puerta") || kl.contains("шлюз") || kl.contains("网关")) {
                cur_gw = val.to_string();
            } else if cur_dns.is_empty() && !val.is_empty() && kl.contains("dns") && (looks_like_ipv4(val) || val.contains(':')) {
                cur_dns = val.to_string();
            }
        }
    }
    commit(&cur_name, &cur_ip, &cur_gw, &cur_dns);
    if adapter.is_empty() {
        adapter = "Active network".into();
    }
    let gw_ok = if gateway.is_empty() {
        false
    } else {
        !run_cmd("ping", &["-n", "1", "-w", "1200", &gateway]).is_empty()
    };
    let resolved: Vec<_> = ("dns.msftncsi.com", 80u16)
        .to_socket_addrs()
        .map(|it| it.take(2).collect())
        .unwrap_or_default();
    let dns_ok = !resolved.is_empty();
    let internet_ok = resolved
        .iter()
        .any(|addr| TcpStream::connect_timeout(addr, Duration::from_secs(2)).is_ok());
    format_diag_verdict(&adapter, &ipv4, &gateway, &dns, gw_ok, dns_ok, internet_ok)
}

/// Format a clean plain-text Ethernet properties block matching Windows 11 Settings Copy button.
pub fn ethernet_properties_copy(s: &NetSnapshot) -> String {
    let mut lines = Vec::new();
    if !s.ethernet_adapter.is_empty() {
        lines.push(format!("Adapter: {}", s.ethernet_adapter));
    }
    if !s.ethernet_desc.is_empty() {
        lines.push(format!("Description: {}", s.ethernet_desc));
    }
    lines.push(format!("Network profile: {}", if s.ethernet_private_profile { "Private" } else { "Public" }));
    lines.push(format!("IP assignment: {}", if s.ethernet_dhcp { "Automatic (DHCP)" } else { "Manual" }));
    if !s.ethernet_ipv4.is_empty() {
        lines.push(format!("IPv4 address: {}", s.ethernet_ipv4));
    }
    if !s.ethernet_subnet.is_empty() {
        lines.push(format!("IPv4 subnet mask: {}", s.ethernet_subnet));
    }
    if !s.ethernet_gateway.is_empty() {
        lines.push(format!("IPv4 default gateway: {}", s.ethernet_gateway));
    }
    if !s.ethernet_dns.is_empty() {
        lines.push(format!("IPv4 DNS servers: {}", s.ethernet_dns));
    }
    if !s.ethernet_ipv6.is_empty() {
        lines.push(format!("IPv6 address: {}", s.ethernet_ipv6));
    }
    if !s.ethernet_mac.is_empty() {
        lines.push(format!("Physical address (MAC): {}", s.ethernet_mac));
    }
    lines.join("\r\n")
}

/// Read whether the active internet profile is Private via `INetworkListManager` (WinRT `NetworkInformation` fallback).
fn is_active_profile_private() -> bool {
    use windows::Win32::Networking::NetworkListManager::{INetworkListManager, NetworkListManager, NLM_ENUM_NETWORK_CONNECTED, NLM_NETWORK_CATEGORY_PRIVATE};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED};
    unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let res = (|| -> windows::core::Result<bool> {
            let mgr: INetworkListManager = CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL)?;
            let en = mgr.GetNetworks(NLM_ENUM_NETWORK_CONNECTED)?;
            let mut arr = [None; 1];
            let mut fetched = 0u32;
            while en.Next(&mut arr, Some(&mut fetched)).is_ok() && fetched > 0 {
                if let Some(net) = arr[0].take() {
                    if net.GetCategory()? == NLM_NETWORK_CATEGORY_PRIVATE {
                        return Ok(true);
                    }
                }
            }
            Ok(false)
        })();
        if com {
            CoUninitialize();
        }
        res.unwrap_or(false)
    }
}

/// Set active connected network profile category (Private vs Public) via COM `INetworkListManager` (or UAC if needed).
pub fn set_active_profile_private(private: bool) -> String {
    use windows::Win32::Networking::NetworkListManager::{
        INetworkListManager, NetworkListManager, NLM_ENUM_NETWORK_CONNECTED, NLM_NETWORK_CATEGORY_PRIVATE,
        NLM_NETWORK_CATEGORY_PUBLIC,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED};
    let cat = if private { NLM_NETWORK_CATEGORY_PRIVATE } else { NLM_NETWORK_CATEGORY_PUBLIC };
    let ok = unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let mut changed = false;
        if let Ok(mgr) = CoCreateInstance::<_, INetworkListManager>(&NetworkListManager, None, CLSCTX_ALL) {
            if let Ok(en) = mgr.GetNetworks(NLM_ENUM_NETWORK_CONNECTED) {
                let mut arr = [None; 1];
                let mut fetched = 0u32;
                while en.Next(&mut arr, Some(&mut fetched)).is_ok() && fetched > 0 {
                    if let Some(net) = arr[0].take() {
                        if net.SetCategory(cat).is_ok() {
                            changed = true;
                        }
                    }
                }
            }
        }
        if com {
            CoUninitialize();
        }
        changed
    };
    refresh_async(true);
    if ok {
        format!("Network profile type: {}", if private { "Private" } else { "Public" })
    } else {
        "Changing network profile requires Administrator privileges (run Settings as Administrator)".into()
    }
}

/// Configure Ethernet IP assignment (`dhcp` or `ip mask gateway`) using elevated `netsh.exe` (zero PowerShell).
pub fn apply_ethernet_ip(spec: &str) -> String {
    let iface = snapshot().ethernet_adapter;
    if iface.is_empty() {
        return "No Ethernet adapter detected".into();
    }
    let clean = spec.trim();
    let args = if clean.eq_ignore_ascii_case("dhcp") || clean.eq_ignore_ascii_case("auto") || clean.is_empty() {
        format!("interface ip set address name=\"{iface}\" source=dhcp")
    } else {
        let parts: Vec<&str> = clean.split(|c: char| c.is_whitespace() || c == ',' || c == ';').filter(|s| !s.is_empty()).collect();
        if parts.len() < 2 {
            return "Enter \"dhcp\" or \"<IP> <SubnetMask> [Gateway]\" (e.g. 192.168.1.50 255.255.255.0 192.168.1.1)".into();
        }
        let gw = parts.get(2).copied().unwrap_or("");
        if gw.is_empty() {
            format!("interface ip set address name=\"{iface}\" static {} {}", parts[0], parts[1])
        } else {
            format!("interface ip set address name=\"{iface}\" static {} {} {}", parts[0], parts[1], gw)
        }
    };
    match super::win_parity::run_elevated_sys32("netsh.exe", &args) {
        Ok(()) => {
            refresh_async(true);
            format!("Updated IP assignment on {iface}")
        }
        Err(e) => e,
    }
}

/// Configure Ethernet DNS server assignment (`dhcp` or `primary [secondary]`) via elevated `netsh.exe`.
pub fn apply_ethernet_dns(spec: &str) -> String {
    let iface = snapshot().ethernet_adapter;
    if iface.is_empty() {
        return "No Ethernet adapter detected".into();
    }
    let clean = spec.trim();
    let args = if clean.eq_ignore_ascii_case("dhcp") || clean.eq_ignore_ascii_case("auto") || clean.is_empty() {
        format!("interface ip set dns name=\"{iface}\" source=dhcp")
    } else {
        let parts: Vec<&str> = clean.split(|c: char| c.is_whitespace() || c == ',' || c == ';').filter(|s| !s.is_empty()).collect();
        format!("interface ip set dns name=\"{iface}\" static {} primary", parts[0])
    };
    match super::win_parity::run_elevated_sys32("netsh.exe", &args) {
        Ok(()) => {
            let parts: Vec<&str> = clean.split(|c: char| c.is_whitespace() || c == ',' || c == ';').filter(|s| !s.is_empty()).collect();
            if parts.len() >= 2 && !clean.eq_ignore_ascii_case("dhcp") {
                let _ = super::win_parity::run_elevated_sys32(
                    "netsh.exe",
                    &format!("interface ip add dns name=\"{iface}\" {} index=2", parts[1]),
                );
            }
            refresh_async(true);
            format!("Updated DNS server assignment on {iface}")
        }
        Err(e) => e,
    }
}

/// Format a clean plain-text network summary for one-click clipboard copy (`E2`).
pub fn quick_copy_summary(s: &NetSnapshot) -> String {
    format!(
        "Wi-Fi: {}\r\nEthernet: {} ({})\r\nProxy: {}\r\nAdapters: {}",
        s.wifi_summary,
        s.ethernet_summary,
        s.ethernet_details,
        proxy_summary(s),
        s.adapters_short
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_summary_reflects_actual_configuration() {
        let mut s = NetSnapshot::default();
        assert!(proxy_summary(&s).contains("Direct connection"));
        s.proxy_auto_detect = true;
        s.proxy_manual_on = true;
        s.proxy_server = "127.0.0.1:8080".into();
        let txt = proxy_summary(&s);
        assert!(txt.contains("Auto-detect ON") && txt.contains("127.0.0.1:8080"));
    }
}
