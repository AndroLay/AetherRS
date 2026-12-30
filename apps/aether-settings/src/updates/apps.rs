//! Updates of installed programs through the Windows Package Manager (winget), which is part of Windows 11.
//! Its COM interface is used, not its command line: no window, no text to take apart, real progress.

use aether_core::few::SortFew;
use super::winget_api::Microsoft::Management::Deployment as wg;
use super::fetch::{self, Got, Stop};
use super::Work;
use std::sync::{mpsc, Arc, Mutex};
use windows::core::{Interface, GUID};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX, CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED};

const CLSID_MANAGER: GUID = GUID::from_u128(0xc53a4f16_787e_42a4_b304_29effb4bf597);
const CLSID_FIND: GUID = GUID::from_u128(0x572ded96_9c60_4526_8f92_ee7d91d38c1a);
const CLSID_COMPOSITE: GUID = GUID::from_u128(0x526534b8_7e46_47c8_8416_b1685c327d37);
const CLSID_INSTALL: GUID = GUID::from_u128(0x1095f097_eb96_453b_b4e6_1613637f3b14);

/// A program with a newer version.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppUpdate {
    pub id: String,
    pub name: String,
    pub from: String,
    pub to: String,
    /// Comes from the Microsoft Store.
    pub store: bool,
    /// "user" or "machine" when winget knows how it is installed.
    pub scope: String,
}

/// COM for the length of one job on a worker thread.
struct Com(bool);

impl Com {
    fn start() -> Self {
        // SAFETY: paired with CoUninitialize in Drop only when this call succeeded, on the same thread.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: pairs with successful CoInitializeEx in start().
            unsafe { CoUninitialize() };
        }
    }
}

/// Windows can only pass winget's objects between programs when it finds the description of their interfaces next to
/// the program that asks. The file is part of this program and is put there when it is missing or older.
fn put_description() {
    const NAME: &str = "Microsoft.Management.Deployment.winmd";
    static FILE: &[u8] = include_bytes!("../../../../assets/winget/Microsoft.Management.Deployment.winmd");
    let path = crate::log::exe_dir().join(NAME);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() == FILE.len() as u64) {
        return;
    }
    // Written beside it first: another AetherRS program may be reading at the same moment.
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    if std::fs::write(&tmp, FILE).and_then(|()| std::fs::rename(&tmp, &path)).is_err() {
        let _ = std::fs::remove_file(&tmp);
        crate::log::log("app updates: the winget interface description could not be written");
    }
}

fn manager() -> Result<wg::PackageManager, String> {
    put_description();
    // Right after signing in, or while Windows renews its App Installer, the class is unknown for a moment
    // (0x80040154): asked again a little later, it is there.
    let mut got = make(&CLSID_MANAGER);
    for wait in [700, 2_000, 5_000] {
        match &got {
            Err(e) if matches!(e.code().0 as u32, 0x8004_0154 | 0x8008_0005 | 0x8007_06BA) => {
                std::thread::sleep(std::time::Duration::from_millis(wait));
                got = make(&CLSID_MANAGER);
            }
            _ => break,
        }
    }
    got.map_err(|e| {
        crate::log::log(&format!("app updates: the package manager did not start, 0x{:08X}", e.code().0 as u32));
        NO_WINGET.to_string()
    })
}

fn make<T: Interface>(clsid: &GUID) -> windows::core::Result<T> {
    // A program with administrator rights only finds a class of the Store when it says that it may be one of the user.
    const OF_THE_USER: CLSCTX = CLSCTX(0x0400_0000);
    // SAFETY: documented classes of the Windows Package Manager.
    unsafe { CoCreateInstance(clsid, None, CLSCTX_LOCAL_SERVER).or_else(|_| CoCreateInstance(clsid, None, CLSCTX_LOCAL_SERVER | OF_THE_USER)) }
}

const NO_WINGET: &str = "The Windows Package Manager isn't available. Update \"App Installer\" in the Microsoft Store.";

