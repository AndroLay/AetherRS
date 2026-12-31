//! Small questions with fields, boxes and buttons, for example the contents of a registry value or a new event.

use crate::app_frame::{apply_frame, want_dark};
use crate::wide::{pcw, to_wide_z};
use std::cell::Cell;
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{SetWindowTheme, BST_CHECKED, EM_SETLIMITTEXT, EM_SETSEL};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Colors as 0xBBGGRR: ground, fields, text, quieter text, lines.
pub fn colors(dark: bool) -> [COLORREF; 5] {
    use aether_core::contrast::{bgr, now};
    if now().is_some() {
        let ink = COLORREF(bgr(0, |c| c.ink));
        let ground = COLORREF(bgr(0, |c| c.ground));
        return [ground, ground, ink, ink, ink];
    }
    if dark { [0x202020, 0x191919, 0xF2F2F2, 0xA8A8A8, 0x3A3A3A] } else { [0xF3F3F3, 0xFFFFFF, 0x1B1B1B, 0x606060, 0xDADADA] }.map(COLORREF)
}

pub fn font(scale: f32, size: f32, mono: bool) -> HFONT {
    let face = if mono { w!("Cascadia Mono") } else { w!("Segoe UI Variable Text") };
    // SAFETY: a constant name; the font lives as long as its window.
    unsafe { CreateFontW(-((size * scale).round() as i32), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, face) }
}

pub fn text_of(h: HWND) -> String {
    // SAFETY: the buffer has room for the text and its zero.
    unsafe {
        let mut b = vec![0u16; GetWindowTextLengthW(h).max(0) as usize + 1];
        let n = GetWindowTextW(h, &mut b).max(0) as usize;
        String::from_utf16_lossy(&b[..n])
    }
}

/// One line of a question.
pub enum Row<'a> {
    /// A label with a field below it: how many lines high, only for reading, letters of equal width.
    Field { label: &'a str, text: &'a str, lines: i32, fixed: bool, mono: bool },
    /// Boxes that can be on or off; with `one`, exactly one of them is.
    Boxes { all: &'a [(&'a str, bool)], one: bool },
}

#[derive(Default)]
pub struct Answer {
    pub fields: Vec<String>,
    pub boxes: Vec<bool>,
    /// Which button: 0 is the first.
    pub button: usize,
}

const FIRST: usize = 100;
const BOX: usize = 200;
const LABEL: usize = 300;

