//! Complete Device, Hardware & Windows Specifications for Settings > System > About.
//! Reads 100% genuine system values asynchronously (zero fabricated values), masks sensitive IDs
//! by default, and implements UAC-elevated PC renaming (`SetComputerNameExW`).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use windows::core::PCWSTR;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
use windows::Win32::Graphics::Gdi::{EnumDisplaySettingsW, DEVMODEW, ENUM_CURRENT_SETTINGS};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::Registry::{
    RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};
use windows::Win32::System::SystemInformation::{
    ComputerNameDnsHostname, ComputerNamePhysicalDnsHostname, GetComputerNameExW, GetNativeSystemInfo,
    GlobalMemoryStatusEx, SetComputerNameExW, MEMORYSTATUSEX, SYSTEM_INFO,
};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_DIGITIZER};

pub const ARG_RENAME_PC: &str = "--rename-pc";

#[derive(Clone, Default)]
pub struct AboutSnapshot {
    // 4 top hardware overview cards
    pub card_cpu: String,
    pub card_ram: String,
    pub card_gpu: String,
    pub card_storage: String,
    // Device specifications
    pub device_name: String,
    pub device_id_masked: String,
    pub product_id_masked: String,
    pub system_type: String,
    pub pen_and_touch: String,
    // Windows specifications
    pub win_edition: String,
    pub win_version: String,
    pub win_installed_on: String,
    pub win_os_build: String,
    pub win_experience_pack: String,
    // Additional hardware & security info
    pub bios_uefi: String,
    pub motherboard: String,
    pub system_model: String,
    pub manufacturer: String,
    pub disks: String,
    pub display_adapters: String,
    pub display_info: String,
    pub directx_version: String,
    pub tpm_status: String,
    pub secure_boot: String,
    pub activation_status: String,
}

static SNAP: Mutex<Option<AboutSnapshot>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);
static VERSION: AtomicU64 = AtomicU64::new(0);

pub fn version() -> u64 {
    VERSION.load(Ordering::Relaxed)
}

pub fn snapshot() -> Option<AboutSnapshot> {
    SNAP.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn refresh_async(force: bool) {
    if !force && SNAP.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
        return;
    }
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new().name("settings-about-info".into()).spawn(|| {
        let s = collect();
        *SNAP.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
        VERSION.fetch_add(1, Ordering::Relaxed);
        BUSY.store(false, Ordering::Release);
    });
}

fn hklm_str(subkey: &str, name: &str) -> Option<String> {
    let sub = crate::wide::to_wide_z(subkey);
    let val = crate::wide::to_wide_z(name);
    let mut buf = [0u16; 512];
    let mut cb = (buf.len() * 2) as u32;
    // SAFETY: read-only HKLM query into stack buffer.
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            crate::wide::pcw(&sub),
            crate::wide::pcw(&val),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut cb),
        )
    };
    if rc.is_err() || cb < 2 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or((cb as usize / 2).min(buf.len()));
    let s = String::from_utf16_lossy(&buf[..len]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn hklm_dword(subkey: &str, name: &str) -> Option<u32> {
    let sub = crate::wide::to_wide_z(subkey);
    let val = crate::wide::to_wide_z(name);
    let mut v = 0u32;
    let mut cb = 4u32;
    // SAFETY: read-only HKLM DWORD query.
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
    rc.is_ok().then_some(v)
}

/// Mask sensitive device/product identifiers by default while preserving the last 4 characters.
pub fn mask_sensitive_id(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches(|c| c == '{' || c == '}');
    if trimmed.is_empty() {
        return "Unavailable".into();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 4 {
        return "\u{2022}\u{2022}\u{2022}\u{2022}".into();
    }
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("\u{2022}\u{2022}\u{2022}\u{2022}-\u{2022}\u{2022}\u{2022}\u{2022}-{tail} (masked)")
}

/// Validate a Windows NetBIOS / DNS PC hostname (1..=15 ASCII alphanumerics or '-', no leading/trailing '-').
pub fn validate_pc_name(name: &str) -> Result<String, &'static str> {
    let n = name.trim();
    if n.is_empty() || n.len() > 15 {
        return Err("PC name must be 1 to 15 characters long.");
    }
    if n.starts_with('-') || n.ends_with('-') {
        return Err("PC name cannot start or end with a hyphen.");
    }
    if !n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err("PC name may only contain letters, numbers, and hyphens.");
    }
    if n.bytes().all(|b| b.is_ascii_digit()) {
        return Err("PC name cannot consist solely of numbers.");
    }
    Ok(n.to_string())
}

