//! Large icons and the blurred background of the Alt+Tab panel.

use windows::Win32::Graphics::Imaging::IWICBitmapSource;
use aether_shell_rt::drawing::{RT_GEN, d2d_bitmap_bgra};
use aether_shell_rt::icons::{Icon, draw_icon_at, icon_free, window_icon_src};
use aether_shell_rt::prefs::ALT_STYLE;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::win::sf;
use crate::switcher_logic as alt;
use super::alttab_draw::SW_BIG_ICON0;
use super::cards::OvItem;
use super::draw::{ov_render, ov_rr};
use super::state::{OV_SWITCH, lists, ov};

/// The blurred background of the Alt+Tab panel (premultiplied BGRA, the size of `Overlay::rc`). Empty = no blur.
static SW_BLUR: SyncCell<RefCell<Vec<u8>>> = SyncCell::new(RefCell::new(Vec::new()));
/// Its size; it is a quarter of the panel each way and is stretched while drawing.
static SW_BLUR_SIZE: SyncCell<Cell<(u32, u32)>> = SyncCell::new(Cell::new((0, 0)));
/// The same on the graphics side, with the generation of the render target. Made once, not for every frame.
static SW_BLUR_BR: SyncCell<RefCell<Option<(i32, windows::Win32::Graphics::Direct2D::ID2D1BitmapBrush)>>> = SyncCell::new(RefCell::new(None));

pub(super) fn sw_blur_drop() {
    SW_BLUR.borrow_mut().clear();
    *SW_BLUR_BR.borrow_mut() = None;
}

/// Draw the blurred background of the panel. False = there is none.
pub(super) fn sw_blur_draw(rt: &ID2D1DCRenderTarget, w: f32, h: f32, rad: f32) -> bool {
    use windows::Win32::Graphics::Direct2D::{D2D1_BITMAP_BRUSH_PROPERTIES, D2D1_EXTEND_MODE_CLAMP};
    let (sw, sh) = SW_BLUR_SIZE.get();
    if SW_BLUR.borrow().is_empty() || sw == 0 || sh == 0 {
        return false;
    }
    let mut br = SW_BLUR_BR.borrow_mut();
    if br.as_ref().is_none_or(|b| b.0 != RT_GEN.get()) {
        let px = SW_BLUR.borrow();
        let Some(bmp) = d2d_bitmap_bgra(rt, sw, sh, px.as_slice(), sw * 4) else { return false };
        let p = D2D1_BITMAP_BRUSH_PROPERTIES { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR };
        // SAFETY: a bitmap of this render target.
        let Ok(b) = (unsafe { rt.CreateBitmapBrush(&bmp, Some(&p), None) }) else { return false };
        *br = Some((RT_GEN.get(), b));
    }
    let Some((_, b)) = br.as_ref() else { return false };
    // SAFETY: drawing between BeginDraw and EndDraw of the caller.
    unsafe {
        b.SetTransform(&windows_numerics::Matrix3x2 { M11: w / sw as f32, M12: 0.0, M21: 0.0, M22: h / sh as f32, M31: 0.0, M32: 0.0 });
        rt.FillRoundedRectangle(&ov_rr(0.0, 0.0, w, h, rad), b);
    }
    true
}

/// Blurs the background of the Alt+Tab panel: captures the screen under `rc` (the panel's size), makes it 4× smaller,
/// box blur, larger again (bilinear), then multiplies with a rounded rectangle for the corners. The result is in
/// `SW_BLUR` (premultiplied BGRA). Empty on failure.
pub(super) fn sw_blur_capture(rc: RECT) {
    const DS: usize = 4;
    const BLUR_R: usize = 3;
    sw_blur_drop();
    let w = (rc.right - rc.left).max(1) as usize;
    let h = (rc.bottom - rc.top).max(1) as usize;
    let sw = (w / DS).max(1);
    let sh = (h / DS).max(1);
    let mut small = vec![0u8; sw * sh * 4];
    let mut ok = false;
    // SAFETY: GDI as in `mica_grab`: DC and DIB are freed on every path.
    unsafe {
        let screen = GetDC(None);
        if screen.0.is_null() {
            return;
        }
        let sample = CreateCompatibleDC(Some(screen));
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = sw as i32;
        bi.bmiHeader.biHeight = -(sh as i32); // top-down
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        if let Ok(dib) = CreateDIBSection(Some(screen), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            if !sample.0.is_null() && !bits.is_null() {
                let old = SelectObject(sample, HGDIOBJ(dib.0));
                SetStretchBltMode(sample, HALFTONE);
                ok = StretchBlt(
                    sample,
                    0,
                    0,
                    sw as i32,
                    sh as i32,
                    Some(screen),
                    rc.left,
                    rc.top,
                    w as i32,
                    h as i32,
                    ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0),
                )
                .as_bool();
                if ok {
                    std::ptr::copy_nonoverlapping(bits as *const u8, small.as_mut_ptr(), small.len());
                }
                SelectObject(sample, old);
            }
            let _ = DeleteObject(HGDIOBJ(dib.0));
        }
        if !sample.0.is_null() {
            let _ = DeleteDC(sample);
        }
        ReleaseDC(None, screen);
    }
    if !ok {
        return;
    }
    let mut out = ov_box_blur(&small, sw, sh, BLUR_R);
    out.chunks_exact_mut(4).for_each(|p| p[3] = 255); // GDI leaves this byte empty
    SW_BLUR_SIZE.set((sw as u32, sh as u32));
    *SW_BLUR.borrow_mut() = out;
}

