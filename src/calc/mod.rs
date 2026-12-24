//! AetherRS Calculator (`aethercalc.exe`).
//! Win11 Mica Calculator with Hamburger NavigationView drawer supporting:
//! Standard, Scientific, Graphing, Programmer, Date Calculation, and all 13 Windows Converters,
//! plus Copy/Paste (Ctrl+C/V + toolbar + context menu) and clickable inline-editable readout.

pub mod engine;
pub mod keys;

use std::cell::RefCell;
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, EndPaint, InvalidateRect, HDC, PAINTSTRUCT,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK,
    VK_CONTROL, VK_DELETE, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN, VK_RIGHT,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::aether_settings::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, restore_window, save_window, settings_msg, want_dark};
use crate::wide::{pcw, to_wide_z};
use engine::{eval_graph_expr, CalcEngine, ConvKind, Mode, Op, Radix, SimpleDate};

const CLASS: &str = "AetherRSCalc";
const TIMER_TOAST: usize = 7;

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let (r, g, b) = crate::app_frame::adaptive_accent(want_dark());
    rgba(r, g, b, 1.0)
}

fn today_date() -> (i32, u32, u32) {
    let st = unsafe { GetLocalTime() };
    (st.wYear as i32, st.wMonth as u32, st.wDay as u32)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BtnAct {
    Digit(char),
    Dot,
    Neg,
    Op(Op),
    Eq,
    Clear,
    ClearEntry,
    Back,
    Unary(&'static str),
    Mem(&'static str),
    DegRad,
    SciSecond,
    SciFe,
    WordSizeCycle,
    Mode(Mode),
    ConvMode(ConvKind),
    Radix(Radix),
    ToggleNav,
    CloseNav,
    ToggleHist,
    ClearHist,
    HistItem(usize),
    CopyVal,
    PasteVal,
    ClickDisplay,
    ClickConvOut,
    ConvFromMenu,
    ConvToMenu,
    ConvSwap,
    // Date calc
    DateSubMode(bool),
    DateStep(u8, i32), // field id 0..8, delta
    DateAddOp(bool),
    DateToday(bool), // false=from, true=to
    DateCopyResult,
    // Graphing
    GraphSelect(usize),
    GraphToken(&'static str),
    GraphBack,
    GraphClear,
    GraphZoomIn,
    GraphZoomOut,
    GraphReset,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BtnStyle {
    Num,
    Func,
    Accent,
    Subtle,
}

struct AppState {
    hwnd: HWND,
    eng: CalcEngine,
    dark: bool,
    accent: Color,
    scale: f32,
    w: f32,
    h: f32,
    nav_open: bool,
    nav_scroll: f32,
    nav_max_scroll: f32,
    hist_open: bool,
    hover: Option<usize>,
    pressed: Option<usize>,
    hits: Vec<(Rect, BtnAct)>,
    display_rect: Rect,
    display_text_left: f32,
    display_text_w: f32,
    graph_rect: Rect,
    graph_hover: Option<(f32, f32)>,
    edit_caret: Option<usize>,
    edit_select_all: bool,
    toast: Option<(String, Instant)>,
    tracking: bool,
    msg_settings: u32,
}

thread_local! {
    static STATE: RefCell<Option<Box<AppState>>> = const { RefCell::new(None) };
}

fn copy_text_to_clipboard(hwnd: HWND, text: &str) {
    if text.is_empty() {
        return;
    }
    let w = to_wide_z(text);
    let bytes = w.len() * 2;
    unsafe {
        if OpenClipboard(Some(hwnd)).is_ok() {
            let _ = EmptyClipboard();
            if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes) {
                let ptr = GlobalLock(hmem);
                let mut ok = false;
                if !ptr.is_null() {
                    std::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, ptr as *mut u8, bytes);
                    let _ = GlobalUnlock(hmem);
                    ok = SetClipboardData(13 /* CF_UNICODETEXT */, Some(HANDLE(hmem.0))).is_ok();
                }
                if !ok {
                    let _ = windows::Win32::Foundation::GlobalFree(Some(hmem));
                }
            }
            let _ = CloseClipboard();
        }
    }
}

fn read_text_from_clipboard(hwnd: HWND) -> Option<String> {
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return None;
        }
        let mut out = None;
        if let Ok(h) = GetClipboardData(13 /* CF_UNICODETEXT */) {
            let hmem = windows::Win32::Foundation::HGLOBAL(h.0);
            let ptr = GlobalLock(hmem) as *const u16;
            if !ptr.is_null() {
                let mut len = 0usize;
                while len < 1024 && *ptr.add(len) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                out = Some(String::from_utf16_lossy(slice));
                let _ = GlobalUnlock(hmem);
            }
        }
        let _ = CloseClipboard();
        out
    }
}

/// Map a character offset inside comma-formatted `fmt` back to byte offset inside raw `raw`.
fn formatted_pos_to_raw(raw: &str, fmt: &str, fmt_char_idx: usize) -> usize {
    let mut raw_idx = 0usize;
    for (ci, ch) in fmt.chars().enumerate() {
        if ci >= fmt_char_idx {
            break;
        }
        if ch == ',' {
            continue;
        }
        if raw_idx < raw.len() {
            raw_idx += 1;
        }
    }
    raw_idx.min(raw.len())
}

/// Map a byte offset inside raw `raw` to char offset inside comma-formatted `fmt`.
fn raw_pos_to_formatted(fmt: &str, raw_pos: usize) -> usize {
    let mut seen = 0usize;
    for (ci, ch) in fmt.chars().enumerate() {
        if seen == raw_pos {
            return ci;
        }
        if ch != ',' {
            seen += 1;
        }
    }
    fmt.chars().count()
}

impl AppState {
    fn show_toast(&mut self, msg: &str) {
        self.toast = Some((msg.to_string(), Instant::now()));
        unsafe {
            let _ = SetTimer(Some(self.hwnd), TIMER_TOAST, 1300, None);
        }
    }

    fn clear_edit(&mut self) {
        self.edit_caret = None;
        self.edit_select_all = false;
    }

    fn editable_display_mode(&self) -> bool {
        matches!(self.eng.mode, Mode::Standard | Mode::Scientific | Mode::Converter)
            && self.eng.error.is_none()
            && !(self.eng.mode == Mode::Scientific && self.eng.sci_fe)
    }

    fn edit_insert_char(&mut self, ch: char) -> bool {
        let Some(pos) = self.edit_caret else { return false };
        if !self.editable_display_mode() {
            self.clear_edit();
            return false;
        }
        if self.edit_select_all {
            self.edit_select_all = false;
            match ch {
                '0'..='9' => {
                    self.eng.set_display_raw(ch.to_string());
                    self.edit_caret = Some(1);
                    return true;
                }
                '.' => {
                    self.eng.set_display_raw("0.".into());
                    self.edit_caret = Some(2);
                    return true;
                }
                '-' => {
                    self.eng.set_display_raw("-0".into());
                    self.edit_caret = Some(1);
                    return true;
                }
                _ => return false,
            }
        }
        let mut s = self.eng.display.clone();
        let p = pos.min(s.len());
        match ch {
            '0'..='9' => {
                if s == "0" && p == 1 {
                    s = ch.to_string();
                    self.eng.set_display_raw(s);
                    self.edit_caret = Some(1);
                } else if s.len() < 18 {
                    s.insert(p, ch);
                    self.eng.set_display_raw(s);
                    self.edit_caret = Some(p + 1);
                }
                true
            }
            '.' => {
                if !s.contains('.') {
                    s.insert(p, '.');
                    self.eng.set_display_raw(s);
                    self.edit_caret = Some(p + 1);
                }
                true
            }
            _ => false,
        }
    }

    fn edit_backspace(&mut self) -> bool {
        let Some(pos) = self.edit_caret else { return false };
        if self.edit_select_all {
            self.eng.clear_entry();
            self.edit_select_all = false;
            self.edit_caret = Some(1);
            return true;
        }
        if pos == 0 {
            return true;
        }
        let mut s = self.eng.display.clone();
        let p = pos.min(s.len());
        if p > 0 {
            s.remove(p - 1);
            let new_pos = p - 1;
            self.eng.set_display_raw(s);
            self.edit_caret = Some(new_pos.min(self.eng.display.len()));
        }
        true
    }

    fn edit_delete(&mut self) -> bool {
        let Some(pos) = self.edit_caret else { return false };
        if self.edit_select_all {
            self.eng.clear_entry();
            self.edit_select_all = false;
            self.edit_caret = Some(1);
            return true;
        }
        let mut s = self.eng.display.clone();
        if pos < s.len() {
            s.remove(pos);
            self.eng.set_display_raw(s);
            self.edit_caret = Some(pos.min(self.eng.display.len()));
        }
        true
    }

    fn paint(&mut self, hdc: HDC) {
        let pw = (self.w * self.scale).round().max(1.0) as i32;
        let ph = (self.h * self.scale).round().max(1.0) as i32;
        Canvas::with_cached(pw, ph, self.scale, |c| {
            self.paint_inner(c);
            c.blit_with(hdc, &self.hits);
        });
    }

    fn paint_inner(&mut self, c: &Canvas) {
        c.set_mica(true);
        c.backdrop(self.dark);
        let mut hits: Vec<(Rect, BtnAct)> = Vec::new();
        self.display_rect = Rect::default();
        self.graph_rect = Rect::default();

        let dark = self.dark;
        let text = if dark { rgba(246, 246, 250, 1.0) } else { rgba(22, 22, 26, 1.0) };
        let sub = if dark { rgba(168, 174, 186, 1.0) } else { rgba(94, 98, 110, 1.0) };
        let border = if dark { rgba(255, 255, 255, 0.08) } else { rgba(0, 0, 0, 0.09) };
        let num_bg = if dark { rgba(58, 58, 65, 0.88) } else { rgba(255, 255, 255, 0.94) };
        let num_hov = if dark { rgba(72, 72, 80, 0.95) } else { rgba(244, 245, 249, 0.99) };
        let num_prs = if dark { crate::aether_settings::canvas::tint(true, 0.09) } else { rgba(232, 234, 240, 0.99) };
        let fn_bg = if dark { rgba(255, 255, 255, 0.055) } else { rgba(245, 246, 250, 0.88) };
        let fn_hov = if dark { rgba(62, 62, 70, 0.92) } else { rgba(235, 236, 243, 0.97) };
        let fn_prs = if dark { crate::aether_settings::canvas::tint(true, 0.09) } else { rgba(224, 226, 234, 0.98) };
        let card_bg = if dark { rgba(255, 255, 255, 0.055) } else { rgba(252, 252, 255, 0.90) };

        let f_title = Font::new("Segoe UI Variable Display", 17.5, 600, false, self.scale);
        let f_mode = Font::new("Segoe UI Variable Text", 12.0, 600, true, self.scale);
        let f_mode_l = Font::new("Segoe UI Variable Text", 12.5, 500, false, self.scale);
        let f_sec = Font::new("Segoe UI Variable Text", 11.0, 600, false, self.scale);
        let f_expr = Font::new("Segoe UI Variable Text", 13.0, 400, false, self.scale);
        let f_big = Font::new("Segoe UI Variable Display", 38.0, 600, false, self.scale);
        let f_med = Font::new("Segoe UI Variable Display", 25.0, 600, false, self.scale);
        let f_key = Font::new("Segoe UI Variable Text", 15.0, 500, true, self.scale);
        let f_fn = Font::new("Segoe UI Variable Text", 13.0, 400, true, self.scale);
        // Labels of the large keypad grow with the window, like Windows Calculator.
        let key_size = (self.h / 34.0).min(self.w / 20.0).clamp(15.0, 24.0);
        let f_key_l = Font::new("Segoe UI Variable Text", key_size, 500, true, self.scale);
        let f_fn_l = Font::new("Segoe UI Variable Text", (key_size - 3.0).max(13.0), 400, true, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);
        let f_ico = Font::new("Segoe Fluent Icons", 14.0, 400, true, self.scale);

        let supports_hist = matches!(self.eng.mode, Mode::Standard | Mode::Scientific | Mode::Programmer);
        let show_side_hist = supports_hist && self.w >= 580.0;
        let calc_w = if show_side_hist { self.w - 224.0 } else { self.w };
        let pad = 10.0;

        // Top Windows 11 header bar: [☰] Mode Title    [Copy] [Paste] [History]
        let hb = Rect { left: pad, top: 8.0, right: pad + 34.0, bottom: 38.0 };
        let hb_idx = hits.len();
        if self.hover == Some(hb_idx) || self.nav_open {
            c.fill(hb, 6.0, fn_hov);
        }
        c.text("\u{E700}", &f_ico, hb, text);
        hits.push((hb, BtnAct::ToggleNav));

        let mut right_edge = calc_w - pad;
        if supports_hist && !show_side_hist {
            let hr = Rect { left: right_edge - 32.0, top: 8.0, right: right_edge, bottom: 38.0 };
            let hi = hits.len();
            if self.hist_open || self.hover == Some(hi) {
                c.fill(hr, 6.0, fn_hov);
            }
            c.text("\u{E81C}", &f_ico, hr, text);
            hits.push((hr, BtnAct::ToggleHist));
            right_edge -= 36.0;
        }
        // Paste button
        if self.eng.mode != Mode::DateCalc {
            let pr = Rect { left: right_edge - 32.0, top: 8.0, right: right_edge, bottom: 38.0 };
            let pi = hits.len();
            if self.hover == Some(pi) {
                c.fill(pr, 6.0, fn_hov);
            }
            c.text("\u{E77F}", &f_ico, pr, text);
            hits.push((pr, BtnAct::PasteVal));
            right_edge -= 36.0;
        }
        // Copy button
        let cr = Rect { left: right_edge - 32.0, top: 8.0, right: right_edge, bottom: 38.0 };
        let ci = hits.len();
        if self.hover == Some(ci) {
            c.fill(cr, 6.0, fn_hov);
        }
        c.text("\u{E8C8}", &f_ico, cr, text);
        hits.push((cr, BtnAct::CopyVal));
        right_edge -= 38.0;

        // Title
        c.text(
            self.eng.title(),
            &f_title,
            Rect { left: hb.right + 8.0, top: 8.0, right: right_edge.max(hb.right + 60.0), bottom: 38.0 },
            text,
        );

        // Toast pill if recent
        if let Some((msg, t0)) = &self.toast {
            if t0.elapsed() < Duration::from_millis(1400) {
                let tw = c.text_w(msg, &f_sub) + 18.0;
                let tr = Rect {
                    left: (right_edge - tw).max(hb.right + 40.0),
                    top: 12.0,
                    right: right_edge,
                    bottom: 34.0,
                };
                c.fill(tr, 11.0, self.accent);
                c.text(msg, &f_mode, tr, rgba(255, 255, 255, 1.0));
            }
        }

        // Helper to draw one button
        let hover = self.hover;
        let pressed = self.pressed;
        let accent = self.accent;
        let draw_btn = |hits: &mut Vec<(Rect, BtnAct)>, r: Rect, lbl: &str, style: BtnStyle, act: BtnAct, enabled: bool| {
            let idx = hits.len();
            let hov = enabled && hover == Some(idx);
            let prs = enabled && pressed == Some(idx);
            let bg = match style {
                BtnStyle::Num => if prs { num_prs } else if hov { num_hov } else { num_bg },
                BtnStyle::Func => if prs { fn_prs } else if hov { fn_hov } else { fn_bg },
                BtnStyle::Accent => if prs {
                    rgba(
                        (accent.r * 255.0 * 0.85) as u8,
                        (accent.g * 255.0 * 0.85) as u8,
                        (accent.b * 255.0 * 0.85) as u8,
                        1.0,
                    )
                } else if hov {
                    rgba(
                        (accent.r * 255.0 + 18.0).min(255.0) as u8,
                        (accent.g * 255.0 + 18.0).min(255.0) as u8,
                        (accent.b * 255.0 + 18.0).min(255.0) as u8,
                        1.0,
                    )
                } else {
                    accent
                },
                BtnStyle::Subtle => if prs { fn_prs } else if hov { fn_hov } else { rgba(0, 0, 0, 0.0) },
            };
            if bg.a > 0.0 {
                c.fill(r, 6.0, bg);
            }
            if matches!(style, BtnStyle::Num | BtnStyle::Func) {
                c.stroke(r, 6.0, border, 1.0);
            }
            let fg = if !enabled {
                rgba((sub.r * 255.0) as u8, (sub.g * 255.0) as u8, (sub.b * 255.0) as u8, 0.45)
            } else if style == BtnStyle::Accent {
                rgba(255, 255, 255, 1.0)
            } else {
                text
            };
            let big = r.bottom - r.top >= 40.0 && r.right - r.left >= 44.0 && lbl.chars().count() <= 4;
            let font = match (matches!(style, BtnStyle::Num | BtnStyle::Accent), big) {
                (true, true) => &f_key_l,
                (true, false) => &f_key,
                (false, true) => &f_fn_l,
                (false, false) => &f_fn,
            };
            c.text(lbl, font, r, fg);
            if enabled {
                hits.push((r, act));
            }
        };

        // Main mode surface
        match self.eng.mode {
            Mode::Converter => {
                let units = self.eng.conv_kind.units();
                let fu = units[self.eng.conv_from.min(units.len() - 1)].0;
                let tu = units[self.eng.conv_to.min(units.len() - 1)].0;
                let in_s = engine::fmt_with_commas(&self.eng.display);
                let out_s = engine::fmt_with_commas(&engine::fmt_num(self.eng.convert_result()));

                // Clickable editable input readout
                let in_rect = Rect { left: pad, top: 46.0, right: calc_w - pad, bottom: 92.0 };
                let in_idx = hits.len();
                if self.edit_caret.is_some() {
                    c.fill(in_rect, 6.0, card_bg);
                    c.stroke(in_rect, 6.0, self.accent, 1.5);
                } else if self.hover == Some(in_idx) {
                    c.fill(in_rect, 6.0, fn_bg);
                }
                let in_font = if in_s.len() > 14 { &f_key } else { &f_med };
                let in_tw = c.text_w(&in_s, in_font);
                let in_tl = in_rect.left + 8.0;
                if self.edit_select_all && self.edit_caret.is_some() {
                    c.fill(
                        Rect { left: in_tl - 2.0, top: in_rect.top + 7.0, right: (in_tl + in_tw + 2.0).min(in_rect.right - 6.0), bottom: in_rect.bottom - 7.0 },
                        4.0,
                        Color { r: self.accent.r, g: self.accent.g, b: self.accent.b, a: 0.30 },
                    );
                }
                c.text(&in_s, in_font, Rect { left: in_tl, top: in_rect.top, right: in_rect.right - 8.0, bottom: in_rect.bottom }, text);
                if let Some(pos) = self.edit_caret {
                    if !self.edit_select_all {
                        let fci = raw_pos_to_formatted(&in_s, pos);
                        let prefix: String = in_s.chars().take(fci).collect();
                        let cx = (in_tl + c.text_w(&prefix, in_font)).min(in_rect.right - 8.0);
                        c.fill(Rect { left: cx, top: in_rect.top + 8.0, right: cx + 2.0, bottom: in_rect.bottom - 8.0 }, 1.0, self.accent);
                    }
                }
                self.display_rect = in_rect;
                self.display_text_left = in_tl;
                self.display_text_w = in_tw;
                hits.push((in_rect, BtnAct::ClickDisplay));

                draw_btn(&mut hits, Rect { left: pad, top: 96.0, right: calc_w - pad - 74.0, bottom: 126.0 }, &format!("{fu}  \u{25BE}"), BtnStyle::Func, BtnAct::ConvFromMenu, true);
                draw_btn(&mut hits, Rect { left: calc_w - pad - 68.0, top: 96.0, right: calc_w - pad, bottom: 126.0 }, "Swap", BtnStyle::Func, BtnAct::ConvSwap, true);

                // Converted output (click to copy)
                let out_rect = Rect { left: pad, top: 138.0, right: calc_w - pad, bottom: 184.0 };
                let out_idx = hits.len();
                if self.hover == Some(out_idx) {
                    c.fill(out_rect, 6.0, fn_bg);
                }
                let out_font = if out_s.len() > 14 { &f_key } else { &f_med };
                c.text(&out_s, out_font, Rect { left: out_rect.left + 8.0, top: out_rect.top, right: out_rect.right - 8.0, bottom: out_rect.bottom }, self.accent);
                hits.push((out_rect, BtnAct::ClickConvOut));

                draw_btn(&mut hits, Rect { left: pad, top: 188.0, right: calc_w - pad, bottom: 218.0 }, &format!("{tu}  \u{25BE}"), BtnStyle::Func, BtnAct::ConvToMenu, true);

                if self.eng.conv_kind == ConvKind::Currency {
                    c.text("Offline reference rates (click result to copy)", &f_sub, Rect { left: pad + 4.0, top: 222.0, right: calc_w - pad, bottom: 238.0 }, sub);
                }

                // Numeric keypad
                let grid_top = if self.eng.conv_kind == ConvKind::Currency { 242.0 } else { 230.0 };
                let grid_h = (self.h - grid_top - pad).max(140.0);
                let rows: [[(&str, BtnStyle, BtnAct); 4]; 4] = [
                    [("7", BtnStyle::Num, BtnAct::Digit('7')), ("8", BtnStyle::Num, BtnAct::Digit('8')), ("9", BtnStyle::Num, BtnAct::Digit('9')), ("\u{232B}", BtnStyle::Func, BtnAct::Back)],
                    [("4", BtnStyle::Num, BtnAct::Digit('4')), ("5", BtnStyle::Num, BtnAct::Digit('5')), ("6", BtnStyle::Num, BtnAct::Digit('6')), ("CE", BtnStyle::Func, BtnAct::ClearEntry)],
                    [("1", BtnStyle::Num, BtnAct::Digit('1')), ("2", BtnStyle::Num, BtnAct::Digit('2')), ("3", BtnStyle::Num, BtnAct::Digit('3')), ("C", BtnStyle::Func, BtnAct::Clear)],
                    [("+/\u{2212}", BtnStyle::Num, BtnAct::Neg), ("0", BtnStyle::Num, BtnAct::Digit('0')), (".", BtnStyle::Num, BtnAct::Dot), ("Swap", BtnStyle::Accent, BtnAct::ConvSwap)],
                ];
                let bw = (calc_w - pad * 2.0 - 12.0) / 4.0;
                let bh = (grid_h - 12.0) / 4.0;
                for (ri, row) in rows.iter().enumerate() {
                    for (ci, &(lbl, st, act)) in row.iter().enumerate() {
                        let x = pad + ci as f32 * (bw + 4.0);
                        let y = grid_top + ri as f32 * (bh + 4.0);
                        draw_btn(&mut hits, Rect { left: x, top: y, right: x + bw, bottom: y + bh }, lbl, st, act, true);
                    }
                }
            }
            Mode::DateCalc => {
                // Sub-mode selector pills
                let half = (calc_w - pad * 2.0 - 6.0) * 0.5;
                draw_btn(
                    &mut hits,
                    Rect { left: pad, top: 48.0, right: pad + half, bottom: 78.0 },
                    "Days between dates",
                    if !self.eng.date_add_mode { BtnStyle::Accent } else { BtnStyle::Func },
                    BtnAct::DateSubMode(false),
                    true,
                );
                draw_btn(
                    &mut hits,
                    Rect { left: pad + half + 6.0, top: 48.0, right: calc_w - pad, bottom: 78.0 },
                    "Add or subtract days",
                    if self.eng.date_add_mode { BtnStyle::Accent } else { BtnStyle::Func },
                    BtnAct::DateSubMode(true),
                    true,
                );

                // Helper closure to paint a Date Card (Year / Month / Day steppers + Today)
                let mut draw_date_card = |y0: f32, title: &str, dt: SimpleDate, base_id: u8, is_to: bool| {
                    let card = Rect { left: pad, top: y0, right: calc_w - pad, bottom: y0 + 114.0 };
                    c.fill(card, 8.0, card_bg);
                    c.stroke(card, 8.0, border, 1.0);
                    c.text(title, &f_sec, Rect { left: card.left + 12.0, top: card.top + 8.0, right: card.left + 90.0, bottom: card.top + 26.0 }, sub);
                    c.text(&dt.fmt_short(), &f_mode_l, Rect { left: card.left + 70.0, top: card.top + 8.0, right: card.right - 74.0, bottom: card.top + 26.0 }, text);
                    draw_btn(
                        &mut hits,
                        Rect { left: card.right - 68.0, top: card.top + 6.0, right: card.right - 8.0, bottom: card.top + 28.0 },
                        "Today",
                        BtnStyle::Subtle,
                        BtnAct::DateToday(is_to),
                        true,
                    );
                    let cols = [("Year", dt.y.to_string(), base_id), ("Month", SimpleDate::month_name(dt.m)[..3].to_string(), base_id + 1), ("Day", dt.d.to_string(), base_id + 2)];
                    let cw = (card.right - card.left - 32.0) / 3.0;
                    for (i, (lbl, val, fid)) in cols.iter().enumerate() {
                        let cx = card.left + 10.0 + i as f32 * (cw + 6.0);
                        c.text(lbl, &f_sub, Rect { left: cx, top: card.top + 32.0, right: cx + cw, bottom: card.top + 48.0 }, sub);
                        draw_btn(&mut hits, Rect { left: cx, top: card.top + 52.0, right: cx + 28.0, bottom: card.top + 82.0 }, "\u{2212}", BtnStyle::Func, BtnAct::DateStep(*fid, -1), true);
                        c.text(val, &f_mode, Rect { left: cx + 28.0, top: card.top + 52.0, right: cx + cw - 28.0, bottom: card.top + 82.0 }, text);
                        draw_btn(&mut hits, Rect { left: cx + cw - 28.0, top: card.top + 52.0, right: cx + cw, bottom: card.top + 82.0 }, "+", BtnStyle::Func, BtnAct::DateStep(*fid, 1), true);
                        draw_btn(&mut hits, Rect { left: cx, top: card.top + 86.0, right: cx + cw * 0.5 - 2.0, bottom: card.top + 106.0 }, "\u{2212}10", BtnStyle::Subtle, BtnAct::DateStep(*fid, -10), true);
                        draw_btn(&mut hits, Rect { left: cx + cw * 0.5 + 2.0, top: card.top + 86.0, right: cx + cw, bottom: card.top + 106.0 }, "+10", BtnStyle::Subtle, BtnAct::DateStep(*fid, 10), true);
                    }
                };

                draw_date_card(90.0, "From", self.eng.date_from, 0, false);

                if !self.eng.date_add_mode {
                    draw_date_card(214.0, "To", self.eng.date_to, 3, true);
                    let (summary, days) = SimpleDate::diff_summary(self.eng.date_from, self.eng.date_to);
                    let res_card = Rect { left: pad, top: 342.0, right: calc_w - pad, bottom: (self.h - pad).max(450.0) };
                    let ridx = hits.len();
                    c.fill(res_card, 8.0, if self.hover == Some(ridx) { fn_hov } else { card_bg });
                    c.stroke(res_card, 8.0, border, 1.0);
                    c.text("Difference", &f_sec, Rect { left: res_card.left + 14.0, top: res_card.top + 12.0, right: res_card.right - 14.0, bottom: res_card.top + 30.0 }, sub);
                    let sum_font = if summary.len() > 26 { &f_key } else { &f_med };
                    c.text(&summary, sum_font, Rect { left: res_card.left + 14.0, top: res_card.top + 34.0, right: res_card.right - 14.0, bottom: res_card.top + 74.0 }, self.accent);
                    if days > 0 {
                        c.text(&format!("{days} {}", if days == 1 { "day" } else { "days" }), &f_expr, Rect { left: res_card.left + 14.0, top: res_card.top + 76.0, right: res_card.right - 14.0, bottom: res_card.top + 98.0 }, text);
                    }
                    c.text("Click to copy result", &f_sub, Rect { left: res_card.left + 14.0, top: res_card.bottom - 26.0, right: res_card.right - 14.0, bottom: res_card.bottom - 8.0 }, sub);
                    hits.push((res_card, BtnAct::DateCopyResult));
                } else {
                    // Add / Subtract radio pills
                    draw_btn(
                        &mut hits,
                        Rect { left: pad, top: 214.0, right: pad + half, bottom: 244.0 },
                        "Add",
                        if self.eng.date_add_op { BtnStyle::Accent } else { BtnStyle::Func },
                        BtnAct::DateAddOp(true),
                        true,
                    );
                    draw_btn(
                        &mut hits,
                        Rect { left: pad + half + 6.0, top: 214.0, right: calc_w - pad, bottom: 244.0 },
                        "Subtract",
                        if !self.eng.date_add_op { BtnStyle::Accent } else { BtnStyle::Func },
                        BtnAct::DateAddOp(false),
                        true,
                    );
                    // Delta steppers
                    let dcard = Rect { left: pad, top: 254.0, right: calc_w - pad, bottom: 344.0 };
                    c.fill(dcard, 8.0, card_bg);
                    c.stroke(dcard, 8.0, border, 1.0);
                    let cols = [("Years", self.eng.date_delta_y, 6u8), ("Months", self.eng.date_delta_m, 7u8), ("Days", self.eng.date_delta_d, 8u8)];
                    let cw = (dcard.right - dcard.left - 32.0) / 3.0;
                    for (i, (lbl, val, fid)) in cols.iter().enumerate() {
                        let cx = dcard.left + 10.0 + i as f32 * (cw + 6.0);
                        c.text(lbl, &f_sub, Rect { left: cx, top: dcard.top + 8.0, right: cx + cw, bottom: dcard.top + 26.0 }, sub);
                        draw_btn(&mut hits, Rect { left: cx, top: dcard.top + 28.0, right: cx + 28.0, bottom: dcard.top + 58.0 }, "\u{2212}", BtnStyle::Func, BtnAct::DateStep(*fid, -1), true);
                        c.text(&val.to_string(), &f_mode, Rect { left: cx + 28.0, top: dcard.top + 28.0, right: cx + cw - 28.0, bottom: dcard.top + 58.0 }, text);
                        draw_btn(&mut hits, Rect { left: cx + cw - 28.0, top: dcard.top + 28.0, right: cx + cw, bottom: dcard.top + 58.0 }, "+", BtnStyle::Func, BtnAct::DateStep(*fid, 1), true);
                        draw_btn(&mut hits, Rect { left: cx, top: dcard.top + 62.0, right: cx + cw * 0.5 - 2.0, bottom: dcard.top + 82.0 }, "\u{2212}10", BtnStyle::Subtle, BtnAct::DateStep(*fid, -10), true);
                        draw_btn(&mut hits, Rect { left: cx + cw * 0.5 + 2.0, top: dcard.top + 62.0, right: cx + cw, bottom: dcard.top + 82.0 }, "+10", BtnStyle::Subtle, BtnAct::DateStep(*fid, 10), true);
                    }
                    let res = self.eng.date_add_result();
                    let res_card = Rect { left: pad, top: 356.0, right: calc_w - pad, bottom: (self.h - pad).max(450.0) };
                    let ridx = hits.len();
                    c.fill(res_card, 8.0, if self.hover == Some(ridx) { fn_hov } else { card_bg });
                    c.stroke(res_card, 8.0, border, 1.0);
                    c.text("Date", &f_sec, Rect { left: res_card.left + 14.0, top: res_card.top + 12.0, right: res_card.right - 14.0, bottom: res_card.top + 30.0 }, sub);
                    c.text(&res.fmt_long(), &f_title, Rect { left: res_card.left + 14.0, top: res_card.top + 38.0, right: res_card.right - 14.0, bottom: res_card.top + 74.0 }, self.accent);
                    c.text("Click to copy date", &f_sub, Rect { left: res_card.left + 14.0, top: res_card.bottom - 26.0, right: res_card.right - 14.0, bottom: res_card.bottom - 8.0 }, sub);
                    hits.push((res_card, BtnAct::DateCopyResult));
                }
            }
            Mode::Graphing => {
                let plot_h = ((self.h - 300.0).max(150.0)).min(self.h * 0.48);
                let plot = Rect { left: pad, top: 46.0, right: calc_w - pad, bottom: 46.0 + plot_h };
                self.graph_rect = plot;
                c.fill(plot, 8.0, if dark { rgba(24, 24, 30, 0.92) } else { rgba(255, 255, 255, 0.96) });
                c.stroke(plot, 8.0, border, 1.0);

                // Grid & axes
                c.set_clip(Some(plot));
                let pw = (plot.right - plot.left).max(1.0);
                let ph = (plot.bottom - plot.top).max(1.0);
                let xmin = self.eng.graph_xmin;
                let xmax = self.eng.graph_xmax;
                let ymin = self.eng.graph_ymin;
                let ymax = self.eng.graph_ymax;
                let to_sx = |x: f64| plot.left + ((x - xmin) / (xmax - xmin)) as f32 * pw;
                let to_sy = |y: f64| plot.bottom - ((y - ymin) / (ymax - ymin)) as f32 * ph;

                let grid_col = if dark { rgba(255, 255, 255, 0.06) } else { rgba(0, 0, 0, 0.07) };
                let axis_col = if dark { rgba(255, 255, 255, 0.30) } else { rgba(0, 0, 0, 0.35) };
                let x_step = nice_step((xmax - xmin) / 6.0);
                let y_step = nice_step((ymax - ymin) / 5.0);
                let mut gx = (xmin / x_step).ceil() * x_step;
                while gx <= xmax {
                    let sx = to_sx(gx);
                    c.line(sx, plot.top, sx, plot.bottom, grid_col, 1.0);
                    gx += x_step;
                }
                let mut gy = (ymin / y_step).ceil() * y_step;
                while gy <= ymax {
                    let sy = to_sy(gy);
                    c.line(plot.left, sy, plot.right, sy, grid_col, 1.0);
                    gy += y_step;
                }
                if xmin <= 0.0 && xmax >= 0.0 {
                    let sx = to_sx(0.0);
                    c.line(sx, plot.top, sx, plot.bottom, axis_col, 1.4);
                }
                if ymin <= 0.0 && ymax >= 0.0 {
                    let sy = to_sy(0.0);
                    c.line(plot.left, sy, plot.right, sy, axis_col, 1.4);
                }

                // Plot up to 3 curves
                let curve_colors = [
                    self.accent,
                    rgba(52, 211, 153, 1.0),
                    rgba(251, 191, 36, 1.0),
                ];
                let samples = (pw.round() as usize).clamp(80, 600);
                for (ci, expr) in self.eng.graph_exprs.iter().enumerate() {
                    if expr.trim().is_empty() {
                        continue;
                    }
                    let col = curve_colors[ci];
                    let mut prev: Option<(f32, f32)> = None;
                    for i in 0..=samples {
                        let t = i as f64 / samples as f64;
                        let xv = xmin + t * (xmax - xmin);
                        if let Some(yv) = eval_graph_expr(expr, xv) {
                            let sx = to_sx(xv);
                            let sy = to_sy(yv);
                            if sy >= plot.top - ph && sy <= plot.bottom + ph {
                                if let Some((px, py)) = prev {
                                    if (sy - py).abs() < ph * 0.65 {
                                        let y0 = py.min(sy) - 0.9;
                                        let y1 = py.max(sy) + 0.9;
                                        c.fill(Rect { left: px.min(sx) - 0.8, top: y0, right: px.max(sx) + 0.8, bottom: y1 }, 0.8, col);
                                    }
                                }
                                prev = Some((sx, sy));
                            } else {
                                prev = None;
                            }
                        } else {
                            prev = None;
                        }
                    }
                }

                // Interactive hover trace
                if let Some((mx, my)) = self.graph_hover {
                    if mx >= plot.left && mx <= plot.right && my >= plot.top && my <= plot.bottom {
                        let xv = xmin + ((mx - plot.left) / pw) as f64 * (xmax - xmin);
                        if let Some(yv) = eval_graph_expr(&self.eng.graph_exprs[self.eng.graph_active], xv) {
                            let sy = to_sy(yv);
                            if sy >= plot.top && sy <= plot.bottom {
                                c.line(mx, plot.top, mx, plot.bottom, rgba(255, 255, 255, 0.16), 1.0);
                                c.circle(mx, sy, 4.0, curve_colors[self.eng.graph_active]);
                                let tag = format!("({:.2}, {:.2})", xv, yv);
                                let tw = c.text_w(&tag, &f_sub) + 12.0;
                                let tx = (mx + 8.0).min(plot.right - tw - 4.0);
                                let ty = (sy - 24.0).max(plot.top + 4.0);
                                let tr = Rect { left: tx, top: ty, right: tx + tw, bottom: ty + 20.0 };
                                c.fill(tr, 5.0, if dark { rgba(28, 28, 34, 0.92) } else { rgba(246, 246, 252, 0.95) });
                                c.stroke(tr, 5.0, border, 1.0);
                                c.text(&tag, &f_sub, Rect { left: tr.left + 6.0, top: tr.top, right: tr.right - 4.0, bottom: tr.bottom }, text);
                            }
                        }
                    }
                }
                c.set_clip(None);

                // Zoom controls overlaid top-right inside plot
                draw_btn(&mut hits, Rect { left: plot.right - 92.0, top: plot.top + 6.0, right: plot.right - 66.0, bottom: plot.top + 30.0 }, "+", BtnStyle::Func, BtnAct::GraphZoomIn, true);
                draw_btn(&mut hits, Rect { left: plot.right - 62.0, top: plot.top + 6.0, right: plot.right - 36.0, bottom: plot.top + 30.0 }, "\u{2212}", BtnStyle::Func, BtnAct::GraphZoomOut, true);
                draw_btn(&mut hits, Rect { left: plot.right - 32.0, top: plot.top + 6.0, right: plot.right - 6.0, bottom: plot.top + 30.0 }, "\u{21BA}", BtnStyle::Func, BtnAct::GraphReset, true);

                // 3 Function expression rows
                let mut ey = plot.bottom + 8.0;
                for i in 0..3 {
                    let row = Rect { left: pad, top: ey, right: calc_w - pad, bottom: ey + 28.0 };
                    let active = self.eng.graph_active == i;
                    c.fill(row, 6.0, if active { num_bg } else { card_bg });
                    c.stroke(row, 6.0, if active { curve_colors[i] } else { border }, if active { 1.5 } else { 1.0 });
                    c.fill(Rect { left: row.left + 6.0, top: row.top + 6.0, right: row.left + 10.0, bottom: row.bottom - 6.0 }, 2.0, curve_colors[i]);
                    let lbl = format!("f{}(x) =", i + 1);
                    c.text(&lbl, &f_sub, Rect { left: row.left + 16.0, top: row.top, right: row.left + 64.0, bottom: row.bottom }, sub);
                    let val = if self.eng.graph_exprs[i].is_empty() {
                        if active { "Type expression..." } else { "" }
                    } else {
                        &self.eng.graph_exprs[i]
                    };
                    let expr = &self.eng.graph_exprs[i];
                    if active {
                        let (at, sel) = crate::text_edit::view("graph", expr);
                        let x_of = |at: usize| (row.left + 66.0 + if at == 0 { 0.0 } else { c.text_w(&expr[..at], &f_mode_l) }).min(row.right - 8.0);
                        if !sel.is_empty() {
                            let r = Rect { left: x_of(sel.start), top: row.top + 4.0, right: x_of(sel.end), bottom: row.bottom - 4.0 };
                            c.fill(r, 3.0, Color { a: 0.35, ..curve_colors[i] });
                        } else if !expr.is_empty() {
                            c.line(x_of(at) + 0.5, row.top + 6.0, x_of(at) + 0.5, row.bottom - 6.0, text, 1.0);
                        }
                    }
                    c.text(val, &f_mode_l, Rect { left: row.left + 66.0, top: row.top, right: row.right - 8.0, bottom: row.bottom }, if self.eng.graph_exprs[i].is_empty() { sub } else { text });
                    hits.push((row, BtnAct::GraphSelect(i)));
                    ey += 32.0;
                }

                // Compact graphing keypad
                let grid_top = ey + 2.0;
                let grid_h = (self.h - grid_top - pad).max(110.0);
                let rows: [[(&str, BtnStyle, BtnAct); 5]; 5] = [
                    [("x", BtnStyle::Accent, BtnAct::GraphToken("x")), ("(", BtnStyle::Func, BtnAct::GraphToken("(")), (")", BtnStyle::Func, BtnAct::GraphToken(")")), ("^", BtnStyle::Func, BtnAct::GraphToken("^")), ("\u{232B}", BtnStyle::Func, BtnAct::GraphBack)],
                    [("sin", BtnStyle::Func, BtnAct::GraphToken("sin(")), ("cos", BtnStyle::Func, BtnAct::GraphToken("cos(")), ("tan", BtnStyle::Func, BtnAct::GraphToken("tan(")), ("sqrt", BtnStyle::Func, BtnAct::GraphToken("sqrt(")), ("C", BtnStyle::Func, BtnAct::GraphClear)],
                    [("7", BtnStyle::Num, BtnAct::GraphToken("7")), ("8", BtnStyle::Num, BtnAct::GraphToken("8")), ("9", BtnStyle::Num, BtnAct::GraphToken("9")), ("/", BtnStyle::Func, BtnAct::GraphToken("/")), ("*", BtnStyle::Func, BtnAct::GraphToken("*"))],
                    [("4", BtnStyle::Num, BtnAct::GraphToken("4")), ("5", BtnStyle::Num, BtnAct::GraphToken("5")), ("6", BtnStyle::Num, BtnAct::GraphToken("6")), ("-", BtnStyle::Func, BtnAct::GraphToken("-")), ("+", BtnStyle::Func, BtnAct::GraphToken("+"))],
                    [("1", BtnStyle::Num, BtnAct::GraphToken("1")), ("2", BtnStyle::Num, BtnAct::GraphToken("2")), ("3", BtnStyle::Num, BtnAct::GraphToken("3")), ("0", BtnStyle::Num, BtnAct::GraphToken("0")), (".", BtnStyle::Num, BtnAct::GraphToken("."))],
                ];
                let bw = (calc_w - pad * 2.0 - 16.0) / 5.0;
                let bh = (grid_h - 16.0) / 5.0;
                for (ri, row) in rows.iter().enumerate() {
                    for (ci, &(lbl, st, act)) in row.iter().enumerate() {
                        let x = pad + ci as f32 * (bw + 4.0);
                        let y = grid_top + ri as f32 * (bh + 4.0);
                        draw_btn(&mut hits, Rect { left: x, top: y, right: x + bw, bottom: y + bh }, lbl, st, act, true);
                    }
                }
            }
            Mode::Standard | Mode::Scientific | Mode::Programmer => {
                // Expression + clickable/editable main value readout
                let disp = self.eng.display_formatted();
                let ew = c.text_w(&self.eng.expr, &f_expr) + 6.0;
                c.text(&self.eng.expr, &f_expr, Rect { left: (calc_w - pad - ew).max(pad), top: 44.0, right: calc_w - pad, bottom: 64.0 }, sub);

                let disp_rect = Rect { left: pad, top: 66.0, right: calc_w - pad, bottom: 122.0 };
                let d_idx = hits.len();
                if self.edit_caret.is_some() {
                    c.fill(disp_rect, 6.0, card_bg);
                    c.stroke(disp_rect, 6.0, self.accent, 1.5);
                } else if self.hover == Some(d_idx) {
                    c.fill(disp_rect, 6.0, fn_bg);
                }
                let big_font = if disp.len() > 14 { &f_med } else { &f_big };
                let dw = c.text_w(&disp, big_font);
                let d_left = (disp_rect.right - 8.0 - dw).max(disp_rect.left + 8.0);
                if self.edit_select_all && self.edit_caret.is_some() {
                    c.fill(
                        Rect { left: d_left - 3.0, top: disp_rect.top + 8.0, right: disp_rect.right - 5.0, bottom: disp_rect.bottom - 8.0 },
                        4.0,
                        Color { r: self.accent.r, g: self.accent.g, b: self.accent.b, a: 0.30 },
                    );
                }
                c.text(&disp, big_font, Rect { left: d_left, top: disp_rect.top, right: disp_rect.right - 6.0, bottom: disp_rect.bottom }, text);
                if let Some(pos) = self.edit_caret {
                    if !self.edit_select_all && self.editable_display_mode() {
                        let fci = raw_pos_to_formatted(&disp, pos);
                        let prefix: String = disp.chars().take(fci).collect();
                        let cx = (d_left + c.text_w(&prefix, big_font)).min(disp_rect.right - 6.0);
                        c.fill(Rect { left: cx, top: disp_rect.top + 10.0, right: cx + 2.0, bottom: disp_rect.bottom - 10.0 }, 1.0, self.accent);
                    }
                }
                self.display_rect = disp_rect;
                self.display_text_left = d_left;
                self.display_text_w = dw;
                hits.push((disp_rect, BtnAct::ClickDisplay));

                if self.eng.mode == Mode::Programmer {
                    // HEX / DEC / OCT / BIN rows + word-size toggle
                    let radices = [(Radix::Hex, "HEX"), (Radix::Dec, "DEC"), (Radix::Oct, "OCT"), (Radix::Bin, "BIN")];
                    for (i, (rad, tag)) in radices.iter().enumerate() {
                        let y = 126.0 + i as f32 * 23.0;
                        let r = Rect { left: pad, top: y, right: calc_w - pad, bottom: y + 21.0 };
                        let active = self.eng.radix == *rad;
                        let ridx = hits.len();
                        if self.hover == Some(ridx) {
                            c.fill(r, 4.0, fn_bg);
                        }
                        if active {
                            c.fill(Rect { left: r.left, top: r.top + 3.0, right: r.left + 3.0, bottom: r.bottom - 3.0 }, 1.5, self.accent);
                        }
                        c.text(tag, &f_mode, Rect { left: r.left + 8.0, top: r.top, right: r.left + 44.0, bottom: r.bottom }, if active { self.accent } else { sub });
                        let val_s = self.eng.fmt_radix(self.eng.prog_val, *rad);
                        c.text(&val_s, &f_sub, Rect { left: r.left + 50.0, top: r.top + 2.0, right: r.right - 6.0, bottom: r.bottom }, if active { text } else { sub });
                        hits.push((r, BtnAct::Radix(*rad)));
                    }
                    // Programmer quick bar: QWORD / NAND / NOR
                    let qbar_y = 222.0;
                    let qw = (calc_w - pad * 2.0 - 8.0) / 3.0;
                    draw_btn(&mut hits, Rect { left: pad, top: qbar_y, right: pad + qw, bottom: qbar_y + 24.0 }, self.eng.word_size.label(), BtnStyle::Subtle, BtnAct::WordSizeCycle, true);
                    draw_btn(&mut hits, Rect { left: pad + qw + 4.0, top: qbar_y, right: pad + qw * 2.0 + 4.0, bottom: qbar_y + 24.0 }, "NAND", BtnStyle::Subtle, BtnAct::Op(Op::BitNand), true);
                    draw_btn(&mut hits, Rect { left: pad + qw * 2.0 + 8.0, top: qbar_y, right: calc_w - pad, bottom: qbar_y + 24.0 }, "NOR", BtnStyle::Subtle, BtnAct::Op(Op::BitNor), true);

                    let grid_top = 250.0;
                    let grid_h = (self.h - grid_top - pad).max(150.0);
                    let rows: Vec<Vec<(&str, BtnStyle, BtnAct, bool)>> = vec![
                        vec![
                            ("A", BtnStyle::Num, BtnAct::Digit('A'), self.eng.radix == Radix::Hex),
                            ("<<", BtnStyle::Func, BtnAct::Op(Op::Shl), true),
                            (">>", BtnStyle::Func, BtnAct::Op(Op::Shr), true),
                            ("C", BtnStyle::Func, BtnAct::Clear, true),
                            ("\u{232B}", BtnStyle::Func, BtnAct::Back, true),
                        ],
                        vec![
                            ("B", BtnStyle::Num, BtnAct::Digit('B'), self.eng.radix == Radix::Hex),
                            ("AND", BtnStyle::Func, BtnAct::Op(Op::BitAnd), true),
                            ("OR", BtnStyle::Func, BtnAct::Op(Op::BitOr), true),
                            ("XOR", BtnStyle::Func, BtnAct::Op(Op::BitXor), true),
                            ("\u{00F7}", BtnStyle::Func, BtnAct::Op(Op::Div), true),
                        ],
                        vec![
                            ("C", BtnStyle::Num, BtnAct::Digit('C'), self.eng.radix == Radix::Hex),
                            ("7", BtnStyle::Num, BtnAct::Digit('7'), self.eng.radix as u32 > 7),
                            ("8", BtnStyle::Num, BtnAct::Digit('8'), self.eng.radix as u32 > 8),
                            ("9", BtnStyle::Num, BtnAct::Digit('9'), self.eng.radix as u32 > 9),
                            ("\u{00D7}", BtnStyle::Func, BtnAct::Op(Op::Mul), true),
                        ],
                        vec![
                            ("D", BtnStyle::Num, BtnAct::Digit('D'), self.eng.radix == Radix::Hex),
                            ("4", BtnStyle::Num, BtnAct::Digit('4'), self.eng.radix as u32 > 4),
                            ("5", BtnStyle::Num, BtnAct::Digit('5'), self.eng.radix as u32 > 5),
                            ("6", BtnStyle::Num, BtnAct::Digit('6'), self.eng.radix as u32 > 6),
                            ("\u{2212}", BtnStyle::Func, BtnAct::Op(Op::Sub), true),
                        ],
                        vec![
                            ("E", BtnStyle::Num, BtnAct::Digit('E'), self.eng.radix == Radix::Hex),
                            ("1", BtnStyle::Num, BtnAct::Digit('1'), true),
                            ("2", BtnStyle::Num, BtnAct::Digit('2'), self.eng.radix as u32 > 2),
                            ("3", BtnStyle::Num, BtnAct::Digit('3'), self.eng.radix as u32 > 3),
                            ("+", BtnStyle::Func, BtnAct::Op(Op::Add), true),
                        ],
                        vec![
                            ("F", BtnStyle::Num, BtnAct::Digit('F'), self.eng.radix == Radix::Hex),
                            ("NOT", BtnStyle::Func, BtnAct::Unary("not"), true),
                            ("0", BtnStyle::Num, BtnAct::Digit('0'), true),
                            ("+/\u{2212}", BtnStyle::Num, BtnAct::Neg, true),
                            ("=", BtnStyle::Accent, BtnAct::Eq, true),
                        ],
                    ];
                    let bw = (calc_w - pad * 2.0 - 16.0) / 5.0;
                    let bh = (grid_h - 20.0) / 6.0;
                    for (ri, row) in rows.iter().enumerate() {
                        for (ci, &(lbl, st, act, en)) in row.iter().enumerate() {
                            let x = pad + ci as f32 * (bw + 4.0);
                            let y = grid_top + ri as f32 * (bh + 4.0);
                            draw_btn(&mut hits, Rect { left: x, top: y, right: x + bw, bottom: y + bh }, lbl, st, act, en);
                        }
                    }
                } else {
                    // Memory row
                    let mem_y = 128.0;
                    let mems = ["MC", "MR", "M+", "M-", "MS"];
                    let mem_w = (calc_w - pad * 2.0 - 16.0) / 5.0;
                    for (i, &m) in mems.iter().enumerate() {
                        let r = Rect { left: pad + i as f32 * (mem_w + 4.0), top: mem_y, right: pad + i as f32 * (mem_w + 4.0) + mem_w, bottom: mem_y + 26.0 };
                        let en = !matches!(m, "MC" | "MR") || self.eng.memory.is_some();
                        draw_btn(&mut hits, r, m, BtnStyle::Subtle, BtnAct::Mem(m), en);
                    }

                    let grid_top = 160.0;
                    let grid_h = (self.h - grid_top - pad).max(160.0);

                    if self.eng.mode == Mode::Scientific {
                        let deg_lbl = if self.eng.deg_mode { "DEG" } else { "RAD" };
                        let s2 = self.eng.sci_second;
                        let rows: Vec<Vec<(&str, BtnStyle, BtnAct)>> = vec![
                            vec![
                                (deg_lbl, BtnStyle::Func, BtnAct::DegRad),
                                ("F-E", if self.eng.sci_fe { BtnStyle::Accent } else { BtnStyle::Func }, BtnAct::SciFe),
                                (if s2 { "sin\u{207B}\u{00B9}" } else { "sin" }, BtnStyle::Func, BtnAct::Unary(if s2 { "asin" } else { "sin" })),
                                (if s2 { "cos\u{207B}\u{00B9}" } else { "cos" }, BtnStyle::Func, BtnAct::Unary(if s2 { "acos" } else { "cos" })),
                                (if s2 { "tan\u{207B}\u{00B9}" } else { "tan" }, BtnStyle::Func, BtnAct::Unary(if s2 { "atan" } else { "tan" })),
                            ],
                            vec![
                                ("2nd", if s2 { BtnStyle::Accent } else { BtnStyle::Func }, BtnAct::SciSecond),
                                ("\u{03C0}", BtnStyle::Func, BtnAct::Unary("pi")),
                                ("e", BtnStyle::Func, BtnAct::Unary("e")),
                                ("C", BtnStyle::Func, BtnAct::Clear),
                                ("\u{232B}", BtnStyle::Func, BtnAct::Back),
                            ],
                            vec![
                                (if s2 { "x\u{00B3}" } else { "x\u{00B2}" }, BtnStyle::Func, BtnAct::Unary(if s2 { "cube" } else { "sqr" })),
                                ("1/x", BtnStyle::Func, BtnAct::Unary("inv")),
                                ("|x|", BtnStyle::Func, BtnAct::Unary("abs")),
                                ("n!", BtnStyle::Func, BtnAct::Unary("fact")),
                                ("mod", BtnStyle::Func, BtnAct::Op(Op::Mod)),
                            ],
                            vec![
                                (if s2 { "\u{221B}x" } else { "\u{221A}x" }, BtnStyle::Func, BtnAct::Unary(if s2 { "cbrt" } else { "sqrt" })),
                                ("7", BtnStyle::Num, BtnAct::Digit('7')),
                                ("8", BtnStyle::Num, BtnAct::Digit('8')),
                                ("9", BtnStyle::Num, BtnAct::Digit('9')),
                                ("\u{00F7}", BtnStyle::Func, BtnAct::Op(Op::Div)),
                            ],
                            vec![
                                ("x\u{02B8}", BtnStyle::Func, BtnAct::Op(Op::Pow)),
                                ("4", BtnStyle::Num, BtnAct::Digit('4')),
                                ("5", BtnStyle::Num, BtnAct::Digit('5')),
                                ("6", BtnStyle::Num, BtnAct::Digit('6')),
                                ("\u{00D7}", BtnStyle::Func, BtnAct::Op(Op::Mul)),
                            ],
                            vec![
                                (if s2 { "2\u{02E3}" } else { "10\u{02E3}" }, BtnStyle::Func, BtnAct::Unary(if s2 { "pow2" } else { "pow10" })),
                                ("1", BtnStyle::Num, BtnAct::Digit('1')),
                                ("2", BtnStyle::Num, BtnAct::Digit('2')),
                                ("3", BtnStyle::Num, BtnAct::Digit('3')),
                                ("\u{2212}", BtnStyle::Func, BtnAct::Op(Op::Sub)),
                            ],
                            vec![
                                (if s2 { "log\u{2082}" } else { "log" }, BtnStyle::Func, BtnAct::Unary(if s2 { "log2" } else { "log" })),
                                (if s2 { "e\u{02E3}" } else { "ln" }, BtnStyle::Func, BtnAct::Unary(if s2 { "exp" } else { "ln" })),
                                ("+/\u{2212}", BtnStyle::Num, BtnAct::Neg),
                                ("0", BtnStyle::Num, BtnAct::Digit('0')),
                                ("+", BtnStyle::Func, BtnAct::Op(Op::Add)),
                            ],
                            vec![
                                ("%", BtnStyle::Func, BtnAct::Unary("pct")),
                                ("CE", BtnStyle::Func, BtnAct::ClearEntry),
                                (".", BtnStyle::Num, BtnAct::Dot),
                                ("=", BtnStyle::Accent, BtnAct::Eq),
                                ("=", BtnStyle::Accent, BtnAct::Eq),
                            ],
                        ];
                        let bw = (calc_w - pad * 2.0 - 16.0) / 5.0;
                        let bh = (grid_h - 28.0) / 8.0;
                        for (ri, row) in rows.iter().enumerate() {
                            let mut ci = 0;
                            while ci < row.len() {
                                let (lbl, st, act) = row[ci];
                                let span = if ri == 7 && ci == 3 { 2 } else { 1 };
                                let x = pad + ci as f32 * (bw + 4.0);
                                let y = grid_top + ri as f32 * (bh + 4.0);
                                let w = bw * span as f32 + 4.0 * (span - 1) as f32;
                                draw_btn(&mut hits, Rect { left: x, top: y, right: x + w, bottom: y + bh }, lbl, st, act, true);
                                ci += span;
                            }
                        }
                    } else {
                        let rows: [[(&str, BtnStyle, BtnAct); 4]; 6] = [
                            [("%", BtnStyle::Func, BtnAct::Unary("pct")), ("CE", BtnStyle::Func, BtnAct::ClearEntry), ("C", BtnStyle::Func, BtnAct::Clear), ("\u{232B}", BtnStyle::Func, BtnAct::Back)],
                            [("1/x", BtnStyle::Func, BtnAct::Unary("inv")), ("x\u{00B2}", BtnStyle::Func, BtnAct::Unary("sqr")), ("\u{221A}x", BtnStyle::Func, BtnAct::Unary("sqrt")), ("\u{00F7}", BtnStyle::Func, BtnAct::Op(Op::Div))],
                            [("7", BtnStyle::Num, BtnAct::Digit('7')), ("8", BtnStyle::Num, BtnAct::Digit('8')), ("9", BtnStyle::Num, BtnAct::Digit('9')), ("\u{00D7}", BtnStyle::Func, BtnAct::Op(Op::Mul))],
                            [("4", BtnStyle::Num, BtnAct::Digit('4')), ("5", BtnStyle::Num, BtnAct::Digit('5')), ("6", BtnStyle::Num, BtnAct::Digit('6')), ("\u{2212}", BtnStyle::Func, BtnAct::Op(Op::Sub))],
                            [("1", BtnStyle::Num, BtnAct::Digit('1')), ("2", BtnStyle::Num, BtnAct::Digit('2')), ("3", BtnStyle::Num, BtnAct::Digit('3')), ("+", BtnStyle::Func, BtnAct::Op(Op::Add))],
                            [("+/\u{2212}", BtnStyle::Num, BtnAct::Neg), ("0", BtnStyle::Num, BtnAct::Digit('0')), (".", BtnStyle::Num, BtnAct::Dot), ("=", BtnStyle::Accent, BtnAct::Eq)],
                        ];
                        let bw = (calc_w - pad * 2.0 - 12.0) / 4.0;
                        let bh = (grid_h - 20.0) / 6.0;
                        for (ri, row) in rows.iter().enumerate() {
                            for (ci, &(lbl, st, act)) in row.iter().enumerate() {
                                let x = pad + ci as f32 * (bw + 4.0);
                                let y = grid_top + ri as f32 * (bh + 4.0);
                                draw_btn(&mut hits, Rect { left: x, top: y, right: x + bw, bottom: y + bh }, lbl, st, act, true);
                            }
                        }
                    }
                }
            }
        }

        // History panel (side pane when wide, or bottom drawer when toggled)
        let hist_rect = if show_side_hist {
            Some(Rect { left: calc_w + 4.0, top: 8.0, right: self.w - 8.0, bottom: self.h - 8.0 })
        } else if supports_hist && self.hist_open {
            hits.retain(|(_, a)| matches!(a, BtnAct::ToggleHist | BtnAct::ToggleNav));
            Some(Rect { left: 8.0, top: 126.0, right: self.w - 8.0, bottom: self.h - 8.0 })
        } else {
            None
        };
        if let Some(hr) = hist_rect {
            c.fill(hr, 8.0, if dark { crate::aether_settings::canvas::tint(true, 0.09) } else { rgba(249, 249, 252, 0.96) });
            c.stroke(hr, 8.0, border, 1.0);
            c.text("History", &f_mode, Rect { left: hr.left + 12.0, top: hr.top + 10.0, right: hr.left + 90.0, bottom: hr.top + 30.0 }, text);
            if !self.eng.history.is_empty() {
                let clr = Rect { left: hr.right - 56.0, top: hr.top + 8.0, right: hr.right - 10.0, bottom: hr.top + 30.0 };
                draw_btn(&mut hits, clr, "Clear", BtnStyle::Subtle, BtnAct::ClearHist, true);
            }
            if self.eng.history.is_empty() {
                c.text("There's no history yet.", &f_sub, Rect { left: hr.left + 14.0, top: hr.top + 46.0, right: hr.right - 14.0, bottom: hr.top + 70.0 }, sub);
            } else {
                let mut hy = hr.top + 38.0;
                for (i, (e, r)) in self.eng.history.iter().enumerate() {
                    if hy + 46.0 > hr.bottom - 8.0 {
                        break;
                    }
                    let ir = Rect { left: hr.left + 8.0, top: hy, right: hr.right - 8.0, bottom: hy + 44.0 };
                    let idx = hits.len();
                    if self.hover == Some(idx) {
                        c.fill(ir, 5.0, fn_hov);
                    }
                    c.text(e, &f_sub, Rect { left: ir.left + 8.0, top: ir.top + 4.0, right: ir.right - 8.0, bottom: ir.top + 20.0 }, sub);
                    c.text(r, &f_fn, Rect { left: ir.left + 8.0, top: ir.top + 20.0, right: ir.right - 8.0, bottom: ir.bottom - 2.0 }, text);
                    hits.push((ir, BtnAct::HistItem(i)));
                    hy += 48.0;
                }
            }
        }

        // Windows 11 Hamburger NavigationView Flyout Drawer (rendered on top)
        if self.nav_open {
            hits.clear();
            let dw = 252.0f32.min(self.w - 36.0);
            // Scrim outside drawer closes it
            let scrim = Rect { left: dw, top: 0.0, right: self.w, bottom: self.h };
            c.fill(scrim, 0.0, rgba(0, 0, 0, if dark { 0.36 } else { 0.16 }));
            hits.push((scrim, BtnAct::CloseNav));

            let drawer = Rect { left: 0.0, top: 0.0, right: dw, bottom: self.h };
            c.fill(drawer, 0.0, if dark { crate::aether_settings::canvas::tint(true, 0.09) } else { rgba(247, 248, 252, 0.98) });
            c.line(dw - 1.0, 0.0, dw - 1.0, self.h, border, 1.0);

            // Close / hamburger button inside drawer header
            let dhb = Rect { left: pad, top: 8.0, right: pad + 34.0, bottom: 38.0 };
            let dhb_idx = hits.len();
            if self.hover == Some(dhb_idx) {
                c.fill(dhb, 6.0, fn_hov);
            }
            c.text("\u{E700}", &f_ico, dhb, text);
            hits.push((dhb, BtnAct::CloseNav));

            let list_rect = Rect { left: 0.0, top: 44.0, right: dw - 2.0, bottom: self.h - 6.0 };
            let list_h = (list_rect.bottom - list_rect.top).max(1.0);
            let total_items_h = 26.0 + Mode::all_calc().len() as f32 * 36.0 + 34.0 + ConvKind::all().len() as f32 * 36.0 + 16.0;
            self.nav_max_scroll = (total_items_h - list_h).max(0.0);
            self.nav_scroll = self.nav_scroll.clamp(0.0, self.nav_max_scroll);

            c.set_clip(Some(list_rect));
            let mut y = list_rect.top - self.nav_scroll;

            c.text("Calculator", &f_sec, Rect { left: 16.0, top: y, right: dw - 12.0, bottom: y + 22.0 }, sub);
            y += 24.0;
            for &m in Mode::all_calc() {
                let r = Rect { left: 8.0, top: y, right: dw - 10.0, bottom: y + 32.0 };
                let active = self.eng.mode == m;
                let idx = hits.len();
                let hov = self.hover == Some(idx);
                if active {
                    c.fill(r, 6.0, if dark { rgba(255, 255, 255, 0.08) } else { rgba(0, 0, 0, 0.06) });
                    c.fill(Rect { left: r.left + 2.0, top: r.top + 7.0, right: r.left + 5.0, bottom: r.bottom - 7.0 }, 1.5, self.accent);
                } else if hov {
                    c.fill(r, 6.0, fn_hov);
                }
                c.text(m.icon(), &f_ico, Rect { left: r.left + 10.0, top: r.top, right: r.left + 34.0, bottom: r.bottom }, if active { self.accent } else { text });
                c.text(m.label(), &f_mode_l, Rect { left: r.left + 38.0, top: r.top, right: r.right - 8.0, bottom: r.bottom }, text);
                if r.bottom > list_rect.top && r.top < list_rect.bottom {
                    hits.push((
                        Rect { left: r.left, top: r.top.max(list_rect.top), right: r.right, bottom: r.bottom.min(list_rect.bottom) },
                        BtnAct::Mode(m),
                    ));
                }
                y += 36.0;
            }

            c.line(14.0, y + 4.0, dw - 14.0, y + 4.0, border, 1.0);
            y += 12.0;
            c.text("Converter", &f_sec, Rect { left: 16.0, top: y, right: dw - 12.0, bottom: y + 22.0 }, sub);
            y += 24.0;
            for &k in ConvKind::all() {
                let r = Rect { left: 8.0, top: y, right: dw - 10.0, bottom: y + 32.0 };
                let active = self.eng.mode == Mode::Converter && self.eng.conv_kind == k;
                let idx = hits.len();
                let hov = self.hover == Some(idx);
                if active {
                    c.fill(r, 6.0, if dark { rgba(255, 255, 255, 0.08) } else { rgba(0, 0, 0, 0.06) });
                    c.fill(Rect { left: r.left + 2.0, top: r.top + 7.0, right: r.left + 5.0, bottom: r.bottom - 7.0 }, 1.5, self.accent);
                } else if hov {
                    c.fill(r, 6.0, fn_hov);
                }
                c.text(k.icon(), &f_ico, Rect { left: r.left + 10.0, top: r.top, right: r.left + 34.0, bottom: r.bottom }, if active { self.accent } else { text });
                c.text(k.label(), &f_mode_l, Rect { left: r.left + 38.0, top: r.top, right: r.right - 8.0, bottom: r.bottom }, text);
                if r.bottom > list_rect.top && r.top < list_rect.bottom {
                    hits.push((
                        Rect { left: r.left, top: r.top.max(list_rect.top), right: r.right, bottom: r.bottom.min(list_rect.bottom) },
                        BtnAct::ConvMode(k),
                    ));
                }
                y += 36.0;
            }
            c.set_clip(None);

            // Thin scrollbar thumb if drawer scrolls
            if self.nav_max_scroll > 0.0 {
                let frac = (list_h / total_items_h).clamp(0.12, 1.0);
                let th = (list_h * frac).max(24.0);
                let ty = list_rect.top + (self.nav_scroll / self.nav_max_scroll) * (list_h - th);
                c.fill(Rect { left: dw - 6.0, top: ty, right: dw - 2.5, bottom: ty + th }, 2.0, sub);
            }
        }

        self.hits = hits;
    }

    fn show_unit_menu(&mut self, is_to: bool) {
        let units = self.eng.conv_kind.units();
        let cur = if is_to { self.eng.conv_to } else { self.eng.conv_from };
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            for (i, &(name, _)) in units.iter().enumerate() {
                let w = to_wide_z(name);
                let flags = MF_STRING | if i == cur { MF_CHECKED } else { MENU_ITEM_FLAGS(0) };
                let _ = crate::lang::AppendMenuW(menu, flags, i + 1, pcw(&w));
            }
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let cmd = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                Some(0),
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
            if cmd.0 > 0 {
                let idx = (cmd.0 as usize - 1).min(units.len() - 1);
                if is_to {
                    self.eng.conv_to = idx;
                } else {
                    self.eng.conv_from = idx;
                }
            }
        }
    }

    fn show_display_context_menu(&mut self) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            let m_copy = to_wide_z("Copy\tCtrl+C");
            let m_paste = to_wide_z("Paste\tCtrl+V");
            let m_sel = to_wide_z("Select All\tCtrl+A");
            let m_clr = to_wide_z("Clear\tEsc");
            let _ = crate::lang::AppendMenuW(menu, MF_STRING, 1, pcw(&m_copy));
            if self.eng.mode != Mode::DateCalc {
                let _ = crate::lang::AppendMenuW(menu, MF_STRING, 2, pcw(&m_paste));
            }
            if self.editable_display_mode() {
                let _ = crate::lang::AppendMenuW(menu, MF_STRING, 3, pcw(&m_sel));
            }
            let _ = crate::lang::AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = crate::lang::AppendMenuW(menu, MF_STRING, 4, pcw(&m_clr));
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let cmd = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                Some(0),
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
            match cmd.0 {
                1 => {
                    let v = self.eng.copy_value();
                    copy_text_to_clipboard(self.hwnd, &v);
                    self.show_toast("Copied");
                }
                2 => {
                    if let Some(s) = read_text_from_clipboard(self.hwnd) {
                        if self.eng.paste_str(&s) {
                            self.clear_edit();
                            self.show_toast("Pasted");
                        }
                    }
                }
                3 => {
                    self.edit_caret = Some(self.eng.display.len());
                    self.edit_select_all = true;
                }
                4 => {
                    self.clear_edit();
                    self.eng.clear_all();
                }
                _ => {}
            }
        }
    }

    fn click_display_at(&mut self, dip_x: f32) {
        if !self.editable_display_mode() {
            let v = self.eng.copy_value();
            copy_text_to_clipboard(self.hwnd, &v);
            self.show_toast("Copied");
            return;
        }
        let fmt = if self.eng.mode == Mode::Converter {
            engine::fmt_with_commas(&self.eng.display)
        } else {
            self.eng.display_formatted()
        };
        let char_count = fmt.chars().count();
        let rel = (dip_x - self.display_text_left).clamp(0.0, self.display_text_w.max(1.0));
        let frac = if self.display_text_w > 1.0 { rel / self.display_text_w } else { 1.0 };
        let fci = (frac * char_count as f32).round() as usize;
        let raw_pos = formatted_pos_to_raw(&self.eng.display, &fmt, fci);
        self.edit_caret = Some(raw_pos);
        self.edit_select_all = false;
    }

    fn run_act(&mut self, act: BtnAct, click_x: f32) {
        if !matches!(act, BtnAct::ClickDisplay | BtnAct::Digit(_) | BtnAct::Dot | BtnAct::Back) {
            self.clear_edit();
        }
        match act {
            BtnAct::Digit(ch) => {
                if self.edit_caret.is_some() {
                    self.edit_insert_char(ch);
                } else {
                    self.eng.input_digit(ch);
                }
            }
            BtnAct::Dot => {
                if self.edit_caret.is_some() {
                    self.edit_insert_char('.');
                } else {
                    self.eng.input_dot();
                }
            }
            BtnAct::Neg => self.eng.negate(),
            BtnAct::Op(op) => self.eng.apply_op(op),
            BtnAct::Eq => self.eng.equals(),
            BtnAct::Clear => self.eng.clear_all(),
            BtnAct::ClearEntry => self.eng.clear_entry(),
            BtnAct::Back => {
                if self.edit_caret.is_some() {
                    self.edit_backspace();
                } else {
                    self.eng.backspace();
                }
            }
            BtnAct::Unary(k) => self.eng.unary(k),
            BtnAct::Mem(m) => self.eng.mem(m),
            BtnAct::DegRad => self.eng.deg_mode = !self.eng.deg_mode,
            BtnAct::SciSecond => self.eng.sci_second = !self.eng.sci_second,
            BtnAct::SciFe => self.eng.sci_fe = !self.eng.sci_fe,
            BtnAct::WordSizeCycle => {
                self.eng.word_size = self.eng.word_size.next();
                self.eng.prog_val = self.eng.word_size.mask_signed(self.eng.prog_val);
                self.eng.display = self.eng.prog_val.to_string();
            }
            BtnAct::Mode(m) => {
                self.eng.mode = m;
                self.nav_open = false;
                self.hist_open = false;
                if m == Mode::Programmer {
                    self.eng.prog_val = self.eng.word_size.mask_signed(self.eng.cur_val() as i64);
                }
            }
            BtnAct::ConvMode(k) => {
                self.eng.mode = Mode::Converter;
                self.eng.conv_kind = k;
                self.eng.conv_from = 0;
                self.eng.conv_to = 1.min(k.units().len().saturating_sub(1));
                self.nav_open = false;
                self.hist_open = false;
            }
            BtnAct::Radix(r) => {
                self.eng.radix = r;
                self.eng.fresh_input = true;
            }
            BtnAct::ToggleNav => self.nav_open = !self.nav_open,
            BtnAct::CloseNav => self.nav_open = false,
            BtnAct::ToggleHist => self.hist_open = !self.hist_open,
            BtnAct::ClearHist => self.eng.history.clear(),
            BtnAct::HistItem(i) => {
                if let Some((_, res)) = self.eng.history.get(i) {
                    let clean = res.replace([',', ' '], "");
                    let _ = self.eng.paste_str(&clean);
                    self.eng.fresh_input = true;
                    self.hist_open = false;
                }
            }
            BtnAct::CopyVal => {
                let v = self.eng.copy_value();
                copy_text_to_clipboard(self.hwnd, &v);
                self.show_toast("Copied");
            }
            BtnAct::PasteVal => {
                if let Some(s) = read_text_from_clipboard(self.hwnd) {
                    if self.eng.paste_str(&s) {
                        self.show_toast("Pasted");
                    }
                }
            }
            BtnAct::ClickDisplay => self.click_display_at(click_x),
            BtnAct::ClickConvOut => {
                let v = self.eng.copy_value();
                copy_text_to_clipboard(self.hwnd, &v);
                self.show_toast("Copied");
            }
            BtnAct::ConvFromMenu => self.show_unit_menu(false),
            BtnAct::ConvToMenu => self.show_unit_menu(true),
            BtnAct::ConvSwap => std::mem::swap(&mut self.eng.conv_from, &mut self.eng.conv_to),
            BtnAct::DateSubMode(add) => self.eng.date_add_mode = add,
            BtnAct::DateAddOp(add) => self.eng.date_add_op = add,
            BtnAct::DateToday(is_to) => {
                let (y, m, d) = today_date();
                let dt = SimpleDate::clamp(y, m, d);
                if is_to { self.eng.date_to = dt; } else { self.eng.date_from = dt; }
            }
            BtnAct::DateStep(fid, delta) => match fid {
                0 => self.eng.date_from = SimpleDate::clamp(self.eng.date_from.y + delta, self.eng.date_from.m, self.eng.date_from.d),
                1 => self.eng.date_from = self.eng.date_from.add_ymd(0, delta, 0),
                2 => self.eng.date_from = SimpleDate::from_days(self.eng.date_from.to_days() + delta as i64),
                3 => self.eng.date_to = SimpleDate::clamp(self.eng.date_to.y + delta, self.eng.date_to.m, self.eng.date_to.d),
                4 => self.eng.date_to = self.eng.date_to.add_ymd(0, delta, 0),
                5 => self.eng.date_to = SimpleDate::from_days(self.eng.date_to.to_days() + delta as i64),
                6 => self.eng.date_delta_y = (self.eng.date_delta_y as i32 + delta).clamp(0, 999) as u32,
                7 => self.eng.date_delta_m = (self.eng.date_delta_m as i32 + delta).clamp(0, 999) as u32,
                8 => self.eng.date_delta_d = (self.eng.date_delta_d as i32 + delta).clamp(0, 9999) as u32,
                _ => {}
            },
            BtnAct::DateCopyResult => {
                let v = self.eng.copy_value();
                copy_text_to_clipboard(self.hwnd, &v);
                self.show_toast("Copied");
            }
            BtnAct::GraphSelect(i) => self.eng.graph_active = i.min(2),
            BtnAct::GraphToken(tok) => {
                let s = &mut self.eng.graph_exprs[self.eng.graph_active];
                if s.len() + tok.len() <= 64 {
                    s.push_str(tok);
                }
            }
            BtnAct::GraphBack => { self.eng.graph_exprs[self.eng.graph_active].pop(); }
            BtnAct::GraphClear => self.eng.graph_exprs[self.eng.graph_active].clear(),
            BtnAct::GraphZoomIn => self.eng.graph_zoom(0.75),
            BtnAct::GraphZoomOut => self.eng.graph_zoom(1.333333),
            BtnAct::GraphReset => self.eng.graph_reset(),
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

fn nice_step(raw: f64) -> f64 {
    let raw = raw.abs().max(1e-6);
    let pow = 10f64.powf(raw.log10().floor());
    let f = raw / pow;
    let m = if f <= 1.5 { 1.0 } else if f <= 3.5 { 2.0 } else if f <= 7.5 { 5.0 } else { 10.0 };
    m * pow
}

/// Characters a graph formula can hold.
fn in_formula(c: char) -> bool {
    c.is_ascii_alphanumeric() || "+-*/^(). ".contains(c)
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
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
        WM_TIMER => {
            if wp.0 == TIMER_TOAST {
                let _ = KillTimer(Some(h), TIMER_TOAST);
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.toast = None;
                    }
                });
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_SIZE => {
            if wp.0 == 1 {
                Canvas::release_cached_and_trim();
                return LRESULT(0);
            }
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
        WM_GETMINMAXINFO => {
            crate::app_frame::keep_min_size(h, lp, 360.0, 520.0);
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
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32;
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if st.nav_open {
                        st.nav_scroll = (st.nav_scroll - delta * 0.45).clamp(0.0, st.nav_max_scroll);
                        let _ = InvalidateRect(Some(h), None, false);
                    } else if st.eng.mode == Mode::Graphing {
                        if delta > 0.0 { st.eng.graph_zoom(0.85); } else { st.eng.graph_zoom(1.18); }
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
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
                    let dx = px / st.scale;
                    let dy = py / st.scale;
                    let mut dirty = false;
                    let hit = st.hit_at(dx, dy);
                    if hit != st.hover {
                        st.hover = hit;
                        dirty = true;
                    }
                    if st.eng.mode == Mode::Graphing && !st.nav_open {
                        let gr = st.graph_rect;
                        let inside = dx >= gr.left && dx <= gr.right && dy >= gr.top && dy <= gr.bottom;
                        let next_gh = if inside { Some((dx, dy)) } else { None };
                        if next_gh != st.graph_hover {
                            st.graph_hover = next_gh;
                            dirty = true;
                        }
                    }
                    if dirty {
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
                    let dirty = st.hover.is_some() || st.graph_hover.is_some();
                    st.hover = None;
                    st.graph_hover = None;
                    if dirty {
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let dx = px / st.scale;
                    let dy = py / st.scale;
                    st.pressed = st.hit_at(dx, dy);
                    if st.pressed.is_some() {
                        SetCapture(h);
                    } else if st.edit_caret.is_some() {
                        st.clear_edit();
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let _ = ReleaseCapture();
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let prev = st.pressed.take();
                    let dx = px / st.scale;
                    let dy = py / st.scale;
                    if let Some(pidx) = prev {
                        if st.hit_at(dx, dy) == Some(pidx) {
                            if let Some(&(_, act)) = st.hits.get(pidx) {
                                st.run_act(act, dx);
                            }
                        }
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDBLCLK => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let dx = px / st.scale;
                    let dy = py / st.scale;
                    let dr = st.display_rect;
                    if dx >= dr.left && dx <= dr.right && dy >= dr.top && dy <= dr.bottom && st.editable_display_mode() {
                        st.edit_caret = Some(st.eng.display.len());
                        st.edit_select_all = true;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let mut pt = POINT { x: px as i32, y: py as i32 };
            let _ = ClientToScreen(h, &mut pt);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if !st.nav_open {
                        st.show_display_context_menu();
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_CHAR => {
            let ch = char::from_u32(wp.0 as u32).unwrap_or('\0');
            if ch.is_control() {
                return LRESULT(0);
            }
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if st.nav_open {
                        return;
                    }
                    if st.eng.mode == Mode::Graphing {
                        if in_formula(ch) {
                            let s = &mut st.eng.graph_exprs[st.eng.graph_active];
                            if crate::text_edit::typed("graph", s, wp.0 as u16, 64) {
                                let _ = InvalidateRect(Some(h), None, false);
                            }
                        }
                        return;
                    }
                    if st.edit_caret.is_some() && matches!(ch, '0'..='9' | '.') {
                        if st.edit_insert_char(ch) {
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                        return;
                    }
                    if let Some(act) = keys::char_action(ch, st.eng.mode) {
                        st.clear_edit();
                        apply_key(st, act);
                        let _ = InvalidateRect(Some(h), None, false);
                        return;
                    }
                    st.clear_edit();
                    match ch {
                        '0'..='9' => st.eng.input_digit(ch),
                        'a'..='f' | 'A'..='F' if st.eng.mode == Mode::Programmer => {
                            st.eng.input_digit(ch.to_ascii_uppercase())
                        }
                        '.' => st.eng.input_dot(),
                        '+' => st.eng.apply_op(Op::Add),
                        '-' => st.eng.apply_op(Op::Sub),
                        '*' => st.eng.apply_op(Op::Mul),
                        '/' => st.eng.apply_op(Op::Div),
                        '^' => st.eng.apply_op(Op::Pow),
                        '%' => st.eng.unary("pct"),
                        '=' => st.eng.equals(),
                        _ => return,
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let formula = STATE.with(|c| {
                let mut b = c.borrow_mut();
                let Some(st) = b.as_mut().filter(|st| st.eng.mode == Mode::Graphing && !st.nav_open) else { return false };
                let s = &mut st.eng.graph_exprs[st.eng.graph_active];
                // Ctrl+C without a selection copies the whole formula, below.
                if ctrl && vk == b'C' as u16 && crate::text_edit::view("graph", s).1.is_empty() {
                    return false;
                }
                let used = crate::text_edit::key("graph", s, vk, 64);
                if used {
                    if s.contains(|c| !in_formula(c)) {
                        *s = s.replace('\u{2212}', "-").chars().filter(|c| in_formula(*c)).collect();
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                }
                used
            });
            if formula {
                return LRESULT(0);
            }
            if ctrl {
                match vk {
                    x if x == b'C' as u16 => {
                        STATE.with(|c| {
                            if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                                let v = st.eng.copy_value();
                                copy_text_to_clipboard(h, &v);
                                st.show_toast("Copied");
                                let _ = InvalidateRect(Some(h), None, false);
                            }
                        });
                        return LRESULT(0);
                    }
                    x if x == b'V' as u16 => {
                        if let Some(s) = read_text_from_clipboard(h) {
                            STATE.with(|c| {
                                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                                    if st.eng.paste_str(&s) {
                                        st.clear_edit();
                                        st.show_toast("Pasted");
                                        let _ = InvalidateRect(Some(h), None, false);
                                    }
                                }
                            });
                        }
                        return LRESULT(0);
                    }
                    x if x == b'A' as u16 => {
                        STATE.with(|c| {
                            if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                                if st.editable_display_mode() {
                                    st.edit_caret = Some(st.eng.display.len());
                                    st.edit_select_all = true;
                                    let _ = InvalidateRect(Some(h), None, false);
                                }
                            }
                        });
                        return LRESULT(0);
                    }
                    _ => {}
                }
            }
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if vk == VK_ESCAPE.0 && st.nav_open {
                        st.nav_open = false;
                        let _ = InvalidateRect(Some(h), None, false);
                        return;
                    }
                    if let Some(pos) = st.edit_caret {
                        match vk {
                            x if x == VK_LEFT.0 => {
                                st.edit_select_all = false;
                                st.edit_caret = Some(pos.saturating_sub(1));
                                let _ = InvalidateRect(Some(h), None, false);
                                return;
                            }
                            x if x == VK_RIGHT.0 => {
                                st.edit_select_all = false;
                                st.edit_caret = Some((pos + 1).min(st.eng.display.len()));
                                let _ = InvalidateRect(Some(h), None, false);
                                return;
                            }
                            x if x == VK_HOME.0 => {
                                st.edit_select_all = false;
                                st.edit_caret = Some(0);
                                let _ = InvalidateRect(Some(h), None, false);
                                return;
                            }
                            x if x == VK_END.0 => {
                                st.edit_select_all = false;
                                st.edit_caret = Some(st.eng.display.len());
                                let _ = InvalidateRect(Some(h), None, false);
                                return;
                            }
                            x if x == VK_BACK.0 => {
                                st.edit_backspace();
                                while ctrl && st.edit_caret.is_some_and(|p| p > 0) {
                                    let at = st.edit_caret;
                                    st.edit_backspace();
                                    if st.edit_caret == at {
                                        break;
                                    }
                                }
                                let _ = InvalidateRect(Some(h), None, false);
                                return;
                            }
                            x if x == VK_DELETE.0 => {
                                st.edit_delete();
                                let _ = InvalidateRect(Some(h), None, false);
                                return;
                            }
                            x if x == VK_RETURN.0 => {
                                st.clear_edit();
                                st.eng.equals();
                                let _ = InvalidateRect(Some(h), None, false);
                                return;
                            }
                            x if x == VK_ESCAPE.0 => {
                                st.clear_edit();
                                let _ = InvalidateRect(Some(h), None, false);
                                return;
                            }
                            _ => {}
                        }
                    }
                    let Some(act) = keys::key_action(vk, ctrl, false, st.eng.mode) else {
                        return;
                    };
                    st.clear_edit();
                    apply_key(st, act);
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_SYSKEYDOWN => {
            // Alt+1..5 switch modes; other Alt keys (Alt+F4) go to DefWindowProc.
            let vk = wp.0 as u16;
            let handled = STATE.with(|c| {
                let mut b = c.borrow_mut();
                let Some(st) = b.as_mut() else { return false };
                if st.nav_open {
                    return false;
                }
                match keys::key_action(vk, false, true, st.eng.mode) {
                    Some(act) => {
                        st.clear_edit();
                        apply_key(st, act);
                        let _ = InvalidateRect(Some(h), None, false);
                        true
                    }
                    None => false,
                }
            });
            if handled {
                return LRESULT(0);
            }
        }
        WM_CLOSE => {
            save_window(h, "CalcWindow", None);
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

fn apply_key(st: &mut AppState, act: keys::KeyAction) {
    use keys::KeyAction;
    match act {
        KeyAction::Op(op) => st.eng.apply_op(op),
        KeyAction::Unary(k) => st.eng.unary(k),
        KeyAction::Mem(m) => st.eng.mem(m),
        KeyAction::Negate => st.eng.negate(),
        KeyAction::Equals => st.eng.equals(),
        KeyAction::Backspace => st.eng.backspace(),
        KeyAction::ClearAll => st.eng.clear_all(),
        KeyAction::ClearEntry => st.eng.clear_entry(),
        KeyAction::Radix(r) => {
            if st.eng.mode == Mode::Programmer {
                st.eng.radix = r;
            }
        }
        KeyAction::ToggleHistory => {
            if matches!(st.eng.mode, Mode::Standard | Mode::Scientific | Mode::Programmer) {
                st.hist_open = !st.hist_open;
            }
        }
        KeyAction::Mode(m) => {
            st.eng.mode = m;
            st.nav_open = false;
            st.hist_open = false;
            if m == Mode::Programmer {
                st.eng.prog_val = st.eng.word_size.mask_signed(st.eng.cur_val() as i64);
            }
        }
    }
}

pub fn run() -> i32 {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(CLASS);

    let (big, small) = crate::app_frame::load_app_icons();

    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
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
    let title_w = to_wide_z(&crate::lang::tr("Calculator"));
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (404.0 * scale).round() as i32,
            (600.0 * scale).round() as i32,
            None,
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        return 1;
    };

    let dark = want_dark();
    apply_frame(hwnd, dark, true);
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }

    let mut cr = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut cr); }
    let wdpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;

    let mut eng = CalcEngine::new();
    let (ty, tm, td) = today_date();
    eng.set_today(ty, tm, td);
    for a in std::env::args().skip(1) {
        if a.eq_ignore_ascii_case("--mode=scientific") {
            eng.mode = Mode::Scientific;
        } else if a.eq_ignore_ascii_case("--mode=graphing") {
            eng.mode = Mode::Graphing;
        } else if a.eq_ignore_ascii_case("--mode=programmer") {
            eng.mode = Mode::Programmer;
        } else if a.eq_ignore_ascii_case("--mode=date") {
            eng.mode = Mode::DateCalc;
        } else if a.eq_ignore_ascii_case("--mode=converter") {
            eng.mode = Mode::Converter;
        }
    }

    STATE.with(|c| {
        *c.borrow_mut() = Some(Box::new(AppState {
            hwnd,
            eng,
            dark,
            accent: accent_color(),
            scale: wdpi,
            w: (cr.right as f32 / wdpi).max(1.0),
            h: (cr.bottom as f32 / wdpi).max(1.0),
            nav_open: false,
            nav_scroll: 0.0,
            nav_max_scroll: 0.0,
            hist_open: false,
            hover: None,
            pressed: None,
            hits: Vec::new(),
            display_rect: Rect::default(),
            display_text_left: 0.0,
            display_text_w: 0.0,
            graph_rect: Rect::default(),
            graph_hover: None,
            edit_caret: None,
            edit_select_all: false,
            toast: None,
            tracking: false,
            msg_settings: settings_msg(),
        }));
    });

    crate::app_frame::follow_title(hwnd, "Calculator");
    if !restore_window(hwnd, "CalcWindow") {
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
    0
}