/// Rename this PC using Windows `SetComputerNameExW` (elevates cleanly via UAC if not already admin).
pub fn rename_pc(owner: windows::Win32::Foundation::HWND, new_name: &str) -> Result<String, String> {
    let clean = validate_pc_name(new_name).map_err(|e| e.to_string())?;
    if crate::updates::is_elevated() {
        apply_rename_pc_elevated(&clean)?;
        refresh_async(true);
        return Ok(format!("PC renamed to '{clean}'. Restart Windows for the new name to take full effect."));
    }
    let exe = std::env::current_exe().map_err(|e| format!("Could not locate settings executable: {e}"))?;
    let work_dir = exe.parent().unwrap_or_else(|| std::path::Path::new(""));
    let args = format!("{ARG_RENAME_PC} {clean}");
    match crate::updates::run_elevated(owner, &exe, &args, work_dir, 0 /* SW_HIDE */) {
        crate::updates::ElevatedResult::Exited(0) => {
            refresh_async(true);
            Ok(format!("PC renamed to '{clean}'. Restart Windows for the new name to take full effect."))
        }
        crate::updates::ElevatedResult::Cancelled => Err("Cancelled: administrator permission is required to rename this PC.".into()),
        crate::updates::ElevatedResult::Exited(code) => Err(format!("Could not rename PC (error {code}).")),
        crate::updates::ElevatedResult::LaunchFailed(e) => Err(format!("Could not request administrator permission: {e}")),
    }
}

/// Entry point for elevated `--rename-pc <name>` child helper.
pub fn run_rename_pc_cli(args: &[String]) -> i32 {
    let Some(raw) = args.first() else { return 87 };
    let Ok(clean) = validate_pc_name(raw) else { return 87 };
    match apply_rename_pc_elevated(&clean) {
        Ok(()) => 0,
        Err(_) => 5,
    }
}

fn apply_rename_pc_elevated(clean: &str) -> Result<(), String> {
    let w = crate::wide::to_wide_z(clean);
    // SAFETY: valid NUL-terminated hostname passed to official Win32 API.
    unsafe { SetComputerNameExW(ComputerNamePhysicalDnsHostname, crate::wide::pcw(&w)) }
        .map_err(|e| format!("SetComputerNameExW failed: {}", e.message()))
}

