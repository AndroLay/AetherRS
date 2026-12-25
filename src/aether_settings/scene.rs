//! What stands behind and above the settings: the soft light of the window, the sky with the kite on Home, and the
//! small desktop that shows every change at once.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use super::gpu::Canvas;
use crate::sky::{Moment, Scene, Sky, Words};

/// The colour of the window, dark and light, as 0xRRGGBB.
pub const GROUND: [u32; 2] = [0x0C0B19, 0xF3F4FC];

fn parts(c: u32) -> [f32; 3] {
    [(c >> 16 & 255) as f32, (c >> 8 & 255) as f32, (c & 255) as f32]
}

/// The background of the whole window: one colour with a light in the lower left corner and, with `tint`, one in the
/// colour of the page at the top. Kept until the window or the page changes.
pub struct Backdrop {
    key: (i32, i32, bool, Option<u32>),
    /// Changes with every new picture.
    pub id: usize,
    pub px: Vec<u32>,
}

/// A number for a picture, so the canvas knows whether it has it already.
fn new_id() -> usize {
    static LAST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
    LAST.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl Backdrop {
    pub fn get(old: Option<Backdrop>, w: i32, h: i32, scale: f32, dark: bool, tint: Option<u32>) -> Backdrop {
        let key = (w, h, dark, tint);
        match old {
            Some(b) if b.key == key => b,
            old => Self { key, id: new_id(), px: Self::paint(old.map(|b| b.px).unwrap_or_default(), w, h, scale, dark, tint) },
        }
    }

    fn paint(mut px: Vec<u32>, w: i32, h: i32, scale: f32, dark: bool, tint: Option<u32>) -> Vec<u32> {
        // The light is worked out on a coarse grid and spread between its points.
        const CELL: usize = 16;
        let (w, h) = (w.max(1) as usize, h.max(1) as usize);
        let (gw, gh) = (w / CELL + 2, h / CELL + 2);
        let base = parts(GROUND[usize::from(!dark)]);
        let (corner, strong) = if dark { (parts(0x2A2070), 0.62) } else { (parts(0xCFD6FF), 0.75) };
        let top = tint.map(|t| (parts(t), if dark { 0.24 } else { 0.16 }));
        let (dw, dh) = (w as f32 / scale, h as f32 / scale);
        let glow = |x: f32, y: f32, cx: f32, cy: f32, rx: f32, ry: f32| {
            let d = ((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2);
            (1.0 - d).max(0.0).powi(2)
        };
        let grid: Vec<[f32; 3]> = (0..gw * gh)
            .map(|i| {
                let (x, y) = ((i % gw * CELL) as f32 / scale, (i / gw * CELL) as f32 / scale);
                let mut c = base;
                let mut add = |to: [f32; 3], a: f32| (0..3).for_each(|k| c[k] += (to[k] - c[k]) * a);
                add(corner, strong * glow(x, y, 0.0, dh, 560.0, 460.0));
                if let Some((t, a)) = top {
                    add(t, a * glow(x, y, dw * 0.60, -60.0, dw * 0.55, 380.0));
                }
                c
            })
            .collect();
        // A fine pattern hides the steps between two almost equal colours.
        const FINE: [f32; 16] = [0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0];
        px.clear();
        px.reserve(w * h);
        for y in 0..h {
            let (gy, fy) = (y / CELL, (y % CELL) as f32 / CELL as f32);
            for gx in 0..w.div_ceil(CELL) {
                let at = |x: usize, k: usize| grid[gy * gw + x][k] + (grid[(gy + 1) * gw + x][k] - grid[gy * gw + x][k]) * fy;
                let (a, b): ([f32; 3], [f32; 3]) = (std::array::from_fn(|k| at(gx, k)), std::array::from_fn(|k| at(gx + 1, k)));
                for x in gx * CELL..((gx + 1) * CELL).min(w) {
                    let (fx, fine) = ((x - gx * CELL) as f32 / CELL as f32, (FINE[(y & 3) * 4 + (x & 3)] + 0.5) / 16.0);
                    let c = |k: usize| (a[k] + (b[k] - a[k]) * fx + fine) as u32;
                    px.push(0xFF << 24 | c(0) << 16 | c(1) << 8 | c(2));
                }
            }
        }
        px
    }
}

/// The sky at the top of Home. It exists only while Home is on screen.
pub struct Hero {
    /// Made for this canvas and this scene.
    sky: Option<(u32, Scene, Sky)>,
    pub moment: Moment,
    /// 0 = at rest, 1 = flying.
    speed: f32,
}

impl Default for Hero {
    fn default() -> Self {
        Self { sky: None, moment: Moment { time: 4.2, wind: 13.0, height: 0.35, dim: 0.0, glow: 0.35 }, speed: 0.0 }
    }
}

impl Hero {
    /// Time goes on while the kite `flies`; otherwise it glides to rest. False when nothing moves.
    pub fn tick(&mut self, flies: bool, dt: f32) -> bool {
        let to = f32::from(flies);
        self.speed = aether_core::anim::exp_smooth(self.speed, to, 1.6, dt);
        if (self.speed - to).abs() < 0.02 {
            self.speed = to;
        }
        self.moment.time += dt * self.speed;
        self.moment.wind += dt * self.speed;
        self.speed > 0.0
    }

    /// Draw from `left` to the right edge, `height` high, of which `seen` is in view.
    pub fn draw(&mut self, cv: &Canvas, left: f32, height: f32, seen: f32, dark: bool, off: bool) {
        let width = cv.w as f32 / cv.scale - left;
        if width <= 1.0 || seen <= 0.0 {
            return;
        }
        let scene = Scene {
            left,
            width,
            height,
            kite: (width - (width * 0.22).clamp(150.0, 260.0), 112.0),
            zoom: 0.66,
            words: Words::Left,
            morning: !dark,
            ground: Some((GROUND[usize::from(!dark)], 96.0)),
        };
        self.moment.dim = if off { 0.7 } else { 0.0 };
        let (rt, factory) = cv.target();
        if self.sky.as_ref().is_none_or(|k| k.0 != cv.id || k.1 != scene) {
            self.sky = factory.and_then(|f| Sky::new(rt, &f, scene).ok()).map(|k| (cv.id, scene, k));
        }
        if let Some((_, _, sky)) = &self.sky {
            cv.clipped(D2D_RECT_F { left, top: 0.0, right: left + width, bottom: seen }, || sky.draw(&self.moment, seen));
        }
    }
}

/// The desktop background, small. Read once in the background and again when it changes.
#[derive(Clone, Default)]
pub struct Wallpaper(Arc<Mutex<Shown>>);

#[derive(Default)]
struct Shown {
    /// What was asked for last: the file and when it was written.
    of: Option<(PathBuf, Option<std::time::SystemTime>)>,
    picture: Option<Arc<Small>>,
}

pub struct Small {
    pub id: usize,
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
    /// Of a video: length, size, and kind.
    pub note: String,
}

impl Wallpaper {
    /// Drop the cached wallpaper thumbnail so the next paint reads the current picture again.
    pub fn invalidate(&self) {
        if let Ok(mut now) = self.0.lock() {
            *now = Shown::default();
        }
    }

    /// The picture for the small desktop, if there is one. `h` is repainted when a new one has been read.
    pub fn picture(&self, h: HWND) -> Option<Arc<Small>> {
        let kind = crate::reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Wallpapers", "BackgroundType").unwrap_or(0);
        let file = if kind == 1 {
            String::new()
        } else {
            crate::reg::get_string(r"Control Panel\Desktop", "WallPaper").unwrap_or_default()
        };
        let file = PathBuf::from(file.trim());
        let mut now = self.0.lock().ok()?;
        if file.as_os_str().is_empty() || !file.is_file() {
            *now = Shown::default();
            return None;
        }
        let of = Some((file.clone(), std::fs::metadata(&file).and_then(|m| m.modified()).ok()));
        if now.of != of {
            now.of = of.clone();
            let (to, window) = (self.0.clone(), h.0 as isize);
            std::thread::spawn(move || {
                let picture = read_small(&file).map(Arc::new);
                if let Ok(mut now) = to.lock() {
                    if now.of == of {
                        now.picture = picture;
                    }
                }
                // SAFETY: repainting a window that is gone does nothing.
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(HWND(window as _)), None, false);
                }
            });
        }
        now.picture.clone()
    }
}

