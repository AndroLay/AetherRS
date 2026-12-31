//! Registry helpers for AetherRS's own key (`HKCU\Software\AetherRS`).
//! Everything here works on HKEY_CURRENT_USER. Never write `Winlogon\Shell` from this module.

use std::ffi::c_void;

use windows::Win32::Foundation::{ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetKeyValueW, HKEY,
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_SET_VALUE, REG_BINARY, REG_DWORD, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD,
    RRF_RT_REG_SZ,
};

use crate::wide::{pcw, to_wide_z};

/// AetherRS's own key in HKCU.
pub const OUR_KEY: &str = r"Software\AetherRS";

/// Reads a DWORD from HKCU. `None` when the value is missing or has another type.
pub fn get_dword(subkey: &str, name: &str) -> Option<u32> {
    let sub = to_wide_z(subkey);
    let nm = to_wide_z(name);
    let mut v: u32 = 0;
    let mut cb: u32 = std::mem::size_of::<u32>() as u32;
    // SAFETY: the names end with a zero, and the size given is the one of our own buffer.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            pcw(&sub),
            pcw(&nm),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut u32 as *mut c_void),
            Some(&mut cb),
        )
    };
    if rc == ERROR_SUCCESS {
        Some(v)
    } else {
        None
    }
}

/// Writes a DWORD to HKCU; the key is created when it is missing.
pub fn set_dword(subkey: &str, name: &str, value: u32) -> bool {
    let sub = to_wide_z(subkey);
    let nm = to_wide_z(name);
    // SAFETY: the names end with a zero, and the size given is the one of our own data.
    let rc = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            pcw(&sub),
            pcw(&nm),
            REG_DWORD.0,
            Some(&value as *const u32 as *const c_void),
            std::mem::size_of::<u32>() as u32,
        )
    };
    kept(rc, subkey, name)
}

/// Reads a string (REG_SZ) from HKCU. `None` when the value is missing or has another type.
pub fn get_string(subkey: &str, name: &str) -> Option<String> {
    let sub = to_wide_z(subkey);
    let nm = to_wide_z(name);
    // 1024 characters are enough for AetherRS's own settings.
    let mut buf = vec![0u16; 1024];
    let mut cb: u32 = (buf.len() * 2) as u32;
    // SAFETY: the names end with a zero, and the size given is the one of our own buffer.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            pcw(&sub),
            pcw(&nm),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut c_void),
            Some(&mut cb),
        )
    };
    if rc != ERROR_SUCCESS {
        return None;
    }
    let chars = (cb as usize / 2).min(buf.len());
    Some(crate::wide::from_wide(&buf[..chars]))
}

/// The same for the whole PC (HKLM). There is no writer: that needs administrator rights.
pub fn get_dword_lm(subkey: &str, name: &str) -> Option<u32> {
    let sub = to_wide_z(subkey);
    let nm = to_wide_z(name);
    let mut v: u32 = 0;
    let mut cb: u32 = std::mem::size_of::<u32>() as u32;
    // SAFETY: the names end with a zero, and the size given is the one of our own buffer.
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            pcw(&sub),
            pcw(&nm),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut u32 as *mut c_void),
            Some(&mut cb),
        )
    };
    if rc == ERROR_SUCCESS {
        Some(v)
    } else {
        None
    }
}

/// Text of the whole PC (HKLM).
pub fn get_string_lm(subkey: &str, name: &str) -> Option<String> {
    let sub = to_wide_z(subkey);
    let nm = to_wide_z(name);
    // 1024 characters are enough for AetherRS's own settings.
    let mut buf = vec![0u16; 1024];
    let mut cb: u32 = (buf.len() * 2) as u32;
    // SAFETY: the names end with a zero, and the size given is the one of our own buffer.
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            pcw(&sub),
            pcw(&nm),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut c_void),
            Some(&mut cb),
        )
    };
    if rc != ERROR_SUCCESS {
        return None;
    }
    let chars = (cb as usize / 2).min(buf.len());
    Some(crate::wide::from_wide(&buf[..chars]))
}

/// What was not kept leaves a line in boot.log: most callers can do nothing about it.
fn kept(rc: WIN32_ERROR, subkey: &str, name: &str) -> bool {
    if rc != ERROR_SUCCESS {
        crate::log::log(&format!("not kept: HKCU\\{subkey} [{name}]: error {}", rc.0));
    }
    rc == ERROR_SUCCESS
}

