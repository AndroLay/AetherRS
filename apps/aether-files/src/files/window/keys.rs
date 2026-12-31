//! Keys, the buttons at the side of the mouse, and the wheel.

use windows::Win32::Foundation::{HWND, LPARAM, S_OK, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, SetFocus, VK_CONTROL, VK_ESCAPE, VK_MENU, VK_RETURN, VK_SHIFT,
};
use windows::Win32::UI::Shell::IInputObject;
use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, IsChild, MSG, PostMessageW, SendMessageW, WM_KEYDOWN, WM_SYSKEYDOWN};
use windows::core::Interface;

use aether_core::walk;

use crate::files::commands::fm_run_verb;
use crate::files::layout::fm_focus_view;
use crate::files::nav::browse::{fm_hist_go, fm_nav_up, fm_navigate_to};
use crate::files::nav::refresh::{fm_nav_refresh, fm_refresh_chrome};
use crate::files::nav::tabs::{fm_activate_tab, fm_close_tab, fm_new_tab};
use crate::files::search::start::{fm_search_cancel, fm_search_start};
use crate::files::state::{FmTab, FmWin};
use crate::files::win::{fm_active, fm_current_view, fm_win_rc, fm_window_text};
use crate::files::frames::open::fm_new_window;
use crate::fm_logic::{
    w12_fm_accel, w12_tabs_cycle, W12FA_BACK, W12FA_CLOSE_TAB, W12FA_FOCUS_ADDRESS, W12FA_FOCUS_SEARCH, W12FA_FORWARD,
    W12FA_NEW_FOLDER, W12FA_NEW_TAB, W12FA_NEW_WINDOW, W12FA_NEXT_TAB, W12FA_NONE, W12FA_PREV_TAB, W12FA_REFRESH,
    W12FA_TAB_N, W12FA_UP,
};
use crate::wide::from_wide;

/// Run one accelerator action on window w.
pub(crate) fn fm_command(w: &mut FmWin, cmd: i32, tab_n: i32) {
    match cmd {
        W12FA_BACK => fm_hist_go(w, -1),
        W12FA_FORWARD => fm_hist_go(w, 1),
        W12FA_NEW_TAB => fm_new_tab(w),
        W12FA_CLOSE_TAB => {
            let active = w.tabs.active;
            fm_close_tab(w, active);
        }
        W12FA_NEXT_TAB | W12FA_PREV_TAB => {
            let dir = if cmd == W12FA_NEXT_TAB { 1 } else { -1 };
            w12_tabs_cycle(&mut w.tabs, dir);
            fm_activate_tab(w);
        }
        W12FA_TAB_N => {
            let n = w.tabs.n;
            let target = if tab_n < 0 { n - 1 } else { tab_n };
            if target >= 0 && target < n && target != w.tabs.active {
                w.tabs.active = target;
                fm_activate_tab(w);
            }
        }
        W12FA_NEW_FOLDER => crate::files::ops::create::new_folder(w),
        W12FA_UP => fm_nav_up(w),
        W12FA_REFRESH => fm_nav_refresh(w),
        W12FA_FOCUS_ADDRESS => {
            // The address box enters typing mode (EDIT shown over the breadcrumb, text selected).
            crate::files::chrome::addr_edit(w, true);
        }
        W12FA_FOCUS_SEARCH => {
            // SAFETY: w.search is the edit created in WM_CREATE; called from the UI thread.
            unsafe {
                let _ = SetFocus(Some(w.search));
            }
        }
        W12FA_NEW_WINDOW => fm_new_window(w),
        _ => {}
    }
}

/// Forward the message to the active view's IInputObject.
/// Returns true only when TranslateAcceleratorIO answers S_OK (S_FALSE counts as not handled).
fn fm_translate_view(t: &FmTab, msg: &MSG) -> bool {
    let sv = match fm_current_view(t) {
        Some(sv) => sv,
        None => return false,
    };
    let io: IInputObject = match sv.cast::<IInputObject>() {
        Ok(io) => io,
        Err(_) => return false,
    };
    // SAFETY: io lives for the call; TranslateAcceleratorIO only reads msg.
    let hr = unsafe { (io.vtable().TranslateAcceleratorIO)(io.as_raw(), msg as *const MSG) };
    hr == S_OK
}

