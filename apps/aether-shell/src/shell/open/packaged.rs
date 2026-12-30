//! Windows apps (packages) without Explorer: reading their manifest, starting them, and the pages of Windows Settings.
//! Explorer normally starts them; without it `DesktopAppXActivator` and `ApplicationActivationManager` do.

use aether_shell_rt::prelude::*;
use aether_shell_rt::session::SHELL_MODE;

use windows::core::IUnknown_Vtbl; // needed by what #[windows_core::interface] writes
// Needed by what #[windows_core::interface] writes for IW12DesktopAppXActivator.
use crate::features::windows_compat;
use std::ffi::c_void;
use windows::Win32::Storage::Packaging::Appx::{FindPackagesByPackageFamily, GetPackagePathByFullName};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IBindCtx, CLSCTX, CLSCTX_INPROC_SERVER,
    CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{CreateThread, GetProcessId, THREAD_CREATION_FLAGS};
use windows::Win32::UI::Shell::{
    ApplicationActivationManager, IApplicationActivationManager, IShellItem, IShellItemArray,
    SHCreateItemFromParsingName, SHCreateShellItemArrayFromShellItem, AO_NONE,
};

/// CLSID DesktopAppXActivator (in-proc twinui.appcore.dll). Same as kClsidDaxa in C.
const CLSID_DAXA: GUID = GUID::from_u128(0x168eb462_775f_42ae_9111_d714b2306c2e);

/// DesktopAppXActivator interface. IID f158268a-d5a5-45ce-99cf-00d6c3f3fc0a same as kIidDaxa in C.
#[windows_core::interface("f158268a-d5a5-45ce-99cf-00d6c3f3fc0a")]
pub(crate) unsafe trait IW12DesktopAppXActivator: IUnknown {
    unsafe fn activate(&self, aumid: PCWSTR, package_relative_exe: PCWSTR, args: PCWSTR, proc_handle: *mut HANDLE) -> HRESULT;
}

/// Find a (non-empty) needle in a byte haystack.
fn find_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Value of the attribute `name="..."` (or '...') in a tag. The name must be preceded by space/tab/CR/LF,
/// so "Id" does not match "uap10:Id".
fn hk_attr(tag: &[u8], name: &str) -> Option<String> {
    let nb = name.as_bytes();
    let n = nb.len();
    let mut i = 1;
    while i + n + 2 < tag.len() {
        let ws = matches!(tag[i - 1], b' ' | b'\t' | b'\r' | b'\n');
        if ws && &tag[i..i + n] == nb && tag[i + n] == b'=' && matches!(tag[i + n + 1], b'"' | b'\'') {
            let q = tag[i + n + 1];
            let start = i + n + 2;
            let end = tag[start..].iter().position(|&c| c == q).map_or(tag.len(), |k| start + k);
            return Some(String::from_utf8_lossy(&tag[start..end]).into_owned());
        }
        i += 1;
    }
    None
}

/// A tag that contains needle (e.g. `TrustLevel="mediumIL"`).
fn hk_has(tag: &[u8], needle: &str) -> bool {
    tag.windows(needle.len()).any(|w| w == needle.as_bytes())
}

/// Wide string up to the first NUL.
pub(crate) fn wide_until_nul(w: &[u16]) -> String {
    let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..end])
}

