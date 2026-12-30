//! Global shortcuts, and starting programs, folders and Windows apps.
//! Deviation: ShellOpen(target,args) became the one-argument shell_open(&str) (variant with args: shell_open_with); the appmodel GetProcAddress is replaced by direct Appx calls.
use crate::features::windows_compat;
use super::prelude::*;
use std::ffi::c_void;
// Required by the #[windows_core::interface] expansion in IW12DesktopAppXActivator.
use windows::core::IUnknown_Vtbl;
use windows::Win32::Storage::Packaging::Appx::{FindPackagesByPackageFamily, GetPackagePathByFullName};
use windows::Win32::Storage::FileSystem::{DeleteFileW, GetFileAttributesW, INVALID_FILE_ATTRIBUTES};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IBindCtx, IStream, CLSCTX, CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::Com::StructuredStorage::IPropertyBag2;
use windows::Win32::System::Threading::{CreateThread, GetProcessId, OpenMutexW, SYNCHRONIZATION_ACCESS_RIGHTS, THREAD_CREATION_FLAGS};
use windows::Win32::UI::Shell::{AssocQueryStringW, ApplicationActivationManager, IApplicationActivationManager, IShellItem, IShellItemArray, SHCreateItemFromParsingName, SHCreateShellItemArrayFromShellItem, SHGetKnownFolderPath, ShellExecuteW, AO_NONE, ASSOCF_IS_PROTOCOL, ASSOCSTR_APPID, FOLDERID_Screenshots, KF_FLAG_CREATE, SIGDN_NORMALDISPLAY};
use windows::Win32::Graphics::Dwm::{DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount64};
use windows::Win32::Media::Audio::{eCapture, eCommunications, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Graphics::Imaging::{GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA, IWICBitmapFrameEncode, IWICImagingFactory, WICBitmapEncoderNoCache};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_DIB;

/// Short message in the notch (HkToast). glyph: Segoe MDL2 icon code (e.g. 0xE946).
pub fn hk_toast(msg: &str, glyph: u16) {
    if super::notch::NT_WND.get().0.is_null() {
        return super::popups::message(msg, glyph, false, 2600);
    }
    // at most 95 characters.
    *NT_MSG.borrow_mut() = msg.chars().take(95).collect();
    NT_MSG_WARN.set(false);
    NT_MSG_GLYPH.set(glyph);
    NT_HUD_KIND.set(HUD_MSG);
    if NT_STATE.get() == NT_OPEN {
        // Layered notch window: repaint via w12_invalidate (a raw InvalidateRect does not render).
        let _ = super::core_c1::w12_invalidate(super::notch::NT_WND.get(), None, false);
    } else {
        nt_show_temp(NT_HUD, 2600);
    }
}

static TOASTS: aether_core::sync::MsgQueue<(String, u16)> = aether_core::sync::MsgQueue::new();

/// `hk_toast` from any thread.
pub fn toast_from_thread(msg: String, glyph: u16) {
    let _ = TOASTS.post(MSG.get(), WM_W12_TOAST, 0, (msg, glyph));
}

/// WM_W12_TOAST (UI thread).
pub fn show_waiting_toasts() {
    for (msg, glyph) in TOASTS.drain() {
        hk_toast(&msg, glyph);
    }
}

// ---------------------------------------------------------------- packaged apps without Explorer

/// CLSID DesktopAppXActivator (in-proc twinui.appcore.dll). Same as kClsidDaxa in C.
const CLSID_DAXA: GUID = GUID::from_u128(0x168eb462_775f_42ae_9111_d714b2306c2e);

/// DesktopAppXActivator interface. IID f158268a-d5a5-45ce-99cf-00d6c3f3fc0a same as kIidDaxa in C.
#[windows_core::interface("f158268a-d5a5-45ce-99cf-00d6c3f3fc0a")]
unsafe trait IW12DesktopAppXActivator: IUnknown {
    unsafe fn Activate(&self, aumid: PCWSTR, package_relative_exe: PCWSTR, args: PCWSTR, proc_handle: *mut HANDLE) -> HRESULT;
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
fn wide_until_nul(w: &[u16]) -> String {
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
fn game_bar() {
    match crate::gamebar::detect() {
        crate::gamebar::Status::Installed(aumid) => {
            if !crate::gamebar::is_enabled() {
                log("Win+G: Game Bar is installed but disabled in Windows GameDVR/GameBar settings");
                hk_toast("Game Bar is disabled — turn it on in Settings > Performance", 0xE7FC);
                return;
            }
            log("Win+G: opening Game Bar via ms-gamebar: protocol");
            if crate::gamebar::launch_overlay().is_err() {
                log("Win+G: protocol launch fallback to AUMID activation");
                hk_spawn_job(HkLaunchJob {
                    aumid,
                    args: String::new(),
                    orig: "ms-gamebar:".to_string(),
                    proto: true,
                });
            }
        }
        crate::gamebar::Status::NeedsRegistration(_) => {
            log("Win+G: Game Bar is staged on this PC but not registered for this account");
            hk_toast("Game Bar needs repair in Settings > Performance", 0xE946);
        }
        crate::gamebar::Status::NotInstalled => {
            log("Win+G: Game Bar is not installed");
            hk_toast("Game Bar is not installed. Get it in Settings > Performance", 0xE946);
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

static NEEDEXP_QUEUE: aether_core::sync::MsgQueue<(usize, String)> = aether_core::sync::MsgQueue::new();

/// Drain queued `WM_W12_NEEDEXP` requests on the UI thread (zero raw pointers in `LPARAM`).
pub fn drain_needexp() -> Vec<(usize, String)> {
    NEEDEXP_QUEUE.drain()
}

/// Send `WM_W12_NEEDEXP` to the shell window via safe `MsgQueue` (`LPARAM(0)`).
fn hk_post_needexp(target: &str) {
    hk_post_needexp_kind(target, 0);
}

/// `kind` 0 = "switch to regular Windows" dialog, 1 = temporary Explorer without a dialog (hk_temp_explorer).
fn hk_post_needexp_kind(target: &str, kind: usize) {
    let _ = NEEDEXP_QUEUE.post(MSG.get(), WM_W12_NEEDEXP, kind, (kind, target.to_string()));
}

/// Packaged app activation. true on success.
fn hk_activate(job: &HkLaunchJob) -> bool {
    if crate::gamebar::is_gamebar_uri(&job.orig) {
        if hk_activate_mgr(&job.aumid, &job.orig, true) {
            return true;
        }
        log(&format!("activation: protocol failed for {}, falling back to ActivateApplication", job.aumid));
        if hk_activate_mgr(&job.aumid, "", false) {
            return true;
        }
        return !SHELL_MODE.get() && shell_exec(None, &job.orig, None, None) > 32;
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
    let hr = unsafe { act.Activate(pcw(&aumid_w), pcw(&exe_w), pcw(&args_w), &mut h) };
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
fn hk_activate_mgr(aumid: &str, arg: &str, proto: bool) -> bool {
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
            hk_post_needexp(&job.orig);
        }
    }
    0
}

/// Run a packaged app on a separate thread (HkLaunchPackaged). Thread creation fails -> the job is freed.
fn hk_launch_packaged(aumid: &str, args: &str, orig: &str) {
    hk_spawn_job(HkLaunchJob {
        aumid: aumid.to_string(),
        args: args.to_string(),
        orig: orig.to_string(),
        proto: false,
    });
}

/// Open `ms-settings:<page>` via ActivateForProtocol to the Settings AUMID (no Win32 equivalent).
/// Failure -> hk_launch_thread calls hk_post_needexp(uri) as usual.
fn hk_launch_settings_uri(uri: &str) {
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
fn settings_page(uri: &str) -> Option<&str> {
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

// ---------------------------------------------------------------- replacement Settings pages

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
const HK_SECHEALTH_AUMID: &str = "Microsoft.SecHealthUI_8wekyb3d8bbwe!SecHealthUI";

/// Settings app AUMID (pure UWP). Verified with Get-StartApps on this machine.
pub(crate) const HK_SETTINGS_AUMID: &str = "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";

/// Win32 equivalent for `ms-settings:<page>`: (file, arguments). None when there is no equivalent.
fn hk_settings_alt(page: &str) -> Option<(&'static str, Option<&'static str>)> {
    HK_SETTINGS_ALT.iter().find_map(|&(name, prefix, file, args)| {
        let hit = if prefix {
            page.get(..name.len()).map_or(false, |p| p.eq_ignore_ascii_case(name))
        } else {
            page.eq_ignore_ascii_case(name)
        };
        hit.then_some((file, args))
    })
}

// ---------------------------------------------------------------- ShellExecute

/// Turn Option<Vec<u16>> into a PCWSTR (NULL when None).
fn opt_pcw(o: &Option<Vec<u16>>) -> PCWSTR {
    match o {
        Some(w) => pcw(w),
        None => PCWSTR::null(),
    }
}

/// ShellExecuteW with optional arguments. A result above 32 means success (INT_PTR).
fn shell_exec(verb: Option<&str>, file: &str, params: Option<&str>, dir: Option<&str>) -> isize {
    let v = verb.map(to_wide_z);
    let f = to_wide_z(file);
    let p = params.map(to_wide_z);
    let d = dir.map(to_wide_z);
    // SAFETY: all wide buffers are NUL-terminated and live until the call finishes.
    unsafe { ShellExecuteW(None, opt_pcw(&v), pcw(&f), opt_pcw(&p), opt_pcw(&d), SW_SHOWNORMAL).0 as isize }
}

/// Shell mode (ShellModeOpen): true when the target is handled (launched or offered a switch).
/// false = a normal ShellExecute.
fn shell_mode_open(target: &str, args: Option<&str>) -> bool {
    if args.is_none() && crate::to_windows::always(target) {
        log("this program always opens with the Windows desktop");
        hk_temp_explorer(target.trim().trim_matches('"').to_string());
        return true;
    }
    const APPS: &str = "shell:AppsFolder\\";
    // explorer.exe and control.exe called without special arguments would start the Explorer shell in shell mode.
    // Both are redirected to aetherfiles (IExplorerBrowser), which can also host Control Panel. Other arguments
    // (e.g. `explorer /select,...`, `control ncpa.cpl`) are left unchanged.
    let base = target.rsplit(['\\', '/']).next().unwrap_or(target);
    let arg = args.map(str::trim).unwrap_or("");
    if target.eq_ignore_ascii_case("control") || base.eq_ignore_ascii_case("control.exe") {
        if arg.is_empty() {
            // Standalone AetherRS Control Panel app; falls back to Windows' own Control Panel via rundll32
            // (never merged into File Explorer).
            if !crate::apps::open_control_panel() {
                let _ = aether_core::pe_info::open_classic_control_panel();
            }
            return true;
        }
    } else if target.eq_ignore_ascii_case("explorer") || base.eq_ignore_ascii_case("explorer.exe") {
        if arg.is_empty() || (!arg.starts_with('/') && !arg.starts_with('-')) {
            crate::shell::core_c3b::open_folder_window(arg.trim_matches('"'));
            return true;
        }
    }
    if target.get(..APPS.len()).map_or(false, |p| p.eq_ignore_ascii_case(APPS)) {
        let aumid = &target[APPS.len()..];
        // Win32 apps in AppsFolder (without '!') work through ShellExecute without Explorer.
        if !aumid.contains('!') {
            return false;
        }
        hk_launch_packaged(aumid, args.unwrap_or(""), target);
        return true;
    }
    if crate::gamebar::is_gamebar_uri(target) {
        game_bar();
        return true;
    }
    if target.get(..12).map_or(false, |p| p.eq_ignore_ascii_case("ms-settings:")) {
        if target[12..].eq_ignore_ascii_case("windowsdefender") {
            // Activation failure -> hk_launch_job falls back to hk_post_needexp(orig) (switch dialog), like other packaged apps.
            hk_launch_packaged(HK_SECHEALTH_AUMID, args.unwrap_or(""), target);
            return true;
        }
        // The real Settings app opens through the UWP host. With the host turned off, pages that have a
        // Win32 equivalent open that instead (no Explorer restart).
        let alt = if ini_int("shell", "uwphost", 1) == 0 { hk_settings_alt(&target[12..]) } else { None };
        match alt {
            Some((file, alt_args)) => {
                if !crate::apps::open_builtin(file, alt_args) {
                    shell_exec(None, file, alt_args, None);
                }
            }
            None => hk_launch_settings_uri(target),
        }
        return true;
    }
    // Other URIs ("scheme:..."): when the handler is a packaged app, run that app with the URI as the argument.
    let Some(colon) = target.find(':') else {
        return false;
    };
    if !(2..=40).contains(&colon) || args.is_some() {
        return false; // "C:\..." and regular files
    }
    if !target[..colon].chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '.' | '+')) {
        return false;
    }
    let scheme = to_wide_z(&target[..colon]);
    let mut n: u32 = 300;
    let mut buf = vec![0u16; 300];
    // SAFETY: scheme is NUL-terminated; buf is 300 long, matching capacity n.
    let hr = unsafe {
        AssocQueryStringW(
            ASSOCF_IS_PROTOCOL,
            ASSOCSTR_APPID,
            pcw(&scheme),
            PCWSTR::null(),
            Some(PWSTR(buf.as_mut_ptr())),
            &mut n,
        )
    };
    if hr.is_err() {
        return false;
    }
    let app_id = wide_until_nul(&buf);
    if !app_id.contains('!') {
        return false;
    }
    hk_launch_packaged(&app_id, target, target);
    true
}

static LAST_OPENED_FILE: std::sync::Mutex<(String, u64)> = std::sync::Mutex::new((String::new(), 0));

/// Record a file path that the shell is about to open so `hijack_broken_openwith` can recover it
/// if Windows COM-activates `OpenWith.exe -Embedding` without passing the path on the command line.
pub fn record_opened_file(path: &str) {
    if let Ok(mut g) = LAST_OPENED_FILE.lock() {
        *g = (path.to_string(), unsafe { windows::Win32::System::SystemInformation::GetTickCount64() });
    }
}

/// Return the most recently opened file path if recorded within `max_age_ms`.
pub fn recent_opened_file(max_age_ms: u64) -> Option<String> {
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    let g = LAST_OPENED_FILE.lock().ok()?;
    if !g.0.is_empty() && now.saturating_sub(g.1) <= max_age_ms && std::path::Path::new(&g.0).is_file() {
        Some(g.0.clone())
    } else {
        None
    }
}

/// `ShellOpen(target)` without arguments (used by Rust callers). An empty target is ignored.
pub fn shell_open(target: &str) {
    if let Some(page) = own_page(target).filter(|_| ini_int("shell", "ownsettings", 1) != 0) {
        return super::core_c3b::open_aether_settings(Some(&format!("--page={page}")));
    }
    match target.split_once(".exe ") {
        Some((exe, args)) if !exe.contains(['\\', '/', ' ']) => shell_open_with(&format!("{exe}.exe"), Some(args.trim())),
        _ => shell_open_with(target, None),
    }
}

/// The page of AetherRS Settings that has what this page of Windows Settings has. `None` = only Windows has it.
pub fn own_page(target: &str) -> Option<&'static str> {
    let page = target.get(..12).filter(|p| p.eq_ignore_ascii_case("ms-settings:")).and_then(|_| target.get(12..))?;
    Some(match page.to_ascii_lowercase().as_str() {
        "" => "home",
        "display" | "sound" | "apps-volume" => "display",
        "bluetooth" | "network" | "network-status" | "network-wifi" | "network-vpn" | "network-airplanemode" | "network-mobilehotspot" => "network",
        "powersleep" | "batterysaver" | "batterysaver-usagedetails" => "system",
        "personalization" => "personal",
        "personalization-background" => "background",
        "personalization-colors" => "appearance",
        "themes" => "themes",
        "taskbar" => "dock",
        "notifications" => "notch",
        "easeofaccess" => "access",
        "dateandtime" => "time",
        "privacy" | "privacy-webcam" | "privacy-microphone" | "privacy-location" => "privacy",
        "windowsupdate" => "updates",
        _ => return None,
    })
}

/// `ShellOpen(target, args)`: shell mode via shell_mode_open, then a regular ShellExecute.
pub fn shell_open_with(target: &str, args: Option<&str>) {
    if target.is_empty() {
        return;
    }
    if target.eq_ignore_ascii_case("ms-settings:nightlight") {
        crate::shell::nightlight::open_settings();
        return;
    }
    if args.is_none() && super::starting::again(target) {
        return;
    }
    // Files are looked at and started on a worker: a sleeping disk, a network folder or a slow virus scan must not
    // hold the taskbar. What isn't a plain document comes back through `open_rest_deliver`.
    if args.is_none() && crate::apps::is_disk_path(target) {
        let t = target.to_string();
        let msg = MSG.get().0 as isize;
        launch_thread(move || {
            if !open_document(&t) {
                OPEN_REST.lock().unwrap_or_else(|e| e.into_inner()).push(t);
                // SAFETY: posting to our message window; it fails harmlessly while the shell closes.
                let _ = unsafe { PostMessageW(Some(HWND(msg as *mut std::ffi::c_void)), WM_W12_OPENREST, WPARAM(0), LPARAM(0)) };
            }
        });
        return;
    }
    open_rest(target, args);
}

/// Targets a worker handed back: programs, shortcuts, and paths that are not files.
static OPEN_REST: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

pub fn open_rest_deliver() {
    let list = std::mem::take(&mut *OPEN_REST.lock().unwrap_or_else(|e| e.into_inner()));
    for t in list {
        open_rest(&t, None);
    }
}

/// Run `f` on its own thread with COM, for calls into the shell that can take long.
fn launch_thread(f: impl FnOnce() + Send + 'static) {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    let _ = std::thread::Builder::new().name("launch".into()).spawn(move || {
        // SAFETY: COM is balanced on this thread.
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok();
        f();
        if com {
            unsafe { CoUninitialize() };
        }
    });
}

/// Start a program or open a link without holding the taskbar until Windows is done with it.
pub(crate) fn start_aside(file: &str, params: Option<String>, dir: Option<String>) {
    let f = file.to_string();
    launch_thread(move || {
        let r = shell_exec_wait(&f, params.as_deref(), dir.as_deref(), false);
        if r <= 32 {
            log(&format!("{f} could not be started ({r})"));
        }
    });
}

/// Open a document with the user's default, an AetherRS app, or the Open With window. False when `target` is a
/// program, a shortcut, or not a file at all. Runs on a worker thread: no shell state here.
fn open_document(target: &str) -> bool {
    let cleaned = target.trim().trim_matches('"');
    let p = std::path::Path::new(cleaned);
    if !p.is_file() {
        return false;
    }
    record_opened_file(cleaned);
    let ext = p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).unwrap_or_default();
    if matches!(ext.as_str(), "exe" | "lnk" | "bat" | "cmd" | "com" | "msi" | "msc" | "cpl" | "url" | "ps1" | "scr") {
        return false;
    }
    // Route document opening through `aetherfiles.exe --open` (universal 6-source Win32/Office/UWP
    // activator) so `aethershell.exe` stays decoupled from `files::openwith` (3,700+ LOC) while
    // preserving exact document activation, UserChoice, and AetherRS handler routing.
    let fm = crate::log::exe_dir().join("aetherfiles.exe");
    if fm.is_file() && std::process::Command::new(&fm).args(["--open", cleaned]).spawn().is_ok() {
        return true;
    }
    let dir = p.parent().map(|d| d.to_string_lossy().into_owned());
    if shell_exec_wait(cleaned, None, dir.as_deref(), true) > 32 {
        return true;
    }
    open_with_window(cleaned);
    true
}

fn open_with_window(target: &str) {
    let exe = crate::log::exe_dir().join("aetherfiles.exe");
    if exe.is_file() {
        let _ = std::process::Command::new(&exe).args(["--openwith", target]).spawn();
    }
}

/// `shell_exec` for a worker thread: Windows finishes the launch before this returns. Above 32 = started.
fn shell_exec_wait(file: &str, params: Option<&str>, dir: Option<&str>, quiet: bool) -> isize {
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
    let f = to_wide_z(file);
    let p = params.map(to_wide_z);
    let d = dir.map(to_wide_z);
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: if quiet { SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI } else { SEE_MASK_NOASYNC },
        lpFile: pcw(&f),
        lpParameters: opt_pcw(&p),
        lpDirectory: opt_pcw(&d),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: every buffer lives until the call returns.
    match unsafe { ShellExecuteExW(&mut sei) } {
        Ok(()) => 33,
        Err(_) => (sei.hInstApp.0 as isize).min(32),
    }
}

/// Everything `shell_open_with` does for targets that are not documents. UI thread.
fn open_rest(target: &str, args: Option<&str>) {
    // Built-in Windows apps replaced by switched-on AetherRS apps (Task Manager, Disk Cleanup, Notepad, Calculator, Clock).
    if crate::apps::open_builtin(target, args) {
        return;
    }
    // The "File Explorer" entry from AppsFolder (Start, search, all apps list) always opens
    // File Explorer, like the dock pin and Win+E. open_folder_window falls back to explorer.exe only outside
    // shell mode when aetherfiles.exe is missing.
    if args.is_none() && target.eq_ignore_ascii_case("shell:AppsFolder\\Microsoft.Windows.Explorer") {
        crate::shell::core_c3b::open_folder_window("");
        return;
    }
    if SHELL_MODE.get() && shell_mode_open(target, args) {
        return;
    }
    if let Some(page) = settings_page(target) {
        let args = format!("page={page}");
        launch_thread(move || {
            if !hk_activate_mgr(HK_SETTINGS_AUMID, &args, false) {
                shell_exec_wait("ms-settings:", None, None, false);
            }
        });
        return;
    }
    let (t, a) = (target.to_string(), args.map(str::to_string));
    launch_thread(move || {
        if a.is_none() && super::starting::is_program(&t) {
            super::starting::run(&t);
            return;
        }
        let r = shell_exec_wait(&t, a.as_deref(), None, false);
        // SE_ERR_NOASSOC: AetherRS's own Open With window.
        if r == 31 && a.is_none() && std::path::Path::new(&t).is_file() {
            open_with_window(&t);
        }
    });
}

// ---------------------------------------------------------------- "needs Explorer" message and mode switching

/// HKCU key for the switch message (Software\AetherRS).
const AETHER_KEY: &str = "Software\\AetherRS";

/// aetherboot instance mutex name (opened with SYNCHRONIZE).
const BOOT_MUTEX: &str = "AetherRSBootSingleInstance";

/// Path of aetherboot.exe in the app folder (BootExePath). None when the file is missing.
pub fn boot_exe_path() -> Option<String> {
    let p = format!("{}\\aetherboot.exe", DIR.borrow());
    let w = to_wide_z(&p);
    // SAFETY: w is NUL-terminated and lives for the call.
    let attr = unsafe { GetFileAttributesW(pcw(&w)) };
    (attr != INVALID_FILE_ATTRIBUTES).then_some(p)
}

/// Shell item display name for the message (the SHCreateItemFromParsingName part of HkNeedExplorer). None on failure.
fn shell_display_name(target: &str) -> Option<String> {
    let w = to_wide_z(target);
    // SAFETY: w is NUL-terminated and lives for the call.
    let si: IShellItem = unsafe { SHCreateItemFromParsingName(pcw(&w), None::<&IBindCtx>) }.ok()?;
    // SAFETY: si is valid; the GetDisplayName string must be freed with CoTaskMemFree below.
    let p = unsafe { si.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok()?;
    // SAFETY: p.0 points to a NUL-terminated string from COM.
    let s = unsafe { from_pcwstr(p.0 as *const u16) };
    // SAFETY: p comes from GetDisplayName and has not been freed yet.
    unsafe { CoTaskMemFree(Some(p.0 as *const c_void)) };
    (!s.is_empty()).then_some(s)
}

/// Display name for a launch target in messages ("Windows Settings", "Camera", ...).
pub(crate) fn hk_target_name(target: &str) -> String {
    if crate::gamebar::is_gamebar_uri(target) {
        "Xbox Game Bar".to_string()
    } else if target.get(..12).map_or(false, |p| p.eq_ignore_ascii_case("ms-settings:")) {
        if target.get(12..).map_or(false, |p| p.eq_ignore_ascii_case("windowsdefender")) {
            "Windows Security".to_string()
        } else {
            "Settings".to_string()
        }
    } else {
        shell_display_name(target).unwrap_or_else(|| target.to_string())
    }
}

/// An app could not be opened here: offer the Windows desktop for it. The WM_W12_NEEDEXP receiver calls this with the
/// String unpacked from the Box (LPARAM contract).
pub fn hk_need_explorer(target: String) {
    crate::to_windows::offer(&target, &hk_target_name(&target), 0);
}

/// The Windows version of one of our own apps, or None when Windows has none.
pub fn windows_version(exe: &str) -> Option<&'static str> {
    Some(match exe.rsplit(['\\', '/']).next()?.to_ascii_lowercase().as_str() {
        "aetherfiles.exe" => crate::to_windows::FOLDER,
        "aethernotepad.exe" => "shell:AppsFolder\\Microsoft.WindowsNotepad_8wekyb3d8bbwe!App",
        "aethercalc.exe" => "shell:AppsFolder\\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
        "aetherclock.exe" => "shell:AppsFolder\\Microsoft.WindowsAlarms_8wekyb3d8bbwe!App",
        "aetherphotos.exe" => "shell:AppsFolder\\Microsoft.Windows.Photos_8wekyb3d8bbwe!App",
        "aethermedia.exe" => "shell:AppsFolder\\Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic",
        "aethercam.exe" => "shell:AppsFolder\\Microsoft.WindowsCamera_8wekyb3d8bbwe!App",
        "aetherrecorder.exe" => "shell:AppsFolder\\Microsoft.WindowsSoundRecorder_8wekyb3d8bbwe!App",
        "aethersnip.exe" => "shell:AppsFolder\\Microsoft.ScreenSketch_8wekyb3d8bbwe!App",
        "aethersettings.exe" => "ms-settings:",
        "aethercleanup.exe" => "ms-settings:storagesense",
        "aethervolmixer.exe" => "ms-settings:apps-volume",
        "aethertaskmgr.exe" => "taskmgr.exe",
        _ => return None,
    })
}

/// Open the Windows version of one of our own apps, past everything that would turn it around to ours again.
pub fn open_windows_version(exe: &str) {
    let Some(t) = windows_version(exe) else { return };
    if t == crate::to_windows::FOLDER {
        // File Explorer needs the Windows desktop; AetherRS comes back when its windows are closed.
        if SHELL_MODE.get() {
            hk_temp_explorer(t.to_string());
        } else {
            start_aside("explorer.exe", None, None);
        }
    } else if !SHELL_MODE.get() || t == "taskmgr.exe" {
        start_aside(t, None, None);
    } else if let Some(aumid) = t.strip_prefix("shell:AppsFolder\\") {
        hk_launch_packaged(aumid, "", t);
    } else {
        hk_launch_settings_uri(t);
    }
}

/// Temporary Explorer (2026-11-18, user request): shell mode is handed to Explorer so UWP apps can show.
/// aetherboot sees the `TempExplorer` flag, runs Explorer + regular AetherRS, opens `target`, then returns to
/// full AetherRS once no UWP app windows remain.
pub fn hk_temp_explorer(target: String) {
    if !SHELL_MODE.get() {
        shell_open(&target);
        return;
    }
    let _ = crate::reg::set_our_dword("TempExplorer", 1);
    shell_switch_to_windows(Some(&target));
}

/// ShellSwitchToWindows: shell mode -> regular Windows. aetherboot sees exit code 0 and starts Explorer.
/// `pending` (may be None) is opened by aetherboot after the Explorer taskbar appears (HKCU\Software\AetherRS OpenAfterSwitch).
/// Does nothing outside shell mode.
pub fn shell_switch_to_windows(pending: Option<&str>) {
    if !SHELL_MODE.get() {
        return;
    }
    match pending.filter(|p| !p.is_empty()) {
        Some(p) => {
            crate::reg::set_string(AETHER_KEY, "OpenAfterSwitch", p);
        }
        None => {
            crate::reg::delete_value(AETHER_KEY, "OpenAfterSwitch");
        }
    }
    shell_leave();
}

/// Close the shell so that Windows can take over. `aetherboot` asks for this too (`aether:switch-explorer`).
pub fn shell_leave() {
    let mname = to_wide_z(BOOT_MUTEX);
    // SAFETY: mname is NUL-terminated and lives for the call; a handle that opens is closed right away.
    match unsafe { OpenMutexW(SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000), false, pcw(&mname)) } {
        Ok(h) => {
            // SAFETY: h is the mutex handle just opened.
            let _ = unsafe { CloseHandle(h) };
        }
        Err(_) => EXPLORER_ON_EXIT.set(true),
    }
    // The UWP host's hidden Explorer is already the shell: it only has to show its taskbar, and nothing may
    // start a second explorer.exe (it would only open a File Explorer window).
    if windows_compat::store_host::detach_to_windows() {
        EXPLORER_ON_EXIT.set(false);
    }
    log("switching to regular Windows (user request)");
    // SAFETY: WM_CLOSE without pointer parameters to the shell window.
    let _ = unsafe { PostMessageW(Some(MSG.get()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
}

/// NormalSwitchToShell: regular Windows -> full AetherRS. Ask for confirmation, then run aetherboot --switch.
pub fn normal_switch_to_shell() {
    if SHELL_MODE.get() {
        return;
    }
    let Some(exe) = boot_exe_path() else {
        return;
    };
    let text = to_wide_z(
        "Windows Explorer will stop and AetherRS will replace the desktop shell for much lower RAM usage.\n\n\
         Open File Explorer windows will close; all other app windows stay open.\n\
         To restore regular Windows 11 anytime, open the AetherRS app and click Stop on the Home page.\n\nContinue?",
    );
    let caption = to_wide_z("AetherRS");
    // SAFETY: text and caption are NUL-terminated and live for the call.
    let r = unsafe {
        crate::lang::MessageBoxW(
            None,
            pcw(&text),
            pcw(&caption),
            MB_YESNO | MB_ICONQUESTION | MB_SETFOREGROUND | MB_TOPMOST,
        )
    };
    if r != IDYES {
        return;
    }
    let dir = DIR.borrow().clone();
    shell_exec(Some("open"), &exe, Some("--switch"), Some(dir.as_str()));
}

/// Some app window is visible and not minimized (using the same `is_task_window` filter).
fn desk_has_visible_app() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetTopWindow, GetWindow, IsIconic, GW_HWNDNEXT};
    let mut w = unsafe { GetTopWindow(None) }.unwrap_or_default();
    while !w.0.is_null() {
        if is_task_window(w) && !unsafe { IsIconic(w) }.as_bool() {
            return true;
        }
        w = unsafe { GetWindow(w, GW_HWNDNEXT) }.unwrap_or_default();
    }
    false
}

/// ShowDesktopToggle, changed: while some app is still visible (including ones opened after
/// a previous Win+D, e.g. Task Manager), minimize all of them and MERGE them into the restore list. Restore only
/// when no app is visible anymore. Before, one old window that was still minimized made the second press
/// always restore, and new windows were not minimized.
pub fn show_desktop_toggle() {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::IsWindow;
    use super::core_c3b::SD_WINS;
    if !desk_has_visible_app() && desk_restore_all() {
        return;
    }
    let earlier: Vec<HWND> = SD_WINS.borrow().to_vec();
    desk_minimize_all(None);
    let mut minimized = SD_WINS.borrow_mut();
    for h in earlier {
        if !minimized.contains(&h) && unsafe { IsWindow(Some(h)) }.as_bool() {
            minimized.push(h);
        }
    }
}

// ---------------------------------------------------------------- dock, cycling through programs, items, calendar

/// Index of the n-th (1-based) dock item of type IT_APP (HkDockItem). None when there is none.
fn hk_dock_item(n: i32) -> Option<usize> {
    let count = NITEMS.get().max(0) as usize;
    let items = ITEMS.borrow();
    let mut seen = 0;
    for (i, it) in items.iter().take(count).enumerate() {
        if it.ty == IT_APP {
            seen += 1;
            if seen == n {
                return Some(i);
            }
        }
    }
    None
}

/// Win+Shift+n (how 0): new instance. Win+Ctrl+n (how 1): last window, cycling when the app is already active.
/// Win+Alt+n (how 2): app menu (jump list) from the dock pill.
fn hk_dock(n: i32, how: i32) {
    let Some(i) = hk_dock_item(n) else {
        return;
    };
    let (ai, pill_i, item_x, item_w) = {
        let items = ITEMS.borrow();
        let Some(it) = items.get(i) else {
            return;
        };
        (it.app, it.pill, it.x, it.w)
    };
    if ai < 0 || ai >= apps_count() {
        return;
    }
    if how == 0 {
        click_app(ai, true);
        return;
    }
    if how == 1 {
        let wins: Vec<HWND> = match APPS.borrow().get(ai as usize) {
            Some(a) => a.wins.clone(),
            None => return,
        };
        if wins.is_empty() {
            click_app(ai, false);
            return;
        }
        // SAFETY: GetForegroundWindow does not read our memory.
        let fg = unsafe { GetForegroundWindow() };
        let cur = wins.iter().rposition(|&w| w == fg).map_or(-1i64, |c| c as i64);
        let next = if cur < 0 { 0 } else { (cur as usize + 1) % wins.len() };
        quiet_start(1000);
        activate_window(wins[next]);
        return;
    }
    if !(0..NBOTTOM).contains(&pill_i) {
        return;
    }
    let pill = {
        let pills = PILLS.borrow();
        match pills.get(pill_i as usize) {
            Some(p) if !p.h.0.is_null() && p.shown => *p,
            _ => return,
        }
    };
    let (mid, side) = ((item_x + item_w / 2.0) as i32, super::core_c2::bar_side());
    let pt = if side == 0 {
        POINT { x: pill.x + mid, y: pill.y }
    } else {
        POINT { x: if side == 1 { pill.x + pill.w } else { pill.x }, y: pill.y + mid }
    };
    app_menu(pill.h, pt, ai);
}

/// Win+T / Win+Shift+T (dir +1 / -1): move between dock apps that have windows, in dock order (HkCycleDock).
fn hk_cycle_dock(dir: i32) {
    // SAFETY: GetForegroundWindow does not read our memory.
    let fg = unsafe { GetForegroundWindow() };
    let count = NITEMS.get().max(0) as usize;
    // Window list per app that has windows, in dock order; cur = position of the active app.
    let mut list: Vec<Vec<HWND>> = Vec::new();
    let mut cur: Option<usize> = None;
    {
        let items = ITEMS.borrow();
        let apps = APPS.borrow();
        for it in items.iter().take(count) {
            if it.ty != IT_APP || it.app < 0 || it.app >= apps_count() {
                continue;
            }
            let Some(a) = apps.get(it.app as usize) else {
                continue;
            };
            if a.wins.is_empty() {
                continue;
            }
            if a.wins.contains(&fg) {
                cur = Some(list.len());
            }
            list.push(a.wins.clone());
        }
    }
    let n = list.len();
    if n == 0 {
        return;
    }
    let next = match cur {
        None => {
            if dir > 0 {
                0
            } else {
                n - 1
            }
        }
        Some(c) => ((c as i64 + dir as i64 + n as i64) % n as i64) as usize,
    };
    quiet_start(1000);
    activate_window(list[next][0]);
}

/// Activate the first dock item of type `ty` whose pill is visible (HkItem). true when found and activated.
fn hk_item(ty: i32) -> bool {
    let count = NITEMS.get().max(0) as usize;
    let found = {
        let items = ITEMS.borrow();
        let pills = PILLS.borrow();
        items.iter().take(count).enumerate().find_map(|(i, it)| {
            let shown = it.pill >= 0 && it.pill < NBOTTOM && pills.get(it.pill as usize).map_or(false, |p| p.shown);
            (it.ty == ty && shown).then_some(i)
        })
    };
    match found {
        Some(i) => {
            activate_item(i as i32, false);
            true
        }
        None => false,
    }
}

/// Win+N / Win+Alt+D: calendar + notifications (PN_CAL), from the dock clock when visible (HkCalendar).
fn hk_calendar() {
    if hk_item(IT_BELL) || hk_item(IT_CLOCK) || hk_item(IT_TCLOCK) {
        return;
    }
    let mut work = RECT::default();
    // SAFETY: work is a RECT that lives for the call; SPI_GETWORKAREA fills the RECT.
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    panel_toggle(PN_CAL, work.right - s(170.0), work.bottom);
}

// ---------------------------------------------------------------- Win+, : peek at the desktop

// Topmost window holding a DWM thumbnail of the AetherRS desktop (DESK). Source: g_hkPeekWnd, g_hkPeekTh, g_hkPeekT0.
static HK_PEEK_WND: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
static HK_PEEK_TH: SyncCell<Cell<isize>> = SyncCell::new(Cell::new(0));
static HK_PEEK_T0: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
static HK_PEEK_REG: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// HkPeekEnd: release the DWM thumbnail then destroy the peek window.
fn hk_peek_end() {
    let th = HK_PEEK_TH.get();
    if th != 0 {
        // SAFETY: th is the DWM thumbnail id created by hk_peek.
        let _ = unsafe { DwmUnregisterThumbnail(th) };
        HK_PEEK_TH.set(0);
    }
    let wnd = HK_PEEK_WND.get();
    if !wnd.0.is_null() {
        // SAFETY: wnd is the peek window created by hk_peek.
        let _ = unsafe { DestroyWindow(wnd) };
        HK_PEEK_WND.set(HWND(std::ptr::null_mut()));
    }
}

/// HkPeekTick (TIMERPROC): close the peek after Win is released, or force close after 20 seconds.
unsafe extern "system" fn hk_peek_tick(h: HWND, _msg: u32, id: usize, _time: u32) {
    // SAFETY: GetAsyncKeyState and GetTickCount have no preconditions.
    let held = unsafe { GetAsyncKeyState(VK_LWIN.0 as i32) } < 0 || unsafe { GetAsyncKeyState(VK_RWIN.0 as i32) } < 0;
    if held && unsafe { GetTickCount64() }.saturating_sub(HK_PEEK_T0.get()) < 20000 {
        return;
    }
    // SAFETY: h and id come from SetTimer in hk_peek.
    let _ = unsafe { KillTimer(Some(h), id) };
    hk_peek_end();
}

/// Peek window procedure: forward to DefWindowProcW (WNDPROC needs the extern "system" ABI).
unsafe extern "system" fn hk_peek_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: arguments are forwarded as is from the system.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

/// HkPeek (Win+,): topmost window on the cursor's monitor holding a desktop thumbnail (DESK).
fn hk_peek() {
    if !HK_PEEK_WND.get().0.is_null() {
        return;
    }
    let desk = DESK.get();
    if desk.0.is_null() {
        return;
    }
    let hi = HI.get();
    if !HK_PEEK_REG.get() {
        let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(hk_peek_proc);
        wc.hInstance = hi;
        // SAFETY: IDC_ARROW is a system cursor.
        if let Ok(cur) = unsafe { LoadCursorW(None, IDC_ARROW) } {
            wc.hCursor = cur;
        }
        // SAFETY: BLACK_BRUSH is a stock GDI object (no need to delete).
        wc.hbrBackground = HBRUSH(unsafe { GetStockObject(BLACK_BRUSH) }.0);
        wc.lpszClassName = w!("AetherRSPeek");
        // SAFETY: wc lives for the call.
        HK_PEEK_REG.set(unsafe { RegisterClassExW(&wc) } != 0);
    }
    let mut pt = POINT::default();
    // SAFETY: pt is a POINT that lives for the call.
    let _ = unsafe { GetCursorPos(&mut pt) };
    let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    // SAFETY: mi is cbSize long and lives for the call.
    let hm = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY) };
    if !unsafe { GetMonitorInfoW(hm, &mut mi) }.as_bool() {
        return;
    }
    let r = mi.rcWork;
    let (cw, ch) = (r.right - r.left, r.bottom - r.top);
    // SAFETY: the AetherRSPeek class is already registered; top-level window without a parent.
    let hwnd = match unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("AetherRSPeek"),
            w!(""),
            WS_POPUP,
            r.left,
            r.top,
            cw,
            ch,
            None,
            None,
            Some(hi),
            None,
        )
    } {
        Ok(h) => h,
        Err(_) => return,
    };
    HK_PEEK_WND.set(hwnd);
    // SAFETY: hwnd and desk are valid windows.
    match unsafe { DwmRegisterThumbnail(hwnd, desk) } {
        Ok(th) => HK_PEEK_TH.set(th),
        Err(_) => {
            hk_peek_end();
            return;
        }
    }
    let mut dr = RECT::default();
    // SAFETY: dr lives for the call.
    let _ = unsafe { GetWindowRect(desk, &mut dr) };
    let tp = DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
        rcDestination: RECT { left: 0, top: 0, right: cw, bottom: ch },
        rcSource: RECT {
            left: r.left - dr.left,
            top: r.top - dr.top,
            right: r.right - dr.left,
            bottom: r.bottom - dr.top,
        },
        opacity: 255,
        fVisible: BOOL(1),
        fSourceClientAreaOnly: BOOL(0),
    };
    // SAFETY: tp lives for the call; the thumbnail id is already valid.
    let _ = unsafe { DwmUpdateThumbnailProperties(HK_PEEK_TH.get(), &tp) };
    // SAFETY: hwnd is the window just created.
    let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
    // SAFETY: GetTickCount has no preconditions.
    HK_PEEK_T0.set(unsafe { GetTickCount64() });
    // SAFETY: hwnd is valid; hk_peek_tick is compatible with TIMERPROC.
    let _ = unsafe { SetTimer(Some(hwnd), 1, 50, Some(hk_peek_tick)) };
}

