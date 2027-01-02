//! The window of Media Player: starting it (one instance), the message loop that paces the frames of a video, media
//! keys, drag and drop, and full screen. What a message leads to is decided in `mouse.rs` and `commands.rs`.
//!
//! The player lives in a thread-local `RefCell`. Anything that can run a modal loop (dialogs, menus) runs outside
//! the borrow, so re-entrant messages still find the player.

use std::cell::RefCell;
use std::time::Instant;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient, UpdateWindow, ValidateRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryFileW, ITaskbarList3, TaskbarList,
    HDROP, THBF_ENABLED, THBN_CLICKED, THB_FLAGS, THB_TOOLTIP, THUMBBUTTON,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::WindowsAndMessaging::*;
use super::engine::{self, Engine, WM_MF_EVENT};
use super::meta::{self, WM_ART};
use super::render::Gpu;
use super::smtc::{self, Smtc, WM_SMTC, WM_SMTC_SEEK};
use super::{draw, vblank, load_queue, save_queue, Hit, Player, T_FRAME, T_HIDE, T_TIP, T_TOAST};
use crate::app_frame::{self, apply_frame, menu_theme, want_dark};
use super::commands::*;
use super::menus::menu;
use super::mouse;

const CLASS: PCWSTR = w!("AetherRSMediaPlayer");
const TITLE: PCWSTR = w!("Media Player");
const REG_RECT: &str = "MediaWindow";
const WM_NCMOUSELEAVE: u32 = 0x02A2;
const WM_MOUSELEAVE: u32 = 0x02A3;

/// `WM_COPYDATA` id: a second launch hands its files to the running player.
const COPY_FILES: usize = 0x4145_4D50;
pub(super) const T_CLICK: usize = 4;

/// Files handed over by a second launch, opened after `WM_COPYDATA` returns.
const WM_OPEN_PENDING: u32 = WM_APP + 6;

thread_local! {
    static PLAYER: RefCell<Option<Player>> = const { RefCell::new(None) };
    static SAVED: RefCell<Option<app_frame::Saved>> = const { RefCell::new(None) };
    static MINI_RECT: RefCell<Option<RECT>> = const { RefCell::new(None) };
    static LAST_COPY: RefCell<Option<Instant>> = const { RefCell::new(None) };
    static PENDING: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn taskbar_msg() -> u32 {
    thread_local! { static ID: u32 = unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) }; }
    ID.with(|x| *x)
}

fn init_thumbbar(h: HWND) {
    unsafe {
        let Ok(tb) = CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER) else { return };
        if tb.HrInit().is_err() {
            return;
        }
        let make = |id: u32, tip: &str| -> THUMBBUTTON {
            let mut b = THUMBBUTTON {
                dwMask: THB_TOOLTIP | THB_FLAGS,
                iId: id,
                dwFlags: THBF_ENABLED,
                ..Default::default()
            };
            let u: Vec<u16> = tip.encode_utf16().take(b.szTip.len() - 1).collect();
            b.szTip[..u.len()].copy_from_slice(&u);
            b
        };
        let btns = [make(THB_PREV, "Previous"), make(THB_PLAY, "Play / Pause"), make(THB_NEXT, "Next")];
        let _ = tb.ThumbBarAddButtons(h, &btns);
        with(|p| {
            p.tb = Some(tb);
            p.sync_timeline();
        });
    }
}

