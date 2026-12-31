//! The window that makes, renames, colors, and deletes tags.

use aether_core::uia::Role;
use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

use crate::app_frame::{apply_frame, want_dark};
use crate::canvas::{Canvas, Font, Rect};
use crate::files::tags::{
    create_tag, delete_tag, highlights_enabled, list_tags, rename_tag, rgba, set_highlights_enabled, set_tag_color,
    TAG_PALETTE, TAG_URI_PREFIX, TagDef,
};
use crate::wide::{pcw, to_wide_z};

const TM_CLASS: &str = "AetherRSTagManager";

#[derive(Clone, Debug)]
enum TmHit {
    NewTag,
    ToggleHighlights,
    ColorSwatch(usize),
    CustomColor(usize),
    OpenTag(usize),
    RenameTag(usize),
    DeleteTag(usize),
}

struct TmState {
    hwnd: HWND,
    owner: HWND,
    dark: bool,
    scale: f32,
    w: f32,
    h: f32,
    scroll: f32,
    tags: Vec<TagDef>,
    hits: Vec<(Rect, TmHit)>,
    hover: Option<usize>,
    tracking: bool,
}

thread_local! {
    static TM: RefCell<Option<TmState>> = const { RefCell::new(None) };
}

fn pick_custom_color(owner: HWND, initial_rgb: u32) -> Option<u32> {
    aether_core::dialogs::pick_color(owner, initial_rgb, Some(&TAG_PALETTE))
}

fn refresh_owner_after_tag_change(owner: HWND) {
    crate::files::win::fm_with_win(owner, |w| {
        crate::files::places::sidebar::refresh_drives(w.sidebar);
        let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
    });
}

/// Open (or focus) the interactive Tag Manager window for File Explorer.
pub fn show_manager(owner: HWND) {
    let existing = TM.with(|c| {
        c.try_borrow().ok().and_then(|g| g.as_ref().map(|s| s.hwnd))
    });
    if let Some(h) = existing {
        if !h.0.is_null() && unsafe { IsWindow(Some(h)) }.as_bool() {
            TM.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.tags = list_tags();
                }
            });
            unsafe {
                let _ = InvalidateRect(Some(h), None, false);
                let _ = SetForegroundWindow(h);
            }
            return;
        }
    }

    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls = to_wide_z(TM_CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(tm_proc),
        hInstance: inst.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls),
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };

    let dpi = unsafe { if !owner.0.is_null() { GetDpiForWindow(owner) } else { 96 } }.max(96);
    let scale = dpi as f32 / 96.0;
    let pw = (500.0 * scale).round() as i32;
    let ph = (440.0 * scale).round() as i32;
    let mut orc = RECT::default();
    let (x, y) = if !owner.0.is_null() && unsafe { GetWindowRect(owner, &mut orc) }.is_ok() {
        (orc.left + ((orc.right - orc.left) - pw) / 2, orc.top + ((orc.bottom - orc.top) - ph) / 2)
    } else {
        ((unsafe { GetSystemMetrics(SM_CXSCREEN) } - pw) / 2, (unsafe { GetSystemMetrics(SM_CYSCREEN) } - ph) / 2)
    };
    let title_w = to_wide_z(&crate::lang::tr("Manage Tags"));
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            pcw(&cls),
            pcw(&title_w),
            WS_POPUP | WS_THICKFRAME | WS_CAPTION | WS_SYSMENU,
            x,
            y,
            pw,
            ph,
            Some(owner),
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        return;
    };
    let dark = want_dark();
    apply_frame(hwnd, dark, true);
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe { let _ = DwmExtendFrameIntoClientArea(hwnd, &margins); }
    let mut cr = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut cr); }
    TM.with(|c| {
        *c.borrow_mut() = Some(TmState {
            hwnd,
            owner,
            dark,
            scale,
            w: (cr.right as f32 / scale).max(1.0),
            h: (cr.bottom as f32 / scale).max(1.0),
            scroll: 0.0,
            tags: list_tags(),
            hits: Vec::new(),
            hover: None,
            tracking: false,
        });
    });
    unsafe {
        crate::app_frame::show_first(hwnd);
        let _ = SetForegroundWindow(hwnd);
    }
}

