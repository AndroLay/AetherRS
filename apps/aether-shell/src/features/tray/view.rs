//! How the flyout looks: the pictures of the icons, the drawing and the tooltip.

use windows::Win32::UI::Controls::{
    TTM_GETBUBBLESIZE, TTM_TRACKACTIVATE, TTM_TRACKPOSITION, TTM_UPDATETIPTEXTW, TTTOOLINFOW,
};
use aether_core::uia::{Item, Role};
use aether_shell_rt::bar::layer_present;
use aether_shell_rt::drawing::{MEMDC, RT, TF_SC, create_target, ensure_mem, fill_rr, offer, text};
use aether_shell_rt::icons::{Icon, icon_from_hicon, wic_from_pixels, wic_pixels};
use aether_shell_rt::mica::{mica_begin, surface};
use aether_shell_rt::prelude::*;
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::{MSG, TIP, s, sf, w12_invalidate};
use crate::features::look::icon_tile::draw_icon_tile;
use crate::shell::hooks::tb;
use crate::shell::points::make_lparam;
use crate::wide::to_wide_z;
use super::kept::Pixels;
use super::with;

/// The picture of each icon, by its `id`. Drawing makes bitmaps for the graphics card from them, so they are apart
/// from the state.
static PICTURES: SyncCell<RefCell<Vec<(u32, Icon)>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Read the picture while the program that sent it still waits; afterwards it may destroy its icon.
pub(super) fn keep_picture(id: u32, hicon: u32) {
    let mut icon = Icon::new();
    if hicon != 0 {
        // SAFETY: a copy that is destroyed here again; a bad handle gives an error.
        unsafe {
            if let Ok(copy) = CopyIcon(HICON(hicon as usize as *mut _)) {
                icon.src = icon_from_hicon(copy, s(16.0));
                let _ = DestroyIcon(copy);
            }
        }
    }
    forget_picture(id);
    if icon.src.is_some() {
        PICTURES.borrow_mut().push((id, icon));
    }
}

/// The picture's pixels, for the file that keeps the icons over a restart. Empty when there is none.
pub(super) fn pixels(id: u32) -> Pixels {
    let kept = PICTURES.borrow();
    kept.iter().find(|p| p.0 == id).and_then(|p| wic_pixels(p.1.src.as_ref()?)).unwrap_or_default()
}

pub(super) fn put_pixels(id: u32, (w, h, px): &Pixels) {
    if let Some(src) = wic_from_pixels(*w, *h, px) {
        PICTURES.borrow_mut().push((id, Icon { src: Some(src), ..Icon::new() }));
    }
}

pub(super) fn forget_picture(id: u32) {
    PICTURES.borrow_mut().retain(|p| p.0 != id);
}

pub(super) fn has_picture(id: u32) -> bool {
    PICTURES.borrow().iter().any(|p| p.0 == id)
}

/// Called through WM_W12_RENDER.
pub(super) fn render(h: HWND) {
    let mut wr = RECT::default();
    // SAFETY: our own window.
    let visible = unsafe {
        let _ = RemovePropW(h, w!("w12p"));
        let _ = GetWindowRect(h, &mut wr);
        IsWindowVisible(h).as_bool()
    };
    let (w, ht) = (wr.right - wr.left, wr.bottom - wr.top);
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    if w <= 0 || ht <= 0 || !visible {
        return;
    }
    ensure_mem(w, ht);
    let br = RECT { left: 0, top: 0, right: w, bottom: ht };
    // SAFETY: the target and the bitmap belong to this thread; EndDraw follows below.
    unsafe {
        if rt.BindDC(MEMDC.get(), &br).is_err() {
            return;
        }
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
    }
    let pal = *PALETTE.borrow();
    let (wf, hf) = (w as f32, ht as f32);
    mica_begin(h, &wr);
    surface(0.0, 0.0, wf, hf, sf(16.0), pal.panel);
    let (cell, pad, gap) = (sf(40.0), sf(8.0), sf(2.0));
    let (cols, hot, cells) = with(|t| (t.flyout.grid.cols, t.flyout.hot, t.flyout.cells.clone()));
    if cells.is_empty() {
        text("No hidden icons", TF_SC.borrow().as_ref(), 0.0, 0.0, wf, hf, pal.sub, 1.0);
    }
    let mut pictures = PICTURES.borrow_mut();
    for (k, id) in cells.iter().enumerate() {
        let x = pad + (k as i32 % cols) as f32 * cell;
        let y = pad + (k as i32 / cols) as f32 * cell;
        if hot == Some(k) {
            fill_rr(x + gap, y + gap, x + cell - gap, y + cell - gap, sf(10.0), pal.hover, 1.0);
        }
        if let Some((_, icon)) = pictures.iter_mut().find(|p| p.0 == *id) {
            draw_icon_tile(icon, x + cell / 2.0, y + cell / 2.0, sf(16.0).round() as i32);
        }
    }
    drop(pictures);
    offer(h, icons);
    // SAFETY: ends the drawing begun above.
    if let Err(e) = unsafe { rt.EndDraw(None, None) } {
        if e.code() == D2DERR_RECREATE_TARGET {
            create_target();
            let _ = w12_invalidate(h, None, false);
            return;
        }
    }
    layer_present(h, &wr, 255);
}

/// The icons, named by what their programs say about them.
fn icons() -> Vec<Item> {
    with(|t| {
        let g = &t.flyout.grid;
        let one = |k| {
            let (i, (x, y)) = (t.in_cell(k)?, g.corner(k));
            let at = [x, y, x + g.cell, y + g.cell].map(|v| v as f32);
            Some(Item { name: i.tip.clone(), fixed: true, focused: t.flyout.hot == Some(k), ..Item::new(i.id as i32 + 1, Role::Button, at) })
        };
        (0..t.flyout.cells.len()).filter_map(one).collect()
    })
}

/// The tooltip above cell `k`.
pub(super) fn show_tip(k: usize) {
    let (msg, cx, top) = with(|t| (t.in_cell(k).map(|i| i.tip.clone()).unwrap_or_default(), t.flyout.center(k).0, t.flyout.rect.top));
    let tip = TIP.get();
    if tip.0.is_null() || msg.is_empty() {
        (tb().tip_hide)();
        return;
    }
    let mut wtext = to_wide_z(&msg);
    let ti = TTTOOLINFOW {
        cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
        hwnd: MSG.get(),
        uId: 1,
        lpszText: PWSTR(wtext.as_mut_ptr()),
        ..Default::default()
    };
    let lp = LPARAM(&ti as *const TTTOOLINFOW as isize);
    // SAFETY: SendMessageW returns before `ti` and its text go away.
    unsafe {
        SendMessageW(tip, TTM_UPDATETIPTEXTW, Some(WPARAM(0)), Some(lp));
        let size = SendMessageW(tip, TTM_GETBUBBLESIZE, Some(WPARAM(0)), Some(lp)).0 as usize;
        let (tw, th) = ((size & 0xFFFF) as i32, (size >> 16 & 0xFFFF) as i32);
        SendMessageW(tip, TTM_TRACKPOSITION, Some(WPARAM(0)), Some(make_lparam(cx - tw / 2, top - th - s(6.0))));
        SendMessageW(tip, TTM_TRACKACTIVATE, Some(WPARAM(1)), Some(lp));
    }
}
