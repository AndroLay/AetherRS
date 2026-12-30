//! The shelf: files kept for later, and its page.

use std::path::Path;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_MOVE};
use crate::drawing::{TF_GLYPH_LG, TF_GLYPH_SM, TF_SS, TF_XS, bt_card, fill_rr, glyph, rgba, text, wf_text_c};
use crate::prelude::*;
use crate::theme::PALETTE;
use crate::win::sf;
use super::ids::{NI_SHELF_CLEAR, NI_SHELF_COPY_ALL, NI_SHELF_CUT_ALL, NI_SHELF_DEL, NI_SHELF_DRAG_ALL, NI_SHELF_ITEM};
use super::open::nt_close;
use super::parts::{nt_card, nt_chip, nt_fit, nt_hover, nt_inval, nt_round_btn};
use super::shelf_drag::{NT_CF_HDROP, nt_alloc_hdrop};
use super::state::{NOTCH, NT_WND, nt_tick64};

pub(super) const NT_SHELF_MAX: usize = 64;

#[derive(Clone)]
pub(super) struct ShelfItem {
    pub(super) path: String,
    pub(super) name: String,
    pub(super) meta: String,
    pub(super) is_dir: bool,
    pub(super) is_app: bool,
}

/// The shelf.
pub(super) struct ShelfState {
    pub(super) items: RefCell<Vec<ShelfItem>>,
    pub(super) press: Cell<(i32, i32, i32)>,
}

impl ShelfState {
    pub(super) const fn new() -> Self {
        Self {
            items: RefCell::new(Vec::new()),
            press: Cell::new((-1, 0, 0)),
        }
    }
}

static NT_SHELF_SCROLL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static NT_SHELF_STATUS: SyncCell<RefCell<(String, u64)>> = SyncCell::new(RefCell::new((String::new(), 0)));

pub(super) fn nt_shelf_set_status(msg: &str) {
    *NT_SHELF_STATUS.borrow_mut() = (msg.to_string(), nt_tick64());
}

fn nt_shelf_make_item(path: &str) -> Option<ShelfItem> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let p = Path::new(trimmed);
    let md = std::fs::metadata(p).ok();
    let is_dir = md.as_ref().map(|m| m.is_dir()).unwrap_or(false);
    let name = p
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| trimmed.to_string());
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let is_app = !is_dir && matches!(ext.as_str(), "exe" | "lnk" | "msi" | "bat" | "cmd" | "appref-ms");
    let meta = if is_dir {
        "Folder".to_string()
    } else if is_app {
        if ext == "lnk" { "App shortcut".to_string() } else { "Application".to_string() }
    } else if let Some(m) = md {
        crate::fmt::fmt_bytes(m.len())
    } else {
        "File".to_string()
    };
    Some(ShelfItem {
        path: trimmed.to_string(),
        name,
        meta,
        is_dir,
        is_app,
    })
}

pub(super) fn nt_shelf_add_paths(paths: &[String]) -> usize {
    let mut list = NOTCH.shelf.items.borrow_mut();
    let mut added = 0usize;
    for raw in paths {
        if list.len() >= NT_SHELF_MAX {
            break;
        }
        let low = raw.to_ascii_lowercase();
        if list.iter().any(|it| it.path.to_ascii_lowercase() == low) {
            continue;
        }
        if let Some(item) = nt_shelf_make_item(raw) {
            list.push(item);
            added += 1;
        }
    }
    added
}

fn nt_shelf_item_glyph(item: &ShelfItem) -> u16 {
    if item.is_dir {
        return 0xE8B7; // folder
    }
    if item.is_app {
        return 0xE74C; // app / executable
    }
    let ext = Path::new(&item.path)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg" | "ico" => 0xEB9F,
        "mp4" | "mkv" | "webm" | "mov" | "avi" => 0xE714,
        "mp3" | "flac" | "wav" | "ogg" | "m4a" | "aac" => 0xE8D6,
        "zip" | "7z" | "rar" | "tar" | "gz" => 0xF012,
        "pdf" | "doc" | "docx" | "txt" | "md" | "rs" | "json" | "toml" => 0xE8A5,
        _ => 0xE8A5,
    }
}

