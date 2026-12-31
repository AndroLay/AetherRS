//! Screen recording to MP4 (H.264), started from the capture overlay's Record mode.
//!
//! A small bar sits above the chosen area: Start, then a 3-2-1 countdown, then a timer with Stop and
//! Discard. A thin red outline marks the area. The bar and the outline are excluded from capture, so
//! they never show up in the video. Frames are grabbed on a worker thread at 30 fps (with the mouse
//! pointer drawn in) and encoded by Media Foundation, with system sound and/or the microphone. Files go to Videos\Screen Recordings, like Windows.

use aether_core::uia::{Item, Role};
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Dwm::{
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute,
};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::Shell::{FOLDERID_Videos, KNOWN_FOLDER_FLAG, SHGetKnownFolderPath};
use aether_core::canvas::{Canvas, Color as CColor, Font as CFont, Rect as CRect};
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::HI;
use super::encode::{Encoder, Mixer, clock_now};

const BAR_W: f32 = 316.0;
const BAR_H: f32 = 48.0;
const TICK: usize = 1;
const WM_REC_DONE: u32 = WM_APP + 0x3A1;

/// Button ids: 1 = Start / Stop, 2 = Cancel / Discard, 3 = system sound, 4 = microphone.
const BTN_MAIN: i32 = 1;
const BTN_SIDE: i32 = 2;
const BTN_SOUND: i32 = 3;
const BTN_MIC: i32 = 4;
const BUTTONS: [i32; 4] = [BTN_MAIN, BTN_SIDE, BTN_SOUND, BTN_MIC];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Ready,
    Countdown(i32),
    Recording,
    Saving,
}

struct Rec {
    edges: Vec<HWND>,
    area: RECT,
    scale: f32,
    phase: Phase,
    hover: i32,
    /// What to record besides the picture; remembered in settings.ini (`[capture] rec_sound`, `rec_mic`).
    sound: bool,
    mic: bool,
    started: Option<Instant>,
    stop: Arc<AtomicBool>,
    discard: Arc<AtomicBool>,
}

thread_local! {
    static REC: RefCell<Option<Rec>> = const { RefCell::new(None) };
}