pub(super) fn set_mini(h: HWND, on: bool) {
    let is_mini = with(|p| p.mini).unwrap_or(false);
    if on == is_mini {
        return;
    }
    if on {
        if with(|p| p.full).unwrap_or(false) {
            set_full(h, false);
        }
        let mut r = RECT::default();
        unsafe { let _ = GetWindowRect(h, &mut r); }
        MINI_RECT.with(|m| *m.borrow_mut() = Some(r));
        let (scale, is_video) = with(|p| {
            p.mini = true;
            p.queue_open = false;
            p.lib_open = false;
            (p.scale, p.has_video)
        })
        .unwrap_or((1.0, false));
        let (w, hh) = if is_video {
            ((480.0 * scale).round() as i32, (270.0 * scale).round() as i32)
        } else {
            ((430.0 * scale).round() as i32, (156.0 * scale).round() as i32)
        };
        // Position video PiP cleanly in the bottom-right corner of the active monitor work area.
        let (px, py) = if is_video {
            use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            // SAFETY: valid MONITORINFO struct with cbSize set.
            if unsafe { GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi) }.as_bool() {
                let pad = (18.0 * scale).round() as i32;
                ((mi.rcWork.right - w - pad).max(mi.rcWork.left), (mi.rcWork.bottom - hh - pad).max(mi.rcWork.top))
            } else {
                (r.left, r.top)
            }
        } else {
            (r.left, r.top)
        };
        unsafe {
            let _ = SetWindowPos(h, Some(HWND_TOPMOST), px, py, w, hh, SWP_SHOWWINDOW);
        }
    } else {
        with(|p| p.mini = false);
        if let Some(r) = MINI_RECT.with(|m| m.borrow_mut().take()) {
            unsafe {
                let _ = SetWindowPos(h, Some(HWND_NOTOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_SHOWWINDOW);
            }
        } else {
            unsafe {
                let _ = SetWindowPos(h, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            }
        }
    }
    with(|p| {
        p.poke();
        p.redraw();
    });
}

pub(super) fn with<R>(f: impl FnOnce(&mut Player) -> R) -> Option<R> {
    PLAYER.with(|v| v.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn settings_msg() -> u32 {
    thread_local! { static ID: u32 = app_frame::settings_msg(); }
    ID.with(|x| *x)
}

pub(super) fn retheme(h: HWND) {
    let dark = want_dark();
    apply_frame(h, dark, false);
    menu_theme(dark);
    with(|p| {
        p.dark = dark;
        p.redraw();
    });
}

pub(super) fn set_full(h: HWND, on: bool) {
    let is_full = with(|p| p.full).unwrap_or(false);
    if on == is_full {
        return;
    }
    if on {
        with(|p| p.full = true);
        let saved = app_frame::enter_full(h);
        SAVED.with(|s| *s.borrow_mut() = Some(saved));
    } else {
        with(|p| p.full = false);
        if let Some(saved) = SAVED.with(|s| s.borrow_mut().take()) {
            app_frame::leave_full(h, saved);
        }
    }
    with(|p| {
        p.poke();
        p.redraw();
    });
}

/// Replace the queue with `paths` (files, `.m3u/.m3u8` playlists, or folders) and play, or add them to the end.
pub(super) fn open_paths(paths: Vec<String>, append: bool) {
    let mut expanded = Vec::new();
    for p in paths {
        let low = p.to_ascii_lowercase();
        if low.ends_with(".m3u") || low.ends_with(".m3u8") {
            expanded.extend(super::extras::parse_m3u(std::path::Path::new(&p)));
        } else {
            expanded.push(p);
        }
    }
    let list = meta::expand(&expanded);
    if list.is_empty() {
        with(|p| p.say("There's nothing here that Media Player can play"));
        return;
    }
    let first = list.first().cloned();
    with(|p| {
        if append {
            p.append(list);
        } else {
            p.set_queue(list, 0, true);
        }
    });
    if let (false, Some(f)) = (append, first) {
        let shown = super::recent::record(&f);
        with(|p| p.recent = shown);
    }
}

/// Save a tight top-down 32-bit BGRA frame buffer as a timestamped PNG in `Pictures\Screenshots`.
pub(super) fn save_snapshot_png(bgra: &[u8], w: u32, hh: u32) -> Result<std::path::PathBuf, String> {
    if w == 0 || hh == 0 || bgra.len() < (w as usize) * (hh as usize) * 4 {
        return Err("Empty video frame".into());
    }
    let pics = aether_core::folders::pictures()
        .unwrap_or_else(|| std::path::PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default()).join("Pictures"));
    let dir = pics.join("Screenshots");
    let _ = std::fs::create_dir_all(&dir);
    // SAFETY: GetLocalTime writes into a valid local SYSTEMTIME struct.
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let fname = format!(
        "AetherMedia_{:04}{:02}{:02}_{:02}{:02}{:02}.png",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    );
    let out = dir.join(fname);
    crate::photos::save::write_png(&out.to_string_lossy(), bgra, w, hh)?;
    Ok(out)
}

/// Copy a tight top-down 32-bit BGRA frame buffer to the Windows clipboard as a `CF_DIB`.
pub(super) fn copy_bgra_to_clipboard(h: HWND, bgra: &[u8], w: u32, hh: u32) -> bool {
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::Graphics::Gdi::{BITMAPINFOHEADER, BI_RGB};
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    const CF_DIB: u32 = 8;
    let (wu, hu) = (w as usize, hh as usize);
    let row = wu.saturating_mul(4);
    let img_bytes = row.saturating_mul(hu);
    if img_bytes == 0 || bgra.len() < img_bytes {
        return false;
    }
    let head = std::mem::size_of::<BITMAPINFOHEADER>();
    // SAFETY: the block has `head + img_bytes` bytes, which is what is written; Windows owns it once
    // SetClipboardData has worked.
    unsafe {
        let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, head + img_bytes) else { return false };
        let dst = GlobalLock(mem) as *mut u8;
        if dst.is_null() {
            let _ = GlobalFree(Some(mem));
            return false;
        }
        let bih = BITMAPINFOHEADER {
            biSize: head as u32,
            biWidth: w as i32,
            biHeight: hh as i32, // bottom-up DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: img_bytes as u32,
            ..Default::default()
        };
        std::ptr::copy_nonoverlapping(&bih as *const _ as *const u8, dst, head);
        let out = std::slice::from_raw_parts_mut(dst.add(head), img_bytes);
        for y in 0..hu {
            let src_row = &bgra[y * row..(y + 1) * row];
            let dst_row = &mut out[(hu - 1 - y) * row..(hu - y) * row];
            dst_row.copy_from_slice(src_row);
        }
        let _ = GlobalUnlock(mem);
        if OpenClipboard(Some(h)).is_err() {
            let _ = GlobalFree(Some(mem));
            return false;
        }
        let _ = EmptyClipboard();
        let ok = SetClipboardData(CF_DIB, Some(HANDLE(mem.0))).is_ok();
        let _ = CloseClipboard();
        if !ok {
            let _ = GlobalFree(Some(mem));
        }
        ok
    }
}

pub(super) fn mouse_xy(lp: LPARAM) -> (f32, f32) {
    ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32)
}

