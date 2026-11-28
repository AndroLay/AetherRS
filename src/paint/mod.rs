//! AetherRS Paint (`aetherpaint.exe`).
//! Win11 Mica Paint app: Pencil, Brush, Eraser, Flood Fill, Eyedropper, Line, Rectangle, Ellipse,
//! 16-color swatch palette, Undo/Redo, Rotate 90°, Flip H, Zoom, WIC PNG/BMP/JPG Open & Save.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{COLORREF, GENERIC_READ, GENERIC_WRITE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject,
    DrawTextW, EndPaint, InvalidateRect, SelectObject, SetBkMode, SetTextColor, StretchDIBits,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, DIB_RGB_COLORS, DT_LEFT, DT_NOPREFIX, DT_TOP, FF_SWISS, HDC, HGDIOBJ,
    OUT_DEFAULT_PRECIS, PAINTSTRUCT, SRCCOPY, TRANSPARENT,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
    IWICBitmapSource, IWICImagingFactory, IWICPalette, WICBitmapDitherTypeNone,
    WICBitmapEncoderNoCache, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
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

use crate::aether_settings::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, restore_window, save_window, settings_msg, want_dark};
use crate::wide::{pcw, to_wide_z};

const CLASS: &str = "AetherRSPaint";

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let packed = crate::reg::get_dword(r"Software\Microsoft\Windows\DWM", "AccentColor")
        .or_else(|| crate::reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent", "AccentColorMenu"))
        .unwrap_or(0xFFD4_7800);
    rgba((packed & 0xFF) as u8, ((packed >> 8) & 0xFF) as u8, ((packed >> 16) & 0xFF) as u8, 1.0)
}

const PALETTE: &[u32] = &[
    0xFF00_0000, 0xFF7F_7F7F, 0xFF88_0015, 0xFFED_1C24, 0xFFFF_7F27, 0xFFFF_F200, 0xFF22_B14C, 0xFF00_A2E8,
    0xFFFF_FFFF, 0xFFC3_C3C3, 0xFFB9_7A57, 0xFFFF_AEC9, 0xFFFF_C90E, 0xFFEF_E4B0, 0xFFB5_E61D, 0xFF99_D9EA,
];

const SIZES: &[i32] = &[1, 3, 6, 12, 20];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Pencil,
    Brush,
    Eraser,
    Fill,
    Picker,
    Line,
    Rect,
    Ellipse,
    Text,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    NewCanvas,
    Open,
    Save,
    Undo,
    Redo,
    Rotate,
    FlipH,
    Tool(Tool),
    SizeNext,
    Color(usize),
    ZoomOut,
    ZoomIn,
}

struct Img {
    w: i32,
    h: i32,
    px: Vec<u32>,
}

impl Img {
    fn blank(w: i32, h: i32) -> Self {
        Self { w, h, px: vec![0xFFFF_FFFF; (w * h) as usize] }
    }

