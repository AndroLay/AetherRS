//! AetherRS File Copy / Move Progress Dialog (`aethercopy.exe`).
//! Win11 Mica transfer progress window with live throughput graph (`area_grad`),
//! Pause/Resume, Cancel, ETA, items remaining, and expandable details.

use std::cell::RefCell;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, HDC, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::aether_settings::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, settings_msg, want_dark};
use crate::cleanup::scan::fmt_bytes;
use crate::wide::{pcw, to_wide_z};

const CLASS: &str = "AetherRSCopyDlg";
const TIMER_UI: usize = 1;

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

#[derive(Clone)]
struct ProgressSnap {
    is_move: bool,
    from_label: String,
    to_label: String,
    current_name: String,
    total_files: usize,
    done_files: usize,
    total_bytes: u64,
    done_bytes: u64,
    speed_bps: f64,
    history: Vec<f32>,
    finished: bool,
    cancelled: bool,
    error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    Pause,
    Cancel,
    ToggleDetails,
}

struct AppState {
    hwnd: HWND,
    dark: bool,
    scale: f32,
    w: f32,
    h: f32,
    details: bool,
    paused: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    snap: Arc<Mutex<ProgressSnap>>,
    hover: Option<usize>,
    hits: Vec<(Rect, Hit)>,
    tracking: bool,
    msg_settings: u32,
}

thread_local! {
    static STATE: RefCell<Option<Box<AppState>>> = const { RefCell::new(None) };
}

fn collect_files(sources: &[PathBuf], dest_root: &Path) -> Vec<(PathBuf, PathBuf, u64)> {
    let mut out = Vec::new();
    for s in sources {
        let Some(name) = s.file_name() else { continue };
        if s.is_file() {
            let sz = s.metadata().map(|m| m.len()).unwrap_or(0);
            out.push((s.clone(), dest_root.join(name), sz));
        } else if s.is_dir() {
            let mut stack = vec![(s.clone(), dest_root.join(name))];
            while let Some((src_d, dst_d)) = stack.pop() {
                let Ok(rd) = std::fs::read_dir(&src_d) else { continue };
                for ent in rd.flatten() {
                    let p = ent.path();
                    let t = dst_d.join(ent.file_name());
                    if p.is_dir() {
                        stack.push((p, t));
                    } else if p.is_file() {
                        let sz = ent.metadata().map(|m| m.len()).unwrap_or(0);
                        out.push((p, t, sz));
                    }
                }
            }
        }
    }
    out
}

