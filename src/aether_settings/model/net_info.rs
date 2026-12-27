//! Live Network and Internet inspection & control for Settings > Network and Internet.
//! Reads real Windows state asynchronously (never blocks the UI thread):
//! - Wi-Fi status, connected SSID, metered status, known profiles, forget network
//! - Ethernet adapter status, IP/DNS summary, link speed, network profile
//! - Mobile Hotspot credentials, connected device count, and real ISO/IEC 18004 Wi-Fi QR code
//! - Flight Mode actual status (`SystemRadioState`)
//! - Proxy settings (`HKCU\...\Internet Settings`: AutoDetect, AutoConfigURL, ProxyEnable, ProxyServer, ProxyOverride)
//! - Dial-up connections (`rasphone.pbk`)

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::core::w;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{SendNotifyMessageW, HWND_BROADCAST, WM_SETTINGCHANGE};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const INET_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
const RADIO_KEY: &str = r"SYSTEM\CurrentControlSet\Control\RadioManagement";

#[derive(Clone, Default)]
pub struct NetSnapshot {
    pub wifi_summary: String,
    pub wifi_known: Vec<String>,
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

fn run_cmd(exe: &str, args: &[&str]) -> String {
    std::process::Command::new(exe)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// Fast registry-only read so Proxy & Flight Mode render immediately on first paint.
fn collect_fast_reg() -> NetSnapshot {
    let flight_mode = read_flight_mode();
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

pub fn read_flight_mode() -> Option<bool> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD};
    let sub = crate::wide::to_wide_z(RADIO_KEY);
    let val = crate::wide::to_wide_z("SystemRadioState");
    let mut v = 0u32;
    let mut cb = 4u32;
    // SAFETY: read-only registry query into stack u32.
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            crate::wide::pcw(&sub),
            crate::wide::pcw(&val),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut v).cast()),
            Some(&mut cb),
        )
    };
    rc.is_ok().then_some(v == 1)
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
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
        if k == "ssid" && !v.is_empty() && ssid.is_empty() {
            ssid = v.to_string();
        } else if k == "authentication" && auth.is_empty() {
            auth = v.to_string();
        } else if k == "signal" && signal.is_empty() {
            signal = v.to_string();
        } else if k == "state" && state.is_empty() {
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
    s.wifi_known = profiles
        .lines()
        .filter_map(|l| l.split_once(':'))
        .filter(|(k, _)| k.to_ascii_lowercase().contains("user profile"))
        .map(|(_, v)| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .collect();

    // Ethernet / IP / DNS via official ipconfig /all
    let ip_out = run_cmd("ipconfig", &["/all"]);
    let mut cur_name = String::new();
    let mut cur_is_eth = false;
    let mut cur_ip = String::new();
    let mut cur_dns = String::new();
    let mut cur_mac = String::new();
    let mut cur_media_disc = false;
    let mut eth_found: Option<(String, String, String, String, bool)> = None;
    let mut adapter_names: Vec<String> = Vec::new();
    for raw in ip_out.lines() {
        if !raw.starts_with(' ') && raw.ends_with(':') {
            if cur_is_eth && eth_found.is_none() {
                eth_found = Some((cur_name.clone(), cur_ip.clone(), cur_dns.clone(), cur_mac.clone(), cur_media_disc));
            }
            cur_name = raw.trim_end_matches(':').trim().to_string();
            let low = cur_name.to_ascii_lowercase();
            if !low.is_empty() && !low.contains("windows ip") {
                adapter_names.push(cur_name.clone());
            }
            cur_is_eth = low.contains("ethernet");
            cur_ip.clear();
            cur_dns.clear();
            cur_mac.clear();
            cur_media_disc = false;
            continue;
        }
        if let Some((k, v)) = raw.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if kl.contains("media state") && val.to_ascii_lowercase().contains("disconnected") {
                cur_media_disc = true;
            } else if kl.contains("ipv4 address") && cur_ip.is_empty() {
                cur_ip = val.split('(').next().unwrap_or(val).trim().to_string();
            } else if kl.contains("dns servers") && cur_dns.is_empty() {
                cur_dns = val.to_string();
            } else if kl.contains("physical address") && cur_mac.is_empty() {
                cur_mac = val.to_string();
            }
        }
    }
    if cur_is_eth && eth_found.is_none() {
        eth_found = Some((cur_name, cur_ip, cur_dns, cur_mac, cur_media_disc));
    }
    if let Some((name, ip, dns, mac, disc)) = eth_found {
        if disc || ip.is_empty() {
            s.ethernet_summary = format!("{name} \u{2014} Disconnected");
            s.ethernet_details = if mac.is_empty() {
                "No cable connected".into()
            } else {
                format!("Hardware MAC: {mac}")
            };
        } else {
            let meter_str = if metered == Some(true) { " \u{00B7} Metered" } else { "" };
            s.ethernet_summary = format!("{name} \u{2014} Connected ({ip}){meter_str}");
            let mut det = vec![format!("IPv4: {ip}")];
            if !dns.is_empty() {
                det.push(format!("DNS: {dns}"));
            }
            if !mac.is_empty() {
                det.push(format!("MAC: {mac}"));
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
    let out = std::process::Command::new("netsh")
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

/// Generate a genuine ISO/IEC 18004 Wi-Fi QR code PNG from active Windows Mobile Hotspot credentials.
/// Refuses to produce a placeholder when SSID or password is unavailable.
pub fn generate_hotspot_qr_png() -> Result<PathBuf, String> {
    let h = crate::shell::qs_link::hotspot();
    if h.name.trim().is_empty() || h.password.trim().is_empty() {
        return Err("Mobile Hotspot credentials are not available yet. Enable or configure Mobile Hotspot first.".into());
    }
    let payload = crate::tools::qr::wifi_payload(h.name.trim(), &h.password, false);
    let qr = crate::tools::qr::encode_qr(&payload)?;
    let img = qr.render_bgra(10);
    let path = std::env::temp_dir().join("AetherRS-Hotspot-QR.png");
    crate::tools::img::encode_png_file(&path, &img)?;
    Ok(path)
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
    let h = crate::shell::qs_link::hotspot();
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
            let kl = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if kl.contains("ipv4 address") && cur_ip.is_empty() {
                cur_ip = val.split('(').next().unwrap_or(val).trim().to_string();
            } else if kl.contains("default gateway") && cur_gw.is_empty() && !val.is_empty() {
                cur_gw = val.to_string();
            } else if kl.contains("dns servers") && cur_dns.is_empty() && !val.is_empty() {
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
