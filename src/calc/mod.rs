//! AetherRS Calculator (`aethercalc.exe`).
//! Win11 Mica Calculator supporting Standard, Scientific, Programmer (HEX/DEC/OCT/BIN),
//! Unit Converter, Memory, History, and full keyboard input.

pub mod engine;

use std::cell::RefCell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, HDC, PAINTSTRUCT};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_CONTROL, VK_DELETE,
    VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::Shell::ExtractIconExW;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::aether_settings::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, restore_window, save_window, settings_msg, want_dark};
use crate::wide::{pcw, to_wide_z};
use engine::{CalcEngine, ConvKind, Mode, Op, Radix};

const CLASS: &str = "AetherRSCalc";

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let packed = crate::reg::get_dword(r"Software\Microsoft\Windows\DWM", "AccentColor")
        .or_else(|| crate::reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent", "AccentColorMenu"))
        .unwrap_or(0xFFD4_7800);
    rgba((packed & 0xFF) as u8, ((packed >> 8) & 0xFF) as u8, ((packed >> 16) & 0xFF) as u8, 1.0)
}

#[derive(Clone, Copy, PartialEq, Eq)]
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
    Mode(Mode),
    Radix(Radix),
    ToggleHist,
    ClearHist,
    HistItem(usize),
    ConvKind(ConvKind),
    ConvFromNext,
    ConvToNext,
    ConvSwap,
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
    hist_open: bool,
    hover: Option<usize>,
    hits: Vec<(Rect, BtnAct)>,
    tracking: bool,
    msg_settings: u32,
}

thread_local! {
    static STATE: RefCell<Option<Box<AppState>>> = const { RefCell::new(None) };
}

fn copy_text_to_clipboard(hwnd: HWND, text: &str) {
    let w = to_wide_z(text);
    let bytes = w.len() * 2;
    unsafe {
        if OpenClipboard(Some(hwnd)).is_ok() {
            let _ = EmptyClipboard();
            if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes) {
                let ptr = GlobalLock(hmem);
                if !ptr.is_null() {
                    std::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, ptr as *mut u8, bytes);
                    let _ = GlobalUnlock(hmem);
                    let _ = SetClipboardData(13 /* CF_UNICODETEXT */, Some(windows::Win32::Foundation::HANDLE(hmem.0)));
                }
            }
            let _ = CloseClipboard();
        }
    }
}