unsafe extern "system" fn tm_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    use windows::Win32::UI::Controls::WM_MOUSELEAVE;
    use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => {
            let pw = (lp.0 & 0xFFFF) as u16 as f32;
            let ph = ((lp.0 >> 16) & 0xFFFF) as u16 as f32;
            TM.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.w = (pw / st.scale).max(1.0);
                    st.h = (ph / st.scale).max(1.0);
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            if wp.0 as u16 == VK_ESCAPE.0 {
                let _ = DestroyWindow(h);
                return LRESULT(0);
            }
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32 / 120.0;
            TM.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let max_s = (st.tags.len() as f32 * 44.0 - (st.h - 110.0)).max(0.0);
                    st.scroll = (st.scroll - delta * 44.0).clamp(0.0, max_s);
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let mut changed = false;
            TM.with(|c| {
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
                    let (lx, ly) = (px / st.scale, py / st.scale);
                    let hov = st.hits.iter().enumerate().rev().find_map(|(i, (r, _))| {
                        (lx >= r.left && lx <= r.right && ly >= r.top && ly <= r.bottom).then_some(i)
                    });
                    if hov != st.hover {
                        st.hover = hov;
                        changed = true;
                    }
                }
            });
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            TM.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.tracking = false;
                    st.hover = None;
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let clicked = TM.with(|c| {
                let b = c.try_borrow().ok()?;
                let st = b.as_ref()?;
                let (lx, ly) = (px / st.scale, py / st.scale);
                let hit = st.hits.iter().rev().find_map(|(r, ht)| {
                    (lx >= r.left && lx <= r.right && ly >= r.top && ly <= r.bottom).then(|| ht.clone())
                })?;
                Some((st.owner, hit, st.tags.clone()))
            });
            if let Some((owner, hit, tags)) = clicked {
                match hit {
                    TmHit::ToggleHighlights => {
                        set_highlights_enabled(!highlights_enabled());
                    }
                    TmHit::NewTag => {
                        if let Some(name) = crate::app_frame::prompt_text(h, "New Tag", "Enter tag name:", "") {
                            let col = TAG_PALETTE[tags.len() % TAG_PALETTE.len()];
                            if create_tag(&name, col) {
                                refresh_owner_after_tag_change(owner);
                            }
                        }
                    }
                    TmHit::ColorSwatch(i) => {
                        if let Some(td) = tags.get(i) {
                            let next_idx = TAG_PALETTE.iter().position(|&c| c == td.color).map_or(0, |p| (p + 1) % TAG_PALETTE.len());
                            set_tag_color(&td.name, TAG_PALETTE[next_idx]);
                            refresh_owner_after_tag_change(owner);
                        }
                    }
                    TmHit::CustomColor(i) => {
                        if let Some(td) = tags.get(i) {
                            if let Some(rgb) = pick_custom_color(h, td.color) {
                                set_tag_color(&td.name, rgb);
                                refresh_owner_after_tag_change(owner);
                            }
                        }
                    }
                    TmHit::OpenTag(i) => {
                        if let Some(td) = tags.get(i) {
                            let uri = format!("{TAG_URI_PREFIX}{}", td.name);
                            crate::files::win::fm_with_win(owner, |w| {
                                let _ = crate::files::nav::browse::fm_navigate_to(w, &uri, false);
                            });
                            let _ = DestroyWindow(h);
                            return LRESULT(0);
                        }
                    }
                    TmHit::RenameTag(i) => {
                        if let Some(td) = tags.get(i) {
                            if let Some(next) = crate::app_frame::prompt_text(h, "Rename Tag", "Enter new tag name:", &td.name) {
                                if rename_tag(&td.name, &next) {
                                    refresh_owner_after_tag_change(owner);
                                }
                            }
                        }
                    }
                    TmHit::DeleteTag(i) => {
                        if let Some(td) = tags.get(i) {
                            let ask = crate::lang::tr("Delete the tag {}? {} files lose it. The files themselves stay.").replacen("{}", &td.name, 1).replacen("{}", &td.count.to_string(), 1);
                            let (ask, title) = (to_wide_z(&ask), to_wide_z(&crate::lang::tr("Tags")));
                            use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_YESNO};
                            let sure = td.count == 0 || MessageBoxW(Some(h), pcw(&ask), pcw(&title), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES;
                            if sure && delete_tag(&td.name) {
                                refresh_owner_after_tag_change(owner);
                            }
                        }
                    }
                }
                TM.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.tags = list_tags();
                    }
                });
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            TM.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let pw = (st.w * st.scale).round().max(1.0) as i32;
                    let ph = (st.h * st.scale).round().max(1.0) as i32;
                    if let Some(cv) = Canvas::new(pw, ph, st.scale) {
                        cv.set_mica(true);
                        cv.backdrop(st.dark);
                        let (ar, ag, ab) = crate::app_frame::adaptive_accent(st.dark);
                        let acc = rgba(ar, ag, ab, 1.0);
                        let text = if st.dark { rgba(245, 245, 248, 1.0) } else { rgba(24, 24, 28, 1.0) };
                        let sub = if st.dark { rgba(168, 172, 182, 1.0) } else { rgba(96, 100, 110, 1.0) };
                        let card = if st.dark { rgba(255, 255, 255, 0.06) } else { rgba(255, 255, 255, 0.88) };
                        let border = if st.dark { rgba(255, 255, 255, 0.10) } else { rgba(0, 0, 0, 0.10) };
                        let btn = if st.dark { rgba(255, 255, 255, 0.09) } else { rgba(0, 0, 0, 0.06) };
                        let btn_h = if st.dark { rgba(255, 255, 255, 0.16) } else { rgba(0, 0, 0, 0.11) };

                        let f_h1 = Font::new("Segoe UI Variable Display", 16.0, 600, false, st.scale);
                        let f_body = Font::new("Segoe UI Variable Text", 12.5, 600, false, st.scale);
                        let f_sub = Font::new("Segoe UI Variable Text", 11.0, 400, false, st.scale);
                        let f_btn = Font::new("Segoe UI Variable Text", 11.0, 600, true, st.scale);

                        let mut hits = Vec::new();
                        cv.text("Manage Tags", &f_h1, Rect { left: 16.0, top: 12.0, right: 200.0, bottom: 38.0 }, text);

                        // Highlight toggle pill
                        let hl_on = highlights_enabled();
                        let hl_r = Rect { left: st.w - 266.0, top: 12.0, right: st.w - 110.0, bottom: 38.0 };
                        let hi = hits.len();
                        cv.fill(hl_r, 6.0, if hl_on { acc } else if st.hover == Some(hi) { btn_h } else { btn });
                        if !hl_on { cv.stroke(hl_r, 6.0, border, 1.0); }
                        cv.text("Highlight tagged files", &f_btn, hl_r, if hl_on { rgba(255, 255, 255, 1.0) } else { text });
                        hits.push((hl_r, TmHit::ToggleHighlights));

                        // "+ New tag" pill
                        let new_r = Rect { left: st.w - 102.0, top: 12.0, right: st.w - 16.0, bottom: 38.0 };
                        let ni = hits.len();
                        cv.fill(new_r, 6.0, if st.hover == Some(ni) { btn_h } else { btn });
                        cv.stroke(new_r, 6.0, border, 1.0);
                        cv.text("+ New tag", &f_btn, new_r, text);
                        hits.push((new_r, TmHit::NewTag));

                        cv.text("Click a color dot to cycle colors, or Color to pick any custom shade. Deleting a tag never deletes your files.", &f_sub, Rect { left: 16.0, top: 44.0, right: st.w - 16.0, bottom: 64.0 }, sub);

                        let list_r = Rect { left: 16.0, top: 70.0, right: st.w - 16.0, bottom: st.h - 14.0 };
                        cv.set_clip(Some(list_r));
                        let mut y = list_r.top - st.scroll;
                        for (i, td) in st.tags.iter().enumerate() {
                            let rr = Rect { left: list_r.left, top: y, right: list_r.right, bottom: y + 38.0 };
                            if rr.bottom >= list_r.top && rr.top <= list_r.bottom {
                                cv.fill(rr, 7.0, card);
                                cv.stroke(rr, 7.0, border, 1.0);
                                let tc = rgba(((td.color >> 16) & 0xFF) as u8, ((td.color >> 8) & 0xFF) as u8, (td.color & 0xFF) as u8, 1.0);
                                let dot = Rect { left: rr.left + 12.0, top: rr.top + 10.0, right: rr.left + 30.0, bottom: rr.top + 28.0 };
                                cv.fill(dot, 9.0, tc);
                                hits.push((dot, TmHit::ColorSwatch(i)));

                                cv.text(crate::lang::keep(&td.name), &f_body, Rect { left: rr.left + 40.0, top: rr.top + 5.0, right: rr.right - 226.0, bottom: rr.top + 23.0 }, text);
                                let cnt = format!("{} {}", td.count, if td.count == 1 { crate::lang::tr("item") } else { crate::lang::tr("items") });
                                cv.text(crate::lang::keep(&cnt), &f_sub, Rect { left: rr.left + 40.0, top: rr.top + 21.0, right: rr.right - 226.0, bottom: rr.bottom - 2.0 }, sub);

                                let mut bx = rr.right - 8.0;
                                for (lbl, w_b, ht) in [
                                    ("Delete", 54.0, TmHit::DeleteTag(i)),
                                    ("Rename", 58.0, TmHit::RenameTag(i)),
                                    ("Color", 48.0, TmHit::CustomColor(i)),
                                    ("Open", 46.0, TmHit::OpenTag(i)),
                                ] {
                                    let br = Rect { left: bx - w_b, top: rr.top + 7.0, right: bx, bottom: rr.bottom - 7.0 };
                                    let bi = hits.len();
                                    cv.fill(br, 5.0, if st.hover == Some(bi) { btn_h } else { btn });
                                    cv.text(lbl, &f_btn, br, text);
                                    hits.push((br, ht));
                                    bx -= w_b + 5.0;
                                }
                            }
                            y += 44.0;
                        }
                        cv.set_clip(None);
                        st.hits = hits;
                        cv.blit_told(hdc, &st.hits, |t| {
                            Some(if matches!(t, TmHit::ToggleHighlights) { Role::Switch(hl_on) } else { Role::Button })
                        });
                    }
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            TM.with(|c| *c.borrow_mut() = None);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}