static ACTIVE: AtomicBool = AtomicBool::new(false);
static REGISTERED: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// Worker result: Ok((path, sound that couldn't be recorded)) when saved, Err(message) when it failed. None after a discard.
static RESULT: Mutex<Option<Result<(String, Option<&'static str>), String>>> = Mutex::new(None);

/// True while the recording bar is open (prevents a second overlay or recording).
pub fn is_active() -> bool {
    ACTIVE.load(Ordering::SeqCst)
}

/// Open the recording bar for `area` (screen pixels). Recording starts when the user presses Start.
pub fn start(area: RECT) {
    if is_active() {
        return;
    }
    let (w, h) = ((area.right - area.left) & !1, (area.bottom - area.top) & !1);
    if w < 32 || h < 32 {
        crate::shell::toast::hk_toast("That area is too small to record", 0xE783);
        return;
    }
    let area = RECT { left: area.left, top: area.top, right: area.left + w, bottom: area.top + h };
    // SAFETY: the thread DPI context is restored before returning.
    let prev = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let ok = open_bar(area);
    unsafe {
        let _ = SetThreadDpiAwarenessContext(prev);
    }
    if !ok {
        crate::shell::toast::hk_toast("Couldn't open the recording bar", 0xE783);
    }
}

fn register() -> bool {
    if REGISTERED.get() {
        return true;
    }
    unsafe {
        let mut wc: WNDCLASSEXW = std::mem::zeroed();
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(bar_proc);
        wc.hInstance = HI.get();
        if let Ok(c) = LoadCursorW(None, IDC_ARROW) {
            wc.hCursor = c;
        }
        wc.lpszClassName = w!("AetherRSRecordBar");
        let a = RegisterClassExW(&wc) != 0;
        let mut we: WNDCLASSEXW = std::mem::zeroed();
        we.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        we.lpfnWndProc = Some(edge_proc);
        we.hInstance = HI.get();
        we.hbrBackground = CreateSolidBrush(COLORREF(0x001C_2BC4));
        we.lpszClassName = w!("AetherRSRecordEdge");
        let b = RegisterClassExW(&we) != 0;
        REGISTERED.set(a && b);
        a && b
    }
}

unsafe extern "system" fn edge_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

fn open_bar(area: RECT) -> bool {
    if !register() {
        return false;
    }
    let center = POINT { x: (area.left + area.right) / 2, y: (area.top + area.bottom) / 2 };
    let mon = unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(mon, &mut mi) };
    let (mut dx, mut dy) = (96u32, 96u32);
    let _ = unsafe { GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
    let scale = dx.max(96) as f32 / 96.0;
    let (bw, bh) = ((BAR_W * scale).round() as i32, (BAR_H * scale).round() as i32);
    let gap = (10.0 * scale).round() as i32;
    let m = mi.rcMonitor;
    let bx = ((area.left + area.right) / 2 - bw / 2).clamp(m.left, (m.right - bw).max(m.left));
    // Above the area when there is room, else below it, else inside its top edge.
    let by = if area.top - bh - gap >= m.top {
        area.top - bh - gap
    } else if area.bottom + gap + bh <= m.bottom {
        area.bottom + gap
    } else {
        area.top + gap
    };
    let hi = HI.get();
    let made = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("AetherRSRecordBar"),
            w!("Screen recording"),
            WS_POPUP,
            bx,
            by,
            bw,
            bh,
            None,
            None,
            Some(hi),
            None,
        )
    };
    let Ok(bar) = made else { return false };
    unsafe {
        let _ = SetWindowDisplayAffinity(bar, WDA_EXCLUDEFROMCAPTURE);
        let pref = aether_core::corners::dwm();
        let _ = DwmSetWindowAttribute(bar, DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const u32 as *const c_void, 4);
        let dark: u32 = 1;
        let _ = DwmSetWindowAttribute(bar, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const u32 as *const c_void, 4);
    }
    // Red outline just outside the area: top, bottom, left, right.
    let t = (2.0 * scale).round().max(2.0) as i32;
    let strips = [
        (area.left - t, area.top - t, area.right - area.left + 2 * t, t),
        (area.left - t, area.bottom, area.right - area.left + 2 * t, t),
        (area.left - t, area.top, t, area.bottom - area.top),
        (area.right, area.top, t, area.bottom - area.top),
    ];
    let mut edges = Vec::new();
    for (x, y, w, h) in strips {
        let e = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOACTIVATE,
                w!("AetherRSRecordEdge"),
                w!(""),
                WS_POPUP,
                x,
                y,
                w,
                h,
                None,
                None,
                Some(hi),
                None,
            )
        };
        if let Ok(e) = e {
            unsafe {
                let _ = SetLayeredWindowAttributes(e, COLORREF(0), 255, LWA_ALPHA);
                let _ = SetWindowDisplayAffinity(e, WDA_EXCLUDEFROMCAPTURE);
                let _ = ShowWindow(e, SW_SHOWNOACTIVATE);
            }
            edges.push(e);
        }
    }
    ACTIVE.store(true, Ordering::SeqCst);
    REC.with(|r| {
        *r.borrow_mut() = Some(Rec {
            edges,
            area,
            scale,
            phase: Phase::Ready,
            hover: 0,
            sound: aether_shell_rt::prefs::ini_int("capture", "rec_sound", 1) != 0,
            mic: aether_shell_rt::prefs::ini_int("capture", "rec_mic", 0) != 0,
            started: None,
            stop: Arc::new(AtomicBool::new(false)),
            discard: Arc::new(AtomicBool::new(false)),
        });
    });
    unsafe {
        aether_core::motion::popup_show(bar, true, -12);
        let _ = UpdateWindow(bar);
        let _ = SetForegroundWindow(bar);
        let _ = SetFocus(Some(bar));
    }
    true
}

fn with_rec<R>(f: impl FnOnce(&mut Rec) -> R) -> Option<R> {
    REC.with(|r| r.try_borrow_mut().ok().and_then(|mut b| b.as_mut().map(f)))
}

fn btn_rect(id: i32) -> CRect {
    let l = match id {
        BTN_MAIN => 6.0,
        BTN_SOUND => BAR_W - 130.0,
        BTN_MIC => BAR_W - 88.0,
        _ => BAR_W - 46.0,
    };
    CRect { left: l, top: 6.0, right: l + 40.0, bottom: BAR_H - 6.0 }
}

fn hit(scale: f32, lp: LPARAM) -> i32 {
    let x = (lp.0 & 0xFFFF) as u16 as i16 as f32 / scale;
    let y = ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as f32 / scale;
    for id in BUTTONS {
        let r = btn_rect(id);
        if x >= r.left && x < r.right && y >= r.top && y < r.bottom {
            return id;
        }
    }
    0
}

