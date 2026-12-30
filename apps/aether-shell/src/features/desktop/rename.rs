//! Renaming in place, in an edit box over the name.

use windows::Win32::UI::Shell::{DefSubclassProc, ILClone, ILFree, RemoveWindowSubclass, SHGDNF, SetWindowSubclass};
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::HI;
use super::draw::{invalidate_all, invalidate_icon};
use super::icons::schedule_reload;
use super::items::{SHGDN_FOREDITING, SHGDN_INFOLDER, desktop_folder, display_name};
use super::state::{Rename, desk_hwnd, state, state_mut};

/// Message to the desktop window: renaming is done (wParam 1 = save).
pub const WM_DESK_RENAME_END: u32 = WM_APP + 0x3D2;

pub(super) fn begin_rename(i: usize) {
    if state().rename.is_some() {
        return;
    }
    let h = desk_hwnd();
    let Some(sf) = desktop_folder() else { return };
    let (pidl, text, rc, font, folder) = {
        let st = state();
        let (Some(m), Some(ic)) = (st.m, st.icons.get(i)) else { return };
        // SAFETY: the icon's pidl is valid; Rename owns the copy.
        let pidl = unsafe { ILClone(ic.pidl) };
        let text = display_name(&sf, ic.pidl, SHGDN_INFOLDER | SHGDN_FOREDITING);
        let top = ic.y + m.pad + m.icon_px + m.pad;
        let rc = RECT { left: ic.x + 1, top, right: ic.x + m.cell_w - 1, bottom: top + 3 * m.line_h + 6 };
        (pidl, text, rc, m.font, ic.is_folder())
    };
    if pidl.is_null() || text.is_empty() {
        unsafe { ILFree(Some(pidl)) };
        return;
    }
    let wt = to_wide_z(&text);
    // ES_CENTER | ES_MULTILINE | ES_AUTOVSCROLL
    // A window of its own: the desktop window shows no child windows (see layer.rs).
    let style = WS_POPUP | WS_VISIBLE | WS_BORDER | WINDOW_STYLE(0x1 | 0x4 | 0x40);
    let mut at = RECT::default();
    // SAFETY: `at` lives for the call.
    let _ = unsafe { GetWindowRect(h, &mut at) };
    let rc = RECT { left: rc.left + at.left, top: rc.top + at.top, right: rc.right + at.left, bottom: rc.bottom + at.top };
    // SAFETY: the edit window belongs to the desktop window; end_rename destroys it.
    let edit = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("EDIT"),
            pcw(&wt),
            style,
            rc.left,
            rc.top,
            rc.right - rc.left,
            rc.bottom - rc.top,
            Some(h),
            None,
            Some(HI.get()),
            None,
        )
    };
    let Ok(edit) = edit else {
        unsafe { ILFree(Some(pidl)) };
        return;
    };
    // Select the name without its extension, like Explorer.
    let stem = if folder { None } else { text.rfind('.').filter(|&p| p > 0) };
    let end = stem.map(|p| text[..p].encode_utf16().count() as isize).unwrap_or(-1);
    // SAFETY: the edit is valid; its subclass is removed on WM_NCDESTROY.
    unsafe {
        SendMessageW(edit, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
        SendMessageW(edit, 0x00B1, Some(WPARAM(0)), Some(LPARAM(end))); // EM_SETSEL
        let _ = SetWindowSubclass(edit, Some(rename_proc), 1, 0);
        let _ = SetFocus(Some(edit));
    }
    state_mut().rename = Some(Rename { edit, pidl, original: text });
    invalidate_icon(i as i32);
}

unsafe extern "system" fn rename_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    let desk = desk_hwnd();
    match m {
        WM_GETDLGCODE => return LRESULT(0x4), // DLGC_WANTALLKEYS
        WM_KEYDOWN if wp.0 == VK_RETURN.0 as usize || wp.0 == VK_ESCAPE.0 as usize => {
            let save = wp.0 == VK_RETURN.0 as usize;
            let _ = unsafe { PostMessageW(Some(desk), WM_DESK_RENAME_END, WPARAM(save as usize), LPARAM(0)) };
            return LRESULT(0);
        }
        WM_CHAR if matches!(wp.0, 0x0D | 0x0A | 0x1B) => return LRESULT(0),
        WM_KILLFOCUS => {
            let _ = unsafe { PostMessageW(Some(desk), WM_DESK_RENAME_END, WPARAM(1), LPARAM(0)) };
        }
        WM_NCDESTROY => {
            let _ = unsafe { RemoveWindowSubclass(h, Some(rename_proc), 1) };
        }
        _ => {}
    }
    unsafe { DefSubclassProc(h, m, wp, lp) }
}

pub(super) fn end_rename(save: bool) {
    let Some(r) = state_mut().rename.take() else { return };
    if save {
        // SAFETY: the edit is still alive (destroyed below).
        let text = unsafe {
            let n = GetWindowTextLengthW(r.edit).max(0) as usize;
            let mut buf = vec![0u16; n + 1];
            let got = GetWindowTextW(r.edit, &mut buf).max(0) as usize;
            String::from_utf16_lossy(&buf[..got])
        };
        let text = text.trim().to_string();
        if !text.is_empty() && text != r.original {
            if let Some(sf) = desktop_folder() {
                let wt = to_wide_z(&text);
                // SAFETY: Rename owns the pidl; the name ends with a NUL.
                let res = unsafe {
                    sf.SetNameOf(Some(desk_hwnd()), r.pidl, pcw(&wt), SHGDNF(SHGDN_INFOLDER | SHGDN_FOREDITING), None)
                };
                if res.is_err() {
                    log("desk: rename failed");
                }
            }
        }
    }
    // SAFETY: edit and pidl belong to Rename.
    unsafe {
        let _ = DestroyWindow(r.edit);
        ILFree(Some(r.pidl));
        let _ = SetFocus(Some(desk_hwnd()));
    }
    invalidate_all();
    schedule_reload(150);
}

pub(super) fn cancel_rename() {
    end_rename(false);
}
