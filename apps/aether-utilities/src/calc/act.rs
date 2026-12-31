//! What a button, a key or a menu entry does.

use super::engine::{ConvKind, Mode, Op, Radix, SimpleDate};
use super::{fx, AppState, UnitPicker, TIMER_TOAST, WM_FX_DONE};
use crate::wide::{pcw, to_wide_z};
use std::time::Instant;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum BtnAct {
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
    PickUnit(usize),
    CloseUnitPicker,
    FxRefresh,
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

pub(super) fn today_date() -> (i32, u32, u32) {
    let st = unsafe { GetLocalTime() };
    (st.wYear as i32, st.wMonth as u32, st.wDay as u32)
}

pub(super) fn copy_text_to_clipboard(hwnd: HWND, text: &str) {
    if !text.is_empty() {
        aether_core::clipboard::set_text(hwnd, text);
    }
}

pub(super) fn read_text_from_clipboard(hwnd: HWND) -> Option<String> {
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

impl AppState {
    pub(super) fn show_toast(&mut self, msg: &str) {
        self.toast = Some((msg.to_string(), Instant::now()));
        unsafe {
            let _ = SetTimer(Some(self.hwnd), TIMER_TOAST, 1300, None);
        }
    }

    pub(super) fn maybe_refresh_fx(&mut self, force: bool) {
        if self.fx.fetching {
            return;
        }
        if !force && self.fx.live && !self.fx.is_stale() {
            return;
        }
        self.fx.fetching = true;
        self.fx_notify = force;
        fx::fetch_async(self.hwnd, WM_FX_DONE);
    }

    pub(super) fn open_unit_picker(&mut self, is_to: bool) {
        let cur = if is_to { self.eng.conv_to } else { self.eng.conv_from };
        let initial_scroll = ((cur as f32) * 38.0 - 76.0).max(0.0);
        self.unit_picker = Some(UnitPicker { is_to, scroll: initial_scroll, max_scroll: 0.0 });
        self.hover = None;
        self.pressed = None;
    }

    pub(super) fn show_display_context_menu(&mut self) {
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

    pub(super) fn run_act(&mut self, act: BtnAct, click_x: f32) {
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
                self.unit_picker = None;
                self.hist_open = false;
                self.hover = None;
                self.pressed = None;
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
                self.unit_picker = None;
                self.hist_open = false;
                self.hover = None;
                self.pressed = None;
                if k == ConvKind::Currency {
                    self.maybe_refresh_fx(false);
                }
            }
            BtnAct::Radix(r) => {
                self.eng.radix = r;
                self.eng.fresh_input = true;
            }
            BtnAct::ToggleNav => {
                self.nav_open = !self.nav_open;
                self.unit_picker = None;
                self.hover = None;
                self.pressed = None;
            }
            BtnAct::CloseNav => {
                self.nav_open = false;
                self.hover = None;
                self.pressed = None;
            }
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
            BtnAct::ConvFromMenu => self.open_unit_picker(false),
            BtnAct::ConvToMenu => self.open_unit_picker(true),
            BtnAct::PickUnit(idx) => {
                if let Some(picker) = self.unit_picker.take() {
                    let max_i = self.eng.conv_kind.units().len().saturating_sub(1);
                    if picker.is_to {
                        self.eng.conv_to = idx.min(max_i);
                    } else {
                        self.eng.conv_from = idx.min(max_i);
                    }
                    self.hover = None;
                    self.pressed = None;
                }
            }
            BtnAct::CloseUnitPicker => {
                self.unit_picker = None;
                self.hover = None;
                self.pressed = None;
            }
            BtnAct::FxRefresh => self.maybe_refresh_fx(true),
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

    pub(super) fn hit_at(&self, x: f32, y: f32) -> Option<BtnAct> {
        for &(r, act) in self.hits.iter().rev() {
            if x >= r.left && x <= r.right && y >= r.top && y <= r.bottom {
                return Some(act);
            }
        }
        None
    }
}