/// Writes a string (REG_SZ) to HKCU; the key is created when it is missing.
pub fn set_string(subkey: &str, name: &str, value: &str) -> bool {
    let sub = to_wide_z(subkey);
    let nm = to_wide_z(name);
    let data = to_wide_z(value);
    // SAFETY: the names end with a zero, and the size given is the one of our own data.
    let rc = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            pcw(&sub),
            pcw(&nm),
            REG_SZ.0,
            Some(data.as_ptr() as *const c_void),
            (data.len() * 2) as u32,
        )
    };
    kept(rc, subkey, name)
}

/// Read a binary value (REG_BINARY, at most 4 KB) from HKCU. `None` when missing or not binary.
pub fn get_binary(subkey: &str, name: &str) -> Option<Vec<u8>> {
    let sub = to_wide_z(subkey);
    let nm = to_wide_z(name);
    let mut buf = vec![0u8; 4096];
    let mut cb: u32 = buf.len() as u32;
    // SAFETY: the names end with a zero, and the size given is the one of our own buffer.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            pcw(&sub),
            pcw(&nm),
            RRF_RT_REG_BINARY,
            None,
            Some(buf.as_mut_ptr() as *mut c_void),
            Some(&mut cb),
        )
    };
    if rc != ERROR_SUCCESS {
        return None;
    }
    buf.truncate((cb as usize).min(4096));
    Some(buf)
}

/// Write a binary value (REG_BINARY) to HKCU; the key is created when missing.
pub fn set_binary(subkey: &str, name: &str, data: &[u8]) -> bool {
    let sub = to_wide_z(subkey);
    let nm = to_wide_z(name);
    // SAFETY: the names end with a zero, and the size given is the one of our own data.
    let rc = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            pcw(&sub),
            pcw(&nm),
            REG_BINARY.0,
            Some(data.as_ptr() as *const c_void),
            data.len() as u32,
        )
    };
    kept(rc, subkey, name)
}

/// Deletes one value from HKCU. `true` when it was deleted or was not there.
pub fn delete_value(subkey: &str, name: &str) -> bool {
    let sub = to_wide_z(subkey);
    let nm = to_wide_z(name);
    let mut key = HKEY::default();
    // SAFETY: the names end with a zero; the key is ours.
    let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, pcw(&sub), Some(0), KEY_SET_VALUE, &mut key) };
    if rc != ERROR_SUCCESS {
        return true;
    }
    // SAFETY: the names end with a zero; the key is ours.
    let rc2 = unsafe { RegDeleteValueW(key, pcw(&nm)) };
    // SAFETY: ours, and closed once.
    unsafe {
        let _ = RegCloseKey(key);
    }
    rc2 == ERROR_SUCCESS || rc2.0 == 2 // 2 = ERROR_FILE_NOT_FOUND
}

/// Names of the keys directly below a key of the current user. Empty if there are none.
pub fn subkeys(subkey: &str) -> Vec<String> {
    subkeys_of(HKEY_CURRENT_USER, subkey)
}

/// The same for the whole PC.
pub fn subkeys_lm(subkey: &str) -> Vec<String> {
    subkeys_of(windows::Win32::System::Registry::HKEY_LOCAL_MACHINE, subkey)
}

fn subkeys_of(root: HKEY, subkey: &str) -> Vec<String> {
    use windows::Win32::System::Registry::{RegEnumKeyExW, RegOpenKeyExW, KEY_READ};
    let path = to_wide_z(subkey);
    let mut key = HKEY::default();
    // SAFETY: the path ends with a zero; the handle is closed below.
    if unsafe { RegOpenKeyExW(root, pcw(&path), None, KEY_READ, &mut key) }.is_err() {
        return Vec::new();
    }
    let mut out = Vec::new();
    // A name has 255 characters at most.
    let mut name = [0u16; 256];
    let mut len = name.len() as u32;
    // SAFETY: the buffer and its length belong together and live for the call.
    while unsafe { RegEnumKeyExW(key, out.len() as u32, Some(windows::core::PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) }.is_ok() {
        out.push(String::from_utf16_lossy(&name[..len as usize]));
        len = name.len() as u32;
    }
    // SAFETY: opened above, used by nobody else.
    let _ = unsafe { RegCloseKey(key) };
    out
}

/// A DWORD from `HKCU\Software\AetherRS`; 0 when it is missing.
pub fn our_dword(name: &str) -> u32 {
    get_dword(OUR_KEY, name).unwrap_or(0)
}

/// Writes a DWORD to `HKCU\Software\AetherRS`.
pub fn set_our_dword(name: &str, value: u32) -> bool {
    set_dword(OUR_KEY, name, value)
}