/// Everything installed, matched with the given online catalogs.
fn installed(m: &wg::PackageManager, catalogs: &[wg::PredefinedPackageCatalog]) -> Result<Vec<wg::CatalogPackage>, String> {
    let text = |e: windows::core::Error| format!("Couldn't read the installed apps (0x{:08X})", e.code().0 as u32);
    let opt: wg::CreateCompositePackageCatalogOptions = make(&CLSID_COMPOSITE).map_err(text)?;
    for c in catalogs {
        let r = m.GetPredefinedPackageCatalog(*c).map_err(text)?;
        opt.Catalogs().and_then(|v| v.Append(&r)).map_err(text)?;
    }
    opt.SetCompositeSearchBehavior(wg::CompositeSearchBehavior::LocalCatalogs).map_err(text)?;
    let con = m.CreateCompositePackageCatalog(&opt).and_then(|c| c.Connect()).map_err(text)?;
    if con.Status().map_err(text)? != wg::ConnectResultStatus::Ok {
        return Err("Couldn't reach the app catalog. Check your internet connection.".into());
    }
    let find: wg::FindPackagesOptions = make(&CLSID_FIND).map_err(text)?;
    let found = con.PackageCatalog().and_then(|c| c.FindPackages(&find)).map_err(text)?;
    let list = found.Matches().map_err(text)?;
    let n = list.Size().map_err(text)?;
    Ok((0..n).filter_map(|i| list.GetAt(i).and_then(|x| x.CatalogPackage()).ok()).collect())
}

/// With the Store when it can be reached, otherwise only the main catalog.
fn installed_any(m: &wg::PackageManager) -> Result<Vec<wg::CatalogPackage>, String> {
    use wg::PredefinedPackageCatalog as C;
    installed(m, &[C::OpenWindowsCatalog, C::MicrosoftStore]).or_else(|_| installed(m, &[C::OpenWindowsCatalog]))
}