pub(super) fn held(k: VIRTUAL_KEY) -> bool {
    // SAFETY: plain call.
    unsafe { GetKeyState(k.0 as i32) < 0 }
}

fn receive_files(paths: Vec<String>) {
    if paths.is_empty() {
        return;
    }
    // Explorer starts one process per selected file: files that arrive together are queued together.
    let batch = LAST_COPY.with(|l| {
        let b = l.borrow().map(|t| t.elapsed().as_millis() < 1500).unwrap_or(false);
        *l.borrow_mut() = Some(Instant::now());
        b
    });
    open_paths(paths, batch);
}

/// Paths from the command line (files, folders, or URLs), made absolute.
fn arg_paths() -> Vec<String> {
    std::env::args()
        .skip(1)
        .filter(|a| a.contains("://") || std::path::Path::new(a).exists())
        .map(|a| {
            if a.contains("://") {
                a
            } else {
                std::path::absolute(&a).map(|p| p.to_string_lossy().into_owned()).unwrap_or(a)
            }
        })
        .collect()
}

/// Hand the files to a player that is already running and bring it to the front.
fn forward(other: HWND, paths: &[String]) {
    if !paths.is_empty() && !aether_core::copydata::send_text(other, COPY_FILES, &paths.join("\n")) {
        crate::log::log("media: the player that runs did not take the files");
    }
    // SAFETY: plain calls for a window of ours.
    unsafe {
        if IsIconic(other).as_bool() {
            let _ = ShowWindow(other, SW_RESTORE);
        }
        let _ = SetForegroundWindow(other);
    }
}