impl AppState {
    fn paint(&mut self, hdc: HDC) {
        let pw = (self.w * self.scale).round().max(1.0) as i32;
        let ph = (self.h * self.scale).round().max(1.0) as i32;
        let Some(c) = Canvas::new(pw, ph, self.scale) else { return };
        c.set_mica(true);
        c.clear_transparent();
        let mut hits: Vec<(Rect, BtnAct)> = Vec::new();

        let dark = self.dark;
        let text = if dark { rgba(245, 245, 248, 1.0) } else { rgba(24, 24, 28, 1.0) };
        let sub = if dark { rgba(168, 172, 182, 1.0) } else { rgba(96, 100, 110, 1.0) };
        let border = if dark { rgba(255, 255, 255, 0.07) } else { rgba(0, 0, 0, 0.08) };
        let num_bg = if dark { rgba(58, 58, 64, 0.85) } else { rgba(255, 255, 255, 0.92) };
        let num_hov = if dark { rgba(70, 70, 78, 0.92) } else { rgba(245, 245, 248, 0.98) };
        let fn_bg = if dark { rgba(46, 46, 52, 0.78) } else { rgba(246, 246, 249, 0.88) };
        let fn_hov = if dark { rgba(60, 60, 68, 0.90) } else { rgba(236, 236, 242, 0.96) };

        let f_mode = Font::new("Segoe UI Variable Text", 11.5, 600, true, self.scale);
        let f_expr = Font::new("Segoe UI Variable Text", 13.0, 400, false, self.scale);
        let f_big = Font::new("Segoe UI Variable Display", 38.0, 600, false, self.scale);
        let f_med = Font::new("Segoe UI Variable Display", 26.0, 600, false, self.scale);
        let f_key = Font::new("Segoe UI Variable Text", 15.0, 500, true, self.scale);
        let f_fn = Font::new("Segoe UI Variable Text", 13.0, 400, true, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);
        let f_ico = Font::new("Segoe Fluent Icons", 14.0, 400, true, self.scale);

        let show_side_hist = self.w >= 560.0;
        let calc_w = if show_side_hist { self.w - 220.0 } else { self.w };

        // Top mode bar
        let pad = 10.0;
        let modes = [Mode::Standard, Mode::Scientific, Mode::Programmer, Mode::Converter];
        let mw = ((calc_w - pad * 2.0 - if show_side_hist { 0.0 } else { 36.0 } - 12.0) / 4.0).max(56.0);
        for (i, m) in modes.iter().enumerate() {
            let r = Rect { left: pad + i as f32 * (mw + 4.0), top: 8.0, right: pad + i as f32 * (mw + 4.0) + mw, bottom: 34.0 };
            let act_idx = hits.len();
            let active = self.eng.mode == *m;
            let bg = if active { self.accent } else if self.hover == Some(act_idx) { fn_hov } else { fn_bg };
            c.fill(r, 6.0, bg);
            if !active {
                c.stroke(r, 6.0, border, 1.0);
            }
            c.text(m.label(), &f_mode, r, if active { rgba(255, 255, 255, 1.0) } else { text });
            hits.push((r, BtnAct::Mode(*m)));
        }
        if !show_side_hist {
            let hr = Rect { left: calc_w - pad - 30.0, top: 8.0, right: calc_w - pad, bottom: 34.0 };
            let hi = hits.len();
            c.fill(hr, 6.0, if self.hist_open || self.hover == Some(hi) { fn_hov } else { fn_bg });
            c.text("\u{E81C}", &f_ico, hr, text);
            hits.push((hr, BtnAct::ToggleHist));
        }

        // Helper to draw one button
        let hover = self.hover;
        let accent = self.accent;
        let draw_btn = |hits: &mut Vec<(Rect, BtnAct)>, r: Rect, lbl: &str, style: BtnStyle, act: BtnAct, enabled: bool| {
            let idx = hits.len();
            let hov = enabled && hover == Some(idx);
            let bg = match style {
                BtnStyle::Num => if hov { num_hov } else { num_bg },
                BtnStyle::Func => if hov { fn_hov } else { fn_bg },
                BtnStyle::Accent => if hov { rgba(
                    ((accent.r * 255.0 + 18.0).min(255.0)) as u8,
                    ((accent.g * 255.0 + 18.0).min(255.0)) as u8,
                    ((accent.b * 255.0 + 18.0).min(255.0)) as u8,
                    1.0,
                ) } else { accent },
                BtnStyle::Subtle => if hov { fn_hov } else { rgba(0, 0, 0, 0.0) },
            };
            if bg.a > 0.0 {
                c.fill(r, 6.0, bg);
            }
            if matches!(style, BtnStyle::Num | BtnStyle::Func) {
                c.stroke(r, 6.0, border, 1.0);
            }
            let fg = if !enabled {
                rgba(sub.r as u8, sub.g as u8, sub.b as u8, 0.45)
            } else if style == BtnStyle::Accent {
                rgba(255, 255, 255, 1.0)
            } else {
                text
            };
            let font = if matches!(style, BtnStyle::Num | BtnStyle::Accent) { &f_key } else { &f_fn };
            c.text(lbl, font, r, if enabled { fg } else { sub });
            if enabled {
                hits.push((r, act));
            }
        };

        if self.eng.mode == Mode::Converter {
            // Unit converter kind tabs
            let kinds = [ConvKind::Length, ConvKind::Mass, ConvKind::Temperature, ConvKind::Data];
            let kw = (calc_w - pad * 2.0 - 12.0) / 4.0;
            for (i, k) in kinds.iter().enumerate() {
                let r = Rect { left: pad + i as f32 * (kw + 4.0), top: 44.0, right: pad + i as f32 * (kw + 4.0) + kw, bottom: 70.0 };
                draw_btn(&mut hits, r, k.label(), if self.eng.conv_kind == *k { BtnStyle::Accent } else { BtnStyle::Func }, BtnAct::ConvKind(*k), true);
            }
            let units = self.eng.conv_kind.units();
            let fu = units[self.eng.conv_from.min(units.len() - 1)].0;
            let tu = units[self.eng.conv_to.min(units.len() - 1)].0;
            let in_s = engine::fmt_with_commas(&self.eng.display);
            let out_s = engine::fmt_with_commas(&engine::fmt_num(self.eng.convert_result()));

            c.text(&in_s, &f_med, Rect { left: pad + 6.0, top: 80.0, right: calc_w - pad - 6.0, bottom: 116.0 }, text);
            draw_btn(&mut hits, Rect { left: pad, top: 118.0, right: calc_w - pad - 74.0, bottom: 146.0 }, &format!("From: {fu}  \u{25BE}"), BtnStyle::Func, BtnAct::ConvFromNext, true);
            draw_btn(&mut hits, Rect { left: calc_w - pad - 68.0, top: 118.0, right: calc_w - pad, bottom: 146.0 }, "Swap", BtnStyle::Func, BtnAct::ConvSwap, true);

            c.text(&out_s, &f_med, Rect { left: pad + 6.0, top: 156.0, right: calc_w - pad - 6.0, bottom: 192.0 }, self.accent);
            draw_btn(&mut hits, Rect { left: pad, top: 194.0, right: calc_w - pad, bottom: 222.0 }, &format!("To: {tu}  \u{25BE}"), BtnStyle::Func, BtnAct::ConvToNext, true);

            // Simple numeric keypad below y=234
            let grid_top = 234.0;
            let grid_h = (self.h - grid_top - pad).max(120.0);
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
        } else {
            // Expression + main value readout
            let disp = self.eng.display_formatted();
            let ew = c.text_w(&self.eng.expr, &f_expr) + 6.0;
            c.text(&self.eng.expr, &f_expr, Rect { left: (calc_w - pad - ew).max(pad), top: 44.0, right: calc_w - pad, bottom: 66.0 }, sub);
            let big_font = if disp.len() > 14 { &f_med } else { &f_big };
            let dw = c.text_w(&disp, big_font) + 6.0;
            c.text(&disp, big_font, Rect { left: (calc_w - pad - dw).max(pad), top: 68.0, right: calc_w - pad, bottom: 122.0 }, text);

            if self.eng.mode == Mode::Programmer {
                // HEX / DEC / OCT / BIN rows
                let radices = [(Radix::Hex, "HEX"), (Radix::Dec, "DEC"), (Radix::Oct, "OCT"), (Radix::Bin, "BIN")];
                for (i, (rad, tag)) in radices.iter().enumerate() {
                    let y = 124.0 + i as f32 * 24.0;
                    let r = Rect { left: pad, top: y, right: calc_w - pad, bottom: y + 22.0 };
                    let active = self.eng.radix == *rad;
                    if active {
                        c.fill(Rect { left: r.left, top: r.top + 3.0, right: r.left + 3.0, bottom: r.bottom - 3.0 }, 1.5, self.accent);
                    }
                    c.text(tag, &f_mode, Rect { left: r.left + 8.0, top: r.top, right: r.left + 44.0, bottom: r.bottom }, if active { self.accent } else { sub });
                    let val_s = self.eng.fmt_radix(self.eng.prog_val, *rad);
                    c.text(&val_s, &f_sub, Rect { left: r.left + 50.0, top: r.top + 3.0, right: r.right - 6.0, bottom: r.bottom }, if active { text } else { sub });
                    hits.push((r, BtnAct::Radix(*rad)));
                }
                let grid_top = 228.0;
                let grid_h = (self.h - grid_top - pad).max(160.0);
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
                    let rows: Vec<Vec<(&str, BtnStyle, BtnAct)>> = vec![
                        vec![(deg_lbl, BtnStyle::Func, BtnAct::DegRad), ("sin", BtnStyle::Func, BtnAct::Unary("sin")), ("cos", BtnStyle::Func, BtnAct::Unary("cos")), ("tan", BtnStyle::Func, BtnAct::Unary("tan")), ("|x|", BtnStyle::Func, BtnAct::Unary("abs"))],
                        vec![("x\u{00B2}", BtnStyle::Func, BtnAct::Unary("sqr")), ("\u{03C0}", BtnStyle::Func, BtnAct::Unary("pi")), ("e", BtnStyle::Func, BtnAct::Unary("e")), ("C", BtnStyle::Func, BtnAct::Clear), ("\u{232B}", BtnStyle::Func, BtnAct::Back)],
                        vec![("\u{221A}x", BtnStyle::Func, BtnAct::Unary("sqrt")), ("1/x", BtnStyle::Func, BtnAct::Unary("inv")), ("n!", BtnStyle::Func, BtnAct::Unary("fact")), ("mod", BtnStyle::Func, BtnAct::Op(Op::Mod)), ("\u{00F7}", BtnStyle::Func, BtnAct::Op(Op::Div))],
                        vec![("x\u{02B8}", BtnStyle::Func, BtnAct::Op(Op::Pow)), ("7", BtnStyle::Num, BtnAct::Digit('7')), ("8", BtnStyle::Num, BtnAct::Digit('8')), ("9", BtnStyle::Num, BtnAct::Digit('9')), ("\u{00D7}", BtnStyle::Func, BtnAct::Op(Op::Mul))],
                        vec![("10\u{02E3}", BtnStyle::Func, BtnAct::Unary("pow10")), ("4", BtnStyle::Num, BtnAct::Digit('4')), ("5", BtnStyle::Num, BtnAct::Digit('5')), ("6", BtnStyle::Num, BtnAct::Digit('6')), ("\u{2212}", BtnStyle::Func, BtnAct::Op(Op::Sub))],
                        vec![("log", BtnStyle::Func, BtnAct::Unary("log")), ("1", BtnStyle::Num, BtnAct::Digit('1')), ("2", BtnStyle::Num, BtnAct::Digit('2')), ("3", BtnStyle::Num, BtnAct::Digit('3')), ("+", BtnStyle::Func, BtnAct::Op(Op::Add))],
                        vec![("ln", BtnStyle::Func, BtnAct::Unary("ln")), ("+/\u{2212}", BtnStyle::Num, BtnAct::Neg), ("0", BtnStyle::Num, BtnAct::Digit('0')), (".", BtnStyle::Num, BtnAct::Dot), ("=", BtnStyle::Accent, BtnAct::Eq)],
                    ];
                    let bw = (calc_w - pad * 2.0 - 16.0) / 5.0;
                    let bh = (grid_h - 24.0) / 7.0;
                    for (ri, row) in rows.iter().enumerate() {
                        for (ci, &(lbl, st, act)) in row.iter().enumerate() {
                            let x = pad + ci as f32 * (bw + 4.0);
                            let y = grid_top + ri as f32 * (bh + 4.0);
                            draw_btn(&mut hits, Rect { left: x, top: y, right: x + bw, bottom: y + bh }, lbl, st, act, true);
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

        // History panel (side pane when wide, or bottom overlay drawer when toggled)
        let hist_rect = if show_side_hist {
            Some(Rect { left: calc_w + 4.0, top: 8.0, right: self.w - 8.0, bottom: self.h - 8.0 })
        } else if self.hist_open {
            hits.retain(|(_, a)| matches!(a, BtnAct::ToggleHist));
            Some(Rect { left: 8.0, top: 130.0, right: self.w - 8.0, bottom: self.h - 8.0 })
        } else {
            None
        };
        if let Some(hr) = hist_rect {
            c.fill(hr, 8.0, if dark { rgba(34, 34, 40, 0.96) } else { rgba(248, 248, 250, 0.96) });
            c.stroke(hr, 8.0, border, 1.0);
            c.text("History", &f_mode, Rect { left: hr.left + 12.0, top: hr.top + 10.0, right: hr.left + 90.0, bottom: hr.top + 30.0 }, text);
            if !self.eng.history.is_empty() {
                let cr = Rect { left: hr.right - 56.0, top: hr.top + 8.0, right: hr.right - 10.0, bottom: hr.top + 30.0 };
                draw_btn(&mut hits, cr, "Clear", BtnStyle::Subtle, BtnAct::ClearHist, true);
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

        self.hits = hits;
        c.blit(hdc);
    }

    fn run_act(&mut self, act: BtnAct) {
        match act {
            BtnAct::Digit(ch) => self.eng.input_digit(ch),
            BtnAct::Dot => self.eng.input_dot(),
            BtnAct::Neg => self.eng.negate(),
            BtnAct::Op(op) => self.eng.apply_op(op),
            BtnAct::Eq => self.eng.equals(),
            BtnAct::Clear => self.eng.clear_all(),
            BtnAct::ClearEntry => self.eng.clear_entry(),
            BtnAct::Back => self.eng.backspace(),
            BtnAct::Unary(k) => self.eng.unary(k),
            BtnAct::Mem(m) => self.eng.mem(m),
            BtnAct::DegRad => self.eng.deg_mode = !self.eng.deg_mode,
            BtnAct::Mode(m) => {
                self.eng.mode = m;
                self.hist_open = false;
                if m == Mode::Programmer {
                    self.eng.prog_val = self.eng.cur_val() as i64;
                }
            }
            BtnAct::Radix(r) => {
                self.eng.radix = r;
                self.eng.fresh_input = true;
            }
            BtnAct::ToggleHist => self.hist_open = !self.hist_open,
            BtnAct::ClearHist => self.eng.history.clear(),
            BtnAct::HistItem(i) => {
                if let Some((_, res)) = self.eng.history.get(i) {
                    self.eng.display = res.replace(',', "");
                    self.eng.fresh_input = true;
                    self.hist_open = false;
                }
            }
            BtnAct::ConvKind(k) => {
                self.eng.conv_kind = k;
                self.eng.conv_from = 0;
                self.eng.conv_to = 1;
            }
            BtnAct::ConvFromNext => {
                let n = self.eng.conv_kind.units().len();
                self.eng.conv_from = (self.eng.conv_from + 1) % n;
            }
            BtnAct::ConvToNext => {
                let n = self.eng.conv_kind.units().len();
                self.eng.conv_to = (self.eng.conv_to + 1) % n;
            }
            BtnAct::ConvSwap => {
                std::mem::swap(&mut self.eng.conv_from, &mut self.eng.conv_to);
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
        WM_GETMINMAXINFO => {
            let mmi = &mut *(lp.0 as *mut MINMAXINFO);
            let s = STATE.with(|c| c.borrow().as_ref().map_or(1.0, |st| st.scale));
            mmi.ptMinTrackSize.x = (360.0 * s).round() as i32;
            mmi.ptMinTrackSize.y = (500.0 * s).round() as i32;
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
                    let hit = st.hit_at(px / st.scale, py / st.scale);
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
                if let Some(st) = c.borrow_mut().as_mut() {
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
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    if let Some(idx) = st.hit_at(px / st.scale, py / st.scale) {
                        let act = st.hits[idx].1;
                        st.run_act(act);
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_CHAR => {
            let ch = char::from_u32(wp.0 as u32).unwrap_or('\0');
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    match ch {
                        '0'..='9' => st.eng.input_digit(ch),
                        'a'..='f' | 'A'..='F' if st.eng.mode == Mode::Programmer => st.eng.input_digit(ch.to_ascii_uppercase()),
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
            if ctrl && vk == b'C' as u16 {
                STATE.with(|c| {
                    if let Some(st) = c.borrow().as_ref() {
                        copy_text_to_clipboard(h, &st.eng.display_formatted());
                    }
                });
                return LRESULT(0);
            }
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    match vk {
                        x if x == VK_RETURN.0 => st.eng.equals(),
                        x if x == VK_BACK.0 => st.eng.backspace(),
                        x if x == VK_ESCAPE.0 => st.eng.clear_all(),
                        x if x == VK_DELETE.0 => st.eng.clear_entry(),
                        _ => return,
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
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

pub fn run() -> i32 {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(CLASS);

    let (mut big, mut small) = (HICON::default(), HICON::default());
    let sys = format!("{}\\System32\\calc.exe", std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()));
    let sysw = to_wide_z(&sys);
    unsafe {
        ExtractIconExW(pcw(&sysw), 0, Some(&mut big), Some(&mut small), 1);
    }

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
    let title_w = to_wide_z("Calculator");
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (404.0 * scale).round() as i32,
            (580.0 * scale).round() as i32,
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
    for a in std::env::args().skip(1) {
        if a.eq_ignore_ascii_case("--mode=scientific") {
            eng.mode = Mode::Scientific;
        } else if a.eq_ignore_ascii_case("--mode=programmer") {
            eng.mode = Mode::Programmer;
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
            hist_open: false,
            hover: None,
            hits: Vec::new(),
            tracking: false,
            msg_settings: settings_msg(),
        }));
    });

    if !restore_window(hwnd, "CalcWindow") {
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
    0
}
