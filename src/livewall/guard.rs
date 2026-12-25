//! The small half of the live wallpaper. It starts the player when somebody can see the desktop, holds the last picture
//! while nothing moves, and changes the video by the clock. It never touches the graphics card itself.

use super::*;
use std::path::PathBuf;
use std::process::Child;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateCompatibleDC, DeleteDC, DeleteObject, EndPaint, GetObjectW, RedrawWindow, SelectObject, SetStretchBltMode, StretchBlt, BITMAP, HALFTONE, PAINTSTRUCT, RDW_INVALIDATE,
    RDW_UPDATENOW, SRCCOPY,
};

/// The windows with the plain picture, one for each screen.
static STILLS: Mutex<Vec<isize>> = Mutex::new(Vec::new());

fn file() -> PathBuf {
    crate::log::exe_dir().join("livewall-still.bmp")
}

/// `px`: blue, green, red, nothing, from the top. Streamed straight to disk without duplicating the pixel buffer.
pub fn write_still(w: u32, h: u32, px: &[u8]) {
    use std::io::Write;
    let new = file().with_extension("new");
    let ok = std::fs::File::create(&new).and_then(|mut f| {
        let mut hdr = [0u8; 54];
        hdr[0..2].copy_from_slice(b"BM");
        for (i, v) in [54 + px.len() as u32, 0, 54, 40, w, (-(h as i32)) as u32, 1 | 32 << 16, 0, px.len() as u32, 0, 0, 0, 0]
            .into_iter()
            .enumerate()
        {
            hdr[2 + i * 4..6 + i * 4].copy_from_slice(&v.to_le_bytes());
        }
        f.write_all(&hdr)?;
        f.write_all(px)?;
        f.flush()
    });
    if ok.and_then(|()| std::fs::rename(&new, file())).is_err() {
        let _ = std::fs::remove_file(&new);
    }
}

pub fn is_still(h: HWND) -> bool {
    STILLS.lock().is_ok_and(|s| s.contains(&(h.0 as isize)))
}

/// The picture is read when it is drawn and forgotten again; the desktop keeps what was drawn.
pub fn paint(h: HWND) {
    let name = crate::wide::to_wide_z(&file().to_string_lossy());
    // SAFETY: our own window; every object is given back.
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(h, &mut ps);
        let mut to = RECT::default();
        let _ = GetClientRect(h, &mut to);
        if let Ok(pic) = LoadImageW(None, PCWSTR(name.as_ptr()), IMAGE_BITMAP, 0, 0, LR_LOADFROMFILE | LR_CREATEDIBSECTION) {
            let pic = windows::Win32::Graphics::Gdi::HBITMAP(pic.0);
            let mut b = BITMAP::default();
            GetObjectW(pic.into(), size_of::<BITMAP>() as i32, Some((&raw mut b).cast()));
            let (l, t, r, e) = rest::fill(b.bmWidth.max(0) as u32, b.bmHeight.max(0) as u32, to.right.max(0) as u32, to.bottom.max(0) as u32);
            let (w, hi) = (b.bmWidth as f32, b.bmHeight as f32);
            let from = CreateCompatibleDC(Some(dc));
            let old = SelectObject(from, pic.into());
            SetStretchBltMode(dc, HALFTONE);
            let _ = StretchBlt(dc, 0, 0, to.right, to.bottom, Some(from), (l * w) as i32, (t * hi) as i32, ((r - l) * w) as i32, ((e - t) * hi) as i32, SRCCOPY);
            SelectObject(from, old);
            let _ = DeleteDC(from);
            let _ = DeleteObject(pic.into());
        }
        let _ = EndPaint(h, &ps);
    }
    Gpu::trim_working_set();
}

/// The player wrote a new last picture. Ensure still windows exist and repaint immediately so
/// hiding/closing the player never flashes black.
pub fn still_changed() {
    let all: Vec<isize> = STILLS.lock().map(|s| s.clone()).unwrap_or_default();
    if all.is_empty() {
        NUDGE.store(true, Relaxed);
        return;
    }
    for h in all {
        // SAFETY: our own windows.
        let _ = unsafe { RedrawWindow(Some(HWND(h as _)), None, None, RDW_INVALIDATE | RDW_UPDATENOW) };
    }
}