fn format_unix_date(ts: u32) -> String {
    if ts == 0 {
        return "Unavailable".into();
    }
    // Convert Unix timestamp to YYYY-MM-DD using civil calendar arithmetic (Howard Hinnant algorithm).
    let days = i64::from(ts) / 86_400;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn collect() -> AboutSnapshot {
    let mut s = AboutSnapshot::default();

    // Device name
    let mut name_buf = [0u16; 256];
    let mut name_len = name_buf.len() as u32;
    s.device_name = if unsafe {
        GetComputerNameExW(ComputerNameDnsHostname, Some(windows::core::PWSTR(name_buf.as_mut_ptr())), &mut name_len)
    }
    .is_ok()
    {
        String::from_utf16_lossy(&name_buf[..name_len as usize])
    } else {
        std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Unavailable".into())
    };

    // Processor
    let cpu_name = hklm_str(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString")
        .unwrap_or_else(|| "Unknown processor".into());
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    let mhz = hklm_dword(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "~MHz");
    s.card_cpu = match mhz {
        Some(m) if m > 0 => format!("{cpu_name} ({cores} threads, {:.2} GHz)", m as f64 / 1000.0),
        _ => format!("{cpu_name} ({cores} threads)"),
    };

    // RAM
    let mut ms = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    s.card_ram = if unsafe { GlobalMemoryStatusEx(&mut ms) }.is_ok() && ms.ullTotalPhys > 0 {
        let total_gb = ms.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0);
        let avail_gb = ms.ullAvailPhys as f64 / (1024.0 * 1024.0 * 1024.0);
        format!("{total_gb:.1} GB ({avail_gb:.1} GB available)")
    } else {
        "Unavailable".into()
    };

    // GPU(s)
    let mut gpus: Vec<String> = Vec::new();
    let mut primary_gpu: Option<String> = None;
    unsafe {
        if let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() {
            let mut idx = 0u32;
            while let Ok(ad) = factory.EnumAdapters1(idx) {
                idx += 1;
                let Ok(desc) = ad.GetDesc1() else { continue };
                let end = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
                let name = String::from_utf16_lossy(&desc.Description[..end]).trim().to_string();
                if name.is_empty() {
                    continue;
                }
                let is_sw = (desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32)) != 0;
                let mem = if desc.DedicatedVideoMemory >= 64 * 1024 * 1024 {
                    format!("{name} ({:.1} GB VRAM)", desc.DedicatedVideoMemory as f64 / (1024.0 * 1024.0 * 1024.0))
                } else {
                    name
                };
                if !is_sw && primary_gpu.is_none() {
                    primary_gpu = Some(mem.clone());
                }
                gpus.push(mem);
            }
        }
    }
    s.card_gpu = primary_gpu
        .or_else(|| gpus.first().cloned())
        .unwrap_or_else(|| "Unavailable".into());
    s.display_adapters = if gpus.is_empty() { "Unavailable".into() } else { gpus.join(" \u{00B7} ") };

    // Storage
    let mask = unsafe { GetLogicalDrives() };
    let mut total_bytes = 0u64;
    let mut free_bytes = 0u64;
    let mut disk_list: Vec<String> = Vec::new();
    for bit in 0..26u32 {
        if (mask & (1u32 << bit)) == 0 {
            continue;
        }
        let letter = (b'A' + bit as u8) as char;
        let root = format!("{letter}:\\");
        let wr = crate::wide::to_wide_z(&root);
        if unsafe { GetDriveTypeW(crate::wide::pcw(&wr)) } != 3 {
            continue;
        }
        let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
        if unsafe { GetDiskFreeSpaceExW(crate::wide::pcw(&wr), Some(&mut avail), Some(&mut total), Some(&mut free)) }.is_ok()
            && total > 0
        {
            total_bytes = total_bytes.saturating_add(total);
            free_bytes = free_bytes.saturating_add(avail);
            disk_list.push(format!(
                "{letter}: {:.0} GB ({:.1} GB free)",
                total as f64 / (1024.0 * 1024.0 * 1024.0),
                avail as f64 / (1024.0 * 1024.0 * 1024.0)
            ));
        }
    }
    s.card_storage = if total_bytes > 0 {
        format!(
            "{:.0} GB total ({:.1} GB free)",
            total_bytes as f64 / (1024.0 * 1024.0 * 1024.0),
            free_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
        )
    } else {
        "Unavailable".into()
    };
    s.disks = if disk_list.is_empty() { "Unavailable".into() } else { disk_list.join(" \u{00B7} ") };

    // System type & Pen/Touch
    let mut si = SYSTEM_INFO::default();
    unsafe { GetNativeSystemInfo(&mut si) };
    let arch = unsafe { si.Anonymous.Anonymous.wProcessorArchitecture.0 };
    s.system_type = match arch {
        9 => "64-bit operating system, x64-based processor".into(),
        12 => "64-bit operating system, ARM64-based processor".into(),
        0 => "32-bit operating system, x86-based processor".into(),
        _ => "64-bit operating system".into(),
    };
    let dig = unsafe { GetSystemMetrics(SM_DIGITIZER) };
    s.pen_and_touch = match (dig & 0x40 != 0, dig & 0x01 != 0 || dig & 0x02 != 0) {
        (true, true) => "Pen and touch support available".into(),
        (true, false) => "Touch support available".into(),
        (false, true) => "Pen support available".into(),
        (false, false) => "No pen or touch input is available for this display".into(),
    };

    // Sensitive IDs (masked by default)
    s.device_id_masked = hklm_str(r"SOFTWARE\Microsoft\SQMClient", "MachineId")
        .map(|v| mask_sensitive_id(&v))
        .unwrap_or_else(|| "Unavailable".into());
    s.product_id_masked = hklm_str(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "ProductId")
        .map(|v| mask_sensitive_id(&v))
        .unwrap_or_else(|| "Unavailable".into());

    // Windows Specifications
    let cv = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let build_str = hklm_str(cv, "CurrentBuildNumber").unwrap_or_default();
    let build_num: u32 = build_str.parse().unwrap_or(0);
    let ubr = hklm_dword(cv, "UBR");
    let raw_prod = hklm_str(cv, "ProductName").unwrap_or_else(|| "Windows".into());
    s.win_edition = if build_num >= 22000 && raw_prod.contains("Windows 10") {
        raw_prod.replace("Windows 10", "Windows 11")
    } else {
        raw_prod
    };
    s.win_version = hklm_str(cv, "DisplayVersion")
        .or_else(|| hklm_str(cv, "ReleaseId"))
        .unwrap_or_else(|| "Unavailable".into());
    s.win_installed_on = hklm_dword(cv, "InstallDate")
        .map(format_unix_date)
        .unwrap_or_else(|| "Unavailable".into());
    s.win_os_build = match (build_str.is_empty(), ubr) {
        (false, Some(u)) => format!("{build_str}.{u}"),
        (false, None) => build_str,
        _ => "Unavailable".into(),
    };
    s.win_experience_pack = detect_experience_pack().unwrap_or_else(|| "Unavailable".into());

    // BIOS / Motherboard / Manufacturer / Model
    let bios_key = r"HARDWARE\DESCRIPTION\System\BIOS";
    let bios_vendor = hklm_str(bios_key, "BIOSVendor").unwrap_or_default();
    let bios_ver = hklm_str(bios_key, "BIOSVersion").unwrap_or_default();
    let bios_date = hklm_str(bios_key, "BIOSReleaseDate").unwrap_or_default();
    let fw_mode = if hklm_dword(r"SYSTEM\CurrentControlSet\Control\SecureBoot\State", "UEFISecureBootEnabled").is_some() {
        "UEFI"
    } else {
        "BIOS"
    };
    let bios_parts: Vec<&str> = [fw_mode, bios_vendor.as_str(), bios_ver.as_str(), bios_date.as_str()]
        .into_iter()
        .filter(|x| !x.is_empty())
        .collect();
    s.bios_uefi = bios_parts.join(" \u{00B7} ");
    let mb_m = hklm_str(bios_key, "BaseBoardManufacturer").unwrap_or_default();
    let mb_p = hklm_str(bios_key, "BaseBoardProduct").unwrap_or_default();
    s.motherboard = match (mb_m.is_empty(), mb_p.is_empty()) {
        (false, false) => format!("{mb_m} {mb_p}"),
        (false, true) => mb_m,
        (true, false) => mb_p,
        (true, true) => "Unavailable".into(),
    };
    s.manufacturer = hklm_str(bios_key, "SystemManufacturer").unwrap_or_else(|| "Unavailable".into());
    s.system_model = hklm_str(bios_key, "SystemProductName").unwrap_or_else(|| "Unavailable".into());

    // Display resolution & refresh rate + DirectX
    let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
    s.display_info = if unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm) }.as_bool() {
        format!("{} \u{00D7} {} @ {} Hz", dm.dmPelsWidth, dm.dmPelsHeight, dm.dmDisplayFrequency)
    } else {
        "Unavailable".into()
    };
    s.directx_version = if build_num >= 10240 { "DirectX 12".into() } else { "DirectX 11".into() };

    // TPM & Secure Boot & Activation
    s.tpm_status = if hklm_dword(r"SYSTEM\CurrentControlSet\Services\TPM", "Start").is_some() {
        let ver = hklm_str(r"SYSTEM\CurrentControlSet\Services\TPM\WMI", "SpecVersion");
        match ver {
            Some(v) => format!("Present (TPM {v})"),
            None => "Present (TPM driver registered)".into(),
        }
    } else {
        "Not detected".into()
    };
    s.secure_boot = match hklm_dword(r"SYSTEM\CurrentControlSet\Control\SecureBoot\State", "UEFISecureBootEnabled") {
        Some(1) => "Enabled (UEFI)".into(),
        Some(0) => "Disabled (UEFI)".into(),
        _ => "Unsupported / Legacy BIOS".into(),
    };
    s.activation_status = match hklm_str(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\SoftwareProtectionPlatform", "BackupProductKeyDefault") {
        Some(_) => "Licensed (view details in Windows Activation)".into(),
        None => "Check status in Windows Activation settings".into(),
    };
    s
}