/// Win+Alt+K: mute/unmute the default communications microphone (source HkMicMute, 432–448).
fn hk_mic_mute() {
    let cached = DEV_ENUM.borrow().as_ref().cloned();
    let enumerator = match cached {
        Some(e) => e,
        None => {
            // SAFETY: CLSID MMDeviceEnumerator with INPROC_SERVER and no outer unknown.
            let created: windows::core::Result<IMMDeviceEnumerator> =
                unsafe { CoCreateInstance(&MMDeviceEnumerator, None::<&IUnknown>, CLSCTX_INPROC_SERVER) };
            match created {
                Ok(e) => {
                    *DEV_ENUM.borrow_mut() = Some(e.clone());
                    e
                }
                Err(_) => return,
            }
        }
    };
    // SAFETY: the enumerator lives for the call; the interface drops its borrow before hk_toast.
    let dev = match unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eCommunications) } {
        Ok(d) => d,
        Err(_) => {
            hk_toast("Microphone not found", 0xE720);
            return;
        }
    };
    // SAFETY: dev lives for the call; Activate returns an interface managed by windows-rs.
    let vol: Option<IAudioEndpointVolume> =
        unsafe { dev.Activate::<IAudioEndpointVolume>(CLSCTX_INPROC_SERVER, None) }.ok();
    if let Some(v) = vol {
        // SAFETY: v is a valid IAudioEndpointVolume from Activate above.
        if let Ok(muted) = unsafe { v.GetMute() } {
            let m = muted.as_bool();
            // SAFETY: pguideventcontext NULL, same as the source.
            if unsafe { v.SetMute(!m, std::ptr::null()) }.is_ok() {
                if m {
                    hk_toast("Microphone on", 0xE720);
                } else {
                    hk_toast("Microphone muted", 0xEC54);
                }
            }
        }
    }
}

