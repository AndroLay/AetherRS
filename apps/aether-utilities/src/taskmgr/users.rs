//! Users: process owner (token) and logon sessions (WTS) for the Users and Details pages.

use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{GetTokenInformation, LookupAccountSidW, TokenUser, SID_NAME_USE, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::System::RemoteDesktop::{
    WTSActive, WTSDisconnectSession, WTSDisconnected, WTSEnumerateSessionsW, WTSFreeMemory, WTSLogoffSession, WTSQuerySessionInformationW, WTSUserName,
    WTS_CURRENT_SERVER_HANDLE, WTS_SESSION_INFOW,
};
use windows::Win32::System::Threading::{OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};

/// Account name owning the process (without domain), None when unreadable.
pub fn process_user(pid: u32) -> Option<String> {
    if pid <= 4 {
        return Some("SYSTEM".into());
    }
    // SAFETY: the handle is closed before returning; local buffer.
    unsafe {
        let hp = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut tok = HANDLE::default();
        let ok = OpenProcessToken(hp, TOKEN_QUERY, &mut tok).is_ok();
        let _ = CloseHandle(hp);
        if !ok {
            return None;
        }
        let mut need = 0u32;
        let _ = GetTokenInformation(tok, TokenUser, None, 0, &mut need);
        let mut buf = vec![0u8; need.max(64) as usize];
        let r = GetTokenInformation(tok, TokenUser, Some(buf.as_mut_ptr() as _), buf.len() as u32, &mut need);
        let _ = CloseHandle(tok);
        r.ok()?;
        let tu = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut name = [0u16; 256];
        let mut dom = [0u16; 256];
        let (mut nl, mut dl) = (name.len() as u32, dom.len() as u32);
        let mut use_ = SID_NAME_USE::default();
        LookupAccountSidW(None, tu.User.Sid, Some(PWSTR(name.as_mut_ptr())), &mut nl, Some(PWSTR(dom.as_mut_ptr())), &mut dl, &mut use_).ok()?;
        Some(String::from_utf16_lossy(&name[..nl as usize]))
    }
}

/// Leaves the user's programs running and shows the sign-in screen.
pub fn disconnect(session: u32) -> super::actions::Res {
    // SAFETY: plain call; it returns before the session is gone.
    unsafe { WTSDisconnectSession(Some(WTS_CURRENT_SERVER_HANDLE), session, false) }.map_err(super::actions::err_text)
}

/// Ends the user's programs and signs the user out.
pub fn sign_out(session: u32) -> super::actions::Res {
    // SAFETY: as above.
    unsafe { WTSLogoffSession(Some(WTS_CURRENT_SERVER_HANDLE), session, false) }.map_err(super::actions::err_text)
}

/// Logged-on user sessions: (session id, user name, active?).
pub fn sessions() -> Vec<(u32, String, bool)> {
    let mut out = Vec::new();
    // SAFETY: WTS memory is freed with WTSFreeMemory.
    unsafe {
        let mut p: *mut WTS_SESSION_INFOW = std::ptr::null_mut();
        let mut n = 0u32;
        if WTSEnumerateSessionsW(Some(WTS_CURRENT_SERVER_HANDLE), 0, 1, &mut p, &mut n).is_err() {
            return out;
        }
        for s in std::slice::from_raw_parts(p, n as usize) {
            if s.State != WTSActive && s.State != WTSDisconnected {
                continue;
            }
            let mut buf = PWSTR::null();
            let mut len = 0u32;
            if WTSQuerySessionInformationW(Some(WTS_CURRENT_SERVER_HANDLE), s.SessionId, WTSUserName, &mut buf, &mut len).is_ok() {
                let name = buf.to_string().unwrap_or_default();
                WTSFreeMemory(buf.0 as _);
                if !name.is_empty() {
                    out.push((s.SessionId, name, s.State == WTSActive));
                }
            }
        }
        WTSFreeMemory(p as _);
    }
    out
}
