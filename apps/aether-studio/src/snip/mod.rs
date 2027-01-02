//! AetherRS Snipping Tool (`aethersnip.exe`).
//! Win11 Mica screenshot capture & annotation editor: New capture, Open image, Pen, Highlighter,
//! Rectangle, Arrow, Eraser, Undo, Copy to Clipboard (`CF_DIB`), and Save PNG via WIC.
//! Text: `ocr.rs` finds the words in the picture; drag over them to select, copy like any text.

pub mod ocr;

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};

use windows::core::{BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::{GENERIC_WRITE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmExtendFrameIntoClientArea, DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, ClientToScreen, CreateCompatibleDC, CreateDIBSection, DeleteDC,
    DeleteObject, EndPaint, GdiFlush, ExcludeClipRect, GetDC, RestoreDC, SaveDC, InvalidateRect, ReleaseDC, SelectObject, SetBrushOrgEx, SetStretchBltMode, StretchDIBits, HALFTONE,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC, HGDIOBJ, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
    IWICBitmapSource, IWICImagingFactory, IWICPalette, WICBitmapDitherTypeNone,
    WICBitmapEncoderNoCache, WICBitmapPaletteTypeCustom, };
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    VK_CONTROL,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryFileW, FileOpenDialog, FileSaveDialog,
    IFileOpenDialog, IFileSaveDialog, HDROP, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, restore_window, save_window, settings_msg, want_dark};
use crate::wide::{pcw, to_wide_z};

const CLASS: &str = "AetherRSSnip";
/// The words of the picture are ready. wParam = which request, lParam = boxed `Result<Vec<Word>, String>`.
const MSG_WORDS: u32 = WM_APP + 41;
/// Words found in the picture, on their way to the window.
static WORDS: aether_core::sync::Mailbox<Result<Vec<ocr::Word>, String>> = aether_core::sync::Mailbox::new();

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let (r, g, b) = crate::app_frame::adaptive_accent(want_dark());
    rgba(r, g, b, 1.0)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tool {
    Pen,
    Highlighter,
    RectShape,
    Arrow,
    Pixelate,
    StepCallout,
    TextLabel,
    Crop,
    Eraser,
    PickColor,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    NewCapture,
    CaptureWindow,
    DelayNext,
    OpenFile,
    Tool(Tool),
    Color(usize),
    /// Narrow window: one swatch; a click takes the next color.
    ColorNext,
    SizeNext,
    Beautify,
    PinToScreen,
    Text,
    Undo,
    Redo,
    Copy,
    Save,
}

const SWATCHES: &[(u8, u8, u8)] = &[
    (232, 64, 64),   // Red
    (242, 196, 48),  // Yellow
    (68, 200, 112),  // Green
    (56, 152, 240),  // Blue
    (176, 98, 240),  // Purple
    (245, 245, 245), // White
    (24, 24, 28),    // Black
];

const SIZES: &[i32] = &[3, 6, 12, 20];

#[derive(Clone)]
struct ImageBuf {
    w: i32,
    h: i32,
    /// Top-down 32-bit BGRA (`0xAA_RR_GG_BB`).
    px: Vec<u32>,
}

impl ImageBuf {
    fn blend_px(&mut self, x: i32, y: i32, r: u8, g: u8, b: u8, a: f32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let idx = (y * self.w + x) as usize;
        let dst = self.px[idx];
        let dr = ((dst >> 16) & 0xFF) as f32;
        let dg = ((dst >> 8) & 0xFF) as f32;
        let db = (dst & 0xFF) as f32;
        let inv = 1.0 - a;
        let or = (r as f32 * a + dr * inv).round().clamp(0.0, 255.0) as u32;
        let og = (g as f32 * a + dg * inv).round().clamp(0.0, 255.0) as u32;
        let ob = (b as f32 * a + db * inv).round().clamp(0.0, 255.0) as u32;
        self.px[idx] = 0xFF00_0000 | (or << 16) | (og << 8) | ob;
    }

    fn draw_disc(&mut self, cx: i32, cy: i32, rad: i32, rgb: (u8, u8, u8), alpha: f32) {
        let r2 = rad * rad;
        for dy in -rad..=rad {
            for dx in -rad..=rad {
                if dx * dx + dy * dy <= r2 {
                    self.blend_px(cx + dx, cy + dy, rgb.0, rgb.1, rgb.2, alpha);
                }
            }
        }
    }