fn spawn_transfer(
    sources: Vec<PathBuf>,
    dest: PathBuf,
    is_move: bool,
    paused: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    snap: Arc<Mutex<ProgressSnap>>,
) {
    std::thread::spawn(move || {
        let jobs = collect_files(&sources, &dest);
        let total_files = jobs.len();
        let total_bytes: u64 = jobs.iter().map(|j| j.2).sum();
        if let Ok(mut s) = snap.lock() {
            s.total_files = total_files;
            s.total_bytes = total_bytes;
        }
        let mut buf = vec![0u8; 512 * 1024];
        let mut done_bytes = 0u64;
        let mut last_t = Instant::now();
        let mut last_b = 0u64;

        for (idx, (src, dst, _sz)) in jobs.iter().enumerate() {
            if cancelled.load(Ordering::Relaxed) {
                break;
            }
            if let Ok(mut s) = snap.lock() {
                s.current_name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                s.done_files = idx;
            }
            if let Some(parent) = dst.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let Ok(mut rf) = std::fs::File::open(src) else {
                if let Ok(mut s) = snap.lock() {
                    s.error = Some(format!("Could not read {}", src.display()));
                }
                continue;
            };
            let Ok(mut wf) = std::fs::File::create(dst) else {
                if let Ok(mut s) = snap.lock() {
                    s.error = Some(format!("Could not write {}", dst.display()));
                }
                continue;
            };
            loop {
                if cancelled.load(Ordering::Relaxed) {
                    let _ = std::fs::remove_file(dst);
                    break;
                }
                while paused.load(Ordering::Relaxed) && !cancelled.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(80));
                    last_t = Instant::now();
                    last_b = done_bytes;
                }
                match rf.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if wf.write_all(&buf[..n]).is_err() {
                            break;
                        }
                        done_bytes += n as u64;
                        let dt = last_t.elapsed().as_secs_f64();
                        if dt >= 0.25 {
                            let bps = (done_bytes.saturating_sub(last_b)) as f64 / dt;
                            last_t = Instant::now();
                            last_b = done_bytes;
                            if let Ok(mut s) = snap.lock() {
                                s.done_bytes = done_bytes;
                                s.speed_bps = bps;
                                s.history.push((bps / 1_048_576.0) as f32);
                                if s.history.len() > 60 {
                                    s.history.remove(0);
                                }
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            drop(wf);
            drop(rf);
            if is_move && !cancelled.load(Ordering::Relaxed) {
                let _ = std::fs::remove_file(src);
            }
        }

        if let Ok(mut s) = snap.lock() {
            s.done_bytes = done_bytes;
            s.done_files = if cancelled.load(Ordering::Relaxed) { s.done_files } else { total_files };
            s.cancelled = cancelled.load(Ordering::Relaxed);
            s.finished = true;
        }
    });
}

impl AppState {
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
        let card = if dark { rgba(38, 38, 44, 0.78) } else { rgba(255, 255, 255, 0.86) };
        let border = if dark { rgba(255, 255, 255, 0.09) } else { rgba(0, 0, 0, 0.09) };
        let btn_bg = if dark { rgba(255, 255, 255, 0.08) } else { rgba(255, 255, 255, 0.90) };
        let btn_hov = if dark { rgba(255, 255, 255, 0.14) } else { rgba(238, 238, 244, 0.98) };
        let green = rgba(26, 168, 76, 1.0);
        let green_top = rgba(26, 168, 76, 0.36);
        let green_bot = rgba(26, 168, 76, 0.04);

        let f_h1 = Font::new("Segoe UI Variable Display", 15.0, 600, false, self.scale);
        let f_pct = Font::new("Segoe UI Variable Display", 22.0, 600, false, self.scale);
        let f_body = Font::new("Segoe UI Variable Text", 12.5, 500, false, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 12.0, 600, true, self.scale);

        let snap = self.snap.lock().map(|g| g.clone()).unwrap_or(ProgressSnap {
            is_move: false,
            from_label: String::new(),
            to_label: String::new(),
            current_name: String::new(),
            total_files: 0,
            done_files: 0,
            total_bytes: 0,
            done_bytes: 0,
            speed_bps: 0.0,
            history: Vec::new(),
            finished: false,
            cancelled: false,
            error: None,
        });
        let paused = self.paused.load(Ordering::Relaxed);
        let frac = if snap.total_bytes > 0 {
            (snap.done_bytes as f64 / snap.total_bytes as f64).clamp(0.0, 1.0) as f32
        } else if snap.finished {
            1.0
        } else {
            0.0
        };
        let pct = (frac * 100.0).round() as i32;

        let pad = 18.0;
        let verb = if snap.is_move { "Moving" } else { "Copying" };
        let head = if snap.cancelled {
            "Transfer cancelled".into()
        } else if snap.finished {
            format!("Completed {} {} items to {}", verb.to_lowercase(), snap.total_files, snap.to_label)
        } else {
            format!("{verb} {} items from {} to {}", snap.total_files, snap.from_label, snap.to_label)
        };
        c.text(&head, &f_h1, Rect { left: pad, top: 14.0, right: self.w - pad, bottom: 38.0 }, text);

        // Percentage + Pause/Cancel buttons
        let state_lbl = if paused { format!("{pct}% — Paused") } else { format!("{pct}% complete") };
        c.text(&state_lbl, &f_pct, Rect { left: pad, top: 44.0, right: self.w - 160.0, bottom: 76.0 }, text);

        let cancel_r = Rect { left: self.w - pad - 68.0, top: 46.0, right: self.w - pad, bottom: 74.0 };
        let pause_r = Rect { left: cancel_r.left - 76.0, top: 46.0, right: cancel_r.left - 8.0, bottom: 74.0 };
        for (r, lbl, h) in [
            (pause_r, if paused { "Resume" } else { "Pause" }, Hit::Pause),
            (cancel_r, if snap.finished { "Close" } else { "Cancel" }, Hit::Cancel),
        ] {
            let idx = hits.len();
            c.fill(r, 6.0, if self.hover == Some(idx) { btn_hov } else { btn_bg });
            c.stroke(r, 6.0, border, 1.0);
            c.text(lbl, &f_btn, r, text);
            hits.push((r, h));
        }

        // Speed graph + progress bar card (classic Win11 Explorer green area graph!)
        let gr = Rect { left: pad, top: 86.0, right: self.w - pad, bottom: 196.0 };
        c.fill(gr, 8.0, card);
        c.stroke(gr, 8.0, border, 1.0);

        let speed_mb = snap.speed_bps / 1_048_576.0;
        let spd_lbl = format!("Speed: {:.1} MB/s", speed_mb);
        c.text(&spd_lbl, &f_sub, Rect { left: gr.left + 12.0, top: gr.top + 8.0, right: gr.right - 12.0, bottom: gr.top + 26.0 }, sub);

        let plot = Rect { left: gr.left + 10.0, top: gr.top + 28.0, right: gr.right - 10.0, bottom: gr.bottom - 18.0 };
        let max_v = snap.history.iter().copied().fold(10.0f32, f32::max);
        let norm: Vec<f32> = if snap.history.len() >= 2 {
            snap.history.iter().map(|&v| (v / max_v).clamp(0.0, 1.0)).collect()
        } else {
            vec![0.0, 0.0]
        };
        c.area_grad(plot, 4.0, &norm, green_top, green_bot, green, 2.0);

        // Progress bar at bottom of graph card
        let bar = Rect { left: gr.left + 10.0, top: gr.bottom - 12.0, right: gr.right - 10.0, bottom: gr.bottom - 6.0 };
        c.fill(bar, 3.0, if dark { rgba(255, 255, 255, 0.10) } else { rgba(0, 0, 0, 0.10) });
        let fw = (bar.right - bar.left) * frac;
        if fw > 1.0 {
            c.fill(Rect { left: bar.left, top: bar.top, right: bar.left + fw, bottom: bar.bottom }, 3.0, if paused { rgba(234, 178, 42, 1.0) } else { green });
        }

        // Expandable details
        let det_r = Rect { left: pad, top: 204.0, right: pad + 116.0, bottom: 230.0 };
        let di = hits.len();
        c.fill(det_r, 5.0, if self.hover == Some(di) { btn_hov } else { btn_bg });
        c.stroke(det_r, 5.0, border, 1.0);
        c.text(if self.details { "\u{25B4} Fewer details" } else { "\u{25BE} More details" }, &f_btn, det_r, text);
        hits.push((det_r, Hit::ToggleDetails));

        if self.details {
            let rem_bytes = snap.total_bytes.saturating_sub(snap.done_bytes);
            let rem_items = snap.total_files.saturating_sub(snap.done_files);
            let eta = if snap.speed_bps > 1024.0 && rem_bytes > 0 {
                let s = (rem_bytes as f64 / snap.speed_bps).ceil() as u64;
                if s >= 60 { format!("About {} min {} sec", s / 60, s % 60) } else { format!("About {s} seconds") }
            } else if snap.finished {
                "Done".into()
            } else {
                "Calculating...".into()
            };
            let rows = [
                ("Name:", snap.current_name.as_str()),
                ("Time remaining:", eta.as_str()),
            ];
            let rem_s = format!("{rem_items} ({})", fmt_bytes(rem_bytes));
            let mut dy = 240.0;
            for (k, v) in rows {
                c.text(k, &f_sub, Rect { left: pad, top: dy, right: pad + 115.0, bottom: dy + 20.0 }, sub);
                c.text(v, &f_body, Rect { left: pad + 120.0, top: dy - 1.0, right: self.w - pad, bottom: dy + 20.0 }, text);
                dy += 22.0;
            }
            c.text("Items remaining:", &f_sub, Rect { left: pad, top: dy, right: pad + 115.0, bottom: dy + 20.0 }, sub);
            c.text(&rem_s, &f_body, Rect { left: pad + 120.0, top: dy - 1.0, right: self.w - pad, bottom: dy + 20.0 }, text);
        }

        self.hits = hits;
        c.blit(hdc);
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
        WM_TIMER => {
            if wp.0 == TIMER_UI {
                let _ = InvalidateRect(Some(h), None, false);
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
                    st.hover = None;
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    if let Some(idx) = st.hit_at(px / st.scale, py / st.scale) {
                        match st.hits[idx].1 {
                            Hit::Pause => {
                                let p = !st.paused.load(Ordering::Relaxed);
                                st.paused.store(p, Ordering::Relaxed);
                            }
                            Hit::Cancel => {
                                st.cancelled.store(true, Ordering::Relaxed);
                                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                            }
                            Hit::ToggleDetails => {
                                st.details = !st.details;
                            }
                        }
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_CLOSE => {
            STATE.with(|c| {
                if let Some(st) = c.borrow().as_ref() {
                    st.cancelled.store(true, Ordering::Relaxed);
                }
            });
            let _ = KillTimer(Some(h), TIMER_UI);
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

    let mut is_move = false;
    let mut demo = false;
    let mut dest: Option<PathBuf> = None;
    let mut sources: Vec<PathBuf> = Vec::new();
    for a in std::env::args().skip(1) {
        if a.eq_ignore_ascii_case("--move") {
            is_move = true;
        } else if a.eq_ignore_ascii_case("--demo") {
            demo = true;
        } else if let Some(d) = a.strip_prefix("--to=") {
            dest = Some(PathBuf::from(d));
        } else if !a.starts_with('-') {
            sources.push(PathBuf::from(a));
        }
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
    let title_w = to_wide_z(if is_move { "Moving files" } else { "Copying files" });
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (520.0 * scale).round() as i32,
            (360.0 * scale).round() as i32,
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
        let _ = SetTimer(Some(hwnd), TIMER_UI, 150, None);
    }

    let mut cr = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut cr); }
    let wdpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;

    let paused = Arc::new(AtomicBool::new(false));
    let cancelled = Arc::new(AtomicBool::new(false));

    let init_snap = if demo || sources.is_empty() || dest.is_none() {
        ProgressSnap {
            is_move,
            from_label: "Downloads".into(),
            to_label: "Projects".into(),
            current_name: "archive-2026.iso".into(),
            total_files: 128,
            done_files: 84,
            total_bytes: 2_400_000_000,
            done_bytes: 1_512_000_000,
            speed_bps: 384.6 * 1_048_576.0,
            history: vec![
                210.0, 265.0, 310.0, 340.0, 325.0, 360.0, 395.0, 412.0, 390.0, 372.0,
                385.0, 405.0, 418.0, 392.0, 380.0, 384.6,
            ],
            finished: false,
            cancelled: false,
            error: None,
        }
    } else {
        let from_label = sources[0]
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Source".into());
        let to_label = dest
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Destination".into());
        ProgressSnap {
            is_move,
            from_label,
            to_label,
            current_name: "Preparing...".into(),
            total_files: sources.len(),
            done_files: 0,
            total_bytes: 0,
            done_bytes: 0,
            speed_bps: 0.0,
            history: Vec::new(),
            finished: false,
            cancelled: false,
            error: None,
        }
    };

    let snap = Arc::new(Mutex::new(init_snap));
    if !demo && !sources.is_empty() {
        if let Some(d) = dest {
            spawn_transfer(sources, d, is_move, Arc::clone(&paused), Arc::clone(&cancelled), Arc::clone(&snap));
        }
    }

    STATE.with(|c| {
        *c.borrow_mut() = Some(Box::new(AppState {
            hwnd,
            dark,
            scale: wdpi,
            w: (cr.right as f32 / wdpi).max(1.0),
            h: (cr.bottom as f32 / wdpi).max(1.0),
            details: true,
            paused,
            cancelled,
            snap,
            hover: None,
            hits: Vec::new(),
            tracking: false,
            msg_settings: settings_msg(),
        }));
    });

    let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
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