/// Store products have ids like `9NBLGGH4NNS1` or `XP89DCGQ3K6VLD`, catalog ones `Vendor.Product`.
pub fn is_store_id(id: &str) -> bool {
    id.len() >= 12 && !id.contains('.') && id.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

fn describe(p: &wg::CatalogPackage) -> Option<AppUpdate> {
    if !p.IsUpdateAvailable().unwrap_or(false) {
        return None;
    }
    let id = p.Id().ok()?.to_string();
    let from = p.InstalledVersion().and_then(|v| v.Version()).map(|v| v.to_string()).unwrap_or_default();
    // Without a known version winget offers the same "update" again and again.
    if from.is_empty() || from.eq_ignore_ascii_case("unknown") {
        return None;
    }
    let to = p.DefaultInstallVersion().and_then(|v| v.Version()).map(|v| v.to_string()).unwrap_or_default();
    let name = p.Name().map(|v| v.to_string()).unwrap_or_else(|_| id.clone());
    let scope = p.InstalledVersion().and_then(|v| v.GetMetadata(wg::PackageVersionMetadataField::InstalledScope)).map(|s| s.to_string().to_lowercase()).unwrap_or_default();
    Some(AppUpdate { scope, store: is_store_id(&id), id, name, from, to })
}

/// Look for newer versions. Takes a few seconds; call it on a worker thread.
pub fn check() -> Result<Vec<AppUpdate>, String> {
    let _com = Com::start();
    let m = manager()?;
    let mut v: Vec<AppUpdate> = installed_any(&m)?.iter().filter_map(describe).collect();
    v.sort_few_by_key(|a| a.name.to_lowercase());
    v.dedup_by(|a, b| a.id == b.id);
    Ok(v)
}

/// Id and name of the installed apps a catalog has. Takes a few seconds; call it on a worker thread.
pub fn known() -> Result<Vec<(String, String)>, String> {
    let _com = Com::start();
    let m = manager()?;
    let mut v: Vec<(String, String)> = installed_any(&m)?
        .iter()
        .filter_map(|p| Some((p.Id().ok()?.to_string(), p.Name().ok()?.to_string())))
        // Those only this PC knows have names such as "ARP\\Machine\\X64\\...".
        .filter(|(id, _)| !id.contains('\\') && fetch::plain(id))
        .collect();
    v.sort_few_by_key(|a| a.1.to_lowercase());
    v.dedup_by(|a, b| a.0 == b.0);
    Ok(v)
}

/// Progress of one update for its row. `size` in bytes, 0 = not known.
pub fn progress(state: i32, download: f64, size: u64, install: f64) -> Work {
    let part = |v: f64| (v.clamp(0.0, 1.0) * 1000.0).round() as u16;
    let work = |text: String, part: Option<u16>, can_pause: bool| Work { text, part, can_pause };
    match state {
        0 => work("Waiting…".into(), None, true),
        1 => work(super::download_text(part(download), size), Some(part(download)), true),
        // An installer that is stopped halfway could leave a broken app behind.
        2 if install > 0.0 && install < 1.0 => work(format!("Installing, {}%", (install * 100.0).round() as u32), Some(part(install)), false),
        2 => work("Installing…".into(), None, false),
        3 => work("Finishing…".into(), Some(1000), false),
        _ => work("Done".into(), Some(1000), false),
    }
}

/// Returns true when a WinGet/installer failure specifically indicates that administrator elevation (UAC) is required.
pub fn needs_elevation(status: wg::InstallResultStatus, hr: u32, code: u32) -> bool {
    // 0x80073D28 = package requires elevation; 0x80070005 / 5 = ACCESS_DENIED;
    // 0x800702E4 / 740 = ERROR_ELEVATION_REQUIRED; 1925 = MSI insufficient privileges;
    // 0x8A150029 / 0x8A150042 / 0x8A15010E = WinGet admin/elevation error codes.
    if matches!(
        hr,
        0x8007_3D28 | 0x8007_0005 | 0x8007_02E4 | 0x8A15_0029 | 0x8A15_0042 | 0x8A15_010E
    ) {
        return true;
    }
    if matches!(code, 0x8007_3D28 | 5 | 740 | 1925) {
        return true;
    }
    status == wg::InstallResultStatus::InstallError && matches!(code, 5 | 740 | 1925)
}

/// Interpret a `winget upgrade` / elevated helper exit code honestly (never claim success on non-zero errors).
pub fn winget_exit_outcome(code: u32) -> Outcome {
    match code {
        0 | 0x8A15_002B | 0x8A15_010D | 0x8A15_0061 => Ok(End::Done { restart: false }),
        3010 | 0x8A15_0109 => Ok(End::Done { restart: true }),
        1223 | 1602 | 0x8007_04C7 | 0x8A15_010C => Err("Cancelled".into()),
        0x8A15_0101 | 0x8A15_0103 | 0x8A15_0044 | 0x8A15_0045 | 0x8007_3D02 => {
            Err("The app is open. Close it and try again.".into())
        }
        1618 | 0x8A15_0102 => Err("Another installation is running. Try again when it is done.".into()),
        1603 => Err("The installation could not finish. Close the app or restart, then try again.".into()),
        0x8A15_0105 => Err("There is not enough room on the disk.".into()),
        0x8A15_0107 | 0x8A15_0008 => Err("The download failed. Check your internet connection.".into()),
        0x8A15_010A => Err("Restart the PC first, then try again.".into()),
        0x8A15_010F => Err("Blocked by a rule on this PC".into()),
        5 | 740 | 1925 | 0x8007_3D28 | 0x8007_0005 | 0x8007_02E4 => {
            Err("Administrator permission is required to update this app.".into())
        }
        c => Err(format!("The update failed (exit code 0x{c:08X})")),
    }
}

/// Reason in plain words. `code` = the installer's own exit code, 0 when there is none.
fn why_failed(status: wg::InstallResultStatus, hr: u32, code: u32) -> String {
    use wg::InstallResultStatus as S;
    // 0x800704C7 = the question for administrator rights was answered with No; installers report 1602 or 1223 for it.
    if hr == 0x8007_04C7 || matches!(code, 1602 | 1223) {
        return "Cancelled".into();
    }
    // 0x80073D28 (2147958056) / 0x800702E4 (740) / 0x80070005 (5): Windows wants an administrator for this package.
    if needs_elevation(status, hr, code) {
        return "Administrator permission is required to update this app.".into();
    }
    // 0x80073D02 / winget in-use errors: files of the app are currently locked by a running instance.
    if hr == 0x8007_3D02 || code == 0x8007_3D02 || matches!(hr, 0x8A15_0044 | 0x8A15_0045) {
        return "The app is open. Close it and try again.".into();
    }
    match status {
        S::DownloadError => "The download failed. Check your internet connection.".into(),
        S::BlockedByPolicy => "Blocked by a rule on this PC".into(),
        S::PackageAgreementsNotAccepted => "Its terms must be accepted first. Update it from the app or with winget.".into(),
        S::NoApplicableUpgrade | S::NoApplicableInstallers => "No matching version for this PC. Update it from the app itself.".into(),
        // 1618: another installation is running.
        S::InstallError if code == 1618 => "Another installation is running. Try again when it is done.".into(),
        // 1: common exit code from Inno Setup / NSIS (e.g. Git) when the app or one of its files is still open.
        S::InstallError if code == 1 => "The app or one of its files is in use. Close it and try again.".into(),
        // 1603: MSI fatal error, usually a locked file or pending restart.
        S::InstallError if code == 1603 => "The installation could not finish. Close the app or restart, then try again.".into(),
        S::InstallError if code != 0 => format!("Its installer reported error {code}. Close the app and try again."),
        S::InstallError => "Its installer failed. Close the app and try again.".into(),
        _ => format!("The update failed (0x{hr:08X})"),
    }
}

/// Find running user-session processes that belong to `app` (matched via Uninstall `InstallLocation` or exact
/// executable stem). System processes, terminals, and AetherRS itself are never returned.
pub fn find_running_pids(app: &AppUpdate) -> Vec<u32> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::EnumProcesses;
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows::Win32::System::Threading::{
        GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    const PROTECTED: &[&str] = &[
        "explorer.exe", "svchost.exe", "dwm.exe", "csrss.exe", "winlogon.exe", "lsass.exe",
        "services.exe", "sihost.exe", "taskhostw.exe", "runtimebroker.exe", "searchhost.exe",
        "conhost.exe", "cmd.exe", "powershell.exe", "pwsh.exe", "windowsterminal.exe",
    ];
    const GENERIC_TOKENS: &[&str] = &[
        "app", "pro", "win", "setup", "update", "updater", "installer", "tool", "tools",
        "helper", "client", "service", "host", "windows", "microsoft", "desktop", "launcher",
        "runtime", "redistributable", "package", "driver", "edition", "community",
    ];

    let install_dir = find_install_location(&app.name);
    let mut tokens: Vec<String> = Vec::new();
    for raw in [app.name.as_str(), app.id.rsplit('.').next().unwrap_or("")] {
        let lower = raw.trim().to_ascii_lowercase();
        let compact: String = lower.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        if compact.len() >= 3 && !GENERIC_TOKENS.contains(&compact.as_str()) && !tokens.contains(&compact) {
            tokens.push(compact);
        }
        for part in lower.split(|c: char| !c.is_ascii_alphanumeric()) {
            if part.len() >= 4 && !GENERIC_TOKENS.contains(&part) && !tokens.contains(&part.to_string()) {
                tokens.push(part.to_string());
            }
        }
    }
    if install_dir.is_none() && tokens.is_empty() {
        return Vec::new();
    }

    let me = unsafe { GetCurrentProcessId() };
    let mut my_sess = 0u32;
    if unsafe { ProcessIdToSessionId(me, &mut my_sess) }.is_err() {
        return Vec::new();
    }
    let mut pids = vec![0u32; 2048];
    let mut used = 0u32;
    if unsafe { EnumProcesses(pids.as_mut_ptr(), (pids.len() * 4) as u32, &mut used) }.is_err() {
        return Vec::new();
    }
    let count = (used as usize / 4).min(pids.len());
    let mut out = Vec::new();

    for &pid in &pids[..count] {
        if pid == 0 || pid == me {
            continue;
        }
        let mut sess = 0u32;
        if unsafe { ProcessIdToSessionId(pid, &mut sess) }.is_err() || sess != my_sess {
            continue;
        }
        let Ok(h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
            continue;
        };
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }.is_ok();
        unsafe { let _ = CloseHandle(h); }
        if !ok {
            continue;
        }
        let full = String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]);
        let full_lower = full.to_ascii_lowercase();
        let exe = full_lower.rsplit('\\').next().unwrap_or("");
        if exe.is_empty() || exe.starts_with("aether") || PROTECTED.contains(&exe) {
            continue;
        }
        let by_dir = install_dir
            .as_ref()
            .is_some_and(|dir| full_lower.starts_with(dir));
        let stem = exe.strip_suffix(".exe").unwrap_or(exe);
        let by_name = tokens.iter().any(|t| stem == t.as_str());
        if by_dir || by_name {
            out.push(pid);
        }
    }
    out
}