/// Win+PrtScn: write a 32bpp BGRA PNG to `path`; on failure the file is deleted (source HkSavePng, 451–470).
fn hk_save_png(path: &str, bits: &[u8], w: i32, h: i32) -> bool {
    let pw = to_wide_z(path);
    // The shell's WIC factory first; when missing or failing, a new factory (2026-11-19: captures only went to the
    // clipboard with no trace of the cause, so every step is now logged in boot.log).
    let shared = WIC.borrow().as_ref().cloned();
    let mut err = String::from("shell WIC factory missing");
    if let Some(wic) = shared {
        // SAFETY: pw and bits live until the call finishes; wic is used from the UI thread.
        match unsafe { hk_save_png_com(&wic, &pw, bits, w, h) } {
            Ok(()) => return true,
            Err(e) => err = e,
        }
        // SAFETY: pw is NUL-terminated and lives until the call finishes.
        let _ = unsafe { DeleteFileW(pcw(&pw)) };
    }
    // SAFETY: CoCreateInstance on a thread already using COM; the result is managed by windows-rs.
    let fresh: windows::core::Result<IWICImagingFactory> = unsafe {
        windows::Win32::System::Com::CoCreateInstance(
            &windows::Win32::Graphics::Imaging::CLSID_WICImagingFactory,
            None,
            windows::Win32::System::Com::CLSCTX_INPROC_SERVER,
        )
    };
    let res = match fresh {
        // SAFETY: same as above.
        Ok(wic) => unsafe { hk_save_png_com(&wic, &pw, bits, w, h) },
        Err(e) => Err(format!("CoCreateInstance WIC {:08X}", e.code().0)),
    };
    match res {
        Ok(()) => {
            crate::log::log(&format!("capture: saved via a new factory ({err})"));
            true
        }
        Err(e2) => {
            // SAFETY: pw is NUL-terminated and lives until the call finishes.
            let _ = unsafe { DeleteFileW(pcw(&pw)) };
            crate::log::log(&format!("capture: saving PNG to {path} failed: {err}; retry: {e2}"));
            false
        }
    }
}

