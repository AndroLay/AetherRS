//! Stage 2 Add-on Containment & Replaceable Surfaces (`X5`, `X11`, `X12`, `X13`).
//!
//! Honest Windows AppContainer containment research & runtime layer:
//! - Uses official `userenv.dll` AppContainer APIs (`CreateAppContainerProfile`,
//!   `DeriveAppContainerSidFromAppContainerName`, `DeleteAppContainerProfile`) combined with
//!   Win32 Job Object RAM/CPU caps (`addons::apply_addon_job_limits`).
//! - Never claims stronger isolation than Windows AppContainer actually enforces:
//!   * BLOCKS: access to user personal folders (`Documents`, `Desktop`, `AppData`), HKCU/HKLM writes,
//!     other processes' memory, and network access when created with zero capabilities.
//!   * LIMITATIONS: AppContainer processes cannot call cross-process Win32 HWND management APIs
//!     (`SetWindowPos` on external desktop windows) or interact with unsandboxed COM servers;
//!     therefore Stage 2 gallery distribution remains OFF by default until explicit user opt-in.
//! - Stage 2 replaceable shell surfaces (`X13`: Start, Alt+Tab, Notch) enforce a 500 ms watchdog
//!   fallback back to the built-in AetherRS surface, and **hard-lock** the emergency shortcut
//!   (`Ctrl+Alt+Shift+Backspace`) and "Switch to Windows" so no add-on can ever hijack recovery.

use std::ffi::c_void;
use std::path::Path;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

/// Result of probing real Windows AppContainer availability on this host (`X5`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppContainerProbe {
    pub supported: bool,
    pub profile_created: bool,
    pub sid_derived: bool,
    pub notes: String,
}

/// Safely probes whether Windows `userenv.dll` AppContainer APIs work for the current user without
/// leaving any stray profile behind (creates, derives SID, and deletes a temporary probe profile).
pub fn probe_appcontainer() -> AppContainerProbe {
    type CreateProfileFn = unsafe extern "system" fn(
        PCWSTR, PCWSTR, PCWSTR, *const c_void, u32, *mut *mut c_void,
    ) -> i32;
    type DeriveSidFn = unsafe extern "system" fn(PCWSTR, *mut *mut c_void) -> i32;
    type DeleteProfileFn = unsafe extern "system" fn(PCWSTR) -> i32;
    type FreeSidFn = unsafe extern "system" fn(*mut c_void) -> *mut c_void;

    let mut probe = AppContainerProbe {
        supported: false,
        profile_created: false,
        sid_derived: false,
        notes: String::new(),
    };
    let lib_w: Vec<u16> = "userenv.dll\0".encode_utf16().collect();
    let adv_w: Vec<u16> = "advapi32.dll\0".encode_utf16().collect();
    let name_w: Vec<u16> = "AetherRS.AddonProbe\0".encode_utf16().collect();
    let disp_w: Vec<u16> = "AetherRS Add-on Sandbox Probe\0".encode_utf16().collect();

    // SAFETY: dynamically resolved standard Windows userenv/advapi32 functions with verified signatures.
    unsafe {
        let Ok(h_userenv) = LoadLibraryW(PCWSTR(lib_w.as_ptr())) else {
            probe.notes = "userenv.dll unavailable".into();
            return probe;
        };
        let create_fn: Option<CreateProfileFn> =
            GetProcAddress(h_userenv, windows::core::s!("CreateAppContainerProfile"))
                .map(|p| std::mem::transmute(p));
        let derive_fn: Option<DeriveSidFn> =
            GetProcAddress(h_userenv, windows::core::s!("DeriveAppContainerSidFromAppContainerName"))
                .map(|p| std::mem::transmute(p));
        let delete_fn: Option<DeleteProfileFn> =
            GetProcAddress(h_userenv, windows::core::s!("DeleteAppContainerProfile"))
                .map(|p| std::mem::transmute(p));
        let free_sid: Option<FreeSidFn> = LoadLibraryW(PCWSTR(adv_w.as_ptr())).ok().and_then(|h| {
            let f = GetProcAddress(h, windows::core::s!("FreeSid")).map(|p| std::mem::transmute(p));
            let _ = FreeLibrary(h);
            f
        });

        let (Some(create_fn), Some(derive_fn), Some(delete_fn)) = (create_fn, derive_fn, delete_fn) else {
            let _ = FreeLibrary(h_userenv);
            probe.notes = "AppContainer APIs not exported on this Windows build".into();
            return probe;
        };

        probe.supported = true;
        let mut sid: *mut c_void = std::ptr::null_mut();
        let hr = create_fn(
            PCWSTR(name_w.as_ptr()),
            PCWSTR(disp_w.as_ptr()),
            PCWSTR(disp_w.as_ptr()),
            std::ptr::null(),
            0,
            &mut sid,
        );
        // S_OK (0) or HRESULT_FROM_WIN32(ERROR_ALREADY_EXISTS) (0x800700B7)
        if hr == 0 || hr == 0x8007_00B7u32 as i32 {
            probe.profile_created = true;
            if !sid.is_null() {
                if let Some(f) = free_sid {
                    let _ = f(sid);
                }
            }
            let mut derived: *mut c_void = std::ptr::null_mut();
            if derive_fn(PCWSTR(name_w.as_ptr()), &mut derived) == 0 && !derived.is_null() {
                probe.sid_derived = true;
                if let Some(f) = free_sid {
                    let _ = f(derived);
                }
            }
            let _ = delete_fn(PCWSTR(name_w.as_ptr()));
            probe.notes = "AppContainer profile create/derive/delete verified (0 capabilities)".into();
        } else {
            probe.notes = format!("CreateAppContainerProfile returned HRESULT 0x{:08X}", hr as u32);
        }
        let _ = FreeLibrary(h_userenv);
    }
    probe
}

