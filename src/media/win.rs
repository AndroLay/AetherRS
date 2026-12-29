//! Media Player window: process start (single instance), the message loop that paces video frames, commands,
//! menus, keyboard, mouse, media keys, drag and drop, and full screen.
//!
//! The player lives in a thread-local `RefCell`. Anything that can run a modal loop (dialogs, menus) runs outside
//! the borrow, so re-entrant messages still find the player.

use std::cell::RefCell;
use std::time::Instant;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient, UpdateWindow, ValidateRect};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryFileW, ITaskbarList3, SHGetStockIconInfo, TaskbarList,
    HDROP, SHGSI_ICON, SHGSI_LARGEICON, SHGSI_SMALLICON, SHSTOCKICONINFO, SIID_AUDIOFILES,
    THBF_ENABLED, THBN_CLICKED, THB_FLAGS, THB_TOOLTIP, THUMBBUTTON,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::engine::{self, Engine, WM_MF_EVENT};
use super::meta::{self, Art, WM_ART};
use super::render::Gpu;
use super::smtc::{self, Smtc, WM_SMTC, WM_SMTC_SEEK};
use super::{dialogs, draw, load_queue, save_queue, Aspect, Hit, Player, ROW, SPEEDS, T_FRAME, T_HIDE, T_TIP, T_TOAST};
use crate::app_frame::{self, apply_frame, menu_theme, want_dark};

const CLASS: PCWSTR = w!("AetherRSMediaPlayer");
const TITLE: PCWSTR = w!("Media Player");
const REG_RECT: &str = "MediaWindow";
const WM_NCMOUSELEAVE: u32 = 0x02A2;
const WM_MOUSELEAVE: u32 = 0x02A3;
/// `WM_COPYDATA` id: a second launch hands its files to the running player.
const COPY_FILES: usize = 0x4145_4D50;
const T_CLICK: usize = 4;
/// Files handed over by a second launch, opened after `WM_COPYDATA` returns.
const WM_OPEN_PENDING: u32 = WM_APP + 6;

const C_OPEN_FILE: u32 = 1;
const C_OPEN_FOLDER: u32 = 2;
const C_PLAY_PAUSE: u32 = 3;
const C_PREV: u32 = 4;
const C_NEXT: u32 = 5;
const C_STOP: u32 = 6;
const C_SHUFFLE: u32 = 7;
const C_REPEAT: u32 = 8;
const C_MUTE: u32 = 9;
const C_VOL_UP: u32 = 10;
const C_VOL_DOWN: u32 = 11;
const C_FULL: u32 = 12;
const C_ESC: u32 = 13;
const C_QUEUE: u32 = 14;
const C_FWD: u32 = 15;
const C_BACK: u32 = 16;
const C_SHOW_FOLDER: u32 = 17;
const C_PROPS: u32 = 18;
const C_CLOSE: u32 = 19;
const C_CLEAR: u32 = 20;
const C_PLAY: u32 = 21;
const C_PAUSE: u32 = 22;
const C_LIBRARY: u32 = 23;
const C_MINI: u32 = 24;
const C_LOAD_SUB: u32 = 25;
const C_TOGGLE_SUB: u32 = 26;
const C_SAVE_M3U: u32 = 27;
const C_ASPECT_CYCLE: u32 = 28;
const C_SLOWER: u32 = 29;
const C_FASTER: u32 = 30;
const C_STEP: u32 = 31;
const C_STEP_BACK: u32 = 32;
const C_NEXT_AUDIO: u32 = 33;
const C_NORMAL: u32 = 34;
const C_RESUME: u32 = 35;
const C_CLEAR_RECENT: u32 = 36;
const C_ALWAYS_TOP: u32 = 37;
const C_COPY_FRAME: u32 = 38;
const C_ASPECT_BASE: u32 = 120;
/// Files opened lately.
const C_RECENT: u32 = 500;
/// Audio track menu: base + stream number.
const C_AUDIO: u32 = 400;
const C_LIB_PLAY: u32 = 220;
const C_LIB_NEXT: u32 = 221;
const C_LIB_ADD: u32 = 222;
const C_LIB_FOLDER: u32 = 223;
const THB_PREV: u32 = 901;
const THB_PLAY: u32 = 902;
const THB_NEXT: u32 = 903;
const C_SPEED: u32 = 100;
const C_ROW_PLAY: u32 = 200;
const C_ROW_NEXT: u32 = 201;
const C_ROW_REMOVE: u32 = 202;
const C_ROW_FOLDER: u32 = 203;
const C_ROW_PROPS: u32 = 204;
const C_SEEK_PCT: u32 = 300;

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

