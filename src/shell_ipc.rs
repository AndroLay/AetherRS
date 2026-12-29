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

/// Legacy COPYDATASTRUCT tag (retained as constant only; open requests now use kernel-authenticated Named Pipe `OPEN_PIPE_NAME`).
pub const OPEN_TAG: usize = 0x4145_4F50;

/// Local current-user Named Pipe for authenticated open requests (`GetNamedPipeClientProcessId`).
pub const OPEN_PIPE_NAME: &str = r"\\.\pipe\aether-open";

/// Maximum byte length accepted for an open request payload (4096 bytes UTF-8).
pub const MAX_OPEN_BYTES: u32 = 4096;

/// Dangerous executable/script extensions never accepted via IPC open targets.
const BLOCKED_OPEN_EXTS: &[&str] = &[
    "bat", "cmd", "ps1", "psm1", "psd1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "scr",
    "pif", "com", "msi", "msp", "reg", "inf", "cpl",
];

/// Strict allowlist for targets accepted over authenticated local IPC (`OPEN_PIPE_NAME`).
/// Permits internal shell-switch commands, safe Windows/web URI schemes, existing local directories,
/// and existing local non-script paths (rejecting UNC paths, relative/traversal paths, control chars,
/// and dangerous URI/script extensions).
pub fn is_allowed_open_target(target: &str) -> bool {
    use std::path::{Component, Path};
    let t = target.trim();
    if t.is_empty() || t.len() > 2048 || t.chars().any(|c| c.is_control()) {
        return false;
    }
    if matches!(t, "aether:switch-full-shell" | "aether:switch-explorer") {
        return true;
    }
    if let Some(rest) = t.strip_prefix("aether:windows-for=") {
        return !rest.is_empty() && rest.len() <= 260;
    }
    let lower = t.to_ascii_lowercase();
    const ALLOWED_SCHEMES: &[&str] = &[
        "ms-settings:",
        "windowsdefender:",
        "ms-screenclip:",
        "ms-availablenetworks:",
        "ms-actioncenter:",
        "ms-clock:",
        "ms-photos:",
        "ms-windows-store:",
        "https://",
        "http://",
    ];
    if ALLOWED_SCHEMES.iter().any(|s| lower.starts_with(s)) {
        return true;
    }
    let b = t.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') {
        let p = Path::new(t);
        if p.components().any(|c| matches!(c, Component::ParentDir)) {
            return false;
        }
        if p.is_dir() {
            return true;
        }
        if p.is_file() {
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            return !BLOCKED_OPEN_EXTS.iter().any(|b| *b == ext);
        }
    }
    false
}

/// Kernel-verified sender check: verify that `sender_pid` (obtained from `GetNamedPipeClientProcessId`)
/// resolves to an executable inside AetherRS's own binary directory (`exe_dir()`).
pub fn is_same_install_sender(sender_pid: u32) -> bool {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    if sender_pid == 0 {
        return false;
    }
    // SAFETY: opens target process for limited query only and closes the handle before returning.
    let Ok(h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, sender_pid) }) else {
        return false;
    };
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }.is_ok();
    let _ = unsafe { CloseHandle(h) };
    if !ok || len == 0 {
        return false;
    }
    let sender_path = std::path::PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]));
    let Some(sender_dir) = sender_path.parent() else {
        return false;
    };
    let own_dir = crate::log::exe_dir();
    sender_dir
        .to_string_lossy()
        .eq_ignore_ascii_case(&own_dir.to_string_lossy())
}

