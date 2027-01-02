//! What can be done in Photos. The toolbar, the menus and the keys all end up in `command`.

use std::rc::Rc;
use std::time::Instant;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;
use super::actions;
use super::img::Decoded;
use super::{Hit, T_FADE};
use super::menus::menu;
use super::win::*;

// Commands (toolbar, menus, and keys all end up here).
pub(super) const C_OPEN: u32 = 1;
pub(super) const C_COPY: u32 = 2;
pub(super) const C_COPY_PATH: u32 = 3;
pub(super) const C_BACKGROUND: u32 = 4;
pub(super) const C_SHOW_FOLDER: u32 = 5;
pub(super) const C_OPEN_WITH: u32 = 6;
pub(super) const C_EDIT: u32 = 7;
pub(super) const C_PRINT: u32 = 8;
pub(super) const C_ROTATE: u32 = 9;
pub(super) const C_DELETE: u32 = 10;
pub(super) const C_INFO: u32 = 11;
pub(super) const C_SLIDESHOW: u32 = 12;
pub(super) const C_FULL: u32 = 13;
pub(super) const C_FIT: u32 = 14;
pub(super) const C_ACTUAL: u32 = 15;
pub(super) const C_ZOOM_IN: u32 = 16;
pub(super) const C_ZOOM_OUT: u32 = 17;
pub(super) const C_PREV: u32 = 18;
pub(super) const C_NEXT: u32 = 19;
pub(super) const C_FIRST: u32 = 20;
pub(super) const C_LAST: u32 = 21;
pub(super) const C_MORE: u32 = 22;
pub(super) const C_ESC: u32 = 23;
pub(super) const C_CLOSE: u32 = 24;
pub(super) const C_FIT_TOGGLE: u32 = 25;
pub(super) const C_LOCKSCREEN: u32 = 26;
pub(super) const C_SAVE_ROT: u32 = 27;
pub(super) const C_FILMSTRIP: u32 = 28;
pub(super) const C_CROP: u32 = 29;
pub(super) const C_CROP_APPLY: u32 = 30;
pub(super) const C_FAV_TOGGLE: u32 = 31;
pub(super) const C_FAV_FILTER: u32 = 32;
pub(super) const C_SORT_NAME: u32 = 33;
pub(super) const C_SORT_DATE: u32 = 34;
pub(super) const C_SORT_SIZE: u32 = 35;
pub(super) const C_OCR: u32 = 36;
pub(super) const C_NEW_CLIPBOARD: u32 = 37;
pub(super) const C_EXPORT_OPEN: u32 = 38;
pub(super) const C_BATCH_PNG: u32 = 39;
pub(super) const C_BATCH_JPG: u32 = 40;
pub(super) const C_BATCH_PDF: u32 = 41;

pub(super) fn set_slideshow(h: HWND, on: bool) {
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

pub(super) fn hit_cmd(hit: Hit) -> u32 {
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
        | Hit::EditCropShape(_)
        | Hit::EditAutoLevels
        | Hit::EditRemoveBg
        | Hit::EditInstantAlpha
        | Hit::EditClearCutout
        | Hit::EditExportFmt(_)
        | Hit::EditExportUnit(_)
        | Hit::EditExportDpi(_)
        | Hit::EditExportScale(_)
        | Hit::EditExportRun
        | Hit::EditMarkupTool(_)
        | Hit::EditMarkupUndo
        | Hit::EditSlider(_)
        | Hit::EditSliderReset(_)
        | Hit::EditFilter(_)
        | Hit::AnimToggle
        | Hit::AnimPrev
        | Hit::AnimNext
        | Hit::ExportFrame => 0,
    }
}

/// Current path and decoded picture (cloned so actions run without holding the view).
pub(super) fn current() -> Option<(String, Option<Rc<Decoded>>)> {
    with(|v| v.path().map(|p| (p.to_string(), v.shown().cloned()))).flatten()
}

pub(super) fn say(s: &str) {
    with(|v| v.say(s));
}

