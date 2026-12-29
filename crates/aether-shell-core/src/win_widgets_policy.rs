//! Official Windows Widgets policy management (`HKLM\SOFTWARE\Policies\Microsoft\Dsh\AllowNewsAndInterests`).
//!
//! Safety rules (V31):
//! - NEVER write `TaskbarDa` (protected by UCPD on Windows 11 and only hides the button).
//! - NEVER disable or tamper with UCPD.
//! - If `AllowNewsAndInterests` was already configured by an organization/admin before AetherRS touched it,
//!   report `PolicyState::ManagedByOrg` and NEVER modify or remove it.
//! - Track ownership via `HKLM\SOFTWARE\AetherRS\WinWidgetsPolicyOwned` (with HKCU mirror) so both installer
//!   elevation, Settings live toggle, and clean uninstall restore the exact previous state safely.

use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
    HKEY, HKEY_LOCAL_MACHINE, KEY_SET_VALUE, KEY_WOW64_64KEY, REG_DWORD, REG_OPTION_NON_VOLATILE,
    RRF_RT_REG_DWORD,
};

use crate::wide::{pcw, to_wide_z};

const POLICY_SUBKEY: &str = r"SOFTWARE\Policies\Microsoft\Dsh";
const POLICY_VALUE: &str = "AllowNewsAndInterests";
const OWNER_SUBKEY: &str = r"SOFTWARE\AetherRS";
const OWNER_VALUE: &str = "WinWidgetsPolicyOwned";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyState {
    /// Policy is not blocking Windows Widgets (default Windows behavior — widgets ON).
    WindowsOn,
    /// AetherRS disabled Windows Widgets via official `AllowNewsAndInterests = 0`.
    TurnedOffByAether,
    /// `AllowNewsAndInterests` is already set by another administrator/organization policy.
    ManagedByOrg(u32),
}

fn read_hklm_dword(subkey: &str, value: &str) -> Option<u32> {
    let sw = to_wide_z(subkey);
    let vw = to_wide_z(value);
    let mut data: u32 = 0;
    let mut cb: u32 = std::mem::size_of::<u32>() as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            pcw(&sw),
            pcw(&vw),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut _),
            Some(&mut cb),
        )
    };
    (rc == ERROR_SUCCESS).then_some(data)
}

fn write_hklm_dword(subkey: &str, value: &str, data: u32) -> bool {
    let sw = to_wide_z(subkey);
    let vw = to_wide_z(value);
    let mut hk = HKEY::default();
    let rc = unsafe {
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            pcw(&sw),
            Some(0),
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            None,
            &mut hk,
            None,
        )
    };
    if rc != ERROR_SUCCESS {
        return false;
    }
    let bytes = data.to_le_bytes();
    let wrc = unsafe { RegSetValueExW(hk, pcw(&vw), Some(0), REG_DWORD, Some(&bytes)) };
    let _ = unsafe { RegCloseKey(hk) };
    wrc == ERROR_SUCCESS
}

fn delete_hklm_value(subkey: &str, value: &str) -> bool {
    let sw = to_wide_z(subkey);
    let vw = to_wide_z(value);
    let mut hk = HKEY::default();
    let rc = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            pcw(&sw),
            Some(0),
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            &mut hk,
        )
    };
    if rc != ERROR_SUCCESS {
        return true; // Key does not exist -> already clean.
    }
    let drc = unsafe { RegDeleteValueW(hk, pcw(&vw)) };
    let _ = unsafe { RegCloseKey(hk) };
    drc == ERROR_SUCCESS || drc.0 == 2 // ERROR_FILE_NOT_FOUND
}

pub fn owned_by_aether() -> bool {
    read_hklm_dword(OWNER_SUBKEY, OWNER_VALUE) == Some(1)
        || crate::reg::our_dword(OWNER_VALUE) == 1
}