unsafe extern "system" fn bar_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(h);
            LRESULT(0)
        }
        WM_NCHITTEST => {
            // Drag the bar anywhere except its buttons.
            let mut p = POINT { x: (lp.0 & 0xFFFF) as u16 as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32 };
            let _ = unsafe { ScreenToClient(h, &mut p) };
            let scale = with_rec(|r| r.scale).unwrap_or(1.0);
            let id = hit(scale, LPARAM(((p.y as u16 as isize) << 16) | p.x as u16 as isize));
            LRESULT(if id == 0 { HTCAPTION as isize } else { HTCLIENT as isize })
        }
        WM_MOUSEMOVE => {
            let changed = with_rec(|r| {
                let id = hit(r.scale, lp);
                let c = id != r.hover;
                r.hover = id;
                c
            });
            if changed == Some(true) {
                let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = unsafe { TrackMouseEvent(&mut tme) };
                let _ = unsafe { InvalidateRect(Some(h), None, false) };
            }
            LRESULT(0)
        }
        0x02A3 => {
            // WM_MOUSELEAVE
            with_rec(|r| r.hover = 0);
            let _ = unsafe { InvalidateRect(Some(h), None, false) };
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let id = with_rec(|r| hit(r.scale, lp)).unwrap_or(0);
            press(h, id);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let before = matches!(with_rec(|r| r.phase), Some(Phase::Ready | Phase::Countdown(_)));
            // Esc only cancels before recording starts; it never throws away a recording.
            if wp.0 == VK_ESCAPE.0 as usize && before {
                press(h, BTN_SIDE);
            } else if wp.0 == VK_RETURN.0 as usize || wp.0 == VK_SPACE.0 as usize {
                press(h, BTN_MAIN);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            tick(h);
            LRESULT(0)
        }
        WM_REC_DONE => {
            finish(h);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = unsafe { KillTimer(Some(h), TICK) };
            if let Some(r) = REC.with(|r| r.borrow_mut().take()) {
                // If the bar goes away mid-recording (shell exit), stop the worker so the file is finalized.
                r.stop.store(true, Ordering::SeqCst);
                for e in r.edges {
                    let _ = unsafe { DestroyWindow(e) };
                }
            }
            ACTIVE.store(false, Ordering::SeqCst);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(h, m, wp, lp) },
    }
}

fn press(h: HWND, id: i32) {
    let phase = with_rec(|r| r.phase);
    match (phase, id) {
        (Some(Phase::Ready), BTN_MAIN) => {
            with_rec(|r| r.phase = Phase::Countdown(3));
            unsafe { SetTimer(Some(h), TICK, 1000, None) };
        }
        (Some(Phase::Ready), BTN_SOUND | BTN_MIC) => {
            let set = with_rec(|r| {
                if id == BTN_SOUND {
                    r.sound = !r.sound;
                    ("rec_sound", r.sound)
                } else {
                    r.mic = !r.mic;
                    ("rec_mic", r.mic)
                }
            });
            if let Some((key, on)) = set {
                let _ = aether_shell_rt::prefs::ini_write("capture", key, if on { "1" } else { "0" });
            }
        }
        (Some(Phase::Ready | Phase::Countdown(_)), BTN_SIDE) => {
            let _ = unsafe { DestroyWindow(h) };
            return;
        }
        (Some(Phase::Recording), BTN_MAIN) => {
            with_rec(|r| {
                r.stop.store(true, Ordering::SeqCst);
                r.phase = Phase::Saving;
            });
        }
        (Some(Phase::Recording), BTN_SIDE) => {
            with_rec(|r| {
                r.discard.store(true, Ordering::SeqCst);
                r.stop.store(true, Ordering::SeqCst);
                r.phase = Phase::Saving;
            });
        }
        _ => {}
    }
    let _ = unsafe { InvalidateRect(Some(h), None, false) };
}

