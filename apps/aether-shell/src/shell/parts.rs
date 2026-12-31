//! Which part of the desktop a message belongs to, for `aether_shell_core::programs::cost`. Only asked while somebody
//! counts.

use aether_shell_core::programs::cost::Part;
use aether_shell_rt::bar::{NBOTTOM, PILLS};
use aether_shell_rt::ids::*;
use aether_shell_rt::session::WM_SHELLHOOK;
use aether_shell_rt::win::MSG as MAIN;
use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, MSG, WM_TIMER};

/// A part of the name of a window's class. The first that fits counts.
const CLASSES: [(&str, Part); 22] = [
    ("ShellNotch", Part::Notch),
    ("ShellPopup", Part::Notices),
    ("ShellPanel", Part::Panels),
    ("ShellFlyout", Part::Panels),
    ("ClipPanel", Part::Panels),
    ("EmojiPanel", Part::Panels),
    ("Widget", Part::Widgets),
    ("EditStage", Part::Widgets),
    ("Desk", Part::Desktop),
    ("Wall", Part::Wallpaper),
    ("Snap", Part::Switching),
    ("Dim", Part::Switching),
    ("Peek", Part::Switching),
    ("TaskPreview", Part::Switching),
    ("RSTasks", Part::Switching),
    ("ShellAnim", Part::Switching),
    ("TaskBand", Part::Windows),
    ("AppBarProxy", Part::Taskbar),
    ("ShellGlow", Part::Taskbar),
    ("RSBar", Part::Taskbar),
    ("Corner", Part::Taskbar),
    ("Shell_TrayWnd", Part::Taskbar),
];

pub fn part_of(m: &MSG) -> Part {
    if m.hwnd == MAIN.get() {
        return if m.message == WM_TIMER {
            of_timer(m.wParam.0 as i32)
        } else if m.message == WM_SHELLHOOK.get() {
            Part::Windows
        } else {
            Part::Rest
        };
    }
    let mut b = [0u16; 48];
    // SAFETY: b is an output buffer; a window that is gone gives no name.
    let n = unsafe { GetClassNameW(m.hwnd, &mut b) }.max(0) as usize;
    let name = String::from_utf16_lossy(&b[..n]);
    if name.ends_with("ShellPill") {
        // The pieces of the taskbar and the widgets are the same kind of window.
        let place = PILLS.try_borrow().ok().and_then(|p| p.iter().position(|p| p.h == m.hwnd));
        return if place.is_some_and(|n| n as i32 >= NBOTTOM) { Part::Widgets } else { Part::Taskbar };
    }
    CLASSES.iter().find(|c| name.contains(c.0)).map_or(Part::Rest, |c| c.1)
}

fn of_timer(id: i32) -> Part {
    match id {
        T_CLOCK => Part::Clock,
        T_MEDIA | T_MEDIA_FAST => Part::Music,
        T_STATUS | T_NETCHK | T_NL | T_NL_ICON => Part::Status,
        T_REFRESH | T_FGPOLL | T_LOOK | T_WA_REFIT => Part::Windows,
        T_SNAP_HOVER | T_PEEK | T_MINANIM => Part::Switching,
        T_ANIM | T_TIP | T_TRAYSYNC => Part::Taskbar,
        T_WALLPAPER => Part::Wallpaper,
        T_START_TRIM | T_FSSTART | T_ALLSCROLL | T_APPIDX_DEBOUNCE | T_APPIDX_POLL => Part::Panels,
        T_WGSEC | T_WGAREA | T_SYSW => Part::Widgets,
        _ => Part::Rest,
    }
}