/// Window of class EDIT (text box).
fn is_edit_class(h: HWND) -> bool {
    let mut buf = [0u16; 16];
    // SAFETY: local buf; GetClassNameW writes at most buf.len() units.
    let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameW(h, &mut buf) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())]).eq_ignore_ascii_case("Edit")
}

/// Key vk is down (high bit of GetKeyState).
fn key_down(vk: u16) -> bool {
    // SAFETY: GetKeyState is safe to call from the UI thread.
    unsafe { GetKeyState(vk as i32) < 0 }
}

/// F6: the places at the left, the bar, the details, the bar of a dialog, and the files again.
fn fm_next_part(w: &mut FmWin, from: HWND) {
    let parts = [w.sidebar, w.h, w.details_pane, crate::files::picker::bar()];
    // SAFETY: plain window questions.
    let inside = |p: HWND| !p.0.is_null() && (p == from || p != w.h && unsafe { IsChild(p, from) }.as_bool());
    // The frame also has the keyboard when nothing else took it.
    let at = parts.iter().position(|&p| inside(p) && (p != w.h || walk::walking(p)));
    if let Some(i) = at {
        walk::leave(parts[i]);
    }
    for (i, &part) in parts.iter().enumerate().skip(at.map_or(0, |i| i + 1)) {
        match i {
            0 if w.side_px > 0 => crate::files::places::sidebar::focus(part),
            3 if !part.0.is_null() => crate::files::picker::focus(),
            1 | 2 if i == 1 || w.det_px > 0 => {
                // SAFETY: windows of this thread.
                let _ = unsafe { SetFocus(Some(part)) };
                walk::start(part);
            }
            _ => continue,
        }
        return;
    }
    if let Some(t) = fm_active(w) {
        fm_focus_view(t);
    }
}

/// Keys while the frame is on a button. `Some(false)`: the window that has the button answers.
fn fm_walk_key(w: &mut FmWin, msg: &MSG, vk: u32, (ctrl, shift, alt): (bool, bool, bool)) -> Option<bool> {
    let h = msg.hwnd;
    let plain = !ctrl && !shift && !alt;
    let bar = crate::files::picker::bar();
    // SAFETY: a plain window question.
    if !bar.0.is_null() && (h == bar || unsafe { IsChild(bar, h) }.as_bool()) {
        let ours = vk == 0x09 && !ctrl && !alt || walk::walking(bar) && plain && matches!(vk, 0x0D | 0x20 | 0x25..=0x28 | 0x5D);
        return ours.then_some(false);
    }
    if crate::files::search::results::is_page(h) {
        let ours = vk == 0x09 && !ctrl && !alt || walk::walking(h) && plain && vk == 0x20;
        return ours.then_some(false);
    }
    if h != w.h && h != w.details_pane {
        return None;
    }
    if !walk::walking(h) {
        // Nothing here has the keyboard, so the arrows are meant for the files.
        if plain && matches!(vk, 0x21..=0x28) {
            fm_focus_view(fm_active(w)?);
            // SAFETY: the same key once more, for a window of this thread.
            unsafe {
                let to = GetFocus();
                if to != h && !to.0.is_null() {
                    let _ = PostMessageW(Some(to), msg.message, msg.wParam, msg.lParam);
                }
            }
            return Some(true);
        }
        return None;
    }
    let dir = match vk {
        0x25 | 0x26 => -1,
        0x27 | 0x28 => 1,
        _ => 0,
    };
    match vk {
        _ if dir != 0 && plain && walk::here(h) == Some(crate::files::bar_items::ZOOM) => {
            let up = matches!(vk, 0x26 | 0x27);
            crate::files::nav::refresh::zoom_step(w, up);
        }
        _ if dir != 0 && plain => walk::step(h, dir),
        0x1B if plain => {
            walk::leave(h);
            if let Some(t) = fm_active(w) {
                fm_focus_view(t);
            }
        }
        0x09 if !ctrl && !alt => return Some(false),
        0x0D | 0x20 | 0x5D if plain => return Some(false),
        // Delete and F2 would act on files that do not have the keyboard.
        0x2E | 0x71 => {}
        _ => return None,
    }
    Some(true)
}