/// Look up a specific `InstallLocation` folder (at least two levels deep, never `C:\Program Files` itself)
/// from the Uninstall registry keys for `display_name`.
fn find_install_location(display_name: &str) -> Option<String> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER,
        HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, RRF_RT_REG_SZ,
    };

    let want = display_name.trim().to_ascii_lowercase();
    if want.len() < 3 {
        return None;
    }
    const PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    let pw: Vec<u16> = PATH.encode_utf16().chain(std::iter::once(0)).collect();
    let v_name: Vec<u16> = "DisplayName\0".encode_utf16().collect();
    let v_loc: Vec<u16> = "InstallLocation\0".encode_utf16().collect();

    for (hive, view) in [
        (HKEY_CURRENT_USER, KEY_READ),
        (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_32KEY),
    ] {
        let mut root = HKEY::default();
        if unsafe { RegOpenKeyExW(hive, PCWSTR(pw.as_ptr()), None, view, &mut root) }.is_err() {
            continue;
        }
        let mut idx = 0u32;
        let mut sub_buf = [0u16; 256];
        let mut found = None;
        loop {
            let mut n = sub_buf.len() as u32;
            let rc = unsafe {
                RegEnumKeyExW(root, idx, Some(PWSTR(sub_buf.as_mut_ptr())), &mut n, None, None, None, None)
            };
            if rc == ERROR_NO_MORE_ITEMS {
                break;
            }
            idx += 1;
            if rc != ERROR_SUCCESS {
                continue;
            }
            sub_buf[(n as usize).min(sub_buf.len() - 1)] = 0;
            let read_sz = |val: &[u16]| -> Option<String> {
                let mut out = [0u16; 520];
                let mut bytes = (out.len() * 2) as u32;
                let r = unsafe {
                    RegGetValueW(
                        root,
                        PCWSTR(sub_buf.as_ptr()),
                        PCWSTR(val.as_ptr()),
                        RRF_RT_REG_SZ,
                        None,
                        Some(out.as_mut_ptr().cast()),
                        Some(&mut bytes),
                    )
                };
                if r != ERROR_SUCCESS || bytes < 2 {
                    return None;
                }
                let slice = &out[..(bytes as usize / 2).min(out.len())];
                let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                Some(String::from_utf16_lossy(&slice[..end]))
            };
            let Some(dn) = read_sz(&v_name) else { continue };
            let dn_l = dn.trim().to_ascii_lowercase();
            if dn_l != want && !dn_l.starts_with(&format!("{want} ")) {
                continue;
            }
            let Some(loc) = read_sz(&v_loc) else { continue };
            let clean = loc.trim().trim_matches('"').trim_end_matches('\\').to_ascii_lowercase();
            // Require at least `C:\dir\app` depth so we never match a whole `Program Files` directory.
            if clean.matches('\\').count() >= 2 && std::path::Path::new(&clean).is_dir() {
                found = Some(format!("{clean}\\"));
                break;
            }
        }
        unsafe { let _ = RegCloseKey(root); }
        if found.is_some() {
            return found;
        }
    }
    None
}