/// Small pictures for the gallery, read one after the other on one thread, so the page opens at once.
#[derive(Clone, Default)]
pub struct Thumbs(Arc<Mutex<ThumbState>>);

#[derive(Default)]
struct ThumbState {
    /// `None` = asked for but not read yet, or not readable.
    done: std::collections::HashMap<PathBuf, Option<Arc<Small>>>,
    waiting: std::collections::VecDeque<PathBuf>,
    busy: bool,
}

impl Thumbs {
    pub fn get(&self, file: &Path, h: HWND) -> Option<Arc<Small>> {
        let mut s = self.0.lock().ok()?;
        if let Some(p) = s.done.get(file) {
            return p.clone();
        }
        s.done.insert(file.to_path_buf(), None);
        s.waiting.push_back(file.to_path_buf());
        if !s.busy {
            s.busy = true;
            let (to, window) = (self.0.clone(), h.0 as isize);
            let started = std::thread::Builder::new().name("gallery".into()).spawn(move || loop {
                let next = to.lock().ok().and_then(|mut s| {
                    let n = s.waiting.pop_front();
                    s.busy = n.is_some();
                    n
                });
                let Some(file) = next else { return };
                let picture = read_to_width(&file, 320.0).map(Arc::new);
                if let Ok(mut s) = to.lock() {
                    s.done.insert(file, picture);
                }
                // SAFETY: repainting a window that is gone does nothing.
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(HWND(window as _)), None, false);
                }
            });
            s.busy = started.is_ok();
        }
        None
    }

    /// The page was left: give the memory back.
    pub fn forget(&self) {
        if let Ok(mut s) = self.0.lock() {
            s.waiting.clear();
            s.done.clear();
        }
    }
}