/// COM part of `hk_save_png`. Err holds the failed WIC step with its HRESULT.
unsafe fn hk_save_png_com(wic: &IWICImagingFactory, path: &[u16], bits: &[u8], w: i32, h: i32) -> Result<(), String> {
    let hr = |step: &str, e: windows::core::Error| format!("{step} {:08X}", e.code().0);
    let st = wic.CreateStream().map_err(|e| hr("CreateStream", e))?;
    st.InitializeFromFilename(pcw(path), GENERIC_WRITE.0).map_err(|e| hr("open file", e))?;
    let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()).map_err(|e| hr("CreateEncoder", e))?;
    let stream = st.cast::<IStream>().map_err(|e| hr("IStream", e))?;
    enc.Initialize(&stream, WICBitmapEncoderNoCache).map_err(|e| hr("enc.Initialize", e))?;
    let mut fr: Option<IWICBitmapFrameEncode> = None;
    enc.CreateNewFrame(&mut fr, std::ptr::null_mut()).map_err(|e| hr("CreateNewFrame", e))?;
    let fr = fr.ok_or_else(|| "CreateNewFrame empty".to_string())?;
    fr.Initialize(None::<&IPropertyBag2>).map_err(|e| hr("frame.Initialize", e))?;
    fr.SetSize(w as u32, h as u32).map_err(|e| hr("SetSize", e))?;
    let mut pf = GUID_WICPixelFormat32bppBGRA;
    fr.SetPixelFormat(&mut pf).map_err(|e| hr("SetPixelFormat", e))?;
    if pf != GUID_WICPixelFormat32bppBGRA {
        return Err("pixel format refused".into());
    }
    fr.WritePixels(h as u32, (w * 4) as u32, bits).map_err(|e| hr("WritePixels", e))?;
    fr.Commit().map_err(|e| hr("frame.Commit", e))?;
    enc.Commit().map_err(|e| hr("enc.Commit", e))
}