/// Start the kernel-authenticated Named Pipe server (`\\.\pipe\aether-open`) on a lightweight
/// blocking thread (0% idle CPU). Uses `CurrentUserPipeSec` + `GetNamedPipeClientProcessId` so
/// the caller PID cannot be spoofed by untrusted processes.
pub fn start_open_pipe_server(msg_hwnd: HWND, open_msg: u32) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let hwnd_raw = msg_hwnd.0 as usize;
    let _ = std::thread::Builder::new()
        .name("w12-open-ipc".into())
        .stack_size(128 * 1024)
        .spawn(move || {
            use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
            use windows::Win32::Storage::FileSystem::{FlushFileBuffers, ReadFile, WriteFile, PIPE_ACCESS_DUPLEX};
            use windows::Win32::System::Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
                PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE, PIPE_WAIT,
            };
            use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

            let pipe_w = to_wide_z(OPEN_PIPE_NAME);
            let sec = CurrentUserPipeSec::build();
            let sa_ptr = sec.as_ref().map(|s| s.as_ptr());

            loop {
                // SAFETY: valid NUL-terminated pipe name and optional current-user SECURITY_ATTRIBUTES.
                let pipe = unsafe {
                    CreateNamedPipeW(
                        PCWSTR(pipe_w.as_ptr()),
                        PIPE_ACCESS_DUPLEX,
                        PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                        4,
                        256,
                        MAX_OPEN_BYTES,
                        0,
                        sa_ptr,
                    )
                };
                if pipe == INVALID_HANDLE_VALUE || pipe.0.is_null() {
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    continue;
                }
                // SAFETY: blocks at 0% CPU until a client connects.
                let connected = match unsafe { ConnectNamedPipe(pipe, None) } {
                    Ok(()) => true,
                    Err(e) => e.code() == ERROR_PIPE_CONNECTED.to_hresult(),
                };
                if connected {
                    let mut client_pid: u32 = 0;
                    // SAFETY: kernel-verified client PID on the connected pipe handle (unspoofable).
                    let pid_ok = unsafe { GetNamedPipeClientProcessId(pipe, &mut client_pid) }.is_ok();
                    let mut accepted = false;
                    if pid_ok && is_same_install_sender(client_pid) {
                        let mut buf = vec![0u8; MAX_OPEN_BYTES as usize];
                        let mut got: u32 = 0;
                        if unsafe { ReadFile(pipe, Some(&mut buf), Some(&mut got), None) }.is_ok() && got > 0 {
                            if let Ok(target) = std::str::from_utf8(&buf[..got as usize]) {
                                if is_allowed_open_target(target) {
                                    let raw = Box::into_raw(Box::new(target.trim().to_string()));
                                    let target_hwnd = HWND(hwnd_raw as *mut c_void);
                                    if unsafe { PostMessageW(Some(target_hwnd), open_msg, WPARAM(0), LPARAM(raw as isize)) }.is_ok() {
                                        accepted = true;
                                    } else {
                                        unsafe { drop(Box::from_raw(raw)) };
                                    }
                                }
                            }
                        }
                    } else {
                        crate::log::log("open pipe rejected: caller PID is not an AetherRS binary in this install dir");
                    }
                    let reply: &[u8] = if accepted { b"OK" } else { b"NO" };
                    let mut written = 0u32;
                    let _ = unsafe { WriteFile(pipe, Some(reply), Some(&mut written), None) };
                    let _ = unsafe { FlushFileBuffers(pipe) };
                    let _ = unsafe { DisconnectNamedPipe(pipe) };
                }
                let _ = unsafe { CloseHandle(pipe) };
            }
        });
}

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

/// Ask the running shell to open `target` over the kernel-authenticated Named Pipe (`\\.\pipe\aether-open`).
/// Returns `true` when the shell verified our PID & allowlist and accepted the request.
pub fn ask_shell_open(target: &str) -> bool {
    use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, ReadFile, WriteFile, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_NONE, OPEN_EXISTING,
    };
    if !is_allowed_open_target(target) {
        return false;
    }
    if shell_msg_window().is_none() {
        return false;
    }
    let bytes = target.trim().as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_OPEN_BYTES as usize {
        return false;
    }
    let pipe_w = to_wide_z(OPEN_PIPE_NAME);
    // SAFETY: opens the local current-user named pipe and closes the handle before returning.
    let Ok(h) = (unsafe {
        CreateFileW(
            PCWSTR(pipe_w.as_ptr()),
            (GENERIC_READ | GENERIC_WRITE).0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }) else {
        return false;
    };
    if h == INVALID_HANDLE_VALUE || h.0.is_null() {
        return false;
    }
    let mut written = 0u32;
    let mut reply = [0u8; 8];
    let mut read = 0u32;
    let ok = unsafe { WriteFile(h, Some(bytes), Some(&mut written), None) }.is_ok()
        && written as usize == bytes.len()
        && unsafe { ReadFile(h, Some(&mut reply), Some(&mut read), None) }.is_ok()
        && &reply[..read as usize] == b"OK";
    let _ = unsafe { CloseHandle(h) };
    ok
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
