//! AetherRS Paint (`aetherpaint.exe`).
//! Fluent Windows 11 Paint: File/Edit/Image/View menus, Selection (Move/Cut/Copy/Paste/Crop),
//! Pencil, 4 Brushes (Round AA, Marker, Calligraphy, Spray), Eraser, Flood Fill, Eyedropper,
//! Magnifier, Text, 8 Shapes (Outline / Outline+Fill / Solid), Color 1 & Color 2 + Custom Color Picker,
//! Scroll/Pan/Zoom, 8-handle/edge Canvas Resize, Multi-format WIC Open & Save (PNG/JPG/BMP).

mod color_picker;
mod img;
pub mod logic;

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{BeginPaint, ClientToScreen, EndPaint, InvalidateRect, ScreenToClient, HDC, PAINTSTRUCT};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    VK_CONTROL, VK_DELETE, VK_ESCAPE, VK_RETURN, VK_SHIFT, VK_SPACE,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryFileW, FileOpenDialog, FileSaveDialog, IFileOpenDialog,
    IFileSaveDialog, HDROP, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::aether_settings::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, menu_theme, prompt_text, restore_window, save_window, settings_msg, want_dark};
use crate::wide::{pcw, to_wide_z};
use img::{
    copy_img_clipboard, load_wic, paste_img_clipboard, resize_img_bilinear, save_image, BrushKind, Img,
    ShapeFill, ShapeKind,
};

const CLASS: &str = "AetherRSPaint";
const RIBBON_H: f32 = 104.0;
const MENUBAR_H: f32 = 30.0;
const STATUS_H: f32 = 26.0;

static MSG_SETTINGS: AtomicU32 = AtomicU32::new(0);

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn c_u32(col: u32) -> Color {
    rgba(((col >> 16) & 0xFF) as u8, ((col >> 8) & 0xFF) as u8, (col & 0xFF) as u8, 1.0)
}

fn accent_color() -> Color {
    let (r, g, b) = crate::app_frame::adaptive_accent(want_dark());
    rgba(r, g, b, 1.0)
}

// Classic Windows Paint 20-color 2x10 palette
const PALETTE: &[u32] = &[
    // Row 1
    0xFF00_0000, 0xFF7F_7F7F, 0xFF88_0015, 0xFFED_1C24, 0xFFFF_7F27, 0xFFFF_F200, 0xFF22_B14C, 0xFF00_A2E8, 0xFF3F_48CC, 0xFFA3_49A4,
    // Row 2
    0xFFFF_FFFF, 0xFFC3_C3C3, 0xFFB9_7A57, 0xFFFF_AEC9, 0xFFFF_C90E, 0xFFEF_E4B0, 0xFFB5_E61D, 0xFF99_D9EA, 0xFF70_92BE, 0xFFC8_BFE7,
];

/// JPEG quality choices in the File menu.
const QUALITIES: &[(u32, &str)] = &[(75, "Small file (75%)"), (90, "Good (90%)"), (95, "High (95%)"), (100, "Best (100%)")];

const SIZES: &[i32] = &[1, 2, 4, 8, 14, 24, 36];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Select,
    Pencil,
    Brush,
    Eraser,
    Fill,
    Picker,
    Magnifier,
    Text,
    Shape(ShapeKind),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResizeEdge {
    Right,
    Bottom,
    Corner,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    MenuFile,
    MenuEdit,
    MenuImage,
    MenuView,
    QuickSave,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Crop,
    Tool(Tool),
    BrushKind(BrushKind),
    SizePrev,
    SizeNext,
    ShapeFillNext,
    RotateCW,
    FlipH,
    ResizeDlg,
    ColorSlot(u8), // 1 = Color 1, 2 = Color 2
    Color(usize),
    EditColors,
    ZoomOut,
    ZoomIn,
    ZoomFit,
    GridToggle,
}

#[derive(Clone, Copy)]
struct ImgRect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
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
    dirty: bool,
    undo: Vec<(i32, i32, Vec<u32>)>,
    redo: Vec<(i32, i32, Vec<u32>)>,
    tool: Tool,
    brush_kind: BrushKind,
    shape_fill: ShapeFill,
    fg: u32,
    bg: u32,
    active_slot: u8, // 1 or 2
    custom_colors: [u32; 6],
    custom_next: usize,
    size_idx: usize,
    zoom: f32,
    scroll_x: f32,
    scroll_y: f32,
    gridlines: bool,
    // Interactive canvas operation state
    drawing: bool,
    draw_right_btn: bool,
    start_pt: (i32, i32),
    last_pt: (i32, i32),
    preview_base: Vec<u32>,
    seed: u64,
    // Selection & floating paste
    sel: Option<ImgRect>,
    floating: Option<(ImgRect, Img)>,
    sel_drag_off: Option<(i32, i32)>,
    sel_creating: bool,
    // Pan & canvas handle resize
    panning: bool,
    pan_last_dip: (f32, f32),
    resize_edge: Option<ResizeEdge>,
    resize_target: Option<(i32, i32)>,
    cursor_xy: Option<(i32, i32)>,
    status: String,
    hover: Option<usize>,
    hits: Vec<(Rect, Hit)>,
    tracking: bool,
}

thread_local! {
    static STATE: RefCell<Option<Box<AppState>>> = const { RefCell::new(None) };
}

/// Safely mutate `AppState` without ever keeping a `RefCell` borrow across Win32 calls.
fn with_state<R>(f: impl FnOnce(&mut AppState) -> R) -> Option<R> {
    STATE.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else {
            return None;
        };
        g.as_mut().map(|st| f(st))
    })
}