    fn plot(&mut self, x: i32, y: i32, col: u32) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.px[(y * self.w + x) as usize] = col;
        }
    }

    fn disc(&mut self, cx: i32, cy: i32, r: i32, col: u32) {
        let r2 = r * r;
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy <= r2 {
                    self.plot(cx + dx, cy + dy, col);
                }
            }
        }
    }

    fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, r: i32, col: u32) {
        let dx = (x1 - x0) as f32;
        let dy = (y1 - y0) as f32;
        let steps = dx.abs().max(dy.abs()).max(1.0) as i32;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            self.disc((x0 as f32 + dx * t).round() as i32, (y0 as f32 + dy * t).round() as i32, r, col);
        }
    }

    fn rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, r: i32, col: u32) {
        let (lx, rx) = (x0.min(x1), x0.max(x1));
        let (ty, by) = (y0.min(y1), y0.max(y1));
        self.line(lx, ty, rx, ty, r, col);
        self.line(lx, by, rx, by, r, col);
        self.line(lx, ty, lx, by, r, col);
        self.line(rx, ty, rx, by, r, col);
    }

    fn ellipse(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, r: i32, col: u32) {
        let cx = (x0 + x1) as f32 * 0.5;
        let cy = (y0 + y1) as f32 * 0.5;
        let rx = ((x1 - x0).abs() as f32 * 0.5).max(1.0);
        let ry = ((y1 - y0).abs() as f32 * 0.5).max(1.0);
        let steps = ((rx + ry) * 3.0).clamp(32.0, 720.0) as i32;
        for i in 0..steps {
            let a = (i as f32 / steps as f32) * std::f32::consts::TAU;
            let x = (cx + rx * a.cos()).round() as i32;
            let y = (cy + ry * a.sin()).round() as i32;
            self.disc(x, y, r, col);
        }
    }

    fn flood_fill(&mut self, sx: i32, sy: i32, col: u32) {
        if sx < 0 || sy < 0 || sx >= self.w || sy >= self.h {
            return;
        }
        let target = self.px[(sy * self.w + sx) as usize];
        if target == col {
            return;
        }
        let mut q = VecDeque::new();
        q.push_back((sx, sy));
        self.px[(sy * self.w + sx) as usize] = col;
        while let Some((x, y)) = q.pop_front() {
            for (nx, ny) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                if nx >= 0 && ny >= 0 && nx < self.w && ny < self.h {
                    let k = (ny * self.w + nx) as usize;
                    if self.px[k] == target {
                        self.px[k] = col;
                        q.push_back((nx, ny));
                    }
                }
            }
        }
    }

    fn rotate90(&mut self) {
        let nw = self.h;
        let nh = self.w;
        let mut next = vec![0xFFFF_FFFFu32; (nw * nh) as usize];
        for y in 0..self.h {
            for x in 0..self.w {
                let nx = self.h - 1 - y;
                let ny = x;
                next[(ny * nw + nx) as usize] = self.px[(y * self.w + x) as usize];
            }
        }
        self.w = nw;
        self.h = nh;
        self.px = next;
    }

    fn flip_h(&mut self) {
        for y in 0..self.h {
            let row = (y * self.w) as usize;
            self.px[row..row + self.w as usize].reverse();
        }
    }

    /// Render anti-aliased text at `(x, y)` in `fg` (`0xAARRGGBB`) using a temporary GDI DIB mask.
    fn draw_text(&mut self, x: i32, y: i32, text: &str, font_px: i32, fg: u32) {
        if text.is_empty() || self.w <= 0 || self.h <= 0 {
            return;
        }
        let bw = (self.w - x).clamp(1, 2048);
        let bh = (self.h - y).clamp(1, 1024);
        unsafe {
            let mdc = CreateCompatibleDC(None);
            if mdc.0.is_null() {
                return;
            }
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
            let mut bits = std::ptr::null_mut();
            if let Ok(bmp) = CreateDIBSection(Some(mdc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
                let old_b = SelectObject(mdc, HGDIOBJ(bmp.0));
                let face = to_wide_z("Segoe UI");
                let hfont = CreateFontW(
                    -font_px,
                    0,
                    0,
                    0,
                    600,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    CLEARTYPE_QUALITY,
                    ((DEFAULT_PITCH.0 as u32) | (FF_SWISS.0 as u32)) as u32,
                    pcw(&face),
                );
                let old_f = SelectObject(mdc, HGDIOBJ(hfont.0));
                let _ = SetBkMode(mdc, TRANSPARENT);
                let _ = SetTextColor(mdc, COLORREF(0x00FF_FFFF));
                let mut u: Vec<u16> = text.encode_utf16().collect();
                let mut rc = RECT { left: 0, top: 0, right: bw, bottom: bh };
                let _ = DrawTextW(mdc, &mut u, &mut rc, DT_LEFT | DT_TOP | DT_NOPREFIX);
                SelectObject(mdc, old_f);
                let _ = DeleteObject(HGDIOBJ(hfont.0));
                SelectObject(mdc, old_b);
                if !bits.is_null() {
                    let src = std::slice::from_raw_parts(bits as *const u32, (bw * bh) as usize);
                    let fr = ((fg >> 16) & 0xFF) as f32;
                    let fg_g = ((fg >> 8) & 0xFF) as f32;
                    let fb = (fg & 0xFF) as f32;
                    for dy in 0..bh {
                        let py = y + dy;
                        if py < 0 || py >= self.h {
                            continue;
                        }
                        for dx in 0..bw {
                            let px_x = x + dx;
                            if px_x < 0 || px_x >= self.w {
                                continue;
                            }
                            let m = src[(dy * bw + dx) as usize];
                            let lum = (((m >> 16) & 0xFF) + ((m >> 8) & 0xFF) + (m & 0xFF)) / 3;
                            if lum == 0 {
                                continue;
                            }
                            let a = lum as f32 / 255.0;
                            let inv = 1.0 - a;
                            let k = (py * self.w + px_x) as usize;
                            let dst = self.px[k];
                            let dr = ((dst >> 16) & 0xFF) as f32;
                            let dg = ((dst >> 8) & 0xFF) as f32;
                            let db = (dst & 0xFF) as f32;
                            let or = (fr * a + dr * inv).round().clamp(0.0, 255.0) as u32;
                            let og = (fg_g * a + dg * inv).round().clamp(0.0, 255.0) as u32;
                            let ob = (fb * a + db * inv).round().clamp(0.0, 255.0) as u32;
                            self.px[k] = 0xFF00_0000 | (or << 16) | (og << 8) | ob;
                        }
                    }
                }
                let _ = DeleteObject(HGDIOBJ(bmp.0));
            }
            let _ = DeleteDC(mdc);
        }
    }
}

