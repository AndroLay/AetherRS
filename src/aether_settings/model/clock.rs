//! Settings > Date & time: how the clock is shown, the time zone, and the clock of the PC itself.
//!
//! How time is shown and the time zone belong to the person and are changed directly. The clock of the PC belongs to
//! everybody: for that Windows asks for an administrator, only at the moment it is used (`run_admin` is that part).

use std::sync::OnceLock;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, SYSTEMTIME, WPARAM};
use windows::Win32::Globalization::*;
use windows::Win32::System::Time::{
    EnumDynamicTimeZoneInformation, GetDynamicTimeZoneInformation, SetDynamicTimeZoneInformation, TzSpecificLocalTimeToSystemTime, DYNAMIC_TIME_ZONE_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{SendNotifyMessageW, HWND_BROADCAST, WM_SETTINGCHANGE, WM_TIMECHANGE};

use crate::wide::{from_wide, pcw, to_wide_z};

/// Second program with rights: `aethersettings.exe --clock-admin <what> [value]`.
pub const ARG_ADMIN: &str = "--clock-admin";
const SERVICE: &str = r"SYSTEM\CurrentControlSet\Services\W32Time\Parameters";

pub const HOURS_OPTS: &[(&str, &str)] = &[("0", "12 hours"), ("1", "24 hours")];
pub const WEEK_OPTS: &[(&str, &str)] = &[("6", "Sunday"), ("0", "Monday"), ("5", "Saturday")];

fn locale(what: u32) -> String {
    let mut b = [0u16; 80];
    // SAFETY: local buffer; the text ends with a zero.
    let n = unsafe { GetLocaleInfoW(LOCALE_USER_DEFAULT, what, Some(&mut b)) };
    if n > 0 { from_wide(&b) } else { String::new() }
}

fn set_locale(what: u32, v: &str) -> bool {
    let z = to_wide_z(v);
    // SAFETY: the text lives for the call; this changes only the settings of this user.
    unsafe { SetLocaleInfoW(LOCALE_USER_DEFAULT, what, pcw(&z)) }.is_ok()
}

fn tell() {
    // SAFETY: the text is a constant.
    let _ = unsafe { SendNotifyMessageW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(w!("intl").as_ptr() as isize)) };
}

/// 0 = 12 hours, 1 = 24 hours.
pub fn hours() -> usize {
    usize::from(locale(LOCALE_SSHORTTIME).contains('H'))
}

/// The same pattern with other hours: `h:mm tt` <-> `HH:mm`. Separators and seconds stay as they are.
pub fn with_hours(pattern: &str, day: bool) -> String {
    let bare: String = pattern.replace("tt", "").replace('t', "").trim().to_string();
    if day {
        let one = bare.replace('h', "H");
        if one.contains("HH") { one } else { one.replacen('H', "HH", 1) }
    } else {
        format!("{} tt", bare.replace("HH", "h").replace("hh", "h").replace('H', "h"))
    }
}

pub fn set_hours(i: usize) -> String {
    let day = i == 1;
    let ok = [LOCALE_SSHORTTIME, LOCALE_STIMEFORMAT].into_iter().all(|k| set_locale(k, &with_hours(&locale(k), day)));
    tell();
    said(ok)
}

pub fn first_day() -> usize {
    let now = locale(LOCALE_IFIRSTDAYOFWEEK);
    WEEK_OPTS.iter().position(|o| o.0 == now).unwrap_or(0)
}

pub fn set_first_day(i: usize) -> String {
    let ok = WEEK_OPTS.get(i).is_some_and(|o| set_locale(LOCALE_IFIRSTDAYOFWEEK, o.0));
    tell();
    said(ok)
}

fn said(ok: bool) -> String {
    if ok { "Changed" } else { "Windows did not allow this" }.into()
}

pub struct Zone {
    /// Windows' own name of it, the same in every language.
    pub key: String,
    /// "(UTC+08:00) Kuala Lumpur, Singapore", in the language of Windows.
    pub name: String,
    minutes: i32,
    info: DYNAMIC_TIME_ZONE_INFORMATION,
}

/// All time zones, from west to east. Read once.
pub fn zones() -> &'static [Zone] {
    static ALL: OnceLock<Vec<Zone>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut out = Vec::new();
        for i in 0..400u32 {
            let mut z = DYNAMIC_TIME_ZONE_INFORMATION::default();
            // SAFETY: a local structure.
            if unsafe { EnumDynamicTimeZoneInformation(i, &mut z) } != 0 {
                break;
            }
            let key = from_wide(&z.TimeZoneKeyName);
            let name = display_name(&key).unwrap_or_else(|| from_wide(&z.StandardName));
            out.push(Zone { key, name, minutes: -z.Bias, info: z });
        }
        out.sort_by(|a, b| a.minutes.cmp(&b.minutes).then_with(|| a.name.cmp(&b.name)));
        out
    })
}