fn nt_shelf_clipboard(paths: &[String], cut_move: bool) -> bool {
    let Some(g_drop) = nt_alloc_hdrop(paths) else {
        return false;
    };
    let wnd = NT_WND.get();
    // SAFETY: standard Win32 clipboard sequence for CF_HDROP + Preferred DropEffect.
    unsafe {
        if OpenClipboard(Some(wnd)).is_err() {
            let _ = GlobalFree(Some(g_drop));
            return false;
        }
        let _ = EmptyClipboard();
        if SetClipboardData(NT_CF_HDROP as u32, Some(HANDLE(g_drop.0))).is_err() {
            let _ = GlobalFree(Some(g_drop));
            let _ = CloseClipboard();
            return false;
        }
        let fmt_eff = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        if fmt_eff != 0 {
            if let Ok(g_eff) = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, 4) {
                let p = GlobalLock(g_eff) as *mut u32;
                if !p.is_null() {
                    *p = if cut_move { DROPEFFECT_MOVE.0 } else { DROPEFFECT_COPY.0 };
                    let _ = GlobalUnlock(g_eff);
                    if SetClipboardData(fmt_eff, Some(HANDLE(g_eff.0))).is_err() {
                        let _ = GlobalFree(Some(g_eff));
                    }
                } else {
                    let _ = GlobalFree(Some(g_eff));
                }
            }
        }
        let _ = CloseClipboard();
    }
    true
}

pub(super) fn nt_shelf_copy_one(idx: usize) {
    let path = NOTCH.shelf.items.borrow().get(idx).map(|i| (i.path.clone(), i.name.clone()));
    if let Some((p, name)) = path {
        if nt_shelf_clipboard(&[p], false) {
            nt_shelf_set_status(&format!("Copied \"{}\" \u{2014} Ctrl+V to paste", name));
        }
    }
}

pub(super) fn nt_shelf_wheel(delta: i32) {
    let total = NOTCH.shelf.items.borrow().len() as i32;
    let rows = (total + 1) / 2;
    let max_scroll = (rows - 3).max(0);
    if max_scroll == 0 {
        NT_SHELF_SCROLL.set(0);
        return;
    }
    let step = if delta < 0 { 1 } else { -1 };
    let next = (NT_SHELF_SCROLL.get() + step).clamp(0, max_scroll);
    if next != NT_SHELF_SCROLL.get() {
        NT_SHELF_SCROLL.set(next);
        nt_inval();
    }
}

pub(super) fn nt_shelf_act(id: i32) -> bool {
    if id == NI_SHELF_CLEAR {
        NOTCH.shelf.items.borrow_mut().clear();
        NT_SHELF_SCROLL.set(0);
        nt_shelf_set_status("Shelf cleared");
        nt_inval();
        return true;
    }
    if id == NI_SHELF_COPY_ALL {
        let paths: Vec<String> = NOTCH.shelf.items.borrow().iter().map(|i| i.path.clone()).collect();
        if nt_shelf_clipboard(&paths, false) {
            nt_shelf_set_status(&format!("Copied {} item(s) \u{2014} Ctrl+V to paste", paths.len()));
        }
        nt_inval();
        return true;
    }
    if id == NI_SHELF_CUT_ALL {
        let paths: Vec<String> = NOTCH.shelf.items.borrow().iter().map(|i| i.path.clone()).collect();
        if nt_shelf_clipboard(&paths, true) {
            nt_shelf_set_status(&format!("Cut {} item(s) \u{2014} Ctrl+V to move", paths.len()));
        }
        nt_inval();
        return true;
    }
    if id == NI_SHELF_DRAG_ALL {
        // Click without dragging: hint to user that they can drag this button or use Copy/Move.
        nt_shelf_set_status("Drag this chip into any folder or app to drop all");
        nt_inval();
        return true;
    }
    if (NI_SHELF_DEL..NI_SHELF_DEL + NT_SHELF_MAX as i32).contains(&id) {
        let idx = (id - NI_SHELF_DEL) as usize;
        let mut list = NOTCH.shelf.items.borrow_mut();
        if idx < list.len() {
            list.remove(idx);
            let rows = (list.len() as i32 + 1) / 2;
            let max_scroll = (rows - 3).max(0);
            NT_SHELF_SCROLL.set(NT_SHELF_SCROLL.get().min(max_scroll));
        }
        drop(list);
        nt_inval();
        return true;
    }
    if (NI_SHELF_ITEM..NI_SHELF_ITEM + NT_SHELF_MAX as i32).contains(&id) {
        let idx = (id - NI_SHELF_ITEM) as usize;
        let path = NOTCH.shelf.items.borrow().get(idx).map(|i| i.path.clone());
        if let Some(p) = path {
            nt_close(false);
            crate::hooks::shell_open(&p);
        }
        return true;
    }
    false
}