/// Separable box blur (horizontal, then vertical) with a radius of `r` pixels; clamped at the edges. BGRA in and out.
fn ov_box_blur(src: &[u8], w: usize, h: usize, r: usize) -> Vec<u8> {
    let mut tmp = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let x0 = x.saturating_sub(r);
            let x1 = (x + r).min(w - 1);
            let n = (x1 - x0 + 1) as u32;
            for c in 0..4 {
                let s: u32 = (x0..=x1).map(|xx| src[(y * w + xx) * 4 + c] as u32).sum();
                tmp[(y * w + x) * 4 + c] = (s / n) as u8;
            }
        }
    }
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let y0 = y.saturating_sub(r);
        let y1 = (y + r).min(h - 1);
        let n = (y1 - y0 + 1) as u32;
        for x in 0..w {
            for c in 0..4 {
                let s: u32 = (y0..=y1).map(|yy| tmp[(yy * w + x) * 4 + c] as u32).sum();
                out[(y * w + x) * 4 + c] = (s / n) as u8;
            }
        }
    }
    out
}

/// Large icons by key (the program's exe, or `#<hwnd>` for windows without a program). Filled when the overlay opens;
/// otherwise the taskbar's `App.icon` is used.
static SW_ICONS: SyncCell<RefCell<Vec<(String, Icon)>>> = SyncCell::new(RefCell::new(Vec::new()));

/// The `SW_ICONS` key and exe of item `it`. Key = the exe when the window has a program with one, otherwise
/// `#<hwnd>`.
pub(super) fn sw_icon_key(it: &OvItem) -> (String, String) {
    let exe = if it.app < 0 {
        String::new()
    } else {
        APPS.borrow().get(it.app as usize).map(|a| a.exe.clone()).unwrap_or_default()
    };
    let key = if exe.is_empty() { format!("#{}", it.h.0 as usize) } else { exe.clone() };
    (key, exe)
}

/// Loads the large icons of `Lists::items` that aren't in `SW_ICONS` and drops the ones no longer used. From the exe
/// (`sw_big_icon`), otherwise from the window (`window_icon_src`), so that windows without a program have an icon
/// too. UI thread only.
pub(super) fn sw_load_icons() {
    let px = sf(if ALT_STYLE.get() == alt::STYLE_ICONS { 76.0 } else { SW_BIG_ICON0 }).round() as i32;
    let want: Vec<(String, String, HWND)> = lists().items
        .borrow()
        .iter()
        .chain(lists().members.borrow().iter())
        .map(|it| {
            let (key, exe) = sw_icon_key(it);
            (key, exe, it.h)
        })
        .collect();
    let mut cache = SW_ICONS.borrow_mut();
    static LOADED_PX: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
    if LOADED_PX.replace(px) != px {
        for (_, mut ic) in cache.drain(..) {
            icon_free(&mut ic);
        }
    }
    let mut i = 0;
    while i < cache.len() {
        // `#<hwnd>` entries are always read again: a window handle can be used again for another window.
        if !cache[i].0.starts_with('#') && want.iter().any(|(k, _, _)| *k == cache[i].0) {
            i += 1;
        } else {
            let (_, mut ic) = cache.remove(i);
            icon_free(&mut ic);
        }
    }
    for (key, exe, h) in want {
        if cache.iter().any(|(k, _)| *k == key) {
            continue;
        }
        if !exe.is_empty() {
            // Read beside: until it is here the icon of the taskbar stands in for it.
            use crate::shell::icon_worker::{ask, Place, Whose};
            ask(Whose::Switch(key.clone()), vec![Place::Pack(vec![exe.clone()]), Place::Exe(exe.clone()), Place::Name(exe)], px);
            cache.push((key, Icon::default()));
            continue;
        }
        if let Some(src) = window_icon_src(h, px) {
            let mut ic = Icon::default();
            ic.src = Some(src);
            cache.push((key, ic));
        }
    }
}

/// Another icon pack, another frame or other colors: the large icons are read again.
pub fn sw_forget_icons() {
    SW_ICONS.borrow_mut().clear();
}

/// A large icon has been read (icon_worker.rs).
pub fn sw_icon_done(key: &str, src: Option<IWICBitmapSource>) {
    let Some(src) = src else { return };
    if let Some((_, ic)) = SW_ICONS.borrow_mut().iter_mut().find(|(k, _)| k == key) {
        icon_free(ic);
        ic.src = Some(src);
    }
    if ov().mode.get() == OV_SWITCH && ov().shown.get() {
        ov_render();
    }
}

/// Draws the icon of `it` in (x, y, sz): the large one from `SW_ICONS`, or else its taskbar icon.
pub(super) fn sw_draw_item_icon(it: &OvItem, x: f32, y: f32, sz: f32) {
    let (key, _) = sw_icon_key(it);
    let pos = SW_ICONS.borrow().iter().position(|(k, i)| *k == key && i.src.is_some());
    match pos {
        Some(p) => draw_icon_at(&mut SW_ICONS.borrow_mut()[p].1, x, y, sz, 1.0),
        None => {
            if it.app < 0 {
                return;
            }
            let mut apps = APPS.borrow_mut();
            let Some(a) = apps.get_mut(it.app as usize) else { return };
            draw_icon_at(&mut a.icon, x, y, sz, 1.0);
        }
    }
}