/// Ask running top-level windows of `app` to close gracefully via `WM_CLOSE` (never force-kills unsaved work).
/// Returns true once no matching process remains running within 4 seconds.
pub fn close_gracefully(app: &AppUpdate) -> bool {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_CLOSE};

    let pids = find_running_pids(app);
    if pids.is_empty() {
        return true;
    }
    unsafe extern "system" fn close_matching(h: HWND, lp: LPARAM) -> BOOL {
        let targets = unsafe { &*(lp.0 as *const Vec<u32>) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        if pid != 0 && targets.contains(&pid) {
            let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        BOOL(1)
    }
    // SAFETY: `pids` lives for the entire `EnumWindows` callback.
    let _ = unsafe { EnumWindows(Some(close_matching), LPARAM(std::ptr::from_ref(&pids) as isize)) };

    for _ in 0..26 {
        std::thread::sleep(std::time::Duration::from_millis(150));
        if find_running_pids(app).is_empty() {
            return true;
        }
    }
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// `restart`: the PC must restart to finish.
    Done { restart: bool },
    Stopped(Stop),
}

pub type Outcome = Result<End, String>;

/// How `upgrade` asks and tells. It works on two threads, so all of them can be called from both.
pub struct Hooks<'a, S> {
    /// Does the turn of this app still count?
    pub begin: &'a (dyn Fn(&str) -> bool + Sync),
    /// Shall the app in work stop?
    pub wish: &'a (dyn Fn(&str) -> Option<Stop> + Sync),
    /// It is downloaded and waits for the installer. False: it was stopped.
    pub waits: &'a (dyn Fn(&str) -> bool + Sync),
    pub say: S,
    pub end: &'a (dyn Fn(&str, Outcome) + Sync),
}