/// Executable (package-relative) from `<Application Id="app_id">` in AppxManifest.xml (HkManifestApp).
/// Only for full trust apps; None when not full trust or the manifest is unreadable.
fn hk_manifest_entry(dir: &str, app_id: &str) -> Option<(bool, String)> {
    let text = std::fs::read(format!("{dir}\\AppxManifest.xml")).ok()?;
    if text.is_empty() || text.len() >= 4 * 1024 * 1024 {
        return None;
    }
    let mut pos = 0;
    while let Some(off) = find_bytes(&text[pos..], b"<Application") {
        let p = pos + off;
        pos = p + 1;
        // Skip <Applications>: the character after the name must be a space.
        if !matches!(text.get(p + 12).copied(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            continue;
        }
        let Some(end_off) = text[p..].iter().position(|&c| c == b'>') else {
            break;
        };
        let tag = &text[p..p + end_off];
        let id = hk_attr(tag, "Id").unwrap_or_default();
        if !id.eq_ignore_ascii_case(app_id) {
            continue;
        }
        let ex = hk_attr(tag, "Executable").unwrap_or_default();
        let ep = hk_attr(tag, "EntryPoint").unwrap_or_default();
        let full_trust = ep == "Windows.FullTrustApplication"
            || hk_has(tag, "TrustLevel=\"mediumIL\"")
            || hk_has(tag, "RuntimeBehavior=\"packagedClassicApp\"")
            || hk_has(tag, "RuntimeBehavior=\"win32App\"");
        return Some((full_trust, ex));
    }
    None
}

/// Full trust app executable from the manifest (None = not full trust or not found).
fn hk_manifest_app(dir: &str, app_id: &str) -> Option<String> {
    match hk_manifest_entry(dir, app_id) {
        Some((true, ex)) if !ex.is_empty() => Some(ex),
        _ => None,
    }
}

/// Pure UWP packaged app (CoreWindow, not full trust). Such apps cannot show when Explorer is not the
/// shell (test 2026-11-18: Camera, Calculator, Settings -> 0x80040900 after 45 s).
fn hk_is_uwp(aumid: &str) -> bool {
    let Some(bang) = aumid.find('!') else {
        return false;
    };
    let Some(dir) = hk_package_dir(&aumid[..bang]) else {
        return false;
    };
    matches!(hk_manifest_entry(&dir, &aumid[bang + 1..]), Some((false, _)))
}

/// Main package of family pfn -> install folder -> app Executable (HkPackagedExe).
fn hk_packaged_exe(pfn: &str, app_id: &str) -> Option<String> {
    hk_manifest_app(&hk_package_dir(pfn)?, app_id)
}

/// The program of a packaged app with full trust, with its folder.
pub fn packaged_exe_path(pfn: &str, app_id: &str) -> Option<String> {
    let dir = hk_package_dir(pfn)?;
    let exe = hk_manifest_app(&dir, app_id)?;
    Some(format!("{dir}\\{}", exe.replace('/', "\\")))
}

/// Win+G. Windows leaves this shortcut to Explorer. Checks current-user registration, Windows
/// GameDVR/GameBar enabled keys, and staged packages; launches via official `ms-gamebar:` protocol
/// first (with AUMID activation fallback) and never reports false readiness.
pub(crate) fn game_bar() {
    match aether_shell_core::programs::gamebar::detect() {
        aether_shell_core::programs::gamebar::Status::Installed(aumid) => {
            if !aether_shell_core::programs::gamebar::is_enabled() {
                log("Win+G: Game Bar is installed but disabled in Windows GameDVR/GameBar settings");
                crate::shell::toast::hk_toast("Game Bar is disabled — turn it on in Settings > Performance", 0xE7FC);
                return;
            }
            log("Win+G: opening Game Bar via ms-gamebar: protocol");
            if aether_shell_core::programs::gamebar::launch_overlay().is_err() {
                log("Win+G: protocol launch fallback to AUMID activation");
                hk_spawn_job(HkLaunchJob {
                    aumid,
                    args: String::new(),
                    orig: "ms-gamebar:".to_string(),
                    proto: true,
                });
            }
        }
        aether_shell_core::programs::gamebar::Status::NeedsRegistration(_) => {
            log("Win+G: Game Bar is staged on this PC but not registered for this account");
            crate::shell::toast::hk_toast("Game Bar needs repair in Settings > Performance", 0xE946);
        }
        aether_shell_core::programs::gamebar::Status::NotInstalled => {
            log("Win+G: Game Bar is not installed");
            crate::shell::toast::hk_toast("Game Bar is not installed. Get it in Settings > Performance", 0xE946);
        }
    }
}

/// Install folder of the main package of family `pfn`.
fn hk_package_dir(pfn: &str) -> Option<String> {
    // PACKAGE_FILTER_HEAD | PACKAGE_FILTER_DIRECT
    const FILTER: u32 = 0x10 | 0x20;
    let pw = to_wide_z(pfn);
    let (mut count, mut len) = (0u32, 0u32);
    // SAFETY: the first call only computes sizes; output pointers are NULL.
    let r = unsafe { FindPackagesByPackageFamily(pcw(&pw), FILTER, &mut count, None, &mut len, None, None) };
    if r != ERROR_INSUFFICIENT_BUFFER || count == 0 || len == 0 {
        return None;
    }
    let mut names: Vec<PWSTR> = vec![PWSTR(std::ptr::null_mut()); count as usize];
    let mut buf: Vec<u16> = vec![0; len as usize];
    let mut props: Vec<u32> = vec![0; count as usize];
    // SAFETY: names, buf, and props are sized by count/len from the first call.
    let r = unsafe {
        FindPackagesByPackageFamily(
            pcw(&pw),
            FILTER,
            &mut count,
            Some(names.as_mut_ptr()),
            &mut len,
            Some(PWSTR(buf.as_mut_ptr())),
            Some(props.as_mut_ptr()),
        )
    };
    if r != ERROR_SUCCESS || count == 0 {
        return None;
    }
    let mut dir = vec![0u16; MAX_PATH as usize];
    let mut n = MAX_PATH;
    // SAFETY: names[0] points into buf, which is still alive; dir is MAX_PATH long.
    let r = unsafe { GetPackagePathByFullName(PCWSTR(names[0].0 as *const u16), &mut n, Some(PWSTR(dir.as_mut_ptr()))) };
    if r != ERROR_SUCCESS {
        return None;
    }
    Some(wide_until_nul(&dir))
}

/// Packaged app launch job: aumid "pfn!appid", args, and the original target (for the UI fallback).
/// proto true = ActivateForProtocol with the URI in `args` (ms-settings:<page>); false = ActivateApplication.
pub(crate) struct HkLaunchJob {
    pub(crate) aumid: String,
    pub(crate) args: String,
    pub(crate) orig: String,
    pub(crate) proto: bool,
}

/// Packaged app activation. true on success.
fn hk_activate(job: &HkLaunchJob) -> bool {
    if aether_shell_core::programs::gamebar::is_gamebar_uri(&job.orig) {
        if hk_activate_mgr(&job.aumid, &job.orig, true) {
            return true;
        }
        log(&format!("activation: protocol failed for {}, falling back to ActivateApplication", job.aumid));
        if hk_activate_mgr(&job.aumid, "", false) {
            return true;
        }
        return !SHELL_MODE.get() && super::shell_exec(None, &job.orig, None, None) > 32;
    }
    if job.proto {
        return hk_activate_mgr(&job.aumid, &job.args, true);
    }
    let Some(bang) = job.aumid.find('!') else {
        return false;
    };
    // 1) Full trust package: DesktopAppXActivator (old path).
    if let Some(exe) = hk_packaged_exe(&job.aumid[..bang], &job.aumid[bang + 1..]) {
        if let Some(ok) = hk_activate_daxa(job, &exe) {
            if ok {
                return true;
            }
            log(&format!("activation: DesktopAppxActivator failed for {}, trying ApplicationActivationManager", job.aumid));
        }
    }
    // 2) Pure UWP (no full trust exe) or DesktopAppXActivator unavailable: ApplicationActivationManager.
    hk_activate_mgr(&job.aumid, &job.args, false)
}

/// CLSID_DesktopAppxActivator for full trust packages. None = COM object unavailable (nothing launched).
fn hk_activate_daxa(job: &HkLaunchJob, exe: &str) -> Option<bool> {
    let act: windows::core::Result<IW12DesktopAppXActivator> =
        // SAFETY: constant CLSID; the COM object is released automatically when leaving scope.
        unsafe { CoCreateInstance(&CLSID_DAXA, None::<&IUnknown>, CLSCTX_INPROC_SERVER) };
    let act = act.ok()?;
    let aumid_w = to_wide_z(&job.aumid);
    let exe_w = to_wide_z(exe);
    let args_w = to_wide_z(&job.args);
    let mut h = HANDLE(std::ptr::null_mut());
    // SAFETY: wide strings live for the call; h is an output parameter.
    let hr = unsafe { act.activate(pcw(&aumid_w), pcw(&exe_w), pcw(&args_w), &mut h) };
    if !h.0.is_null() {
        // SAFETY: h is the process handle returned by Activate; closed after use.
        unsafe {
            let _ = AllowSetForegroundWindow(GetProcessId(h));
            let _ = CloseHandle(h);
        }
    }
    Some(hr.is_ok())
}

/// ApplicationActivationManager (CLSID in twinui.appcore.dll, in-proc, not Explorer). Used for pure UWP apps.
// proto true = ActivateForProtocol with the URI as a shell item (ms-settings:<page>); false = ActivateApplication with args.
pub(crate) fn hk_activate_mgr(aumid: &str, arg: &str, proto: bool) -> bool {
    // 2026-11-18: Camera (pure UWP) failed to open in shell mode. The official sample uses CLSCTX_LOCAL_SERVER;
    // the old in-proc path is tried first (parity), then LOCAL_SERVER. Every failure is logged with its HRESULT.
    for (ctx, name) in [(CLSCTX_INPROC_SERVER, "inproc"), (CLSCTX_LOCAL_SERVER, "local")] {
        match hk_activate_mgr_ctx(aumid, arg, proto, ctx) {
            Ok(()) => return true,
            Err(e) => log(&format!("activation {name} failed for {aumid}: {e}")),
        }
    }
    false
}

fn hk_activate_mgr_ctx(aumid: &str, arg: &str, proto: bool, ctx: CLSCTX) -> Result<(), String> {
    let mgr: windows::core::Result<IApplicationActivationManager> =
        // SAFETY: constant CLSID; the COM object is released automatically when leaving scope.
        unsafe { CoCreateInstance(&ApplicationActivationManager, None::<&IUnknown>, ctx) };
    let mgr = mgr.map_err(|e| format!("CoCreateInstance 0x{:08X}", e.code().0 as u32))?;
    let aumid_w = to_wide_z(aumid);
    let pid: windows::core::Result<u32> = if proto {
        let uri_w = to_wide_z(arg);
        let item: windows::core::Result<IShellItem> =
            // SAFETY: uri_w is NUL-terminated and lives for the call; bind ctx NULL.
            unsafe { SHCreateItemFromParsingName(pcw(&uri_w), None::<&IBindCtx>) };
        let item = item.map_err(|e| format!("SHCreateItemFromParsingName 0x{:08X}", e.code().0 as u32))?;
        let arr: windows::core::Result<IShellItemArray> =
            // SAFETY: item lives for the call.
            unsafe { SHCreateShellItemArrayFromShellItem(&item) };
        let arr = arr.map_err(|e| format!("SHCreateShellItemArrayFromShellItem 0x{:08X}", e.code().0 as u32))?;
        // SAFETY: aumid_w is NUL-terminated and lives for the call; arr lives for the call.
        unsafe { mgr.ActivateForProtocol(pcw(&aumid_w), &arr) }
    } else {
        let args_w = to_wide_z(arg);
        // SAFETY: aumid_w and args_w are NUL-terminated and live for the call.
        unsafe { mgr.ActivateApplication(pcw(&aumid_w), pcw(&args_w), AO_NONE) }
    };
    match pid {
        Ok(pid) => {
            if pid != 0 {
                // SAFETY: AllowSetForegroundWindow only changes the focus permission for that pid.
                let _ = unsafe { AllowSetForegroundWindow(pid) };
            }
            Ok(())
        }
        Err(e) => Err(format!("{} 0x{:08X}", if proto { "ActivateForProtocol" } else { "ActivateApplication" }, e.code().0 as u32)),
    }
}

/// Job body on the launcher thread: CoInitializeEx MTA, activation, then CoUninitialize (only if init succeeded).
pub(crate) fn hk_launch_job(job: &HkLaunchJob) -> bool {
    // SAFETY: CoInitializeEx MTA is paired with CoUninitialize below only when it succeeds, on this thread.
    let com_own = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let ok = hk_activate(job);
    if com_own {
        // SAFETY: pairs with successful CoInitializeEx above.
        unsafe { CoUninitialize() };
    }
    ok
}

/// Launcher thread (HkLaunchThread). Sole owner of the job; failure -> the UI offers switching to regular Windows.
unsafe extern "system" fn hk_launch_thread(p: *mut c_void) -> u32 {
    // SAFETY: p comes from Box::into_raw in hk_launch_packaged; this thread is its sole owner.
    let job = unsafe { Box::from_raw(p as *mut HkLaunchJob) };
    // Shell mode + UWP app (including Settings via protocol): activation always fails after ~45 s without
    // Explorer as the shell, so it is not tried. The UWP host opens it through a hidden Explorer (windows_compat/store_host.rs;
    // with the host turned off, the old temporary-Explorer restart).
    if SHELL_MODE.get() && (job.proto || hk_is_uwp(&job.aumid)) {
        log(&format!("UWP app {} in shell mode: handing it to the UWP host", job.aumid));
        windows_compat::store_host::submit(*job);
        return 0;
    }
    if !hk_launch_job(&job) {
        if SHELL_MODE.get() {
            // Another packaged app that needs Explorer: retry through the UWP host.
            log(&format!("activation of {} failed in shell mode: retrying through the UWP host", job.aumid));
            windows_compat::store_host::submit(*job);
        } else {
            super::explorer::hk_post_needexp(&job.orig);
        }
    }
    0
}

/// Run a packaged app on a separate thread (HkLaunchPackaged). Thread creation fails -> the job is freed.
pub(crate) fn hk_launch_packaged(aumid: &str, args: &str, orig: &str) {
    hk_spawn_job(HkLaunchJob {
        aumid: aumid.to_string(),
        args: args.to_string(),
        orig: orig.to_string(),
        proto: false,
    });
}

/// Open `ms-settings:<page>` via ActivateForProtocol to the Settings AUMID (no Win32 equivalent).
/// Failure -> hk_launch_thread calls hk_post_needexp(uri) as usual.
pub(crate) fn hk_launch_settings_uri(uri: &str) {
    if let Some(page) = settings_page(uri) {
        return hk_spawn_job(HkLaunchJob { aumid: HK_SETTINGS_AUMID.to_string(), args: format!("page={page}"), orig: "ms-settings:".to_string(), proto: false });
    }
    hk_spawn_job(HkLaunchJob {
        aumid: HK_SETTINGS_AUMID.to_string(),
        args: uri.to_string(),
        orig: uri.to_string(),
        proto: true,
    });
}

/// "ms-settings:page=SettingsPageFonts": pages without an address of their own are opened by the name Windows has for them.
pub(crate) fn settings_page(uri: &str) -> Option<&str> {
    uri.strip_prefix("ms-settings:page=").filter(|p| {
        p.starts_with("SettingsPage")
            && p.len() < 80
            && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    })
}

/// Hand the job to a new launcher thread. Thread creation fails -> the job is freed.
fn hk_spawn_job(job: HkLaunchJob) {
    let raw = Box::into_raw(Box::new(job));
    // SAFETY: the thread parameter is the job pointer; ownership moves to the thread, or it is freed on failure.
    match unsafe {
        CreateThread(
            None,
            0,
            Some(hk_launch_thread),
            Some(raw as *const c_void),
            THREAD_CREATION_FLAGS(0),
            None,
        )
    } {
        Ok(h) => {
            // SAFETY: h is the handle of the thread just created; no need to wait.
            let _ = unsafe { CloseHandle(h) };
        }
        Err(_) => {
            // SAFETY: the thread was not created, so raw is used by nobody.
            drop(unsafe { Box::from_raw(raw) });
        }
    }
}

/// Win32 equivalents of Settings pages (HkSettingsAlt): (page, prefix, file, arguments).
/// prefix true = page only needs to start with this name; false = must match exactly. Case-insensitive matching.
const HK_SETTINGS_ALT: [(&str, bool, &str, Option<&str>); 9] = [
    ("network", true, "ncpa.cpl", None),
    ("powersleep", false, "powercfg.cpl", None),
    ("batterysaver", true, "powercfg.cpl", None),
    ("about", false, "msinfo32.exe", None),
    ("appsfeatures", false, "appwiz.cpl", None),
    ("sound", false, "mmsys.cpl", None),
    ("dateandtime", false, "timedate.cpl", None),
    ("regionlanguage", false, "intl.cpl", None),
    ("startupapps", false, "taskmgr.exe", Some("/0 /startup")),
];

/// Windows Security AUMID (SecHealthUI packaged app). Verified with Get-StartApps on this machine.
/// There is no Win32 equivalent for `ms-settings:windowsdefender`, so shell mode activates the packaged app.
pub(crate) const HK_SECHEALTH_AUMID: &str = "Microsoft.SecHealthUI_8wekyb3d8bbwe!SecHealthUI";
/// Settings app AUMID (pure UWP). Verified with Get-StartApps on this machine.
pub(crate) const HK_SETTINGS_AUMID: &str = "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";

/// Win32 equivalent for `ms-settings:<page>`: (file, arguments). None when there is no equivalent.
pub(crate) fn hk_settings_alt(page: &str) -> Option<(&'static str, Option<&'static str>)> {
    HK_SETTINGS_ALT.iter().find_map(|&(name, prefix, file, args)| {
        let hit = if prefix {
            page.get(..name.len()).map_or(false, |p| p.eq_ignore_ascii_case(name))
        } else {
            page.eq_ignore_ascii_case(name)
        };
        hit.then_some((file, args))
    })
}