/// The keys Windows' list would answer itself, while the results of a search cover it.
fn fm_found_key(w: &mut FmWin, vk: u32, held: (bool, bool, bool)) -> bool {
    let verb = match (vk, held) {
        (0x43, (true, false, false)) => "copy",
        (0x58, (true, false, false)) => "cut",
        (0x71, (false, false, false)) => "rename",
        (0x0D, (false, false, true)) => "properties",
        _ => return false,
    };
    fm_run_verb(w, false, &crate::wide::to_wide_z(verb));
    true
}

/// Shortcuts and the address box are intercepted before DispatchMessage.
/// Returns true when the message is handled, so it needs no translation or dispatch.
pub(crate) fn fm_handle_key(msg: &MSG) -> bool {
    if msg.message != WM_KEYDOWN && msg.message != WM_SYSKEYDOWN {
        return false;
    }
    // SAFETY: GetAncestor only reads the HWND of the message being processed.
    let root = unsafe { GetAncestor(msg.hwnd, GA_ROOT) };
    let Some(rc) = fm_win_rc(root) else {
        return false;
    };
    let Ok(mut guard) = rc.try_borrow_mut() else {
        return false;
    };
    let w = &mut *guard;
    let vk = msg.wParam.0 as u32;
    let in_addr = msg.hwnd == w.addr;
    let in_search = msg.hwnd == w.search;
    let in_edit = in_addr || in_search;
    // Other text boxes (in-place rename in the view, dialogs): file shortcuts do not apply.
    let in_text = in_edit || is_edit_class(msg.hwnd);
    let (ctrl, shift, alt) = (key_down(VK_CONTROL.0), key_down(VK_SHIFT.0), key_down(VK_MENU.0));
    let plain = !ctrl && !shift && !alt;

    // Terminal panel: every key goes to the shell, except Ctrl+Shift+` (hide), Ctrl+` (switch focus),
    // Alt+F4 (close the window).
    if !w.term.0.is_null() && msg.hwnd == w.term {
        if vk == 0xC0 && ctrl && shift && !alt {
            crate::files::nav::terminal::term_toggle(w);
            return true;
        }
        if vk == 0xC0 && ctrl && !alt {
            crate::files::nav::terminal::term_focus_toggle(w);
            return true;
        }
        if vk == 0x73 && alt {
            // SAFETY: posts a close command to this process's frame window.
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(w.h),
                    windows::Win32::UI::WindowsAndMessaging::WM_SYSCOMMAND,
                    WPARAM(windows::Win32::UI::WindowsAndMessaging::SC_CLOSE as usize),
                    LPARAM(0),
                );
            }
            return true;
        }
        return false;
    }
    if vk == 0x75 && plain {
        fm_next_part(w, msg.hwnd);
        return true;
    }
    if let Some(used) = fm_walk_key(w, msg, vk, (ctrl, shift, alt)) {
        return used;
    }
    // The sidebar keeps its own keys, and commands that act on the selected files (Delete, F2, ...) must not run while
    // it has the focus.
    let in_side = !w.sidebar.0.is_null() && msg.hwnd == w.sidebar;
    if in_side && plain && (crate::files::places::sidebar::wants_key(vk) || matches!(vk, 0x2E | 0x71)) {
        return !crate::files::places::sidebar::wants_key(vk);
    }
    let found = crate::files::asks::found(w.h).is_some();
    if found && !in_text && fm_found_key(w, vk, (ctrl, shift, alt)) {
        return true;
    }
    // A page that covers the Windows list has keys of its own. The list behind it would use them for what is selected
    // there, which nobody sees.
    let own_page = crate::files::search::results::is_page(msg.hwnd) || crate::files::places::this_pc::is_page(msg.hwnd);
    if own_page && plain && (matches!(vk, 0x0D | 0x23..=0x28 | 0x5D) || found && vk == VK_ESCAPE.0 as u32) {
        return false;
    }
    // Explorer shortcuts take precedence: F3 search, F4 address bar, Ctrl+D delete, Ctrl+Shift+1..8 layouts,
    // Backspace back. Conflicting Dolphin features moved: terminal Ctrl+Shift+` (Ctrl+` opens it too),
    // split view Ctrl+Shift+S, duplicate Ctrl+Shift+D, rating Alt+0..5.
    if vk == 0xC0 && ctrl && shift && !alt {
        crate::files::nav::terminal::term_toggle(w);
        return true;
    }
    // F4 toggles the terminal panel (Dolphin-style); Ctrl+L / Alt+D focus the address bar.
    if vk == 0x73 && plain && !in_text {
        crate::files::nav::terminal::term_toggle(w);
        return true;
    }
    if ((vk == 'L' as u32 && ctrl && !shift && !alt) || (vk == 'D' as u32 && alt && !ctrl && !shift)) && !in_text {
        crate::files::chrome::addr_edit(w, true);
        return true;
    }
    // Ctrl+R refreshes the active folder (matching F5).
    if vk == 'R' as u32 && ctrl && !shift && !alt && !in_text {
        fm_nav_refresh(w);
        return true;
    }
    // Ctrl+V routes through fm_run_verb("paste") so aethercopy.exe shows a live progress dialog
    // instead of silent shell paste (falls back to shell paste if clipboard has no files).
    if vk == 'V' as u32 && ctrl && !shift && !alt && !in_text {
        let verb = crate::wide::to_wide_z("paste");
        fm_run_verb(w, true, &verb);
        return true;
    }
    if vk == 0x7A && plain {
        crate::files::view::options::toggle_fullscreen(w);
        return true;
    }
    if vk == 0xC0 && ctrl && !alt && !shift {
        crate::files::nav::terminal::term_focus_toggle(w);
        return true;
    }
    // Dolphin features: Ctrl+Shift+S split view, Shift+F5/F6 copy/move to the other pane, Ctrl+I filter.
    if vk == 'S' as u32 && ctrl && shift && !alt && !in_text {
        crate::files::nav::split::toggle(w);
        return true;
    }
    if (vk == 0x74 || vk == 0x75) && shift && !ctrl && !alt && !in_text {
        crate::files::ops::transfer::transfer(w, vk == 0x75);
        return true;
    }
    // Ctrl+Shift+D duplicate (Dolphin), F2 with several items = batch rename.
    if vk == 'D' as u32 && ctrl && shift && !alt && !in_text {
        crate::files::ops::create::duplicate(w);
        return true;
    }
    // Ctrl+B pin to Quick access (Places), Ctrl+Shift+Space check box selection mode.
    // Tab = switch pane in split view; Ctrl+H / Alt+. = hidden files (Dolphin).
    if vk == 0x09 && plain && !in_text && crate::files::nav::split::switch_pane(w) {
        return true;
    }
    if ((vk == 'H' as u32 && ctrl && !shift && !alt) || (vk == 0xBE && alt && !ctrl && !shift)) && !in_text {
        crate::files::view::options::toggle_hidden(w);
        return true;
    }
    // Rating Alt+0..5, tags Ctrl+Shift+K, flat view Ctrl+Shift+F, service menu Ctrl+Shift+L.
    if alt && !ctrl && !shift && !in_text && (0x30..=0x35).contains(&vk) {
        crate::files::ops::rating::set_rating(w, vk - 0x30);
        return true;
    }
    if vk == 'K' as u32 && ctrl && shift && !alt && !in_text {
        crate::files::ops::rating::tags_begin(w);
        return true;
    }
    if vk == 'F' as u32 && ctrl && shift && !alt && !in_text {
        crate::files::search::flat::start(w);
        return true;
    }
    if vk == 'L' as u32 && ctrl && shift && !alt && !in_text {
        crate::files::services::menu_at_cursor(w);
        return true;
    }
    // Esc in a result view (flat view / search): back to the folder.
    if vk == 0x70 && plain {
        crate::files::menus::more::ask_guide(w.h);
        return true;
    }
    if vk == VK_ESCAPE.0 as u32 && plain && w.tab_drag.is_some() {
        crate::files::nav::tabs::fm_cancel_tab_drag(w);
        let _ = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture() };
        return true;
    }
    if vk == VK_ESCAPE.0 as u32 && plain && !in_text && crate::files::picker::cancel() {
        return true;
    }
    if vk == VK_ESCAPE.0 as u32 && plain && !in_text && crate::files::archive::stop() {
        return true;
    }
    if vk == VK_ESCAPE.0 as u32 && plain && !in_text {
        if fm_active(w).is_some_and(|t| t.filter.flat.load(std::sync::atomic::Ordering::Relaxed)) {
            fm_search_cancel(w);
            return true;
        }
    }
    if vk == 'B' as u32 && ctrl && !shift && !alt && !in_text {
        crate::files::places::pins::toggle_pin(w);
        return true;
    }
    if vk == 0x20 && ctrl && shift && !alt && !in_text {
        crate::files::view::options::toggle_checks(w);
        return true;
    }
    // Del / Shift+Del outside Recycle Bin goes through tracked IFileOperation so Ctrl+Z restores cleanly.
    if vk == 0x2E && !ctrl && !alt && !in_text && !crate::files::win::in_recycle_bin(w) {
        crate::files::ops::delete::delete_selection(w, shift);
        return true;
    }
    // Single-item F2 inline rename inside DefView is handled by DefView directly.
    if vk == 0x71 && plain && !in_text && w.n_sel <= 1 {
        crate::files::ops::undo::mark_shell_op();
    }
    if vk == 'Z' as u32 && ctrl && !shift && !alt && !in_text {
        // Undo the last file operation (copy, move, rename, delete, new) like Explorer.
        crate::files::menus::more::undo(w);
        return true;
    }
    if vk == 'A' as u32 && ctrl && !alt && !in_text {
        crate::files::view::options::select_all(w, shift);
        return true;
    }
    if vk == 0x71 && plain && !in_text && crate::files::ops::rename::rename_begin(w) {
        return true;
    }
    if vk == 'I' as u32 && ctrl && !shift && !alt {
        // SAFETY: search box owned by this window.
        unsafe {
            let _ = SetFocus(Some(w.search));
        }
        return true;
    }
    // Alt+P preview pane, Alt+Shift+P details pane (as in Explorer).
    if vk == 'P' as u32 && alt && !ctrl {
        crate::files::nav::refresh::pane_toggle(w, shift);
        return true;
    }
    // Ctrl+Shift+T: reopen a closed tab (like a browser).
    if vk == 'T' as u32 && ctrl && shift && !alt {
        crate::files::nav::tabs::fm_reopen_closed_tab(w);
        return true;
    }
    // Ctrl+Shift+C: copy the path (Explorer "Copy as path").
    if vk == 'C' as u32 && ctrl && shift && !alt && !in_edit {
        crate::files::commands::copy_path(w);
        return true;
    }

    if in_addr && vk == VK_RETURN.0 as u32 && crate::files::ops::rename::rename_pending(w) {
        let text = fm_window_text(w.addr);
        crate::files::ops::rename::rename_apply(w, &text);
        fm_refresh_chrome(w);
        if let Some(t) = fm_active(w) {
            fm_focus_view(t);
        }
        return true;
    }
    if in_addr && vk == VK_RETURN.0 as u32 {
        let text = fm_window_text(w.addr);
        // Location first; if it is not a location, run it as a command (cmd, alacritty, ...) like Explorer.
        if fm_navigate_to(w, &text, false) || crate::files::nav::browse::fm_address_run(w, &text) {
            if let Some(t) = fm_active(w) {
                fm_focus_view(t);
            }
        }
        return true;
    }
    if in_addr && vk == VK_ESCAPE.0 as u32 {
        crate::files::ops::rename::rename_cancel(w);
        fm_refresh_chrome(w);
        if let Some(t) = fm_active(w) {
            fm_focus_view(t);
        }
        return true;
    }
    if in_search && vk == VK_RETURN.0 as u32 {
        let text = fm_window_text(w.search);
        if text.is_empty() {
            fm_search_cancel(w);
        } else {
            fm_search_start(w, &text);
        }
        return true;
    }
    if in_search && vk == VK_ESCAPE.0 as u32 {
        fm_search_cancel(w);
        return true;
    }
    let mut tab_n: i32 = -1;
    let cmd = w12_fm_accel(
        vk,
        key_down(VK_CONTROL.0),
        key_down(VK_SHIFT.0),
        key_down(VK_MENU.0),
        // Any text box (address, search, in-place rename): Backspace edits text instead of going Back.
        in_text,
        Some(&mut tab_n),
    );
    if cmd != W12FA_NONE {
        fm_command(w, cmd, tab_n);
        return true;
    }
    if in_edit {
        return false;
    }
    if in_side || found {
        return false;
    }
    if vk == VK_RETURN.0 as u32 && !key_down(VK_CONTROL.0) && !key_down(VK_SHIFT.0) && !key_down(VK_MENU.0) && !in_text {
        let frame_h = w.h;
        drop(guard);
        if crate::files::menus::list::try_activate_selected_file(frame_h, false) {
            return true;
        }
        return false;
    }
    match fm_active(w) {
        Some(t) => fm_translate_view(t, msg),
        None => false,
    }
}