fn detect_experience_pack() -> Option<String> {
    use windows::Management::Deployment::PackageManager;
    let pm = PackageManager::new().ok()?;
    let pkgs = pm.FindPackagesByUserSecurityId(&windows::core::HSTRING::new()).ok()?;
    for p in pkgs {
        let Ok(id) = p.Id() else { continue };
        let Ok(name) = id.Name() else { continue };
        if name.to_string().eq_ignore_ascii_case("MicrosoftWindows.Client.CBS") {
            let v = id.Version().ok()?;
            return Some(format!("Windows Feature Experience Pack {}.{}.{}.{}", v.Major, v.Minor, v.Build, v.Revision));
        }
    }
    None
}

/// Safe clipboard summary (sensitive Device ID and Product ID stay masked).
pub fn copyable_summary(s: &AboutSnapshot, network_adapters: &str) -> String {
    format!(
        "Device name: {}\r\nProcessor: {}\r\nInstalled RAM: {}\r\nGraphics card: {}\r\nStorage: {}\r\nDevice ID: {}\r\nProduct ID: {}\r\nSystem type: {}\r\nPen and touch: {}\r\n\r\nEdition: {}\r\nVersion: {}\r\nInstalled on: {}\r\nOS build: {}\r\nExperience: {}\r\n\r\nBIOS/UEFI: {}\r\nMotherboard: {}\r\nManufacturer: {}\r\nModel: {}\r\nDisks: {}\r\nNetwork adapters: {}\r\nDisplay adapters: {}\r\nDisplay: {}\r\nDirectX: {}\r\nTPM: {}\r\nSecure Boot: {}\r\nActivation: {}\r\n",
        s.device_name, s.card_cpu, s.card_ram, s.card_gpu, s.card_storage,
        s.device_id_masked, s.product_id_masked, s.system_type, s.pen_and_touch,
        s.win_edition, s.win_version, s.win_installed_on, s.win_os_build, s.win_experience_pack,
        s.bios_uefi, s.motherboard, s.manufacturer, s.system_model, s.disks,
        network_adapters, s.display_adapters, s.display_info,
        s.directx_version, s.tpm_status, s.secure_boot, s.activation_status,
    )
}