    fn draw_line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, rad: i32, rgb: (u8, u8, u8), alpha: f32) {
        let dx = (x1 - x0) as f32;
        let dy = (y1 - y0) as f32;
        let steps = dx.abs().max(dy.abs()).max(1.0) as i32;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let x = (x0 as f32 + dx * t).round() as i32;
            let y = (y0 as f32 + dy * t).round() as i32;
            self.draw_disc(x, y, rad, rgb, alpha);
        }
    }

    fn draw_rect_outline(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, rad: i32, rgb: (u8, u8, u8)) {
        let (lx, rx) = (x0.min(x1), x0.max(x1));
        let (ty, by) = (y0.min(y1), y0.max(y1));
        self.draw_line(lx, ty, rx, ty, rad, rgb, 1.0);
        self.draw_line(lx, by, rx, by, rad, rgb, 1.0);
        self.draw_line(lx, ty, lx, by, rad, rgb, 1.0);
        self.draw_line(rx, ty, rx, by, rad, rgb, 1.0);
    }

    fn draw_arrow(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, rad: i32, rgb: (u8, u8, u8)) {
        self.draw_line(x0, y0, x1, y1, rad, rgb, 1.0);
        let ang = ((y1 - y0) as f32).atan2((x1 - x0) as f32);
        let head = (rad as f32 * 4.0).max(16.0);
        for d in [2.6f32, -2.6f32] {
            let hx = (x1 as f32 + head * (ang + d).cos()).round() as i32;
            let hy = (y1 as f32 + head * (ang + d).sin()).round() as i32;
            self.draw_line(x1, y1, hx, hy, rad, rgb, 1.0);
        }
    }

    /// Permanently pixelate a rectangular region to redact sensitive details.
    fn pixelate_rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, block: i32) {
        let lx = x0.min(x1).clamp(0, self.w);
        let rx = x0.max(x1).clamp(0, self.w);
        let ty = y0.min(y1).clamp(0, self.h);
        let by = y0.max(y1).clamp(0, self.h);
        let bs = block.clamp(6, 36);
        let mut y = ty;
        while y < by {
            let y_end = (y + bs).min(by);
            let mut x = lx;
            while x < rx {
                let x_end = (x + bs).min(rx);
                let (mut sr, mut sg, mut sb, mut cnt) = (0u64, 0u64, 0u64, 0u64);
                for yy in y..y_end {
                    let row = (yy * self.w) as usize;
                    for xx in x..x_end {
                        let p = self.px[row + xx as usize];
                        sr += ((p >> 16) & 0xFF) as u64;
                        sg += ((p >> 8) & 0xFF) as u64;
                        sb += (p & 0xFF) as u64;
                        cnt += 1;
                    }
                }
                if cnt > 0 {
                    let col = 0xFF00_0000
                        | (((sr / cnt) as u32) << 16)
                        | (((sg / cnt) as u32) << 8)
                        | ((sb / cnt) as u32);
                    for yy in y..y_end {
                        let row = (yy * self.w) as usize;
                        for xx in x..x_end {
                            self.px[row + xx as usize] = col;
                        }
                    }
                }
                x = x_end;
            }
            y = y_end;
        }
    }

    /// Draw a crisp numbered step badge (`1`, `2`, `3`...) centered at `(cx, cy)`.
    fn draw_step_badge(&mut self, cx: i32, cy: i32, num: u32, rgb: (u8, u8, u8), rad: i32) {
        let r = rad.clamp(14, 28);
        self.draw_disc(cx, cy + 2, r + 2, (0, 0, 0), 0.30);
        self.draw_disc(cx, cy, r + 2, (255, 255, 255), 1.0);
        self.draw_disc(cx, cy, r, rgb, 1.0);
        let text = num.to_string();
        let lum = 0.299 * rgb.0 as f32 + 0.587 * rgb.1 as f32 + 0.114 * rgb.2 as f32;
        let fg = if lum > 165.0 { (16, 16, 22) } else { (255, 255, 255) };
        let scale = (r / 7).max(2);
        let gw = 5 * scale;
        let gh = 7 * scale;
        let gap = scale;
        let total_w = text.len() as i32 * (gw + gap) - gap;
        let mut x0 = cx - total_w / 2;
        let y0 = cy - gh / 2;
        for ch in text.chars() {
            let rows = digit_bitmap(ch);
            for (ry, &bits) in rows.iter().enumerate() {
                for rx in 0..5 {
                    if (bits >> (4 - rx)) & 1 != 0 {
                        for sy in 0..scale {
                            for sx in 0..scale {
                                self.blend_px(x0 + rx * scale + sx, y0 + ry as i32 * scale + sy, fg.0, fg.1, fg.2, 1.0);
                            }
                        }
                    }
                }
            }
            x0 += gw + gap;
        }
    }

    /// Render a text label pill directly into the image using GDI ClearType font rasterization.
    fn draw_text_label(&mut self, x: i32, y: i32, text: &str, rgb: (u8, u8, u8), font_px: i32) {
        use windows::Win32::Graphics::Gdi::{
            CreateFontW, DrawTextW, SetBkMode, SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
            DEFAULT_CHARSET, DEFAULT_PITCH, DT_CALCRECT, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE,
            FF_SWISS, FW_SEMIBOLD, OUT_DEFAULT_PRECIS, TRANSPARENT,
        };
        if text.trim().is_empty() || self.w <= 0 || self.h <= 0 {
            return;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        let pad_x = 12;
        let pad_y = 6;
        // SAFETY: local offscreen GDI DIB + HFONT cleaned up before returning.
        unsafe {
            let sdc = GetDC(None);
            let mdc = CreateCompatibleDC(Some(sdc));
            let face = to_wide_z("Segoe UI");
            let hf = CreateFontW(
                -font_px.clamp(14, 48),
                0,
                0,
                0,
                FW_SEMIBOLD.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
                pcw(&face),
            );
            let old_f = SelectObject(mdc, hf.into());
            let mut mrc = RECT::default();
            let mut tmp_w = wide.clone();
            let _ = DrawTextW(mdc, &mut tmp_w, &mut mrc, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
            let bw = (mrc.right - mrc.left + pad_x * 2).clamp(24, self.w.min(1600));
            let bh = (mrc.bottom - mrc.top + pad_y * 2).clamp(20, self.h.min(200));
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: bw,
                    biHeight: -bh,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            if let Ok(bmp) = CreateDIBSection(Some(mdc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
                let old_b = SelectObject(mdc, bmp.into());
                let slice = std::slice::from_raw_parts_mut(bits as *mut u32, (bw * bh) as usize);
                // Solid dark translucent-look backing pill for crisp readability on any screenshot.
                let bg = 0xFF14_1224u32;
                slice.fill(bg);
                let _ = SetBkMode(mdc, TRANSPARENT);
                let _ = SetTextColor(
                    mdc,
                    windows::Win32::Foundation::COLORREF(
                        u32::from(rgb.0) | (u32::from(rgb.1) << 8) | (u32::from(rgb.2) << 16),
                    ),
                );
                let mut drc = RECT { left: pad_x, top: pad_y, right: bw - pad_x, bottom: bh - pad_y };
                let mut draw_w = wide;
                let _ = DrawTextW(mdc, &mut draw_w, &mut drc, DT_LEFT | DT_SINGLELINE | DT_NOPREFIX);
                let _ = GdiFlush();
                let rad = 8.0f32;
                let ox = x.clamp(0, (self.w - bw).max(0));
                let oy = y.clamp(0, (self.h - bh).max(0));
                for yy in 0..bh {
                    for xx in 0..bw {
                        let dx = (rad - xx as f32).max(0.0).max(xx as f32 - (bw as f32 - 1.0 - rad));
                        let dy = (rad - yy as f32).max(0.0).max(yy as f32 - (bh as f32 - 1.0 - rad));
                        if dx * dx + dy * dy > rad * rad {
                            continue;
                        }
                        let p = slice[(yy * bw + xx) as usize];
                        let is_border = xx == 0 || yy == 0 || xx == bw - 1 || yy == bh - 1;
                        let (r, g, b, a) = if is_border {
                            (rgb.0, rgb.1, rgb.2, 0.85)
                        } else if (p & 0x00FF_FFFF) == (bg & 0x00FF_FFFF) {
                            (20, 18, 36, 0.88)
                        } else {
                            (((p >> 16) & 0xFF) as u8, ((p >> 8) & 0xFF) as u8, (p & 0xFF) as u8, 1.0)
                        };
                        self.blend_px(ox + xx, oy + yy, r, g, b, a);
                    }
                }
                SelectObject(mdc, old_b);
                let _ = DeleteObject(bmp.into());
            }
            SelectObject(mdc, old_f);
            let _ = DeleteObject(hf.into());
            let _ = DeleteDC(mdc);
            ReleaseDC(None, sdc);
        }
    }

    /// Crop the image buffer to `[x0..x1, y0..y1]`.
    fn cropped(&self, x0: i32, y0: i32, x1: i32, y1: i32) -> Option<ImageBuf> {
        let lx = x0.min(x1).clamp(0, self.w);
        let rx = x0.max(x1).clamp(0, self.w);
        let ty = y0.min(y1).clamp(0, self.h);
        let by = y0.max(y1).clamp(0, self.h);
        let cw = rx - lx;
        let ch = by - ty;
        if cw < 16 || ch < 16 {
            return None;
        }
        let mut px = vec![0u32; (cw * ch) as usize];
        for y in 0..ch {
            let src = ((ty + y) * self.w + lx) as usize;
            let dst = (y * cw) as usize;
            px[dst..dst + cw as usize].copy_from_slice(&self.px[src..src + cw as usize]);
        }
        Some(ImageBuf { w: cw, h: ch, px })
    }

    /// 1-click Beautify: add rounded corners, soft drop shadow, and an Obsidian Aurora gradient backdrop.
    fn beautified(&self) -> ImageBuf {
        let pad = ((self.w.min(self.h) / 14).clamp(28, 72)) as i32;
        let nw = self.w + pad * 2;
        let nh = self.h + pad * 2;
        let mut out = vec![0u32; (nw * nh) as usize];
        let wf = (nw - 1).max(1) as f32;
        let hf = (nh - 1).max(1) as f32;
        // 1. Rich diagonal Aurora / Obsidian gradient backdrop
        for y in 0..nh {
            let ty = y as f32 / hf;
            let row = (y * nw) as usize;
            for x in 0..nw {
                let tx = x as f32 / wf;
                let t = (tx * 0.6 + ty * 0.4).clamp(0.0, 1.0);
                let r = (24.0 + 92.0 * (1.0 - t) + 28.0 * ty).clamp(0.0, 255.0) as u32;
                let g = (18.0 + 44.0 * (1.0 - t) + 64.0 * tx).clamp(0.0, 255.0) as u32;
                let b = (56.0 + 160.0 * (1.0 - t) + 78.0 * tx).clamp(0.0, 255.0) as u32;
                out[row + x as usize] = 0xFF00_0000 | (r << 16) | (g << 8) | b;
            }
        }
        // 2. Soft drop shadow beneath screenshot card
        let sh_rad = 18.0f32;
        let card_rad = 12.0f32;
        for y in (pad - 8).max(0)..(pad + self.h + 26).min(nh) {
            let row = (y * nw) as usize;
            for x in (pad - 18).max(0)..(pad + self.w + 18).min(nw) {
                let cx = (x - pad).clamp(0, self.w - 1) + pad;
                let cy = (y - (pad + 10)).clamp(0, self.h - 1) + pad + 10;
                let dist = (((x - cx) * (x - cx) + (y - cy) * (y - cy)) as f32).sqrt();
                if dist < sh_rad {
                    let a = ((1.0 - dist / sh_rad).powf(2.0) * 0.45).clamp(0.0, 0.45);
                    let dst = out[row + x as usize];
                    let inv = 1.0 - a;
                    let r = (((dst >> 16) & 0xFF) as f32 * inv) as u32;
                    let g = (((dst >> 8) & 0xFF) as f32 * inv) as u32;
                    let b = ((dst & 0xFF) as f32 * inv) as u32;
                    out[row + x as usize] = 0xFF00_0000 | (r << 16) | (g << 8) | b;
                }
            }
        }
        // 3. Blit screenshot with smooth rounded corners + subtle 1px highlight border
        for y in 0..self.h {
            let srow = (y * self.w) as usize;
            let drow = ((pad + y) * nw + pad) as usize;
            for x in 0..self.w {
                let dx = (card_rad - x as f32).max(0.0).max(x as f32 - (self.w as f32 - 1.0 - card_rad));
                let dy = (card_rad - y as f32).max(0.0).max(y as f32 - (self.h as f32 - 1.0 - card_rad));
                let d2 = dx * dx + dy * dy;
                if d2 > (card_rad + 0.5) * (card_rad + 0.5) {
                    continue;
                }
                let p = self.px[srow + x as usize];
                if d2 > (card_rad - 0.8).max(0.0).powi(2) {
                    let a = ((card_rad + 0.5 - d2.sqrt()) / 1.3).clamp(0.0, 1.0);
                    let dst = out[drow + x as usize];
                    let mix = |s: u32| {
                        let sv = ((p >> s) & 0xFF) as f32;
                        let dv = ((dst >> s) & 0xFF) as f32;
                        (sv * a + dv * (1.0 - a)).round().clamp(0.0, 255.0) as u32
                    };
                    out[drow + x as usize] = 0xFF00_0000 | (mix(16) << 16) | (mix(8) << 8) | mix(0);
                } else {
                    out[drow + x as usize] = p | 0xFF00_0000;
                }
            }
        }
        ImageBuf { w: nw, h: nh, px: out }
    }
}

fn digit_bitmap(ch: char) -> [u8; 7] {
    match ch {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
        _ => [0; 7],
    }
}

const PIN_CLASS: &str = "AetherRSSnipPin";

struct PinData {
    img: ImageBuf,
    alpha: u8,
}

unsafe extern "system" fn pin_wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_NCHITTEST => {
            // Allow dragging anywhere on the pinned screenshot (and resizing at 6px border).
            let mut rc = RECT::default();
            // SAFETY: queries rect of our pinned window.
            let _ = unsafe { GetWindowRect(h, &mut rc) };
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let m = 7;
            let l = x - rc.left < m;
            let r = rc.right - x < m;
            let t = y - rc.top < m;
            let b = rc.bottom - y < m;
            let code = match (l, r, t, b) {
                (true, _, true, _) => HTTOPLEFT,
                (_, true, true, _) => HTTOPRIGHT,
                (true, _, _, true) => HTBOTTOMLEFT,
                (_, true, _, true) => HTBOTTOMRIGHT,
                (true, _, _, _) => HTLEFT,
                (_, true, _, _) => HTRIGHT,
                (_, _, true, _) => HTTOP,
                (_, _, _, true) => HTBOTTOM,
                _ => HTCAPTION,
            };
            return LRESULT(code as isize);
        }
        WM_MOUSEWHEEL => {
            // Scroll wheel adjusts pinned screenshot opacity (30%..100%).
            let delta = ((wp.0 >> 16) as u16 as i16) / 120;
            // SAFETY: GWLP_USERDATA holds our boxed PinData for the lifetime of this window.
            let ptr = unsafe { GetWindowLongPtrW(h, GWLP_USERDATA) } as *mut PinData;
            if !ptr.is_null() {
                let data = unsafe { &mut *ptr };
                data.alpha = (data.alpha as i32 + delta as i32 * 18).clamp(75, 255) as u8;
                let _ = unsafe { SetLayeredWindowAttributes(h, windows::Win32::Foundation::COLORREF(0), data.alpha, LWA_ALPHA) };
            }
            return LRESULT(0);
        }
        WM_NCRBUTTONUP | WM_RBUTTONUP | WM_NCLBUTTONDBLCLK | WM_LBUTTONDBLCLK => {
            // SAFETY: closes our own pinned overlay window on right-click or double-click.
            let _ = unsafe { DestroyWindow(h) };
            return LRESULT(0);
        }
        WM_KEYDOWN if wp.0 as u16 == 0x1B => {
            let _ = unsafe { DestroyWindow(h) };
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            // SAFETY: BeginPaint/EndPaint on our pinned window.
            let hdc = unsafe { BeginPaint(h, &mut ps) };
            let ptr = unsafe { GetWindowLongPtrW(h, GWLP_USERDATA) } as *const PinData;
            if !ptr.is_null() {
                let data = unsafe { &*ptr };
                let mut cr = RECT::default();
                let _ = unsafe { GetClientRect(h, &mut cr) };
                let dw = (cr.right - cr.left).max(1);
                let dh = (cr.bottom - cr.top).max(1);
                let bi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: data.img.w,
                        biHeight: -data.img.h,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                unsafe {
                    let _ = SetStretchBltMode(hdc, HALFTONE);
                    let _ = SetBrushOrgEx(hdc, 0, 0, None);
                    StretchDIBits(
                        hdc,
                        0,
                        0,
                        dw,
                        dh,
                        0,
                        0,
                        data.img.w,
                        data.img.h,
                        Some(data.img.px.as_ptr() as *const c_void),
                        &bi,
                        DIB_RGB_COLORS,
                        SRCCOPY,
                    );
                }
            }
            let _ = unsafe { EndPaint(h, &ps) };
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            // SAFETY: reclaim PinData allocated in spawn_pinned_window.
            let ptr = unsafe { SetWindowLongPtrW(h, GWLP_USERDATA, 0) } as *mut PinData;
            if !ptr.is_null() {
                drop(unsafe { Box::from_raw(ptr) });
            }
        }
        _ => {}
    }
    // SAFETY: default Win32 forwarding.
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

/// Spawn an always-on-top floating window displaying a copy of `img` (drag anywhere, wheel for opacity, right-click/dblclick/Esc to close).
fn spawn_pinned_window(img: ImageBuf) -> bool {
    // SAFETY: registers class and creates a layered topmost window on this UI thread.
    unsafe {
        let inst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
        let cls = to_wide_z(PIN_CLASS);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(pin_wnd_proc),
            hInstance: inst.into(),
            hCursor: LoadCursorW(None, IDC_SIZEALL).unwrap_or_default(),
            lpszClassName: pcw(&cls),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let sw = GetSystemMetrics(SM_CXSCREEN).max(640);
        let sh = GetSystemMetrics(SM_CYSCREEN).max(480);
        let scale = ((sw as f32 * 0.55) / img.w.max(1) as f32)
            .min((sh as f32 * 0.55) / img.h.max(1) as f32)
            .min(1.0);
        let pw = (img.w as f32 * scale).round().max(120.0) as i32;
        let ph = (img.h as f32 * scale).round().max(80.0) as i32;
        let x = ((sw - pw) / 2).max(20);
        let y = ((sh - ph) / 2).max(20);
        let title = to_wide_z("Pinned Screenshot");
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            pcw(&cls),
            pcw(&title),
            WS_POPUP | WS_VISIBLE | WS_BORDER,
            x,
            y,
            pw,
            ph,
            None,
            None,
            Some(inst.into()),
            None,
        ) else {
            return false;
        };
        let boxed = Box::into_raw(Box::new(PinData { img, alpha: 245 }));
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, boxed as isize);
        let _ = SetLayeredWindowAttributes(hwnd, windows::Win32::Foundation::COLORREF(0), 245, LWA_ALPHA);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = InvalidateRect(Some(hwnd), None, false);
        true
    }
}