/// Inspect the real Windows Widgets policy state without modifying anything.
pub fn state() -> PolicyState {
    match read_hklm_dword(POLICY_SUBKEY, POLICY_VALUE) {
        None => PolicyState::WindowsOn,
        Some(0) if owned_by_aether() => PolicyState::TurnedOffByAether,
        Some(v) => PolicyState::ManagedByOrg(v),
    }
}

/// Apply or restore the policy inside an already-elevated process (e.g. installer `--admin-steps`
/// or `aethersetup.exe --win-widgets=0|1`).
/// - `disable = true`: sets `AllowNewsAndInterests = 0` unless managed by another org policy.
/// - `disable = false`: removes `AllowNewsAndInterests` ONLY if AetherRS owns it.
/// Returns `true` if the requested state was applied (or was already safely in place).
pub fn apply_in_elevated_process(disable: bool) -> bool {
    match state() {
        PolicyState::ManagedByOrg(_) => {
            crate::log::log("win_widgets_policy: AllowNewsAndInterests is managed by administrator/organization; leaving untouched");
            return false;
        }
        PolicyState::TurnedOffByAether if disable => return true,
        PolicyState::WindowsOn if !disable => {
            let _ = delete_hklm_value(OWNER_SUBKEY, OWNER_VALUE);
            return true;
        }
        _ => {}
    }

    if disable {
        if write_hklm_dword(POLICY_SUBKEY, POLICY_VALUE, 0) {
            let _ = write_hklm_dword(OWNER_SUBKEY, OWNER_VALUE, 1);
            crate::log::log("win_widgets_policy: set HKLM\\SOFTWARE\\Policies\\Microsoft\\Dsh\\AllowNewsAndInterests = 0");
            true
        } else {
            crate::log::log("win_widgets_policy: failed to write AllowNewsAndInterests (elevation required)");
            false
        }
    } else {
        let ok = delete_hklm_value(POLICY_SUBKEY, POLICY_VALUE);
        let _ = delete_hklm_value(OWNER_SUBKEY, OWNER_VALUE);
        crate::log::log(&format!(
            "win_widgets_policy: restored Windows Widgets policy (deleted AllowNewsAndInterests, ok={ok})"
        ));
        ok
    }
}

/// Request UAC elevation via `aethersetup.exe --win-widgets=0|1` from Settings or Uninstall.
pub fn set_via_uac(owner: windows::Win32::Foundation::HWND, disable: bool) -> Result<(), String> {
    if matches!(state(), PolicyState::ManagedByOrg(_)) {
        return Err("Windows Widgets is managed by your administrator or organization.".into());
    }
    if unsafe { windows::Win32::UI::Shell::IsUserAnAdmin() }.as_bool() {
        return if apply_in_elevated_process(disable) {
            let _ = crate::reg::set_our_dword(OWNER_VALUE, u32::from(disable));
            Ok(())
        } else {
            Err("Could not update the Windows Widgets policy.".into())
        };
    }
    let dir = aether_core::ini::install_dir();
    let setup = dir.join("aethersetup.exe");
    let exe = if setup.is_file() {
        setup
    } else {
        std::env::current_exe().map_err(|_| "Could not locate installer helper".to_string())?
    };
    let arg = if disable { "--win-widgets=0" } else { "--win-widgets=1" };
    match aether_core::proc::run_elevated(
        owner,
        &exe,
        arg,
        &dir,
        windows::Win32::UI::WindowsAndMessaging::SW_HIDE.0,
    ) {
        aether_core::proc::ElevatedResult::Exited(0) => {
            let _ = crate::reg::set_our_dword(OWNER_VALUE, u32::from(disable));
            Ok(())
        }
        aether_core::proc::ElevatedResult::Cancelled => {
            Err("Cancelled: administrator permission is required to change Windows Widgets policy.".into())
        }
        aether_core::proc::ElevatedResult::Exited(code) => {
            Err(format!("Windows Widgets policy update failed (exit code {code})."))
        }
        aether_core::proc::ElevatedResult::LaunchFailed(code) => {
            Err(format!("Could not launch elevated helper (Windows error {code})."))
        }
    }
}