/// Paint the next video frame when the engine has one; otherwise wait for the screen or a message, never longer
/// than a moment: the window has to answer also while the screen changes.
fn frame_tick() {
    let drew = with(|p| {
        p.check_ab_loop();
        let fresh = p.gpu.check_unoccluded() && p.take_frame();
        if fresh {
            draw::paint(p);
        }
        fresh
    })
    .unwrap_or(false);
    if !drew {
        vblank::wait(with(|p| p.gpu.screen()).flatten());
    }
}

/// A timer of this window has run out.
fn timer(h: HWND, id: usize) {
    match id {
        T_HIDE => {
            with(|p| p.hide_tick());
        }
        T_TOAST => {
            with(|p| {
                p.kill(T_TOAST);
                p.toast = None;
                p.redraw();
            });
        }
        T_TIP => {
            with(|p| {
                p.kill(T_TIP);
                p.tip = p.hot;
                p.redraw();
            });
        }
        T_FRAME => {
            with(|p| {
                if p.frame_tick() {
                    draw::paint(p);
                }
            });
        }
        super::T_MODAL => {
            with(|p| {
                if p.wants_frames() && p.frame_tick() {
                    draw::paint(p);
                }
            });
        }
        T_CLICK => {
            with(|p| {
                p.kill(T_CLICK);
                p.why = "click on the picture";
            });
            command(h, C_PLAY_PAUSE);
        }
        _ => {}
    }
}