struct AppState {
    /// Text mode: the words are marked and can be selected.
    text_on: bool,
    words: Option<Vec<ocr::Word>>,
    /// First and last selected word, in the order they were picked.
    sel: Option<(usize, usize)>,
    selecting: bool,
    text_req: u32,
    hwnd: HWND,
    dark: bool,
    accent: Color,
    scale: f32,
    w: f32,
    h: f32,
    img: Option<ImageBuf>,
    base_px: Vec<u32>, // original unannotated pixels for eraser
    undo: Vec<ImageBuf>,
    redo: Vec<ImageBuf>,
    step_num: u32,
    tool: Tool,
    color_idx: usize,
    size_idx: usize,
    delay_sec: u32,
    drawing: bool,
    drag_start: (i32, i32),
    last_pt: (i32, i32),
    preview_base: Vec<u32>,
    status: String,
    hover: Option<usize>,
    hits: Vec<(Rect, Hit)>,
    tracking: bool,
    msg_settings: u32,
}

thread_local! {
    static STATE: RefCell<Option<Box<AppState>>> = const { RefCell::new(None) };
}

fn take_cotask_pwstr(p: PWSTR) -> String {
    if p.0.is_null() {
        return String::new();
    }
    // SAFETY: Windows gives a text with a zero at its end; it is freed once.
    unsafe {
        let mut n = 0usize;
        while *p.0.add(n) != 0 {
            n += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p.0, n));
        CoTaskMemFree(Some(p.0 as *const c_void));
        s
    }
}

fn load_image_wic(path: &Path) -> Option<ImageBuf> {
    let f: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER) }.ok()?;
    let dec = aether_shell_core::media::picfile::decoder(&f, path).ok()?;
    let frame = unsafe { dec.GetFrame(0) }.ok()?;
    let (mut w, mut h) = (0u32, 0u32);
    unsafe { frame.GetSize(&mut w, &mut h) }.ok()?;
    if w == 0 || h == 0 || w > 16384 || h > 16384 {
        return None;
    }
    let src: &IWICBitmapSource = &frame;
    let conv = unsafe { f.CreateFormatConverter() }.ok()?;
    unsafe {
        conv.Initialize(src, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None::<&IWICPalette>, 0.0, WICBitmapPaletteTypeCustom)
    }
    .ok()?;
    let mut px = vec![0u32; (w * h) as usize];
    // SAFETY: the same memory, seen as bytes.
    let bytes = unsafe { std::slice::from_raw_parts_mut(px.as_mut_ptr() as *mut u8, px.len() * 4) };
    unsafe { conv.CopyPixels(std::ptr::null(), w * 4, bytes) }.ok()?;
    Some(ImageBuf { w: w as i32, h: h as i32, px })
}

fn save_png_wic(path: &Path, img: &ImageBuf) -> bool {
    let Ok(f) = (unsafe { CoCreateInstance::<_, IWICImagingFactory>(&CLSID_WICImagingFactory, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER) }) else {
        return false;
    };
    let Ok(stream) = (unsafe { f.CreateStream() }) else { return false };
    let pw = to_wide_z(&path.to_string_lossy());
    if unsafe { stream.InitializeFromFilename(pcw(&pw), GENERIC_WRITE.0) }.is_err() {
        return false;
    }
    let Ok(enc) = (unsafe { f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()) }) else { return false };
    if unsafe { enc.Initialize(&stream, WICBitmapEncoderNoCache) }.is_err() {
        return false;
    }
    let mut frame = None;
    if unsafe { enc.CreateNewFrame(&mut frame, std::ptr::null_mut()) }.is_err() {
        return false;
    }
    let Some(frame) = frame else { return false };
    if unsafe { frame.Initialize(None) }.is_err() {
        return false;
    }
    if unsafe { frame.SetSize(img.w as u32, img.h as u32) }.is_err() {
        return false;
    }
    let mut fmt = GUID_WICPixelFormat32bppBGRA;
    if unsafe { frame.SetPixelFormat(&mut fmt) }.is_err() {
        return false;
    }
    // SAFETY: the same memory, seen as bytes.
    let raw = unsafe { std::slice::from_raw_parts(img.px.as_ptr() as *const u8, img.px.len() * 4) };
    if unsafe { frame.WritePixels(img.h as u32, (img.w * 4) as u32, raw) }.is_err() {
        return false;
    }
    let _ = unsafe { frame.Commit() };
    unsafe { enc.Commit() }.is_ok()
}

fn copy_image_to_clipboard(hwnd: HWND, img: &ImageBuf) -> bool {
    let hdr_sz = std::mem::size_of::<BITMAPINFOHEADER>();
    let px_bytes = img.px.len() * 4;
    let total = hdr_sz + px_bytes;
    // SAFETY: the block has `total` bytes, which is what is written; Windows owns it once SetClipboardData has
    // worked.
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let ok = if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, total) {
            let ptr = GlobalLock(hmem) as *mut u8;
            if !ptr.is_null() {
                let hdr = BITMAPINFOHEADER {
                    biSize: hdr_sz as u32,
                    biWidth: img.w,
                    biHeight: -img.h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    biSizeImage: px_bytes as u32,
                    ..Default::default()
                };
                std::ptr::copy_nonoverlapping(&hdr as *const _ as *const u8, ptr, hdr_sz);
                std::ptr::copy_nonoverlapping(img.px.as_ptr() as *const u8, ptr.add(hdr_sz), px_bytes);
                let _ = GlobalUnlock(hmem);
                SetClipboardData(8 /* CF_DIB */, Some(windows::Win32::Foundation::HANDLE(hmem.0))).is_ok()
            } else {
                false
            }
        } else {
            false
        };
        let _ = CloseClipboard();
        ok
    }
}

fn capture_screen_buf(hide_hwnd: HWND, delay_sec: u32) -> Option<ImageBuf> {
    unsafe {
        let _ = ShowWindow(hide_hwnd, SW_HIDE);
        let wait_ms = if delay_sec > 0 { delay_sec as u64 * 1000 } else { 160 };
        std::thread::sleep(std::time::Duration::from_millis(wait_ms));
        let w = GetSystemMetrics(SM_CXSCREEN).max(1);
        let h = GetSystemMetrics(SM_CYSCREEN).max(1);
        let sdc = GetDC(None);
        let mdc = CreateCompatibleDC(Some(sdc));
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let out = if let Ok(bmp) = CreateDIBSection(Some(mdc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            let old = SelectObject(mdc, HGDIOBJ(bmp.0));
            let _ = BitBlt(mdc, 0, 0, w, h, Some(sdc), 0, 0, SRCCOPY);
            SelectObject(mdc, old);
            let mut px = vec![0u32; (w * h) as usize];
            if !bits.is_null() {
                std::ptr::copy_nonoverlapping(bits as *const u32, px.as_mut_ptr(), px.len());
                for p in &mut px {
                    *p |= 0xFF00_0000;
                }
            }
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            Some(ImageBuf { w, h, px })
        } else {
            None
        };
        let _ = DeleteDC(mdc);
        ReleaseDC(None, sdc);
        let _ = ShowWindow(hide_hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hide_hwnd);
        out
    }
}

#[link(name = "user32")]
extern "system" {
    fn PrintWindow(hwnd: HWND, hdcblt: HDC, nflags: u32) -> i32;
}

fn list_capturable_windows(self_hwnd: HWND) -> Vec<(HWND, String)> {
    struct Ctx {
        self_hwnd: HWND,
        out: Vec<(HWND, String)>,
    }
    unsafe extern "system" fn cb(w: HWND, lp: LPARAM) -> BOOL {
        let ctx = &mut *(lp.0 as *mut Ctx);
        if ctx.out.len() >= 20 || w == ctx.self_hwnd {
            return BOOL(1);
        }
        if !IsWindowVisible(w).as_bool() || IsIconic(w).as_bool() {
            return BOOL(1);
        }
        let mut cloaked: u32 = 0;
        let _ = DwmGetWindowAttribute(w, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut c_void, 4);
        if cloaked != 0 {
            return BOOL(1);
        }
        let mut rc = RECT::default();
        if GetWindowRect(w, &mut rc).is_err() || (rc.right - rc.left) < 80 || (rc.bottom - rc.top) < 60 {
            return BOOL(1);
        }
        let mut buf = [0u16; 256];
        let n = GetWindowTextW(w, &mut buf) as usize;
        if n == 0 {
            return BOOL(1);
        }
        let title = String::from_utf16_lossy(&buf[..n]).trim().to_string();
        if title.is_empty() || title == "Program Manager" {
            return BOOL(1);
        }
        ctx.out.push((w, title));
        BOOL(1)
    }
    let mut ctx = Ctx { self_hwnd, out: Vec::new() };
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut ctx as *mut Ctx as isize));
    }
    ctx.out
}