fn tick(h: HWND) {
    let phase = with_rec(|r| r.phase);
    match phase {
        Some(Phase::Countdown(n)) if n > 1 => {
            with_rec(|r| r.phase = Phase::Countdown(n - 1));
        }
        Some(Phase::Countdown(_)) => {
            let begun = with_rec(|r| {
                r.phase = Phase::Recording;
                r.started = Some(Instant::now());
                (r.area, r.stop.clone(), r.discard.clone(), r.sound, r.mic)
            });
            if let Some((area, stop, discard, sound, mic)) = begun {
                let bar = h.0 as isize;
                let spawned = aether_core::background::aside("aether-screen-rec", move || worker(area, stop, discard, bar, sound, mic));
                if !spawned {
                    let _ = unsafe { DestroyWindow(h) };
                    crate::shell::toast::hk_toast("Couldn't start the recording", 0xE783);
                    return;
                }
            }
            // Refresh the timer text twice a second from now on.
            unsafe { SetTimer(Some(h), TICK, 500, None) };
        }
        _ => {}
    }
    let _ = unsafe { InvalidateRect(Some(h), None, false) };
}

fn finish(h: HWND) {
    let result = RESULT.lock().ok().and_then(|mut g| g.take());
    let _ = unsafe { DestroyWindow(h) };
    match result {
        Some(Ok((path, missing))) => {
            let folder = std::path::Path::new(&path)
                .parent()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            log(&format!("screen_rec: saved {path}"));
            match missing {
                Some(m) => crate::shell::toast::hk_toast(&format!("Saved to {folder}, but without {m}"), 0xE7BA),
                None => crate::shell::toast::hk_toast(&format!("Screen recording saved to {folder}"), 0xE714),
            }
        }
        Some(Err(e)) => {
            log(&format!("screen_rec: failed: {e}"));
            crate::shell::toast::hk_toast("Couldn't save the screen recording", 0xE783);
        }
        None => crate::shell::toast::hk_toast("Recording discarded", 0xE74D),
    }
}