fn display_name(key: &str) -> Option<String> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let k = to_wide_z(&format!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Time Zones\{key}"));
    let mut b = [0u16; 160];
    let mut n = std::mem::size_of_val(&b) as u32;
    // SAFETY: local buffer with its size in bytes.
    let r = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, pcw(&k), w!("Display"), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut n)) };
    r.is_ok().then(|| from_wide(&b)).filter(|s| !s.is_empty())
}

pub fn zone_key() -> String {
    let mut z = DYNAMIC_TIME_ZONE_INFORMATION::default();
    // SAFETY: a local structure.
    unsafe { GetDynamicTimeZoneInformation(&mut z) };
    from_wide(&z.TimeZoneKeyName)
}

pub fn zone_name() -> String {
    let key = zone_key();
    zones().iter().find(|z| z.key == key).map_or(key, |z| z.name.clone())
}

/// Windows lets everybody at the PC change the time zone: people travel.
pub fn set_zone(key: &str) -> String {
    let Some(z) = zones().iter().find(|z| z.key == key) else { return said(false) };
    let had = enable(w!("SeTimeZonePrivilege"));
    // SAFETY: the structure comes from Windows' own list.
    let ok = had && unsafe { SetDynamicTimeZoneInformation(&z.info) }.is_ok();
    // SAFETY: a message without data.
    let _ = unsafe { SendNotifyMessageW(HWND_BROADCAST, WM_TIMECHANGE, WPARAM(0), LPARAM(0)) };
    if ok { format!("Time zone: {}", z.name) } else { said(false) }
}

/// Windows sets the clock from the internet.
pub fn automatic() -> bool {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let k = to_wide_z(SERVICE);
    let mut b = [0u16; 32];
    let mut n = std::mem::size_of_val(&b) as u32;
    // SAFETY: as in `display_name`.
    let r = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, pcw(&k), w!("Type"), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut n)) };
    r.is_ok() && !from_wide(&b).eq_ignore_ascii_case("NoSync")
}

/// `2026-12-24 19:05` or `19:05` (today). Local time.
pub fn typed(s: &str, today: (u16, u16, u16)) -> Option<SYSTEMTIME> {
    let s = s.trim();
    let (date, time) = s.rsplit_once(' ').map_or((None, s), |(d, t)| (Some(d.trim()), t));
    let (h, m) = time.split_once([':', '.'])?;
    let (h, m): (u16, u16) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    let (y, mo, d) = match date {
        None => today,
        Some(d) => {
            let p: Vec<u16> = d.split(['-', '/', '.']).map(|x| x.trim().parse().ok()).collect::<Option<_>>()?;
            let [y, mo, d] = p[..] else { return None };
            (y, mo, d)
        }
    };
    let long = [31, if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let fits = h < 24 && m < 60 && (1..=12).contains(&mo) && (2000..2100).contains(&y) && d >= 1 && d <= long[usize::from(mo) - 1];
    fits.then(|| SYSTEMTIME { wYear: y, wMonth: mo, wDay: d, wHour: h, wMinute: m, ..Default::default() })
}

/// Start the part with rights; Windows asks first.
fn ask_admin(what: &str) -> String {
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    let Ok(exe) = std::env::current_exe() else { return said(false) };
    let (f, a) = (to_wide_z(&exe.to_string_lossy()), to_wide_z(&format!("{ARG_ADMIN} {what}")));
    let mut i = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: pcw(&f),
        lpParameters: pcw(&a),
        ..Default::default()
    };
    // SAFETY: the texts live for the call.
    if unsafe { ShellExecuteExW(&mut i) }.is_err() {
        return "Not changed: this needs an administrator".into();
    }
    // SAFETY: the handle was just given to us. Setting the clock takes a second or two.
    unsafe {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
        let _ = WaitForSingleObject(i.hProcess, 20_000);
        let mut code = 1u32;
        let _ = GetExitCodeProcess(i.hProcess, &mut code);
        let _ = CloseHandle(i.hProcess);
        said(code == 0)
    }
}

pub fn set_automatic(on: bool) -> String {
    ask_admin(if on { "auto on" } else { "auto off" })
}

pub fn sync_now() -> String {
    ask_admin("sync")
}