/// Mouse side buttons (XBUTTON1 = Back, XBUTTON2 = Forward) anywhere in the window, like Explorer.
/// Handled in the message pump because the messages go to child windows (DefView, navigation tree) that do not forward them.
pub(crate) fn fm_handle_xbutton(msg: &MSG) -> bool {
    const WM_XBUTTONDOWN: u32 = 0x020B;
    const WM_XBUTTONUP: u32 = 0x020C;
    const WM_XBUTTONDBLCLK: u32 = 0x020D;
    const WM_NCXBUTTONDOWN: u32 = 0x00AB;
    const WM_NCXBUTTONUP: u32 = 0x00AC;
    const WM_NCXBUTTONDBLCLK: u32 = 0x00AD;
    let m = msg.message;
    if !matches!(m, WM_XBUTTONDOWN | WM_XBUTTONUP | WM_XBUTTONDBLCLK | WM_NCXBUTTONDOWN | WM_NCXBUTTONUP | WM_NCXBUTTONDBLCLK) {
        return false;
    }
    // SAFETY: GetAncestor only reads the HWND of the message being processed.
    let root = unsafe { GetAncestor(msg.hwnd, GA_ROOT) };
    let Some(rc) = fm_win_rc(root) else {
        return false;
    };
    let Ok(mut guard) = rc.try_borrow_mut() else {
        return false;
    };
    let w = &mut *guard;
    if m == WM_XBUTTONUP || m == WM_NCXBUTTONUP {
        match (msg.wParam.0 >> 16) & 0xFFFF {
            1 => crate::files::nav::browse::fm_hist_go(w, -1),
            2 => crate::files::nav::browse::fm_hist_go(w, 1),
            _ => return false,
        }
    }
    true
}