pub(super) fn nt_shelf_tab(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    let pad = sf(12.0);
    let items: Vec<ShelfItem> = NOTCH.shelf.items.borrow().clone();
    let count = items.len();

    // Header row: status/title on left, compact action chips on right
    let (st_msg, st_t) = NT_SHELF_STATUS.borrow().clone();
    let show_st = !st_msg.is_empty() && nt_tick64().wrapping_sub(st_t) < 3500;
    let hdr_txt = if show_st {
        st_msg
    } else if count == 0 {
        "Drop Shelf \u{00B7} Hold apps & files".to_string()
    } else {
        format!("Drop Shelf \u{00B7} {} held (drag out or right-click)", count)
    };
    let btns_w = if count > 0 { sf(254.0) } else { 0.0 };
    let hdr_r = (r - pad - btns_w).max(l + pad + sf(60.0));
    let hdr_fit = nt_fit(&hdr_txt, TF_SS.borrow().as_ref(), hdr_r - (l + pad));
    let hdr_c = if show_st { p.accent_ink } else { p.sub };
    text(&hdr_fit, TF_SS.borrow().as_ref(), l + pad, t + sf(10.0), hdr_r, t + sf(30.0), hdr_c, 1.0);

    if count > 0 {
        let by0 = t + sf(8.0);
        let by1 = t + sf(30.0);
        let mut bx = r - pad;
        let w_clr = sf(48.0);
        nt_chip(bx - w_clr, by0, bx, by1, "Clear", NI_SHELF_CLEAR, false);
        bx -= w_clr + sf(5.0);
        let w_cut = sf(52.0);
        nt_chip(bx - w_cut, by0, bx, by1, "Move", NI_SHELF_CUT_ALL, false);
        bx -= w_cut + sf(5.0);
        let w_cpy = sf(52.0);
        nt_chip(bx - w_cpy, by0, bx, by1, "Copy", NI_SHELF_COPY_ALL, false);
        bx -= w_cpy + sf(5.0);
        let w_drg = sf(76.0);
        nt_chip(bx - w_drg, by0, bx, by1, "Drag All", NI_SHELF_DRAG_ALL, true);
    }

    let body_t = t + sf(38.0);
    let body_b = b - pad;

    if NOTCH.drop.hover.get() {
        bt_card(l + pad, body_t, r - pad, body_b, sf(14.0), &p.accent_soft, &p.accent_line, 1.0);
        let cx = (l + r) * 0.5;
        let cy = (body_t + body_b) * 0.5;
        glyph(0xE896, TF_GLYPH_LG.borrow().as_ref(), cx, cy - sf(18.0), sf(15.0), p.accent, 1.0);
        wf_text_c("Release to drop into Shelf", TF_SS.borrow().as_ref(), cx, cy + sf(2.0), cy + sf(22.0), &p.text);
        wf_text_c("Supports multiple files, folders, and app shortcuts", TF_XS.borrow().as_ref(), cx, cy + sf(22.0), cy + sf(38.0), &p.sub);
        return;
    }

    if count == 0 {
        let cx = (l + r) * 0.5;
        let cy = (body_t + body_b) * 0.5;
        glyph(0xE8B7, TF_GLYPH_LG.borrow().as_ref(), cx, cy - sf(20.0), sf(15.0), p.accent, 0.9);
        wf_text_c("Drag & drop files, folders, or apps here", TF_SS.borrow().as_ref(), cx, cy + sf(2.0), cy + sf(22.0), &p.text);
        wf_text_c("Collect items from anywhere, then drag out or use Copy / Move", TF_XS.borrow().as_ref(), cx, cy + sf(22.0), cy + sf(38.0), &p.sub);
        return;
    }

    // 2-column scrollable grid (6 visible slots at once, up to 64 total)
    let cols = 2usize;
    let vis_rows = 3usize;
    let total_rows = (count + cols - 1) / cols;
    let max_scroll = (total_rows as i32 - vis_rows as i32).max(0);
    let scroll = NT_SHELF_SCROLL.get().clamp(0, max_scroll);
    NT_SHELF_SCROLL.set(scroll);

    let gap = sf(8.0);
    let sb_w = if max_scroll > 0 { sf(8.0) } else { 0.0 };
    let grid_r = r - pad - sb_w;
    let cell_w = ((grid_r - (l + pad) - gap) / 2.0).max(sf(80.0));
    let cell_h = ((body_b - body_t - gap * (vis_rows as f32 - 1.0)) / vis_rows as f32).max(sf(38.0));

    let start_idx = scroll as usize * cols;
    let end_idx = (start_idx + vis_rows * cols).min(count);
    for idx in start_idx..end_idx {
        let rel = idx - start_idx;
        let row = rel / cols;
        let col = rel % cols;
        let x0 = l + pad + col as f32 * (cell_w + gap);
        let y0 = body_t + row as f32 * (cell_h + gap);
        let x1 = x0 + cell_w;
        let y1 = y0 + cell_h;
        let item = &items[idx];
        let item_id = NI_SHELF_ITEM + idx as i32;
        let del_id = NI_SHELF_DEL + idx as i32;

        bt_card(x0, y0, x1, y1, sf(11.0), &p.panel, &p.line, 0.78);
        nt_hover(x0, y0, x1, y1, sf(11.0), item_id);

        let ic_x = x0 + sf(20.0);
        let ic_y = (y0 + y1) * 0.5;
        let ic_c = if item.is_dir {
            rgba(235, 184, 58, 1.0)
        } else if item.is_app {
            p.accent
        } else {
            p.glyph
        };
        fill_rr(ic_x - sf(13.0), ic_y - sf(13.0), ic_x + sf(13.0), ic_y + sf(13.0), sf(8.0), p.chip_hover, 0.9);
        glyph(nt_shelf_item_glyph(item), TF_GLYPH_SM.borrow().as_ref(), ic_x, ic_y, sf(8.0), ic_c, 1.0);

        let tx0 = x0 + sf(39.0);
        let tx1 = x1 - sf(26.0);
        let max_tw = (tx1 - tx0).max(sf(30.0));
        let name_fit = nt_fit(&item.name, TF_SS.borrow().as_ref(), max_tw);
        let meta_fit = nt_fit(&item.meta, TF_XS.borrow().as_ref(), max_tw);
        let mid = (y0 + y1) * 0.5;
        text(crate::lang::keep(&name_fit), TF_SS.borrow().as_ref(), tx0, y0 + sf(5.0), tx1, mid + sf(2.0), p.text, 1.0);
        text(&meta_fit, TF_XS.borrow().as_ref(), tx0, mid, tx1, y1 - sf(4.0), p.sub, 1.0);

        // Per-item remove button (registered after card hit so click takes priority)
        let dx = x1 - sf(13.0);
        nt_round_btn(dx, ic_y, sf(9.5), del_id, None);
        glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), dx, ic_y, sf(6.0), p.sub, 0.9);
    }

    // Minimal scrollbar thumb when more than 6 items are held
    if max_scroll > 0 {
        let track_h = (body_b - body_t).max(sf(20.0));
        let thumb_h = (track_h * (vis_rows as f32 / total_rows as f32)).max(sf(18.0));
        let frac = scroll as f32 / max_scroll as f32;
        let ty0 = body_t + frac * (track_h - thumb_h);
        let sx = r - pad - sf(3.0);
        fill_rr(sx, body_t, sx + sf(3.0), body_b, sf(1.5), p.track, 0.5);
        fill_rr(sx, ty0, sx + sf(3.0), ty0 + thumb_h, sf(1.5), p.sub, 0.7);
    }
}