fn c_rgba(r: u8, g: u8, b: u8, a: f32) -> CColor {
    CColor { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn paint(h: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(h, &mut ps) };
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let snap = with_rec(|r| (r.scale, r.phase, r.hover, r.started, r.sound, r.mic));
    if let Some((scale, phase, hover, started, sound, mic)) = snap {
        if let Some(c) = Canvas::new(rc.right, rc.bottom, scale) {
            c.clear(c_rgba(36, 36, 36, 1.0));
            let ink = c_rgba(255, 255, 255, 0.92);
            let red = c_rgba(196, 43, 28, 1.0);
            let f_glyph = CFont::new("Segoe Fluent Icons", 16.0, 400, true, scale);
            let f_text = CFont::new("Segoe UI Variable Text", 14.0, 400, true, scale);
            let f_num = CFont::new("Segoe UI Variable Display", 18.0, 600, true, scale);
            for id in BUTTONS {
                let r = btn_rect(id);
                let live = match id {
                    BTN_MAIN => matches!(phase, Phase::Ready | Phase::Recording),
                    BTN_SIDE => !matches!(phase, Phase::Saving),
                    _ => matches!(phase, Phase::Ready),
                };
                if hover == id && live {
                    c.fill(r, 4.0, c_rgba(255, 255, 255, 0.10));
                }
            }
            let main = btn_rect(BTN_MAIN);
            let (cx, cy) = ((main.left + main.right) * 0.5, (main.top + main.bottom) * 0.5);
            match phase {
                Phase::Ready => c.circle(cx, cy, 7.0, red),
                Phase::Countdown(_) => c.circle(cx, cy, 7.0, c_rgba(196, 43, 28, 0.45)),
                Phase::Recording => c.fill(CRect { left: cx - 6.0, top: cy - 6.0, right: cx + 6.0, bottom: cy + 6.0 }, 2.0, red),
                Phase::Saving => {}
            }
            if !matches!(phase, Phase::Saving) {
                let side = if matches!(phase, Phase::Recording) { "\u{E74D}" } else { "\u{E711}" };
                c.text(side, &f_glyph, btn_rect(BTN_SIDE), ink);
                // Sound and microphone: a slash through the icon means it isn't recorded.
                for (id, glyph, on) in [(BTN_SOUND, "\u{E767}", sound), (BTN_MIC, "\u{E720}", mic)] {
                    let b = btn_rect(id);
                    let a = if matches!(phase, Phase::Ready) { 0.92 } else { 0.6 };
                    let col = if on { c_rgba(255, 255, 255, a) } else { c_rgba(150, 150, 150, a) };
                    c.text(glyph, &f_glyph, b, col);
                    if !on {
                        c.line(b.left + 11.0, b.top + 9.0, b.right - 11.0, b.bottom - 9.0, col, 1.6);
                    }
                }
            }
            let mid = CRect { left: 50.0, top: 0.0, right: BAR_W - 132.0, bottom: BAR_H };
            match phase {
                Phase::Ready => c.text("Start recording", &f_text, mid, ink),
                Phase::Countdown(n) => c.text(&n.to_string(), &f_num, mid, ink),
                Phase::Recording => {
                    let s = started.map(|t| t.elapsed().as_secs()).unwrap_or(0);
                    let txt = if s >= 3600 {
                        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
                    } else {
                        format!("{:02}:{:02}", s / 60, s % 60)
                    };
                    c.text(&txt, &f_text, mid, ink);
                }
                Phase::Saving => c.text("Saving\u{2026}", &f_text, CRect { left: 0.0, top: 0.0, right: BAR_W, bottom: BAR_H }, ink),
            }
            c.blit_items(hdc, 0.0, || {
                let ready = matches!(phase, Phase::Ready);
                let busy = matches!(phase, Phase::Recording);
                let mut all = vec![
                    (BTN_MAIN, Role::Button, if busy { "Stop recording" } else { "Start recording" }, ready || busy),
                    (BTN_SOUND, Role::Switch(sound), "Record the sound of the PC", ready),
                    (BTN_MIC, Role::Switch(mic), "Record the microphone", ready),
                    (BTN_SIDE, Role::Button, if busy { "Discard the recording" } else { "Cancel" }, true),
                ];
                if matches!(phase, Phase::Saving) {
                    all.clear();
                }
                let one = |(id, role, name, enabled): (i32, Role, &str, bool)| {
                    let r = btn_rect(id);
                    Item { enabled, ..Item::new(id, role, [r.left, r.top, r.right, r.bottom]).called(name) }
                };
                all.into_iter().map(one).collect()
            });
        }
    }
    let _ = unsafe { EndPaint(h, &ps) };
}

// ---------------------------------------------------------------------------------------------
// Worker: capture + encode
// ---------------------------------------------------------------------------------------------

/// Videos\Screen Recordings (created if needed), then the AetherRS fallback folder.
fn output_paths() -> Vec<PathBuf> {
    // SAFETY: GetLocalTime only returns the current local time.
    let st = unsafe { GetLocalTime() };
    let name = format!(
        "Screen Recording {:04}-{:02}-{:02} {:02}{:02}{:02}.mp4",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    );
    let mut dirs: Vec<PathBuf> = Vec::new();
    unsafe {
        if let Ok(p) = SHGetKnownFolderPath(&FOLDERID_Videos, KNOWN_FOLDER_FLAG(0), None) {
            if let Ok(s) = p.to_string() {
                dirs.push(PathBuf::from(s).join("Screen Recordings"));
            }
            CoTaskMemFree(Some(p.0 as *const c_void));
        }
    }
    if let Ok(la) = std::env::var("LOCALAPPDATA") {
        dirs.push(PathBuf::from(la).join("AetherRS").join("Recordings"));
    }
    dirs.into_iter()
        .filter(|d| std::fs::create_dir_all(d).is_ok())
        .map(|d| {
            let mut p = d.join(&name);
            let mut k = 2;
            while p.exists() {
                p = d.join(name.replace(".mp4", &format!(" ({k}).mp4")));
                k += 1;
            }
            p
        })
        .collect()
}

fn worker(area: RECT, stop: Arc<AtomicBool>, discard: Arc<AtomicBool>, bar: isize, sound: bool, mic: bool) {
    let result = unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let mf = MFStartup(MF_VERSION, MFSTARTUP_FULL).is_ok();
        let r = if mf { record(area, &stop, sound, mic) } else { Err("Media Foundation is unavailable".to_string()) };
        if mf {
            let _ = MFShutdown();
        }
        CoUninitialize();
        r
    };
    let result = match result {
        Ok((path, _)) if discard.load(Ordering::SeqCst) => {
            let _ = std::fs::remove_file(&path);
            None
        }
        other => Some(other),
    };
    if let Ok(mut g) = RESULT.lock() {
        *g = result;
    }
    unsafe {
        let _ = PostMessageW(Some(HWND(bar as *mut c_void)), WM_REC_DONE, WPARAM(0), LPARAM(0));
    }
}