thread_local! {
    static CHOSEN: Cell<Option<usize>> = const { Cell::new(None) };
    static OPEN: Cell<bool> = const { Cell::new(false) };
    static BRUSH: Cell<[isize; 2]> = const { Cell::new([0; 2]) };
}

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let c = colors(want_dark());
    match m {
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN => {
            let dc = HDC(wp.0 as *mut _);
            SetTextColor(dc, c[2]);
            SetBkColor(dc, c[(m == WM_CTLCOLOREDIT) as usize]);
            return LRESULT(BRUSH.get()[(m == WM_CTLCOLOREDIT) as usize]);
        }
        WM_ERASEBKGND => {
            let mut r = RECT::default();
            let _ = GetClientRect(h, &mut r);
            FillRect(HDC(wp.0 as *mut _), &r, HBRUSH(BRUSH.get()[0] as *mut _));
            return LRESULT(1);
        }
        WM_COMMAND => {
            let id = wp.0 & 0xFFFF;
            match id {
                1 => CHOSEN.set(Some(0)),
                2 => CHOSEN.set(None),
                FIRST..BOX => CHOSEN.set(Some(id - FIRST)),
                // The words beside a box belong to it.
                LABEL.. => {
                    if let Ok(b) = GetDlgItem(Some(h), (id - LABEL + BOX) as i32) {
                        SendMessageW(b, BM_CLICK, None, None);
                        let _ = SetFocus(Some(b));
                    }
                    return LRESULT(0);
                }
                _ => return LRESULT(0),
            }
            OPEN.set(false);
            return LRESULT(0);
        }
        WM_CLOSE => {
            CHOSEN.set(None);
            OPEN.set(false);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

/// Asks, and waits for the answer. `None` = cancelled. Without an owner it stands in the middle of the screen where the
/// pointer is; then it needs a thread of its own.
pub fn ask(owner: HWND, title: &str, rows: &[Row], buttons: &[&str]) -> Option<Answer> {
    if OPEN.get() {
        return None;
    }
    let dark = want_dark();
    let c = colors(dark);
    // SAFETY: our own windows on this thread; everything made here is given back at the end.
    unsafe {
        let inst = GetModuleHandleW(None).ok()?;
        let class = w!("AetherRSQuestion");
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst.into(), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), lpszClassName: class, ..Default::default() };
        RegisterClassW(&wc);
        let brushes = [CreateSolidBrush(c[0]), CreateSolidBrush(c[1])];
        BRUSH.set(brushes.map(|b| b.0 as isize));
        let alone = owner.is_invalid();
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let screen = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        let dpi = if alone {
            let (mut x, mut y) = (96, 96);
            let _ = GetDpiForMonitor(screen, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            x
        } else {
            GetDpiForWindow(owner)
        };
        let scale = dpi.max(96) as f32 / 96.0;
        let px = |v: f32| (v * scale).round() as i32;
        let (plain, mono) = (font(scale, 12.5, false), font(scale, 12.5, true));
        let t = to_wide_z(title);
        let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
        let h = CreateWindowExW(WS_EX_DLGMODALFRAME, class, pcw(&t), style, 0, 0, 10, 10, (!alone).then_some(owner), None, Some(inst.into()), None).ok()?;
        apply_frame(h, dark, false);
        let theme = if dark { w!("DarkMode_Explorer") } else { w!("Explorer") };
        let make = |class, text: &str, style: u32, ex: WINDOW_EX_STYLE, r: [i32; 4], id: usize, f: HFONT| {
            let t = to_wide_z(text);
            let c = CreateWindowExW(ex, class, pcw(&t), WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style), r[0], r[1], r[2], r[3], Some(h), Some(HMENU(id as *mut _)), Some(inst.into()), None).unwrap_or_default();
            SendMessageW(c, WM_SETFONT, Some(WPARAM(f.0 as usize)), Some(LPARAM(1)));
            let _ = SetWindowTheme(c, theme, None);
            c
        };
        let tr = |s: &str| crate::lang::tr(s).into_owned();
        let (left, wide) = (px(18.0), px(430.0));
        let mut y = px(14.0);
        let (mut fields, mut boxes) = (Vec::new(), Vec::new());
        for r in rows {
            match r {
                Row::Field { label, text, lines, fixed, mono: m } => {
                    make(w!("STATIC"), &tr(label), 0, WINDOW_EX_STYLE(0), [left, y, wide, px(18.0)], 0, plain);
                    y += px(20.0);
                    let many = *lines > 1;
                    let high = if many { px(17.0) * lines + px(10.0) } else { px(26.0) };
                    let more = if many { (ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL) as u32 | WS_VSCROLL.0 } else { ES_AUTOHSCROLL as u32 };
                    let ro = if *fixed { ES_READONLY as u32 } else { WS_TABSTOP.0 };
                    let e = make(w!("EDIT"), "", more | ro | WS_BORDER.0, WINDOW_EX_STYLE(0), [left, y, wide, high], 0, if *m { mono } else { plain });
                    SendMessageW(e, EM_SETLIMITTEXT, Some(WPARAM(0)), None);
                    let t = to_wide_z(text);
                    let _ = SetWindowTextW(e, pcw(&t));
                    y += high + px(12.0);
                    fields.push((e, *fixed));
                }
                Row::Boxes { all, one } => {
                    // More than three stand two by two, so that the form fits a small screen.
                    let beside = if all.len() > 3 { 2 } else { 1 };
                    let room = wide / beside;
                    for (i, (label, on)) in all.iter().enumerate() {
                        let kind = if *one { BS_AUTORADIOBUTTON } else { BS_AUTOCHECKBOX } as u32 | WS_TABSTOP.0 | if i == 0 { WS_GROUP.0 } else { 0 };
                        let id = boxes.len();
                        let x = left + room * (i as i32 % beside);
                        let b = make(w!("BUTTON"), "", kind, WINDOW_EX_STYLE(0), [x, y, px(18.0), px(22.0)], BOX + id, plain);
                        // SS_NOTIFY | SS_CENTERIMAGE
                        make(w!("STATIC"), &tr(label), 0x100 | 0x200, WINDOW_EX_STYLE(0), [x + px(22.0), y, room - px(22.0), px(22.0)], LABEL + id, plain);
                        if *on {
                            SendMessageW(b, BM_SETCHECK, Some(WPARAM(BST_CHECKED.0 as usize)), None);
                        }
                        boxes.push(b);
                        if (i as i32 + 1) % beside == 0 || i + 1 == all.len() {
                            y += px(25.0);
                        }
                    }
                    y += px(8.0);
                }
            }
        }
        // The buttons at the right, the first one answers Enter.
        let names: Vec<String> = buttons.iter().map(|b| tr(b)).chain([tr("Cancel")]).collect();
        let dc = GetDC(Some(h));
        let old = SelectObject(dc, plain.into());
        let widths: Vec<i32> = names
            .iter()
            .map(|n| {
                let u: Vec<u16> = n.encode_utf16().collect();
                let mut s = windows::Win32::Foundation::SIZE::default();
                let _ = GetTextExtentPoint32W(dc, &u, &mut s);
                (s.cx + px(28.0)).max(px(88.0))
            })
            .collect();
        SelectObject(dc, old);
        ReleaseDC(Some(h), dc);
        y += px(4.0);
        let mut x = left + wide - widths.iter().sum::<i32>() - px(8.0) * (widths.len() as i32 - 1);
        for (i, (n, w)) in names.iter().zip(&widths).enumerate() {
            let id = if i == 0 { 1 } else if i == buttons.len() { 2 } else { FIRST + i };
            let kind = if i == 0 { BS_DEFPUSHBUTTON } else { BS_PUSHBUTTON } as u32 | WS_TABSTOP.0 | if i == 0 { WS_GROUP.0 } else { 0 };
            make(w!("BUTTON"), n, kind, WINDOW_EX_STYLE(0), [x, y, *w, px(30.0)], id, plain);
            x += w + px(8.0);
        }
        y += px(30.0) + px(16.0);
        let mut r = RECT { left: 0, top: 0, right: left * 2 + wide, bottom: y };
        let _ = AdjustWindowRectEx(&mut r, style, false, WS_EX_DLGMODALFRAME);
        let mut o = RECT::default();
        if alone {
            let mut m = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(screen, &mut m);
            o = m.rcWork;
        } else {
            let _ = GetWindowRect(owner, &mut o);
        }
        let (w, hi) = (r.right - r.left, r.bottom - r.top);
        let _ = SetWindowPos(h, None, (o.left + o.right - w) / 2, (o.top + (o.bottom - o.top - hi) / 3).max(0), w, hi, SWP_NOZORDER | SWP_NOACTIVATE);
        crate::app_frame::keep_on_screen(h);
        if !alone {
            let _ = EnableWindow(owner, false);
        }
        let _ = ShowWindow(h, SW_SHOW);
        let _ = SetForegroundWindow(h);
        if let Some((e, _)) = fields.iter().find(|f| !f.1) {
            let _ = SetFocus(Some(*e));
            SendMessageW(*e, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
        OPEN.set(true);
        CHOSEN.set(None);
        let mut m = MSG::default();
        while OPEN.get() {
            if !GetMessageW(&mut m, None, 0, 0).as_bool() {
                PostQuitMessage(m.wParam.0 as i32);
                OPEN.set(false);
                break;
            }
            if !IsDialogMessageW(h, &m).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        let answer = CHOSEN.get().map(|button| Answer {
            fields: fields.iter().map(|f| text_of(f.0)).collect(),
            boxes: boxes.iter().map(|b| SendMessageW(*b, BM_GETCHECK, None, None).0 == BST_CHECKED.0 as isize).collect(),
            button,
        });
        // The owner first, so that Windows gives the front back to it.
        if !alone {
            let _ = EnableWindow(owner, true);
        }
        let _ = DestroyWindow(h);
        for b in brushes {
            let _ = DeleteObject(b.into());
        }
        let _ = DeleteObject(plain.into());
        let _ = DeleteObject(mono.into());
        answer
    }
}