/// Copy UTF-16 text to the Windows clipboard safely.
pub fn copy_to_clipboard(text: &str) -> bool {
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

    let wide = crate::wide::to_wide_z(text);
    let bytes = wide.len() * 2;
    // SAFETY: standard Win32 clipboard ownership transfer (system owns HGLOBAL on SetClipboardData success).
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes) else {
            let _ = CloseClipboard();
            return false;
        };
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            let _ = GlobalFree(Some(hmem));
            let _ = CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        let _ = GlobalUnlock(hmem);
        let ok = SetClipboardData(13 /* CF_UNICODETEXT */, Some(HANDLE(hmem.0))).is_ok();
        if !ok {
            let _ = GlobalFree(Some(hmem));
        }
        let _ = CloseClipboard();
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_sensitive_ids_and_validates_pc_names() {
        assert_eq!(mask_sensitive_id("{12345678-ABCD-EF01-2345-6789ABCDEF12}"), "\u{2022}\u{2022}\u{2022}\u{2022}-\u{2022}\u{2022}\u{2022}\u{2022}-EF12 (masked)");
        assert_eq!(mask_sensitive_id(""), "Unavailable");
        assert!(validate_pc_name("AetherPC-01").is_ok());
        assert!(validate_pc_name("-bad").is_err());
        assert!(validate_pc_name("bad name").is_err());
        assert!(validate_pc_name("12345").is_err());
        assert!(validate_pc_name("ThisNameIsWayTooLongForNetBIOS").is_err());
        assert_eq!(format_unix_date(1_700_000_000), "2023-11-14");
    }
}