/// Capture `area` until `stop` is set. Returns the saved file path and any sound that couldn't be recorded.
fn record(area: RECT, stop: &AtomicBool, sound: bool, mic: bool) -> Result<(String, Option<&'static str>), String> {
    let (w, h) = (area.right - area.left, area.bottom - area.top);
    let mut mixer = Mixer::open(sound, mic);
    let mut chosen = None;
    for p in output_paths() {
        if let Some(e) = Encoder::open(&p, w, h, !mixer.is_empty()) {
            chosen = Some((e, p));
            break;
        }
        let _ = std::fs::remove_file(&p);
    }
    let Some((mut enc, path)) = chosen else { return Err(format!("no writable folder for {w}x{h}")) };
    let len = (w * h * 4) as usize;
    let missing = mixer.missing.or((!mixer.is_empty() && !enc.has_audio()).then_some("sound"));
    // SAFETY: GDI objects are created and released on this thread; the DIB stays selected while used.
    unsafe {
        let sdc = GetDC(None);
        let mdc = CreateCompatibleDC(Some(sdc));
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;
        let mut bits: *mut c_void = std::ptr::null_mut();
        let dib = CreateDIBSection(Some(sdc), &bi, DIB_RGB_COLORS, &mut bits, None, 0);
        let Ok(dib) = dib else {
            let _ = DeleteDC(mdc);
            let _ = ReleaseDC(None, sdc);
            let _ = enc.finish();
            let _ = std::fs::remove_file(&path);
            return Err("CreateDIBSection failed".into());
        };
        let old = SelectObject(mdc, HGDIOBJ(dib.0));
        mixer.start();
        let t0 = Instant::now();
        let clock0 = clock_now();
        let frame = Duration::from_nanos(33_333_333);
        let mut n: u32 = 0;
        let mut last_t: i64 = -1;
        while !stop.load(Ordering::SeqCst) {
            let _ = BitBlt(mdc, 0, 0, w, h, Some(sdc), area.left, area.top, SRCCOPY);
            draw_cursor(mdc, area.left, area.top);
            let _ = GdiFlush();
            let t = (t0.elapsed().as_nanos() / 100) as i64;
            if t > last_t {
                // SAFETY: `bits` is the w*h 32bpp DIB created above; GdiFlush finished drawing into it.
                if enc.video(std::slice::from_raw_parts(bits as *const u8, len), t) {
                    last_t = t;
                }
            }
            if enc.has_audio() {
                let pcm = mixer.next(clock0, t, false);
                enc.audio(&pcm);
            }
            n += 1;
            // Pace to 30 fps against the start time so slow frames don't accumulate drift.
            let due = frame * n;
            let el = t0.elapsed();
            if due > el {
                std::thread::sleep(due - el);
            } else {
                n = (el.as_nanos() / frame.as_nanos()) as u32;
            }
        }
        let _ = SelectObject(mdc, old);
        let _ = DeleteObject(HGDIOBJ(dib.0));
        let _ = DeleteDC(mdc);
        let _ = ReleaseDC(None, sdc);
        if enc.has_audio() {
            let pcm = mixer.next(clock0, (t0.elapsed().as_nanos() / 100) as i64, true);
            enc.audio(&pcm);
        }
        if !enc.finish() {
            return Err("Finalize failed".into());
        }
    }
    Ok((path.to_string_lossy().into_owned(), missing))
}

/// Draw the mouse pointer into the frame at its screen position.
fn draw_cursor(dc: HDC, ox: i32, oy: i32) {
    unsafe {
        let mut ci = CURSORINFO { cbSize: std::mem::size_of::<CURSORINFO>() as u32, ..Default::default() };
        if GetCursorInfo(&mut ci).is_err() || ci.flags.0 & CURSOR_SHOWING.0 == 0 || ci.hCursor.is_invalid() {
            return;
        }
        let mut ii = ICONINFO::default();
        let (hx, hy) = if GetIconInfo(HICON(ci.hCursor.0), &mut ii).is_ok() {
            if !ii.hbmMask.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0));
            }
            if !ii.hbmColor.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(ii.hbmColor.0));
            }
            (ii.xHotspot as i32, ii.yHotspot as i32)
        } else {
            (0, 0)
        };
        let _ = DrawIconEx(dc, ci.ptScreenPos.x - ox - hx, ci.ptScreenPos.y - oy - hy, HICON(ci.hCursor.0), 0, 0, 0, None, DI_NORMAL);
    }
}