fn set_mini(h: HWND, on: bool) {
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
        let scale = with(|p| {
            p.mini = true;
            p.queue_open = false;
            p.lib_open = false;
            p.scale
        })
        .unwrap_or(1.0);
        let w = (430.0 * scale).round() as i32;
        let hh = (156.0 * scale).round() as i32;
        unsafe {
            let _ = SetWindowPos(h, Some(HWND_TOPMOST), r.left, r.top, w, hh, SWP_SHOWWINDOW);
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

fn with<R>(f: impl FnOnce(&mut Player) -> R) -> Option<R> {
    PLAYER.with(|v| v.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn settings_msg() -> u32 {
    thread_local! { static ID: u32 = app_frame::settings_msg(); }
    ID.with(|x| *x)
}

fn retheme(h: HWND) {
    let dark = want_dark();
    apply_frame(h, dark, false);
    menu_theme(dark);
    with(|p| {
        p.dark = dark;
        p.redraw();
    });
}

fn set_full(h: HWND, on: bool) {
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
fn open_paths(paths: Vec<String>, append: bool) {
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

/// Copy a tight top-down 32-bit BGRA frame buffer to the Windows clipboard as a `CF_DIB`.
fn copy_bgra_to_clipboard(h: HWND, bgra: &[u8], w: u32, hh: u32) -> bool {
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

fn command(h: HWND, id: u32) {
    match id {
        C_OPEN_FILE => {
            let files = dialogs::open_files(h);
            if !files.is_empty() {
                open_paths(files, false);
            }
        }
        C_OPEN_FOLDER => {
            if let Some(dir) = dialogs::open_folder(h) {
                open_paths(vec![dir], false);
            }
        }
        C_FULL => {
            let full = with(|p| p.full).unwrap_or(false);
            set_full(h, !full);
        }
        C_MINI => {
            let mini = with(|p| p.mini).unwrap_or(false);
            set_mini(h, !mini);
        }
        C_ALWAYS_TOP => {
            let is_top = (unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0) != 0;
            let after = if is_top { HWND_NOTOPMOST } else { HWND_TOPMOST };
            let _ = unsafe { SetWindowPos(h, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
            with(|p| p.say(if is_top { "Always on top: Off" } else { "Always on top: On" }));
        }
        C_COPY_FRAME => {
            let frame = with(|p| p.gpu.read_current_frame_bgra()).flatten();
            if let Some((bgra, w, hh)) = frame {
                if copy_bgra_to_clipboard(h, &bgra, w, hh) {
                    with(|p| p.say("Frame copied to clipboard"));
                } else {
                    with(|p| p.say("Could not copy frame"));
                }
            } else {
                with(|p| p.say("No video frame available"));
            }
        }
        C_LOAD_SUB => {
            if let Some(sub_path) = dialogs::open_subtitle(h) {
                if let Ok(raw) = std::fs::read_to_string(&sub_path) {
                    let cues = super::extras::parse_subtitles(&raw);
                    let n = cues.len();
                    with(|p| {
                        p.subs = cues;
                        p.subs_on = true;
                        p.say(if n > 0 { format!("Loaded {n} subtitle cues") } else { "No subtitles found in file".into() });
                        p.redraw();
                    });
                }
            }
        }
        C_SAVE_M3U => {
            let items = with(|p| p.queue.clone()).unwrap_or_default();
            if !items.is_empty() {
                if let Some(dst) = dialogs::save_playlist(h) {
                    let ok = super::extras::save_m3u(std::path::Path::new(&dst), &items).is_ok();
                    with(|p| p.say(if ok { "Playlist saved" } else { "Could not save playlist" }));
                }
            }
        }
        C_ESC => {
            if with(|p| p.full).unwrap_or(false) {
                set_full(h, false);
            } else if with(|p| p.mini).unwrap_or(false) {
                set_mini(h, false);
            } else {
                with(|p| {
                    if p.queue_open || p.lib_open {
                        p.queue_open = false;
                        p.lib_open = false;
                        p.redraw();
                    }
                });
            }
        }
        C_SHOW_FOLDER => {
            if let Some(c) = with(|p| p.current().map(str::to_string)).flatten() {
                dialogs::show_in_folder(&c);
            }
        }
        C_PROPS => {
            if let Some(c) = with(|p| p.current().map(str::to_string)).flatten() {
                dialogs::properties(h, &c);
            }
        }
        C_CLOSE => {
            // SAFETY: posts to our own window.
            unsafe {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        _ => {
            with(|p| player_command(p, id));
        }
    }
}

/// Commands that need no modal UI.
fn player_command(p: &mut Player, id: u32) {
    match id {
        C_PLAY_PAUSE => p.toggle_play(),
        C_PLAY => p.play(),
        C_PAUSE => p.pause(),
        C_STOP => p.stop(),
        C_PREV => p.prev(),
        C_NEXT => p.next(true),
        C_SHUFFLE => p.toggle_shuffle(),
        C_REPEAT => p.cycle_repeat(),
        C_MUTE => p.toggle_mute(),
        C_VOL_UP => {
            let v = if p.muted { p.volume } else { p.volume + 0.05 };
            p.set_volume(v, true);
        }
        C_VOL_DOWN => {
            let v = p.volume - 0.05;
            p.set_volume(v, true);
        }
        C_QUEUE => {
            p.queue_open = !p.queue_open;
            if p.queue_open {
                p.lib_open = false;
                p.reveal_current();
            }
            p.poke();
            p.redraw();
        }
        C_LIBRARY => {
            p.lib_open = !p.lib_open;
            if p.lib_open {
                p.queue_open = false;
                if p.lib_items.is_empty() {
                    p.lib_items = super::extras::scan_library();
                }
            }
            p.poke();
            p.redraw();
        }
        C_TOGGLE_SUB => {
            p.subs_on = !p.subs_on;
            p.say(if p.subs_on { "Subtitles: on" } else { "Subtitles: off" });
            p.redraw();
        }
        C_SLOWER | C_FASTER => {
            let r = (p.rate + if id == C_FASTER { 0.1 } else { -0.1 }).clamp(0.25, 2.0);
            p.set_rate((r * 100.0).round() / 100.0);
        }
        C_NORMAL => p.set_rate(1.0),
        C_STEP | C_STEP_BACK if p.video_mode() => {
            if p.playing {
                p.toggle_play();
            }
            if p.eng.as_ref().is_some_and(|e| e.step(id == C_STEP)) {
                p.want_frame();
            }
        }
        C_NEXT_AUDIO => {
            let t = p.audio_tracks();
            let at = t.iter().position(|t| t.2).unwrap_or(0);
            if t.len() > 1 {
                let (i, name, _) = t[(at + 1) % t.len()].clone();
                let ok = p.select_audio(i);
                p.say(if ok { format!("Audio: {name}") } else { "This audio track can't be played".to_string() });
            }
        }
        C_RESUME => {
            if let Some((list, idx, t)) = load_queue() {
                p.pending_seek = Some(t);
                p.set_queue(list, idx, true);
            }
        }
        C_ASPECT_CYCLE => {
            p.aspect = p.aspect.next();
            p.say(format!("Aspect: {}", p.aspect.label()));
            p.redraw();
        }
        x if (C_AUDIO..C_AUDIO + 64).contains(&x) => {
            let name = p.audio_tracks().into_iter().find(|t| t.0 == x - C_AUDIO).map(|t| t.1).unwrap_or_default();
            let ok = p.select_audio(x - C_AUDIO);
            p.say(if ok { format!("Audio: {name}") } else { "This audio track can't be played".to_string() });
            p.redraw();
        }
        x if (C_ASPECT_BASE..C_ASPECT_BASE + 4).contains(&x) => {
            p.aspect = match x - C_ASPECT_BASE {
                0 => Aspect::Fit,
                1 => Aspect::Fill,
                2 => Aspect::Wide16x9,
                _ => Aspect::Std4x3,
            };
            p.say(format!("Aspect: {}", p.aspect.label()));
            p.redraw();
        }
        C_FWD => p.seek_by(10.0),
        C_BACK => p.seek_by(-10.0),
        C_CLEAR => p.clear(),
        x if (C_SPEED..C_SPEED + SPEEDS.len() as u32).contains(&x) => p.set_rate(SPEEDS[(x - C_SPEED) as usize]),
        x if (C_SEEK_PCT..C_SEEK_PCT + 10).contains(&x) => {
            let d = p.duration();
            p.seek_to(d * (x - C_SEEK_PCT) as f64 / 10.0);
        }
        _ => {}
    }
}

fn activate(h: HWND, hit: Hit) {
    match hit {
        Hit::Shuffle => command(h, C_SHUFFLE),
        Hit::Prev => command(h, C_PREV),
        Hit::Play => command(h, C_PLAY_PAUSE),
        Hit::Next => command(h, C_NEXT),
        Hit::Repeat => command(h, C_REPEAT),
        Hit::Mute => command(h, C_MUTE),
        Hit::Queue => command(h, C_QUEUE),
        Hit::Full => command(h, C_FULL),
        Hit::OpenFile => command(h, C_OPEN_FILE),
        Hit::OpenFolder => command(h, C_OPEN_FOLDER),
        Hit::Recent(i) => {
            if let Some(path) = with(|p| p.recent.get(i).cloned()).flatten() {
                open_paths(vec![path], false);
            }
        }
        Hit::ClearRecent => {
            super::recent::clear();
            with(|p| {
                p.recent.clear();
                p.redraw();
            });
        }
        Hit::QueueClear => command(h, C_CLEAR),
        Hit::CapMin => {
            let _ = unsafe { ShowWindow(h, SW_MINIMIZE) };
        }
        Hit::CapMax => {
            let zoomed = unsafe { IsZoomed(h) }.as_bool();
            let _ = unsafe { ShowWindow(h, if zoomed { SW_RESTORE } else { SW_MAXIMIZE }) };
        }
        Hit::CapClose => {
            let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        Hit::Row(i) => {
            with(|p| {
                if i < p.queue.len() {
                    p.pos = i;
                    p.load(true);
                }
            });
        }
        Hit::QueueDel(i) => {
            with(|p| p.remove(i));
        }
        Hit::LibRow(i) => {
            let picked = with(|p| p.lib_items.get(i).cloned()).flatten();
            if let Some(path) = picked {
                open_paths(vec![path], false);
            }
        }
        Hit::LibAdd(i) => {
            let picked = with(|p| p.lib_items.get(i).cloned()).flatten();
            if let Some(path) = picked {
                open_paths(vec![path], true);
            }
        }
        Hit::LibFilter(f) => {
            with(|p| {
                p.lib_filter = f;
                p.lib_scroll = 0.0;
                p.redraw();
            });
        }
        Hit::LibTab(tab) => {
            with(|p| {
                p.lib_tab = tab;
                p.lib_scroll = 0.0;
                p.redraw();
            });
        }
        Hit::LibAddFolder => {
            if let Some(dir) = dialogs::open_folder(h) {
                with(|p| p.add_library_folder(dir));
            }
        }
        Hit::LibRefresh => {
            with(|p| p.refresh_library());
        }
        Hit::BackToLibrary => {
            with(|p| p.back_to_library());
        }
        Hit::ResumeLast => command(h, C_RESUME),
        Hit::More => {
            let r = with(|p| p.hits.iter().rev().find(|(_, x)| *x == Hit::More).map(|(r, _)| *r)).flatten();
            if let Some(r) = r {
                let mut pt = POINT { x: r.left as i32, y: r.top as i32 };
                // SAFETY: local point, our window.
                unsafe {
                    let _ = ClientToScreen(h, &mut pt);
                }
                menu(h, pt, None, true);
            }
        }
        Hit::Seek | Hit::Volume | Hit::Content => {}
    }
}

fn add(m: HMENU, id: u32, text: &str, enabled: bool, checked: bool) {
    let t = HSTRING::from(text);
    let mut flags = MF_STRING;
    if !enabled {
        flags |= MF_GRAYED;
    }
    if checked {
        flags |= MF_CHECKED;
    }
    // SAFETY: the menu copies the text.
    unsafe {
        let _ = crate::lang::AppendMenuW(m, flags, id as usize, &t);
    }
}

fn sep(m: HMENU) {
    // SAFETY: plain call.
    unsafe {
        let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
    }
}

/// Popup menu: `row` for a play queue row, `more` for the More button, else the video/art area.
fn menu(h: HWND, pt: POINT, row: Option<usize>, more: bool) {
    let Some((has, playing, rate, cur_ok, full, n, aspect)) =
        with(|p| (!p.queue.is_empty(), p.playing, p.rate, p.current().map(|c| !c.contains("://")).unwrap_or(false), p.full, p.queue.len(), p.aspect))
    else {
        return;
    };
    // SAFETY: menus created and destroyed here; TrackPopupMenu runs modally outside the player borrow.
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let speed = if row.is_none() {
            let sm = CreatePopupMenu().ok();
            if let Some(sm) = sm {
                for (i, r) in SPEEDS.iter().enumerate() {
                    let label = if *r == 1.0 { "Normal".to_string() } else { format!("{r}x") };
                    add(sm, C_SPEED + i as u32, &label, has, (*r - rate).abs() < 0.001);
                }
            }
            sm
        } else {
            None
        };
        // Only when there is something to choose.
        let tracks = if row.is_none() && has { with(|p| p.audio_tracks()).unwrap_or_default() } else { Vec::new() };
        let audio_m = if tracks.len() > 1 { CreatePopupMenu().ok() } else { None };
        if let Some(am) = audio_m {
            for (i, name, on) in &tracks {
                add(am, C_AUDIO + i, &name.replace('&', "&&"), true, *on);
            }
        }
        let aspect_m = if row.is_none() {
            let am = CreatePopupMenu().ok();
            if let Some(am) = am {
                let modes = [Aspect::Fit, Aspect::Fill, Aspect::Wide16x9, Aspect::Std4x3];
                for (i, a) in modes.iter().enumerate() {
                    add(am, C_ASPECT_BASE + i as u32, a.label(), has, *a == aspect);
                }
            }
            am
        } else {
            None
        };
        if let Some(i) = row {
            add(m, C_ROW_PLAY, "Play", true, false);
            add(m, C_ROW_NEXT, "Play next", n > 1, false);
            add(m, C_ROW_REMOVE, "Remove from queue", true, false);
            sep(m);
            add(m, C_ROW_FOLDER, "Show in folder", true, false);
            add(m, C_ROW_PROPS, "Properties", true, false);
            let _ = i;
        } else if more {
            let (lib_on, mini_on, subs_on) = with(|p| (p.lib_open, p.mini, p.subs_on)).unwrap_or((false, false, true));
            add(m, C_OPEN_FILE, "Open file(s) / playlist...\tCtrl+O", true, false);
            add(m, C_OPEN_FOLDER, "Open folder...\tCtrl+Shift+O", true, false);
            add(m, C_LIBRARY, "Library (Music & Videos)\tCtrl+L", true, lib_on);
            add(m, C_MINI, "Mini player\tCtrl+M", true, mini_on);
            sep(m);
            add(m, C_LOAD_SUB, "Load subtitles (.srt/.vtt)...", has, false);
            add(m, C_TOGGLE_SUB, "Show subtitles\tCtrl+U", has, subs_on);
            add(m, C_SAVE_M3U, "Save playlist (.m3u)...", has, false);
            sep(m);
            if let Some(sm) = speed {
                let _ = crate::lang::AppendMenuW(m, MF_POPUP | if has { MF_ENABLED } else { MF_GRAYED }, sm.0 as usize, w!("Speed"));
            }
            if let Some(am) = audio_m {
                let _ = crate::lang::AppendMenuW(m, MF_POPUP, am.0 as usize, w!("Audio track"));
            }
            if let Some(am) = aspect_m {
                let _ = crate::lang::AppendMenuW(m, MF_POPUP | if has { MF_ENABLED } else { MF_GRAYED }, am.0 as usize, w!("Aspect ratio"));
            }
            sep(m);
            add(m, C_SHOW_FOLDER, "Show in folder", cur_ok, false);
            add(m, C_PROPS, "Properties", cur_ok, false);
            add(m, C_CLEAR, "Clear queue", has, false);
        } else {
            add(m, C_PLAY_PAUSE, if playing { "Pause\tCtrl+P" } else { "Play\tCtrl+P" }, has, false);
            add(m, C_PREV, "Previous\tCtrl+B", has, false);
            add(m, C_NEXT, "Next\tCtrl+F", has, false);
            sep(m);
            add(m, C_FULL, if full { "Exit full screen\tF" } else { "Full screen\tF" }, true, false);
            let is_top = (GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0) != 0;
            add(m, C_ALWAYS_TOP, "Always on top", true, is_top);
            if with(|p| p.video_mode()).unwrap_or(false) {
                add(m, C_COPY_FRAME, "Copy frame\tCtrl+Shift+C", true, false);
            }
            if let Some(sm) = speed {
                let _ = crate::lang::AppendMenuW(m, MF_POPUP | if has { MF_ENABLED } else { MF_GRAYED }, sm.0 as usize, w!("Speed"));
            }
            if let Some(am) = audio_m {
                let _ = crate::lang::AppendMenuW(m, MF_POPUP, am.0 as usize, w!("Audio track"));
            }
            if let Some(am) = aspect_m {
                let _ = crate::lang::AppendMenuW(m, MF_POPUP | if has { MF_ENABLED } else { MF_GRAYED }, am.0 as usize, w!("Aspect ratio"));
            }
            let (lib_on, mini_on, subs_on, recent) = with(|p| (p.lib_open, p.mini, p.subs_on, p.recent.clone())).unwrap_or_default();
            add(m, C_LOAD_SUB, "Load subtitles (.srt/.vtt)...", has, false);
            add(m, C_TOGGLE_SUB, "Show subtitles\tV", has, subs_on);
            sep(m);
            add(m, C_OPEN_FILE, "Open file(s)...\tCtrl+O", true, false);
            add(m, C_OPEN_FOLDER, "Open folder...\tCtrl+Shift+O", true, false);
            if !has {
                add(m, C_RESUME, "Continue where you stopped", load_queue().is_some(), false);
            }
            if let Some(rm) = CreatePopupMenu().ok().filter(|_| !recent.is_empty()) {
                for (i, f) in recent.iter().take(12).enumerate() {
                    let name = std::path::Path::new(f).file_name().map(|n| n.to_string_lossy().replace('&', "&&")).unwrap_or_default();
                    let _own = crate::lang::raw();
                    add(rm, C_RECENT + i as u32, &name, true, false);
                }
                sep(rm);
                add(rm, C_CLEAR_RECENT, "Clear recent files", true, false);
                let _ = crate::lang::AppendMenuW(m, MF_POPUP, rm.0 as usize, w!("Recent files"));
            }
            sep(m);
            add(m, C_LIBRARY, "Library (Music & Videos)\tCtrl+L", true, lib_on);
            add(m, C_MINI, "Mini player\tCtrl+M", true, mini_on);
            sep(m);
            add(m, C_SHOW_FOLDER, "Show in folder", cur_ok, false);
            add(m, C_PROPS, "Properties", cur_ok, false);
        }
        with(|p| p.menu_open = true);
        let flags = if more { TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_RIGHTALIGN } else { TPM_RETURNCMD | TPM_RIGHTBUTTON };
        let x = if more { pt.x + 40 } else { pt.x };
        let id = TrackPopupMenu(m, flags, x, pt.y, Some(0), h, None).0 as u32;
        let _ = DestroyMenu(m);
        with(|p| {
            p.menu_open = false;
            p.hot = None;
            p.poke();
            p.redraw();
        });
        match (id, row) {
            (0, _) => {}
            (C_CLEAR_RECENT, _) => activate(h, Hit::ClearRecent),
            (x, _) if (C_RECENT..C_RECENT + 12).contains(&x) => activate(h, Hit::Recent((x - C_RECENT) as usize)),
            (C_ROW_PLAY, Some(i)) => activate(h, Hit::Row(i)),
            (C_ROW_NEXT, Some(i)) => {
                with(|p| p.play_next(i));
            }
            (C_ROW_REMOVE, Some(i)) => {
                with(|p| p.remove(i));
            }
            (C_ROW_FOLDER, Some(i)) => {
                if let Some(path) = with(|p| p.queue.get(i).cloned()).flatten() {
                    dialogs::show_in_folder(&path);
                }
            }
            (C_ROW_PROPS, Some(i)) => {
                if let Some(path) = with(|p| p.queue.get(i).cloned()).flatten() {
                    dialogs::properties(h, &path);
                }
            }
            (id, _) => command(h, id),
        }
    }
}

fn mouse_xy(lp: LPARAM) -> (f32, f32) {
    ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32)
}

fn held(k: VIRTUAL_KEY) -> bool {
    // SAFETY: plain call.
    unsafe { GetKeyState(k.0 as i32) < 0 }
}

fn key_cmd(vk: u16, ctrl: bool, shift: bool, alt: bool) -> Option<u32> {
    let k = VIRTUAL_KEY(vk);
    Some(match k {
        VK_RETURN if alt => C_FULL,
        VK_SPACE => C_PLAY_PAUSE,
        VK_P if ctrl => C_PLAY_PAUSE,
        VK_K if !ctrl => C_PLAY_PAUSE,
        VK_S if ctrl => C_STOP,
        VK_B if ctrl => C_PREV,
        VK_F if ctrl => C_NEXT,
        VK_LEFT if ctrl => C_PREV,
        VK_RIGHT if ctrl => C_NEXT,
        VK_L if ctrl => C_LIBRARY,
        VK_LEFT | VK_J => C_BACK,
        VK_RIGHT | VK_L => C_FWD,
        VK_UP => C_VOL_UP,
        VK_DOWN => C_VOL_DOWN,
        VK_M if ctrl => C_MINI,
        VK_M if !ctrl => C_MUTE,
        VK_U if ctrl => C_TOGGLE_SUB,
        VK_H if ctrl => C_SHUFFLE,
        VK_T if ctrl => C_REPEAT,
        VK_Q if ctrl => C_QUEUE,
        VK_O if ctrl && shift => C_OPEN_FOLDER,
        VK_O if ctrl => C_OPEN_FILE,
        VK_W if ctrl => C_CLOSE,
        VK_F11 => C_FULL,
        VK_F if !ctrl => C_FULL,
        // The keys of mpv, for those who know them.
        VK_A if !ctrl => C_NEXT_AUDIO,
        VK_C if ctrl && shift => C_COPY_FRAME,
        VK_C if !ctrl => C_ASPECT_CYCLE,
        VK_V if !ctrl => C_TOGGLE_SUB,
        VK_Q => C_CLOSE,
        VK_OEM_4 => C_SLOWER,
        VK_OEM_6 => C_FASTER,
        VK_BACK => C_NORMAL,
        VK_OEM_COMMA if shift => C_PREV,
        VK_OEM_PERIOD if shift => C_NEXT,
        VK_OEM_COMMA => C_STEP_BACK,
        VK_OEM_PERIOD => C_STEP,
        VK_ESCAPE => C_ESC,
        VK_HOME => C_SEEK_PCT,
        VK_MEDIA_PLAY_PAUSE => C_PLAY_PAUSE,
        VK_MEDIA_NEXT_TRACK => C_NEXT,
        VK_MEDIA_PREV_TRACK => C_PREV,
        VK_MEDIA_STOP => C_STOP,
        _ if !ctrl && (0x30..=0x39).contains(&vk) => C_SEEK_PCT + (vk - 0x30) as u32,
        _ if !ctrl && (VK_NUMPAD0.0..=VK_NUMPAD9.0).contains(&vk) => C_SEEK_PCT + (vk - VK_NUMPAD0.0) as u32,
        _ => return None,
    })
}

/// Transport command from a media key (`WM_APPCOMMAND`) or the system media controls; one press can arrive
/// through both, so a repeat from the other source within 400 ms is dropped.
fn transport(h: HWND, id: u32, src: u32) {
    if with(|p| p.debounce(id * 4 + src)).unwrap_or(false) {
        return;
    }
    command(h, id);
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
                let (x, y) = (pt.x as f32, pt.y as f32);
                let (cw, ch, s, full, hit) = with(|p| {
                    let (w, hh) = p.client();
                    (w, hh, p.scale, p.full, p.hit_at(x, y))
                })
                .unwrap_or((0.0, 0.0, 1.0, false, None));
                if !full && !IsZoomed(h).as_bool() {
                    let b = 6.0 * s;
                    let (l, r, t, bo) = (x < b, x >= cw - b, y < b, y >= ch - b);
                    let ht = match (l, r, t, bo) {
                        (true, _, true, _) => HTTOPLEFT,
                        (_, true, true, _) => HTTOPRIGHT,
                        (true, _, _, true) => HTBOTTOMLEFT,
                        (_, true, _, true) => HTBOTTOMRIGHT,
                        (true, ..) => HTLEFT,
                        (_, true, ..) => HTRIGHT,
                        (_, _, true, _) => HTTOP,
                        (.., true) => HTBOTTOM,
                        _ => 0,
                    };
                    if ht != 0 {
                        return LRESULT(ht as isize);
                    }
                }
                if !full && hit == Some(Hit::CapMax) {
                    return LRESULT(HTMAXBUTTON as isize);
                }
                if !full && y < 44.0 * s && matches!(hit, None | Some(Hit::Content)) {
                    return LRESULT(HTCAPTION as isize);
                }
                return LRESULT(HTCLIENT as isize);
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
                let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut tme);
                with(|p| {
                    let moved = (x, y) != p.mouse;
                    p.mouse = (x, y);
                    if moved {
                        p.poke();
                    }
                    match p.drag {
                        Some((Hit::Seek, _)) => {
                            p.drag = Some((Hit::Seek, Player::frac(&p.seek_track, x)));
                            p.redraw();
                            return;
                        }
                        Some((Hit::Volume, _)) => {
                            let f = Player::frac(&p.vol_track, x);
                            p.drag = Some((Hit::Volume, f));
                            p.set_volume(f, false);
                            return;
                        }
                        _ => {}
                    }
                    let hot = p.hit_at(x, y).filter(|h| *h != Hit::Content);
                    if hot != p.hot {
                        p.hot = hot;
                        p.tip = None;
                        p.kill(T_TIP);
                        if hot.is_some() {
                            p.timer(T_TIP, 600);
                        }
                        p.redraw();
                    } else if hot == Some(Hit::Seek) {
                        p.redraw();
                    }
                });
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                with(|p| {
                    p.mouse = (-1.0, -1.0);
                    if p.drag.is_none() {
                        p.hot = None;
                        p.tip = None;
                    }
                    p.redraw();
                });
                LRESULT(0)
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let (x, y) = mouse_xy(lp);
                let _ = SetFocus(Some(h));
                let hit = with(|p| {
                    p.poke();
                    p.hit_at(x, y)
                })
                .flatten();
                if m == WM_LBUTTONDBLCLK && hit == Some(Hit::Content) {
                    let video = with(|p| {
                        p.kill(T_CLICK);
                        p.video_mode()
                    })
                    .unwrap_or(false);
                    if video {
                        command(h, C_FULL);
                    }
                    return LRESULT(0);
                }
                SetCapture(h);
                with(|p| {
                    p.pressed = hit;
                    p.tip = None;
                    match hit {
                        Some(Hit::Seek) => p.drag = Some((Hit::Seek, Player::frac(&p.seek_track, x))),
                        Some(Hit::Volume) => {
                            let f = Player::frac(&p.vol_track, x);
                            p.drag = Some((Hit::Volume, f));
                            p.set_volume(f, false);
                        }
                        Some(Hit::Content) if p.video_mode() => p.timer(T_CLICK, GetDoubleClickTime()),
                        _ => {}
                    }
                    p.redraw();
                });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y) = mouse_xy(lp);
                let _ = ReleaseCapture();
                let act = with(|p| {
                    let pressed = p.pressed.take();
                    match p.drag.take() {
                        Some((Hit::Seek, f)) => {
                            let d = p.duration();
                            p.seek_to(f * d);
                            return None;
                        }
                        Some((_, f)) => {
                            p.set_volume(f, false);
                            return None;
                        }
                        None => {}
                    }
                    p.redraw();
                    let now = p.hit_at(x, y);
                    pressed.filter(|h| Some(*h) == now)
                })
                .flatten();
                if let Some(hit) = act {
                    activate(h, hit);
                }
                LRESULT(0)
            }
            WM_RBUTTONUP => {
                let (x, y) = mouse_xy(lp);
                let hit = with(|p| p.hit_at(x, y)).flatten();
                let mut pt = POINT { x: x as i32, y: y as i32 };
                let _ = ClientToScreen(h, &mut pt);
                match hit {
                    Some(Hit::Row(i)) => menu(h, pt, Some(i), false),
                    Some(Hit::LibRow(i)) | Some(Hit::LibAdd(i)) => lib_menu(h, pt, i),
                    Some(Hit::Content) | None => menu(h, pt, None, false),
                    _ => {}
                }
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
                with(|p| {
                    let (x, y) = (pt.x as f32, pt.y as f32);
                    let q = p.queue_rect;
                    let lr = p.lib_rect;
                    if p.queue_open && x >= q.left && x < q.right && y >= q.top && y < q.bottom {
                        p.scroll_queue(-delta * ROW * p.scale * 1.5);
                    } else if p.queue.is_empty() {
                        let (cw, _) = p.client();
                        let side_w = if cw >= 620.0 * p.scale { 210.0 * p.scale } else { 0.0 };
                        if side_w > 0.0 && x < side_w && y >= 52.0 * p.scale {
                            p.lib_side_scroll =
                                (p.lib_side_scroll - delta * 64.0 * p.scale).clamp(0.0, p.lib_side_max_scroll);
                        } else {
                            p.lib_scroll = (p.lib_scroll - delta * 92.0 * p.scale).clamp(0.0, p.lib_grid_max_scroll);
                        }
                        p.redraw();
                    } else if p.lib_open && x >= lr.left && x < lr.right && y >= lr.top && y < lr.bottom {
                        let row_h = ROW * p.scale;
                        let max_s = (p.lib_items.len() as f32 * row_h - (lr.bottom - lr.top)).max(0.0);
                        p.lib_scroll = (p.lib_scroll - delta * row_h * 1.5).clamp(0.0, max_s);
                        p.redraw();
                    } else {
                        let v = if p.muted && delta > 0.0 { p.volume } else { p.volume + 0.02 * delta as f64 };
                        p.set_volume(v, true);
                    }
                    p.poke();
                });
                LRESULT(0)
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let vk = wp.0 as u16;
                let alt = m == WM_SYSKEYDOWN;
                if let Some(id) = key_cmd(vk, held(VK_CONTROL), held(VK_SHIFT), alt) {
                    with(|p| p.poke());
                    if (VK_MEDIA_NEXT_TRACK.0..=VK_MEDIA_PLAY_PAUSE.0).contains(&vk) {
                        transport(h, id, 1);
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
                transport(h, id, 1);
                LRESULT(1)
            }
            WM_TIMER => {
                match wp.0 {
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
                        with(|p| p.kill(T_CLICK));
                        command(h, C_PLAY_PAUSE);
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            x if x == WM_MF_EVENT => {
                let ev = wp.0 as u32;
                with(|p| match ev {
                    engine::EV_LOADED => p.on_loaded(),
                    engine::EV_FORMAT => {
                        if let Some(e) = &p.eng {
                            p.vsize = e.video_size().unwrap_or(p.vsize);
                            p.has_video = e.has_video();
                        }
                        p.redraw();
                    }
                    engine::EV_PLAYING => p.set_playing(true),
                    engine::EV_PAUSE => p.set_playing(false),
                    engine::EV_ENDED => p.next(false),
                    engine::EV_ERROR => p.on_error(lp.0 as i32),
                    engine::EV_DURATION | engine::EV_SEEKED => {
                        p.sync_timeline();
                        p.redraw();
                    }
                    engine::EV_TIME => {
                        if !p.wants_frames() {
                            p.redraw();
                        }
                    }
                    _ => {}
                });
                LRESULT(0)
            }
            x if x == WM_ART => {
                if lp.0 != 0 {
                    let a = Box::from_raw(lp.0 as *mut Art);
                    with(|p| p.set_art(*a));
                }
                LRESULT(0)
            }
            x if x == super::extras::WM_MEDIA_THUMB => {
                if lp.0 != 0 {
                    let t = Box::from_raw(lp.0 as *mut super::extras::MediaThumb);
                    with(|p| p.on_media_thumb(*t));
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
                // Play/Pause from the media controls map to the toggle a media key would do.
                let id = if id == C_PLAY || id == C_PAUSE { C_PLAY_PAUSE } else { id };
                transport(h, id, 2);
                LRESULT(0)
            }
            x if x == WM_SMTC_SEEK => {
                with(|p| p.seek_to(wp.0 as f64 / 1000.0));
                LRESULT(0)
            }
            WM_COPYDATA => {
                let cds = &*(lp.0 as *const COPYDATASTRUCT);
                if cds.dwData == COPY_FILES && !cds.lpData.is_null() {
                    // Copy the files and open them after SendMessage returns, so the sender isn't held while
                    // folders are scanned.
                    let u = std::slice::from_raw_parts(cds.lpData as *const u16, cds.cbData as usize / 2);
                    let paths: Vec<String> = String::from_utf16_lossy(u).split('\n').filter(|s| !s.is_empty()).map(str::to_string).collect();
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
    // SAFETY: the buffer outlives the synchronous SendMessage.
    unsafe {
        if !paths.is_empty() {
            let u: Vec<u16> = paths.join("\n").encode_utf16().collect();
            let cds = COPYDATASTRUCT { dwData: COPY_FILES, cbData: (u.len() * 2) as u32, lpData: u.as_ptr() as *mut _ };
            let mut res = 0usize;
            let _ = SendMessageTimeoutW(other, WM_COPYDATA, WPARAM(0), LPARAM(&cds as *const _ as isize), SMTO_ABORTIFHUNG, 5000, Some(&mut res));
        }
        if IsIconic(other).as_bool() {
            let _ = ShowWindow(other, SW_RESTORE);
        }
        let _ = SetForegroundWindow(other);
    }
}

/// Paint the next video frame when the engine has one; otherwise wait for the next vertical blank.
fn frame_tick() {
    let drew = with(|p| {
        let fresh = p.eng.as_ref().and_then(|e| e.new_frame()).is_some();
        p.fresh |= fresh;
        if fresh {
            draw::paint(p);
        }
        fresh
    })
    .unwrap_or(false);
    if !drew {
        let waited = with(|p| p.gpu.wait_vblank()).unwrap_or(false);
        if !waited {
            // SAFETY: plain call.
            let _ = unsafe { DwmFlush() };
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
        crate::guide::on(h, "media");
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
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    quit = true;
                    break;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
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

fn lib_menu(h: HWND, pt: POINT, idx: usize) {
    const C_LIB_COPY: u32 = 9101;
    const C_LIB_PROPS: u32 = 9102;
    let Some(path) = with(|p| p.lib_items.get(idx).cloned()).flatten() else { return };
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        add(m, C_LIB_PLAY, "Play now", true, false);
        add(m, C_LIB_NEXT, "Play next", true, false);
        add(m, C_LIB_ADD, "Add to queue", true, false);
        sep(m);
        add(m, C_LIB_FOLDER, "Open folder in File Explorer", true, false);
        add(m, C_LIB_COPY, "Copy path", true, false);
        add(m, C_LIB_PROPS, "Properties", true, false);
        with(|p| p.menu_open = true);
        let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, Some(0), h, None).0 as u32;
        let _ = DestroyMenu(m);
        with(|p| {
            p.menu_open = false;
            p.hot = None;
            p.poke();
            p.redraw();
        });
        match id {
            C_LIB_PLAY => open_paths(vec![path], false),
            C_LIB_NEXT => {
                with(|p| {
                    if p.queue.is_empty() {
                        p.set_queue(vec![path], 0, true);
                    } else {
                        let pos = (p.pos + 1).min(p.queue.len());
                        p.queue.insert(pos, path);
                        p.say("Playing next");
                    }
                });
            }
            C_LIB_ADD => open_paths(vec![path], true),
            C_LIB_FOLDER => dialogs::show_in_folder(&path),
            C_LIB_COPY => {
                if crate::photos::actions::copy_path(h, &path) {
                    with(|p| p.say("Path copied"));
                }
            }
            C_LIB_PROPS => dialogs::properties(h, &path),
            _ => {}
        }
    }
}
