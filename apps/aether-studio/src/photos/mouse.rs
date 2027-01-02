//! The mouse in the window of Photos: over a picture, the gallery, and the editor.

use std::time::Instant;

use super::geom::{drag_crop, scroll_at, slider_at};
use super::win::{held, with};
use super::CropHandle;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use super::actions;
use super::{gfx, Hit, T_TIP};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use super::commands::{bring_back, command, hit_cmd, say};
use super::menus::{gallery_menu, menu};

/// The mouse moved to `x`, `y`: something is dragged, or something else lights up.
pub(super) fn moved(h: HWND, x: i32, y: i32) {
    // SAFETY: plain window calls on the thread of this window.
    unsafe {
        let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
        let _ = TrackMouseEvent(&mut tme);
        with(|v| {
            let a = v.area();
            let was_in = gfx::inside(&a, v.mouse.0 as f32, v.mouse.1 as f32);
            let moved = v.mouse != (x, y);
            v.mouse = (x, y);
            if v.gal_scroll_drag {
                v.gallery_scroll = scroll_at(&v.gal_scroll_track, y as f32, v.gallery_max_scroll);
                v.redraw();
                return;
            }
            if let Some((key, sr, min_v, max_v)) = v.edit_drag_slider {
                let next_v = slider_at(&sr, v.scale, x as f32, min_v, max_v);
                if v.edit_params.get(key) != next_v {
                    v.edit_params.set(key, next_v);
                    v.edit_dirty_bmp = true;
                    v.redraw();
                }
                return;
            }
            if let Some((start, _)) = v.edit_markup_drag {
                if let Some(ir) = v.img_screen_rect() {
                    let nx = ((x as f32 - ir.left) / (ir.right - ir.left).max(1.0)).clamp(0.0, 1.0);
                    let ny = ((y as f32 - ir.top) / (ir.bottom - ir.top).max(1.0)).clamp(0.0, 1.0);
                    v.edit_markup_drag = Some((start, (nx, ny)));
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
                    v.edit_params.crop_norm = drag_crop(handle, orig, dx, dy);
                    if handle != CropHandle::Move {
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
}

/// The left button went down.
pub(super) fn pressed(h: HWND, x: i32, y: i32) {
    // SAFETY: plain window calls on the thread of this window.
    unsafe {
        let _ = SetFocus(Some(h));
        let text_pick: Option<(f32, f32)> = with(|v| {
            if let Some(hit) = v.hit_at(x as f32, y as f32) {
                if hit == Hit::GalScrollbar {
                    v.gal_scroll_drag = true;
                    v.gallery_scroll = scroll_at(&v.gal_scroll_track, y as f32, v.gallery_max_scroll);
                    SetCapture(h);
                    v.redraw();
                    return None;
                }
                if let Hit::EditSlider(key) = hit {
                    if let Some((sr, _)) = v.hits.iter().find(|(_, hh)| *hh == hit).copied() {
                        let (_, min_v, max_v) = super::edit::slider_of(key);
                        let next_v = slider_at(&sr, v.scale, x as f32, min_v, max_v);
                        v.edit_params.set(key, next_v);
                        v.edit_dirty_bmp = true;
                        v.edit_drag_slider = Some((key, sr, min_v, max_v));
                        SetCapture(h);
                        v.redraw();
                        return None;
                    }
                }
                v.pressed = Some(hit);
                v.tip = None;
                SetCapture(h);
                v.redraw();
            } else if v.edit_mode && v.edit_instant_alpha_pick {
                if let Some(ir) = v.img_screen_rect() {
                    if x as f32 >= ir.left && x as f32 <= ir.right && y as f32 >= ir.top && y as f32 <= ir.bottom {
                        let nx = ((x as f32 - ir.left) / (ir.right - ir.left).max(1.0)).clamp(0.0, 1.0);
                        let ny = ((y as f32 - ir.top) / (ir.bottom - ir.top).max(1.0)).clamp(0.0, 1.0);
                        v.edit_params.instant_alpha_seed = Some((nx, ny));
                        v.edit_dirty_bmp = true;
                        v.say("Instant Alpha applied (adjust Tolerance or click another color)");
                        return None;
                    }
                }
            } else if v.edit_mode && v.edit_markup_tool != super::edit::MarkupTool::None {
                if let Some(ir) = v.img_screen_rect() {
                    if x as f32 >= ir.left && x as f32 <= ir.right && y as f32 >= ir.top && y as f32 <= ir.bottom {
                        let nx = ((x as f32 - ir.left) / (ir.right - ir.left).max(1.0)).clamp(0.0, 1.0);
                        let ny = ((y as f32 - ir.top) / (ir.bottom - ir.top).max(1.0)).clamp(0.0, 1.0);
                        if v.edit_markup_tool == super::edit::MarkupTool::Text {
                            return Some((nx, ny));
                        }
                        v.edit_markup_drag = Some(((nx, ny), (nx, ny)));
                        SetCapture(h);
                        v.redraw();
                        return None;
                    }
                }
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
            None
        })
        .flatten();
        if let Some((nx, ny)) = text_pick {
            if let Some(txt) = crate::app_frame::prompt_text(h, "Add Text Markup", "Label:", "") {
                let clean = txt.trim().to_string();
                if !clean.is_empty() {
                    with(|v| {
                        v.edit_params.markups.push(super::edit::PhotoMarkup::Text {
                            x: nx,
                            y: ny,
                            text: clean,
                            color: (244, 63, 94),
                        });
                        v.edit_dirty_bmp = true;
                        v.say("Text markup added");
                    });
                }
            }
        }
    }
}

/// The left button came up.
pub(super) fn released(h: HWND, x: i32, y: i32) {
    // SAFETY: plain window calls on the thread of this window.
    unsafe {
        let _ = ReleaseCapture();
        let click = with(|v| {
            let was = v.pressed.take();
            v.drag = None;
            v.gal_scroll_drag = false;
            v.edit_drag_slider = None;
            v.edit_crop_drag = None;
            if let Some((a, b)) = v.edit_markup_drag.take() {
                let dist = ((b.0 - a.0).hypot(b.1 - a.1)).abs();
                if dist >= 0.012 {
                    match v.edit_markup_tool {
                        super::edit::MarkupTool::Arrow => {
                            v.edit_params.markups.push(super::edit::PhotoMarkup::Arrow {
                                x0: a.0,
                                y0: a.1,
                                x1: b.0,
                                y1: b.1,
                                color: (244, 63, 94),
                            });
                            v.edit_dirty_bmp = true;
                        }
                        super::edit::MarkupTool::Box => {
                            v.edit_params.markups.push(super::edit::PhotoMarkup::Box {
                                x0: a.0,
                                y0: a.1,
                                x1: b.0,
                                y1: b.1,
                                color: (244, 63, 94),
                            });
                            v.edit_dirty_bmp = true;
                        }
                        _ => {}
                    }
                }
            }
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
            clicked(h, hit, r);
        }
    }
}

/// What was pressed and released at the same place; `r` is where it is drawn, so a menu opens below it.
fn clicked(h: HWND, hit: Hit, r: Option<D2D_RECT_F>) {
    if in_gallery(h, hit) || in_editor(h, hit) {
        return;
    }
        let at = r.map(|r| {
            let mut p = POINT { x: r.right as i32, y: r.bottom as i32 };
            // SAFETY: `p` lives through the call.
            let _ = unsafe { ClientToScreen(h, &mut p) };
            p
        });
        command(h, hit_cmd(hit), at);
}

/// A click in the gallery; false when it was something else.
fn in_gallery(h: HWND, hit: Hit) -> bool {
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
                bring_back(&p);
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
        _ => return false,
    }
    true
}

/// A click in the editor or frame/layer bar; false when it was something else.
fn in_editor(h: HWND, hit: Hit) -> bool {
    match hit {
        Hit::AnimToggle => {
            with(|v| v.toggle_anim_pause());
        }
        Hit::AnimPrev => {
            with(|v| v.step_frame_or_layer(-1));
        }
        Hit::AnimNext => {
            with(|v| v.step_frame_or_layer(1));
        }
        Hit::ExportFrame => {
            let payload = with(|v| {
                let d = v.shown()?.clone();
                let stem = std::path::Path::new(&d.path)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "frame".into());
                if d.anim.len() > 1 {
                    let idx = v.anim_idx % d.anim.len();
                    Some((format!("{stem}_frame{}.png", idx + 1), d.anim[idx].0.clone(), d.w, d.h))
                } else if d.layers.len() > 1 {
                    let idx = v.layer_idx % d.layers.len();
                    let (ref lbl, lw, lh, ref px) = d.layers[idx];
                    let safe = lbl.replace('×', "x");
                    Some((format!("{stem}_{safe}.png"), px.clone(), lw, lh))
                } else {
                    None
                }
            })
            .flatten();
            if let Some((def_name, px, w, h_px)) = payload {
                if let Some(out) = actions::save_file_dialog(h, &def_name, "PNG image (*.png)", "*.png", "png") {
                    match super::save::write_png(&out, &px, w, h_px) {
                        Ok(()) => say("Exported frame / layer as PNG"),
                        Err(e) => say(&e),
                    }
                }
            }
        }
        Hit::EditCancel => {
            with(|v| v.exit_edit());
        }
        Hit::EditReset => {
            with(|v| {
                v.edit_params = super::edit::EditParams::default();
                v.edit_instant_alpha_pick = false;
                v.edit_dirty_bmp = true;
                v.layout_zoom();
                v.say("Edits reset");
            });
        }
        Hit::EditTab(tab) => {
            with(|v| {
                v.edit_tab = tab;
                v.edit_panel_scroll = 0.0;
                if tab != super::edit::EditTab::Export {
                    v.edit_instant_alpha_pick = false;
                }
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
        Hit::EditCropShape(shape) => {
            with(|v| {
                v.edit_params.crop_shape = shape;
                v.redraw();
            });
        }
        Hit::EditAutoLevels => {
            with(|v| {
                if let Some(d) = v.cur.clone() {
                    let src_px = if d.anim.len() > 1 {
                        &d.anim[v.anim_idx % d.anim.len()].0
                    } else {
                        &d.px
                    };
                    super::edit::auto_levels(&mut v.edit_params, src_px);
                    v.edit_dirty_bmp = true;
                    v.say("Auto Levels applied");
                }
            });
        }
        Hit::EditRemoveBg => {
            with(|v| {
                v.edit_params.remove_bg = !v.edit_params.remove_bg;
                v.edit_instant_alpha_pick = false;
                v.edit_dirty_bmp = true;
                if v.edit_params.remove_bg {
                    v.export_fmt = super::save::ExportFormat::Png;
                    v.say("Background removed (saves as transparent PNG)");
                } else {
                    v.say("Background restored");
                }
            });
        }
        Hit::EditInstantAlpha => {
            with(|v| {
                v.edit_instant_alpha_pick = !v.edit_instant_alpha_pick;
                if v.edit_instant_alpha_pick {
                    v.export_fmt = super::save::ExportFormat::Png;
                    v.say("Click any background color on the photo to erase");
                } else {
                    v.redraw();
                }
            });
        }
        Hit::EditClearCutout => {
            with(|v| {
                v.edit_params.remove_bg = false;
                v.edit_params.instant_alpha_seed = None;
                v.edit_instant_alpha_pick = false;
                v.edit_dirty_bmp = true;
                v.say("Cutout cleared");
            });
        }
        Hit::EditExportFmt(fmt) => {
            with(|v| {
                v.export_fmt = fmt;
                v.redraw();
            });
        }
        Hit::EditExportUnit(u) => {
            with(|v| {
                v.export_unit = u;
                v.redraw();
            });
        }
        Hit::EditExportDpi(dpi) => {
            with(|v| {
                v.export_dpi = dpi;
                v.redraw();
            });
        }
        Hit::EditExportScale(pct) => {
            with(|v| {
                v.export_scale_pct = pct;
                v.redraw();
            });
        }
        Hit::EditMarkupTool(tool) => {
            with(|v| {
                v.edit_markup_tool = if v.edit_markup_tool == tool {
                    super::edit::MarkupTool::None
                } else {
                    tool
                };
                v.edit_instant_alpha_pick = false;
                let msg = match v.edit_markup_tool {
                    super::edit::MarkupTool::Arrow => "Arrow tool: drag on photo",
                    super::edit::MarkupTool::Box => "Box tool: drag on photo",
                    super::edit::MarkupTool::Text => "Text tool: click on photo to place label",
                    super::edit::MarkupTool::None => "Markup tool off",
                };
                v.say(msg);
            });
        }
        Hit::EditMarkupUndo => {
            with(|v| {
                if v.edit_params.markups.pop().is_some() {
                    v.edit_dirty_bmp = true;
                    v.say("Removed last markup");
                }
            });
        }
        Hit::EditExportRun => {
            let req = with(|v| {
                let p = v.path()?.to_string();
                let orient = v.shown()?.orient;
                Some((p, orient, v.edit_params.clone(), v.export_fmt, v.export_scale_pct))
            })
            .flatten();
            if let Some((p, orient, params, fmt, scale_pct)) = req {
                let stem = std::path::Path::new(&p)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "photo".into());
                let def_name = format!("{stem}_export.{}", fmt.ext());
                let (flbl, fspec) = fmt.filter();
                if let Some(out) = actions::save_file_dialog(h, &def_name, flbl, fspec, fmt.ext()) {
                    match super::edit::render_edited_full(&p, orient, &params).and_then(|(px, w, h_px)| {
                        let tw = ((w as f32 * scale_pct as f32 / 100.0).round() as u32).max(1);
                        let th = ((h_px as f32 * scale_pct as f32 / 100.0).round() as u32).max(1);
                        super::save::export_pbgra(&out, &px, w, h_px, tw, th, fmt, params.export_quality as u8)
                            .map(|()| (tw, th))
                    }) {
                        Ok((tw, th)) => say(&format!("Exported {} ({tw}×{th})", fmt.label())),
                        Err(e) => say(&e),
                    }
                }
            }
        }
        Hit::EditSliderReset(key) => {
            with(|v| {
                let def = match key {
                    super::edit::AdjustKey::FilterIntensity => 100,
                    super::edit::AdjustKey::AlphaTolerance => 28,
                    super::edit::AdjustKey::ExportQuality => 90,
                    _ => 0,
                };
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
        _ => return false,
    }
    true
}

/// A double click on the picture: between fitted and full size.
pub(super) fn doubled(x: i32, y: i32) {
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

/// The right button: the menu of the picture, or of the gallery.
pub(super) fn right(h: HWND, x: i32, y: i32) {
    // SAFETY: plain window calls on the thread of this window.
    unsafe {
        let mut pt = POINT { x, y };
        let _ = ClientToScreen(h, &mut pt);
        let gal_hit = with(|v| {
            if !v.gallery_mode {
                return None;
            }
            let gi = match v.hit_at(x as f32, y as f32) {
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
    }
}

/// The wheel turned while the mouse was at `pt` on the screen: scroll, or zoom at that point.
pub(super) fn wheel(h: HWND, delta: f32, mut pt: POINT) {
    // SAFETY: plain window calls on the thread of this window.
    unsafe {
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
    }
}

/// The pointer that fits where the mouse is; `Some(None)` hides it.
pub(super) fn cursor() -> Option<Option<PCWSTR>> {
    with(|v| {
        if v.full && !v.bar_visible() && v.drag.is_none() {
            return Some(None);
        }
        let (x, y) = (v.mouse.0 as f32, v.mouse.1 as f32);
        if let Some(ch) = v.edit_crop_drag.map(|(h, ..)| h).or_else(|| v.crop_handle_at(x, y)) {
            let cur = match ch {
                CropHandle::Left | CropHandle::Right => IDC_SIZEWE,
                CropHandle::Top | CropHandle::Bottom => IDC_SIZENS,
                CropHandle::TopLeft | CropHandle::BottomRight => IDC_SIZENWSE,
                CropHandle::TopRight | CropHandle::BottomLeft => IDC_SIZENESW,
                CropHandle::Move => IDC_SIZEALL,
            };
            return Some(Some(cur));
        }
        let pan = v.drag.is_some() || (v.hit_at(x, y).is_none() && gfx::inside(&v.area(), x, y) && v.pannable());
        Some(Some(if pan { IDC_HAND } else { IDC_ARROW }))
    })
    .flatten()
}