struct AppState {
    hwnd: HWND,
    dark: bool,
    accent: Color,
    scale: f32,
    w: f32,
    h: f32,
    img: Img,
    path: Option<PathBuf>,
    undo: Vec<(i32, i32, Vec<u32>)>,
    redo: Vec<(i32, i32, Vec<u32>)>,
    tool: Tool,
    fg: u32,
    size_idx: usize,
    zoom: f32,
    drawing: bool,
    start_pt: (i32, i32),
    last_pt: (i32, i32),
    preview_base: Vec<u32>,
    cursor_xy: Option<(i32, i32)>,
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

fn load_wic(path: &Path) -> Option<Img> {
    let f: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER) }.ok()?;
    let pw = to_wide_z(&path.to_string_lossy());
    let dec = unsafe { f.CreateDecoderFromFilename(pcw(&pw), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand) }.ok()?;
    let frame = unsafe { dec.GetFrame(0) }.ok()?;
    let (mut w, mut h) = (0u32, 0u32);
    unsafe { frame.GetSize(&mut w, &mut h) }.ok()?;
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return None;
    }
    let src: &IWICBitmapSource = &frame;
    let conv = unsafe { f.CreateFormatConverter() }.ok()?;
    unsafe {
        conv.Initialize(src, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None::<&IWICPalette>, 0.0, WICBitmapPaletteTypeCustom)
    }
    .ok()?;
    let mut px = vec![0u32; (w * h) as usize];
    let raw = unsafe { std::slice::from_raw_parts_mut(px.as_mut_ptr() as *mut u8, px.len() * 4) };
    unsafe { conv.CopyPixels(std::ptr::null(), w * 4, raw) }.ok()?;
    Some(Img { w: w as i32, h: h as i32, px })
}

fn save_png(path: &Path, img: &Img) -> bool {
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
    if unsafe { frame.Initialize(None) }.is_err() || unsafe { frame.SetSize(img.w as u32, img.h as u32) }.is_err() {
        return false;
    }
    let mut fmt = GUID_WICPixelFormat32bppBGRA;
    if unsafe { frame.SetPixelFormat(&mut fmt) }.is_err() {
        return false;
    }
    let raw = unsafe { std::slice::from_raw_parts(img.px.as_ptr() as *const u8, img.px.len() * 4) };
    if unsafe { frame.WritePixels(img.h as u32, (img.w * 4) as u32, raw) }.is_err() {
        return false;
    }
    let _ = unsafe { frame.Commit() };
    unsafe { enc.Commit() }.is_ok()
}

fn copy_img_clipboard(hwnd: HWND, img: &Img) -> bool {
    let hdr_sz = std::mem::size_of::<BITMAPINFOHEADER>();
    let px_bytes = img.px.len() * 4;
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let ok = if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, hdr_sz + px_bytes) {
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

fn paste_img_clipboard(hwnd: HWND) -> Option<Img> {
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return None;
        }
        let out = (|| {
            let hd = GetClipboardData(8 /* CF_DIB */).ok()?;
            if hd.0.is_null() {
                return None;
            }
            let hmem = windows::Win32::Foundation::HGLOBAL(hd.0);
            let ptr = GlobalLock(hmem) as *const u8;
            if ptr.is_null() {
                return None;
            }
            let hdr = &*(ptr as *const BITMAPINFOHEADER);
            let w = hdr.biWidth;
            let top_down = hdr.biHeight < 0;
            let h = hdr.biHeight.abs();
            let bpp = hdr.biBitCount;
            let res = if w > 0 && h > 0 && w <= 8192 && h <= 8192 && (bpp == 32 || bpp == 24) {
                let src_base = ptr.add(hdr.biSize as usize);
                let stride = (((w as usize * bpp as usize) + 31) / 32) * 4;
                let mut px = vec![0xFFFF_FFFFu32; (w * h) as usize];
                for y in 0..h as usize {
                    let sy = if top_down { y } else { (h as usize) - 1 - y };
                    let row = src_base.add(sy * stride);
                    for x in 0..w as usize {
                        let (b, g, r) = if bpp == 32 {
                            (*row.add(x * 4), *row.add(x * 4 + 1), *row.add(x * 4 + 2))
                        } else {
                            (*row.add(x * 3), *row.add(x * 3 + 1), *row.add(x * 3 + 2))
                        };
                        px[y * w as usize + x] = 0xFF00_0000 | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
                    }
                }
                Some(Img { w, h, px })
            } else {
                None
            };
            let _ = GlobalUnlock(hmem);
            res
        })();
        let _ = CloseClipboard();
        out
    }
}