fn read_small(file: &Path) -> Option<Small> {
    read_to_width(file, 1280.0)
}

/// "0:32 · 3840 × 2160 · MP4"
fn video_note(file: &str) -> String {
    use windows::core::HSTRING;
    use windows::Win32::Storage::EnhancedStorage::{PKEY_Media_Duration, PKEY_Video_FrameHeight, PKEY_Video_FrameWidth};
    use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName};
    let mut out = Vec::new();
    // SAFETY: questions to an item of the shell on this thread.
    unsafe {
        if let Ok(i) = SHCreateItemFromParsingName::<_, _, IShellItem2>(&HSTRING::from(file), None) {
            if let Ok(t) = i.GetUInt64(&PKEY_Media_Duration) {
                let s = t / 10_000_000;
                out.push(if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) });
            }
            if let (Ok(w), Ok(h)) = (i.GetUInt32(&PKEY_Video_FrameWidth), i.GetUInt32(&PKEY_Video_FrameHeight)) {
                out.push(format!("{w} \u{D7} {h}"));
            }
        }
    }
    out.push(crate::media::meta::ext_of(file).to_uppercase());
    out.join(" \u{B7} ")
}

fn read_to_width(file: &Path, most: f32) -> Option<Small> {
    let name = file.to_string_lossy();
    if crate::media::meta::is_video_type(&name) {
        // SAFETY: COM on this thread only.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let note = video_note(&name);
        // Without a picture (a kind Windows cannot read) its name and details are still there.
        let a = crate::media::meta::art(&name, most as i32);
        let (w, h, px) = a.map_or((1, 1, vec![0xFF16_1826]), |a| {
            let px = a.px.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], 0xFF])).collect();
            (a.w as i32, a.h as i32, px)
        });
        return Some(Small { id: new_id(), w, h, px, note });
    }
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
    // SAFETY: COM on this thread only; the buffer has the size that is passed.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let frame = crate::picfile::decoder(&f, file).ok()?.GetFrame(0).ok()?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).ok()?;
        let k = (most / w.max(1) as f32).min(1.0);
        let (w, h) = (((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1));
        let scaler = f.CreateBitmapScaler().ok()?;
        scaler.Initialize(&frame, w, h, WICBitmapInterpolationModeFant).ok()?;
        let conv = f.CreateFormatConverter().ok()?;
        conv.Initialize(&scaler, &GUID_WICPixelFormat32bppBGR, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let mut px = vec![0u32; (w * h) as usize];
        let bytes = std::slice::from_raw_parts_mut(px.as_mut_ptr() as *mut u8, px.len() * 4);
        conv.CopyPixels(std::ptr::null(), w * 4, bytes).ok()?;
        px.iter_mut().for_each(|p| *p |= 0xFF << 24);
        Some(Small { id: new_id(), w: w as i32, h: h as i32, px, note: String::new() })
    }
}

