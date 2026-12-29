//! Photos window: process start, window procedure, commands, menus, keyboard, mouse, and full screen.
//!
//! The view lives in a thread-local `RefCell`. Anything that can run a modal loop (dialogs, menus, shell
//! calls that broadcast messages) runs *outside* the borrow, so re-entrant messages still find the view.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, ClientToScreen, EndPaint, ScreenToClient, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, SHGetStockIconInfo, HDROP, SHGSI_ICON, SHGSI_LARGEICON, SHGSI_SMALLICON, SHSTOCKICONINFO, SIID_IMAGEFILES};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::actions;
use crate::app_frame::{self, apply_frame, menu_theme, want_dark};
use super::img::{Decoded, GalleryItem, WM_DECODED, WM_GALLERY_SCANNED};
use super::{gfx, Hit, View, T_ANIM, T_BAR, T_FADE, T_LOAD, T_SLIDE, T_TIP, T_TOAST};

const CLASS: PCWSTR = w!("AetherRSPhotos");
const REG_RECT: &str = "PhotosWindow";
const WM_MOUSELEAVE: u32 = 0x02A3;

// Commands (toolbar, menus, and keys all end up here).
const C_OPEN: u32 = 1;
const C_COPY: u32 = 2;
const C_COPY_PATH: u32 = 3;
const C_BACKGROUND: u32 = 4;
const C_SHOW_FOLDER: u32 = 5;
const C_OPEN_WITH: u32 = 6;
const C_EDIT: u32 = 7;
const C_PRINT: u32 = 8;
const C_ROTATE: u32 = 9;
const C_DELETE: u32 = 10;
const C_INFO: u32 = 11;
const C_SLIDESHOW: u32 = 12;
const C_FULL: u32 = 13;
const C_FIT: u32 = 14;
const C_ACTUAL: u32 = 15;
const C_ZOOM_IN: u32 = 16;
const C_ZOOM_OUT: u32 = 17;
const C_PREV: u32 = 18;
const C_NEXT: u32 = 19;
const C_FIRST: u32 = 20;
const C_LAST: u32 = 21;
const C_MORE: u32 = 22;
const C_ESC: u32 = 23;
const C_CLOSE: u32 = 24;
const C_FIT_TOGGLE: u32 = 25;
const C_LOCKSCREEN: u32 = 26;
const C_SAVE_ROT: u32 = 27;
const C_FILMSTRIP: u32 = 28;
const C_CROP: u32 = 29;
const C_CROP_APPLY: u32 = 30;
const C_FAV_TOGGLE: u32 = 31;
const C_FAV_FILTER: u32 = 32;
const C_SORT_NAME: u32 = 33;
const C_SORT_DATE: u32 = 34;
const C_SORT_SIZE: u32 = 35;
const C_OCR: u32 = 36;

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
    static SAVED: RefCell<Option<app_frame::Saved>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut View) -> R) -> Option<R> {
    VIEW.with(|v| v.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn retheme(h: HWND) {
    let dark = want_dark();
    apply_frame(h, dark, true);
    menu_theme(dark);
    with(|v| {
        v.dark = dark;
        v.redraw();
    });
}

fn save_window(h: HWND) {
    let normal = SAVED.with(|s| s.borrow().map(|x| x.wp));
    app_frame::save_window(h, REG_RECT, normal);
}

fn restore_window(h: HWND) -> bool {
    app_frame::restore_window(h, REG_RECT)
}

/// Enter or leave full screen (covers the monitor, no frame).
fn set_full(h: HWND, on: bool) {
    let is_full = with(|v| v.full).unwrap_or(false);
    if on == is_full {
        return;
    }
    if on {
        with(|v| v.full = true);
        let saved = app_frame::enter_full(h);
        SAVED.with(|s| *s.borrow_mut() = Some(saved));
        with(|v| v.poke_bar());
    } else {
        with(|v| {
            v.full = false;
            v.bar_until = None;
            v.kill(T_BAR);
        });
        if let Some(saved) = SAVED.with(|s| s.borrow_mut().take()) {
            app_frame::leave_full(h, saved);
        }
    }
    with(|v| {
        v.layout_zoom();
        v.redraw();
    });
}

fn set_slideshow(h: HWND, on: bool) {
    let Some((now, full, any)) = with(|v| (v.slideshow, v.full, !v.list.is_empty())) else { return };
    if on == now || (on && !any) {
        return;
    }
    if on {
        if !full {
            set_full(h, true);
        }
        with(|v| {
            v.full_by_show = !full;
            v.slideshow = true;
            v.bar_until = None;
            v.slide_timer(true);
            v.layout_zoom();
            v.redraw();
        });
    } else {
        let back = with(|v| {
            v.slideshow = false;
            v.slide_timer(false);
            v.fade = 1.0;
            v.kill(T_FADE);
            std::mem::take(&mut v.full_by_show)
        })
        .unwrap_or(false);
        if back {
            set_full(h, false);
        }
        with(|v| {
            v.layout_zoom();
            v.redraw();
        });
    }
}

fn hit_cmd(hit: Hit) -> u32 {
    match hit {
        Hit::ZoomOut => C_ZOOM_OUT,
        Hit::ZoomPct => C_FIT,
        Hit::ZoomIn => C_ZOOM_IN,
        Hit::Fit => C_FIT_TOGGLE,
        Hit::EditBtn => C_EDIT,
        Hit::Rotate => C_ROTATE,
        Hit::Crop => C_CROP,
        Hit::Delete => C_DELETE,
        Hit::Info | Hit::InfoClose => C_INFO,
        Hit::More => C_MORE,
        Hit::Slideshow => C_SLIDESHOW,
        Hit::Full => C_FULL,
        Hit::Prev => C_PREV,
        Hit::Next => C_NEXT,
        Hit::Open => C_OPEN,
        Hit::Film(_)
        | Hit::BackToGallery
        | Hit::GalTab(_)
        | Hit::GalItem(_)
        | Hit::GalFav(_)
        | Hit::GalDel(_)
        | Hit::GalSort
        | Hit::GalFit
        | Hit::GalTileSize
        | Hit::GalRefresh
        | Hit::GalAddFolder
        | Hit::GalCompare
        | Hit::GalScrollbar
        | Hit::CompareClose
        | Hit::QuickLookClose
        | Hit::UndoDelete
        | Hit::EditCancel
        | Hit::EditReset
        | Hit::EditSaveCopy
        | Hit::EditSave
        | Hit::EditTab(_)
        | Hit::EditRotate
        | Hit::EditFlipH
        | Hit::EditFlipV
        | Hit::EditStripExif
        | Hit::EditCropPreset(_)
        | Hit::EditSlider(_)
        | Hit::EditSliderReset(_)
        | Hit::EditFilter(_) => 0,
    }
}

/// Current path and decoded picture (cloned so actions run without holding the view).
fn current() -> Option<(String, Option<Rc<Decoded>>)> {
    with(|v| v.path().map(|p| (p.to_string(), v.shown().cloned()))).flatten()
}

fn say(s: &str) {
    with(|v| v.say(s));
}

fn command(h: HWND, id: u32, at: Option<POINT>) {
    match id {
        C_OPEN => {
            if let Some(p) = actions::open_dialog(h) {
                with(|v| v.open(&p));
            }
        }
        C_COPY => {
            let edit_req = with(|v| {
                if !v.edit_mode || !v.edit_params.has_pixel_edits() {
                    return None;
                }
                let p = v.path()?.to_string();
                let d = v.shown()?.clone();
                Some((p, d, v.edit_params.clone()))
            })
            .flatten();
            if let Some((p, d, params)) = edit_req {
                let px = super::edit::apply_edits_pbgra(&d.px, d.w, d.h, &params);
                let edited = Decoded {
                    path: p.clone(),
                    w: d.w,
                    h: d.h,
                    px,
                    src_w: d.src_w,
                    src_h: d.src_h,
                    orient: d.orient,
                    frames: 1,
                    anim: Vec::new(),
                    thumb: Vec::new(),
                    tw: 0,
                    th: 0,
                    err: None,
                };
                say(if actions::copy(&p, Some(&edited)) { "Copied edited image" } else { "Couldn't copy" });
            } else if let Some((p, d)) = current() {
                say(if actions::copy(&p, d.as_deref()) { "Copied" } else { "Couldn't copy" });
            }
        }
        C_OCR => {
            if let Some((_, Some(d))) = current() {
                if !d.px.is_empty() && d.w > 0 && d.h > 0 {
                    let argb: Vec<u32> = d
                        .px
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|p| u32::from_le_bytes([p[0], p[1], p[2], p[3]]))
                        .collect();
                    match aether_ocr::read(&argb, d.w, d.h) {
                        Ok(words) if !words.is_empty() => {
                            let text = aether_ocr::join(&words);
                            if actions::copy_path(h, &text) {
                                say("Copied recognized text (OCR)");
                            }
                        }
                        Ok(_) => say("No text detected in image"),
                        Err(e) => say(&e),
                    }
                }
            }
        }
        C_COPY_PATH => {
            if let Some((p, _)) = current() {
                if actions::copy_path(h, &p) {
                    say("Path copied");
                }
            }
        }
        C_BACKGROUND => {
            if let Some((p, d)) = current() {
                match actions::set_background(&p, d.as_deref()) {
                    Ok(()) => say("Set as desktop background"),
                    Err(e) => say(&e),
                }
            }
        }
        C_LOCKSCREEN => {
            if let Some((p, d)) = current() {
                match actions::set_lockscreen(&p, d.as_deref()) {
                    Ok(()) => say("Set as lock screen"),
                    Err(e) => say(&e),
                }
            }
        }
        C_SAVE_ROT => {
            let req = with(|v| {
                let p = v.path()?.to_string();
                let orient = v.shown()?.orient;
                let (turns, flip) = v.turns();
                Some((p, orient, turns, flip))
            })
            .flatten();
            if let Some((p, orient, turns, flip)) = req {
                match super::save::save_rotated(&p, orient, turns, flip) {
                    Ok(saved) => {
                        with(|v| {
                            v.rot = 0;
                            v.cache.retain(|c| c.path != p && c.path != saved);
                            v.thumb_bmps.remove(&p);
                            v.open(&saved);
                            v.say("Saved rotated image");
                        });
                    }
                    Err(e) => say(&e),
                }
            }
        }
        C_FILMSTRIP => {
            with(|v| v.toggle_filmstrip());
        }
        C_CROP => {
            with(|v| {
                if v.shown().is_none() {
                    return;
                }
                if v.crop_mode {
                    v.cancel_crop();
                    v.say("Crop cancelled");
                } else {
                    v.crop_mode = true;
                    v.crop_drag = None;
                    v.crop_rect = None;
                    v.say("Drag on picture to crop, Enter to save");
                }
            });
        }
        C_CROP_APPLY => {
            let req = with(|v| {
                if !v.crop_mode {
                    return None;
                }
                let cr = v.crop_rect?;
                let ir = v.img_screen_rect()?;
                let p = v.path()?.to_string();
                v.shown()?;
                let (turns, flip) = v.turns();
                Some((p, turns, flip, cr, ir))
            })
            .flatten();
            if let Some((p, turns, flip, cr, ir)) = req {
                let (iw, ih) = ((ir.right - ir.left).max(1.0), (ir.bottom - ir.top).max(1.0));
                let part = [(cr.left - ir.left) / iw, (cr.top - ir.top) / ih, (cr.right - ir.left) / iw, (cr.bottom - ir.top) / ih];
                match super::save::save_cropped(&p, turns, flip, part.map(f64::from)) {
                    Ok((saved, ow, oh)) => {
                        with(|v| {
                            v.cancel_crop();
                            v.rot = 0;
                            v.cache.retain(|c| c.path != saved);
                            v.open(&saved);
                            v.say(&format!("Saved cropped image ({ow} x {oh})"));
                        });
                    }
                    Err(e) => say(&e),
                }
            }
        }
        C_SHOW_FOLDER => {
            if let Some((p, _)) = current() {
                actions::show_in_folder(&p);
            }
        }
        C_OPEN_WITH => {
            if let Some((p, _)) = current() {
                actions::open_with(h, &p);
            }
        }
        C_EDIT => {
            with(|v| {
                if v.shown().is_some() {
                    if v.edit_mode {
                        v.exit_edit();
                    } else {
                        v.enter_edit();
                    }
                }
            });
        }
        C_PRINT => {
            if let Some((p, _)) = current() {
                if !actions::verb(h, "print", &p) {
                    say("This picture can't be printed");
                }
            }
        }
        C_DELETE => {
            let Some((p, _)) = current() else { return };
            if !actions::confirm_delete(h, super::img::name_of(&p)) {
                return;
            }
            match actions::delete(h, &p) {
                Ok(true) => {
                    with(|v| {
                        v.last_deleted = Some((p.clone(), Instant::now()));
                        v.removed(&p);
                    });
                }
                Ok(false) => {}
                Err(e) => say(&e),
            }
        }
        C_SLIDESHOW => {
            let on = with(|v| v.slideshow).unwrap_or(false);
            set_slideshow(h, !on);
        }
        C_FULL => {
            if with(|v| v.slideshow).unwrap_or(false) {
                set_slideshow(h, false);
            }
            let on = with(|v| v.full).unwrap_or(false);
            set_full(h, !on);
        }
        C_ESC => {
            let handled_overlay = with(|v| {
                if v.compare_mode {
                    v.compare_mode = false;
                    v.compare_paths.clear();
                    v.redraw();
                    return true;
                }
                if v.quick_look_idx.is_some() {
                    v.quick_look_idx = None;
                    v.redraw();
                    return true;
                }
                false
            })
            .unwrap_or(false);
            if handled_overlay {
                return;
            }
            let (edit, gal, crop, show, full) = with(|v| (v.edit_mode, v.gallery_mode, v.crop_mode, v.slideshow, v.full))
                .unwrap_or((false, false, false, false, false));
            if edit {
                with(|v| v.exit_edit());
            } else if crop {
                with(|v| {
                    v.cancel_crop();
                    v.say("Crop cancelled");
                });
            } else if show {
                set_slideshow(h, false);
            } else if full {
                set_full(h, false);
            } else if !gal {
                with(|v| v.enter_gallery());
            }
        }
        C_MORE => {
            let pt = at.unwrap_or_default();
            menu(h, pt, true);
        }
        C_CLOSE => {
            // SAFETY: posting to our own window.
            unsafe {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        _ => {
            with(|v| match id {
                C_ROTATE => v.rotate(),
                C_INFO => v.toggle_info(),
                C_FIT => v.set_fit(),
                C_ACTUAL => {
                    let a = v.area();
                    v.zoom_at(1.0, (a.left + a.right) / 2.0, (a.top + a.bottom) / 2.0);
                }
                C_FIT_TOGGLE => {
                    if v.fit {
                        let a = v.area();
                        v.zoom_at(1.0, (a.left + a.right) / 2.0, (a.top + a.bottom) / 2.0);
                    } else {
                        v.set_fit();
                    }
                }
                C_ZOOM_IN => v.zoom_step(1.25, None),
                C_ZOOM_OUT => v.zoom_step(0.8, None),
                C_PREV => v.step(false),
                C_NEXT => v.step(true),
                C_FIRST => v.go(0),
                C_LAST => {
                    let n = v.list.len();
                    v.go(n.saturating_sub(1));
                }
                C_FAV_TOGGLE => {
                    if let Some(p) = v.list.get(v.idx).cloned() {
                        let added = super::toggle_favorite_path(&p);
                        v.say(if added { "\u{2605} Added to Favorites" } else { "Removed from Favorites" });
                    }
                }
                C_FAV_FILTER => {
                    if !v.fav_only {
                        let favs = super::load_favorites();
                        if v.all_list.is_empty() {
                            v.all_list = v.list.clone();
                        }
                        let filtered: Vec<String> = v
                            .all_list
                            .iter()
                            .filter(|p| favs.contains(&p.trim().to_ascii_lowercase()))
                            .cloned()
                            .collect();
                        if filtered.is_empty() {
                            v.say("No favorited photos in this folder (press Ctrl+D to favorite)");
                        } else {
                            v.fav_only = true;
                            v.list = filtered;
                            v.go(0);
                            v.say(&format!("Showing {} favorite(s)", v.list.len()));
                        }
                    } else {
                        v.fav_only = false;
                        if !v.all_list.is_empty() {
                            let cur = v.list.get(v.idx).cloned();
                            v.list = v.all_list.clone();
                            let next = cur
                                .and_then(|c| v.list.iter().position(|x| x == &c))
                                .unwrap_or(0);
                            v.go(next);
                        }
                        v.say("Showing all photos in folder");
                    }
                }
                C_SORT_NAME | C_SORT_DATE | C_SORT_SIZE => {
                    let mode = match id {
                        C_SORT_DATE => super::SortMode::DateDesc,
                        C_SORT_SIZE => super::SortMode::SizeDesc,
                        _ => super::SortMode::Name,
                    };
                    let cur = v.list.get(v.idx).cloned();
                    super::sort_photo_list(&mut v.list, mode);
                    if !v.all_list.is_empty() {
                        super::sort_photo_list(&mut v.all_list, mode);
                    }
                    v.sort_mode = mode;
                    let next = cur
                        .and_then(|c| v.list.iter().position(|x| x == &c))
                        .unwrap_or(0);
                    v.go(next);
                    let msg = match mode {
                        super::SortMode::DateDesc => "Sorted by Date (newest first)",
                        super::SortMode::SizeDesc => "Sorted by Size (largest first)",
                        super::SortMode::Name => "Sorted by Name (A–Z)",
                    };
                    v.say(msg);
                }
                _ => {}
            });
        }
    }
}

/// Accurate right-click context menu for Gallery mode, operating on the EXACT tile under the cursor.
fn gallery_menu(h: HWND, pt: POINT, gi: Option<usize>) {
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
            add(G_DEL, "Delete");
        } else {
            add(G_REFRESH, "Refresh gallery");
            add(G_ADD_DIR, "Add folder...");
            add(G_OPEN_FILE, "Open picture...");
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
            _ => {}
        }
    }
}

/// Context menu (right click) or the "See more" menu, at screen point `pt`.
fn menu(h: HWND, pt: POINT, more: bool) {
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

fn mouse_xy(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32)
}

fn key_cmd(vk: u16, ctrl: bool, shift: bool) -> Option<u32> {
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
        VK_O => C_OPEN,
        VK_P => C_PRINT,
        VK_E => C_EDIT,
        VK_B => C_BACKGROUND,
        VK_I => C_INFO,
        VK_W => C_CLOSE,
        _ => return None,
    })
}