/// Intercept file double-clicks inside `IExplorerBrowser`'s `SHELLDLL_DefView` / `DirectUIHWND`
/// at the message-pump level. On Windows 11, `DirectUIHWND` (`UIItemsView`) often detects double-clicks
/// from two consecutive `WM_LBUTTONDOWN` events (without `CS_DBLCLKS` / `WM_LBUTTONDBLCLK`) and invokes
/// `ShellExecute` directly — which triggers broken `OpenWith.exe -Embedding` when a file type has
/// multiple `OpenWithProgids` and no `UserChoice` (e.g. `.csv` with Excel + editors). Catching both
/// `WM_LBUTTONDBLCLK` and a rapid second `WM_LBUTTONDOWN` routes all file opens through `openwith::activate_file`
/// and swallows the paired `WM_LBUTTONUP` so `DirectUIHWND` never double-launches.
pub(crate) fn fm_handle_item_dblclk(msg: &MSG) -> bool {
    use std::cell::Cell;
    use windows::Win32::System::SystemInformation::GetTickCount64;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, GetDoubleClickTime};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXDOUBLECLK, SM_CXDRAG, SM_CYDOUBLECLK, SM_CYDRAG, WM_LBUTTONDBLCLK,
        WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    };

    thread_local! {
        static LAST_CLICK: Cell<(isize, i32, i32, u64)> = const { Cell::new((0, 0, 0, 0)) };
        static SWALLOW_UP: Cell<(isize, u64)> = const { Cell::new((0, 0)) };
    }

    let m = msg.message;
    if m == WM_MOUSEMOVE {
        // Cancel any pending double-click candidate as soon as the user starts a drag/marquee selection.
        let (prev_h, prev_x, prev_y, _) = LAST_CLICK.get();
        if prev_h != 0 {
            let drag_x = unsafe { GetSystemMetrics(SM_CXDRAG) }.max(4);
            let drag_y = unsafe { GetSystemMetrics(SM_CYDRAG) }.max(4);
            if (msg.pt.x - prev_x).abs() > drag_x || (msg.pt.y - prev_y).abs() > drag_y {
                LAST_CLICK.set((0, 0, 0, 0));
            }
        }
        return false;
    }
    if !matches!(m, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_LBUTTONUP) {
        return false;
    }
    let hwnd_raw = msg.hwnd.0 as isize;
    let now = unsafe { GetTickCount64() };

    if m == WM_LBUTTONUP {
        let (sw_h, sw_t) = SWALLOW_UP.get();
        if sw_h == hwnd_raw && now.saturating_sub(sw_t) <= 600 {
            SWALLOW_UP.set((0, 0));
            return true;
        }
        return false;
    }

    // Never intercept while a window holds mouse capture (active drag/marquee/scrollbar).
    if !unsafe { GetCapture() }.0.is_null() {
        LAST_CLICK.set((0, 0, 0, 0));
        return false;
    }

    let root = unsafe { GetAncestor(msg.hwnd, GA_ROOT) };
    if fm_win_rc(root).is_none() || !crate::files::menus::list::is_in_shell_item_view(msg.hwnd, root) {
        LAST_CLICK.set((0, 0, 0, 0));
        return false;
    }
    if key_down(VK_CONTROL.0) || key_down(VK_SHIFT.0) || key_down(VK_MENU.0) {
        LAST_CLICK.set((0, 0, 0, 0));
        return false;
    }

    let pt = msg.pt;
    let dbl_ms = (unsafe { GetDoubleClickTime() } as u64).clamp(200, 1200);
    let max_dx = (unsafe { GetSystemMetrics(SM_CXDOUBLECLK) } / 2).max(4);
    let max_dy = (unsafe { GetSystemMetrics(SM_CYDOUBLECLK) } / 2).max(4);

    let (prev_h, prev_x, prev_y, prev_t) = LAST_CLICK.get();
    let is_second_click = m == WM_LBUTTONDBLCLK
        || (m == WM_LBUTTONDOWN
            && prev_h == hwnd_raw
            && now.saturating_sub(prev_t) <= dbl_ms
            && (pt.x - prev_x).abs() <= max_dx
            && (pt.y - prev_y).abs() <= max_dy);

    if !is_second_click {
        LAST_CLICK.set((hwnd_raw, pt.x, pt.y, now));
        return false;
    }

    LAST_CLICK.set((0, 0, 0, 0));
    if crate::files::menus::list::try_activate_selected_file(root, true) {
        SWALLOW_UP.set((hwnd_raw, now));
        return true;
    }
    false
}

