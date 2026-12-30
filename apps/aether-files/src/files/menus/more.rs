//! "More" on the toolbar, and what is there instead for the Recycle Bin.

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{Interface, PCWSTR};

use crate::files::commands::{copy_path, select_all};
use crate::files::menus::popup::screen_pt;
use crate::files::nav::terminal::term_toggle;
use crate::files::state::FmWin;
use crate::files::win::{cur_path, fm_active, fm_current_view, fm_status, in_recycle_bin, selected_paths};
use crate::wide::{pcw, to_wide_z};

/// "Open in Terminal": launches the user's configured default terminal in the active folder.
pub(crate) fn open_external_terminal(w: &mut FmWin) {
    let dir = cur_path(w);
    if !crate::terminal_shell::open_external(Some(w.h), &dir) {
        fm_status(w, "The terminal could not be opened", true);
    }
}

fn folder_options(w: &mut FmWin) {
    let open = to_wide_z("open");
    let exe = to_wide_z("rundll32.exe");
    let args = to_wide_z("shell32.dll,Options_RunDLL 0");
    unsafe {
        let _ = ShellExecuteW(Some(w.h), pcw(&open), pcw(&exe), pcw(&args), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

fn ext_of(p: &str) -> String {
    std::path::Path::new(p).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

const IMAGE_EXTS: [&str; 9] = ["jpg", "jpeg", "png", "bmp", "gif", "tif", "tiff", "jfif", "webp"];

/// Undo (Ctrl+Z): undo tracked File Explorer actions (Delete via Recycle Bin, Move, Copy, Rename, New)
/// first, or fall back to DefView's built-in "Undo" command (SFVIDM_EDIT_UNDO).
pub(crate) fn undo(w: &mut FmWin) {
    use windows::Win32::System::Ole::IOleWindow;
    if crate::files::ops::undo::undo_tracked(w) {
        return;
    }
    let Some(sv) = fm_active(w).and_then(|t| fm_current_view(t)) else { return };
    let Ok(h) = sv.cast::<IOleWindow>().and_then(|o| unsafe { o.GetWindow() }) else { return };
    // SAFETY: h is a DefView window owned by this process.
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::SendMessageW(
            h,
            windows::Win32::UI::WindowsAndMessaging::WM_COMMAND,
            Some(WPARAM(0x701B)),
            Some(LPARAM(0)),
        );
    }
}

/// Pack what is selected into a ZIP file beside it.
fn compress_zip(w: &mut FmWin) {
    let paths: Vec<std::path::PathBuf> = selected_paths(w).into_iter().map(Into::into).collect();
    if paths.is_empty() {
        fm_status(w, "Select files or folders in a normal folder first", true);
        return;
    }
    let frame = w.h.0 as isize;
    crate::files::archive::compress(crate::files::archive::Kind::Zip, paths, move |t, bad| crate::files::status::post_note(frame, t, bad));
}

fn recycle_items(has_sel: bool) -> Vec<crate::files::menus::popup::FmMenuItem> {
    use crate::files::menus::popup::FmMenuItem;
    vec![
        FmMenuItem::action(60, "\u{E7A7}", "Restore the selected items", "", false, has_sel),
        FmMenuItem::action(61, "\u{E777}", "Restore all items", "", false, true),
        FmMenuItem::sep(),
        FmMenuItem::action(62, "\u{E74D}", "Empty Recycle Bin", "", false, true),
        FmMenuItem::action(63, "\u{E946}", "Recycle Bin properties", "", false, true),
    ]
}

/// Run a Recycle Bin command (ids 60..=63). Returns false for other ids.
fn recycle_cmd(w: &mut FmWin, id: i64) -> bool {
    use crate::wide::to_wide;
    match id {
        60 => crate::files::commands::fm_run_verb(w, false, &to_wide("undelete")),
        61 => {
            crate::files::view::options::select_all(w, false);
            crate::files::commands::fm_run_verb(w, false, &to_wide("undelete"));
        }
        62 => {
            crate::files::ops::undo::mark_shell_op();
            // SAFETY: w.h is our window; null root = every drive. Windows shows its own confirmation and progress.
            let _ = unsafe { windows::Win32::UI::Shell::SHEmptyRecycleBinW(Some(w.h), PCWSTR::null(), 0) };
            crate::files::nav::refresh::fm_nav_refresh(w);
        }
        63 => crate::files::commands::fm_run_verb(w, true, &to_wide("properties")),
        _ => return false,
    }
    true
}

/// Toolbar "Restore" dropdown shown in place of "New" inside the Recycle Bin.
pub(crate) fn recycle_menu(w: &mut FmWin, anchor: RECT) {
    let items = recycle_items(w.has_sel);
    let pt0 = screen_pt(w.h, anchor.left, anchor.top);
    let pt1 = screen_pt(w.h, anchor.right, anchor.bottom);
    if let Some(id) = crate::files::menus::popup::show_animated_menu(
        w.h,
        w.dark,
        w.accent,
        RECT { left: pt0.x, top: pt0.y, right: pt1.x, bottom: pt1.y },
        items,
    ) {
        recycle_cmd(w, id as i64);
    }
}

/// The guide has a window of its own: it opens once this window is free again.
pub(crate) fn ask_guide(h: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_HELP};
    // SAFETY: posts to a window of this process; without the data of F1 it is only a wish for help.
    let _ = unsafe { PostMessageW(Some(h), WM_HELP, WPARAM(0), LPARAM(0)) };
}

pub(crate) fn more_menu(w: &mut FmWin, anchor: RECT) {
    use crate::files::menus::popup::{FmMenuItem, show_animated_menu};
    let has_sel = w.has_sel;
    let fs = !cur_path(w).is_empty();
    let sel = if has_sel { selected_paths(w) } else { Vec::new() };
    let all_ext = |set: &[&str]| !sel.is_empty() && sel.iter().all(|p| set.contains(&ext_of(p).as_str()));
    let zips = all_ext(&["zip"]);
    let images = all_ext(&IMAGE_EXTS);

    let mut items = if in_recycle_bin(w) {
        let mut v = recycle_items(has_sel);
        v.push(FmMenuItem::sep());
        v
    } else {
        Vec::new()
    };
    items.extend([
        FmMenuItem::action(20, "\u{E7A7}", "Undo", "Ctrl+Z", false, true),
        FmMenuItem::sep(),
        FmMenuItem::action(21, "\u{E72D}", "Share", "", false, has_sel),
        FmMenuItem::action(22, "\u{F012}", "Compress to ZIP file", "", false, fs && !sel.is_empty()),
        FmMenuItem::action(23, "\u{E8DE}", "Extract all...", "", false, zips && sel.len() == 1),
    ]);
    if images {
        items.push(FmMenuItem::action(24, "\u{EB9F}", "Set as desktop background", "", false, sel.len() == 1));
        items.push(FmMenuItem::action(25, "\u{E7AD}", "Rotate right", "", false, true));
        items.push(FmMenuItem::action(26, "\u{E7A7}", "Rotate left", "", false, true));
    }
    items.extend([
        FmMenuItem::sep(),
        FmMenuItem::action(1, "\u{E718}", "Pin / unpin from Quick access", "Ctrl+B", false, true),
        FmMenuItem::action(47, "\u{E8FD}", "Flat view (all subfolders)", "Ctrl+Shift+F", false, fs),
        FmMenuItem::action(48, "\u{E89F}", "Split view", "Ctrl+Shift+S", crate::files::win::visible_pair(w).is_some(), true),
        FmMenuItem::action(49, "\u{E8C8}", "Duplicate here", "Ctrl+Shift+D", false, fs && has_sel),
        FmMenuItem::action(50, "\u{E740}", "Full screen", "F11", w.ops.full.is_some(), true),
        FmMenuItem::action(59, "\u{E897}", "Help", "F1", false, true),
        FmMenuItem::sep(),
        FmMenuItem::action(2, "\u{E8B3}", "Select all", "Ctrl+A", false, true),
        FmMenuItem::action(3, "\u{E8E6}", "Select none", "", false, has_sel),
        FmMenuItem::action(4, "\u{E8AB}", "Invert selection", "", false, true),
        FmMenuItem::sep(),
        FmMenuItem::action(5, "\u{E8C8}", "Copy path", "Ctrl+Shift+C", false, true),
        FmMenuItem::action(6, "\u{E756}", "Open in Terminal", "", false, fs),
        FmMenuItem::action(7, "\u{E756}", "Terminal panel", "F4", w.term_on, true),
        FmMenuItem::action(51, "\u{E8EC}", "Top toolbar Tags button", "", w.tags_bar, true),
        FmMenuItem::sep(),
        FmMenuItem::action(10, "\u{E946}", "Properties", "Alt+Enter", false, true),
        FmMenuItem::action(12, "\u{E8CE}", "Map network drive...", "", false, true),
        FmMenuItem::action(13, "\u{E8CD}", "Disconnect network drive...", "", false, true),
        FmMenuItem::action(11, "\u{E713}", "Options", "", false, true),
    ]);

    let pt0 = screen_pt(w.h, anchor.left, anchor.top);
    let pt1 = screen_pt(w.h, anchor.right, anchor.bottom);
    let Some(id) = show_animated_menu(
        w.h,
        w.dark,
        w.accent,
        RECT { left: pt0.x, top: pt0.y, right: pt1.x, bottom: pt1.y },
        items,
    ) else {
        return;
    };
    match id {
        1 => crate::files::places::pins::toggle_pin(w),
        47 => crate::files::flat::start(w),
        48 => crate::files::nav::split::toggle(w),
        49 => crate::files::ops::create::duplicate(w),
        50 => crate::files::view::options::toggle_fullscreen(w),
        59 => ask_guide(w.h),
        51 => {
            w.tags_bar = !w.tags_bar;
            let st = crate::ini::IniStore::new();
            let _ = st.set("files", "tags_bar", if w.tags_bar { "1" } else { "0" });
            let _ = unsafe { windows::Win32::Graphics::Gdi::InvalidateRect(Some(w.h), None, false) };
        }
        2 => select_all(w, 0),
        3 => select_all(w, 1),
        4 => select_all(w, 2),
        5 => copy_path(w),
        6 => open_external_terminal(w),
        7 => term_toggle(w),
        10 => {
            let bg = !w.has_sel;
            crate::files::commands::fm_run_verb(w, bg, &crate::wide::to_wide("properties"));
        }
        11 => folder_options(w),
        12 | 13 => crate::files::menus::place::network_drive_dialog(w.h, id == 12),
        60..=63 => {
            recycle_cmd(w, id as i64);
        }
        20 => undo(w),
        21 => crate::files::commands::fm_run_verb(w, false, &crate::wide::to_wide("Windows.ModernShare")),
        22 => compress_zip(w),
        23 => {
            let frame = w.h.0 as isize;
            if let Some(p) = selected_paths(w).into_iter().next() {
                crate::files::archive::extract(p.into(), move |t, bad| crate::files::status::post_note(frame, t, bad));
            }
        }
        24 => crate::files::commands::fm_run_verb(w, false, &crate::wide::to_wide("setdesktopwallpaper")),
        25 => crate::files::commands::fm_run_verb(w, false, &crate::wide::to_wide("Windows.rotateright")),
        26 => crate::files::commands::fm_run_verb(w, false, &crate::wide::to_wide("Windows.rotateleft")),
        _ => {}
    }
}