fn held(k: VIRTUAL_KEY) -> bool {
    // SAFETY: reads this thread's keyboard state.
    unsafe { GetKeyState(k.0 as i32) < 0 }
}

unsafe extern "system" fn wnd_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY (whole function): messages for a window owned by this thread.
    unsafe {
        match m {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                with(|v| gfx::paint(v, dc));
                let _ = EndPaint(h, &ps);
                return LRESULT(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_SIZE => {
                if wp.0 as u32 == SIZE_MINIMIZED {
                    with(|v| {
                        v.bmp = None;
                        v.edit_bmp = None;
                        v.cur = None;
                        v.cache.clear();
                        v.cache.shrink_to_fit();
                        v.edit_filter_bmps.clear();
                        v.edit_filter_bmps.shrink_to_fit();
                        v.thumb_bmps.clear();
                        v.thumb_bmps.shrink_to_fit();
                        v.thumb_lru.clear();
                        v.thumb_lru.shrink_to_fit();
                        v.gallery_thumbs_requested.clear();
                        v.gfx.lost();
                        v.hide_timers();
                    });
                    crate::log::trim_heaps();
                    windows::Win32::System::Com::CoFreeUnusedLibraries();
                    return LRESULT(0);
                }
                let (w, ht) = ((lp.0 & 0xFFFF) as u32, ((lp.0 >> 16) & 0xFFFF) as u32);
                with(|v| {
                    v.gfx.resize(w, ht);
                    if !v.gallery_mode && v.cur.is_none() && !v.list.is_empty() {
                        let idx = v.idx;
                        v.go(idx);
                    }
                    v.layout_zoom();
                    v.show_timers();
                    v.redraw();
                });
            }
            WM_DPICHANGED => {
                let dpi = (wp.0 & 0xFFFF) as f32;
                with(|v| v.scale = dpi.max(96.0) / 96.0);
                let r = &*(lp.0 as *const RECT);
                let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                return LRESULT(0);
            }
            WM_GETMINMAXINFO => {
                let mi = &mut *(lp.0 as *mut MINMAXINFO);
                let s = GetDpiForWindow(h).max(96) as i32;
                mi.ptMinTrackSize = POINT { x: 500 * s / 96, y: 360 * s / 96 };
                return LRESULT(0);
            }
            x if x == WM_DECODED => {
                if let Some(d) = super::img::DECODED.take(h, lp) {
                    with(|v| v.decoded(d));
                }
                return LRESULT(0);
            }
            x if x == WM_GALLERY_SCANNED => {
                if let Some(items) = super::img::SCANNED.take(h, lp) {
                    with(|v| v.set_gallery_items(items));
                }
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                let (x, y) = mouse_xy(lp);
                let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut tme);
                with(|v| {
                    let a = v.area();
                    let was_in = gfx::inside(&a, v.mouse.0 as f32, v.mouse.1 as f32);
                    let moved = v.mouse != (x, y);
                    v.mouse = (x, y);
                    if v.gal_scroll_drag {
                        let tr = v.gal_scroll_track;
                        let span = (tr.bottom - tr.top).max(1.0);
                        let frac = ((y as f32 - tr.top) / span).clamp(0.0, 1.0);
                        v.gallery_scroll = frac * v.gallery_max_scroll;
                        v.redraw();
                        return;
                    }
                    if let Some((key, sr, min_v, max_v)) = v.edit_drag_slider {
                        let tw = (sr.right - sr.left - 8.0 * v.scale).max(1.0);
                        let frac = ((x as f32 - (sr.left + 4.0 * v.scale)) / tw).clamp(0.0, 1.0);
                        let next_v = (min_v as f32 + frac * (max_v - min_v) as f32).round() as i32;
                        if v.edit_params.get(key) != next_v {
                            v.edit_params.set(key, next_v);
                            v.edit_dirty_bmp = true;
                            v.redraw();
                        }
                        return;
                    }
                    if let Some((handle, start, orig)) = v.edit_crop_drag {
                        if let Some(ir) = v.img_screen_rect() {
                            let iw = (ir.right - ir.left).max(1.0);
                            let ih = (ir.bottom - ir.top).max(1.0);
                            let dx = (x as f32 - start.0) / iw;
                            let dy = (y as f32 - start.1) / ih;
                            let min_s = 0.05f32;
                            let [mut l, mut t, mut r, mut b] = orig;
                            match handle {
                                super::CropHandle::Left => {
                                    l = (orig[0] + dx).clamp(0.0, orig[2] - min_s);
                                }
                                super::CropHandle::Right => {
                                    r = (orig[2] + dx).clamp(orig[0] + min_s, 1.0);
                                }
                                super::CropHandle::Top => {
                                    t = (orig[1] + dy).clamp(0.0, orig[3] - min_s);
                                }
                                super::CropHandle::Bottom => {
                                    b = (orig[3] + dy).clamp(orig[1] + min_s, 1.0);
                                }
                                super::CropHandle::TopLeft => {
                                    l = (orig[0] + dx).clamp(0.0, orig[2] - min_s);
                                    t = (orig[1] + dy).clamp(0.0, orig[3] - min_s);
                                }
                                super::CropHandle::TopRight => {
                                    r = (orig[2] + dx).clamp(orig[0] + min_s, 1.0);
                                    t = (orig[1] + dy).clamp(0.0, orig[3] - min_s);
                                }
                                super::CropHandle::BottomLeft => {
                                    l = (orig[0] + dx).clamp(0.0, orig[2] - min_s);
                                    b = (orig[3] + dy).clamp(orig[1] + min_s, 1.0);
                                }
                                super::CropHandle::BottomRight => {
                                    r = (orig[2] + dx).clamp(orig[0] + min_s, 1.0);
                                    b = (orig[3] + dy).clamp(orig[1] + min_s, 1.0);
                                }
                                super::CropHandle::Move => {
                                    let w_box = orig[2] - orig[0];
                                    let h_box = orig[3] - orig[1];
                                    l = (orig[0] + dx).clamp(0.0, (1.0 - w_box).max(0.0));
                                    t = (orig[1] + dy).clamp(0.0, (1.0 - h_box).max(0.0));
                                    r = l + w_box;
                                    b = t + h_box;
                                }
                            }
                            v.edit_params.crop_norm = [l, t, r, b];
                            if handle != super::CropHandle::Move {
                                v.edit_params.crop_preset = 0;
                            }
                            v.redraw();
                        }
                        return;
                    }
                    if let Some((start, _)) = v.crop_drag {
                        let (mut fx, mut fy) = (x as f32, y as f32);
                        if let Some(ir) = v.img_screen_rect() {
                            fx = fx.clamp(ir.left, ir.right);
                            fy = fy.clamp(ir.top, ir.bottom);
                        }
                        v.crop_drag = Some((start, (fx, fy)));
                        v.redraw();
                        return;
                    }
                    if let Some((sx, sy, px, py)) = v.drag {
                        v.pan = (px + (x - sx) as f32, py + (y - sy) as f32);
                        v.layout_zoom();
                        v.redraw();
                        return;
                    }
                    let hot = v.hit_at(x as f32, y as f32);
                    if hot != v.hot {
                        v.hot = hot;
                        v.tip = hot.map(|t| (t, Instant::now()));
                        if hot.is_some() {
                            v.kill(T_TIP);
                            let _ = SetTimer(Some(h), T_TIP, 520, None);
                        }
                        v.redraw();
                    }
                    if was_in != gfx::inside(&a, x as f32, y as f32) {
                        v.redraw();
                    }
                    if moved {
                        v.poke_bar();
                    }
                });
            }
            WM_MOUSELEAVE => {
                with(|v| {
                    v.mouse = (-1, -1);
                    v.hot = None;
                    v.tip = None;
                    v.redraw();
                });
            }
            WM_LBUTTONDOWN => {
                let (x, y) = mouse_xy(lp);
                let _ = SetFocus(Some(h));
                with(|v| {
                    if let Some(hit) = v.hit_at(x as f32, y as f32) {
                        if hit == Hit::GalScrollbar {
                            v.gal_scroll_drag = true;
                            let tr = v.gal_scroll_track;
                            let span = (tr.bottom - tr.top).max(1.0);
                            let frac = ((y as f32 - tr.top) / span).clamp(0.0, 1.0);
                            v.gallery_scroll = frac * v.gallery_max_scroll;
                            SetCapture(h);
                            v.redraw();
                            return;
                        }
                        if let Hit::EditSlider(key) = hit {
                            if let Some((sr, _)) = v.hits.iter().find(|(_, hh)| *hh == hit).copied() {
                                let (min_v, max_v) = if key == super::edit::AdjustKey::Straighten {
                                    (-45, 45)
                                } else {
                                    super::edit::ADJUST_ROWS
                                        .iter()
                                        .find(|r| r.0 == key)
                                        .map(|r| (r.2, r.3))
                                        .unwrap_or((0, 100))
                                };
                                let tw = (sr.right - sr.left - 8.0 * v.scale).max(1.0);
                                let frac = ((x as f32 - (sr.left + 4.0 * v.scale)) / tw).clamp(0.0, 1.0);
                                let next_v = (min_v as f32 + frac * (max_v - min_v) as f32).round() as i32;
                                v.edit_params.set(key, next_v);
                                v.edit_dirty_bmp = true;
                                v.edit_drag_slider = Some((key, sr, min_v, max_v));
                                SetCapture(h);
                                v.redraw();
                                return;
                            }
                        }
                        v.pressed = Some(hit);
                        v.tip = None;
                        SetCapture(h);
                        v.redraw();
                    } else if v.edit_mode && v.edit_tab == super::edit::EditTab::Crop {
                        if let Some(handle) = v.crop_handle_at(x as f32, y as f32) {
                            let orig = v.edit_params.crop_norm;
                            v.edit_crop_drag = Some((handle, (x as f32, y as f32), orig));
                            SetCapture(h);
                            v.redraw();
                        }
                    } else if v.crop_mode && gfx::inside(&v.area(), x as f32, y as f32) {
                        if let Some(ir) = v.img_screen_rect() {
                            let fx = (x as f32).clamp(ir.left, ir.right);
                            let fy = (y as f32).clamp(ir.top, ir.bottom);
                            v.crop_drag = Some(((fx, fy), (fx, fy)));
                            v.crop_rect = None;
                            SetCapture(h);
                            v.redraw();
                        }
                    } else if gfx::inside(&v.area(), x as f32, y as f32) && v.pannable() {
                        v.drag = Some((x, y, v.pan.0, v.pan.1));
                        SetCapture(h);
                    }
                });
            }
            WM_LBUTTONUP => {
                let (x, y) = mouse_xy(lp);
                let _ = ReleaseCapture();
                let click = with(|v| {
                    let was = v.pressed.take();
                    v.drag = None;
                    v.gal_scroll_drag = false;
                    v.edit_drag_slider = None;
                    v.edit_crop_drag = None;
                    if let Some((a, b)) = v.crop_drag.take() {
                        let r = gfx::rect(a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1));
                        if r.right - r.left >= 4.0 && r.bottom - r.top >= 4.0 {
                            v.crop_rect = Some(r);
                        }
                    }
                    v.redraw();
                    let now = v.hit_at(x as f32, y as f32);
                    let r = v.hits.iter().find(|(_, x)| Some(*x) == was).map(|(r, _)| *r);
                    match (was, now) {
                        (Some(a), Some(b)) if a == b => Some((a, r)),
                        _ => None,
                    }
                })
                .flatten();
                if let Some((hit, r)) = click {
                    match hit {
                        Hit::Film(i) => {
                            with(|v| v.go(i));
                        }
                        Hit::BackToGallery => {
                            with(|v| v.enter_gallery());
                        }
                        Hit::GalTab(tab) => {
                            with(|v| {
                                v.gallery_tab = tab;
                                v.gallery_scroll = 0.0;
                                v.title();
                                v.redraw();
                            });
                        }
                        Hit::GalItem(gi) => {
                            if held(VK_CONTROL) {
                                with(|v| {
                                    if let Some(pos) = v.gallery_selected.iter().position(|&x| x == gi) {
                                        v.gallery_selected.remove(pos);
                                    } else {
                                        v.gallery_selected.push(gi);
                                    }
                                    v.redraw();
                                });
                            } else {
                                with(|v| {
                                    v.gallery_selected.clear();
                                    v.open_from_gallery(gi);
                                });
                            }
                        }
                        Hit::GalCompare => {
                            with(|v| {
                                if v.gallery_selected.len() == 2 {
                                    let p0 = v.gallery_items.get(v.gallery_selected[0]).map(|x| x.path.clone());
                                    let p1 = v.gallery_items.get(v.gallery_selected[1]).map(|x| x.path.clone());
                                    if let (Some(a), Some(b)) = (p0, p1) {
                                        v.compare_paths = vec![a, b];
                                        v.compare_mode = true;
                                        v.redraw();
                                    }
                                }
                            });
                        }
                        Hit::CompareClose => {
                            with(|v| {
                                v.compare_mode = false;
                                v.compare_paths.clear();
                                v.redraw();
                            });
                        }
                        Hit::QuickLookClose => {
                            with(|v| {
                                v.quick_look_idx = None;
                                v.redraw();
                            });
                        }
                        Hit::UndoDelete => {
                            let path = with(|v| v.last_deleted.take().map(|(p, _)| p)).flatten();
                            if let Some(p) = path {
                                if actions::restore_from_recycle_bin(&p) {
                                    with(|v| {
                                        v.start_gallery_scan();
                                        v.say("Restored photo from Recycle Bin");
                                    });
                                } else {
                                    say("Could not restore from Recycle Bin");
                                }
                            }
                        }
                        Hit::GalScrollbar => {}
                        Hit::GalFav(gi) => {
                            with(|v| v.toggle_gallery_fav(gi));
                        }
                        Hit::GalDel(gi) => {
                            let path = with(|v| v.gallery_items.get(gi).map(|x| x.path.clone())).flatten();
                            if let Some(p) = path {
                                if actions::confirm_delete(h, super::img::name_of(&p)) {
                                    match actions::delete(h, &p) {
                                        Ok(true) => {
                                            with(|v| {
                                                v.last_deleted = Some((p.clone(), Instant::now()));
                                                v.removed(&p);
                                            });
                                        }
                                        Ok(false) => {}
                                        Err(e) => say(&e),
                                    }
                                }
                            }
                        }
                        Hit::GalSort => {
                            with(|v| v.cycle_gallery_sort());
                        }
                        Hit::GalFit => {
                            with(|v| {
                                v.gallery_view = (v.gallery_view + 1) % 3;
                                v.gallery_fit = v.gallery_view == 1;
                                v.redraw();
                            });
                        }
                        Hit::GalTileSize => {
                            with(|v| {
                                let next = (v.gallery_tile_sz + 1) % 3;
                                v.set_gallery_tile_size(next);
                            });
                        }
                        Hit::GalRefresh => {
                            with(|v| v.start_gallery_scan());
                        }
                        Hit::GalAddFolder => {
                            if let Some(dir) = actions::open_folder_dialog(h) {
                                with(|v| v.add_gallery_folder(dir));
                            }
                        }
                        Hit::EditCancel => {
                            with(|v| v.exit_edit());
                        }
                        Hit::EditReset => {
                            with(|v| {
                                v.edit_params = super::edit::EditParams::default();
                                v.edit_dirty_bmp = true;
                                v.layout_zoom();
                                v.say("Edits reset");
                            });
                        }
                        Hit::EditTab(tab) => {
                            with(|v| {
                                v.edit_tab = tab;
                                v.edit_panel_scroll = 0.0;
                                v.redraw();
                            });
                        }
                        Hit::EditRotate => {
                            with(|v| {
                                v.edit_params.rot = (v.edit_params.rot + 1) % 4;
                                v.fit = true;
                                v.layout_zoom();
                                v.redraw();
                            });
                        }
                        Hit::EditFlipH => {
                            with(|v| {
                                v.edit_params.flip_h = !v.edit_params.flip_h;
                                v.redraw();
                            });
                        }
                        Hit::EditFlipV => {
                            with(|v| {
                                v.edit_params.flip_v = !v.edit_params.flip_v;
                                v.redraw();
                            });
                        }
                        Hit::EditStripExif => {
                            with(|v| {
                                v.edit_params.strip_exif = !v.edit_params.strip_exif;
                                v.redraw();
                            });
                        }
                        Hit::EditCropPreset(preset) => {
                            with(|v| {
                                if let Some((dw, dh)) = v.disp() {
                                    v.edit_params.apply_crop_preset(preset, dw, dh);
                                    v.redraw();
                                }
                            });
                        }
                        Hit::EditSliderReset(key) => {
                            with(|v| {
                                let def = if key == super::edit::AdjustKey::FilterIntensity { 100 } else { 0 };
                                v.edit_params.set(key, def);
                                v.edit_dirty_bmp = true;
                                v.redraw();
                            });
                        }
                        Hit::EditFilter(idx) => {
                            with(|v| {
                                v.edit_params.filter = idx;
                                v.edit_dirty_bmp = true;
                                v.redraw();
                            });
                        }
                        Hit::EditSave | Hit::EditSaveCopy => {
                            let save_copy = hit == Hit::EditSaveCopy;
                            let req = with(|v| {
                                let p = v.path()?.to_string();
                                let orient = v.shown()?.orient;
                                Some((p, orient, v.edit_params.clone()))
                            })
                            .flatten();
                            if let Some((p, orient, params)) = req {
                                match super::edit::save_edited_file(&p, orient, &params, save_copy) {
                                    Ok(saved) => {
                                        with(|v| {
                                            v.exit_edit();
                                            v.rot = 0;
                                            v.cache.retain(|c| c.path != p && c.path != saved);
                                            v.thumb_bmps.remove(&p);
                                            v.thumb_bmps.remove(&saved);
                                            v.gallery_thumbs_requested.remove(&p);
                                            v.gallery_thumbs_requested.remove(&saved);
                                            v.open(&saved);
                                            v.say(if save_copy { "Saved edited copy" } else { "Saved changes" });
                                        });
                                    }
                                    Err(e) => say(&e),
                                }
                            }
                        }
                        Hit::EditSlider(_) => {}
                        _ => {
                            let at = r.map(|r| {
                                let mut p = POINT { x: r.right as i32, y: r.bottom as i32 };
                                let _ = ClientToScreen(h, &mut p);
                                p
                            });
                            command(h, hit_cmd(hit), at);
                        }
                    }
                }
            }
            WM_LBUTTONDBLCLK => {
                let (x, y) = mouse_xy(lp);
                with(|v| {
                    if v.hit_at(x as f32, y as f32).is_some() || !gfx::inside(&v.area(), x as f32, y as f32) {
                        return;
                    }
                    if v.fit {
                        let target = if (v.fit_zoom() - 1.0).abs() < 0.01 { 2.0 } else { 1.0 };
                        v.zoom_at(target, x as f32, y as f32);
                    } else {
                        v.set_fit();
                    }
                });
            }
            WM_RBUTTONUP => {
                let (cx, cy) = mouse_xy(lp);
                let mut pt = POINT { x: cx, y: cy };
                let _ = ClientToScreen(h, &mut pt);
                let gal_hit = with(|v| {
                    if !v.gallery_mode {
                        return None;
                    }
                    let gi = match v.hit_at(cx as f32, cy as f32) {
                        Some(Hit::GalItem(i)) | Some(Hit::GalFav(i)) | Some(Hit::GalDel(i)) => Some(i),
                        _ => None,
                    };
                    Some(gi)
                })
                .flatten();
                if let Some(gi) = gal_hit {
                    gallery_menu(h, pt, gi);
                } else {
                    menu(h, pt, false);
                }
                return LRESULT(0);
            }
            WM_CONTEXTMENU => {
                // Shift+F10 / menu key: open at the picture center.
                if lp.0 == -1 {
                    if let Some(a) = with(|v| v.area()) {
                        let mut pt = POINT { x: ((a.left + a.right) / 2.0) as i32, y: ((a.top + a.bottom) / 2.0) as i32 };
                        let _ = ClientToScreen(h, &mut pt);
                        menu(h, pt, false);
                    }
                }
                return LRESULT(0);
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32;
                let mut pt = POINT { x: mouse_xy(lp).0, y: mouse_xy(lp).1 };
                let _ = ScreenToClient(h, &mut pt);
                with(|v| {
                    if v.gallery_mode {
                        let (cw, _) = v.client();
                        let side_w = if cw >= 620.0 * v.scale { 202.0 * v.scale } else { 0.0 };
                        if side_w > 0.0 && (pt.x as f32) < side_w {
                            v.gallery_side_scroll =
                                (v.gallery_side_scroll - delta * 0.55 * v.scale).clamp(0.0, v.gallery_side_max_scroll);
                            v.redraw();
                        } else if held(VK_CONTROL) {
                            let next = if delta > 0.0 {
                                (v.gallery_tile_sz + 1).min(2)
                            } else {
                                v.gallery_tile_sz.saturating_sub(1)
                            };
                            v.set_gallery_tile_size(next);
                        } else {
                            v.gallery_scroll = (v.gallery_scroll - delta * 0.7 * v.scale).clamp(0.0, v.gallery_max_scroll);
                            v.redraw();
                        }
                    } else if v.edit_mode {
                        let (cw, _) = v.client();
                        if (pt.x as f32) >= cw - gfx::EDIT_PANEL_W * v.scale {
                            v.edit_panel_scroll =
                                (v.edit_panel_scroll - delta * 0.55 * v.scale).clamp(0.0, v.edit_panel_max_scroll);
                            v.redraw();
                        } else {
                            let f = 1.2f32.powf(delta / 120.0);
                            v.zoom_step(f, Some((pt.x as f32, pt.y as f32)));
                        }
                    } else {
                        let f = 1.2f32.powf(delta / 120.0);
                        v.zoom_step(f, Some((pt.x as f32, pt.y as f32)));
                    }
                });
                return LRESULT(0);
            }
            WM_XBUTTONUP => {
                let back = ((wp.0 >> 16) & 0xFFFF) as u16 == 1;
                command(h, if back { C_PREV } else { C_NEXT }, None);
                return LRESULT(1);
            }
            WM_SETCURSOR => {
                if (lp.0 & 0xFFFF) as u32 == HTCLIENT {
                    let c = with(|v| {
                        if v.full && !v.bar_visible() && v.drag.is_none() {
                            return Some(None);
                        }
                        let (x, y) = (v.mouse.0 as f32, v.mouse.1 as f32);
                        if let Some(ch) = v.edit_crop_drag.map(|(h, ..)| h).or_else(|| v.crop_handle_at(x, y)) {
                            let cur = match ch {
                                super::CropHandle::Left | super::CropHandle::Right => IDC_SIZEWE,
                                super::CropHandle::Top | super::CropHandle::Bottom => IDC_SIZENS,
                                super::CropHandle::TopLeft | super::CropHandle::BottomRight => IDC_SIZENWSE,
                                super::CropHandle::TopRight | super::CropHandle::BottomLeft => IDC_SIZENESW,
                                super::CropHandle::Move => IDC_SIZEALL,
                            };
                            return Some(Some(cur));
                        }
                        let pan = v.drag.is_some() || (v.hit_at(x, y).is_none() && gfx::inside(&v.area(), x, y) && v.pannable());
                        Some(Some(if pan { IDC_HAND } else { IDC_ARROW }))
                    })
                    .flatten();
                    if let Some(c) = c {
                        SetCursor(c.and_then(|id| LoadCursorW(None, id).ok()));
                        return LRESULT(1);
                    }
                }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let vk = wp.0 as u16;
                // Gallery Quick Look (`Space`) & Enter from Quick Look.
                if m == WM_KEYDOWN && VIRTUAL_KEY(vk) == VK_SPACE {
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
                        return LRESULT(0);
                    }
                }
                if m == WM_KEYDOWN && VIRTUAL_KEY(vk) == VK_RETURN {
                    let ql = with(|v| v.quick_look_idx.take()).flatten();
                    if let Some(gi) = ql {
                        with(|v| v.open_from_gallery(gi));
                        return LRESULT(0);
                    }
                }
                // `Ctrl+Z` Undo Delete from Recycle Bin when an undo toast is active.
                if m == WM_KEYDOWN && held(VK_CONTROL) && VIRTUAL_KEY(vk) == VK_Z {
                    let undo_path = with(|v| {
                        let ok = v.last_deleted.as_ref().is_some_and(|(_, at)| at.elapsed().as_secs() < 6);
                        if ok { v.last_deleted.take().map(|(p, _)| p) } else { None }
                    })
                    .flatten();
                    if let Some(p) = undo_path {
                        if actions::restore_from_recycle_bin(&p) {
                            with(|v| {
                                v.start_gallery_scan();
                                v.say("Restored photo from Recycle Bin");
                            });
                        } else {
                            say("Could not restore from Recycle Bin");
                        }
                        return LRESULT(0);
                    }
                }
                if m == WM_KEYDOWN && VIRTUAL_KEY(vk) == VK_OEM_5 {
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
                        return LRESULT(0);
                    }
                }
                if m == WM_SYSKEYDOWN {
                    if VIRTUAL_KEY(vk) == VK_RETURN {
                        command(h, C_INFO, None);
                        return LRESULT(0);
                    }
                } else if let Some(c) = key_cmd(vk, held(VK_CONTROL), held(VK_SHIFT)) {
                    command(h, c, None);
                    return LRESULT(0);
                }
            }
            WM_KEYUP => {
                if VIRTUAL_KEY(wp.0 as u16) == VK_OEM_5 {
                    with(|v| {
                        if v.edit_compare_orig {
                            v.edit_compare_orig = false;
                            v.redraw();
                        }
                    });
                    return LRESULT(0);
                }
            }
            WM_SYSCHAR if wp.0 == 13 => return LRESULT(0),
            WM_TIMER => {
                match wp.0 {
                    T_SLIDE => {
                        with(|v| v.step(true));
                    }
                    T_FADE => {
                        with(|v| v.fade_tick());
                    }
                    T_ANIM => {
                        with(|v| v.anim_tick());
                    }
                    T_BAR => {
                        with(|v| {
                            let over_bar = v.mouse.1 >= 0 && (v.mouse.1 as f32) < gfx::BAR * v.scale && !v.slideshow;
                            if over_bar {
                                v.bar_until = Some(Instant::now() + std::time::Duration::from_millis(1500));
                            } else if !v.bar_visible() {
                                v.bar_until = None;
                                v.kill(T_BAR);
                                v.redraw();
                            }
                        });
                    }
                    T_TOAST | T_TIP | T_LOAD => {
                        let _ = KillTimer(Some(h), wp.0);
                        with(|v| v.redraw());
                    }
                    _ => {}
                }
                return LRESULT(0);
            }
            WM_DROPFILES => {
                let drop = HDROP(wp.0 as *mut _);
                let mut buf = [0u16; 1024];
                let n = DragQueryFileW(drop, 0, Some(&mut buf)) as usize;
                DragFinish(drop);
                if n > 0 {
                    let p = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
                    with(|v| v.open(&p));
                }
                return LRESULT(0);
            }
            WM_SETTINGCHANGE => {
                let s = if lp.0 != 0 { PCWSTR(lp.0 as *const u16).to_string().unwrap_or_default() } else { String::new() };
                if s == "ImmersiveColorSet" {
                    retheme(h);
                }
            }
            WM_CLOSE => {
                save_window(h);
                let _ = DestroyWindow(h);
                return LRESULT(0);
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                return LRESULT(0);
            }
            _ => {
                if m == settings_msg() {
                    retheme(h);
                    return LRESULT(0);
                }
            }
        }
        DefWindowProcW(h, m, wp, lp)
    }
}

