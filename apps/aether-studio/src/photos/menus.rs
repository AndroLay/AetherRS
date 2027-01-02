//! The menus of Photos.

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::*;
use super::actions;
use super::commands::*;
use super::win::*;

/// Accurate right-click context menu for Gallery mode, operating on the EXACT tile under the cursor.
pub(super) fn gallery_menu(h: HWND, pt: POINT, gi: Option<usize>) {
    const G_OPEN: u32 = 201;
    const G_EDIT: u32 = 202;
    const G_FAV: u32 = 203;
    const G_COPY: u32 = 204;
    const G_COPY_PATH: u32 = 205;
    const G_BG: u32 = 206;
    const G_FOLDER: u32 = 207;
    const G_OPEN_WITH: u32 = 208;
    const G_DEL: u32 = 209;
    const G_REFRESH: u32 = 210;
    const G_ADD_DIR: u32 = 211;
    const G_OPEN_FILE: u32 = 212;
    const G_CLIPBOARD: u32 = 213;
    const G_BATCH_PNG: u32 = 214;
    const G_BATCH_JPG: u32 = 215;
    const G_BATCH_PDF: u32 = 216;

    let item_info = gi.and_then(|idx| {
        with(|v| {
            let path = v.gallery_items.get(idx)?.path.clone();
            let is_fav = v.favorites.contains(&path.trim().to_ascii_lowercase());
            Some((idx, path, is_fav))
        })
        .flatten()
    });

    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let add = |id: u32, text: &str| {
            let t = HSTRING::from(text);
            let _ = crate::lang::AppendMenuW(m, MF_STRING, id as usize, &t);
        };
        let sep = || {
            let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        };
        if let Some((_, _, is_fav)) = &item_info {
            add(G_OPEN, "Open");
            add(G_EDIT, "Edit image");
            add(G_FAV, if *is_fav { "Remove from Favorites" } else { "Add to Favorites" });
            sep();
            add(G_COPY, "Copy");
            add(G_COPY_PATH, "Copy as path");
            add(G_BG, "Set as desktop background");
            sep();
            add(G_FOLDER, "Show in folder");
            add(G_OPEN_WITH, "Open with...");
            sep();
            add(G_BATCH_PNG, "Batch export selected to PNG");
            add(G_BATCH_JPG, "Batch export selected to JPG");
            add(G_BATCH_PDF, "Batch export selected to PDF");
            sep();
            add(G_DEL, "Delete");
        } else {
            add(G_REFRESH, "Refresh gallery");
            add(G_ADD_DIR, "Add folder...");
            add(G_OPEN_FILE, "Open picture...");
            add(G_CLIPBOARD, "New from Clipboard\tCtrl+N");
        }
        let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN, pt.x, pt.y, None, h, None);
        let _ = DestroyMenu(m);
        if id.0 <= 0 {
            return;
        }
        match id.0 as u32 {
            G_OPEN => {
                if let Some((idx, _, _)) = item_info {
                    with(|v| v.open_from_gallery(idx));
                }
            }
            G_EDIT => {
                if let Some((idx, _, _)) = item_info {
                    with(|v| {
                        v.open_from_gallery(idx);
                        v.enter_edit();
                    });
                }
            }
            G_FAV => {
                if let Some((idx, _, _)) = item_info {
                    with(|v| v.toggle_gallery_fav(idx));
                }
            }
            G_COPY => {
                if let Some((_, p, _)) = item_info {
                    say(if actions::copy(&p, None) { "Copied" } else { "Couldn't copy" });
                }
            }
            G_COPY_PATH => {
                if let Some((_, p, _)) = item_info {
                    if actions::copy_path(h, &p) {
                        say("Path copied");
                    }
                }
            }
            G_BG => {
                if let Some((_, p, _)) = item_info {
                    match actions::set_background(&p, None) {
                        Ok(()) => say("Set as desktop background"),
                        Err(e) => say(&e),
                    }
                }
            }
            G_FOLDER => {
                if let Some((_, p, _)) = item_info {
                    actions::show_in_folder(&p);
                }
            }
            G_OPEN_WITH => {
                if let Some((_, p, _)) = item_info {
                    actions::open_with(h, &p);
                }
            }
            G_DEL => {
                if let Some((_, p, _)) = item_info {
                    if actions::confirm_delete(h, super::img::name_of(&p)) {
                        match actions::delete(h, &p) {
                            Ok(true) => {
                                with(|v| v.removed(&p));
                            }
                            Ok(false) => {}
                            Err(e) => say(&e),
                        }
                    }
                }
            }
            G_REFRESH => {
                with(|v| v.start_gallery_scan());
            }
            G_ADD_DIR => {
                if let Some(dir) = actions::open_folder_dialog(h) {
                    with(|v| v.add_gallery_folder(dir));
                }
            }
            G_OPEN_FILE => {
                command(h, C_OPEN, None);
            }
            G_CLIPBOARD => {
                command(h, C_NEW_CLIPBOARD, None);
            }
            G_BATCH_PNG => {
                command(h, C_BATCH_PNG, None);
            }
            G_BATCH_JPG => {
                command(h, C_BATCH_JPG, None);
            }
            G_BATCH_PDF => {
                command(h, C_BATCH_PDF, None);
            }
            _ => {}
        }
    }
}