/// Asks for date and time, then sets them.
pub fn set_by_hand(owner: HWND) -> String {
    // SAFETY: no arguments.
    let n = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let now = format!("{:04}-{:02}-{:02} {:02}:{:02}", n.wYear, n.wMonth, n.wDay, n.wHour, n.wMinute);
    let Some(t) = crate::app_frame::prompt_text(owner, "Set date and time", "Year-month-day hour:minute", &now) else { return String::new() };
    match typed(&t, (n.wYear, n.wMonth, n.wDay)) {
        Some(t) => ask_admin(&format!("set {:04}-{:02}-{:02}T{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute)),
        None => "That is no date and time. Example: 2026-12-24 19:05".into(),
    }
}

/// The part with rights. It only knows these four things, whatever it is started with.
pub fn run_admin(args: &[String]) -> i32 {
    use std::os::windows::process::CommandExt;
    let sys = system_dir();
    let quiet = |exe: &str, a: &[&str]| std::process::Command::new(sys.join(exe)).args(a).creation_flags(0x0800_0000).status().is_ok_and(|s| s.success());
    let ok = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["auto", "on"] => {
            let kept = set_type("NTP") && quiet("sc.exe", &["config", "w32time", "start=", "demand"]);
            // From here on Windows does it by itself; the first time right now.
            quiet("net.exe", &["start", "w32time"]);
            quiet("w32tm.exe", &["/config", "/update"]);
            quiet("w32tm.exe", &["/resync", "/force"]);
            kept
        }
        ["auto", "off"] => {
            let kept = set_type("NoSync");
            quiet("w32tm.exe", &["/config", "/update"]);
            kept
        }
        ["sync"] => {
            quiet("net.exe", &["start", "w32time"]);
            quiet("w32tm.exe", &["/resync", "/force"])
        }
        ["set", t] => match typed(&t.replace('T', " "), (2000, 1, 1)) {
            Some(local) => {
                let mut utc = SYSTEMTIME::default();
                enable(w!("SeSystemtimePrivilege"));
                // SAFETY: local structures.
                unsafe {
                    TzSpecificLocalTimeToSystemTime(None, &local, &mut utc).is_ok() && windows::Win32::System::SystemInformation::SetSystemTime(&utc).is_ok()
                }
            }
            None => false,
        },
        _ => false,
    };
    i32::from(!ok)
}

/// Asked of Windows, not taken from the environment: this part runs with rights.
fn system_dir() -> std::path::PathBuf {
    let mut b = [0u16; 260];
    // SAFETY: local buffer.
    let n = unsafe { windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut b)) } as usize;
    std::path::PathBuf::from(String::from_utf16_lossy(&b[..n.min(b.len())]))
}

/// Switch on a right this program has but does not use by default.
fn enable(name: PCWSTR) -> bool {
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_SUCCESS, HANDLE};
    use windows::Win32::Security::{AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut tok = HANDLE::default();
    let mut tp = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Attributes: SE_PRIVILEGE_ENABLED, ..Default::default() }] };
    // SAFETY: our own token, closed below; the name is a constant.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut tok).is_err() {
            return false;
        }
        let ok = LookupPrivilegeValueW(PCWSTR::null(), name, &mut tp.Privileges[0].Luid).is_ok()
            && AdjustTokenPrivileges(tok, false, Some(&tp), 0, None, None).is_ok()
            && GetLastError() == ERROR_SUCCESS;
        let _ = CloseHandle(tok);
        ok
    }
}

fn set_type(v: &str) -> bool {
    use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_LOCAL_MACHINE, REG_SZ};
    let (k, t) = (to_wide_z(SERVICE), to_wide_z(v));
    // SAFETY: the texts live for the call; the size is in bytes with the zero.
    unsafe { RegSetKeyValueW(HKEY_LOCAL_MACHINE, pcw(&k), w!("Type"), REG_SZ.0, Some(t.as_ptr().cast()), (t.len() * 2) as u32) }.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hours_are_exchanged() {
        assert_eq!(with_hours("h:mm tt", true), "HH:mm");
        assert_eq!(with_hours("h:mm:ss tt", true), "HH:mm:ss");
        assert_eq!(with_hours("HH:mm", false), "h:mm tt");
        assert_eq!(with_hours("HH.mm", false), "h.mm tt");
        assert_eq!(with_hours("H:mm", true), "HH:mm");
        assert_eq!(with_hours(&with_hours("HH.mm.ss", false), true), "HH.mm.ss");
    }

    #[test]
    fn only_real_times_are_taken() {
        let t = |s: &str| typed(s, (2026, 12, 24)).map(|t| (t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute));
        assert_eq!(t("2026-12-31 23:59"), Some((2026, 12, 31, 23, 59)));
        assert_eq!(t(" 7:05 "), Some((2026, 12, 24, 7, 5)));
        assert_eq!(t("2024/02/29 00.00"), Some((2024, 2, 29, 0, 0)));
        for bad in ["", "24:00", "2026-02-29 10:00", "2026-13-01 10:00", "2026-12-24", "x", "1999-01-01 10:00", "10:60"] {
            assert_eq!(t(bad), None, "{bad}");
        }
    }

    #[test]
    fn nothing_else_runs_with_rights() {
        for a in [&["format"][..], &["set"], &["set", "x"], &["auto"], &[]] {
            assert_eq!(run_admin(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>()), 1);
        }
    }
}