fn resize_img_nearest(img: &Img, nw: i32, nh: i32) -> Img {
    let nw = nw.clamp(16, 4096);
    let nh = nh.clamp(16, 4096);
    let mut px = vec![0xFFFF_FFFFu32; (nw * nh) as usize];
    for y in 0..nh {
        let sy = ((y as i64 * img.h as i64) / nh as i64).clamp(0, img.h as i64 - 1) as usize;
        for x in 0..nw {
            let sx = ((x as i64 * img.w as i64) / nw as i64).clamp(0, img.w as i64 - 1) as usize;
            px[(y * nw + x) as usize] = img.px[sy * img.w as usize + sx];
        }
    }
    Img { w: nw, h: nh, px }
}

fn pick_open(owner: HWND) -> Option<PathBuf> {
    let dlg: IFileOpenDialog = unsafe { CoCreateInstance(&FileOpenDialog, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER) }.ok()?;
    let n1 = to_wide_z("Images (*.png;*.jpg;*.bmp)");
    let s1 = to_wide_z("*.png;*.jpg;*.jpeg;*.bmp");
    let filters = [COMDLG_FILTERSPEC { pszName: pcw(&n1), pszSpec: pcw(&s1) }];
    unsafe {
        let _ = dlg.SetFileTypes(&filters);
        dlg.Show(Some(owner)).ok()?;
        let s = take_cotask_pwstr(dlg.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?);
        (!s.is_empty()).then(|| PathBuf::from(s))
    }
}

fn pick_save(owner: HWND) -> Option<PathBuf> {
    let dlg: IFileSaveDialog = unsafe { CoCreateInstance(&FileSaveDialog, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER) }.ok()?;
    let n1 = to_wide_z("PNG Image (*.png)");
    let s1 = to_wide_z("*.png");
    let filters = [COMDLG_FILTERSPEC { pszName: pcw(&n1), pszSpec: pcw(&s1) }];
    let ext = to_wide_z("png");
    let name = to_wide_z("Untitled.png");
    unsafe {
        let _ = dlg.SetFileTypes(&filters);
        let _ = dlg.SetDefaultExtension(pcw(&ext));
        let _ = dlg.SetFileName(pcw(&name));
        dlg.Show(Some(owner)).ok()?;
        let s = take_cotask_pwstr(dlg.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?);
        (!s.is_empty()).then(|| PathBuf::from(s))
    }
}