/// Context menu (right click) or the "See more" menu, at screen point `pt`.
pub(super) fn menu(h: HWND, pt: POINT, more: bool) {
    let Some((has, shown, full, show)) = with(|v| (!v.list.is_empty(), v.shown().is_some(), v.full, v.slideshow)) else { return };
    // SAFETY: menu created, shown modally, and destroyed here; no view borrow is held.
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let add = |id: u32, text: &str, on: bool| {
            let t = HSTRING::from(text);
            let _ = crate::lang::AppendMenuW(m, if on { MF_STRING } else { MF_STRING | MF_GRAYED }, id as usize, &t);
        };
        let sep = || {
            let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        };
        if more {
            add(C_OPEN, "Open...\tCtrl+O", true);
            add(C_NEW_CLIPBOARD, "New from Clipboard\tCtrl+N", true);
            sep();
        }
        add(C_COPY, "Copy\tCtrl+C", has);
        add(C_OCR, "Copy text (OCR)\tCtrl+Shift+T", has);
        add(C_COPY_PATH, "Copy as path\tCtrl+Shift+C", has);
        sep();
        add(C_BACKGROUND, "Set as desktop background\tCtrl+B", shown);
        add(C_LOCKSCREEN, "Set as lock screen", shown);
        add(C_SHOW_FOLDER, "Show in folder", has);
        add(C_OPEN_WITH, "Open with...", has);
        add(C_EDIT, "Edit\tCtrl+E", has);
        add(C_EXPORT_OPEN, "Resize, Cutout & Convert...", shown);
        add(C_BATCH_JPG, "Batch export folder to JPG...", has);
        add(C_BATCH_PNG, "Batch export folder to PNG...", has);
        add(C_BATCH_PDF, "Batch export folder to PDF...", has);
        add(C_PRINT, "Print\tCtrl+P", has);
        sep();
        let has_rot = with(|v| v.rot != 0).unwrap_or(false);
        let film_on = with(|v| v.filmstrip).unwrap_or(true);
        let (is_fav, fav_only) = with(|v| {
            let f = v
                .list
                .get(v.idx)
                .is_some_and(|p| super::load_favorites().contains(&p.trim().to_ascii_lowercase()));
            (f, v.fav_only)
        })
        .unwrap_or((false, false));
        add(C_FAV_TOGGLE, if is_fav { "Remove from Favorites\tCtrl+D" } else { "Add to Favorites\tCtrl+D" }, has);
        add(C_FAV_FILTER, if fav_only { "Show all photos\tCtrl+Shift+D" } else { "Show favorites only\tCtrl+Shift+D" }, has);
        add(C_SORT_DATE, "Sort by Date (newest first)", has);
        add(C_SORT_NAME, "Sort by Name (A–Z)", has);
        add(C_SORT_SIZE, "Sort by Size (largest first)", has);
        sep();
        add(C_ROTATE, "Rotate\tCtrl+R", shown);
        add(C_CROP, "Crop\tCtrl+K", shown);
        add(C_SAVE_ROT, "Save rotated image\tCtrl+S", shown && has_rot);
        add(C_FILMSTRIP, if film_on { "Hide filmstrip\tCtrl+F" } else { "Show filmstrip\tCtrl+F" }, has);
        add(C_DELETE, "Delete\tDelete", has);
        add(C_INFO, "File information\tAlt+Enter", has);
        if more {
            sep();
            add(C_SLIDESHOW, if show { "Stop slideshow\tF5" } else { "Start slideshow\tF5" }, has);
            add(C_FULL, if full { "Exit full screen\tF11" } else { "Full screen\tF11" }, true);
        }
        let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON | if more { TPM_RIGHTALIGN } else { TPM_LEFTALIGN };
        let id = TrackPopupMenu(m, flags, pt.x, pt.y, None, h, None);
        let _ = DestroyMenu(m);
        if id.0 > 0 {
            command(h, id.0 as u32, None);
        }
    }
}