/// Only one installer runs at a time, also when apps are installed and updated at once.
pub static INSTALLS: Mutex<()> = Mutex::new(());

/// Update these apps. While one is installed, the next one is downloaded already; installers never run side by side.
pub fn upgrade(apps: &[AppUpdate], h: &Hooks<impl Fn(&str, Work) + Copy + Send + Sync + 'static>) {
    // A second request waits for the first.
    static LOADS: Mutex<()> = Mutex::new(());
    let (tx, rx) = mpsc::channel::<(&AppUpdate, bool)>();
    std::thread::scope(|threads| {
        let _ = std::thread::Builder::new().name("app-download".into()).spawn_scoped(threads, move || {
            let _one = LOADS.lock().unwrap_or_else(|e| e.into_inner());
            fetch::tidy();
            for a in apps {
                let here = !a.store && {
                    if !(h.begin)(&a.id) {
                        continue;
                    }
                    let mut say = |have: u64, all: u64, speed: f64| {
                        let part = if all == 0 { 0 } else { (have as f64 / all as f64 * 1000.0) as u16 };
                        (h.say)(&a.id, Work { text: super::speed_text(part, all, speed), part: Some(part), can_pause: true });
                    };
                    let got = fetch::get(&a.id, &a.to, &a.scope, &|| (h.wish)(&a.id), &mut say);
                    if let Got::Stopped(s) = got {
                        (h.end)(&a.id, Ok(End::Stopped(s)));
                        continue;
                    }
                    if !(h.waits)(&a.id) {
                        continue;
                    }
                    if let Got::Leave(why) = &got {
                        crate::log::log(&format!("app updates: {} is left to the package manager: {why}", a.id));
                    }
                    got == Got::Ready
                };
                if tx.send((a, here)).is_err() {
                    return;
                }
            }
        });
        let _one = INSTALLS.lock().unwrap_or_else(|e| e.into_inner());
        let _com = Com::start();
        let ready = manager().and_then(|m| installed_any(&m).map(|all| (m, all)));
        for (a, here) in rx {
            if !(h.begin)(&a.id) {
                continue;
            }
            let (m, all) = match &ready {
                Ok(r) => r,
                Err(e) => {
                    (h.end)(&a.id, Err(e.clone()));
                    continue;
                }
            };
            let Some(p) = all.iter().find(|p| p.Id().map(|x| x.to_string() == a.id).unwrap_or(false)) else {
                (h.end)(&a.id, Err("No longer installed".into()));
                continue;
            };
            (h.end)(&a.id, upgrade_one(m, p, a, here, h.wish, Arc::new(h.say)));
        }
    });
}