impl AppState {
    fn push_undo(&mut self) {
        self.undo.push((self.img.w, self.img.h, self.img.px.clone()));
        if self.undo.len() > 24 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn canvas_rect(&self) -> Rect {
        let top = 84.0;
        let bot = self.h - 28.0;
        let dw = self.img.w as f32 * self.zoom;
        let dh = self.img.h as f32 * self.zoom;
        let avail_w = (self.w - 28.0).max(40.0);
        let avail_h = (bot - top - 20.0).max(40.0);
        let lx = if dw < avail_w { (self.w - dw) * 0.5 } else { 14.0 };
        let ty = if dh < avail_h { top + (bot - top - dh) * 0.5 } else { top + 10.0 };
        Rect { left: lx, top: ty, right: lx + dw, bottom: ty + dh }
    }

    fn dip_to_img(&self, x: f32, y: f32) -> Option<(i32, i32)> {
        let r = self.canvas_rect();
        if x < r.left || x > r.right || y < r.top || y > r.bottom {
            return None;
        }
        let ix = ((x - r.left) / self.zoom).floor() as i32;
        let iy = ((y - r.top) / self.zoom).floor() as i32;
        Some((ix.clamp(0, self.img.w - 1), iy.clamp(0, self.img.h - 1)))
    }

    fn paint(&mut self, hdc: HDC) {
        let pw = (self.w * self.scale).round().max(1.0) as i32;
        let ph = (self.h * self.scale).round().max(1.0) as i32;
        let Some(c) = Canvas::new(pw, ph, self.scale) else { return };
        c.set_mica(true);
        c.clear_transparent();
        let mut hits: Vec<(Rect, Hit)> = Vec::new();

        let dark = self.dark;
        let text = if dark { rgba(245, 245, 248, 1.0) } else { rgba(24, 24, 28, 1.0) };
        let sub = if dark { rgba(168, 172, 182, 1.0) } else { rgba(96, 100, 110, 1.0) };
        let bar = if dark { rgba(36, 36, 42, 0.90) } else { rgba(248, 248, 250, 0.94) };
        let border = if dark { rgba(255, 255, 255, 0.09) } else { rgba(0, 0, 0, 0.09) };
        let btn_bg = if dark { rgba(255, 255, 255, 0.08) } else { rgba(255, 255, 255, 0.90) };
        let btn_hov = if dark { rgba(255, 255, 255, 0.15) } else { rgba(238, 238, 244, 0.98) };

        let f_btn = Font::new("Segoe UI Variable Text", 11.5, 600, true, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);

        // Two-row Fluent ribbon (y: 0..82)
        c.fill(Rect { left: 0.0, top: 0.0, right: self.w, bottom: 82.0 }, 0.0, bar);
        c.line(0.0, 81.5, self.w, 81.5, border, 1.0);

        let hover = self.hover;
        let accent = self.accent;
        let draw_btn = |hits: &mut Vec<(Rect, Hit)>, r: Rect, lbl: &str, active: bool, hit: Hit| {
            let idx = hits.len();
            let bg = if active { accent } else if hover == Some(idx) { btn_hov } else { btn_bg };
            c.fill(r, 5.0, bg);
            if !active {
                c.stroke(r, 5.0, border, 1.0);
            }
            c.text(lbl, &f_btn, r, if active { rgba(255, 255, 255, 1.0) } else { text });
            hits.push((r, hit));
        };

        // Row 1: File + Transform + Tools
        let mut x = 10.0f32;
        for (lbl, w, hit) in [
            ("New", 46.0, Hit::NewCanvas),
            ("Open", 50.0, Hit::Open),
            ("Save", 50.0, Hit::Save),
            ("Undo", 50.0, Hit::Undo),
            ("Redo", 50.0, Hit::Redo),
            ("Rot 90", 56.0, Hit::Rotate),
            ("Flip H", 52.0, Hit::FlipH),
        ] {
            draw_btn(&mut hits, Rect { left: x, top: 8.0, right: x + w, bottom: 36.0 }, lbl, false, hit);
            x += w + 5.0;
        }
        x += 8.0;
        for (t, lbl, w) in [
            (Tool::Pencil, "Pencil", 52.0),
            (Tool::Brush, "Brush", 52.0),
            (Tool::Eraser, "Erase", 50.0),
            (Tool::Fill, "Fill", 40.0),
            (Tool::Picker, "Pick", 42.0),
            (Tool::Line, "Line", 44.0),
            (Tool::Rect, "Rect", 44.0),
            (Tool::Ellipse, "Oval", 44.0),
            (Tool::Text, "Text", 44.0),
        ] {
            draw_btn(&mut hits, Rect { left: x, top: 8.0, right: x + w, bottom: 36.0 }, lbl, self.tool == t, Hit::Tool(t));
            x += w + 5.0;
        }

        // Row 2: Size + Active color + 16-color swatch strip + Zoom
        let mut x2 = 10.0f32;
        draw_btn(&mut hits, Rect { left: x2, top: 44.0, right: x2 + 78.0, bottom: 72.0 }, &format!("Size: {}px", SIZES[self.size_idx]), false, Hit::SizeNext);
        x2 += 86.0;
        let fr = ((self.fg >> 16) & 0xFF) as u8;
        let fg_g = ((self.fg >> 8) & 0xFF) as u8;
        let fb = (self.fg & 0xFF) as u8;
        c.fill(Rect { left: x2, top: 44.0, right: x2 + 28.0, bottom: 72.0 }, 5.0, rgba(fr, fg_g, fb, 1.0));
        c.stroke(Rect { left: x2, top: 44.0, right: x2 + 28.0, bottom: 72.0 }, 5.0, text, 1.5);
        x2 += 36.0;
        for (i, &col) in PALETTE.iter().enumerate() {
            let sr = Rect { left: x2, top: 47.0, right: x2 + 22.0, bottom: 69.0 };
            c.fill(sr, 4.0, rgba(((col >> 16) & 0xFF) as u8, ((col >> 8) & 0xFF) as u8, (col & 0xFF) as u8, 1.0));
            if self.fg == col {
                c.stroke(sr, 4.0, accent, 2.0);
            } else {
                c.stroke(sr, 4.0, border, 1.0);
            }
            hits.push((sr, Hit::Color(i)));
            x2 += 26.0;
        }
        draw_btn(&mut hits, Rect { left: self.w - 86.0, top: 44.0, right: self.w - 50.0, bottom: 72.0 }, "-", false, Hit::ZoomOut);
        draw_btn(&mut hits, Rect { left: self.w - 44.0, top: 44.0, right: self.w - 10.0, bottom: 72.0 }, "+", false, Hit::ZoomIn);

        // Canvas backdrop shadow border
        let cr = self.canvas_rect();
        c.stroke(Rect { left: cr.left - 1.0, top: cr.top - 1.0, right: cr.right + 1.0, bottom: cr.bottom + 1.0 }, 2.0, border, 1.5);

        // Status bar
        c.fill(Rect { left: 0.0, top: self.h - 26.0, right: self.w, bottom: self.h }, 0.0, bar);
        c.line(0.0, self.h - 25.5, self.w, self.h - 25.5, border, 1.0);
        let xy = self.cursor_xy.map(|(cx, cy)| format!("{cx}, {cy} px")).unwrap_or_else(|| "Ready".into());
        let st = if !self.status.is_empty() {
            format!("{xy}   |   {} x {} px   |   {}", self.img.w, self.img.h, self.status)
        } else {
            format!("{xy}   |   {} x {} px", self.img.w, self.img.h)
        };
        c.text(&st, &f_sub, Rect { left: 12.0, top: self.h - 21.0, right: self.w - 100.0, bottom: self.h - 4.0 }, sub);
        let zt = format!("{}%", (self.zoom * 100.0).round() as i32);
        let zw = c.text_w(&zt, &f_sub) + 8.0;
        c.text(&zt, &f_sub, Rect { left: self.w - 12.0 - zw, top: self.h - 21.0, right: self.w - 12.0, bottom: self.h - 4.0 }, sub);

        self.hits = hits;
        c.blit(hdc);

        // Draw pixel canvas via StretchDIBits
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: self.img.w,
                biHeight: -self.img.h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            StretchDIBits(
                hdc,
                (cr.left * self.scale).round() as i32,
                (cr.top * self.scale).round() as i32,
                ((cr.right - cr.left) * self.scale).round().max(1.0) as i32,
                ((cr.bottom - cr.top) * self.scale).round().max(1.0) as i32,
                0,
                0,
                self.img.w,
                self.img.h,
                Some(self.img.px.as_ptr() as *const c_void),
                &bi,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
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
    let settings_m = STATE.with(|c| c.borrow().as_ref().map_or(0, |s| s.msg_settings));
    if settings_m != 0 && msg == settings_m {
        STATE.with(|c| {
            if let Some(st) = c.borrow_mut().as_mut() {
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
                if let Some(st) = c.borrow_mut().as_mut() {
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
                if let Some(st) = c.borrow_mut().as_mut() {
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
                if let Some(img) = load_wic(&p) {
                    STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() {
                            st.push_undo();
                            st.img = img;
                            st.path = Some(p.clone());
                            st.status = format!("Opened {}", p.display());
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
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.paint(hdc);
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    let (dx, dy) = (px / st.scale, py / st.scale);
                    st.cursor_xy = st.dip_to_img(dx, dy);
                    if st.drawing {
                        if let Some((ix, iy)) = st.cursor_xy {
                            let rad = SIZES[st.size_idx];
                            let col = if st.tool == Tool::Eraser { 0xFFFF_FFFF } else { st.fg };
                            let prev = st.last_pt;
                            let start = st.start_pt;
                            match st.tool {
                                Tool::Pencil => st.img.line(prev.0, prev.1, ix, iy, (rad / 2).max(0), col),
                                Tool::Brush => st.img.line(prev.0, prev.1, ix, iy, rad, col),
                                Tool::Eraser => st.img.line(prev.0, prev.1, ix, iy, rad * 2, col),
                                Tool::Line => {
                                    st.img.px.copy_from_slice(&st.preview_base);
                                    st.img.line(start.0, start.1, ix, iy, rad, col);
                                }
                                Tool::Rect => {
                                    st.img.px.copy_from_slice(&st.preview_base);
                                    st.img.rect(start.0, start.1, ix, iy, rad, col);
                                }
                                Tool::Ellipse => {
                                    st.img.px.copy_from_slice(&st.preview_base);
                                    st.img.ellipse(start.0, start.1, ix, iy, rad, col);
                                }
                                _ => {}
                            }
                            st.last_pt = (ix, iy);
                            let _ = InvalidateRect(Some(h), None, false);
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
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.tracking = false;
                    st.hover = None;
                    st.cursor_xy = None;
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let mut deferred: Option<Hit> = None;
            let mut deferred_text: Option<(i32, i32)> = None;
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    let (dx, dy) = (px / st.scale, py / st.scale);
                    if let Some(idx) = st.hit_at(dx, dy) {
                        let hit = st.hits[idx].1;
                        match hit {
                            Hit::Open | Hit::Save => deferred = Some(hit),
                            Hit::NewCanvas => {
                                st.push_undo();
                                st.img = Img::blank(960, 560);
                                st.path = None;
                                st.status = "New canvas".into();
                            }
                            Hit::Undo => {
                                if let Some((w, hh, px)) = st.undo.pop() {
                                    st.redo.push((st.img.w, st.img.h, st.img.px.clone()));
                                    st.img = Img { w, h: hh, px };
                                }
                            }
                            Hit::Redo => {
                                if let Some((w, hh, px)) = st.redo.pop() {
                                    st.undo.push((st.img.w, st.img.h, st.img.px.clone()));
                                    st.img = Img { w, h: hh, px };
                                }
                            }
                            Hit::Rotate => {
                                st.push_undo();
                                st.img.rotate90();
                            }
                            Hit::FlipH => {
                                st.push_undo();
                                st.img.flip_h();
                            }
                            Hit::Tool(t) => st.tool = t,
                            Hit::SizeNext => st.size_idx = (st.size_idx + 1) % SIZES.len(),
                            Hit::Color(i) => st.fg = PALETTE[i],
                            Hit::ZoomOut => st.zoom = (st.zoom - 0.25).max(0.25),
                            Hit::ZoomIn => st.zoom = (st.zoom + 0.25).min(4.0),
                        }
                        let _ = InvalidateRect(Some(h), None, false);
                        return;
                    }
                    if let Some((ix, iy)) = st.dip_to_img(dx, dy) {
                        if st.tool == Tool::Picker {
                            st.fg = st.img.px[(iy * st.img.w + ix) as usize];
                            st.tool = Tool::Brush;
                            let _ = InvalidateRect(Some(h), None, false);
                            return;
                        }
                        if st.tool == Tool::Text {
                            deferred_text = Some((ix, iy));
                            return;
                        }
                        st.push_undo();
                        if st.tool == Tool::Fill {
                            let col = st.fg;
                            st.img.flood_fill(ix, iy, col);
                            let _ = InvalidateRect(Some(h), None, false);
                            return;
                        }
                        st.preview_base = st.img.px.clone();
                        st.drawing = true;
                        st.start_pt = (ix, iy);
                        st.last_pt = (ix, iy);
                        let rad = SIZES[st.size_idx];
                        let col = if st.tool == Tool::Eraser { 0xFFFF_FFFF } else { st.fg };
                        if matches!(st.tool, Tool::Pencil | Tool::Brush | Tool::Eraser) {
                            let r = match st.tool {
                                Tool::Pencil => (rad / 2).max(0),
                                Tool::Brush => rad,
                                _ => rad * 2,
                            };
                            st.img.disc(ix, iy, r, col);
                        }
                        let _ = SetCapture(h);
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            if let Some(hit) = deferred {
                match hit {
                    Hit::Open => {
                        if let Some(p) = pick_open(h) {
                            if let Some(img) = load_wic(&p) {
                                STATE.with(|c| {
                                    if let Some(st) = c.borrow_mut().as_mut() {
                                        st.push_undo();
                                        st.img = img;
                                        st.path = Some(p.clone());
                                        st.status = format!("Opened {}", p.display());
                                        let _ = InvalidateRect(Some(h), None, false);
                                    }
                                });
                            }
                        }
                    }
                    Hit::Save => {
                        let target = STATE.with(|c| c.borrow().as_ref().and_then(|s| s.path.clone()))
                            .or_else(|| pick_save(h));
                        if let Some(p) = target {
                            STATE.with(|c| {
                                if let Some(st) = c.borrow_mut().as_mut() {
                                    if save_png(&p, &st.img) {
                                        st.path = Some(p.clone());
                                        st.status = format!("Saved {}", p.display());
                                        let _ = InvalidateRect(Some(h), None, false);
                                    }
                                }
                            });
                        }
                    }
                    _ => {}
                }
            }
            if let Some((tx, ty)) = deferred_text {
                let script = "Add-Type -AssemblyName Microsoft.VisualBasic;\
                    $v=[Microsoft.VisualBasic.Interaction]::InputBox('Enter text to place on canvas:','Insert Text','');\
                    if($v){Write-Output $v}";
                if let Ok(out) = std::process::Command::new("powershell.exe")
                    .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", script])
                    .creation_flags(0x0800_0000)
                    .output()
                {
                    let txt = String::from_utf8_lossy(&out.stdout).trim_end_matches(['\r', '\n']).to_string();
                    if !txt.is_empty() {
                        STATE.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                st.push_undo();
                                let fpx = (14 + SIZES[st.size_idx] * 2).clamp(16, 72);
                                let fg = st.fg;
                                st.img.draw_text(tx, ty, &txt, fpx, fg);
                                st.status = format!("Placed text at ({tx}, {ty})");
                                let _ = InvalidateRect(Some(h), None, false);
                            }
                        });
                    }
                }
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    if st.drawing {
                        st.drawing = false;
                        let _ = ReleaseCapture();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            if ctrl && vk == b'Z' as u16 {
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        if let Some((w, hh, px)) = st.undo.pop() {
                            st.redo.push((st.img.w, st.img.h, st.img.px.clone()));
                            st.img = Img { w, h: hh, px };
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    }
                });
                return LRESULT(0);
            } else if ctrl && vk == b'Y' as u16 {
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        if let Some((w, hh, px)) = st.redo.pop() {
                            st.undo.push((st.img.w, st.img.h, st.img.px.clone()));
                            st.img = Img { w, h: hh, px };
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    }
                });
                return LRESULT(0);
            } else if ctrl && vk == b'C' as u16 {
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        if copy_img_clipboard(h, &st.img) {
                            st.status = "Copied canvas to clipboard".into();
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    }
                });
                return LRESULT(0);
            } else if ctrl && vk == b'V' as u16 {
                if let Some(pasted) = paste_img_clipboard(h) {
                    STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() {
                            st.push_undo();
                            st.status = format!("Pasted {} x {} px", pasted.w, pasted.h);
                            st.img = pasted;
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    });
                }
                return LRESULT(0);
            } else if ctrl && vk == b'W' as u16 {
                let cur = STATE.with(|c| c.borrow().as_ref().map(|s| format!("{}x{}", s.img.w, s.img.h)))
                    .unwrap_or_else(|| "900x560".into());
                let script = format!(
                    "Add-Type -AssemblyName Microsoft.VisualBasic;\
                     $v=[Microsoft.VisualBasic.Interaction]::InputBox('Enter new size (WidthxHeight):','Resize Canvas','{cur}');\
                     if($v){{Write-Output $v}}"
                );
                if let Ok(out) = std::process::Command::new("powershell.exe")
                    .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
                    .output()
                {
                    let s = String::from_utf8_lossy(&out.stdout).trim().to_ascii_lowercase();
                    let parts: Vec<&str> = s.split('x').collect();
                    if parts.len() == 2 {
                        if let (Ok(nw), Ok(nh)) = (parts[0].trim().parse::<i32>(), parts[1].trim().parse::<i32>()) {
                            STATE.with(|c| {
                                if let Some(st) = c.borrow_mut().as_mut() {
                                    st.push_undo();
                                    st.img = resize_img_nearest(&st.img, nw, nh);
                                    st.status = format!("Resized to {} x {} px", st.img.w, st.img.h);
                                    let _ = InvalidateRect(Some(h), None, false);
                                }
                            });
                        }
                    }
                }
                return LRESULT(0);
            } else if ctrl && (vk == 0xBB /* VK_OEM_PLUS */ || vk == 0x6B /* VK_ADD */) {
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.zoom = (st.zoom + 0.25).min(4.0);
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                });
                return LRESULT(0);
            } else if ctrl && (vk == 0xBD /* VK_OEM_MINUS */ || vk == 0x6D /* VK_SUBTRACT */) {
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.zoom = (st.zoom - 0.25).max(0.25);
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                });
                return LRESULT(0);
            } else if ctrl && (vk == b'0' as u16 || vk == 0x60 /* VK_NUMPAD0 */) {
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.zoom = 1.0;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                });
                return LRESULT(0);
            } else if !ctrl && vk == b'T' as u16 {
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.tool = Tool::Text;
                        st.status = "Text tool — click canvas to insert text".into();
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                });
                return LRESULT(0);
            }
        }
        WM_CLOSE => {
            save_window(h, "PaintWindow", None);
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
    let title_w = to_wide_z("Paint");
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (1040.0 * scale).round() as i32,
            (700.0 * scale).round() as i32,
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

    let mut img = Img::blank(860, 500);
    let mut path = None;
    let mut status = String::new();
    if let Some(arg) = std::env::args().skip(1).find(|a| !a.starts_with('-')) {
        let p = PathBuf::from(&arg);
        if let Some(loaded) = load_wic(&p) {
            img = loaded;
            status = format!("Opened {}", p.display());
            path = Some(p);
        }
    }

    STATE.with(|c| {
        *c.borrow_mut() = Some(Box::new(AppState {
            hwnd,
            dark,
            accent: accent_color(),
            scale: wdpi,
            w: (cr.right as f32 / wdpi).max(1.0),
            h: (cr.bottom as f32 / wdpi).max(1.0),
            img,
            path,
            undo: Vec::new(),
            redo: Vec::new(),
            tool: Tool::Brush,
            fg: PALETTE[0],
            size_idx: 2,
            zoom: 1.0,
            drawing: false,
            start_pt: (0, 0),
            last_pt: (0, 0),
            preview_base: Vec::new(),
            cursor_xy: None,
            status,
            hover: None,
            hits: Vec::new(),
            tracking: false,
            msg_settings: settings_msg(),
        }));
    });

    if !restore_window(hwnd, "PaintWindow") {
        let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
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