fn capture_window_buf(target: HWND, delay_sec: u32) -> Option<ImageBuf> {
    if delay_sec > 0 {
        std::thread::sleep(std::time::Duration::from_millis(delay_sec as u64 * 1000));
    }
    unsafe {
        let mut rc = RECT::default();
        GetWindowRect(target, &mut rc).ok()?;
        let w = (rc.right - rc.left).max(1);
        let h = (rc.bottom - rc.top).max(1);
        let sdc = GetDC(None);
        let mdc = CreateCompatibleDC(Some(sdc));
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let out = if let Ok(bmp) = CreateDIBSection(Some(mdc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            let old = SelectObject(mdc, HGDIOBJ(bmp.0));
            let ok = PrintWindow(target, mdc, 2 /* PW_RENDERFULLCONTENT */) != 0
                || PrintWindow(target, mdc, 0) != 0;
            SelectObject(mdc, old);
            if ok && !bits.is_null() {
                let mut px = vec![0u32; (w * h) as usize];
                std::ptr::copy_nonoverlapping(bits as *const u32, px.as_mut_ptr(), px.len());
                for p in &mut px {
                    *p |= 0xFF00_0000;
                }
                let _ = DeleteObject(HGDIOBJ(bmp.0));
                Some(ImageBuf { w, h, px })
            } else {
                let _ = DeleteObject(HGDIOBJ(bmp.0));
                None
            }
        } else {
            None
        };
        let _ = DeleteDC(mdc);
        ReleaseDC(None, sdc);
        out
    }
}

/// Capture the main screen, or one window, into a PNG without opening the app. Returns the picture size.
pub fn capture_to(window: Option<HWND>, path: &Path) -> Result<(i32, i32), String> {
    let img = match window {
        Some(h) => capture_window_buf(h, 0),
        None => capture_screen_buf(HWND::default(), 0),
    }
    .ok_or("Windows did not deliver a picture")?;
    if save_png_wic(path, &img) { Ok((img.w, img.h)) } else { Err(format!("{} could not be written", path.display())) }
}

/// The text on the screen, in one window, or in a picture file, without opening the app.
pub fn read_text(window: Option<HWND>, file: Option<&Path>) -> Result<String, String> {
    let img = match (file, window) {
        (Some(p), _) => load_image_wic(p).ok_or_else(|| format!("{} could not be opened as a picture", p.display()))?,
        (None, Some(h)) => capture_window_buf(h, 0).ok_or("Windows did not deliver a picture")?,
        (None, None) => capture_screen_buf(HWND::default(), 0).ok_or("Windows did not deliver a picture")?,
    };
    ocr::read(&img.px, img.w as u32, img.h as u32).map(|w| ocr::join(&w))
}

/// Folder for captures from the settings.
pub fn capture_dir() -> String {
    screenshot_dir(&settings_capture_folder())
}

fn pick_open(owner: HWND) -> Option<PathBuf> {
    let dlg: IFileOpenDialog = unsafe { CoCreateInstance(&FileOpenDialog, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER) }.ok()?;
    let n1 = to_wide_z("Images (*.png;*.jpg;*.bmp)");
    let s1 = to_wide_z("*.png;*.jpg;*.jpeg;*.bmp;*.webp");
    let filters = [COMDLG_FILTERSPEC { pszName: pcw(&n1), pszSpec: pcw(&s1) }];
    unsafe {
        let _ = dlg.SetFileTypes(&filters);
        dlg.Show(Some(owner)).ok()?;
        let item = dlg.GetResult().ok()?;
        let s = take_cotask_pwstr(item.GetDisplayName(SIGDN_FILESYSPATH).ok()?);
        (!s.is_empty()).then(|| PathBuf::from(s))
    }
}

/// Folder where screenshots are saved (shared via `aether_core::pe_info`).
pub use aether_core::pe_info::{screenshot_dir, screenshot_fallback_dir};

/// `[capture] folder` from the AetherRS settings.ini next to this exe ("" when unset).
fn settings_capture_folder() -> String {
    let ini = crate::log::exe_dir().join("settings.ini");
    let Ok(text) = std::fs::read_to_string(&ini) else { return String::new() };
    let mut in_sec = false;
    for line in text.lines() {
        let l = line.trim().trim_start_matches('\u{feff}');
        if l.starts_with('[') {
            in_sec = l.eq_ignore_ascii_case("[capture]");
        } else if in_sec {
            if let Some((k, v)) = l.split_once('=') {
                if k.trim().eq_ignore_ascii_case("folder") {
                    return v.trim().to_string();
                }
            }
        }
    }
    String::new()
}

/// Automatic timestamped filename (`Screenshot-YYYY-MM-DD-HHMMSS.png`) (`71-22` / `Desktop.md §12`).
pub fn default_screenshot_name() -> String {
    // SAFETY: GetLocalTime writes into a valid stack SYSTEMTIME.
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!(
        "Screenshot-{:04}-{:02}-{:02}-{:02}{:02}{:02}.png",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

fn pick_save(owner: HWND) -> Option<PathBuf> {
    let dlg: IFileSaveDialog = unsafe { CoCreateInstance(&FileSaveDialog, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER) }.ok()?;
    let n1 = to_wide_z("PNG Image (*.png)");
    let s1 = to_wide_z("*.png");
    let filters = [COMDLG_FILTERSPEC { pszName: pcw(&n1), pszSpec: pcw(&s1) }];
    let ext = to_wide_z("png");
    let name = to_wide_z(&default_screenshot_name());
    unsafe {
        let _ = dlg.SetFileTypes(&filters);
        let _ = dlg.SetDefaultExtension(pcw(&ext));
        let _ = dlg.SetFileName(pcw(&name));
        let dir = screenshot_dir(&settings_capture_folder());
        if Path::new(&dir).is_dir() {
            let folder: windows::core::Result<windows::Win32::UI::Shell::IShellItem> =
                windows::Win32::UI::Shell::SHCreateItemFromParsingName(&windows::core::HSTRING::from(dir.as_str()), None);
            if let Ok(folder) = folder {
                let _ = dlg.SetFolder(&folder);
            }
        }
        dlg.Show(Some(owner)).ok()?;
        let item = dlg.GetResult().ok()?;
        let s = take_cotask_pwstr(item.GetDisplayName(SIGDN_FILESYSPATH).ok()?);
        (!s.is_empty()).then(|| PathBuf::from(s))
    }
}

impl AppState {
    /// The picture changed: words found earlier no longer belong to it.
    fn text_off(&mut self) {
        self.text_on = false;
        self.selecting = false;
        self.words = None;
        self.sel = None;
        self.text_req = self.text_req.wrapping_add(1);
    }

    fn toggle_text(&mut self) {
        if self.text_on {
            self.text_off();
            self.status.clear();
            return;
        }
        let Some(img) = &self.img else {
            self.status = "Capture or open a picture first".into();
            return;
        };
        self.text_req = self.text_req.wrapping_add(1);
        self.text_on = true;
        self.status = "Looking for text\u{2026}".into();
        let (px, w, h) = (img.px.clone(), img.w as u32, img.h as u32);
        let (to, req) = (self.hwnd.0 as isize, self.text_req);
        std::thread::spawn(move || {
            // SAFETY: COM for this thread only, closed below.
            let com = unsafe { CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
            let _ = WORDS.post_raw(to, MSG_WORDS, req as usize, ocr::read(&px, w, h));
            if com.is_ok() {
                // SAFETY: opened above on this thread.
                unsafe { CoUninitialize() };
            }
        });
    }

    fn words_ready(&mut self, req: u32, res: Result<Vec<ocr::Word>, String>) {
        if !self.text_on || req != self.text_req {
            return;
        }
        match res {
            Ok(w) if w.is_empty() => {
                self.text_off();
                self.status = "No text found in this picture".into();
            }
            Ok(w) => {
                let many = if w.len() == 1 { "1 word".to_string() } else { format!("{} words", w.len()) };
                self.status = format!("{many} found. Drag over the text to select it, or press Copy for all of it");
                self.words = Some(w);
            }
            Err(e) => {
                self.text_off();
                self.status = e;
            }
        }
    }

    /// Copy the selected words, or all of them. False when no words are shown.
    fn copy_words(&mut self) -> bool {
        let Some(words) = self.words.as_ref().filter(|_| self.text_on) else { return false };
        let part = match self.sel {
            Some((a, b)) => &words[a.min(b)..=a.max(b)],
            None => &words[..],
        };
        self.status = if aether_core::clipboard::set_text(self.hwnd, &ocr::join(part)) {
            format!("Copied {}", if part.len() == 1 { format!("\u{201C}{}\u{201D}", part[0].text) } else { format!("{} words", part.len()) })
        } else {
            "The clipboard is in use by another app. Try again".into()
        };
        true
    }

    /// The picture with the words marked, while text is being selected.
    fn marked(&self) -> Option<Vec<u32>> {
        let (img, words) = (self.img.as_ref()?, self.words.as_ref().filter(|_| self.text_on)?);
        let sel = self.sel.map(|(a, b)| a.min(b)..=a.max(b));
        let a = self.accent;
        let ink = [(a.r * 255.0) as u32, (a.g * 255.0) as u32, (a.b * 255.0) as u32];
        let mut px = img.px.clone();
        for (i, w) in words.iter().enumerate() {
            let on = sel.as_ref().is_some_and(|s| s.contains(&i));
            let share = if on { 115 } else { 30 };
            let m = w.h * 0.12;
            // A selection runs through to the next word on the line.
            let next = words.get(i + 1).filter(|n| on && n.line == w.line && n.x > w.x && sel.as_ref().is_some_and(|s| s.contains(&(i + 1))));
            let right = next.map_or(w.x + w.w + m, |n| n.x - m);
            let (x0, x1) = (((w.x - m).max(0.0)) as usize, (right.max(0.0) as usize).min(img.w as usize));
            let (y0, y1) = (((w.y - m).max(0.0)) as usize, ((w.y + w.h + m) as usize).min(img.h as usize));
            for y in y0..y1 {
                for p in &mut px[y * img.w as usize..][x0.min(x1)..x1] {
                    let mix = |s: u32, c: u32| (((*p >> s) & 255) * (255 - share) + c * share) / 255;
                    *p = 0xFF00_0000 | mix(16, ink[0]) << 16 | mix(8, ink[1]) << 8 | mix(0, ink[2]);
                }
            }
        }
        Some(px)
    }

    /// The picture position under a window position, also outside the picture.
    fn img_pos(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let (r, z) = self.canvas_fit_rect()?;
        Some(((x - r.left) / z, (y - r.top) / z))
    }

    fn set_image(&mut self, img: ImageBuf, status: &str) {
        self.text_off();
        self.base_px = img.px.clone();
        self.img = Some(img);
        self.undo.clear();
        self.redo.clear();
        self.step_num = 1;
        self.status = status.into();
    }

    fn push_undo(&mut self) {
        if let Some(img) = &self.img {
            self.undo.push(img.clone());
            if self.undo.len() > 24 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
    }

    fn canvas_fit_rect(&self) -> Option<(Rect, f32)> {
        let img = self.img.as_ref()?;
        let pad = 18.0;
        let top = 62.0;
        let bot = self.h - 32.0;
        let avail_w = (self.w - pad * 2.0).max(40.0);
        let avail_h = (bot - top).max(40.0);
        // Never upscale past 1 image pixel per screen pixel (1/scale DIP), so the preview stays sharp.
        let z = (avail_w / img.w as f32).min(avail_h / img.h as f32).min(1.0 / self.scale.max(1.0));
        let dw = img.w as f32 * z;
        let dh = img.h as f32 * z;
        let lx = (self.w - dw) * 0.5;
        let ty = top + (avail_h - dh) * 0.5;
        Some((Rect { left: lx, top: ty, right: lx + dw, bottom: ty + dh }, z))
    }

    fn dip_to_img(&self, x: f32, y: f32) -> Option<(i32, i32)> {
        let (r, z) = self.canvas_fit_rect()?;
        let img = self.img.as_ref()?;
        if x < r.left || x > r.right || y < r.top || y > r.bottom {
            return None;
        }
        let ix = ((x - r.left) / z).round() as i32;
        let iy = ((y - r.top) / z).round() as i32;
        Some((ix.clamp(0, img.w - 1), iy.clamp(0, img.h - 1)))
    }

    fn paint(&mut self, hdc: HDC) {
        let pw = (self.w * self.scale).round().max(1.0) as i32;
        let ph = (self.h * self.scale).round().max(1.0) as i32;
        let Some(c) = Canvas::new(pw, ph, self.scale) else { return };
        c.set_mica(true);
        c.backdrop(self.dark);
        let mut hits: Vec<(Rect, Hit)> = Vec::new();

        let dark = self.dark;
        let th = aether_ui::ThemeTokens::for_mode(dark);
        let text = th.text_primary.to_d2d();
        let sub = th.text_secondary.to_d2d();
        let muted = th.text_muted.to_d2d();
        let bar = if dark { rgba(18, 16, 34, 0.78) } else { rgba(248, 250, 255, 0.88) };
        let border = th.glass_border.to_d2d();
        let line = th.sidebar_border.to_d2d();
        let btn_bg = th.pill_bg.to_d2d();
        let btn_hov = th.pill_hover.to_d2d();
        let card_bg = th.card_bg.to_d2d();

        let f_btn = Font::new("Segoe UI Variable Text", 12.0, 600, true, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);
        let f_chip = Font::new("Segoe UI Variable Text", 11.0, 500, true, self.scale);
        let f_hint = Font::new("Segoe UI Variable Text", 13.0, 400, true, self.scale);
        let f_ico = Font::new("Segoe Fluent Icons", 16.0, 400, true, self.scale);
        let f_h1 = Font::new("Segoe UI Variable Display", 18.0, 600, true, self.scale);

        // Top toolbar (y: 0..52)
        c.fill(Rect { left: 0.0, top: 0.0, right: self.w, bottom: 52.0 }, 0.0, bar);
        c.line(0.0, 51.5, self.w, 51.5, line, 1.0);

        let hover = self.hover;
        let accent = th.accent.to_d2d();
        let accent_hov = th.accent_hover.to_d2d();
        let accent_soft = th.accent_soft.to_d2d();
        let on_accent = th.accent_ink.to_d2d();

        let draw_primary = |hits: &mut Vec<(Rect, Hit)>, r: Rect, lbl: &str, hit: Hit| {
            let idx = hits.len();
            let bg = if hover == Some(idx) { accent_hov } else { accent };
            c.fill(r, 7.0, bg);
            c.text(lbl, &f_btn, r, on_accent);
            hits.push((r, hit));
        };

        // Crisp mode pill or icon button with active indicator bar; hover hint appears in status bar.
        let draw_ico = |hits: &mut Vec<(Rect, Hit)>, x: f32, glyph: &str, active: bool, enabled: bool, hit: Hit| {
            let r = Rect { left: x, top: 9.0, right: x + 36.0, bottom: 43.0 };
            let idx = hits.len();
            let is_hot = hover == Some(idx);
            if active {
                c.fill(r, 7.0, accent_soft);
                c.stroke(r, 7.0, accent, 1.2);
                c.fill(Rect { left: r.left + 8.0, top: r.bottom - 2.5, right: r.right - 8.0, bottom: r.bottom }, 1.25, accent);
            } else if enabled && is_hot {
                c.fill(r, 7.0, btn_hov);
                c.stroke(r, 7.0, border, 1.0);
            }
            let ink = if !enabled {
                muted
            } else if active {
                accent
            } else {
                text
            };
            let (cx, cy) = (x + 18.0, 26.0);
            match hit {
                Hit::Tool(Tool::RectShape) => c.stroke(Rect { left: cx - 8.0, top: cy - 6.0, right: cx + 8.0, bottom: cy + 6.0 }, 1.5, ink, 1.6),
                Hit::Tool(Tool::Arrow) => {
                    c.line(cx - 7.0, cy + 7.0, cx + 7.0, cy - 7.0, ink, 1.6);
                    c.line(cx + 7.0, cy - 7.0, cx - 0.5, cy - 7.0, ink, 1.6);
                    c.line(cx + 7.0, cy - 7.0, cx + 7.0, cy + 0.5, ink, 1.6);
                }
                Hit::Tool(Tool::StepCallout) => {
                    c.stroke(Rect { left: cx - 8.0, top: cy - 8.0, right: cx + 8.0, bottom: cy + 8.0 }, 8.0, ink, 1.5);
                    c.text(&format!("{}", self.step_num.min(99)), &f_chip, r, ink);
                }
                Hit::Tool(Tool::TextLabel) => c.text("A", &f_btn, r, ink),
                _ => c.text(glyph, &f_ico, r, ink),
            }
            hits.push((r, hit));
        };
        let sep = |x: f32| c.line(x, 14.0, x, 38.0, border, 1.0);

        let mut x = 10.0f32;
        let new_w = (c.text_w("New", &f_btn) + 38.0).max(66.0);
        let new_r = Rect { left: x, top: 10.0, right: x + new_w, bottom: 42.0 };
        draw_primary(&mut hits, new_r, &format!("+  {}", crate::lang::tr("New")), Hit::NewCapture);
        x += new_w + 6.0;
        draw_ico(&mut hits, x, "\u{E737}", false, true, Hit::CaptureWindow);
        x += 38.0;
        if self.delay_sec > 0 {
            let dr = Rect { left: x, top: 9.0, right: x + 36.0, bottom: 43.0 };
            c.fill(dr, 7.0, accent_soft);
            c.stroke(dr, 7.0, accent, 1.2);
            c.fill(Rect { left: dr.left + 8.0, top: dr.bottom - 2.5, right: dr.right - 8.0, bottom: dr.bottom }, 1.25, accent);
            c.text(&format!("{}s", self.delay_sec), &f_btn, dr, accent);
            hits.push((dr, Hit::DelayNext));
        } else {
            draw_ico(&mut hits, x, "\u{E916}", false, true, Hit::DelayNext);
        }
        x += 38.0;
        draw_ico(&mut hits, x, "\u{E8E5}", false, true, Hit::OpenFile);
        x += 42.0;
        sep(x);
        x += 7.0;
        for (t, glyph) in [
            (Tool::Pen, "\u{ED63}"),
            (Tool::Highlighter, "\u{E7E6}"),
            (Tool::RectShape, ""),
            (Tool::Arrow, ""),
            (Tool::Pixelate, "\u{E80A}"),
            (Tool::StepCallout, ""),
            (Tool::TextLabel, ""),
            (Tool::Crop, "\u{E7A8}"),
            (Tool::Eraser, "\u{E75C}"),
            (Tool::PickColor, "\u{EF3C}"),
        ] {
            draw_ico(&mut hits, x, glyph, !self.text_on && self.tool == t, true, Hit::Tool(t));
            x += 36.0;
        }
        x += 4.0;
        sep(x);
        x += 7.0;
        // All swatches need room next to the right-aligned mode & action buttons; narrow windows cycle one swatch.
        let right_zone = 294.0;
        let all = x + SWATCHES.len() as f32 * 24.0 + 40.0 <= self.w - right_zone;
        for (i, &(r, g, b)) in SWATCHES.iter().enumerate() {
            if !all && i != self.color_idx {
                continue;
            }
            let sr = Rect { left: x, top: 14.0, right: x + 22.0, bottom: 38.0 };
            let s_hot = hover == Some(hits.len());
            if s_hot && self.color_idx != i {
                c.stroke(Rect { left: x + 1.0, top: 15.0, right: x + 21.0, bottom: 37.0 }, 10.0, border, 1.5);
            }
            c.circle(x + 11.0, 26.0, 8.5, border);
            c.circle(x + 11.0, 26.0, 7.5, rgba(r, g, b, 1.0));
            if self.color_idx == i {
                c.stroke(Rect { left: x + 0.5, top: 14.5, right: x + 21.5, bottom: 37.5 }, 10.5, accent, 2.0);
            }
            hits.push((sr, if all { Hit::Color(i) } else { Hit::ColorNext }));
            x += 24.0;
        }
        x += 4.0;
        // Line width pill, shown as a dot of that size.
        let zr = Rect { left: x, top: 9.0, right: x + 34.0, bottom: 43.0 };
        let z_hot = hover == Some(hits.len());
        c.fill(zr, 7.0, if z_hot { btn_hov } else { btn_bg });
        c.stroke(zr, 7.0, if z_hot { border } else { line }, 1.0);
        c.circle(x + 17.0, 26.0, 1.8 + self.size_idx as f32 * 2.1, text);
        hits.push((zr, Hit::SizeNext));

        // Clean dividers + right-aligned Beautify / Pin / Text OCR | Undo / Redo / Copy / Save action buttons.
        let has_img = self.img.is_some();
        let has_undo = !self.undo.is_empty();
        let has_redo = !self.redo.is_empty();
        if x + 38.0 < self.w - 284.0 {
            sep(self.w - 284.0);
        }
        draw_ico(&mut hits, self.w - 278.0, "\u{F4A5}", false, has_img, Hit::Beautify);
        draw_ico(&mut hits, self.w - 242.0, "\u{E718}", false, has_img, Hit::PinToScreen);
        draw_ico(&mut hits, self.w - 206.0, "\u{E8D2}", self.text_on, has_img, Hit::Text);
        sep(self.w - 165.0);
        draw_ico(&mut hits, self.w - 158.0, "\u{E7A7}", false, has_undo, Hit::Undo);
        draw_ico(&mut hits, self.w - 120.0, "\u{E7A6}", false, has_redo, Hit::Redo);
        draw_ico(&mut hits, self.w - 82.0, "\u{E8C8}", false, has_img, Hit::Copy);
        draw_ico(&mut hits, self.w - 44.0, "\u{E74E}", false, has_img, Hit::Save);

        // Landing state when no image is loaded
        if self.img.is_none() {
            let cw = 468.0f32.min((self.w - 32.0).max(260.0));
            let ch = 196.0;
            let card = Rect { left: (self.w - cw) * 0.5, top: (self.h - ch) * 0.5, right: (self.w + cw) * 0.5, bottom: (self.h + ch) * 0.5 };
            c.fill(card, 12.0, card_bg);
            c.stroke(card, 12.0, border, 1.0);

            let badge = Rect { left: self.w * 0.5 - 22.0, top: card.top + 20.0, right: self.w * 0.5 + 22.0, bottom: card.top + 64.0 };
            c.fill(badge, 12.0, accent_soft);
            c.stroke(badge, 12.0, accent, 1.0);
            c.text("\u{E722}", &f_ico, badge, accent);

            c.text("Snipping Tool", &f_h1, Rect { left: card.left + 16.0, top: card.top + 72.0, right: card.right - 16.0, bottom: card.top + 100.0 }, text);
            c.text(
                "Click + New to capture your screen, pick a window, or drop a picture.",
                &f_hint,
                Rect { left: card.left + 18.0, top: card.top + 104.0, right: card.right - 18.0, bottom: card.top + 126.0 },
                sub,
            );

            // Shortcut hint chips row
            c.line(card.left + 20.0, card.bottom - 52.0, card.right - 20.0, card.bottom - 52.0, line, 1.0);
            let chips = ["Ctrl+T Text OCR", "Ctrl+C Copy", "Ctrl+Z Undo", "C Pick Color"];
            let chip_w = ((cw - 36.0 - 18.0) / 4.0).max(60.0);
            let mut cx = card.left + 18.0;
            for lbl in chips {
                let cr = Rect { left: cx, top: card.bottom - 40.0, right: cx + chip_w, bottom: card.bottom - 14.0 };
                c.fill(cr, 6.0, btn_bg);
                c.stroke(cr, 6.0, line, 1.0);
                c.text(lbl, &f_chip, cr, sub);
                cx += chip_w + 6.0;
            }
        }

        // Status bar
        c.fill(Rect { left: 0.0, top: self.h - 26.0, right: self.w, bottom: self.h }, 0.0, bar);
        c.line(0.0, self.h - 25.5, self.w, self.h - 25.5, line, 1.0);
        let hint: Option<String> = self.hover.and_then(|i| hits.get(i)).map(|(_, h)| match h {
            Hit::NewCapture => "New full-screen capture".into(),
            Hit::CaptureWindow => "Capture a specific window".into(),
            Hit::DelayNext => "Capture delay (off, 3s, or 5s)".into(),
            Hit::OpenFile => "Open an image file".into(),
            Hit::Tool(Tool::Pen) => "Pen tool".into(),
            Hit::Tool(Tool::Highlighter) => "Highlighter tool".into(),
            Hit::Tool(Tool::RectShape) => "Rectangle outline tool".into(),
            Hit::Tool(Tool::Arrow) => "Arrow callout tool".into(),
            Hit::Tool(Tool::Pixelate) => "Pixelate / blur sensitive area (drag box)".into(),
            Hit::Tool(Tool::StepCallout) => format!("Numbered step badge (next: {}) — click on image", self.step_num),
            Hit::Tool(Tool::TextLabel) => "Add text label pill — click on image".into(),
            Hit::Tool(Tool::Crop) => "Crop image — drag selection box".into(),
            Hit::Tool(Tool::Eraser) => "Eraser tool".into(),
            Hit::Tool(Tool::PickColor) => "Pick a color from the picture (or press C anywhere)".into(),
            Hit::Color(_) => "Stroke color".into(),
            Hit::ColorNext => "Cycle stroke color".into(),
            Hit::SizeNext => format!("Line width: {} px (click to cycle)", SIZES[self.size_idx]),
            Hit::Beautify => "Beautify with rounded frame, shadow & gradient backdrop".into(),
            Hit::PinToScreen => "Pin screenshot floating always-on-top (Ctrl+P)".into(),
            Hit::Undo => "Undo last edit (Ctrl+Z)".into(),
            Hit::Redo => "Redo edit (Ctrl+Y)".into(),
            Hit::Text => "Select & copy text in picture (Ctrl+T)".into(),
            Hit::Copy if self.words.is_some() => "Copy selected text (Ctrl+C)".into(),
            Hit::Copy => "Copy image to clipboard (Ctrl+C)".into(),
            Hit::Save => "Save annotated PNG".into(),
        });
        let right_meta = if let Some(img) = &self.img {
            let mode = if self.text_on {
                "Text OCR"
            } else {
                match self.tool {
                    Tool::Pen => "Pen",
                    Tool::Highlighter => "Highlighter",
                    Tool::RectShape => "Rectangle",
                    Tool::Arrow => "Arrow",
                    Tool::Pixelate => "Pixelate",
                    Tool::StepCallout => "Step Badge",
                    Tool::TextLabel => "Text Label",
                    Tool::Crop => "Crop",
                    Tool::Eraser => "Eraser",
                    Tool::PickColor => "Eyedropper",
                }
            };
            format!("{mode}  \u{00B7}  {} px  \u{00B7}  {} \u{00D7} {} px", SIZES[self.size_idx], img.w, img.h)
        } else {
            "Ctrl+T Text  \u{00B7}  Ctrl+C Copy  \u{00B7}  C Pick Color".into()
        };
        let meta_w = (c.text_w(&right_meta, &f_sub) + 16.0).min(self.w * 0.45);
        let st_txt = if let Some(h) = hint {
            h
        } else if !self.status.is_empty() {
            self.status.clone()
        } else if let Some(img) = &self.img {
            format!("{} \u{00D7} {} px", img.w, img.h)
        } else {
            "Ready".into()
        };
        c.text(&st_txt, &f_sub, Rect { left: 12.0, top: self.h - 21.0, right: (self.w - meta_w - 16.0).max(80.0), bottom: self.h - 4.0 }, text);
        c.text(&right_meta, &f_sub, Rect { left: self.w - meta_w - 8.0, top: self.h - 21.0, right: self.w - 12.0, bottom: self.h - 4.0 }, muted);

        self.hits = hits;
        // Leave the picture's place alone: painting it empty first made it flash while drawing.
        let saved = unsafe { SaveDC(hdc) };
        if let Some((r, _)) = self.canvas_fit_rect() {
            let at = |v: f32| (v * self.scale).round() as i32;
            // SAFETY: only narrows what this paint may touch; restored right after.
            unsafe { ExcludeClipRect(hdc, at(r.left), at(r.top), at(r.right), at(r.bottom)) };
        }
        c.blit_with(hdc, &self.hits);
        // SAFETY: gives back the state saved above.
        let _ = unsafe { RestoreDC(hdc, saved) };
        let marked = self.marked();

        // Blit the annotated image on top of the canvas viewport using StretchDIBits.
        if let (Some(img), Some((r, _))) = (&self.img, self.canvas_fit_rect()) {
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: img.w,
                    biHeight: -img.h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dx = (r.left * self.scale).round() as i32;
            let dy = (r.top * self.scale).round() as i32;
            let mut dw = ((r.right - r.left) * self.scale).round().max(1.0) as i32;
            let mut dh = ((r.bottom - r.top) * self.scale).round().max(1.0) as i32;
            if (dw - img.w).abs() <= 1 && (dh - img.h).abs() <= 1 {
                // 1:1: copy pixels exactly instead of resampling by a rounding pixel.
                (dw, dh) = (img.w, img.h);
            }
            // The window is see-through where a pixel has no alpha, and GDI writes none when it scales: the picture was
            // mixed with the backdrop, so on a light theme only gray was left. Scaled beside, made opaque, then shown.
            let mut own = bi;
            (own.bmiHeader.biWidth, own.bmiHeader.biHeight) = (dw, -dh);
            // SAFETY: a bitmap of our own as large as the header says; everything is given back.
            unsafe {
                let mem = CreateCompatibleDC(Some(hdc));
                let mut bits: *mut c_void = std::ptr::null_mut();
                if let Ok(bmp) = CreateDIBSection(Some(mem), &own, DIB_RGB_COLORS, &mut bits, None, 0) {
                    let old = SelectObject(mem, bmp.into());
                    // HALFTONE averages pixels when shrinking; the default mode drops them (jagged, blurry text).
                    let _ = SetStretchBltMode(mem, HALFTONE);
                    let _ = SetBrushOrgEx(mem, 0, 0, None);
                    let src = marked.as_ref().unwrap_or(&img.px).as_ptr() as *const c_void;
                    StretchDIBits(mem, 0, 0, dw, dh, 0, 0, img.w, img.h, Some(src), &bi, DIB_RGB_COLORS, SRCCOPY);
                    let _ = GdiFlush();
                    for p in std::slice::from_raw_parts_mut(bits.cast::<u32>(), dw as usize * dh as usize) {
                        *p |= 0xFF00_0000;
                    }
                    let _ = BitBlt(hdc, dx, dy, dw, dh, Some(mem), 0, 0, SRCCOPY);
                    SelectObject(mem, old);
                    let _ = DeleteObject(bmp.into());
                }
                let _ = DeleteDC(mem);
            }
        }
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<usize> {
        for (i, &(r, _)) in self.hits.iter().enumerate().rev() {
            if x >= r.left && x <= r.right && y >= r.top && y <= r.bottom {
                return Some(i);
            }
        }
        None
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_GETMINMAXINFO {
        crate::app_frame::keep_min_size(h, lp, 700.0, 400.0);
        return LRESULT(0);
    }
    // Windows can send a message while an earlier one is still using the state (a resize that repaints a
    // child, for example). It gets the default handling instead of ending the app.
    if STATE.with(|c| c.try_borrow().is_err()) {
        return crate::app_frame::busy_message(h, msg, wp, lp);
    }
    let settings_m = STATE.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map_or(0, |s| s.msg_settings));
    if settings_m != 0 && msg == settings_m {
        STATE.with(|c| {
            if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                st.dark = want_dark();
                st.accent = accent_color();
                apply_frame(h, st.dark, true);
                let _ = InvalidateRect(Some(h), None, false);
            }
        });
        return LRESULT(0);
    }

    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => {
            let pw = (lp.0 & 0xFFFF) as u16 as f32;
            let ph = ((lp.0 >> 16) & 0xFFFF) as u16 as f32;
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.w = (pw / st.scale).max(1.0);
                    st.h = (ph / st.scale).max(1.0);
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let dpi = (wp.0 & 0xFFFF) as u32;
            let rc = *(lp.0 as *const RECT);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.scale = (dpi.max(96) as f32) / 96.0;
                }
            });
            let _ = SetWindowPos(h, None, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOZORDER | SWP_NOACTIVATE);
            return LRESULT(0);
        }
        WM_DROPFILES => {
            let hdrop = HDROP(wp.0 as *mut c_void);
            let mut buf = vec![0u16; 1024];
            let got = DragQueryFileW(hdrop, 0, Some(&mut buf)) as usize;
            DragFinish(hdrop);
            if got > 0 {
                let p = PathBuf::from(String::from_utf16_lossy(&buf[..got]));
                if let Some(img) = load_image_wic(&p) {
                    STATE.with(|c| {
                        if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                            st.set_image(img, &format!("Opened {}", p.display()));
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    });
                }
            }
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.paint(hdc);
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let (dx, dy) = (px / st.scale, py / st.scale);
                    if st.drawing {
                        if let Some((ix, iy)) = st.dip_to_img(dx, dy) {
                            let rgb = SWATCHES[st.color_idx];
                            let rad = SIZES[st.size_idx];
                            let tool = st.tool;
                            let prev = st.last_pt;
                            let start = st.drag_start;
                            if let Some(img) = st.img.as_mut() {
                                match tool {
                                    Tool::Pen => img.draw_line(prev.0, prev.1, ix, iy, rad, rgb, 1.0),
                                    Tool::Highlighter => img.draw_line(prev.0, prev.1, ix, iy, rad * 2, rgb, 0.30),
                                    Tool::Eraser => {
                                        let r2 = (rad * 2) * (rad * 2);
                                        for oy in -(rad * 2)..=(rad * 2) {
                                            for ox in -(rad * 2)..=(rad * 2) {
                                                if ox * ox + oy * oy <= r2 {
                                                    let xx = ix + ox;
                                                    let yy = iy + oy;
                                                    if xx >= 0 && yy >= 0 && xx < img.w && yy < img.h {
                                                        let k = (yy * img.w + xx) as usize;
                                                        if k < st.base_px.len() {
                                                            img.px[k] = st.base_px[k];
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    Tool::RectShape => {
                                        img.px.copy_from_slice(&st.preview_base);
                                        img.draw_rect_outline(start.0, start.1, ix, iy, rad.max(2), rgb);
                                    }
                                    Tool::Arrow => {
                                        img.px.copy_from_slice(&st.preview_base);
                                        img.draw_arrow(start.0, start.1, ix, iy, rad.max(2), rgb);
                                    }
                                    Tool::Pixelate => {
                                        img.px.copy_from_slice(&st.preview_base);
                                        img.pixelate_rect(start.0, start.1, ix, iy, (rad * 2).max(10));
                                    }
                                    Tool::Crop => {
                                        img.px.copy_from_slice(&st.preview_base);
                                        img.draw_rect_outline(start.0, start.1, ix, iy, 2, (255, 255, 255));
                                    }
                                    Tool::StepCallout | Tool::TextLabel | Tool::PickColor => {}
                                }
                            }
                            st.last_pt = (ix, iy);
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                        return;
                    }
                    if st.selecting {
                        let to = st.img_pos(dx, dy).and_then(|(x, y)| ocr::nearest(st.words.as_deref()?, x, y));
                        if let (Some(to), Some((from, was))) = (to, st.sel) {
                            if to != was {
                                st.sel = Some((from, to));
                                let _ = InvalidateRect(Some(h), None, false);
                            }
                        }
                        return;
                    }
                    if !st.tracking {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                        st.tracking = true;
                    }
                    let hit = st.hit_at(dx, dy);
                    if hit != st.hover {
                        st.hover = hit;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.tracking = false;
                    if st.hover.is_some() {
                        st.hover = None;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let mut deferred_hit: Option<Hit> = None;
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let (dx, dy) = (px / st.scale, py / st.scale);
                    if let Some(idx) = st.hit_at(dx, dy) {
                        let hit = st.hits[idx].1;
                        match hit {
                            Hit::NewCapture | Hit::CaptureWindow | Hit::OpenFile | Hit::Save => deferred_hit = Some(hit),
                            Hit::DelayNext => {
                                st.delay_sec = match st.delay_sec {
                                    0 => 3,
                                    3 => 5,
                                    _ => 0,
                                };
                                st.status = if st.delay_sec == 0 {
                                    "Capture delay: off".into()
                                } else {
                                    format!("Capture delay: {} seconds", st.delay_sec)
                                };
                            }
                            Hit::Tool(t) => {
                                if st.text_on {
                                    st.text_off();
                                    st.status.clear();
                                }
                                st.tool = t;
                            }
                            Hit::Text => st.toggle_text(),
                            Hit::Color(i) => st.color_idx = i,
                            Hit::ColorNext => st.color_idx = (st.color_idx + 1) % SWATCHES.len(),
                            Hit::SizeNext => st.size_idx = (st.size_idx + 1) % SIZES.len(),
                            Hit::Beautify => {
                                st.text_off();
                                st.push_undo();
                                if let Some(img) = st.img.as_ref() {
                                    let b = img.beautified();
                                    st.base_px = b.px.clone();
                                    st.img = Some(b);
                                    st.status = "Beautified with rounded frame & backdrop (Ctrl+Z to undo)".into();
                                }
                            }
                            Hit::PinToScreen => {
                                if let Some(img) = st.img.clone() {
                                    if spawn_pinned_window(img) {
                                        st.status = "Pinned floating on screen (scroll=opacity, right-click/Esc=close)".into();
                                    }
                                }
                            }
                            Hit::Undo => {
                                st.text_off();
                                if let Some(prev) = st.undo.pop() {
                                    if let Some(cur) = st.img.replace(prev) {
                                        st.redo.push(cur);
                                    }
                                    if let Some(img) = &st.img {
                                        if st.base_px.len() != img.px.len() {
                                            st.base_px = img.px.clone();
                                        }
                                    }
                                }
                            }
                            Hit::Redo => {
                                st.text_off();
                                if let Some(next) = st.redo.pop() {
                                    if let Some(cur) = st.img.replace(next) {
                                        st.undo.push(cur);
                                    }
                                    if let Some(img) = &st.img {
                                        if st.base_px.len() != img.px.len() {
                                            st.base_px = img.px.clone();
                                        }
                                    }
                                }
                            }
                            Hit::Copy => {
                                if st.copy_words() {
                                } else if let Some(img) = &st.img {
                                    if copy_image_to_clipboard(h, img) {
                                        st.status = "Copied to clipboard".into();
                                    }
                                }
                            }
                        }
                        let _ = InvalidateRect(Some(h), None, false);
                        return;
                    }
                    if st.text_on {
                        let hit = st.img_pos(dx, dy).zip(st.words.as_ref()).and_then(|((x, y), w)| {
                            ocr::on_word(w, x, y).then(|| ocr::nearest(w, x, y)).flatten()
                        });
                        st.sel = hit.map(|i| (i, i));
                        if hit.is_some() {
                            st.selecting = true;
                            let _ = SetCapture(h);
                        }
                        let _ = InvalidateRect(Some(h), None, false);
                        return;
                    }
                    if let Some((ix, iy)) = st.dip_to_img(dx, dy) {
                        if st.tool == Tool::PickColor {
                            if let Some(img) = &st.img {
                                if ix >= 0 && iy >= 0 && ix < img.w && iy < img.h {
                                    let idx = (iy * img.w + ix) as usize;
                                    if let Some(&px) = img.px.get(idx) {
                                        let r = ((px >> 16) & 0xFF) as u8;
                                        let g = ((px >> 8) & 0xFF) as u8;
                                        let b = (px & 0xFF) as u8;
                                        let hex = format!("#{r:02X}{g:02X}{b:02X}");
                                        let _ = aether_core::clipboard::set_text(h, &hex);
                                        st.status = format!("Picked {hex}  RGB({r}, {g}, {b}) — copied to clipboard");
                                        let _ = InvalidateRect(Some(h), None, false);
                                    }
                                }
                            }
                            return;
                        }
                        if st.tool == Tool::StepCallout {
                            st.push_undo();
                            let num = st.step_num;
                            let rgb = SWATCHES[st.color_idx];
                            let rad = 14 + st.size_idx as i32 * 4;
                            if let Some(img) = st.img.as_mut() {
                                img.draw_step_badge(ix, iy, num, rgb, rad);
                            }
                            st.step_num = st.step_num.saturating_add(1);
                            st.status = format!("Placed step #{num}");
                            let _ = InvalidateRect(Some(h), None, false);
                            return;
                        }
                        if st.tool == Tool::TextLabel {
                            deferred_hit = Some(Hit::Tool(Tool::TextLabel));
                            st.drag_start = (ix, iy);
                            return;
                        }
                        st.push_undo();
                        if let Some(img) = st.img.as_mut() {
                            st.preview_base = img.px.clone();
                            st.drawing = true;
                            st.drag_start = (ix, iy);
                            st.last_pt = (ix, iy);
                            if st.tool == Tool::Pen {
                                img.draw_disc(ix, iy, SIZES[st.size_idx], SWATCHES[st.color_idx], 1.0);
                            }
                            let _ = SetCapture(h);
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    }
                }
            });
            if let Some(hit) = deferred_hit {
                match hit {
                    Hit::NewCapture => {
                        let dsec = STATE.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map_or(0, |s| s.delay_sec));
                        if let Some(img) = capture_screen_buf(h, dsec) {
                            STATE.with(|c| {
                                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                                    let dims = format!("Captured {} x {} px", img.w, img.h);
                                    st.set_image(img, &dims);
                                    let _ = InvalidateRect(Some(h), None, false);
                                }
                            });
                        }
                    }
                    Hit::CaptureWindow => {
                        let wins = list_capturable_windows(h);
                        if wins.is_empty() {
                            STATE.with(|c| {
                                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                                    st.status = "No other visible windows found to capture".into();
                                    let _ = InvalidateRect(Some(h), None, false);
                                }
                            });
                        } else if let Ok(menu) = CreatePopupMenu() {
                            for (i, (_, title)) in wins.iter().enumerate() {
                                let short: String = if title.chars().count() > 50 {
                                    format!("{}...", title.chars().take(47).collect::<String>())
                                } else {
                                    title.clone()
                                };
                                let tw = to_wide_z(&short);
                                let _ = crate::lang::AppendMenuW(menu, MF_STRING, i + 1, pcw(&tw));
                            }
                            let mut pt = POINT { x: px as i32, y: py as i32 };
                            let _ = ClientToScreen(h, &mut pt);
                            let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN, pt.x, pt.y, None, h, None).0 as usize;
                            let _ = DestroyMenu(menu);
                            if picked > 0 && picked <= wins.len() {
                                let (target, ref title) = wins[picked - 1];
                                let dsec = STATE.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map_or(0, |s| s.delay_sec));
                                if let Some(img) = capture_window_buf(target, dsec) {
                                    let msg = format!("Captured window \"{}\" ({} x {} px)", title, img.w, img.h);
                                    STATE.with(|c| {
                                        if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                                            st.set_image(img, &msg);
                                            let _ = InvalidateRect(Some(h), None, false);
                                        }
                                    });
                                } else {
                                    STATE.with(|c| {
                                        if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                                            st.status = "Could not capture selected window".into();
                                            let _ = InvalidateRect(Some(h), None, false);
                                        }
                                    });
                                }
                            }
                        }
                    }
                    Hit::OpenFile => {
                        if let Some(p) = pick_open(h) {
                            if let Some(img) = load_image_wic(&p) {
                                STATE.with(|c| {
                                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                                        st.set_image(img, &format!("Opened {}", p.display()));
                                        let _ = InvalidateRect(Some(h), None, false);
                                    }
                                });
                            }
                        }
                    }
                    Hit::Tool(Tool::TextLabel) => {
                        if let Some(txt) = crate::app_frame::prompt_text(h, "Text Label", "Enter callout text:", "")
                            .filter(|s| !s.trim().is_empty())
                        {
                            STATE.with(|c| {
                                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                                    st.push_undo();
                                    let (ix, iy) = st.drag_start;
                                    let rgb = SWATCHES[st.color_idx];
                                    let fpx = 18 + st.size_idx as i32 * 6;
                                    if let Some(img) = st.img.as_mut() {
                                        img.draw_text_label(ix, iy, txt.trim(), rgb, fpx);
                                    }
                                    st.status = "Added text label".into();
                                    let _ = InvalidateRect(Some(h), None, false);
                                }
                            });
                        }
                    }
                    Hit::Save => {
                        if let Some(p) = pick_save(h) {
                            STATE.with(|c| {
                                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                                    if let Some(img) = &st.img {
                                        if save_png_wic(&p, img) {
                                            st.status = format!("Saved {}", p.display());
                                            let _ = InvalidateRect(Some(h), None, false);
                                        }
                                    }
                                }
                            });
                        }
                    }
                    _ => {}
                }
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if st.drawing && st.tool == Tool::Crop {
                        let (sx, sy) = st.drag_start;
                        let (ex, ey) = st.last_pt;
                        if let Some(img) = st.img.as_mut() {
                            img.px.copy_from_slice(&st.preview_base);
                            if let Some(cropped) = img.cropped(sx, sy, ex, ey) {
                                let msg = format!("Cropped to {} × {} px", cropped.w, cropped.h);
                                st.base_px = cropped.px.clone();
                                *img = cropped;
                                st.status = msg;
                            } else {
                                st.undo.pop();
                            }
                        }
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                    if st.drawing || st.selecting {
                        st.drawing = false;
                        st.selecting = false;
                        let _ = ReleaseCapture();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let done = STATE.with(|c| {
                let mut g = c.borrow_mut();
                let Some(st) = g.as_mut() else { return false };
                let did = match vk {
                    0x54 if ctrl => {
                        st.toggle_text();
                        true
                    }
                    0x1B if st.text_on => {
                        st.text_off();
                        st.status.clear();
                        true
                    }
                    0x41 if ctrl && st.words.is_some() => {
                        st.sel = st.words.as_ref().map(|w| (0, w.len() - 1));
                        true
                    }
                    0x43 if ctrl => st.copy_words(),
                    _ => false,
                };
                if did {
                    let _ = InvalidateRect(Some(h), None, false);
                }
                did
            });
            if done {
                return LRESULT(0);
            }
            if ctrl && vk == b'Z' as u16 {
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.text_off();
                        if let Some(prev) = st.undo.pop() {
                            if let Some(cur) = st.img.replace(prev) {
                                st.redo.push(cur);
                            }
                            if let Some(img) = &st.img {
                                if st.base_px.len() != img.px.len() {
                                    st.base_px = img.px.clone();
                                }
                            }
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    }
                });
                return LRESULT(0);
            } else if ctrl && vk == b'Y' as u16 {
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.text_off();
                        if let Some(next) = st.redo.pop() {
                            if let Some(cur) = st.img.replace(next) {
                                st.undo.push(cur);
                            }
                            if let Some(img) = &st.img {
                                if st.base_px.len() != img.px.len() {
                                    st.base_px = img.px.clone();
                                }
                            }
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    }
                });
                return LRESULT(0);
            } else if ctrl && vk == b'P' as u16 {
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        if let Some(img) = st.img.clone() {
                            if spawn_pinned_window(img) {
                                st.status = "Pinned floating on screen (scroll=opacity, right-click/Esc=close)".into();
                                let _ = InvalidateRect(Some(h), None, false);
                            }
                        }
                    }
                });
                return LRESULT(0);
            } else if !ctrl && vk == b'C' as u16 {
                // Sample color directly under screen cursor and copy #RRGGBB to clipboard.
                let mut pt = POINT::default();
                if GetCursorPos(&mut pt).is_ok() {
                    let sdc = GetDC(None);
                    let col = windows::Win32::Graphics::Gdi::GetPixel(sdc, pt.x, pt.y).0;
                    let _ = ReleaseDC(None, sdc);
                    let r = (col & 0xFF) as u8;
                    let g = ((col >> 8) & 0xFF) as u8;
                    let b = ((col >> 16) & 0xFF) as u8;
                    let hex = format!("#{r:02X}{g:02X}{b:02X}");
                    let _ = aether_core::clipboard::set_text(h, &hex);
                    STATE.with(|c| {
                        if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                            st.status = format!("Screen color {hex}  RGB({r}, {g}, {b}) — copied");
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    });
                }
                return LRESULT(0);
            } else if ctrl && vk == b'C' as u16 {
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        if let Some(img) = &st.img {
                            if copy_image_to_clipboard(h, img) {
                                st.status = "Copied to clipboard".into();
                                let _ = InvalidateRect(Some(h), None, false);
                            }
                        }
                    }
                });
                return LRESULT(0);
            }
        }
        MSG_WORDS => {
            let Some(res) = WORDS.take(h, lp) else { return LRESULT(0) };
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.words_ready(wp.0 as u32, res);
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(h, &mut pt);
            let text = STATE.with(|c| {
                c.try_borrow().ok().and_then(|g| {
                    let st = g.as_ref()?;
                    let (x, y) = st.img_pos(pt.x as f32 / st.scale, pt.y as f32 / st.scale)?;
                    Some(st.selecting || (st.text_on && ocr::on_word(st.words.as_deref()?, x, y)))
                })
            });
            if text == Some(true) {
                let _ = SetCursor(LoadCursorW(None, IDC_IBEAM).ok());
                return LRESULT(1);
            }
        }
        WM_CLOSE => {
            save_window(h, "SnipWindow", None);
            let _ = DestroyWindow(h);
            return LRESULT(0);
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

pub fn run() -> i32 {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(CLASS);
    let (big, small) = crate::app_frame::load_app_icons();

    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: inst.into(),
        hIcon: big,
        hIconSm: small,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls_w),
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };

    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() }.max(96);
    let scale = dpi as f32 / 96.0;
    let title_w = to_wide_z(&crate::lang::tr("Snipping Tool"));
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (980.0 * scale).round() as i32,
            (660.0 * scale).round() as i32,
            None,
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        unsafe { CoUninitialize() };
        return 1;
    };

    let dark = want_dark();
    apply_frame(hwnd, dark, true);
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        DragAcceptFiles(hwnd, true);
    }

    let mut cr = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut cr); }
    let wdpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;

    let mut st = Box::new(AppState {
        hwnd,
        dark,
        accent: accent_color(),
        scale: wdpi,
        w: (cr.right as f32 / wdpi).max(1.0),
        h: (cr.bottom as f32 / wdpi).max(1.0),
        img: None,
        base_px: Vec::new(),
        undo: Vec::new(),
        redo: Vec::new(),
        step_num: 1,
        tool: Tool::Pen,
        color_idx: 0,
        size_idx: 1,
        delay_sec: 0,
        drawing: false,
        drag_start: (0, 0),
        last_pt: (0, 0),
        preview_base: Vec::new(),
        status: String::new(),
        hover: None,
        hits: Vec::new(),
        tracking: false,
        text_on: false,
        words: None,
        sel: None,
        selecting: false,
        text_req: 0,
        msg_settings: settings_msg(),
    });

    if let Some(arg) = std::env::args().skip(1).find(|a| !a.starts_with('-')) {
        let p = PathBuf::from(&arg);
        if let Some(img) = load_image_wic(&p) {
            st.set_image(img, &format!("Opened {}", p.display()));
        } else {
            st.status = format!("Could not open {}", p.display());
        }
    }

    STATE.with(|c| *c.borrow_mut() = Some(st));
    crate::app_frame::follow_title(hwnd, "Snipping Tool");
    aether_shell_core::guide::on(hwnd, "snip");
    if !restore_window(hwnd, "SnipWindow") {
        crate::app_frame::show_first(hwnd);
    }
    let _ = unsafe { SetForegroundWindow(hwnd) };

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
    STATE.with(|c| *c.borrow_mut() = None);
    unsafe { CoUninitialize() };
    0
}