/// `here`: its installer is downloaded already.
fn upgrade_one(m: &wg::PackageManager, p: &wg::CatalogPackage, a: &AppUpdate, here: bool, wish: &dyn Fn(&str) -> Option<Stop>, say: Arc<impl Fn(&str, Work) + Send + Sync + 'static>) -> Outcome {
    let text = |e: windows::core::Error| why_failed(wg::InstallResultStatus::InternalError, e.code().0 as u32, 0);
    let opt: wg::InstallOptions = make(&CLSID_INSTALL).map_err(text)?;
    let op = m.UpgradePackageAsync(p, &opt).map_err(text)?;
    let who = a.id.clone();
    let say_cb = Arc::clone(&say);
    let _ = op.SetProgress(&windows_future::AsyncOperationProgressHandler::new(
        move |_, pr: windows::core::Ref<'_, wg::InstallProgress>| {
            // It only looks at the file that is there. When it wants another one after all, that shows.
            let looks = here && pr.State.0 < 2 && (pr.DownloadProgress <= 0.0 || pr.DownloadProgress >= 1.0);
            say_cb(&who, if looks { Work { can_pause: true, ..Work::from("Preparing…") } } else { progress(pr.State.0, pr.DownloadProgress, pr.BytesRequired, pr.InstallationProgress) });
            Ok(())
        },
    ));
    let mut stopped = None;
    while op.Status().map_err(text)? == windows_future::AsyncStatus::Started {
        if stopped.is_none() {
            stopped = wish(&a.id);
            if stopped.is_some() {
                let _ = op.Cancel();
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    if let Some(s) = stopped.filter(|_| op.Status().is_ok_and(|x| x == windows_future::AsyncStatus::Canceled)) {
        if s == Stop::Cancel {
            fetch::forget(&a.id, &a.to);
        }
        return Ok(End::Stopped(s));
    }
    let r = op.GetResults().map_err(text)?;
    let status = r.Status().map_err(text)?;
    let code = r.InstallerErrorCode().unwrap_or(0);
    if status == wg::InstallResultStatus::Ok {
        return Ok(End::Done { restart: r.RebootRequired().unwrap_or(false) });
    }
    // 3010 (ERROR_SUCCESS_REBOOT_REQUIRED): the installer succeeded and only needs a restart.
    if status == wg::InstallResultStatus::InstallError && code == 3010 {
        return Ok(End::Done { restart: true });
    }
    // It stopped, but calls that a failure.
    if let Some(s) = stopped.filter(|_| status == wg::InstallResultStatus::DownloadError) {
        return Ok(End::Stopped(s));
    }
    let hr = r.ExtendedErrorCode().map(|h| h.0 as u32).unwrap_or(0);
    // If WinGet/installer failed because administrator privileges are required (common for Python,
    // Claude, developer runtimes, and machine-wide installers), request UAC elevation ONCE via the
    // dedicated elevated child helper instead of telling the user to update manually.
    let scope_admin_hint = a.scope == "machine"
        && status == wg::InstallResultStatus::InstallError
        && matches!(code, 1 | 5 | 740 | 1603 | 1925);
    if !super::is_elevated() && (needs_elevation(status, hr, code) || scope_admin_hint) {
        crate::log::log(&format!(
            "app update: {} requires elevation (status={:?}, hr=0x{hr:08X}, code={code}); requesting UAC",
            a.id, status
        ));
        say(&a.id, Work { text: "Waiting for administrator permission\u{2026}".into(), part: None, can_pause: false });
        return super::run_elevated_app_upgrade(a);
    }
    Err(why_failed(status, hr, code))
}

/// Perform one app upgrade inside an already-elevated `--install-app-updates` process.
/// Tries WinGet COM first, and falls back once to `winget.exe upgrade` (e.g. when elevated under a
/// separate admin account whose COM catalog differs, or when agreements/scope need CLI flags).
pub(crate) fn upgrade_elevated_direct(
    id: &str,
    store: bool,
    scope: &str,
    say: &dyn Fn(&str),
) -> Outcome {
    let _com = Com::start();
    if let Ok(m) = manager() {
        if let Ok(all) = installed_any(&m) {
            if let Some(p) = all.iter().find(|p| p.Id().map(|x| x.to_string() == id).unwrap_or(false)) {
                if let Ok(opt) = make::<wg::InstallOptions>(&CLSID_INSTALL) {
                    if let Ok(op) = m.UpgradePackageAsync(p, &opt) {
                        while op.Status().is_ok_and(|s| s == windows_future::AsyncStatus::Started) {
                            std::thread::sleep(std::time::Duration::from_millis(150));
                        }
                        if let Ok(r) = op.GetResults() {
                            let status = r.Status().unwrap_or(wg::InstallResultStatus::InternalError);
                            let code = r.InstallerErrorCode().unwrap_or(0);
                            if status == wg::InstallResultStatus::Ok {
                                return Ok(End::Done { restart: r.RebootRequired().unwrap_or(false) });
                            }
                            if status == wg::InstallResultStatus::InstallError && code == 3010 {
                                return Ok(End::Done { restart: true });
                            }
                            let hr = r.ExtendedErrorCode().map(|h| h.0 as u32).unwrap_or(0);
                            if hr == 0x8007_04C7 || matches!(code, 1223 | 1602) {
                                return Err("Cancelled".into());
                            }
                            crate::log::log(&format!(
                                "app update (elevated COM): {id} returned status={status:?} hr=0x{hr:08X} code={code}; falling back to winget CLI"
                            ));
                        }
                    }
                }
            }
        }
    }
    say("Running elevated installer\u{2026}");
    let Some(code) = fetch::upgrade_cli(id, store, scope) else {
        return Err(NO_WINGET.to_string());
    };
    winget_exit_outcome(code)
}

#[cfg(test)]
mod elevation_tests {
    use super::{needs_elevation, winget_exit_outcome, End};
    use super::wg::InstallResultStatus as S;

    #[test]
    fn detects_elevation_required_errors_accurately() {
        assert!(needs_elevation(S::InstallError, 0x8007_3D28, 0));
        assert!(needs_elevation(S::InternalError, 0x8007_0005, 0));
        assert!(needs_elevation(S::InternalError, 0x8007_02E4, 0));
        assert!(needs_elevation(S::InstallError, 0, 740));
        assert!(needs_elevation(S::InstallError, 0, 5));
        assert!(needs_elevation(S::InstallError, 0, 1925));
        assert!(needs_elevation(S::InstallError, 0x8A15_0029, 0));
        assert!(!needs_elevation(S::DownloadError, 0, 0));
        assert!(!needs_elevation(S::InstallError, 0, 1618));
        assert!(!needs_elevation(S::InstallError, 0, 1603));
        assert!(!needs_elevation(S::Ok, 0, 0));
    }

    #[test]
    fn winget_exit_codes_never_claim_false_success() {
        assert_eq!(winget_exit_outcome(0), Ok(End::Done { restart: false }));
        assert_eq!(winget_exit_outcome(3010), Ok(End::Done { restart: true }));
        assert!(winget_exit_outcome(1223).is_err());
        assert!(winget_exit_outcome(0x8007_04C7).is_err());
        assert!(winget_exit_outcome(1603).is_err());
        assert!(winget_exit_outcome(1).is_err());
    }
}