fn settings_msg() -> u32 {
    thread_local! { static ID: u32 = app_frame::settings_msg(); }
    ID.with(|x| *x)
}

pub fn run() -> i32 {
    let arg = std::env::args().skip(1).find(|a| !a.starts_with('-') && !a.starts_with('/') || std::path::Path::new(a).exists());
    // SAFETY: standard Win32 process and window initialization on the UI thread.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = OleInitialize(None);
        let Ok(hinst) = GetModuleHandleW(None) else { return 1 };
        let (big, small) = crate::app_frame::load_app_icons();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            hIcon: big,
            hIconSm: small,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let Some(gfx) = gfx::Gfx::new() else { return 1 };
        let Ok(h) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            w!("Photos"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            None,
            None,
            Some(hinst.into()),
            None,
        ) else {
            return 1;
        };
        let scale = GetDpiForWindow(h).max(96) as f32 / 96.0;
        let dark = want_dark();
        apply_frame(h, dark, true);
        menu_theme(dark);
        VIEW.with(|v| *v.borrow_mut() = Some(View::new(h, scale, dark, gfx)));
        DragAcceptFiles(h, true);
        crate::guide::on(h, "photos");
        if !restore_window(h) {
            let (ww, wh) = ((1100.0 * scale) as i32, (740.0 * scale) as i32);
            let mut work = RECT::default();
            let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut RECT as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            let x = work.left + ((work.right - work.left) - ww).max(0) / 2;
            let y = work.top + ((work.bottom - work.top) - wh).max(0) / 2;
            let _ = SetWindowPos(h, None, x, y, ww, wh, SWP_NOZORDER);
            app_frame::show_first(h);
        }
        if let Some(p) = arg {
            with(|v| v.open(&p));
        } else {
            with(|v| v.enter_gallery());
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        VIEW.with(|v| v.borrow_mut().take());
        let _ = DestroyIcon(big);
        let _ = DestroyIcon(small);
        0
    }
}