pub(super) fn command(h: HWND, id: u32, at: Option<POINT>) {
    match id {
        C_OPEN => {
            if let Some(p) = actions::open_dialog(h) {
                with(|v| v.open(&p));
            }
        }
        C_NEW_CLIPBOARD => {
            match actions::clipboard_to_temp_png() {
                Ok(p) => {
                    with(|v| {
                        v.open(&p);
                        v.say("Opened image from clipboard");
                    });
                }
                Err(e) => say(&e),
            }
        }
        C_EXPORT_OPEN => {
            with(|v| {
                if v.shown().is_some() {
                    if !v.edit_mode {
                        v.enter_edit();
                    }
                    v.edit_tab = super::edit::EditTab::Export;
                    v.edit_panel_scroll = 0.0;
                    v.redraw();
                }
            });
        }
        C_BATCH_PNG | C_BATCH_JPG | C_BATCH_PDF => {
            let fmt = match id {
                C_BATCH_JPG => super::save::ExportFormat::Jpg,
                C_BATCH_PDF => super::save::ExportFormat::Pdf,
                _ => super::save::ExportFormat::Png,
            };
            let targets: Vec<String> = with(|v| {
                if v.gallery_mode && !v.gallery_selected.is_empty() {
                    v.gallery_selected
                        .iter()
                        .filter_map(|&gi| v.gallery_items.get(gi).map(|x| x.path.clone()))
                        .collect()
                } else if !v.list.is_empty() {
                    v.list.clone()
                } else {
                    v.filtered_gallery_indices()
                        .into_iter()
                        .take(50)
                        .filter_map(|gi| v.gallery_items.get(gi).map(|x| x.path.clone()))
                        .collect()
                }
            })
            .unwrap_or_default();
            match super::batch::batch_export(&targets, fmt, None, 0, 90) {
                Ok((cnt, out_dir)) => {
                    say(&format!("Batch exported {cnt} image(s) to _export"));
                    actions::show_in_folder(&out_dir.to_string_lossy());
                }
                Err(e) => say(&e),
            }
        }
        C_COPY => {
            let edit_req = with(|v| {
                if !v.edit_mode || !v.edit_params.has_pixel_edits() {
                    return None;
                }
                let p = v.path()?.to_string();
                let d = v.ensure_cur_pixels()?;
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
                    layers: Vec::new(),
                    thumb: Vec::new(),
                    tw: 0,
                    th: 0,
                    err: None,
                };
                say(if actions::copy(&p, Some(&edited)) { "Copied edited image" } else { "Couldn't copy" });
            } else if let Some((p, d)) = current() {
                let loaded = d
                    .filter(|x| !x.px.is_empty())
                    .or_else(|| super::img::decode_sync(&p).map(Rc::new));
                say(if actions::copy(&p, loaded.as_deref()) { "Copied" } else { "Couldn't copy" });
            }
        }
        C_OCR => {
            if let Some((p, d)) = current() {
                let loaded = d
                    .filter(|x| !x.px.is_empty())
                    .or_else(|| super::img::decode_sync(&p).map(Rc::new));
                if let Some(d) = loaded {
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
                let loaded = d.filter(|x| !x.px.is_empty()).or_else(|| {
                    if matches!(
                        super::img::ext_of(&p).as_str(),
                        "jpg" | "jpeg" | "jpe" | "jfif" | "png" | "bmp" | "dib" | "gif" | "tif" | "tiff"
                    ) {
                        None
                    } else {
                        super::img::decode_sync(&p).map(Rc::new)
                    }
                });
                match actions::set_background(&p, loaded.as_deref()) {
                    Ok(()) => say("Set as desktop background"),
                    Err(e) => say(&e),
                }
            }
        }
        C_LOCKSCREEN => {
            if let Some((p, d)) = current() {
                let loaded = d
                    .filter(|x| !x.px.is_empty())
                    .or_else(|| super::img::decode_sync(&p).map(Rc::new));
                match actions::set_lockscreen(&p, loaded.as_deref()) {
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

/// Brings a deleted picture back from the Recycle Bin.
pub(super) fn bring_back(p: &str) {
    if actions::restore_from_recycle_bin(p) {
        with(|v| {
            v.start_gallery_scan();
            v.say("Restored photo from Recycle Bin");
        });
    } else {
        say("Could not restore from Recycle Bin");
    }
}
