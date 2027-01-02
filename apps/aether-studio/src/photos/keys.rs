//! The keys in the window of Photos.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use super::Hit;
use super::commands::*;
use super::win::{held, with};

pub(super) fn key_cmd(vk: u16, ctrl: bool, shift: bool) -> Option<u32> {
    let k = VIRTUAL_KEY(vk);
    Some(match k {
        VK_LEFT | VK_PRIOR | VK_BROWSER_BACK => C_PREV,
        VK_RIGHT | VK_NEXT | VK_BROWSER_FORWARD => C_NEXT,
        VK_HOME => C_FIRST,
        VK_END => C_LAST,
        VK_DELETE => C_DELETE,
        VK_F11 => C_FULL,
        VK_F5 => C_SLIDESHOW,
        VK_ESCAPE => C_ESC,
        VK_RETURN => C_CROP_APPLY,
        VK_ADD | VK_OEM_PLUS => C_ZOOM_IN,
        VK_SUBTRACT | VK_OEM_MINUS => C_ZOOM_OUT,
        _ if !ctrl => return None,
        VK_0 | VK_NUMPAD0 => C_FIT,
        VK_1 | VK_NUMPAD1 => C_ACTUAL,
        VK_R => C_ROTATE,
        VK_K => C_CROP,
        VK_S => C_SAVE_ROT,
        VK_F => C_FILMSTRIP,
        VK_D => {
            if shift {
                C_FAV_FILTER
            } else {
                C_FAV_TOGGLE
            }
        }
        VK_C => {
            if shift {
                C_COPY_PATH
            } else {
                C_COPY
            }
        }
        VK_T if shift => C_OCR,
        VK_N => C_NEW_CLIPBOARD,
        VK_V if shift => C_NEW_CLIPBOARD,
        VK_O => C_OPEN,
        VK_P => C_PRINT,
        VK_E => C_EDIT,
        VK_B => C_BACKGROUND,
        VK_I => C_INFO,
        VK_W => C_CLOSE,
        _ => return None,
    })
}

/// A key went down; `alt` when it came with Alt. True when it did something here.
pub(super) fn down(h: HWND, vk: VIRTUAL_KEY, alt: bool) -> bool {
    if vk == VK_TAB {
        // Tab goes over the buttons, so they must be there.
        with(|v| v.poke_bar());
        return false;
    }
    // Gallery Quick Look (`Space`) & Enter from Quick Look.
    if !alt && vk == VK_SPACE {
        let handled = with(|v| {
            if !v.gallery_mode || v.compare_mode {
                return false;
            }
            if v.quick_look_idx.is_some() {
                v.quick_look_idx = None;
            } else if let Some(Hit::GalItem(gi)) = v.hot {
                v.quick_look_idx = Some(gi);
            } else if let Some(&gi) = v.gallery_selected.first() {
                v.quick_look_idx = Some(gi);
            }
            v.redraw();
            true
        })
        .unwrap_or(false);
        if handled {
            return true;
        }
    }
    if !alt && vk == VK_RETURN {
        let ql = with(|v| v.quick_look_idx.take()).flatten();
        if let Some(gi) = ql {
            with(|v| v.open_from_gallery(gi));
            return true;
        }
    }
    // `Ctrl+Z` Undo Delete from Recycle Bin when an undo toast is active.
    if !alt && held(VK_CONTROL) && vk == VK_Z {
        let undo_path = with(|v| {
            let ok = v.last_deleted.as_ref().is_some_and(|(_, at)| at.elapsed().as_secs() < 6);
            if ok { v.last_deleted.take().map(|(p, _)| p) } else { None }
        })
        .flatten();
        if let Some(p) = undo_path {
            bring_back(&p);
            return true;
        }
    }
    if !alt && vk == VK_OEM_5 {
        let handled = with(|v| {
            if v.edit_mode {
                if !v.edit_compare_orig {
                    v.edit_compare_orig = true;
                    v.redraw();
                }
                return true;
            }
            false
        })
        .unwrap_or(false);
        if handled {
            return true;
        }
    }
    if alt {
        if vk == VK_RETURN {
            command(h, C_INFO, None);
            return true;
        }
    } else if let Some(c) = key_cmd(vk.0, held(VK_CONTROL), held(VK_SHIFT)) {
        command(h, c, None);
        return true;
    }
    false
}
