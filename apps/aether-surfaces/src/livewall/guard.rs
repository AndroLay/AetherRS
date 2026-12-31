//! The small half of the live wallpaper. It starts the player when somebody can see the desktop, holds the last picture
//! while nothing moves, and changes the video by the clock. It never touches the graphics card itself.

use super::*;
use std::path::PathBuf;
use aether_core::start::Child;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, RedrawWindow, SetStretchBltMode, StretchDIBits, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HALFTONE, PAINTSTRUCT, RDW_INVALIDATE,
    RDW_UPDATENOW, SRCCOPY,
};

/// The windows with the plain picture, one for each screen.
static STILLS: Mutex<Vec<isize>> = Mutex::new(Vec::new());

fn file() -> PathBuf {
    crate::log::exe_dir().join("livewall-still.png")
}

fn legacy_bmp_file() -> PathBuf {
    crate::log::exe_dir().join("livewall-still.bmp")
}

/// `px`: blue, green, red, nothing, from the top. Encoded as lossless PNG (§8.2 #3) to keep on-disk
/// footprint ~1–2 MB instead of an uncompressed 8.8 MB `.bmp`, and cleans up any legacy `.bmp`.
pub fn write_still(w: u32, h: u32, px: &[u8]) {
    if w == 0 || h == 0 || px.len() < (w as usize).saturating_mul(h as usize).saturating_mul(4) {
        return;
    }
    let words: Vec<u32> = px
        .chunks_exact(4)
        .take((w as usize) * (h as usize))
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], 0xFF]))
        .collect();
    let img = aether_shell_core::media::img::BgraImage { px: words, w, h };
    let dst = file();
    let tmp = dst.with_extension("png.new");
    let ok = aether_shell_core::media::img::encode_png_file(&tmp, &img).is_ok()
        && std::fs::rename(&tmp, &dst)
            .or_else(|_| {
                let _ = std::fs::remove_file(&dst);
                std::fs::rename(&tmp, &dst)
            })
            .is_ok();
    if ok {
        let _ = std::fs::remove_file(legacy_bmp_file());
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
}

pub fn is_still(h: HWND) -> bool {
    STILLS.lock().is_ok_and(|s| s.contains(&(h.0 as isize)))
}

/// The picture is read when it is drawn and forgotten again; the desktop keeps what was drawn.
pub fn paint(h: HWND) {
    let path = if file().is_file() { file() } else { legacy_bmp_file() };
    // SAFETY: our own window; GDI paint lifecycle is paired with `EndPaint`.
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(h, &mut ps);
        let mut to = RECT::default();
        let _ = GetClientRect(h, &mut to);
        if let Ok(img) = aether_shell_core::media::img::decode_file_bgra(&path) {
            let (l, t, r, e) = rest::fill(img.w, img.h, to.right.max(0) as u32, to.bottom.max(0) as u32);
            let (fw, fh) = (img.w as f32, img.h as f32);
            let src_x = (l * fw) as i32;
            let src_y = (t * fh) as i32;
            let src_w = ((r - l) * fw).max(1.0) as i32;
            let src_h = ((e - t) * fh).max(1.0) as i32;
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: img.w as i32,
                    biHeight: -(img.h as i32), // top-down BGRA
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            SetStretchBltMode(dc, HALFTONE);
            let _ = StretchDIBits(
                dc,
                0,
                0,
                to.right,
                to.bottom,
                src_x,
                src_y,
                src_w,
                src_h,
                Some(img.px.as_ptr().cast()),
                &bmi,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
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

fn hang_stills(v: &mut Vec<Window>, wish: &Wish) {
    v.clear();
    if let Ok(mut s) = STILLS.lock() {
        s.clear();
    }
    // The picture on the disk can be of another wallpaper; that one would flash up first.
    if place_key().as_deref() != Some(wish.key().as_str()) {
        return;
    }
    let Some(parent) = (file().is_file() || legacy_bmp_file().is_file()).then(shared_place).flatten() else { return };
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
        aether_shell_core::media::wall_library::part_at(hour() as u32)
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
        aether_shell_core::media::wall_library::next_video().is_some()
    }
}

/// How the guard ended: it was switched off. Somebody may have switched it on again meanwhile.
pub const OFF: i32 = 2;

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
    // The player ended again and again: nothing is tried until something else is chosen.
    let mut failed = false;
    let mut missing_look = Instant::now();
    let mut others = Instant::now();
    let mut without_shell: Option<Instant> = None;
    let mut calendar = Calendar { since: Instant::now(), part: Calendar::now() };
    let me = std::env::current_exe().map_err(|_| windows::core::Error::empty())?;
    let apps_only = aether_shell_core::programs::apps::apps_only_mode();
    {
        let mut used: Vec<PathBuf> = aether_shell_core::media::wall_library::Library::load(aether_shell_core::media::wall_library::Of::Videos).all.into_iter().map(|o| o.path).collect();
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
                hang_stills(&mut stills, &wish);
            }
            if let Some(h) = player_window() {
                // SAFETY: a message without pointers.
                let _ = unsafe { PostMessageW(Some(h), M_SETTINGS.load(Relaxed), WPARAM(0), LPARAM(0)) };
            }
            NUDGE.store(true, Relaxed);
        }
        if AGAIN.swap(false, Relaxed) {
            let new = Wish::read();
            if !new.on {
                log("live wallpaper: switched off");
                break OFF;
            }
            if new.scene != wish.scene || new.chosen != wish.chosen || new.perf != wish.perf || new.missing != wish.missing {
                must = true;
                failed = false;
                backoff.reset();
            }
            wish = new;
            if let Some(h) = player_window() {
                // SAFETY: the same message without data goes on to the player.
                let _ = unsafe { PostMessageW(Some(h), M_SETTINGS.load(Relaxed), WPARAM(0), LPARAM(0)) };
            }
            NUDGE.store(true, Relaxed);
        }
        if wish.missing {
            // The video is not there; it may be on a drive that is plugged in later.
            if !stills.is_empty() || player.is_some() {
                stop(&mut player);
                stills.clear();
                if let Ok(mut s) = STILLS.lock() {
                    s.clear();
                }
            }
            tell(State::Missing);
            if missing_look.elapsed() >= Duration::from_secs(5) {
                missing_look = Instant::now();
                AGAIN.store(!Wish::read().missing, Relaxed);
            }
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
                Some(0) if !Wish::read().on => break OFF,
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
                            failed = true;
                            tell(State::Failed);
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
            tell(State::Other);
            break 0;
        }
        if !wish.missing && !hang_well(&stills) {
            hang_stills(&mut stills, &wish);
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
                    preparer = aether_core::start::Command::new(&me)
                        .args(["--prepare", &vid, &tw.to_string(), &th.to_string()])
                        .spawn()
                        .ok();
                }
            }
        }
        let want_play = !SUSPENDED.load(Relaxed)
            && !wish.missing
            && !failed
            && backoff.can_start(guard_begun.elapsed().as_secs())
            && (must || (!wish.paused && rest::rest_with(&look(), wish.battery, wish.pause_mode).is_none()));
        if player.is_none() && want_play {
            player = aether_core::start::Command::new(&me).arg("--play").spawn().ok();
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