/// What the player of Windows says about the file that is open.
fn on_event(p: &mut Player, ev: u32, code: i32) {
    match ev {
        engine::EV_LOADED => p.on_loaded(),
        engine::EV_FORMAT => {
            if let Some(e) = &p.eng {
                p.vsize = e.video_size().unwrap_or(p.vsize);
                p.has_video = e.has_video();
            }
            p.redraw();
        }
        engine::EV_PLAYING => p.engine_plays(true),
        engine::EV_PAUSE => p.engine_plays(false),
        engine::EV_ENDED => {
            p.why = "end";
            p.next(false);
        }
        engine::EV_ERROR | engine::EV_LOST | engine::EV_STREAM => {
            p.gpu.check();
            if p.gpu.gone {
                p.revive();
            } else if ev == engine::EV_ERROR {
                p.on_error(code);
            } else {
                crate::log::log(&format!("media: the engine reports event {ev} ({code:#x})"));
            }
        }
        engine::EV_DURATION | engine::EV_SEEKED => {
            p.sync_timeline();
            p.redraw();
        }
        engine::EV_TIME => {
            p.check_ab_loop();
            if !p.wants_frames() {
                p.redraw();
            }
        }
        _ => {}
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: called by the system on the UI thread for our window.
    unsafe {
        match m {
            WM_NCCALCSIZE if wp.0 != 0 => {
                if IsZoomed(h).as_bool() && !with(|p| p.full).unwrap_or(false) {
                    let p = &mut *(lp.0 as *mut NCCALCSIZE_PARAMS);
                    let dpi = GetDpiForWindow(h).max(96);
                    let f = windows::Win32::UI::HiDpi::GetSystemMetricsForDpi(SM_CXFRAME, dpi)
                        + windows::Win32::UI::HiDpi::GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                    p.rgrc[0].left += f;
                    p.rgrc[0].top += f;
                    p.rgrc[0].right -= f;
                    p.rgrc[0].bottom -= f;
                }
                return LRESULT(0);
            }
            WM_NCHITTEST => {
                let (sx, sy) = mouse_xy(lp);
                let mut pt = POINT { x: sx as i32, y: sy as i32 };
                let _ = ScreenToClient(h, &mut pt);
                LRESULT(mouse::part_at(pt.x as f32, pt.y as f32, IsZoomed(h).as_bool()) as isize)
            }
            WM_NCMOUSEMOVE => {
                let want = (wp.0 as u32 == HTMAXBUTTON).then_some(Hit::CapMax);
                let changed = with(|p| {
                    if p.hot != want {
                        p.hot = want;
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
                if changed {
                    with(draw::paint);
                }
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
                DefWindowProcW(h, m, wp, lp)
            }
            WM_NCMOUSELEAVE => {
                let changed = with(|p| {
                    if p.hot == Some(Hit::CapMax) {
                        p.hot = None;
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
                if changed {
                    with(draw::paint);
                }
                LRESULT(0)
            }
            WM_NCLBUTTONDOWN if wp.0 as u32 == HTMAXBUTTON => {
                let zoomed = IsZoomed(h).as_bool();
                let _ = ShowWindow(h, if zoomed { SW_RESTORE } else { SW_MAXIMIZE });
                return LRESULT(0);
            }
            WM_PAINT => {
                with(draw::paint);
                let _ = ValidateRect(Some(h), None);
                // A picture that was left out has to come after all, or a paused window would keep the old one.
                with(|p| {
                    if p.gpu.missed {
                        p.redraw();
                    }
                });
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_SIZE => {
                if wp.0 as u32 != SIZE_MINIMIZED {
                    with(draw::paint);
                }
                LRESULT(0)
            }
            WM_GETMINMAXINFO => {
                let mi = &mut *(lp.0 as *mut MINMAXINFO);
                let s = GetDpiForWindow(h).max(96) as i32;
                let mini = with(|p| p.mini).unwrap_or(false);
                mi.ptMinTrackSize = if mini {
                    POINT { x: 340 * s / 96, y: 136 * s / 96 }
                } else {
                    POINT { x: 500 * s / 96, y: 360 * s / 96 }
                };
                LRESULT(0)
            }
            WM_DPICHANGED => {
                let dpi = (wp.0 & 0xFFFF) as f32;
                with(|p| {
                    p.scale = dpi / 96.0;
                    p.gpu.fmts = None;
                });
                let r = &*(lp.0 as *const RECT);
                let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                LRESULT(0)
            }
            WM_SETCURSOR => {
                let hidden = with(|p| p.video_mode() && p.bar_hidden).unwrap_or(false);
                if hidden && (lp.0 & 0xFFFF) as u32 == HTCLIENT {
                    SetCursor(None);
                    return LRESULT(1);
                }
                DefWindowProcW(h, m, wp, lp)
            }
            WM_MOUSEMOVE => {
                let (x, y) = mouse_xy(lp);
                mouse::moved(h, x, y);
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                with(|p| {
                    p.mouse = (-1.0, -1.0);
                    if p.drag.is_none() {
                        p.hot = None;
                        p.tip = None;
                    }
                    if p.video_mode() && !p.bar_hidden {
                        p.timer(T_HIDE, 400);
                    }
                    p.redraw();
                });
                LRESULT(0)
            }
            WM_ACTIVATE => {
                let active = (wp.0 & 0xFFFF) != WA_INACTIVE as usize;
                if active {
                    with(|p| {
                        p.gpu.occluded = false;
                        p.redraw();
                    });
                } else {
                    let had_drag = with(|p| {
                        let d = p.drag.is_some() || p.pressed.is_some();
                        p.drag = None;
                        p.pressed = None;
                        d
                    })
                    .unwrap_or(false);
                    if had_drag {
                        let _ = ReleaseCapture();
                    }
                }
                DefWindowProcW(h, m, wp, lp)
            }
            WM_MOUSEACTIVATE => {
                let front = GetForegroundWindow() == h;
                with(|p| p.raised = !front && (lp.0 >> 16) as u32 & 0xFFFF == WM_LBUTTONDOWN);
                DefWindowProcW(h, m, wp, lp)
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let (x, y) = mouse_xy(lp);
                mouse::pressed(h, x, y, m == WM_LBUTTONDBLCLK);
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y) = mouse_xy(lp);
                mouse::released(h, x, y);
                LRESULT(0)
            }
            WM_RBUTTONUP => {
                let (x, y) = mouse_xy(lp);
                mouse::right(h, x, y);
                LRESULT(0)
            }
            WM_CONTEXTMENU => {
                if lp.0 == -1 {
                    let mut pt = POINT { x: 40, y: 40 };
                    let _ = ClientToScreen(h, &mut pt);
                    menu(h, pt, None, false);
                    return LRESULT(0);
                }
                DefWindowProcW(h, m, wp, lp)
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32 / 120.0;
                let mut pt = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
                let _ = ScreenToClient(h, &mut pt);
                with(|p| mouse::wheel(p, delta, pt.x as f32, pt.y as f32));
                LRESULT(0)
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let vk = wp.0 as u16;
                let alt = m == WM_SYSKEYDOWN;
                if vk == VK_TAB.0 {
                    // Tab goes over the buttons, so they must be there.
                    with(|p| p.poke());
                }
                if let Some(id) = key_cmd(vk, held(VK_CONTROL), held(VK_SHIFT), alt) {
                    // A key that is held down repeats itself; on and off again would make the video stutter.
                    if lp.0 >> 30 & 1 == 1 && matches!(id, C_PLAY_PAUSE | C_FULL | C_MUTE | C_MINI) {
                        return LRESULT(0);
                    }
                    with(|p| {
                        p.poke();
                        p.stops_by(id, "keyboard");
                    });
                    if (VK_MEDIA_NEXT_TRACK.0..=VK_MEDIA_PLAY_PAUSE.0).contains(&vk) {
                        transport(h, id, super::steady::KEY);
                    } else {
                        command(h, id);
                    }
                    return LRESULT(0);
                }
                DefWindowProcW(h, m, wp, lp)
            }
            WM_APPCOMMAND => {
                let cmd = ((lp.0 >> 16) as u16 & !0xF000) as u32;
                let id = match cmd {
                    14 => C_PLAY_PAUSE,
                    46 => C_PLAY,
                    47 => C_PAUSE,
                    11 => C_NEXT,
                    12 => C_PREV,
                    13 => C_STOP,
                    _ => return DefWindowProcW(h, m, wp, lp),
                };
                transport(h, id, super::steady::WINDOW);
                LRESULT(1)
            }
            WM_TIMER => {
                timer(h, wp.0);
                LRESULT(0)
            }
            x if x == WM_MF_EVENT => {
                with(|p| on_event(p, wp.0 as u32, lp.0 as i32));
                LRESULT(0)
            }
            x if x == WM_ART => {
                if let Some(a) = meta::ARTS.take(h, lp) {
                    with(|p| p.set_art(a));
                }
                LRESULT(0)
            }
            x if x == super::extras::WM_MEDIA_THUMB => {
                if let Some(t) = super::extras::MEDIA_THUMBS.take(h, lp) {
                    with(|p| p.on_media_thumb(t));
                }
                LRESULT(0)
            }
            x if x == WM_SMTC => {
                let id = match wp.0 {
                    smtc::B_PLAY => C_PLAY,
                    smtc::B_PAUSE => C_PAUSE,
                    smtc::B_STOP => C_STOP,
                    smtc::B_NEXT => C_NEXT,
                    smtc::B_PREV => C_PREV,
                    _ => return LRESULT(0),
                };
                transport(h, id, super::steady::CONTROLS);
                LRESULT(0)
            }
            x if x == WM_SMTC_SEEK => {
                with(|p| p.seek_to(wp.0 as f64 / 1000.0));
                LRESULT(0)
            }
            WM_COPYDATA => {
                if let Some(list) = aether_core::copydata::text(lp, COPY_FILES) {
                    // Copy the files and open them after SendMessage returns, so the sender isn't held while
                    // folders are scanned.
                    let paths: Vec<String> = list.split('\n').filter(|s| !s.is_empty()).map(str::to_string).collect();
                    PENDING.with(|q| q.borrow_mut().extend(paths));
                    let _ = PostMessageW(Some(h), WM_OPEN_PENDING, WPARAM(0), LPARAM(0));
                    return LRESULT(1);
                }
                DefWindowProcW(h, m, wp, lp)
            }
            x if x == WM_OPEN_PENDING => {
                let paths = PENDING.with(|q| std::mem::take(&mut *q.borrow_mut()));
                receive_files(paths);
                LRESULT(0)
            }
            WM_DROPFILES => {
                let hd = HDROP(wp.0 as *mut _);
                let n = DragQueryFileW(hd, u32::MAX, None);
                let mut paths = Vec::new();
                for i in 0..n {
                    let len = DragQueryFileW(hd, i, None) as usize;
                    let mut buf = vec![0u16; len + 1];
                    DragQueryFileW(hd, i, Some(&mut buf));
                    paths.push(String::from_utf16_lossy(&buf[..len]));
                }
                DragFinish(hd);
                let append = held(VK_CONTROL) || held(VK_SHIFT);
                open_paths(paths, append);
                let _ = SetForegroundWindow(h);
                LRESULT(0)
            }
            // Moving the window, and a dialog of ours in front of it.
            WM_ENTERSIZEMOVE | WM_EXITSIZEMOVE | WM_ENABLE => {
                let on = if m == WM_ENABLE { wp.0 == 0 } else { m == WM_ENTERSIZEMOVE };
                with(|p| p.set_modal(on));
                DefWindowProcW(h, m, wp, lp)
            }
            WM_ENTERMENULOOP => {
                with(|p| {
                    p.menu_open = true;
                    p.set_modal(true);
                });
                DefWindowProcW(h, m, wp, lp)
            }
            WM_EXITMENULOOP => {
                with(|p| {
                    p.menu_open = false;
                    p.set_modal(false);
                });
                DefWindowProcW(h, m, wp, lp)
            }
            WM_SYSCOLORCHANGE => {
                retheme(h);
                DefWindowProcW(h, m, wp, lp)
            }
            WM_SETTINGCHANGE => {
                if lp.0 != 0 {
                    let s = PCWSTR(lp.0 as *const u16).to_string().unwrap_or_default();
                    if s == "ImmersiveColorSet" {
                        retheme(h);
                    }
                }
                DefWindowProcW(h, m, wp, lp)
            }
            WM_COMMAND => {
                let code = ((wp.0 >> 16) & 0xFFFF) as u32;
                let id = (wp.0 & 0xFFFF) as u32;
                if code == THBN_CLICKED {
                    match id {
                        THB_PREV => command(h, C_PREV),
                        THB_PLAY => command(h, C_PLAY_PAUSE),
                        THB_NEXT => command(h, C_NEXT),
                        _ => {}
                    }
                    return LRESULT(0);
                }
                DefWindowProcW(h, m, wp, lp)
            }
            WM_CLOSE => {
                let normal = SAVED.with(|s| s.borrow().map(|x| x.wp));
                app_frame::save_window(h, REG_RECT, normal);
                with(|p| save_queue(p));
                let _ = DestroyWindow(h);
                LRESULT(0)
            }
            WM_DESTROY => {
                let taken = PLAYER.with(|v| v.try_borrow_mut().ok().and_then(|mut g| g.take()));
                if let Some(mut p) = taken {
                    p.smtc = None;
                    if let Some(e) = p.eng.take() {
                        e.shutdown();
                    }
                }
                SetThreadExecutionState(ES_CONTINUOUS);
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => {
                if m == taskbar_msg() && m != 0 {
                    init_thumbbar(h);
                    return LRESULT(0);
                }
                if m == settings_msg() && m != 0 {
                    retheme(h);
                    return LRESULT(0);
                }
                DefWindowProcW(h, m, wp, lp)
            }
        }
    }
}

pub fn run() -> i32 {
    let args = arg_paths();
    // SAFETY: standard Win32 process and window initialization on the UI thread.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if let Ok(other) = FindWindowW(CLASS, PCWSTR::null()) {
            if !other.is_invalid() {
                forward(other, &args);
                return 0;
            }
        }
        let _ = OleInitialize(None);
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let (big, small) = crate::app_frame::load_app_icons();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: inst.into(),
            hIcon: big,
            hIconSm: small,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let h = match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            TITLE,
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            None,
            None,
            Some(inst.into()),
            None,
        ) {
            Ok(h) => h,
            Err(_) => return 1,
        };
        let gpu = match Gpu::new(h) {
            Ok(g) => g,
            Err(_) => {
                let _ = crate::lang::MessageBoxW(Some(h), w!("Media Player can't start because Direct3D isn't available."), TITLE, MB_ICONERROR);
                return 1;
            }
        };
        let eng = Engine::new(h, &gpu.dev).ok();
        let dark = want_dark();
        let mut p = Player::new(h, gpu, eng, dark);
        p.scale = GetDpiForWindow(h).max(96) as f32 / 96.0;
        p.smtc = Smtc::new(h);
        PLAYER.with(|v| *v.borrow_mut() = Some(p));
        apply_frame(h, dark, false);
        menu_theme(dark);
        aether_shell_core::guide::on(h, "media");
        if !app_frame::restore_window(h, REG_RECT) {
            let s = GetDpiForWindow(h).max(96) as i32;
            let (w, hh) = (1000 * s / 96, 640 * s / 96);
            let mut wa = RECT::default();
            let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut wa as *mut RECT as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            let x = wa.left + ((wa.right - wa.left) - w).max(0) / 2;
            let y = wa.top + ((wa.bottom - wa.top) - hh).max(0) / 2;
            let _ = SetWindowPos(h, None, x, y, w, hh, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
            app_frame::show_first(h);
        } else {
            let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
            let _ = ShowWindow(h, SW_SHOW);
        }
        DragAcceptFiles(h, true);
        if !args.is_empty() {
            // Files Explorer hands to more processes right after this one belong to the same queue.
            LAST_COPY.with(|l| *l.borrow_mut() = Some(Instant::now()));
            open_paths(args, false);
        } else {
            with(|p| p.refresh_library());
        }
        let _ = UpdateWindow(h);

        let mut msg = MSG::default();
        loop {
            with(|p| {
                if p.gpu.gone {
                    p.revive();
                }
            });
            let frames = with(|p| p.wants_frames()).unwrap_or(false) && !IsIconic(h).as_bool();
            if !frames {
                if GetMessageW(&mut msg, None, 0, 0).0 <= 0 {
                    break;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
                continue;
            }
            let mut quit = false;
            let mut processed = 0u32;
            while processed < 16 && PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                processed += 1;
                if msg.message == WM_QUIT {
                    quit = true;
                    break;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
                if msg.message == WM_PAINT {
                    // Drawing waits for the screen. Something that asks for it all the time must not hold up the rest.
                    break;
                }
            }
            if quit {
                break;
            }
            frame_tick();
        }
        OleUninitialize();
        msg.wParam.0 as i32
    }
}

pub(super) fn has_saved_queue() -> bool {
    load_queue().is_some()
}