fn hang_stills(v: &mut Vec<Window>) {
    v.clear();
    if let Ok(mut s) = STILLS.lock() {
        s.clear();
    }
    let Some(parent) = file().is_file().then(place).flatten() else { return };
    for (l, t, r, b) in screens() {
        let mut at = [POINT { x: l, y: t }];
        // SAFETY: the parent belongs to the desktop, as in `hang`.
        let made = unsafe {
            MapWindowPoints(None, Some(parent), &mut at);
            GetModuleHandleW(None).ok().and_then(|hi| {
                CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TRANSPARENT, CLASS, PCWSTR::null(), WS_CHILD, at[0].x, at[0].y, r - l, b - t, Some(parent), None, Some(hi.into()), None).ok()
            })
        };
        let Some(h) = made else { continue };
        if let Ok(mut s) = STILLS.lock() {
            s.push(h.0 as isize);
        }
        v.push(Window(h));
        // SAFETY: at the bottom, so that the windows of the player are above it.
        unsafe {
            let _ = SetWindowPos(h, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }
}

/// Still there, on the screens as they are now?
fn hang_well(v: &[Window]) -> bool {
    let now = screens();
    v.len() == now.len()
        && v.iter().all(|w| {
            let mut r = RECT::default();
            // SAFETY: questions about our own windows.
            let there = unsafe { IsWindow(Some(w.0)).as_bool() && GetWindowRect(w.0, &mut r).is_ok() };
            there && now.contains(&(r.left, r.top, r.right, r.bottom))
        })
}

fn player_window() -> Option<HWND> {
    // SAFETY: a question for a window's name.
    unsafe { FindWindowW(CLASS, PLAYER) }.ok().filter(|h| !h.0.is_null())
}

fn stop(player: &mut Option<Child>) {
    let Some(mut p) = player.take() else { return };
    if let Some(h) = player_window() {
        // SAFETY: a message without data.
        let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
    for _ in 0..60 {
        if matches!(p.try_wait(), Ok(Some(_)) | Err(_)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = p.kill(); // our own child, and it did not answer for three seconds
    let _ = p.wait();
}

/// Changes the video when its time is over or another part of the day begins. true = there is another one.
struct Calendar {
    since: Instant,
    part: &'static str,
}

impl Calendar {
    fn now() -> &'static str {
        crate::wall_library::part_at(hour() as u32)
    }

    fn turn(&mut self) -> bool {
        let st = crate::ini::IniStore::new();
        let get = |k: &str| st.get("livewall", k).unwrap_or_default().trim().to_string();
        let part = Self::now();
        let new_part = get("bytime") == "1" && part != self.part;
        let every = get("change").parse::<u64>().unwrap_or(0) * 60;
        if get("what") != "video" || !(new_part || every > 0 && self.since.elapsed().as_secs() >= every) {
            return false;
        }
        (self.since, self.part) = (Instant::now(), part);
        crate::wall_library::next_video().is_some()
    }
}

pub fn run() -> windows::core::Result<i32> {
    let mut wish = Wish::read();
    let mut stills: Vec<Window> = Vec::new();
    let mut player: Option<Child> = None;
    let mut player_started = Instant::now();
    let mut backoff = rest::GuardBackoff::new();
    let guard_begun = Instant::now();
    let mut preparer: Option<Child> = None;
    // Something else was chosen: it is shown once, even while the desktop is covered.
    let mut must = true;
    let mut others = Instant::now();
    let mut without_shell: Option<Instant> = None;
    let mut calendar = Calendar { since: Instant::now(), part: Calendar::now() };
    let me = std::env::current_exe().map_err(|_| windows::core::Error::empty())?;
    let apps_only = crate::apps::apps_only_mode();
    {
        let mut used: Vec<PathBuf> = crate::wall_library::Library::load(crate::wall_library::Of::Videos).all.into_iter().map(|o| o.path).collect();
        used.push(PathBuf::from(&wish.chosen));
        fit::tidy(&used, wish.perf.fit_target(main_screen()));
    }
    log("live wallpaper: the guard is there");
    let end = loop {
        if !messages() {
            break 0;
        }
        if preparer.as_mut().is_some_and(|p| matches!(p.try_wait(), Ok(Some(_)) | Err(_))) {
            preparer = None;
        }
        if WOKE.swap(false, Relaxed) {
            // After sleep/wake, rebuild still windows if WorkerW/monitors changed and nudge player recovery.
            if !hang_well(&stills) {
                hang_stills(&mut stills);
            }
            if let Some(h) = player_window() {
                let _ = unsafe { PostMessageW(Some(h), M_SETTINGS.load(Relaxed), WPARAM(0), LPARAM(0)) };
            }
            NUDGE.store(true, Relaxed);
        }
        if AGAIN.swap(false, Relaxed) {
            let new = Wish::read();
            if !new.on {
                log("live wallpaper: switched off");
                break 0;
            }
            must |= new.scene != wish.scene || new.chosen != wish.chosen || new.perf != wish.perf;
            if new.scene != wish.scene || new.chosen != wish.chosen || new.perf != wish.perf {
                backoff.reset();
            }
            wish = new;
            if let Some(h) = player_window() {
                // SAFETY: the same message without data goes on to the player.
                let _ = unsafe { PostMessageW(Some(h), M_SETTINGS.load(Relaxed), WPARAM(0), LPARAM(0)) };
            }
            NUDGE.store(true, Relaxed);
        }
        if calendar.turn() {
            AGAIN.store(true, Relaxed);
            continue;
        }
        if let Some(code) = player.as_mut().and_then(|p| p.try_wait().ok().flatten()) {
            player = None;
            let lived = player_started.elapsed().as_secs();
            let now_sec = guard_begun.elapsed().as_secs();
            match code.code() {
                Some(RESTS) => {
                    must = false;
                    backoff.reset();
                }
                Some(0) => break 0,
                other => {
                    // Keep the guard's last-frame still visible (zero black flash) and auto-recover
                    // the player with bounded backoff instead of killing live wallpaper permanently.
                    match backoff.on_crash(now_sec, lived) {
                        Some(delay) => {
                            log(&format!(
                                "live wallpaper: player exited ({other:?}) after {lived}s; keeping last frame and recovering in {delay}s"
                            ));
                        }
                        None => {
                            log(&format!(
                                "live wallpaper: player exited repeatedly ({other:?}); keeping last still frame until settings change"
                            ));
                            break 1;
                        }
                    }
                }
            }
        }
        NUDGE.store(false, Relaxed);
        // SAFETY: a question for a window's name.
        let shell = apps_only || unsafe { FindWindowW(w!("AetherRSShellMsg"), None) }.is_ok();
        without_shell = if shell { None } else { without_shell.or(Some(Instant::now())) };
        if without_shell.is_some_and(|t| t.elapsed() > Duration::from_secs(60)) {
            log("live wallpaper: AetherRS is not running any more");
            break 0;
        }
        // Whoever starts another wallpaper program wants to see that one. Its window is noticed at once, its name (it may
        // still be loading) every ten seconds.
        let known = others.elapsed() > Duration::from_secs(10);
        if known {
            others = Instant::now();
        }
        if let Some(n) = guest().map(|p| format!("another program ({p})")).or_else(|| known.then(another).flatten()) {
            log(&format!("live wallpaper: {n} shows a wallpaper; it gets the desktop"));
            break 0;
        }
        if !hang_well(&stills) {
            hang_stills(&mut stills);
        }
        // Never run `--prepare` concurrently with `--play`: only transcode an oversized video while
        // the player is resting (zero concurrent 4K decode+encode RAM spike!).
        if player.is_none() && preparer.is_none() && !SUSPENDED.load(Relaxed) {
            if let Some((vid, tw, th)) = take_pending_prepare() {
                let target = (tw, th);
                if wish.fit
                    && std::path::Path::new(&vid).is_file()
                    && !fit::copy_of(std::path::Path::new(&vid), target).exists()
                    && !look().on_battery
                {
                    preparer = std::process::Command::new(&me)
                        .args(["--prepare", &vid, &tw.to_string(), &th.to_string()])
                        .spawn()
                        .ok();
                }
            }
        }
        let want_play = !SUSPENDED.load(Relaxed)
            && backoff.can_start(guard_begun.elapsed().as_secs())
            && (must || (!wish.paused && rest::rest_with(&look(), wish.battery, wish.pause_mode).is_none()));
        if player.is_none() && want_play {
            player = std::process::Command::new(&me).arg("--play").spawn().ok();
            player_started = Instant::now();
            if player.is_none() {
                break 1;
            }
        }
        use std::os::windows::io::AsRawHandle;
        let wait: Vec<HANDLE> = player.iter().map(|p| HANDLE(p.as_raw_handle())).collect();
        // Windows tells when another window comes to the front. What it does not tell is looked at now and then: often
        // enough while nothing moves, rarely while the player looks itself.
        let ms = if player.is_some() { 10_000 } else { 2_000 };
        // SAFETY: waits for messages or the end of our own child.
        unsafe { MsgWaitForMultipleObjects(Some(&wait), false, ms, QS_ALLINPUT) };
    };
    stop(&mut player);
    if let Some(mut prep) = preparer.take() {
        let _ = prep.kill();
        let _ = prep.wait();
    }
    stills.clear();
    Ok(end)
}