/// A picture that moves is welcome now: somebody used the mouse or the keyboard a few seconds ago, the PC does not save
/// its battery, and animations are on in Windows.
pub fn may_move() -> bool {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    let mut power = SYSTEM_POWER_STATUS::default();
    let mut on = windows::core::BOOL(1);
    // SAFETY: local values of the sizes the functions expect.
    unsafe {
        let _ = GetSystemPowerStatus(&mut power);
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    on.as_bool() && power.SystemStatusFlag != 1 && !still_for(6_000)
}

/// Nobody has touched the PC for so many milliseconds.
fn still_for(ms: u32) -> bool {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut i = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: local structure with its size set.
    unsafe { GetLastInputInfo(&mut i).as_bool() && GetTickCount().wrapping_sub(i.dwTime) > ms }
}

/// The programs that run all the time. Open apps such as File Explorer are not counted.
const ALWAYS: [&str; 6] = ["aethershell.exe", "aetherboot.exe", "aetherguard.exe", "aethergov.exe", "aetherisland.exe", "aetherwidgets.exe"];

/// Memory AetherRS itself uses, in MB.
pub fn own_memory() -> u32 {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    let mut sum = 0usize;
    // SAFETY: the snapshot and the process handles are closed here; the structures have their sizes set.
    unsafe {
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return 0 };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(all, &mut e).is_ok();
        while more {
            let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&e.szExeFile[..n]).to_ascii_lowercase();
            if ALWAYS.contains(&name.as_str()) {
                if let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, e.th32ProcessID) {
                    let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
                    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
                    if GetProcessMemoryInfo(p, &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, size).is_ok() {
                        sum += m.PrivateUsage;
                    }
                    let _ = CloseHandle(p);
                }
            }
            more = Process32NextW(all, &mut e).is_ok();
        }
        let _ = CloseHandle(all);
    }
    (sum / (1024 * 1024)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The background has no holes at any size, is almost the ground colour far from the lights, and is kept.
    #[test]
    fn backdrop_covers_everything() {
        for (w, h) in [(1, 1), (16, 16), (17, 31), (640, 401)] {
            for dark in [true, false] {
                let b = Backdrop::get(None, w, h, 1.25, dark, Some(0xD946A0));
                assert_eq!(b.px.len(), (w * h) as usize);
                assert!(b.px.iter().all(|p| p >> 24 == 0xFF));
            }
        }
        let b = Backdrop::get(None, 1600, 1000, 1.0, true, None);
        let (far, ground) = (parts(b.px[400 * 1600 + 1500]), parts(GROUND[0]));
        assert!((0..3).all(|k| (far[k] - ground[k]).abs() <= 1.0), "{far:?}");
        let at = b.px.as_ptr();
        assert_eq!(Backdrop::get(Some(b), 1600, 1000, 1.0, true, None).px.as_ptr(), at);
    }

    /// The kite glides to rest within seconds, then nothing is drawn any more; it flies again when it may.
    #[test]
    fn kite_comes_to_rest() {
        let mut hero = Hero::default();
        assert!(!hero.tick(false, 0.04), "at rest until somebody is there");
        assert!((0..100).all(|_| hero.tick(true, 0.04)));
        let n = (0..200).take_while(|_| hero.tick(false, 0.04)).count();
        assert!((25..100).contains(&n), "{n} steps of 40 ms");
        let at = hero.moment.time;
        assert!(!hero.tick(false, 0.04) && hero.moment.time == at);
        assert!(hero.tick(true, 0.04) && hero.moment.time > at);
    }

    /// The sky fills its part of the canvas and nothing else, in both themes and also when it is half scrolled away.
    #[test]
    fn sky_stays_in_its_place() {
        let (cv, dc) = Canvas::memory(900, 500, 1.25);
        let mut hero = Hero::default();
        for dark in [true, false] {
            for seen in [238.0f32, 90.0] {
                cv.begin();
                cv.fill(D2D_RECT_F { left: 0.0, top: 0.0, right: 900.0, bottom: 500.0 }, 0.0, super::super::ui::rgb(255, 0, 0));
                hero.draw(&cv, 240.0, 238.0, seen, dark, false);
                assert!(cv.end());
                // SAFETY: only reads pixels of the canvas.
                let red = |x: i32, y: i32| unsafe { windows::Win32::Graphics::Gdi::GetPixel(dc, x, y) }.0 == 0x0000_00FF;
                let end = (seen * 1.25).round() as i32;
                assert!(red(298, 10) && !red(301, 10) && !red(899, end - 2) && red(899, end + 1), "{dark} {seen}");
            }
        }
    }
}