fn take_cotask_pwstr(p: windows::core::PWSTR) -> String {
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

fn pick_open(owner: HWND) -> Option<PathBuf> {
    let dlg: IFileOpenDialog = unsafe { CoCreateInstance(&FileOpenDialog, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER) }.ok()?;
    let n1 = to_wide_z("Images (*.png;*.jpg;*.bmp;*.gif;*.webp)");
    let s1 = to_wide_z("*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.webp");
    let filters = [COMDLG_FILTERSPEC { pszName: pcw(&n1), pszSpec: pcw(&s1) }];
    unsafe {
        let _ = dlg.SetFileTypes(&filters);
        dlg.Show(Some(owner)).ok()?;
        let s = take_cotask_pwstr(dlg.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?);
        (!s.is_empty()).then(|| PathBuf::from(s))
    }
}

fn pick_save(owner: HWND, cur: Option<&PathBuf>) -> Option<PathBuf> {
    let dlg: IFileSaveDialog = unsafe { CoCreateInstance(&FileSaveDialog, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER) }.ok()?;
    let n1 = to_wide_z("PNG Image (*.png)");
    let s1 = to_wide_z("*.png");
    let n2 = to_wide_z("JPEG Image (*.jpg)");
    let s2 = to_wide_z("*.jpg;*.jpeg");
    let n3 = to_wide_z("BMP Image (*.bmp)");
    let s3 = to_wide_z("*.bmp");
    let filters = [
        COMDLG_FILTERSPEC { pszName: pcw(&n1), pszSpec: pcw(&s1) },
        COMDLG_FILTERSPEC { pszName: pcw(&n2), pszSpec: pcw(&s2) },
        COMDLG_FILTERSPEC { pszName: pcw(&n3), pszSpec: pcw(&s3) },
    ];
    let ext = to_wide_z("png");
    let default_name = cur
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("Untitled.png");
    let name = to_wide_z(default_name);
    unsafe {
        let _ = dlg.SetFileTypes(&filters);
        let _ = dlg.SetDefaultExtension(pcw(&ext));
        let _ = dlg.SetFileName(pcw(&name));
        dlg.Show(Some(owner)).ok()?;
        let s = take_cotask_pwstr(dlg.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?);
        (!s.is_empty()).then(|| PathBuf::from(s))
    }
}

enum DeferredUi {
    Open,
    Save,
    SaveAs,
    TextAt(i32, i32),
    ResizeDlg,
    EditColors,
    PopupMenu(u8, f32, f32), // 0=File, 1=Edit, 2=Image, 3=View
}

#[derive(Default)]
struct WinEffects {
    capture: Option<bool>,
    invalidate: bool,
    track: bool,
    title: Option<String>,
    deferred: Option<DeferredUi>,
    cursor: Option<PCWSTR>,
}

impl AppState {
    fn window_title(&self) -> String {
        let name = self
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("Untitled");
        let star = if self.dirty { "*" } else { "" };
        format!("{star}{name} - Paint")
    }

    fn push_undo(&mut self) {
        self.undo.push((self.img.w, self.img.h, self.img.px.clone()));
        // Bound history by count and by bytes, so big pictures do not exhaust memory.
        let sizes: Vec<usize> = self.undo.iter().map(|(_, _, px)| px.len() * 4).collect();
        let drop_n = logic::undo_drop_count(&sizes, logic::UNDO_MAX_ENTRIES, logic::UNDO_MAX_BYTES);
        self.undo.drain(..drop_n);
        self.redo.clear();
        self.dirty = true;
    }

    fn commit_floating(&mut self) {
        if let Some((rect, patch)) = self.floating.take() {
            self.push_undo();
            self.img.stamp_img(rect.x, rect.y, &patch);
            self.sel = Some(rect);
        }
    }

    fn clear_selection(&mut self) {
        self.commit_floating();
        self.sel = None;
    }

    fn do_undo(&mut self) {
        self.floating = None;
        self.sel = None;
        if let Some((w, hh, px)) = self.undo.pop() {
            self.redo.push((self.img.w, self.img.h, self.img.px.clone()));
            self.img = Img { w, h: hh, px };
            self.dirty = true;
            self.status = "Undone".into();
        }
    }

    fn do_redo(&mut self) {
        self.floating = None;
        self.sel = None;
        if let Some((w, hh, px)) = self.redo.pop() {
            self.undo.push((self.img.w, self.img.h, self.img.px.clone()));
            self.img = Img { w, h: hh, px };
            self.dirty = true;
            self.status = "Redone".into();
        }
    }

    fn do_copy(&mut self, hwnd: HWND) {
        if let Some((_, ref patch)) = self.floating {
            if copy_img_clipboard(hwnd, patch) {
                self.status = format!("Copied selection ({} x {})", patch.w, patch.h);
            }
        } else if let Some(r) = self.sel {
            if let Some(sub) = self.img.extract_rect(r.x, r.y, r.w, r.h) {
                if copy_img_clipboard(hwnd, &sub) {
                    self.status = format!("Copied selection ({} x {})", sub.w, sub.h);
                }
            }
        } else if copy_img_clipboard(hwnd, &self.img) {
            self.status = "Copied canvas to clipboard".into();
        }
    }

    fn do_cut(&mut self, hwnd: HWND) {
        if let Some((_, ref patch)) = self.floating {
            if copy_img_clipboard(hwnd, patch) {
                self.floating = None;
                self.sel = None;
                self.status = "Cut selection".into();
            }
        } else if let Some(r) = self.sel {
            if let Some(sub) = self.img.extract_rect(r.x, r.y, r.w, r.h) {
                if copy_img_clipboard(hwnd, &sub) {
                    self.push_undo();
                    self.img.fill_rect_solid(r.x, r.y, r.x + r.w - 1, r.y + r.h - 1, self.bg);
                    self.sel = None;
                    self.status = "Cut selection".into();
                }
            }
        }
    }

    fn do_delete_selection(&mut self) {
        if self.floating.is_some() {
            self.floating = None;
            self.sel = None;
            self.status = "Deleted selection".into();
        } else if let Some(r) = self.sel.take() {
            self.push_undo();
            self.img.fill_rect_solid(r.x, r.y, r.x + r.w - 1, r.y + r.h - 1, self.bg);
            self.status = "Deleted selection".into();
        }
    }

    fn do_crop_to_selection(&mut self) {
        self.commit_floating();
        let Some(r) = self.sel.take() else {
            self.status = "Make a rectangular selection first to crop".into();
            return;
        };
        if let Some(cropped) = self.img.extract_rect(r.x, r.y, r.w, r.h) {
            self.push_undo();
            self.img = cropped;
            self.scroll_x = 0.0;
            self.scroll_y = 0.0;
            self.status = format!("Cropped to {} x {} px", self.img.w, self.img.h);
        }
    }

    fn work_rect(&self) -> Rect {
        Rect { left: 0.0, top: RIBBON_H, right: self.w, bottom: (self.h - STATUS_H).max(RIBBON_H + 40.0) }
    }

    fn clamp_scroll(&mut self) {
        let wr = self.work_rect();
        let avail_w = (wr.right - wr.left - 32.0).max(40.0);
        let avail_h = (wr.bottom - wr.top - 32.0).max(40.0);
        let dw = self.img.w as f32 * self.zoom;
        let dh = self.img.h as f32 * self.zoom;
        let max_sx = (dw - avail_w).max(0.0);
        let max_sy = (dh - avail_h).max(0.0);
        self.scroll_x = self.scroll_x.clamp(0.0, max_sx);
        self.scroll_y = self.scroll_y.clamp(0.0, max_sy);
    }

    fn canvas_rect(&self) -> Rect {
        let wr = self.work_rect();
        let dw = self.img.w as f32 * self.zoom;
        let dh = self.img.h as f32 * self.zoom;
        let avail_w = (wr.right - wr.left - 32.0).max(40.0);
        let avail_h = (wr.bottom - wr.top - 32.0).max(40.0);
        let lx = if dw <= avail_w {
            wr.left + (wr.right - wr.left - dw) * 0.5
        } else {
            wr.left + 16.0 - self.scroll_x
        };
        let ty = if dh <= avail_h {
            wr.top + (wr.bottom - wr.top - dh) * 0.5
        } else {
            wr.top + 16.0 - self.scroll_y
        };
        Rect { left: lx, top: ty, right: lx + dw, bottom: ty + dh }
    }

    fn dip_to_img_clamped(&self, x: f32, y: f32) -> (i32, i32) {
        let r = self.canvas_rect();
        let ix = ((x - r.left) / self.zoom).floor() as i32;
        let iy = ((y - r.top) / self.zoom).floor() as i32;
        (ix.clamp(0, self.img.w - 1), iy.clamp(0, self.img.h - 1))
    }

    fn dip_to_img(&self, x: f32, y: f32) -> Option<(i32, i32)> {
        let wr = self.work_rect();
        if y < wr.top || y > wr.bottom || x < wr.left || x > wr.right {
            return None;
        }
        let r = self.canvas_rect();
        if x < r.left || x > r.right || y < r.top || y > r.bottom {
            return None;
        }
        Some(self.dip_to_img_clamped(x, y))
    }

    fn handle_hit_at(&self, x: f32, y: f32) -> Option<ResizeEdge> {
        let r = self.canvas_rect();
        let hs = 7.0;
        let corner = Rect { left: r.right - 2.0, top: r.bottom - 2.0, right: r.right + hs + 3.0, bottom: r.bottom + hs + 3.0 };
        if x >= corner.left && x <= corner.right && y >= corner.top && y <= corner.bottom {
            return Some(ResizeEdge::Corner);
        }
        let my = (r.top + r.bottom) * 0.5;
        if x >= r.right - 1.0 && x <= r.right + hs + 3.0 && (y - my).abs() <= hs {
            return Some(ResizeEdge::Right);
        }
        let mx = (r.left + r.right) * 0.5;
        if y >= r.bottom - 1.0 && y <= r.bottom + hs + 3.0 && (x - mx).abs() <= hs {
            return Some(ResizeEdge::Bottom);
        }
        None
    }

    fn zoom_at(&mut self, factor: f32, cursor_dip: Option<(f32, f32)>) {
        let old_z = self.zoom;
        let new_z = (old_z * factor).clamp(0.02, 8.0);
        if (new_z - old_z).abs() < 0.001 {
            return;
        }
        if let Some((cx, cy)) = cursor_dip {
            let old_r = self.canvas_rect();
            let ix = (cx - old_r.left) / old_z;
            let iy = (cy - old_r.top) / old_z;
            self.zoom = new_z;
            let wr = self.work_rect();
            let new_lx = cx - ix * new_z;
            let new_ty = cy - iy * new_z;
            self.scroll_x = wr.left + 16.0 - new_lx;
            self.scroll_y = wr.top + 16.0 - new_ty;
        } else {
            self.zoom = new_z;
        }
        self.clamp_scroll();
    }

    fn fit_zoom(&mut self) {
        let wr = self.work_rect();
        let avail_w = (wr.right - wr.left - 48.0).max(40.0);
        let avail_h = (wr.bottom - wr.top - 48.0).max(40.0);
        let zx = avail_w / self.img.w.max(1) as f32;
        let zy = avail_h / self.img.h.max(1) as f32;
        self.zoom = zx.min(zy).clamp(0.02, 4.0);
        self.scroll_x = 0.0;
        self.scroll_y = 0.0;
    }

    fn set_color(&mut self, col: u32, right_btn: bool) {
        if right_btn || self.active_slot == 2 {
            self.bg = col;
        } else {
            self.fg = col;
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

    /// Draw only what shows of `img`, at the size it shows. A 100-megapixel picture costs no more than a small one.
    fn draw_part(&self, c: &Canvas, img: &Img, r: Rect, wr: Rect) {
        let k = self.zoom * self.scale;
        let (vw, vh) = ((wr.right - wr.left) * self.scale, (wr.bottom - wr.top) * self.scale);
        let (x, y) = ((r.left - wr.left) * self.scale, (r.top - wr.top) * self.scale);
        let Some((l, t, pw, ph)) = logic::visible_part(img.w, img.h, k, x, y, vw, vh) else { return };
        let (ow, oh) = if k < 1.0 { (((pw as f32 * k).round() as i32).max(1), ((ph as f32 * k).round() as i32).max(1)) } else { (pw, ph) };
        let px = logic::view_pixels(&img.px, img.w, l, t, pw, ph, ow, oh);
        let to = Rect {
            left: r.left + l as f32 * self.zoom,
            top: r.top + t as f32 * self.zoom,
            right: r.left + (l + pw) as f32 * self.zoom,
            bottom: r.top + (t + ph) as f32 * self.zoom,
        };
        c.image(&px, ow, oh, to, false, false);
    }

    /// A picture that was just opened. The history starts over: undoing into another picture would put that one
    /// under this file's name.
    fn show_opened(&mut self, img: Img, p: PathBuf) -> String {
        self.floating = None;
        self.sel = None;
        self.undo.clear();
        self.redo.clear();
        self.img = img;
        self.dirty = false;
        self.zoom = 1.0;
        let wr = self.work_rect();
        if self.img.w as f32 > wr.right - wr.left - 32.0 || self.img.h as f32 > wr.bottom - wr.top - 32.0 {
            self.fit_zoom();
        }
        (self.scroll_x, self.scroll_y) = (0.0, 0.0);
        self.status = format!("Opened {} ({} x {})", p.display(), self.img.w, self.img.h);
        self.path = Some(p);
        self.window_title()
    }

    fn paint(&mut self, hdc: HDC) {
        let pw = (self.w * self.scale).round().max(1.0) as i32;
        let ph = (self.h * self.scale).round().max(1.0) as i32;
        let mut out_hits: Vec<(Rect, Hit)> = Vec::new();
        Canvas::with_cached(pw, ph, self.scale, |c| {
            self.paint_inner(c, &mut out_hits);
            c.blit(hdc);
        });
        self.hits = out_hits;
    }

    fn paint_inner(&self, c: &Canvas, hits: &mut Vec<(Rect, Hit)>) {
        c.set_mica(true);
        c.clear_transparent();

        let dark = self.dark;
        let accent = self.accent;
        let text = if dark { rgba(244, 245, 248, 1.0) } else { rgba(22, 24, 28, 1.0) };
        let sub = if dark { rgba(164, 170, 182, 1.0) } else { rgba(96, 100, 110, 1.0) };
        let bar_bg = if dark { rgba(32, 33, 38, 0.90) } else { rgba(246, 247, 250, 0.94) };
        let work_bg = if dark { rgba(22, 23, 27, 0.84) } else { rgba(232, 235, 241, 0.92) };
        let border = if dark { rgba(255, 255, 255, 0.09) } else { rgba(0, 0, 0, 0.09) };
        let btn_bg = if dark { rgba(255, 255, 255, 0.07) } else { rgba(255, 255, 255, 0.88) };
        let btn_hov = if dark { rgba(255, 255, 255, 0.14) } else { rgba(235, 238, 246, 0.98) };

        let f_menu = Font::new("Segoe UI Variable Text", 12.0, 400, true, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 11.0, 500, true, self.scale);
        let f_ico = Font::new("Segoe Fluent Icons", 14.0, 400, true, self.scale);
        let f_ico_sm = Font::new("Segoe Fluent Icons", 11.5, 400, true, self.scale);
        let f_grp = Font::new("Segoe UI Variable Text", 10.0, 400, true, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);

        // 1. Workspace backdrop + clipped pixel canvas
        let wr = self.work_rect();
        c.fill(wr, 0.0, work_bg);
        c.set_clip(Some(wr));

        let cr = self.canvas_rect();
        // Soft paper drop shadow behind canvas
        c.fill(
            Rect { left: cr.left + 2.0, top: cr.top + 3.0, right: cr.right + 4.0, bottom: cr.bottom + 5.0 },
            2.0,
            rgba(0, 0, 0, if dark { 0.36 } else { 0.12 }),
        );
        self.draw_part(c, &self.img, cr, wr);

        // Floating selection / paste overlay
        if let Some((fr, ref patch)) = self.floating {
            let dr = Rect {
                left: cr.left + fr.x as f32 * self.zoom,
                top: cr.top + fr.y as f32 * self.zoom,
                right: cr.left + (fr.x + fr.w) as f32 * self.zoom,
                bottom: cr.top + (fr.y + fr.h) as f32 * self.zoom,
            };
            self.draw_part(c, patch, dr, wr);
        }

        // Pixel gridlines at high zoom
        if self.gridlines && self.zoom >= 4.0 {
            let gc = rgba(128, 128, 128, 0.25);
            for gx in 1..self.img.w {
                let lx = cr.left + gx as f32 * self.zoom;
                if lx >= wr.left && lx <= wr.right {
                    c.line(lx, cr.top.max(wr.top), lx, cr.bottom.min(wr.bottom), gc, 1.0);
                }
            }
            for gy in 1..self.img.h {
                let ly = cr.top + gy as f32 * self.zoom;
                if ly >= wr.top && ly <= wr.bottom {
                    c.line(cr.left.max(wr.left), ly, cr.right.min(wr.right), ly, gc, 1.0);
                }
            }
        }

        // Canvas outline
        c.stroke(Rect { left: cr.left - 0.5, top: cr.top - 0.5, right: cr.right + 0.5, bottom: cr.bottom + 0.5 }, 0.0, border, 1.0);

        // Selection dashed marquee
        if let Some(sr) = self.floating.as_ref().map(|f| f.0).or(self.sel) {
            let r = Rect {
                left: cr.left + sr.x as f32 * self.zoom,
                top: cr.top + sr.y as f32 * self.zoom,
                right: cr.left + (sr.x + sr.w) as f32 * self.zoom,
                bottom: cr.top + (sr.y + sr.h) as f32 * self.zoom,
            };
            c.stroke(r, 0.0, rgba(255, 255, 255, 0.9), 1.5);
            c.stroke(Rect { left: r.left + 1.0, top: r.top + 1.0, right: r.right - 1.0, bottom: r.bottom - 1.0 }, 0.0, accent, 1.5);
        }

        // Canvas live resize drag outline
        if let Some((tw, th)) = self.resize_target {
            let preview = Rect {
                left: cr.left,
                top: cr.top,
                right: cr.left + tw as f32 * self.zoom,
                bottom: cr.top + th as f32 * self.zoom,
            };
            c.stroke(preview, 0.0, accent, 1.5);
        }

        // 3 active white square canvas grab handles (Right, Bottom, Corner)
        for (hx, hy) in [
            (cr.right + 2.0, (cr.top + cr.bottom) * 0.5),
            ((cr.left + cr.right) * 0.5, cr.bottom + 2.0),
            (cr.right + 2.0, cr.bottom + 2.0),
        ] {
            let hr = Rect { left: hx - 3.0, top: hy - 3.0, right: hx + 4.0, bottom: hy + 4.0 };
            c.fill(hr, 1.5, rgba(255, 255, 255, 1.0));
            c.stroke(hr, 1.5, rgba(80, 90, 110, 0.85), 1.0);
        }

        // Subtle scrollbar thumbs when zoomed canvas overflows workspace
        let avail_w = wr.right - wr.left - 32.0;
        let avail_h = wr.bottom - wr.top - 32.0;
        let dw = self.img.w as f32 * self.zoom;
        let dh = self.img.h as f32 * self.zoom;
        if dw > avail_w {
            let track_w = (wr.right - wr.left - 24.0).max(20.0);
            let frac = (avail_w / dw).clamp(0.1, 1.0);
            let thumb_w = (track_w * frac).max(28.0);
            let max_s = (dw - avail_w).max(1.0);
            let pos = (self.scroll_x / max_s) * (track_w - thumb_w);
            c.fill(
                Rect { left: wr.left + 8.0 + pos, top: wr.bottom - 7.0, right: wr.left + 8.0 + pos + thumb_w, bottom: wr.bottom - 2.0 },
                2.5,
                rgba(135, 142, 158, 0.55),
            );
        }
        if dh > avail_h {
            let track_h = (wr.bottom - wr.top - 24.0).max(20.0);
            let frac = (avail_h / dh).clamp(0.1, 1.0);
            let thumb_h = (track_h * frac).max(28.0);
            let max_s = (dh - avail_h).max(1.0);
            let pos = (self.scroll_y / max_s) * (track_h - thumb_h);
            c.fill(
                Rect { left: wr.right - 7.0, top: wr.top + 8.0 + pos, right: wr.right - 2.0, bottom: wr.top + 8.0 + pos + thumb_h },
                2.5,
                rgba(135, 142, 158, 0.55),
            );
        }

        c.set_clip(None);

        // 2. Top Menu Bar + Fluent Ribbon
        c.fill(Rect { left: 0.0, top: 0.0, right: self.w, bottom: RIBBON_H }, 0.0, bar_bg);
        c.line(0.0, MENUBAR_H - 0.5, self.w, MENUBAR_H - 0.5, border, 1.0);
        c.line(0.0, RIBBON_H - 0.5, self.w, RIBBON_H - 0.5, border, 1.0);

        let hover = self.hover;
        let push_btn = |hits: &mut Vec<(Rect, Hit)>, r: Rect, bg_on: bool, hit: Hit| -> (bool, Color) {
            let idx = hits.len();
            let hot = hover == Some(idx);
            let bg = if bg_on {
                accent
            } else if hot {
                btn_hov
            } else {
                btn_bg
            };
            c.fill(r, 5.0, bg);
            if !bg_on {
                c.stroke(r, 5.0, border, 1.0);
            }
            hits.push((r, hit));
            (bg_on, if bg_on { rgba(255, 255, 255, 1.0) } else { text })
        };

        let push_flat_btn = |hits: &mut Vec<(Rect, Hit)>, r: Rect, active: bool, hit: Hit| -> Color {
            let idx = hits.len();
            let hot = hover == Some(idx);
            if active {
                c.fill(r, 5.0, accent);
            } else if hot {
                c.fill(r, 5.0, btn_hov);
            }
            hits.push((r, hit));
            if active { rgba(255, 255, 255, 1.0) } else { text }
        };

        // Top menu strip (y: 3..27)
        let mut mx = 10.0f32;
        for (lbl, mw, hit) in [
            ("File", 44.0, Hit::MenuFile),
            ("Edit", 44.0, Hit::MenuEdit),
            ("Image", 54.0, Hit::MenuImage),
            ("View", 48.0, Hit::MenuView),
        ] {
            let r = Rect { left: mx, top: 3.0, right: mx + mw, bottom: 26.0 };
            let tc = push_flat_btn(hits, r, false, hit);
            c.text(lbl, &f_menu, r, tc);
            mx += mw + 3.0;
        }
        c.line(mx + 4.0, 6.0, mx + 4.0, 24.0, border, 1.0);
        mx += 12.0;

        // Quick-access icons (Save, Undo, Redo, Cut, Copy, Paste, Crop, Rot, Flip, Resize)
        for (glyph, lbl_w, hit, en) in [
            ("\u{E74E}", 28.0, Hit::QuickSave, true),
            ("\u{E7A7}", 28.0, Hit::Undo, !self.undo.is_empty()),
            ("\u{E7A6}", 28.0, Hit::Redo, !self.redo.is_empty()),
            ("\u{E8C6}", 28.0, Hit::Cut, self.sel.is_some() || self.floating.is_some()),
            ("\u{E8C8}", 28.0, Hit::Copy, true),
            ("\u{E77F}", 28.0, Hit::Paste, true),
            ("\u{E7A8}", 28.0, Hit::Crop, self.sel.is_some() || self.floating.is_some()),
            ("\u{E7AD}", 28.0, Hit::RotateCW, true),
            ("\u{E8AB}", 28.0, Hit::FlipH, true),
        ] {
            let r = Rect { left: mx, top: 3.0, right: mx + lbl_w, bottom: 26.0 };
            let tc = push_flat_btn(hits, r, false, hit);
            c.text(glyph, &f_ico_sm, r, if en { tc } else { sub });
            mx += lbl_w + 3.0;
        }
        let rz_r = Rect { left: mx + 4.0, top: 3.0, right: mx + 64.0, bottom: 26.0 };
        let (_, rzc) = push_btn(hits, rz_r, false, Hit::ResizeDlg);
        c.text("Resize", &f_btn, rz_r, rzc);

        // Ribbon Row 2..3 (y: 34..100)
        let mut gx = 10.0f32;
        let top_r = 35.0;
        let row2_r = 62.0;
        let bh = 24.0;

        // Group A: Select + Tools (2x4 grid of 26x24 icon buttons)
        let tools_grid: &[(Tool, &str, &str)] = &[
            (Tool::Select, "\u{EF20}", "Sel"),
            (Tool::Pencil, "\u{EE56}", ""),
            (Tool::Brush, "\u{E790}", ""),
            (Tool::Eraser, "\u{E75C}", ""),
            (Tool::Fill, "\u{F0C6}", ""),
            (Tool::Picker, "\u{EF3C}", ""),
            (Tool::Text, "A", ""),
            (Tool::Magnifier, "\u{E71E}", ""),
        ];
        for (i, &(tl, glyph, _)) in tools_grid.iter().enumerate() {
            let col_i = (i % 4) as f32;
            let row_i = (i / 4) as f32;
            let r = Rect {
                left: gx + col_i * 29.0,
                top: if row_i < 0.5 { top_r } else { row2_r },
                right: gx + col_i * 29.0 + 26.0,
                bottom: if row_i < 0.5 { top_r + bh } else { row2_r + bh },
            };
            let (_, tc) = push_btn(hits, r, self.tool == tl, Hit::Tool(tl));
            let font = if glyph == "A" { &f_menu } else { &f_ico };
            c.text(glyph, font, r, tc);
        }
        c.text("Tools", &f_grp, Rect { left: gx, top: 87.0, right: gx + 114.0, bottom: 101.0 }, sub);
        gx += 120.0;
        c.line(gx, 36.0, gx, 98.0, border, 1.0);
        gx += 8.0;

        // Group B: Brushes & Size
        for (i, &(bk, lbl)) in [
            (BrushKind::Round, "Round"),
            (BrushKind::Marker, "Marker"),
            (BrushKind::Calligraphy, "Nib"),
            (BrushKind::Spray, "Spray"),
        ]
        .iter()
        .enumerate()
        {
            let col_i = (i % 2) as f32;
            let row_i = (i / 2) as f32;
            let r = Rect {
                left: gx + col_i * 52.0,
                top: if row_i < 0.5 { top_r } else { row2_r },
                right: gx + col_i * 52.0 + 49.0,
                bottom: if row_i < 0.5 { top_r + bh } else { row2_r + bh },
            };
            let active = self.tool == Tool::Brush && self.brush_kind == bk;
            let (_, tc) = push_btn(hits, r, active, Hit::BrushKind(bk));
            c.text(lbl, &f_btn, r, tc);
        }
        // Size stepper (- | 8px | +)
        let sz_x = gx + 106.0;
        let rm = Rect { left: sz_x, top: top_r, right: sz_x + 22.0, bottom: top_r + bh };
        let rp = Rect { left: sz_x + 48.0, top: top_r, right: sz_x + 70.0, bottom: top_r + bh };
        let (_, tcm) = push_btn(hits, rm, false, Hit::SizePrev);
        c.text("-", &f_menu, rm, tcm);
        c.text(&format!("{}px", SIZES[self.size_idx]), &f_btn, Rect { left: sz_x + 22.0, top: top_r, right: sz_x + 48.0, bottom: top_r + bh }, text);
        let (_, tcp) = push_btn(hits, rp, false, Hit::SizeNext);
        c.text("+", &f_menu, rp, tcp);
        // Live dot preview below stepper
        let dot_r = (SIZES[self.size_idx] as f32 * 0.45).clamp(1.5, 10.5);
        c.circle(sz_x + 35.0, row2_r + 12.0, dot_r, c_u32(self.fg));
        c.text("Brush & Size", &f_grp, Rect { left: gx, top: 87.0, right: sz_x + 70.0, bottom: 101.0 }, sub);
        gx = sz_x + 76.0;
        c.line(gx, 36.0, gx, 98.0, border, 1.0);
        gx += 8.0;

        // Group C: Shapes (2x4 vector-drawn shape icons) + Outline/Fill style button
        let shapes: &[ShapeKind] = &[
            ShapeKind::Line,
            ShapeKind::Arrow,
            ShapeKind::Rect,
            ShapeKind::RoundRect,
            ShapeKind::Ellipse,
            ShapeKind::Triangle,
            ShapeKind::Diamond,
            ShapeKind::Star,
        ];
        for (i, &sk) in shapes.iter().enumerate() {
            let col_i = (i % 4) as f32;
            let row_i = (i / 4) as f32;
            let r = Rect {
                left: gx + col_i * 28.0,
                top: if row_i < 0.5 { top_r } else { row2_r },
                right: gx + col_i * 28.0 + 25.0,
                bottom: if row_i < 0.5 { top_r + bh } else { row2_r + bh },
            };
            let (_, tc) = push_btn(hits, r, self.tool == Tool::Shape(sk), Hit::Tool(Tool::Shape(sk)));
            draw_shape_glyph(c, r, sk, tc);
        }
        let sf_r = Rect { left: gx + 114.0, top: top_r, right: gx + 174.0, bottom: row2_r + bh };
        let (_, sft) = push_btn(hits, sf_r, false, Hit::ShapeFillNext);
        let fill_lbl = match self.shape_fill {
            ShapeFill::Outline => "Outline",
            ShapeFill::OutlineAndFill => "Fill + BG",
            ShapeFill::SolidFill => "Solid",
        };
        c.text(fill_lbl, &f_btn, sf_r, sft);
        c.text("Shapes", &f_grp, Rect { left: gx, top: 87.0, right: gx + 174.0, bottom: 101.0 }, sub);
        gx += 180.0;
        c.line(gx, 36.0, gx, 98.0, border, 1.0);
        gx += 8.0;

        // Group D: Color 1 & Color 2 + 2x10 Palette + Custom + Edit Colors
        let c1_r = Rect { left: gx, top: top_r, right: gx + 32.0, bottom: row2_r + bh };
        let c2_r = Rect { left: gx + 36.0, top: top_r, right: gx + 68.0, bottom: row2_r + bh };
        for (slot, r, col, tag) in [(1u8, c1_r, self.fg, "1"), (2u8, c2_r, self.bg, "2")] {
            let sel_slot = self.active_slot == slot;
            c.fill(r, 5.0, if sel_slot { Color { a: 0.20, ..accent } } else { btn_bg });
            c.stroke(r, 5.0, if sel_slot { accent } else { border }, if sel_slot { 1.8 } else { 1.0 });
            c.fill(Rect { left: r.left + 5.0, top: r.top + 5.0, right: r.right - 5.0, bottom: r.top + 27.0 }, 3.0, c_u32(col));
            c.stroke(Rect { left: r.left + 5.0, top: r.top + 5.0, right: r.right - 5.0, bottom: r.top + 27.0 }, 3.0, border, 1.0);
            c.text(tag, &f_grp, Rect { left: r.left, top: r.top + 30.0, right: r.right, bottom: r.bottom - 2.0 }, text);
            hits.push((r, Hit::ColorSlot(slot)));
        }
        let px0 = gx + 75.0;
        // A narrow window shows fewer ready-made colors, so the button for all colors always fits.
        let shown = (((self.w - 70.0 - px0) / 22.0).floor()).clamp(0.0, 10.0);
        for (i, &col) in PALETTE.iter().enumerate() {
            let ci = (i % 10) as f32;
            let ri = (i / 10) as f32;
            if ci >= shown {
                continue;
            }
            let sr = Rect {
                left: px0 + ci * 22.0,
                top: if ri < 0.5 { top_r + 2.0 } else { row2_r + 2.0 },
                right: px0 + ci * 22.0 + 19.0,
                bottom: if ri < 0.5 { top_r + 21.0 } else { row2_r + 21.0 },
            };
            c.fill(sr, 3.0, c_u32(col));
            let active_swatch = (self.active_slot == 1 && self.fg == col) || (self.active_slot == 2 && self.bg == col);
            c.stroke(sr, 3.0, if active_swatch { accent } else { border }, if active_swatch { 2.0 } else { 1.0 });
            hits.push((sr, Hit::Color(i)));
        }
        // Custom colors column (if width permits)
        let ex0 = px0 + shown * 22.0 + 4.0;
        if ex0 + 54.0 <= self.w - 8.0 {
            let ec_r = Rect { left: ex0, top: top_r, right: ex0 + 52.0, bottom: row2_r + bh };
            let (_, ect) = push_btn(hits, ec_r, false, Hit::EditColors);
            c.text("\u{E790}", &f_ico, Rect { left: ec_r.left, top: ec_r.top + 4.0, right: ec_r.right, bottom: ec_r.top + 26.0 }, ect);
            c.text("Colors", &f_grp, Rect { left: ec_r.left, top: ec_r.top + 28.0, right: ec_r.right, bottom: ec_r.bottom - 2.0 }, ect);
        }
        c.text("Color 1 (L) / 2 (R)", &f_grp, Rect { left: gx, top: 87.0, right: ex0, bottom: 101.0 }, sub);

        // 3. Status Bar (bottom 26 DIP)
        c.fill(Rect { left: 0.0, top: self.h - STATUS_H, right: self.w, bottom: self.h }, 0.0, bar_bg);
        c.line(0.0, self.h - STATUS_H + 0.5, self.w, self.h - STATUS_H + 0.5, border, 1.0);
        let xy = self.cursor_xy.map(|(cx, cy)| format!("{cx}, {cy} px")).unwrap_or_else(|| "Ready".into());
        let sel_info = self
            .resize_target
            .map(|(w, h)| format!("   |   Resize: {w} x {h} px"))
            .or_else(|| self.floating.as_ref().map(|f| f.0).or(self.sel).map(|s| format!("   |   Sel: {} x {} px", s.w, s.h)))
            .unwrap_or_default();
        let msg = if self.status.is_empty() { String::new() } else { format!("   |   {}", self.status) };
        let st_txt = format!("{xy}   |   {} x {} px{sel_info}{msg}", self.img.w, self.img.h);
        c.text(&st_txt, &f_sub, Rect { left: 12.0, top: self.h - 22.0, right: self.w - 190.0, bottom: self.h - 4.0 }, sub);

        // Right-side status zoom/grid controls
        let gr_r = Rect { left: self.w - 182.0, top: self.h - 23.0, right: self.w - 144.0, bottom: self.h - 3.0 };
        let (_, gtc) = push_btn(hits, gr_r, self.gridlines, Hit::GridToggle);
        c.text("Grid", &f_grp, gr_r, gtc);

        let zo_r = Rect { left: self.w - 138.0, top: self.h - 23.0, right: self.w - 114.0, bottom: self.h - 3.0 };
        let (_, zoc) = push_btn(hits, zo_r, false, Hit::ZoomOut);
        c.text("-", &f_menu, zo_r, zoc);

        let zt = format!("{}%", (self.zoom * 100.0).round() as i32);
        c.text(&zt, &f_btn, Rect { left: self.w - 112.0, top: self.h - 22.0, right: self.w - 68.0, bottom: self.h - 4.0 }, text);

        let zi_r = Rect { left: self.w - 66.0, top: self.h - 23.0, right: self.w - 42.0, bottom: self.h - 3.0 };
        let (_, zic) = push_btn(hits, zi_r, false, Hit::ZoomIn);
        c.text("+", &f_menu, zi_r, zic);

        let fit_r = Rect { left: self.w - 38.0, top: self.h - 23.0, right: self.w - 8.0, bottom: self.h - 3.0 };
        let (_, ftc) = push_btn(hits, fit_r, false, Hit::ZoomFit);
        c.text("Fit", &f_grp, fit_r, ftc);
    }
}

fn draw_shape_glyph(c: &Canvas, r: Rect, kind: ShapeKind, col: Color) {
    let cx = (r.left + r.right) * 0.5;
    let cy = (r.top + r.bottom) * 0.5;
    let hw = 6.5;
    let hh = 5.0;
    match kind {
        ShapeKind::Line => {
            for i in 0..=10 {
                let t = i as f32 / 10.0;
                c.circle(cx - hw + t * hw * 2.0, cy + hh - t * hh * 2.0, 0.85, col);
            }
        }
        ShapeKind::Arrow => {
            c.line(cx - hw, cy, cx + hw - 1.0, cy, col, 1.5);
            for i in 0..=4 {
                let d = i as f32;
                c.circle(cx + hw - 1.0 - d, cy - d * 0.85, 0.8, col);
                c.circle(cx + hw - 1.0 - d, cy + d * 0.85, 0.8, col);
            }
        }
        ShapeKind::Rect => c.stroke(Rect { left: cx - hw, top: cy - hh, right: cx + hw, bottom: cy + hh }, 0.0, col, 1.4),
        ShapeKind::RoundRect => c.stroke(Rect { left: cx - hw, top: cy - hh, right: cx + hw, bottom: cy + hh }, 2.6, col, 1.4),
        ShapeKind::Ellipse => c.stroke(Rect { left: cx - hw, top: cy - hh, right: cx + hw, bottom: cy + hh }, hh, col, 1.4),
        ShapeKind::Triangle => {
            c.line(cx - hw, cy + hh, cx + hw, cy + hh, col, 1.4);
            for i in 0..=10 {
                let t = i as f32 / 10.0;
                c.circle(cx - hw + t * hw, cy + hh - t * hh * 2.0, 0.75, col);
                c.circle(cx + t * hw, cy - hh + t * hh * 2.0, 0.75, col);
            }
        }
        ShapeKind::Diamond => {
            for i in 0..=6 {
                let t = i as f32 / 6.0;
                c.circle(cx + t * hw, cy - hh + t * hh, 0.75, col);
                c.circle(cx + hw - t * hw, cy + t * hh, 0.75, col);
                c.circle(cx - t * hw, cy + hh - t * hh, 0.75, col);
                c.circle(cx - hw + t * hw, cy - t * hh, 0.75, col);
            }
        }
        ShapeKind::Star => {
            let mut prev: Option<(f32, f32)> = None;
            for i in 0..=10 {
                let a = -std::f32::consts::FRAC_PI_2 + (i as f32) * (std::f32::consts::PI / 5.0);
                let rr = if i % 2 == 0 { 6.2 } else { 2.7 };
                let pt = (cx + rr * a.cos(), cy + rr * a.sin());
                if let Some((px, py)) = prev {
                    for s in 0..=4 {
                        let t = s as f32 / 4.0;
                        c.circle(px + (pt.0 - px) * t, py + (pt.1 - py) * t, 0.65, col);
                    }
                }
                prev = Some(pt);
            }
        }
    }
}

fn apply_effects(h: HWND, eff: WinEffects) {
    if let Some(cap) = eff.capture {
        unsafe {
            if cap {
                let _ = SetCapture(h);
            } else if GetCapture() == h {
                let _ = ReleaseCapture();
            }
        }
    }
    if eff.track {
        let mut tme = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: h,
            dwHoverTime: 0,
        };
        unsafe { let _ = TrackMouseEvent(&mut tme); }
    }
    if let Some(cur_id) = eff.cursor {
        if let Ok(cur) = unsafe { LoadCursorW(None, cur_id) } {
            unsafe { let _ = SetCursor(Some(cur)); }
        }
    }
    if let Some(title) = eff.title {
        let w = to_wide_z(&title);
        unsafe { let _ = SetWindowTextW(h, pcw(&w)); }
    }
    if eff.invalidate {
        unsafe { let _ = InvalidateRect(Some(h), None, false); }
    }
    if let Some(ui) = eff.deferred {
        run_deferred_ui(h, ui);
    }
}

/// Unsaved-changes prompt before closing. Returns true when the window may close.
/// The state borrow is released before MessageBox, which pumps messages.
fn confirm_discard(h: HWND) -> bool {
    if !with_state(|st| st.dirty).unwrap_or(true) {
        return true;
    }
    let msg = to_wide_z("Save changes to this picture?");
    let cap = to_wide_z("Paint");
    let r = unsafe { crate::lang::MessageBoxW(Some(h), pcw(&msg), pcw(&cap), MB_YESNOCANCEL | MB_ICONQUESTION) };
    if r == IDYES {
        run_deferred_ui(h, DeferredUi::Save);
        // Still dirty means the save was cancelled or failed; keep the window open.
        return !with_state(|st| st.dirty).unwrap_or(true);
    }
    r == IDNO
}

fn say(h: HWND, text: &str) {
    let (msg, cap) = (to_wide_z(text), to_wide_z("Paint"));
    unsafe { crate::lang::MessageBoxW(Some(h), pcw(&msg), pcw(&cap), MB_OK | MB_ICONWARNING) };
}

/// Open `p` in place of the current picture. Unsaved changes were asked about before.
fn open_path(h: HWND, p: PathBuf) {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match img::load_picture(&p) {
        Ok(img) => {
            if let Some(t) = with_state(|st| st.show_opened(img, p)) {
                let w = to_wide_z(&t);
                unsafe { let _ = SetWindowTextW(h, pcw(&w)); }
            }
            unsafe { let _ = InvalidateRect(Some(h), None, false); }
        }
        Err(img::LoadError::TooLarge(w, hh)) => {
            say(h, &format!("{name} is too large for Paint.\n\nIt has {w} x {hh} pixels; Paint opens up to 100 million pixels."))
        }
        Err(img::LoadError::Unreadable) => say(h, &format!("{name} can't be opened. It may be damaged, or not a picture Windows can read.")),
    }
}

fn run_deferred_ui(h: HWND, ui: DeferredUi) {
    match ui {
        DeferredUi::Open => {
            if confirm_discard(h) {
                if let Some(p) = pick_open(h) {
                    open_path(h, p);
                }
            }
        }
        DeferredUi::Save | DeferredUi::SaveAs => {
            let cur_path = with_state(|st| {
                st.commit_floating();
                st.path.clone()
            })
            .flatten();
            let target = if matches!(ui, DeferredUi::Save) {
                // Opened from a format Paint can't write (GIF, WebP): ask for a name instead of putting PNG data in it.
                match cur_path {
                    Some(p) if logic::can_write(&p) => Some(p),
                    Some(p) => pick_save(h, Some(&p.with_extension("png"))),
                    None => pick_save(h, None),
                }
            } else {
                pick_save(h, cur_path.as_ref())
            };
            if let Some(p) = target {
                let img_snap = with_state(|st| st.img.clone());
                if let Some(img_snap) = img_snap {
                    if save_image(&p, &img_snap) {
                        let title = with_state(|st| {
                            st.path = Some(p.clone());
                            st.dirty = false;
                            st.status = format!("Saved {}", p.display());
                            st.window_title()
                        });
                        if let Some(t) = title {
                            let w = to_wide_z(&t);
                            unsafe { let _ = SetWindowTextW(h, pcw(&w)); }
                        }
                        unsafe { let _ = InvalidateRect(Some(h), None, false); }
                    } else {
                        say(h, &format!("{} could not be saved. The disk may be full or the folder protected.\n\nYour picture is still open, and the old file is unchanged.", p.display()));
                    }
                }
            }
        }
        DeferredUi::TextAt(tx, ty) => {
            if let Some(raw) = prompt_text(h, "Insert Text", "Enter text to place on canvas:", "") {
                let txt = raw.trim_end_matches(['\r', '\n']).to_string();
                if !txt.is_empty() {
                    let title = with_state(|st| {
                        st.push_undo();
                        let fpx = (14 + SIZES[st.size_idx] * 2).clamp(16, 96);
                        let fg = st.fg;
                        st.img.draw_text(tx, ty, &txt, fpx, fg);
                        st.status = format!("Placed text at ({tx}, {ty})");
                        st.window_title()
                    });
                    if let Some(t) = title {
                        let w = to_wide_z(&t);
                        unsafe { let _ = SetWindowTextW(h, pcw(&w)); }
                    }
                    unsafe { let _ = InvalidateRect(Some(h), None, false); }
                }
            }
        }
        DeferredUi::ResizeDlg => {
            let cur = with_state(|st| format!("{}x{}", st.img.w, st.img.h)).unwrap_or_else(|| "960x560".into());
            if let Some(raw) = prompt_text(h, "Resize & Scale Image", "Enter new dimensions (WidthxHeight, e.g. 1280x720):", &cur) {
                let s = raw.trim().to_ascii_lowercase();
                if let Some((a, b)) = s.split_once('x').or_else(|| s.split_once('*')).or_else(|| s.split_once(',')) {
                    if let (Ok(nw), Ok(nh)) = (a.trim().parse::<i32>(), b.trim().parse::<i32>()) {
                        let title = with_state(|st| {
                            st.clear_selection();
                            st.push_undo();
                            st.img = resize_img_bilinear(&st.img, nw, nh);
                            st.clamp_scroll();
                            st.status = format!("Resized image to {} x {} px", st.img.w, st.img.h);
                            st.window_title()
                        });
                        if let Some(t) = title {
                            let w = to_wide_z(&t);
                            unsafe { let _ = SetWindowTextW(h, pcw(&w)); }
                        }
                        unsafe { let _ = InvalidateRect(Some(h), None, false); }
                    }
                }
            }
        }
        DeferredUi::EditColors => {
            let cur = with_state(|st| (st.dark, if st.active_slot == 2 { st.bg } else { st.fg }));
            if let Some((dark, initial)) = cur {
                if let Some(chosen) = color_picker::pick_color(h, dark, initial) {
                    with_state(|st| {
                        let slot = st.custom_next % st.custom_colors.len();
                        st.custom_colors[slot] = chosen;
                        st.custom_next += 1;
                        st.set_color(chosen, false);
                    });
                    unsafe { let _ = InvalidateRect(Some(h), None, false); }
                }
            }
        }
        DeferredUi::PopupMenu(kind, x_dip, y_dip) => {
            let (dark, scale, has_sel, grid, can_undo, can_redo) = with_state(|st| {
                (
                    st.dark,
                    st.scale,
                    st.sel.is_some() || st.floating.is_some(),
                    st.gridlines,
                    !st.undo.is_empty(),
                    !st.redo.is_empty(),
                )
            })
            .unwrap_or((true, 1.0, false, false, false, false));

            menu_theme(dark);
            let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
            let add = |id: usize, txt: &str, enabled: bool, checked: bool| {
                let mut fl = MF_STRING;
                if !enabled {
                    fl |= MF_GRAYED;
                }
                if checked {
                    fl |= MF_CHECKED;
                }
                let w = to_wide_z(txt);
                unsafe { let _ = crate::lang::AppendMenuW(menu, fl, id, pcw(&w)); }
            };
            let sep = || unsafe { let _ = crate::lang::AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()); };

            match kind {
                0 => {
                    add(101, "New\tCtrl+N", true, false);
                    add(102, "Open...\tCtrl+O", true, false);
                    add(103, "Save\tCtrl+S", true, false);
                    add(104, "Save as...\tCtrl+Shift+S", true, false);
                    if let Ok(q) = unsafe { CreatePopupMenu() } {
                        let now = img::jpeg_quality();
                        for (i, (v, label)) in QUALITIES.iter().enumerate() {
                            let w = to_wide_z(label);
                            unsafe { let _ = crate::lang::AppendMenuW(q, if *v == now { MF_STRING | MF_CHECKED } else { MF_STRING }, 110 + i, pcw(&w)); }
                        }
                        unsafe { let _ = crate::lang::AppendMenuW(menu, MF_POPUP, q.0 as usize, windows::core::w!("JPEG quality")); }
                    }
                    sep();
                    add(105, "Resize image...\tCtrl+W", true, false);
                    sep();
                    add(106, "Exit\tAlt+F4", true, false);
                }
                1 => {
                    add(201, "Undo\tCtrl+Z", can_undo, false);
                    add(202, "Redo\tCtrl+Y", can_redo, false);
                    sep();
                    add(203, "Cut\tCtrl+X", has_sel, false);
                    add(204, "Copy\tCtrl+C", true, false);
                    add(205, "Paste\tCtrl+V", true, false);
                    sep();
                    add(206, "Select all\tCtrl+A", true, false);
                    add(207, "Crop to selection\tCtrl+Shift+X", has_sel, false);
                }
                2 => {
                    add(301, "Rotate 90\u{00B0} right", true, false);
                    add(302, "Rotate 90\u{00B0} left", true, false);
                    sep();
                    add(303, "Flip horizontal", true, false);
                    add(304, "Flip vertical", true, false);
                    sep();
                    add(305, "Resize image...\tCtrl+W", true, false);
                    add(306, "Invert colors", true, false);
                }
                _ => {
                    add(401, "Zoom in\tCtrl++", true, false);
                    add(402, "Zoom out\tCtrl+-", true, false);
                    add(403, "100%\tCtrl+0", true, false);
                    add(404, "Fit to window", true, false);
                    sep();
                    add(405, "Gridlines\tCtrl+G", true, grid);
                }
            }

            let mut pt = POINT { x: (x_dip * scale).round() as i32, y: (y_dip * scale).round() as i32 };
            unsafe { let _ = ClientToScreen(h, &mut pt); }
            let cmd = unsafe { TrackPopupMenu(menu, TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN, pt.x, pt.y, None, h, None) }.0;
            unsafe { let _ = DestroyMenu(menu); }

            match cmd {
                101 if !confirm_discard(h) => {}
                101 => {
                    let t = with_state(|st| {
                        st.clear_selection();
                        st.push_undo();
                        st.img = Img::blank(960, 560, st.bg);
                        st.path = None;
                        st.dirty = false;
                        st.scroll_x = 0.0;
                        st.scroll_y = 0.0;
                        st.status = "New canvas".into();
                        st.window_title()
                    });
                    if let Some(t) = t {
                        let w = to_wide_z(&t);
                        unsafe { let _ = SetWindowTextW(h, pcw(&w)); }
                    }
                }
                102 => run_deferred_ui(h, DeferredUi::Open),
                103 => run_deferred_ui(h, DeferredUi::Save),
                104 => run_deferred_ui(h, DeferredUi::SaveAs),
                x if (110..110 + QUALITIES.len() as i32).contains(&(x as i32)) => {
                    let (v, label) = QUALITIES[(x as i32 - 110) as usize];
                    img::set_quality(v);
                    with_state(|st| st.status = format!("JPEG pictures are saved in {} quality", label.split(' ').next().unwrap_or("").to_lowercase()));
                }
                105 | 305 => run_deferred_ui(h, DeferredUi::ResizeDlg),
                106 => unsafe { let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)); },
                201 => {
                    if let Some(t) = with_state(|st| { st.do_undo(); st.window_title() }) {
                        let w = to_wide_z(&t);
                        unsafe { let _ = SetWindowTextW(h, pcw(&w)); }
                    }
                }
                202 => {
                    if let Some(t) = with_state(|st| { st.do_redo(); st.window_title() }) {
                        let w = to_wide_z(&t);
                        unsafe { let _ = SetWindowTextW(h, pcw(&w)); }
                    }
                }
                203 => { with_state(|st| st.do_cut(h)); }
                204 => { with_state(|st| st.do_copy(h)); }
                205 => {
                    if let Some(pasted) = paste_img_clipboard(h) {
                        with_state(|st| {
                            st.commit_floating();
                            let fr = ImgRect { x: 0, y: 0, w: pasted.w, h: pasted.h };
                            st.floating = Some((fr, pasted));
                            st.sel = Some(fr);
                            st.tool = Tool::Select;
                            st.status = "Pasted selection — drag to position".into();
                        });
                    }
                }
                206 => {
                    with_state(|st| {
                        st.commit_floating();
                        st.sel = Some(ImgRect { x: 0, y: 0, w: st.img.w, h: st.img.h });
                        st.tool = Tool::Select;
                    });
                }
                207 => {
                    if let Some(t) = with_state(|st| { st.do_crop_to_selection(); st.window_title() }) {
                        let w = to_wide_z(&t);
                        unsafe { let _ = SetWindowTextW(h, pcw(&w)); }
                    }
                }
                301 => { with_state(|st| { st.clear_selection(); st.push_undo(); st.img.rotate90_cw(); st.clamp_scroll(); }); }
                302 => { with_state(|st| { st.clear_selection(); st.push_undo(); st.img.rotate90_ccw(); st.clamp_scroll(); }); }
                303 => { with_state(|st| { st.clear_selection(); st.push_undo(); st.img.flip_h(); }); }
                304 => { with_state(|st| { st.clear_selection(); st.push_undo(); st.img.flip_v(); }); }
                306 => { with_state(|st| { st.clear_selection(); st.push_undo(); st.img.invert(); }); }
                401 => { with_state(|st| st.zoom_at(1.25, None)); }
                402 => { with_state(|st| st.zoom_at(0.80, None)); }
                403 => { with_state(|st| { st.zoom = 1.0; st.clamp_scroll(); }); }
                404 => { with_state(|st| st.fit_zoom()); }
                405 => { with_state(|st| st.gridlines = !st.gridlines); }
                _ => {}
            }
            unsafe { let _ = InvalidateRect(Some(h), None, false); }
        }
    }
}