/// Win+PrtScn: the whole screen to a PNG in Pictures\Screenshots and to the clipboard (CF_DIB) (source HkScreenshot, 472–535).
pub(crate) fn hk_screenshot() {
    // SAFETY: GetSystemMetrics only reads system metrics.
    let (x, y, w, h) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    hk_shot_rect(x, y, w, h);
}

/// Alt+PrtScn: the active window to a PNG in Pictures\Screenshots and to the clipboard. Bounds use
/// DWMWA_EXTENDED_FRAME_BOUNDS (without the window shadow); when DWM fails, GetWindowRect is used.
fn hk_screenshot_window() {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    // SAFETY: GetForegroundWindow does not read our memory.
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() {
        hk_toast("No active window", 0xE783);
        return;
    }
    let mut rc = RECT::default();
    // SAFETY: rc is a RECT that lives for the call; DWM writes at most size_of::<RECT>() bytes.
    let dwm_ok = unsafe {
        DwmGetWindowAttribute(
            fg,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rc as *mut RECT as *mut c_void,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok()
    };
    if !dwm_ok {
        // SAFETY: rc is a RECT that lives for the call; GetWindowRect only writes it.
        if unsafe { GetWindowRect(fg, &mut rc) }.is_err() {
            hk_toast("Window capture failed", 0xE722);
            return;
        }
    }
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    if w <= 0 || h <= 0 {
        hk_toast("Window capture failed", 0xE722);
        return;
    }
    hk_shot_rect(rc.left, rc.top, w, h);
}

/// Capture one rectangle (virtual screen coordinates) to the clipboard and a PNG. Used by `hk_screenshot` and `hk_screenshot_window`.
fn hk_shot_rect(x: i32, y: i32, w: i32, h: i32) {
    if w <= 0 || h <= 0 {
        return;
    }
    // SAFETY: BITMAPINFO is a POD struct; zero is a valid initial value.
    let mut bi: BITMAPINFO = unsafe { std::mem::zeroed() };
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = w;
    bi.bmiHeader.biHeight = -h; // top-down
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB.0;

    let mut bits: *mut c_void = std::ptr::null_mut();
    let mut shot = false;
    // SAFETY: sdc and mdc are released before the block ends; bits points to bmp's DIB memory
    // until DeleteObject below.
    let bmp: Option<HBITMAP> = unsafe {
        let sdc = GetDC(None);
        let mdc = CreateCompatibleDC(Some(sdc));
        let bmp = CreateDIBSection(Some(sdc), &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok();
        if let Some(b) = bmp {
            if !bits.is_null() && !mdc.0.is_null() {
                let old = SelectObject(mdc, HGDIOBJ(b.0));
                shot = BitBlt(mdc, 0, 0, w, h, Some(sdc), x, y, ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0)).is_ok();
                let _ = GdiFlush();
                let _ = SelectObject(mdc, old);
            }
        }
        if !mdc.0.is_null() {
            let _ = DeleteDC(mdc);
        }
        let _ = ReleaseDC(None, sdc);
        bmp
    };
    let bmp = match bmp {
        Some(b) if shot => b,
        other => {
            if let Some(b) = other {
                // SAFETY: b is an HBITMAP from CreateDIBSection and is not used again.
                let _ = unsafe { DeleteObject(HGDIOBJ(b.0)) };
            }
            hk_toast("Screenshot failed", 0xE722);
            return;
        }
    };
    // SAFETY: bits points to a 32bpp DIB buffer of w*h*4 bytes that lives until DeleteObject below.
    let px: &mut [u8] = unsafe { std::slice::from_raw_parts_mut(bits as *mut u8, (w as usize) * 4 * (h as usize)) };
    for pix in px.chunks_exact_mut(4) {
        pix[3] = 255; // BitBlt does not fill alpha
    }
    hk_publish_shot(px, w, h);
    // SAFETY: bmp is an HBITMAP from CreateDIBSection and is not used after this.
    let _ = unsafe { DeleteObject(HGDIOBJ(bmp.0)) };
}

/// Shared screenshot part: copy top-down BGRA (alpha 255) to the clipboard, save a PNG in the
/// Screenshots folder, then show a toast. Used by PrtScn (`hk_screenshot`) and the Win+Shift+S
/// area capture (`features/capture`). `px` must be w*h*4 bytes long.
pub fn hk_publish_shot(px: &[u8], w: i32, h: i32) {
    hk_publish_shot_ex(px, w, h, false);
}

/// Like `hk_publish_shot`, optionally opening the saved PNG in AetherRS Snipping Tool when
/// `[apps] snip` is enabled (used by `Win+Shift+S` area capture).
pub fn hk_publish_shot_ex(px: &[u8], w: i32, h: i32, open_snip: bool) {
    let hu = h as usize;
    let row = (w as usize) * 4;

    let mut clip = false;
    // SAFETY: OpenClipboard is paired with CloseClipboard below.
    if unsafe { OpenClipboard(Some(MSG.get())) }.is_ok() {
        let hdr = std::mem::size_of::<BITMAPINFOHEADER>();
        // SAFETY: g comes from GlobalAlloc; dst is used only until GlobalUnlock.
        if let Ok(g) = unsafe { GlobalAlloc(GMEM_MOVEABLE, hdr + row * hu) } {
            let dst = unsafe { GlobalLock(g) } as *mut u8;
            if !dst.is_null() {
                // SAFETY: BITMAPINFOHEADER is a POD struct; zero is a valid initial value.
                let mut bh: BITMAPINFOHEADER = unsafe { std::mem::zeroed() };
                bh.biSize = hdr as u32;
                bh.biWidth = w;
                bh.biHeight = h;
                bh.biPlanes = 1;
                bh.biBitCount = 32;
                bh.biCompression = BI_RGB.0;
                // SAFETY: dst points to block g of size hdr + row*h; source and destination do not overlap.
                unsafe {
                    std::ptr::copy_nonoverlapping(&bh as *const BITMAPINFOHEADER as *const u8, dst, hdr);
                    for r in 0..hu {
                        std::ptr::copy_nonoverlapping(
                            px.as_ptr().add(row * r),
                            dst.add(hdr + row * (hu - 1 - r)),
                            row,
                        );
                    }
                    let _ = GlobalUnlock(g);
                }
                // SAFETY: the clipboard is open; g is handed to the clipboard on success.
                let _ = unsafe { EmptyClipboard() };
                clip = unsafe { SetClipboardData(CF_DIB.0 as u32, Some(HANDLE(g.0))) }.is_ok();
            }
            if !clip {
                // SAFETY: g was not handed to the clipboard, so it is still ours.
                let _ = unsafe { GlobalFree(Some(g)) };
            }
        }
        // SAFETY: the clipboard was opened by OpenClipboard above.
        let _ = unsafe { CloseClipboard() };
    }

    // `[capture] folder` in settings.ini (AetherRS Settings > Screenshots), else the Windows Screenshots folder.
    let custom = super::core_c1::ini_string("capture", "folder", "", 1024);
    let dir = aether_core::pe_info::screenshot_dir(&custom);
    // SAFETY: GetLocalTime has no preconditions.
    let t = unsafe { GetLocalTime() };
    let stamp = format!("{:04}-{:02}-{:02} {:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    let mut saved_path = hk_save_shot_in(&dir, &stamp, px, w, h);
    let mut fallback = false;
    if saved_path.is_none() {
        // Windows Security's Controlled folder access blocks unknown apps from writing to Pictures and
        // OneDrive (the open fails with "file not found"). Keep the screenshot in AetherRS's own folder.
        if let Some(fb) = aether_core::pe_info::screenshot_fallback_dir() {
            saved_path = hk_save_shot_in(&fb, &stamp, px, w, h);
            fallback = saved_path.is_some();
        }
    }
    match saved_path {
        Some(ref sp) => {
            let folder = std::path::Path::new(sp)
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("Screenshots");
            let msg = if fallback {
                "Folder blocked by Windows Security; saved in AetherRS\\Screenshots".to_string()
            } else {
                format!("Screenshot saved to {folder}")
            };
            hk_toast(&msg, 0xE722);
            if open_snip && crate::apps::enabled(&crate::apps::SNIP) {
                let _ = std::process::Command::new(crate::apps::exe_path(&crate::apps::SNIP)).arg(sp).spawn();
            }
        }
        None if clip => hk_toast("Couldn't save the screenshot; copied to clipboard", 0xE783),
        None => hk_toast("Screenshot failed", 0xE783),
    }
}

/// Save `px` as "Screenshot <stamp>.png" (or "... (n).png" when taken) in `dir`. Returns the path.
fn hk_save_shot_in(dir: &str, stamp: &str, px: &[u8], w: i32, h: i32) -> Option<String> {
    if dir.is_empty() {
        return None;
    }
    let _ = std::fs::create_dir_all(dir);
    for k in 1..50 {
        let path = if k == 1 {
            format!("{dir}\\Screenshot {stamp}.png")
        } else {
            format!("{dir}\\Screenshot {stamp} ({k}).png")
        };
        if !std::path::Path::new(&path).exists() {
            return hk_save_png(&path, px, w, h).then_some(path);
        }
    }
    None
}

/// Win+Ctrl+C: color filter, only when its shortcut is allowed in Settings.
fn hk_color_filter() {
    // An unreadable value counts as 0, same as `DWORD on = 0` in the source.
    let on = crate::reg::get_dword("Software\\Microsoft\\ColorFiltering", "HotkeyEnabled").unwrap_or(0);
    if on == 0 {
        hk_toast("The color filter shortcut is off in Accessibility settings", 0xE790);
        return;
    }
    let _ = shell_exec(None, "atbroker.exe", Some("/colorfiltershortcut"), None);
}

/// A lone Windows key press that did not reach the hook (source HkTaskList, 546–554).
/// Ignored when the hook just handled it (less than 600 ms ago).
pub fn hk_task_list() {
    // SAFETY: GetTickCount has no preconditions.
    let now = unsafe { GetTickCount64() };
    if now.saturating_sub(WIN_KEY_TICK.get()) < 600 {
        return;
    }
    let a = w12_start_shortcut_action(
        true,
        false,
        false,
        WIN_KEY.get(),
        QUITTING.get(),
        !MSG.get().0.is_null(),
    );
    if a != W12_STARTKEY_NONE {
        start_from_key(a as i32);
    }
}

// ---------------------------------------------------------------- shortcut table

const HK_SHELLKEY: i32 = 1;
const HK_START: i32 = 2;
const HK_TASK: i32 = 3;
const HK_MINALL: i32 = 4;
const HK_RESTOREALL: i32 = 5;
const HK_MINOTHERS: i32 = 6;
const HK_PEEK: i32 = 7;
const HK_CYCLE: i32 = 8;
const HK_TRAY: i32 = 9;
const HK_CAL: i32 = 10;
const HK_SNAPMENU: i32 = 11;
const HK_SNAPLAYOUT: i32 = 12;
const HK_OPEN: i32 = 13;
const HK_SHOT: i32 = 14;
const HK_MIC: i32 = 15;
const HK_DOCK: i32 = 16;
const HK_COLOR: i32 = 17;
const HK_INFO: i32 = 18;
const HK_SHOT_WIN: i32 = 19; // Alt+PrtScn: capture the active window
const HK_CLIP: i32 = 20; // Win+V: clipboard history (features/clipboard)
const HK_PASTE_PLAIN: i32 = 28; // Win+Shift+V: paste current clipboard as plain text (C2)
const HK_EMOJI: i32 = 21; // Win+. and Win+;: emoji panel
const HK_TILEALL: i32 = 22; // Win+Alt+T: tile all windows in a grid (snap.rs)
const HK_SHOT_AREA: i32 = 23; // PrtScn: capture overlay (Rectangle / Window / Full screen / Freeform / Record)
const HK_GAMEBAR: i32 = 24; // Win+G: Xbox Game Bar
const HK_GAME_REC: i32 = 25; // Win+Alt+R: Game Bar record or AetherRS Recorder fallback (U4)
const HK_GAME_SHOT: i32 = 26; // Win+Alt+PrtScn: Game Bar screenshot or AetherRS Screenshot fallback (U4)

const HK_ID0: i32 = 0x5700;
const HK_MAXN: usize = 96;
const HK_M_WIN: u32 = MOD_WIN.0;
const HK_M_SHIFT: u32 = MOD_SHIFT.0;
const HK_M_CTRL: u32 = MOD_CONTROL.0;
const HK_M_ALT: u32 = MOD_ALT.0;
const HK_M_NOREPEAT: u32 = MOD_NOREPEAT.0;

/// One shortcut (source struct HkDef). `text` is used by HK_OPEN and HK_INFO; empty when unused.
#[derive(Clone, Copy)]
struct HkDef {
    mods: u32,
    vk: u32,
    act: i32,
    arg: i32,
    arg2: i32,
    text: &'static str,
}

/// Shortcuts with their registration state (source g_hk and g_hkOn).
struct HkSlot {
    def: HkDef,
    on: bool,
}

/// Shell mode shortcut table. Filled by `hotkeys_start`, emptied by `hotkeys_stop`.
static HK_TABLE: SyncCell<RefCell<Vec<HkSlot>>> = SyncCell::new(RefCell::new(Vec::new()));

fn hk_add(t: &mut Vec<HkSlot>, mods: u32, vk: u32, act: i32, arg: i32, arg2: i32, text: &'static str) {
    if t.len() < HK_MAXN {
        t.push(HkSlot {
            def: HkDef {
                mods,
                vk,
                act,
                arg,
                arg2,
                text,
            },
            on: false,
        });
    }
}

/// Fill the table in source order; the index sets the WM_HOTKEY id (HK_ID0 + index). Source HkBuild, 572–624.
fn hk_build() -> Vec<HkSlot> {
    let mut t: Vec<HkSlot> = Vec::with_capacity(HK_MAXN);
    let wm = HK_M_WIN;
    let sm = HK_M_SHIFT;
    let cm = HK_M_CTRL;
    let am = HK_M_ALT;
    // Shortcuts already handled by the hook: registered too so they keep working while an admin window has focus.
    let shell_keys = [
        b'E' as u32,
        b'R' as u32,
        b'I' as u32,
        b'D' as u32,
        b'A' as u32,
        b'X' as u32,
        VK_LEFT.0 as u32,
        VK_RIGHT.0 as u32,
        VK_UP.0 as u32,
        VK_DOWN.0 as u32,
    ];
    for vk in shell_keys {
        hk_add(&mut t, wm, vk, HK_SHELLKEY, vk as i32, 0, "");
    }
    for n in 1..=9u32 {
        let k = b'0' as u32 + n;
        hk_add(&mut t, wm, k, HK_SHELLKEY, k as i32, 0, "");
        hk_add(&mut t, wm | sm, k, HK_DOCK, n as i32, 0, ""); // new instance
        hk_add(&mut t, wm | cm, k, HK_DOCK, n as i32, 1, ""); // last window
        hk_add(&mut t, wm | am, k, HK_DOCK, n as i32, 2, ""); // menu app (jump list)
    }
    hk_add(&mut t, wm | sm, b'S' as u32, HK_SHELLKEY, b'S' as i32, 0, "");
    hk_add(&mut t, wm, b'S' as u32, HK_START, W12_STARTKEY_SEARCH, 0, "");
    hk_add(&mut t, wm, b'Q' as u32, HK_START, W12_STARTKEY_SEARCH, 0, "");
    hk_add(&mut t, wm, VK_TAB.0 as u32, HK_TASK, TK_TASKVIEW, 0, "");
    hk_add(&mut t, wm | cm, b'D' as u32, HK_TASK, TK_DESK_NEW, 0, "");
    hk_add(&mut t, wm | cm, VK_F4.0 as u32, HK_TASK, TK_DESK_CLOSE, 0, "");
    hk_add(&mut t, wm | cm, VK_LEFT.0 as u32, HK_TASK, TK_DESK_GO, -1, "");
    hk_add(&mut t, wm | cm, VK_RIGHT.0 as u32, HK_TASK, TK_DESK_GO, 1, "");
    hk_add(&mut t, wm | cm | sm, VK_LEFT.0 as u32, HK_TASK, TK_MOVE_WIN, -1, "");
    hk_add(&mut t, wm | cm | sm, VK_RIGHT.0 as u32, HK_TASK, TK_MOVE_WIN, 1, "");
    // New shortcuts (they used to do nothing without Explorer).
    hk_add(&mut t, wm, b'M' as u32, HK_MINALL, 0, 0, "");
    hk_add(&mut t, wm | sm, b'M' as u32, HK_RESTOREALL, 0, 0, "");
    hk_add(&mut t, wm, VK_HOME.0 as u32, HK_MINOTHERS, 0, 0, "");
    hk_add(&mut t, wm, VK_OEM_COMMA.0 as u32, HK_PEEK, 0, 0, "");
    hk_add(&mut t, wm, b'W' as u32, HK_SHELLKEY, b'D' as i32, 0, ""); // AetherRS widgets live on the desktop: show the desktop
    hk_add(&mut t, wm, b'T' as u32, HK_CYCLE, 1, 0, "");
    hk_add(&mut t, wm | sm, b'T' as u32, HK_CYCLE, -1, 0, "");
    hk_add(&mut t, wm, b'B' as u32, HK_TRAY, 0, 0, "");
    hk_add(&mut t, wm, b'N' as u32, HK_CAL, 0, 0, "");
    hk_add(&mut t, wm | am, b'D' as u32, HK_CAL, 0, 0, "");
    hk_add(&mut t, wm, b'Z' as u32, HK_SNAPMENU, 0, 0, "");
    hk_add(&mut t, wm | am, VK_UP.0 as u32, HK_SNAPLAYOUT, SNL_TOP, 0, "");
    hk_add(&mut t, wm | am, VK_DOWN.0 as u32, HK_SNAPLAYOUT, SNL_BOTTOM, 0, "");
    hk_add(&mut t, wm, VK_PAUSE.0 as u32, HK_OPEN, 0, 0, "ms-settings:about");
    hk_add(&mut t, wm, VK_SNAPSHOT.0 as u32, HK_SHOT, 0, 0, "");
    hk_add(&mut t, wm | am, b'K' as u32, HK_MIC, 0, 0, "");
    hk_add(&mut t, wm | cm, b'O' as u32, HK_OPEN, 0, 0, "osk.exe");
    hk_add(&mut t, wm | cm, b'N' as u32, HK_OPEN, 0, 0, "ms-settings:easeofaccess-narrator");
    hk_add(&mut t, wm | cm, b'M' as u32, HK_OPEN, 0, 0, "ms-settings:easeofaccess-magnifier");
    hk_add(&mut t, wm | cm, b'C' as u32, HK_COLOR, 0, 0, "");
    hk_add(&mut t, wm, b'F' as u32, HK_OPEN, 0, 0, "feedback-hub:");
    hk_add(&mut t, wm | cm, b'Q' as u32, HK_OPEN, 0, 0, "ms-quick-assist:");
    // Parts of Explorer/TextInputHost with no replacement yet: say so instead of staying silent.
    hk_add(&mut t, wm, b'V' as u32, HK_CLIP, 0, 0, "");
    hk_add(&mut t, wm | sm, b'V' as u32, HK_PASTE_PLAIN, 0, 0, "");
    hk_add(&mut t, wm, VK_OEM_PERIOD.0 as u32, HK_EMOJI, 0, 0, "");
    hk_add(&mut t, wm, VK_OEM_1.0 as u32, HK_EMOJI, 0, 0, "");
    hk_add(&mut t, wm, b'H' as u32, HK_INFO, 0, 0, "Voice typing needs regular Windows");
    hk_add(&mut t, wm, b'G' as u32, HK_GAMEBAR, 0, 0, "");
    // Plain PrtScn opens the capture overlay, like Windows 11. Win+PrtScn saves the full screen.
    // Alt+PrtScn: active window. Placed at the end so the indexes (WM_HOTKEY ids) of older shortcuts do not shift.
    hk_add(&mut t, 0, VK_SNAPSHOT.0 as u32, HK_SHOT_AREA, 0, 0, "");
    hk_add(&mut t, am, VK_SNAPSHOT.0 as u32, HK_SHOT_WIN, 0, 0, "");
    hk_add(&mut t, wm | am, b'T' as u32, HK_TILEALL, 0, 0, ""); // tile all windows in a grid
    hk_add(&mut t, wm | sm, b'F' as u32, HK_OPEN, 0, 0, "aethersearch.exe"); // Fast File Search (Win+Shift+F)
    hk_add(&mut t, wm, b'U' as u32, HK_OPEN, 0, 0, "ms-settings:easeofaccess"); // Accessibility
    hk_add(&mut t, wm, VK_OEM_PLUS.0 as u32, HK_OPEN, 0, 0, "magnify.exe"); // Magnifier (Win+Esc closes it)
    hk_add(&mut t, wm, VK_ADD.0 as u32, HK_OPEN, 0, 0, "magnify.exe");
    hk_add(&mut t, wm, b'0' as u32, HK_SHELLKEY, b'0' as i32, 0, ""); // tenth app
    hk_add(&mut t, wm | am, b'R' as u32, HK_GAME_REC, 0, 0, ""); // Win+Alt+R (U4)
    hk_add(&mut t, wm | am, VK_SNAPSHOT.0 as u32, HK_GAME_SHOT, 0, 0, ""); // Win+Alt+PrtScn (U4)
    t
}

/// Shortcut name for failure messages, e.g. "Win+Ctrl+D" (source HkName, 626–633).
fn hk_name(d: &HkDef) -> String {
    let key = if d.vk >= b'0' as u32 && d.vk <= b'Z' as u32 {
        (d.vk as u8 as char).to_string()
    } else {
        format!("vk{:02X}", d.vk)
    };
    format!(
        "Win{}{}{}+{}",
        if d.mods & HK_M_CTRL != 0 { "+Ctrl" } else { "" },
        if d.mods & HK_M_SHIFT != 0 { "+Shift" } else { "" },
        if d.mods & HK_M_ALT != 0 { "+Alt" } else { "" },
        key
    )
}

/// Register shell mode shortcuts on the MSG message window and log failures (source HotkeysStart, 635–651).
pub fn hotkeys_start() {
    let msg = MSG.get();
    if msg.0.is_null() {
        return;
    }
    crate::features::clipboard::start(msg);
    let mut t = hk_build();
    let mut ok = 0usize;
    let mut taken = String::new();
    for (i, slot) in t.iter_mut().enumerate() {
        let id = HK_ID0 + i as i32;
        // SAFETY: msg is the shell's message window; the id is unique within the HK_ID0 range.
        slot.on = unsafe {
            RegisterHotKey(Some(msg), id, HOT_KEY_MODIFIERS(slot.def.mods | HK_M_NOREPEAT), slot.def.vk)
        }
        .is_ok();
        if slot.on {
            ok += 1;
            continue;
        }
        let nm = hk_name(&slot.def);
        if taken.len() + nm.len() + 2 < 400 {
            if !taken.is_empty() {
                taken.push(' ');
            }
            taken.push_str(&nm);
        }
    }
    let total = t.len();
    let suffix = if taken.is_empty() {
        String::new()
    } else {
        format!(": {}", taken)
    };
    log(&format!(
        "shell mode shortcuts: {} registered, {} held by other processes{}",
        ok,
        total - ok,
        suffix
    ));
    *HK_TABLE.borrow_mut() = t;
}

/// Release all shell mode shortcuts and close the peek window (source HotkeysStop, 653–660).
pub fn hotkeys_stop() {
    let msg = MSG.get();
    if msg.0.is_null() {
        return;
    }
    crate::features::clipboard::stop(msg);
    {
        let mut t = HK_TABLE.borrow_mut();
        for (i, slot) in t.iter_mut().enumerate() {
            if slot.on {
                // SAFETY: the id is the same as registered by hotkeys_start.
                let _ = unsafe { UnregisterHotKey(Some(msg), HK_ID0 + i as i32) };
                slot.on = false;
            }
        }
        t.clear();
    }
    hk_peek_end();
}

/// Run the shortcut action for WM_HOTKEY id `id`. false when the id is not in this table (source HotkeyRun, 663–694).
pub fn hotkey_run(id: i32) -> bool {
    if crate::features::personal::shortcuts::key_pressed(id) {
        return true;
    }
    let i = id - HK_ID0;
    if i < 0 || !SHELL_MODE.get() {
        return false;
    }
    // Copy the definition so the table borrow ends before any action runs.
    let def = {
        let t = HK_TABLE.borrow();
        match t.get(i as usize) {
            Some(slot) => slot.def,
            None => return false,
        }
    };
    run_def(def);
    true
}

/// An action chosen by name (features/personal): the same code as the built-in shortcut.
pub(crate) fn action_run(name: &str) {
    let (act, arg) = match name {
        "start" => (HK_START, 0),
        "desktop" => (HK_SHELLKEY, b'D' as i32),
        "taskview" => (HK_TASK, TK_TASKVIEW),
        "notifications" => (HK_CAL, 0),
        "tile" => (HK_TILEALL, 0),
        "snap" => (HK_SNAPMENU, 0),
        "shot" => (HK_SHOT_AREA, 0),
        "clipboard" => (HK_CLIP, 0),
        "emoji" => (HK_EMOJI, 0),
        "mic" => (HK_MIC, 0),
        _ => return,
    };
    run_def(HkDef { mods: 0, vk: 0, act, arg, arg2: 0, text: "" });
}

fn run_def(def: HkDef) {
    match def.act {
        HK_SHELLKEY => {
            shell_key(def.arg);
        }
        HK_START => {
            // SAFETY: GetTickCount has no preconditions.
            WIN_KEY_TICK.set(unsafe { GetTickCount64() });
            start_from_key(def.arg as i32);
        }
        HK_TASK => {
            let tk = TK_MSG.get();
            if !tk.0.is_null() {
                // SAFETY: tk is the shell's TaskView window; WPARAM/LPARAM only hold numbers.
                let _ = unsafe {
                    PostMessageW(Some(tk), WM_W12_TASK, WPARAM(def.arg as usize), LPARAM(def.arg2 as isize))
                };
            }
        }
        HK_MINALL => {
            desk_minimize_all(None);
        }
        HK_RESTOREALL => {
            desk_restore_all();
        }
        HK_MINOTHERS => {
            // Second Win+Home: restore all windows.
            if !desk_restore_all() {
                // SAFETY: GetForegroundWindow has no preconditions.
                let fg = unsafe { GetForegroundWindow() };
                if !fg.0.is_null() && is_task_window(fg) {
                    desk_minimize_all(Some(fg));
                }
            }
        }
        HK_PEEK => {
            hk_peek();
        }
        HK_CYCLE => {
            hk_cycle_dock(def.arg);
        }
        HK_TRAY => {
            if !super::core_c2::bar_on(crate::bar_plan::Part::Hidden) {
                // The button is not on the taskbar; the icons still are within reach.
                let work = super::monitors::target_monitor().work;
                crate::features::tray::toggle(work.right - s(200.0), work.bottom);
            } else if !hk_item(IT_CHEV) {
                hk_toast("No hidden tray icons", 0xE946);
            }
        }
        HK_CAL => {
            hk_calendar();
        }
        HK_SNAPMENU => {
            crate::features::desktop::menu::desk_menu_close();
            crate::features::snap::place::snap_layout_menu();
        }
        HK_TILEALL => {
            crate::features::snap::place::tile_all_windows();
        }
        HK_SNAPLAYOUT => {
            // SAFETY: GetForegroundWindow has no preconditions.
            let fg = unsafe { GetForegroundWindow() };
            crate::features::snap::place::snap_layout(fg, def.arg);
        }
        HK_OPEN => {
            shell_open(def.text);
        }
        HK_SHOT => {
            hk_screenshot();
        }
        HK_SHOT_WIN => {
            hk_screenshot_window();
        }
        HK_SHOT_AREA => {
            crate::features::capture::area::shot_area_start();
        }
        HK_MIC => {
            hk_mic_mute();
        }
        HK_DOCK => {
            hk_dock(def.arg, def.arg2);
        }
        HK_COLOR => {
            hk_color_filter();
        }
        HK_CLIP => {
            crate::features::clipboard::toggle();
        }
        HK_PASTE_PLAIN => {
            crate::features::clipboard::paste_plain();
        }
        HK_EMOJI => {
            crate::features::emoji::emo_toggle();
        }
        HK_INFO => {
            hk_toast(def.text, 0xE946);
        }
        HK_GAMEBAR => game_bar(),
        HK_GAME_REC => {
            if matches!(crate::gamebar::detect(), crate::gamebar::Status::Installed(_)) && crate::gamebar::is_enabled() {
                game_bar();
            } else {
                shell_open("aetherrecorder.exe");
                hk_toast("Game Bar unavailable \u{2014} opened AetherRS Sound Recorder", 0xE720);
            }
        }
        HK_GAME_SHOT => {
            if matches!(crate::gamebar::detect(), crate::gamebar::Status::Installed(_)) && crate::gamebar::is_enabled() {
                game_bar();
            } else {
                hk_screenshot_window();
            }
        }
        _ => {}
    }
}
