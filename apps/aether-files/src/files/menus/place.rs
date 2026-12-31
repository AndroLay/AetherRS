//! The menu of a place in the sidebar or on This PC.

use std::ffi::c_void;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Shell::{CMF_EXTENDEDVERBS, CMF_NORMAL};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::files::tags;
use crate::files::popup::{FmMenuItem, show_animated_menu};
use crate::files::nav::browse;
use crate::files::places::{images, linux, sidebar};
use crate::files::state::Node;
use crate::files::win::{fm_with_win, shell_item};

/// Every command Windows and installed apps offer for the item.
fn classic_menu(owner: HWND, frame: HWND, n: &Node, at: POINT) {
    let what = shell_item(n.path.as_deref(), n.pidl.as_deref()).and_then(|it| crate::files::foreign::one(&it));
    if let Some(what) = what {
        crate::files::foreign::show(owner, frame, what, CMF_NORMAL | CMF_EXTENDEDVERBS, at, None, |_, _| false);
    }
}

/// Right-click (or the menu key) on a sidebar row. `at` is in sidebar client coordinates.
pub(crate) fn sidebar_menu(h: HWND, frame: HWND, n: Node, at: POINT) {
    let Some((dark, accent)) = fm_with_win(frame, |w| (w.dark, w.accent)) else { return };
    let mut pt = at;
    // SAFETY: h is our window.
    let _ = unsafe { ClientToScreen(h, &mut pt) };
    let is_tag = n.path.as_deref().is_some_and(|p| p.starts_with(tags::TAG_URI_PREFIX));
    let dir = n.path.clone().filter(|p| !is_tag && (linux::holds(p) || std::path::Path::new(p).is_dir()));
    let drive = dir.as_deref().is_some_and(|p| p.len() <= 3);
    let bin = n.path.as_deref().is_some_and(|p| p.to_ascii_uppercase().contains("645FF040"));
    let removable = drive && dir.as_deref().is_some_and(|d| n.removable || images::can_eject(d));
    let mut m = vec![
        FmMenuItem::action(1, "\u{E838}", "Open", "Enter", false, true),
        FmMenuItem::action(2, "\u{E8A0}", "Open in new tab", "", false, n.path.is_some()),
        FmMenuItem::action(3, "\u{E8A7}", "Open in new window", "", false, dir.is_some()),
    ];
    if n.has_children {
        m.push(if n.expanded {
            FmMenuItem::action(4, "\u{E70E}", "Collapse", "", false, true)
        } else {
            FmMenuItem::action(4, "\u{E70D}", "Expand", "", false, true)
        });
    }
    if let Some(d) = &dir {
        m.push(FmMenuItem::sep());
        if !drive {
            let pinned = crate::files::places::pins::is_pinned(&crate::files::places::pins::pinned_folders(), d);
            let (g, l) = if pinned { ("\u{E77A}", "Unpin from Quick access") } else { ("\u{E718}", "Pin to Quick access") };
            m.push(FmMenuItem::action(5, g, l, "", false, true));
        }
        m.push(FmMenuItem::action(6, "\u{E756}", "Open in Terminal", "", false, true));
        m.push(FmMenuItem::action(7, "\u{E8C8}", "Copy path", "", false, true));
    }
    if removable {
        m.push(FmMenuItem::action(8, "\u{F847}", "Eject", "", false, true));
    }
    if bin {
        m.push(FmMenuItem::action(9, "\u{E74D}", "Empty Recycle Bin", "", false, true));
    }
    if n.is_pc || n.is_network {
        m.push(FmMenuItem::sep());
        m.push(FmMenuItem::action(12, "\u{E8CE}", "Map network drive...", "", false, true));
        m.push(FmMenuItem::action(13, "\u{E8CD}", "Disconnect network drive...", "", false, true));
    }
    if !is_tag {
        m.push(FmMenuItem::sep());
        m.push(FmMenuItem::action(10, "\u{E946}", "Properties", "", false, true));
        m.push(FmMenuItem::action(11, "\u{E712}", "Show more options", "", false, true));
    }
    let anchor = RECT { left: pt.x, top: pt.y, right: pt.x + 1, bottom: pt.y + 1 };
    let Some(id) = show_animated_menu(frame, dark, accent, anchor, m) else { return };
    match id {
        1 => browse::navigate_node(frame, n.path, n.pidl, false),
        2 => browse::navigate_node(frame, n.path, n.pidl, true),
        3 => {
            crate::files::frames::open::fm_open(dir.as_deref(), false);
        }
        4 => sidebar::toggle_row(h, n.index),
        5 => {
            let d = dir.unwrap_or_default();
            let before = crate::files::places::pins::is_pinned(&crate::files::places::pins::pinned_folders(), &d);
            if !(before && crate::files::places::pins::invoke_verb(frame, &d, "unpinfromhome")) {
                crate::files::places::pins::invoke_verb(frame, &d, "pintohome");
            }
            sidebar::refresh_drives(h);
        }
        6 => {
            let d = dir.unwrap_or_default();
            fm_with_win(frame, |w| {
                if !w.term_on {
                    crate::files::nav::terminal::term_toggle(w);
                }
                if !w.term.0.is_null() {
                    crate::files::term::term_sync(w.term, &d);
                }
            });
        }
        7 => {
            let s = format!("\"{}\"", dir.unwrap_or_default());
            fm_with_win(frame, |w| {
                if crate::files::win::clip_set(w.h, &s) {
                    crate::files::win::fm_status(w, "Path copied", false);
                }
            });
        }
        8 => {
            let d = dir.unwrap_or_default();
            let ok = crate::files::places::pins::invoke_verb(frame, &d, "eject");
            fm_with_win(frame, |w| {
                let s = if ok { "Ejecting the drive..." } else { "This drive is busy — inspecting open handles..." };
                crate::files::win::fm_status(w, s, !ok);
            });
            if !ok && !d.is_empty() {
                let owner_raw = frame.0 as isize;
                let path_buf = std::path::PathBuf::from(d);
                std::thread::spawn(move || {
                    aether_shell_core::files::file_locks::show_locks_dialog(
                        HWND(owner_raw as *mut c_void),
                        &path_buf,
                    );
                });
            }
        }
        9 => {
            // Windows asks for confirmation itself.
            let _ = unsafe { windows::Win32::UI::Shell::SHEmptyRecycleBinW(Some(frame), None, 0) };
        }
        10 => {
            if let Some(what) = shell_item(n.path.as_deref(), n.pidl.as_deref()).and_then(|it| crate::files::foreign::one(&it)) {
                aether_shell_core::links::foreign_menu::verb(what, "properties");
            }
        }
        11 => classic_menu(h, frame, &n, pt),
        12 | 13 => network_drive_dialog(frame, id == 12),
        _ => {}
    }
}

/// Windows' own dialogs for connecting and disconnecting network drives.
pub(crate) fn network_drive_dialog(frame: HWND, connect: bool) {
    #[link(name = "mpr")]
    extern "system" {
        fn WNetConnectionDialog(h: *mut c_void, kind: u32) -> u32;
        fn WNetDisconnectDialog(h: *mut c_void, kind: u32) -> u32;
    }
    const RESOURCETYPE_DISK: u32 = 1;
    let owner = frame.0 as isize;
    // On its own thread: the dialog is modal and the window must keep painting meanwhile.
    std::thread::spawn(move || {
        let h = owner as *mut c_void;
        // SAFETY: the owner is our window; both dialogs return a status code.
        unsafe {
            if connect {
                WNetConnectionDialog(h, RESOURCETYPE_DISK);
            } else {
                WNetDisconnectDialog(h, RESOURCETYPE_DISK);
            }
            // New drives arrive as a device change; ask for a refresh as well in case none is sent.
            let _ = PostMessageW(Some(HWND(h)), 0x0219, WPARAM(0), LPARAM(0));
        }
    });
}