/// Shift and the wheel scroll to the side: the list gets what a wheel that tilts would send.
pub(crate) fn sideways(msg: &mut windows::Win32::UI::WindowsAndMessaging::MSG) {
    use windows::Win32::UI::WindowsAndMessaging::{WM_MOUSEHWHEEL, WM_MOUSEWHEEL};
    const SHIFT: usize = 4;
    const CONTROL: usize = 8;
    if msg.message != WM_MOUSEWHEEL || msg.wParam.0 & (SHIFT | CONTROL) != SHIFT {
        return;
    }
    let delta = (msg.wParam.0 >> 16) as u16 as i16;
    msg.message = WM_MOUSEHWHEEL;
    // Wheel down goes right, which is a positive tilt.
    msg.wParam.0 = ((delta.saturating_neg() as u16 as usize) << 16) | (msg.wParam.0 & 0xFFFF & !SHIFT);
}

/// Route vertical and horizontal mouse-wheel messages to the pane actually under the pointer
/// (sidebar, Details pane, F4 terminal, or hovered file list / split pane), and translate
/// horizontal wheel events for SysListView32 views that ignore raw WM_MOUSEHWHEEL.
pub(crate) fn route_wheel(msg: &mut windows::Win32::UI::WindowsAndMessaging::MSG) -> bool {
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetWindowRect, IsChild, IsWindowVisible, WindowFromPoint, WM_MOUSEHWHEEL,
    };
    let pt = POINT {
        x: (msg.lParam.0 & 0xFFFF) as i16 as i32,
        y: ((msg.lParam.0 >> 16) & 0xFFFF) as i16 as i32,
    };
    let contains = |h: HWND| -> bool {
        if h.0.is_null() || !unsafe { IsWindowVisible(h) }.as_bool() {
            return false;
        }
        let mut r = RECT::default();
        unsafe { GetWindowRect(h, &mut r) }.is_ok()
            && pt.x >= r.left
            && pt.x < r.right
            && pt.y >= r.top
            && pt.y < r.bottom
    };

    let root = unsafe { GetAncestor(msg.hwnd, GA_ROOT) };
    let Some(rc) = fm_win_rc(root) else {
        return false;
    };
    let (sidebar, details, term) = {
        let Ok(guard) = rc.try_borrow() else {
            return false;
        };
        (
            guard.sidebar,
            guard.details_pane,
            if guard.term_on { guard.term } else { HWND::default() },
        )
    };

    // 1. F4 terminal pane
    if contains(term) && msg.hwnd != term {
        let _ = unsafe { SendMessageW(term, msg.message, Some(msg.wParam), Some(msg.lParam)) };
        return true;
    }
    // 2. Sidebar tree pane
    if contains(sidebar) && msg.hwnd != sidebar {
        let _ = unsafe { SendMessageW(sidebar, msg.message, Some(msg.wParam), Some(msg.lParam)) };
        return true;
    }
    // 3. Details pane (let a visible COM preview child receive wheel events directly)
    if contains(details) {
        let under = unsafe { WindowFromPoint(pt) };
        let in_com_child = !under.0.is_null() && under != details && unsafe { IsChild(details, under) }.as_bool();
        if in_com_child {
            msg.hwnd = under;
            return false;
        }
        if msg.hwnd != details {
            let _ = unsafe { SendMessageW(details, msg.message, Some(msg.wParam), Some(msg.lParam)) };
            return true;
        }
        return false;
    }

    // 4. Horizontal wheel over the file list / split pane: retarget to window under cursor.
    if msg.message == WM_MOUSEHWHEEL {
        let under = unsafe { WindowFromPoint(pt) };
        if !under.0.is_null() && (under == root || unsafe { IsChild(root, under) }.as_bool()) {
            msg.hwnd = under;
            let mut cls = [0u16; 64];
            let n = unsafe { GetClassNameW(under, &mut cls) } as usize;
            if n > 0 && from_wide(&cls[..n]).eq_ignore_ascii_case("SysListView32") {
                const LVM_SCROLL: u32 = 0x1014;
                let delta = ((msg.wParam.0 >> 16) & 0xFFFF) as i16 as f32;
                let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(under) }.max(96) as f32;
                let step = (delta / 120.0 * (48.0 * dpi / 96.0)).round() as isize;
                if step != 0 {
                    let _ = unsafe { SendMessageW(under, LVM_SCROLL, Some(WPARAM(step as usize)), Some(LPARAM(0))) };
                    return true;
                }
            }
        }
    }
    false
}
