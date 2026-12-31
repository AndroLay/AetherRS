//! What a new version brings: the few points shown by the installer and on the page "What's new" of Settings, and the
//! one notification after an update.

use std::path::Path;

use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_NONE, NIM_ADD, NIM_DELETE, NIN_BALLOONUSERCLICK, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::lang::tr;

/// The version `POINTS` are about. A test keeps it equal to the version of the program.
pub const VERSION: &str = "0.8.0";

/// (icon, headline, one sentence). Six at most: the page of the installer has no more room.
pub const POINTS: [(char, &str, &str); 6] = [
    ('\u{E771}', "Five ready-made desktops", "Horizon, Mist, Stratos, Dusk, and Aurora change the whole look with one click"),
    ('\u{E70F}', "Arrange it on the screen", "In Edit Desktop you move, size, and style the taskbar and the widgets directly"),
    ('\u{E8A9}', "Windows side by side", "Windows beside each other share their edges and move as a group. Win+Z places them by number"),
    ('\u{E787}', "A calendar of your own", "Aether Calendar keeps events, tasks, and reminders on this PC"),
    ('\u{E8BD}', "A calmer notch", "Notifications are grouped by app, and music can show in one small line"),
    ('\u{E9F5}', "Smaller and steadier", "The setup is less than half as large, and settings are saved more safely"),
];

/// The full list of changes.
pub const ALL: &str = "https://github.com/AndroLay/AetherRS/releases";

pub const ARG: &str = "--updated=";
/// The version whose news were told on this PC.
const TOLD: &str = "NewsTold";

/// After an installation: remembers the version and, when it replaced another one, has it told once. `new`: the
/// programs that came along.
pub fn tell(dir: &Path, again: bool, new: &[&str]) {
    let told = crate::reg::get_string(crate::reg::OUR_KEY, TOLD);
    let now = env!("CARGO_PKG_VERSION");
    let _ = crate::reg::set_string(crate::reg::OUR_KEY, TOLD, now);
    if again && told.as_deref().map(str::trim) != Some(now) {
        let started = aether_core::start::Command::new(dir.join("aethersettings.exe")).arg(format!("{ARG}{}", new.join(","))).current_dir(dir).spawn();
        aether_core::save::noted("installer: tell what is new", started);
    }
}

/// The names in the language of the user, "A, B, C".
pub fn names(list: &[&str]) -> String {
    list.iter().map(|n| tr(n).into_owned()).collect::<Vec<_>>().join(", ")
}

const ASKED: u32 = WM_APP + 1;
/// How long a click on the notification still opens the page.
const STAYS_MS: u32 = 60_000;

/// `aethersettings.exe --updated=Aether Calendar,Daily Tools`: shows the notification and ends after a click or a minute.
/// It goes through the notification area, so that it also appears when the desktop of Windows is in use.
pub fn show(new: &str) {
    // SAFETY: a window and an icon of this process, both removed before it ends; all structures live long enough.
    unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(wnd_proc), lpszClassName: w!("AetherRSNews"), ..Default::default() };
        RegisterClassW(&class);
        let Ok(h) = CreateWindowExW(WINDOW_EX_STYLE::default(), class.lpszClassName, w!("AetherRS"), WS_POPUP, 0, 0, 0, 0, None, None, None, None) else {
            return;
        };
        let mut n = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: h,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_INFO,
            uCallbackMessage: ASKED,
            dwInfoFlags: NIIF_NONE,
            ..Default::default()
        };
        n.hIcon = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)
            .ok()
            .and_then(|m| LoadIconW(Some(m.into()), windows::core::PCWSTR(1 as _)).ok())
            .or_else(|| LoadIconW(None, IDI_INFORMATION).ok())
            .unwrap_or_default();
        let list: Vec<&str> = new.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
        let text = if list.is_empty() {
            tr("Click to see what is new").into_owned()
        } else {
            format!("{}. {}", tr(&format!("New in this version: {}", names(&list))), tr("Click to see what is new"))
        };
        put(&mut n.szTip, "AetherRS");
        put(&mut n.szInfoTitle, &tr(&format!("AetherRS is now version {VERSION}")));
        put(&mut n.szInfo, &text);
        // The desktop has just been started again: its notification area may still be missing.
        let mut there = false;
        for _ in 0..45 {
            there = Shell_NotifyIconW(NIM_ADD, &n).as_bool();
            if there {
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        if there {
            SetTimer(Some(h), 1, STAYS_MS, None);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                DispatchMessageW(&msg);
            }
            let _ = Shell_NotifyIconW(NIM_DELETE, &n);
        }
        let _ = DestroyWindow(h);
    }
}

fn put(to: &mut [u16], s: &str) {
    let room = to.len() - 1;
    for (d, c) in to.iter_mut().take(room).zip(s.encode_utf16()) {
        *d = c;
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        ASKED if matches!(lp.0 as u32 & 0xFFFF, NIN_BALLOONUSERCLICK | WM_LBUTTONUP) => {
            let page = aether_core::start::Command::new(crate::log::exe_dir().join("aethersettings.exe")).arg("--page=news").spawn();
            aether_core::save::noted("news: open the page", page);
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_TIMER => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        // SAFETY: the arguments Windows gave.
        _ => unsafe { DefWindowProcW(h, m, wp, lp) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_news_are_about_this_version() {
        let now = env!("CARGO_PKG_VERSION");
        assert_eq!(now.split('-').next(), Some(VERSION), "write the points for the new version");
        assert!(POINTS.iter().all(|p| p.1.len() < 40 && p.2.len() < 110));
    }
}
