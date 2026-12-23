//! Requests from other AetherRS programs (Settings, File Explorer, Task Manager, `aethershell --open`) to the
//! running shell. In full shell mode only the shell can open Windows (UWP) apps such as Settings or Camera
//! (through its UWP host), so other programs hand such targets to it instead of calling ShellExecute.

use std::ffi::c_void;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, SendMessageTimeoutW, HWND_MESSAGE, SMTO_ABORTIFHUNG, WM_COPYDATA,
};

use crate::wide::to_wide_z;

/// COPYDATASTRUCT.dwData of an "open this target" request ("AEOP"). Data: UTF-16 target, NUL-terminated.
pub const OPEN_TAG: usize = 0x4145_4F50;

/// The shell's message window ("AetherRSShellMsg"), if the shell runs.
pub fn shell_msg_window() -> Option<HWND> {
    // SAFETY: only looks up windows by class name.
    unsafe {
        let h = FindWindowW(w!("AetherRSShellMsg"), PCWSTR::null()).unwrap_or_default();
        if !h.0.is_null() {
            return Some(h);
        }
        let h = FindWindowExW(Some(HWND_MESSAGE), None, w!("AetherRSShellMsg"), PCWSTR::null()).unwrap_or_default();
        (!h.0.is_null()).then_some(h)
    }
}

/// Ask the running shell to open `target` the way Start does. true = the shell took the request.
pub fn ask_shell_open(target: &str) -> bool {
    let Some(w) = shell_msg_window() else {
        return false;
    };
    let data = to_wide_z(target);
    let cds = COPYDATASTRUCT {
        dwData: OPEN_TAG,
        cbData: (data.len() * 2) as u32,
        lpData: data.as_ptr() as *mut c_void,
    };
    let mut r: usize = 0;
    // SAFETY: cds and data live for the synchronous call; the receiver copies the string.
    let sent = unsafe {
        SendMessageTimeoutW(
            w,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&cds as *const COPYDATASTRUCT as isize),
            SMTO_ABORTIFHUNG,
            5000,
            Some(&mut r),
        )
    };
    sent.0 != 0 && r == 1
}

/// Strict allowlist for URI targets received over local IPC (`aether-widgets` / `aether-island`).
/// Only `https://`, `http://`, and `ms-settings:` URIs without control characters are allowed.
pub fn is_safe_action_uri(uri: &str) -> bool {
    let t = uri.trim();
    if t.is_empty() || t.len() > 2048 || t.chars().any(|c| c.is_control()) {
        return false;
    }
    let lower = t.to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("ms-settings:")
}

/// Everything a program sends over a pipe until it hangs up, at most `max` bytes and for at most `ms` milliseconds.
/// One thread serves all senders, so a sender that stays silent must not keep the others waiting.
pub fn read_client(h: windows::Win32::Foundation::HANDLE, max: usize, ms: u64) -> Vec<u8> {
    use windows::Win32::Storage::FileSystem::ReadFile;
    use windows::Win32::System::Pipes::PeekNamedPipe;
    let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    let mut data = Vec::new();
    let mut chunk = [0u8; 4096];
    while data.len() < max {
        let mut ready = 0u32;
        // SAFETY: `ready` lives for the call. It fails once the sender has hung up and everything was read.
        if unsafe { PeekNamedPipe(h, None, 0, None, Some(&mut ready), None) }.is_err() {
            break;
        }
        if ready == 0 {
            if std::time::Instant::now() >= end {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            continue;
        }
        let want = (max - data.len()).min(chunk.len()).min(ready as usize);
        let mut got = 0u32;
        // SAFETY: the buffer is at least `want` bytes long; the data is there already, so this does not wait.
        if unsafe { ReadFile(h, Some(&mut chunk[..want]), Some(&mut got), None) }.is_err() || got == 0 {
            break;
        }
        data.extend_from_slice(&chunk[..got as usize]);
        if std::time::Instant::now() >= end {
            break;
        }
    }
    data
}

/// How long one sender may take.
pub const CLIENT_MS: u64 = 2000;

/// Explicit current-user-only `SECURITY_ATTRIBUTES` DACL for local Named Pipes.
/// Grants `GENERIC_ALL` exclusively to the active process user's SID (blocking Everyone, NETWORK, and other accounts).
pub struct CurrentUserPipeSec {
    _acl_buf: Vec<u8>,
    _sd_buf: Vec<u8>,
    sa: windows::Win32::Security::SECURITY_ATTRIBUTES,
}

impl CurrentUserPipeSec {
    pub fn build() -> Option<Self> {
        use windows::Win32::Foundation::{CloseHandle, GENERIC_ALL, HANDLE};
        use windows::Win32::Security::{
            AddAccessAllowedAce, GetLengthSid, GetTokenInformation, InitializeAcl,
            InitializeSecurityDescriptor, SetSecurityDescriptorDacl, TokenUser, ACL, ACL_REVISION,
            PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR, TOKEN_QUERY,
            TOKEN_USER,
        };
        use windows::Win32::System::SystemServices::SECURITY_DESCRIPTOR_REVISION;
        use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

        unsafe {
            let mut tok = HANDLE::default();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok).is_err() {
                return None;
            }
            let mut needed = 0u32;
            let _ = GetTokenInformation(tok, TokenUser, None, 0, &mut needed);
            if needed == 0 {
                let _ = CloseHandle(tok);
                return None;
            }
            let mut user_buf = vec![0u8; needed as usize];
            if GetTokenInformation(
                tok,
                TokenUser,
                Some(user_buf.as_mut_ptr() as *mut c_void),
                needed,
                &mut needed,
            )
            .is_err()
            {
                let _ = CloseHandle(tok);
                return None;
            }
            let _ = CloseHandle(tok);

            let tu = &*(user_buf.as_ptr() as *const TOKEN_USER);
            let sid = tu.User.Sid;
            let sid_len = GetLengthSid(sid) as usize;
            // ACL header + ACCESS_ALLOWED_ACE (header 8 bytes + mask 4 bytes) + SID length.
            let acl_len = ((std::mem::size_of::<ACL>() + 12 + sid_len + 16) + 3) & !3;
            let mut acl_buf = vec![0u8; acl_len];
            let acl_ptr = acl_buf.as_mut_ptr() as *mut ACL;
            if InitializeAcl(acl_ptr, acl_len as u32, ACL_REVISION).is_err() {
                return None;
            }
            if AddAccessAllowedAce(acl_ptr, ACL_REVISION, GENERIC_ALL.0, sid).is_err() {
                return None;
            }

            let mut sd_buf = vec![0u8; std::mem::size_of::<SECURITY_DESCRIPTOR>()];
            let sd_ptr = PSECURITY_DESCRIPTOR(sd_buf.as_mut_ptr() as *mut c_void);
            if InitializeSecurityDescriptor(sd_ptr, SECURITY_DESCRIPTOR_REVISION).is_err() {
                return None;
            }
            if SetSecurityDescriptorDacl(sd_ptr, true, Some(acl_ptr), false).is_err() {
                return None;
            }

            let sa = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd_buf.as_mut_ptr() as *mut c_void,
                bInheritHandle: windows::core::BOOL(0),
            };
            Some(Self { _acl_buf: acl_buf, _sd_buf: sd_buf, sa })
        }
    }

    pub fn as_ptr(&self) -> *const windows::Win32::Security::SECURITY_ATTRIBUTES {
        &self.sa as *const _
    }
}