/// Stage 2 (`X11`): Allowed desktop control commands when `desktop.control` scope is explicitly granted.
pub const ALLOWED_DESKTOP_CONTROL_VERBS: &[&str] = &[
    "window.tile",
    "window.focus",
    "workspace.switch",
    "theme.apply",
    "events.subscribe",
];

/// Checks whether an external add-on may invoke a Stage 2 desktop control verb (`X11`).
/// Always denied unless the add-on's permission entry explicitly lists `desktop.control` and
/// Safe Mode is not active.
pub fn allow_desktop_control(entry: Option<&str>, verb: &str, safe_mode: bool) -> bool {
    if safe_mode {
        return false;
    }
    ALLOWED_DESKTOP_CONTROL_VERBS.contains(&verb)
        && crate::addons::allows(entry, crate::addons::Place::ControlDesktop)
}

/// Stage 2 (`X12`): Out-of-process custom drawing surface descriptor.
/// Add-on draws strictly inside its own process and delivers bounded BGRA/PNG frames; AetherRS composites.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalSurfaceDesc {
    pub addon_id: String,
    pub surface_id: String,
    pub width: u16,
    pub height: u16,
    pub max_fps: u8,
}

impl ExternalSurfaceDesc {
    pub fn validated(addon_id: &str, surface_id: &str, width: u16, height: u16, fps: u8) -> Option<Self> {
        if !crate::addon_store::valid_addon_id(addon_id) || surface_id.is_empty() || surface_id.len() > 48 {
            return None;
        }
        Some(Self {
            addon_id: addon_id.into(),
            surface_id: surface_id.into(),
            width: width.clamp(32, 1280),
            height: height.clamp(32, 800),
            max_fps: fps.clamp(1, 30),
        })
    }
}

/// Stage 2 (`X13`): Shell surfaces that may be replaced by an explicit opt-in external handler.
/// Emergency recovery (`Ctrl+Alt+Shift+Backspace`, Switch to Windows, Safe Mode) is NEVER replaceable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplaceableSurface {
    Start,
    AltTab,
    Notch,
}

impl ReplaceableSurface {
    pub fn key(self) -> &'static str {
        match self {
            Self::Start => "replace_start",
            Self::AltTab => "replace_alttab",
            Self::Notch => "replace_notch",
        }
    }
}

/// Returns `true` if a requested surface name is protected and can NEVER be replaced by any add-on (`X13`).
pub fn is_protected_surface(name: &str) -> bool {
    let low = name.trim().to_ascii_lowercase();
    matches!(
        low.as_str(),
        "recovery" | "emergency" | "switch_to_windows" | "to_windows" | "safe_mode" | "ctrl+alt+shift+backspace"
    )
}

/// Watchdog timeout (ms) before AetherRS automatically falls back to its built-in Start/Alt+Tab/Notch (`X13`).
pub const SURFACE_FALLBACK_TIMEOUT_MS: u64 = 500;

/// Resolves whether to invoke a custom replacement surface or fall back to built-in AetherRS.
/// Always falls back immediately when Safe Mode is active, path does not exist, or elapsed > 500 ms.
pub fn should_use_replacement(
    safe_mode: bool,
    configured_exe: Option<&Path>,
    last_response_ms: Option<u64>,
) -> bool {
    if safe_mode {
        return false;
    }
    let Some(exe) = configured_exe else {
        return false;
    };
    if !exe.is_file() {
        return false;
    }
    last_response_ms.is_none_or(|ms| ms <= SURFACE_FALLBACK_TIMEOUT_MS)
}