fn finish_active_drag(st: &mut AppState) -> WinEffects {
    let mut eff = WinEffects::default();
    if st.drawing {
        st.drawing = false;
        eff.capture = Some(false);
        eff.invalidate = true;
    }
    if st.sel_creating {
        st.sel_creating = false;
        if let Some(r) = st.sel {
            if r.w < 2 || r.h < 2 {
                st.sel = None;
            }
        }
        eff.capture = Some(false);
        eff.invalidate = true;
    }
    if st.sel_drag_off.take().is_some() {
        eff.capture = Some(false);
        eff.invalidate = true;
    }
    if st.panning {
        st.panning = false;
        eff.capture = Some(false);
    }
    if let Some(_) = st.resize_edge.take() {
        if let Some((nw, nh)) = st.resize_target.take() {
            if nw != st.img.w || nh != st.img.h {
                st.clear_selection();
                st.push_undo();
                let bg = st.bg;
                st.img.expand_or_crop_canvas(nw, nh, bg);
                st.clamp_scroll();
                st.status = format!("Canvas resized to {} x {} px", st.img.w, st.img.h);
                eff.title = Some(st.window_title());
            }
        }
        eff.capture = Some(false);
        eff.invalidate = true;
    }
    eff
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_GETMINMAXINFO {
        crate::app_frame::keep_min_size(h, lp, 720.0, 460.0);
        return LRESULT(0);
    }
    let settings_m = MSG_SETTINGS.load(Ordering::Relaxed);
    if settings_m != 0 && msg == settings_m {
        with_state(|st| {
            st.dark = want_dark();
            st.accent = accent_color();
        });
        let dark = want_dark();
        apply_frame(h, dark, true);
        let _ = InvalidateRect(Some(h), None, false);
        return LRESULT(0);
    }

    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => {
            let pw = (lp.0 & 0xFFFF) as u16 as f32;
            let ph = ((lp.0 >> 16) & 0xFFFF) as u16 as f32;
            with_state(|st| {
                st.w = (pw / st.scale).max(1.0);
                st.h = (ph / st.scale).max(1.0);
                st.clamp_scroll();
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let dpi = (wp.0 & 0xFFFF) as u32;
            let rc = *(lp.0 as *const RECT);
            with_state(|st| {
                st.scale = (dpi.max(96) as f32) / 96.0;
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
                if confirm_discard(h) {
                    open_path(h, p);
                }
            }
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            with_state(|st| st.paint(hdc));
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            if lp.0 as isize != h.0 as isize {
                if let Some(mut eff) = with_state(finish_active_drag) {
                    eff.capture = None; // Capture was already lost
                    apply_effects(h, eff);
                }
            }
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            if (lp.0 & 0xFFFF) as u32 == HTCLIENT {
                let cur_id = with_state(|st| {
                    if let Some(edge) = st.resize_edge {
                        return match edge {
                            ResizeEdge::Right => IDC_SIZEWE,
                            ResizeEdge::Bottom => IDC_SIZENS,
                            ResizeEdge::Corner => IDC_SIZENWSE,
                        };
                    }
                    IDC_ARROW
                });
                if let Some(c) = cur_id {
                    if c != IDC_ARROW {
                        if let Ok(hc) = LoadCursorW(None, c) {
                            let _ = SetCursor(Some(hc));
                            return LRESULT(1);
                        }
                    }
                }
            }
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let eff = with_state(|st| {
                let mut eff = WinEffects::default();
                let (dx, dy) = (px / st.scale, py / st.scale);

                if st.panning {
                    let ddx = dx - st.pan_last_dip.0;
                    let ddy = dy - st.pan_last_dip.1;
                    st.pan_last_dip = (dx, dy);
                    st.scroll_x -= ddx;
                    st.scroll_y -= ddy;
                    st.clamp_scroll();
                    eff.cursor = Some(IDC_SIZEALL);
                    eff.invalidate = true;
                    return eff;
                }

                if let Some(edge) = st.resize_edge {
                    let cr = st.canvas_rect();
                    let nw = ((dx - cr.left) / st.zoom).round().clamp(16.0, logic::MAX_SIDE as f32) as i32;
                    let nh = ((dy - cr.top) / st.zoom).round().clamp(16.0, logic::MAX_SIDE as f32) as i32;
                    st.resize_target = Some(match edge {
                        ResizeEdge::Right => (nw, st.img.h),
                        ResizeEdge::Bottom => (st.img.w, nh),
                        ResizeEdge::Corner => (nw, nh),
                    });
                    eff.cursor = Some(match edge {
                        ResizeEdge::Right => IDC_SIZEWE,
                        ResizeEdge::Bottom => IDC_SIZENS,
                        ResizeEdge::Corner => IDC_SIZENWSE,
                    });
                    eff.invalidate = true;
                    return eff;
                }

                st.cursor_xy = st.dip_to_img(dx, dy);

                if st.sel_creating {
                    let (ix, iy) = st.dip_to_img_clamped(dx, dy);
                    let x0 = st.start_pt.0.min(ix);
                    let y0 = st.start_pt.1.min(iy);
                    let x1 = st.start_pt.0.max(ix);
                    let y1 = st.start_pt.1.max(iy);
                    st.sel = Some(ImgRect { x: x0, y: y0, w: (x1 - x0 + 1).max(1), h: (y1 - y0 + 1).max(1) });
                    eff.invalidate = true;
                    return eff;
                }

                if let Some((ox, oy)) = st.sel_drag_off {
                    let r = st.canvas_rect();
                    let ix = ((dx - r.left) / st.zoom).floor() as i32;
                    let iy = ((dy - r.top) / st.zoom).floor() as i32;
                    if let Some((ref mut fr, _)) = st.floating {
                        fr.x = ix - ox;
                        fr.y = iy - oy;
                        st.sel = Some(*fr);
                        eff.cursor = Some(IDC_SIZEALL);
                        eff.invalidate = true;
                    }
                    return eff;
                }

                if st.drawing {
                    let (ix, iy) = st.dip_to_img_clamped(dx, dy);
                    st.cursor_xy = Some((ix, iy));
                    let sz = SIZES[st.size_idx];
                    let fg = if st.draw_right_btn { st.bg } else { st.fg };
                    let bg = if st.draw_right_btn { st.fg } else { st.bg };
                    let prev = st.last_pt;
                    let start = st.start_pt;
                    match st.tool {
                        Tool::Pencil => st.img.line_hard(prev.0, prev.1, ix, iy, (sz / 3).max(0), fg),
                        Tool::Brush => {
                            let kind = st.brush_kind;
                            let mut seed = st.seed;
                            st.img.stroke_brush(prev.0, prev.1, ix, iy, sz, fg, kind, &mut seed);
                            st.seed = seed;
                        }
                        Tool::Eraser => st.img.line_hard(prev.0, prev.1, ix, iy, sz.max(2), st.bg),
                        Tool::Shape(kind) => {
                            st.img.px.copy_from_slice(&st.preview_base);
                            let mut sx = start.0;
                            let mut sy = start.1;
                            let mut ex = ix;
                            let mut ey = iy;
                            // Shift snaps squares/circles/45-degree lines
                            if GetKeyState(VK_SHIFT.0 as i32) < 0 {
                                let ddx = ex - sx;
                                let ddy = ey - sy;
                                let side = ddx.abs().max(ddy.abs());
                                ex = sx + if ddx >= 0 { side } else { -side };
                                ey = sy + if ddy >= 0 { side } else { -side };
                            }
                            let sf = st.shape_fill;
                            st.img.draw_shape(kind, sf, sx, sy, ex, ey, sz, fg, bg);
                            let _ = (&mut sx, &mut sy);
                        }
                        _ => {}
                    }
                    st.last_pt = (ix, iy);
                    eff.invalidate = true;
                    return eff;
                }

                if !st.tracking {
                    st.tracking = true;
                    eff.track = true;
                }
                if let Some(edge) = st.handle_hit_at(dx, dy) {
                    eff.cursor = Some(match edge {
                        ResizeEdge::Right => IDC_SIZEWE,
                        ResizeEdge::Bottom => IDC_SIZENS,
                        ResizeEdge::Corner => IDC_SIZENWSE,
                    });
                }
                let hit = st.hit_at(dx, dy);
                if hit != st.hover {
                    st.hover = hit;
                }
                eff.invalidate = true;
                eff
            })
            .unwrap_or_default();
            apply_effects(h, eff);
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            let eff = with_state(|st| {
                st.tracking = false;
                st.hover = None;
                st.cursor_xy = None;
                WinEffects { invalidate: true, ..Default::default() }
            })
            .unwrap_or_default();
            apply_effects(h, eff);
            return LRESULT(0);
        }
        WM_MBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let eff = with_state(|st| {
                let (dx, dy) = (px / st.scale, py / st.scale);
                st.panning = true;
                st.pan_last_dip = (dx, dy);
                WinEffects { capture: Some(true), cursor: Some(IDC_SIZEALL), ..Default::default() }
            })
            .unwrap_or_default();
            apply_effects(h, eff);
            return LRESULT(0);
        }
        WM_MBUTTONUP => {
            let eff = with_state(|st| {
                if st.panning {
                    st.panning = false;
                    return WinEffects { capture: Some(false), ..Default::default() };
                }
                WinEffects::default()
            })
            .unwrap_or_default();
            apply_effects(h, eff);
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32;
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
            let mut pt = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
            let _ = ScreenToClient(h, &mut pt);
            let eff = with_state(|st| {
                let (dx, dy) = (pt.x as f32 / st.scale, pt.y as f32 / st.scale);
                if ctrl {
                    let fac = if delta > 0.0 { 1.15 } else { 1.0 / 1.15 };
                    st.zoom_at(fac, Some((dx, dy)));
                } else if shift {
                    st.scroll_x -= (delta / 120.0) * 48.0;
                    st.clamp_scroll();
                } else {
                    st.scroll_y -= (delta / 120.0) * 48.0;
                    st.clamp_scroll();
                }
                WinEffects { invalidate: true, ..Default::default() }
            })
            .unwrap_or_default();
            apply_effects(h, eff);
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
            let right_btn = msg == WM_RBUTTONDOWN;
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let mut copy_trigger = false;
            let mut cut_trigger = false;
            let mut paste_trigger = false;

            let eff = with_state(|st| {
                let mut eff = WinEffects::default();
                let (dx, dy) = (px / st.scale, py / st.scale);

                // Space+Drag pans canvas
                if !right_btn && GetKeyState(VK_SPACE.0 as i32) < 0 && dy >= RIBBON_H {
                    st.panning = true;
                    st.pan_last_dip = (dx, dy);
                    eff.capture = Some(true);
                    eff.cursor = Some(IDC_SIZEALL);
                    return eff;
                }

                // Ribbon & status clicks
                if let Some(idx) = st.hit_at(dx, dy) {
                    let hit = st.hits[idx].1;
                    if right_btn {
                        if let Hit::Color(i) = hit {
                            st.bg = PALETTE[i];
                            eff.invalidate = true;
                        }
                        return eff;
                    }
                    match hit {
                        Hit::MenuFile => eff.deferred = Some(DeferredUi::PopupMenu(0, 10.0, MENUBAR_H)),
                        Hit::MenuEdit => eff.deferred = Some(DeferredUi::PopupMenu(1, 56.0, MENUBAR_H)),
                        Hit::MenuImage => eff.deferred = Some(DeferredUi::PopupMenu(2, 104.0, MENUBAR_H)),
                        Hit::MenuView => eff.deferred = Some(DeferredUi::PopupMenu(3, 160.0, MENUBAR_H)),
                        Hit::QuickSave => eff.deferred = Some(DeferredUi::Save),
                        Hit::Undo => {
                            st.do_undo();
                            eff.title = Some(st.window_title());
                        }
                        Hit::Redo => {
                            st.do_redo();
                            eff.title = Some(st.window_title());
                        }
                        Hit::Cut => cut_trigger = true,
                        Hit::Copy => copy_trigger = true,
                        Hit::Paste => paste_trigger = true,
                        Hit::Crop => {
                            st.do_crop_to_selection();
                            eff.title = Some(st.window_title());
                        }
                        Hit::Tool(t) => {
                            if t != Tool::Select {
                                st.clear_selection();
                            }
                            st.tool = t;
                        }
                        Hit::BrushKind(bk) => {
                            st.clear_selection();
                            st.tool = Tool::Brush;
                            st.brush_kind = bk;
                        }
                        Hit::SizePrev => st.size_idx = st.size_idx.saturating_sub(1),
                        Hit::SizeNext => st.size_idx = (st.size_idx + 1).min(SIZES.len() - 1),
                        Hit::ShapeFillNext => {
                            st.shape_fill = match st.shape_fill {
                                ShapeFill::Outline => ShapeFill::OutlineAndFill,
                                ShapeFill::OutlineAndFill => ShapeFill::SolidFill,
                                ShapeFill::SolidFill => ShapeFill::Outline,
                            };
                        }
                        Hit::RotateCW => {
                            st.clear_selection();
                            st.push_undo();
                            st.img.rotate90_cw();
                            st.clamp_scroll();
                            eff.title = Some(st.window_title());
                        }
                        Hit::FlipH => {
                            st.clear_selection();
                            st.push_undo();
                            st.img.flip_h();
                            eff.title = Some(st.window_title());
                        }
                        Hit::ResizeDlg => eff.deferred = Some(DeferredUi::ResizeDlg),
                        Hit::ColorSlot(slot) => st.active_slot = slot,
                        Hit::Color(i) => st.set_color(PALETTE[i], false),
                        Hit::EditColors => eff.deferred = Some(DeferredUi::EditColors),
                        Hit::ZoomOut => st.zoom_at(1.0 / 1.25, None),
                        Hit::ZoomIn => st.zoom_at(1.25, None),
                        Hit::ZoomFit => st.fit_zoom(),
                        Hit::GridToggle => st.gridlines = !st.gridlines,
                    }
                    eff.invalidate = true;
                    return eff;
                }

                // Canvas resize grab handles
                if !right_btn {
                    if let Some(edge) = st.handle_hit_at(dx, dy) {
                        st.resize_edge = Some(edge);
                        st.resize_target = Some((st.img.w, st.img.h));
                        eff.capture = Some(true);
                        eff.invalidate = true;
                        return eff;
                    }
                }

                // Canvas drawing / selection / eyedropper / magnifier
                if let Some((ix, iy)) = st.dip_to_img(dx, dy) {
                    if st.tool == Tool::Magnifier {
                        st.zoom_at(if right_btn { 1.0 / 1.35 } else { 1.35 }, Some((dx, dy)));
                        eff.invalidate = true;
                        return eff;
                    }
                    if st.tool == Tool::Picker {
                        let picked = st.img.px[(iy * st.img.w + ix) as usize];
                        st.set_color(picked, right_btn);
                        st.tool = Tool::Brush;
                        st.status = format!("Picked #{:06X}", picked & 0x00FF_FFFF);
                        eff.invalidate = true;
                        return eff;
                    }
                    if st.tool == Tool::Select && !right_btn {
                        // Check if click lands inside active floating or static selection
                        let inside_cur = st.floating.as_ref().map(|f| f.0).or(st.sel).filter(|sr| {
                            ix >= sr.x && ix < sr.x + sr.w && iy >= sr.y && iy < sr.y + sr.h
                        });
                        if let Some(sr) = inside_cur {
                            if st.floating.is_none() {
                                if let Some(patch) = st.img.extract_rect(sr.x, sr.y, sr.w, sr.h) {
                                    st.push_undo();
                                    st.img.fill_rect_solid(sr.x, sr.y, sr.x + sr.w - 1, sr.y + sr.h - 1, st.bg);
                                    st.floating = Some((sr, patch));
                                }
                            }
                            if let Some((fr, _)) = st.floating {
                                st.sel_drag_off = Some((ix - fr.x, iy - fr.y));
                                eff.capture = Some(true);
                                eff.cursor = Some(IDC_SIZEALL);
                                eff.invalidate = true;
                                return eff;
                            }
                        }
                        st.clear_selection();
                        st.start_pt = (ix, iy);
                        st.sel = Some(ImgRect { x: ix, y: iy, w: 1, h: 1 });
                        st.sel_creating = true;
                        eff.capture = Some(true);
                        eff.invalidate = true;
                        return eff;
                    }

                    st.clear_selection();

                    if st.tool == Tool::Text && !right_btn {
                        eff.deferred = Some(DeferredUi::TextAt(ix, iy));
                        return eff;
                    }

                    st.push_undo();
                    eff.title = Some(st.window_title());
                    let fg = if right_btn { st.bg } else { st.fg };
                    if st.tool == Tool::Fill {
                        st.img.flood_fill(ix, iy, fg);
                        eff.invalidate = true;
                        return eff;
                    }

                    st.preview_base = st.img.px.clone();
                    st.drawing = true;
                    st.draw_right_btn = right_btn;
                    st.start_pt = (ix, iy);
                    st.last_pt = (ix, iy);
                    let sz = SIZES[st.size_idx];
                    match st.tool {
                        Tool::Pencil => st.img.disc_hard(ix, iy, (sz / 3).max(0), fg),
                        Tool::Brush => {
                            let kind = st.brush_kind;
                            let mut seed = st.seed;
                            st.img.stroke_brush(ix, iy, ix, iy, sz, fg, kind, &mut seed);
                            st.seed = seed;
                        }
                        Tool::Eraser => st.img.disc_hard(ix, iy, sz.max(2), st.bg),
                        _ => {}
                    }
                    eff.capture = Some(true);
                    eff.invalidate = true;
                }
                eff
            })
            .unwrap_or_default();

            apply_effects(h, eff);
            if copy_trigger {
                with_state(|st| st.do_copy(h));
                let _ = InvalidateRect(Some(h), None, false);
            } else if cut_trigger {
                let t = with_state(|st| {
                    st.do_cut(h);
                    st.window_title()
                });
                if let Some(title) = t {
                    let w = to_wide_z(&title);
                    let _ = SetWindowTextW(h, pcw(&w));
                }
                let _ = InvalidateRect(Some(h), None, false);
            } else if paste_trigger {
                if let Some(pasted) = paste_img_clipboard(h) {
                    let t = with_state(|st| {
                        st.commit_floating();
                        let fr = ImgRect { x: 0, y: 0, w: pasted.w, h: pasted.h };
                        st.floating = Some((fr, pasted));
                        st.sel = Some(fr);
                        st.tool = Tool::Select;
                        st.status = "Pasted selection — drag to position".into();
                        st.window_title()
                    });
                    if let Some(title) = t {
                        let w = to_wide_z(&title);
                        let _ = SetWindowTextW(h, pcw(&w));
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                }
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            if let Some(eff) = with_state(finish_active_drag) {
                apply_effects(h, eff);
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;

            if ctrl && vk == b'C' as u16 {
                with_state(|st| st.do_copy(h));
                let _ = InvalidateRect(Some(h), None, false);
                return LRESULT(0);
            } else if ctrl && vk == b'X' as u16 && !shift {
                if let Some(t) = with_state(|st| {
                    st.do_cut(h);
                    st.window_title()
                }) {
                    let w = to_wide_z(&t);
                    let _ = SetWindowTextW(h, pcw(&w));
                }
                let _ = InvalidateRect(Some(h), None, false);
                return LRESULT(0);
            } else if ctrl && vk == b'X' as u16 && shift {
                if let Some(t) = with_state(|st| {
                    st.do_crop_to_selection();
                    st.window_title()
                }) {
                    let w = to_wide_z(&t);
                    let _ = SetWindowTextW(h, pcw(&w));
                }
                let _ = InvalidateRect(Some(h), None, false);
                return LRESULT(0);
            } else if ctrl && vk == b'V' as u16 {
                if let Some(pasted) = paste_img_clipboard(h) {
                    let t = with_state(|st| {
                        st.commit_floating();
                        let fr = ImgRect { x: 0, y: 0, w: pasted.w, h: pasted.h };
                        st.floating = Some((fr, pasted));
                        st.sel = Some(fr);
                        st.tool = Tool::Select;
                        st.status = "Pasted selection — drag to position".into();
                        st.window_title()
                    });
                    if let Some(title) = t {
                        let w = to_wide_z(&title);
                        let _ = SetWindowTextW(h, pcw(&w));
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                }
                return LRESULT(0);
            }

            let eff = with_state(|st| {
                let mut eff = WinEffects::default();
                if ctrl && vk == b'Z' as u16 && !shift {
                    st.do_undo();
                    eff.title = Some(st.window_title());
                } else if (ctrl && vk == b'Y' as u16) || (ctrl && shift && vk == b'Z' as u16) {
                    st.do_redo();
                    eff.title = Some(st.window_title());
                } else if ctrl && vk == b'A' as u16 {
                    st.commit_floating();
                    st.sel = Some(ImgRect { x: 0, y: 0, w: st.img.w, h: st.img.h });
                    st.tool = Tool::Select;
                } else if ctrl && vk == b'N' as u16 {
                    st.clear_selection();
                    st.push_undo();
                    st.img = Img::blank(960, 560, st.bg);
                    st.path = None;
                    st.dirty = false;
                    st.scroll_x = 0.0;
                    st.scroll_y = 0.0;
                    st.status = "New canvas".into();
                    eff.title = Some(st.window_title());
                } else if ctrl && vk == b'O' as u16 {
                    eff.deferred = Some(DeferredUi::Open);
                } else if ctrl && vk == b'S' as u16 {
                    eff.deferred = Some(if shift { DeferredUi::SaveAs } else { DeferredUi::Save });
                } else if ctrl && vk == b'W' as u16 {
                    eff.deferred = Some(DeferredUi::ResizeDlg);
                } else if ctrl && vk == b'G' as u16 {
                    st.gridlines = !st.gridlines;
                } else if ctrl && (vk == 0xBB || vk == 0x6B) {
                    st.zoom_at(1.25, None);
                } else if ctrl && (vk == 0xBD || vk == 0x6D) {
                    st.zoom_at(1.0 / 1.25, None);
                } else if ctrl && (vk == b'0' as u16 || vk == 0x60) {
                    st.zoom = 1.0;
                    st.clamp_scroll();
                } else if !ctrl && (vk == VK_DELETE.0) {
                    st.do_delete_selection();
                    eff.title = Some(st.window_title());
                } else if !ctrl && (vk == VK_ESCAPE.0 || vk == VK_RETURN.0) {
                    st.clear_selection();
                } else if !ctrl && vk == 0xDD /* ] */ {
                    st.size_idx = (st.size_idx + 1).min(SIZES.len() - 1);
                } else if !ctrl && vk == 0xDB /* [ */ {
                    st.size_idx = st.size_idx.saturating_sub(1);
                } else if !ctrl && vk == b'T' as u16 {
                    st.clear_selection();
                    st.tool = Tool::Text;
                    st.status = "Text tool — click canvas to insert text".into();
                } else {
                    return eff;
                }
                eff.invalidate = true;
                eff
            })
            .unwrap_or_default();

            if eff.invalidate || eff.deferred.is_some() || eff.title.is_some() {
                apply_effects(h, eff);
                return LRESULT(0);
            }
        }
        WM_QUERYENDSESSION => {
            // Refuse Windows shutdown while there are unsaved changes; the user closes
            // the window first and gets the save prompt there. Unknown state counts as dirty.
            let dirty = with_state(|st| st.dirty).unwrap_or(true);
            return LRESULT(if logic::blocks_session_end(dirty) { 0 } else { 1 });
        }
        WM_CLOSE => {
            if !confirm_discard(h) {
                return LRESULT(0);
            }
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
    MSG_SETTINGS.store(settings_msg(), Ordering::Relaxed);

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
    let title_w = to_wide_z("Untitled - Paint");
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (1080.0 * scale).round() as i32,
            (720.0 * scale).round() as i32,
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

    let mut img = Img::blank(960, 560, 0xFFFF_FFFF);
    let mut path = None;
    let mut status = String::new();
    if let Some(arg) = std::env::args().skip(1).find(|a| !a.starts_with('-')) {
        let p = PathBuf::from(&arg);
        match img::load_picture(&p) {
            Err(img::LoadError::TooLarge(w, h)) => status = format!("{} is too large ({w} x {h})", p.display()),
            Err(_) => status = format!("{} can't be opened", p.display()),
            Ok(loaded) => {
            img = loaded;
            status = format!("Opened {}", p.display());
            path = Some(p);
            }
        }
    }

    let init_title = path
        .as_ref()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .map(|n| format!("{n} - Paint"));
    if let Some(t) = init_title {
        let tw = to_wide_z(&t);
        unsafe { let _ = SetWindowTextW(hwnd, pcw(&tw)); }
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
            dirty: false,
            undo: Vec::new(),
            redo: Vec::new(),
            tool: Tool::Brush,
            brush_kind: BrushKind::Round,
            shape_fill: ShapeFill::Outline,
            fg: PALETTE[0],
            bg: 0xFFFF_FFFF,
            active_slot: 1,
            custom_colors: [0xFFFF_FFFF; 6],
            custom_next: 0,
            size_idx: 2,
            zoom: 1.0,
            scroll_x: 0.0,
            scroll_y: 0.0,
            gridlines: false,
            drawing: false,
            draw_right_btn: false,
            start_pt: (0, 0),
            last_pt: (0, 0),
            preview_base: Vec::new(),
            seed: 0x9E37_79B9_7F4A_7C15,
            sel: None,
            floating: None,
            sel_drag_off: None,
            sel_creating: false,
            panning: false,
            pan_last_dip: (0.0, 0.0),
            resize_edge: None,
            resize_target: None,
            cursor_xy: None,
            status,
            hover: None,
            hits: Vec::new(),
            tracking: false,
        }));
    });

    if !restore_window(hwnd, "PaintWindow") {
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

/// Convert, resize and turn a picture without opening the app. A missing side keeps the shape. Returns the size.
pub fn export(from: &std::path::Path, to: &std::path::Path, w: Option<i32>, h: Option<i32>, turns: i32) -> Result<(i32, i32), String> {
    let mut img = img::load_wic(from).ok_or_else(|| format!("{} is not a picture Windows can read", from.display()))?;
    for _ in 0..turns.rem_euclid(4) {
        img.rotate90_cw();
    }
    let scale = |a: i32, b: i32, n: i32| ((a as f64 * n as f64 / b.max(1) as f64).round() as i32).max(1);
    let (nw, nh) = match (w, h) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, scale(img.h, img.w, w)),
        (None, Some(h)) => (scale(img.w, img.h, h), h),
        (None, None) => (img.w, img.h),
    };
    if !logic::size_ok(nw as i64, nh as i64) {
        return Err("The size must be 1 to 32000 pixels a side and at most 100 million in all".to_string());
    }
    if (nw, nh) != (img.w, img.h) {
        img = img::resize_img_bilinear(&img, nw, nh);
    }
    if img::save_image(to, &img) { Ok((img.w, img.h)) } else { Err(format!("{} could not be written", to.display())) }
}

/// Size of a picture as Windows reads it.
pub fn picture_size(p: &std::path::Path) -> Option<(u32, u32)> {
    img::load_wic(p).map(|i| (i.w as u32, i.h as u32))
}
