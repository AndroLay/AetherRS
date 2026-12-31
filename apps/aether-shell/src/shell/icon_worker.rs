//! Icons are read on a thread of their own. Windows needs 20 to 300 ms for one, and while Start opens there are dozens:
//! drawn on the thread of the taskbar, everything stood still. The pixels come back as a message and are only turned
//! into a picture there. The thread ends after a few quiet seconds.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use aether_core::line::{channel, Sender};
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;
use aether_shell_rt::icons::{icon_free, icon_from_hicon, pixels_from_hbitmap, src_px, wic_from_pixels, window_icon_src};
use aether_shell_rt::ids::WM_W12_ICON;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::{APPS, KNOWN_APPS};
use aether_shell_rt::win::MSG;

/// Generation counter for taskbar app icon reloads so stale async results from rapid repeated
/// theme switches never overwrite icons from the latest theme/pack/size.
static APP_ICON_GEN: AtomicU32 = AtomicU32::new(1);

pub fn bump_app_icon_gen() -> u32 {
    APP_ICON_GEN.fetch_add(1, Ordering::AcqRel).wrapping_add(1)
}

pub fn app_icon_gen() -> u32 {
    APP_ICON_GEN.load(Ordering::Acquire)
}

/// Pure check used by `icon_done` (and unit tests): accept an async taskbar app icon only if it
/// belongs to the latest reload generation and matches the current taskbar icon pixel size.
pub fn should_accept_app_icon(gen: u32, current_gen: u32, px: i32, current_px: i32) -> bool {
    gen == current_gen && px > 0 && px == current_px
}
use windows::Win32::Foundation::{HWND, LPARAM, SIZE, };
use windows::Win32::Graphics::Gdi::{DeleteObject, HGDIOBJ};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, IBindCtx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{IShellItem, IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, PrivateExtractIconsW, HICON};
use windows::core::Interface;

/// Whose icon it is. Names instead of places: the lists can change while the icon is on its way.
#[derive(Clone, PartialEq, Eq)]
pub enum Whose {
    /// An entry of the list of all programs (its id), and the round it was asked in.
    Start(String, u32),
    /// A card of Alt+Tab (its key there).
    Switch(String),
    /// An app on the taskbar: aumid, command, name, and reload generation.
    App(String, String, String, u32),
}

/// Where to look, in this order. A program file is asked for its own icon first.
pub enum Place {
    /// Active theme pack custom icon (`crate::features::look::icon_pack`), checked first when a pack is active.
    Pack(Vec<String>),
    /// The AetherRS program that stands for this entry, if one does: target, program file, name.
    Ours(String, String, String),
    Exe(String),
    Name(String),
}

struct Job {
    whose: Whose,
    from: Vec<Place>,
    px: i32,
}

/// What the thread found. Handles are valid in the whole process.
enum Found {
    Icon(isize),
    Pixels(i32, i32, Vec<u8>),
}

struct Done {
    whose: Whose,
    px: i32,
    found: Option<Found>,
    /// From the icon pack in use: it is drawn as it is, without the frame around the others.
    of_pack: bool,
}

static LINE: Mutex<Option<Sender<Job>>> = Mutex::new(None);

/// Ask for an icon. `icon_done` gets it.
pub fn ask(whose: Whose, from: Vec<Place>, px: i32) {
    let hwnd = MSG.get().0 as isize;
    let mut line = LINE.lock().unwrap_or_else(|e| e.into_inner());
    let mut job = Job { whose, from, px };
    if let Some(tx) = line.as_ref() {
        match tx.send(job) {
            Ok(()) => return,
            Err(back) => job = back.0, // the thread has just ended
        }
    }
    let (tx, rx) = channel::<Job>();
    let started = aether_core::background::aside("icons", move || {
        // SAFETY: balanced below; the thread uses only its own objects.
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        loop {
            match rx.recv_timeout(Duration::from_secs(4)) {
                Ok(job) => deliver(hwnd, work(job)),
                Err(RecvTimeoutError::Timeout) => {
                    // Under the lock nobody can send any more once the line is gone.
                    let mut line = LINE.lock().unwrap_or_else(|e| e.into_inner());
                    match rx.try_recv() {
                        Ok(job) => {
                            drop(line);
                            deliver(hwnd, work(job));
                        }
                        Err(_) => {
                            *line = None;
                            break;
                        }
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        if com {
            // SAFETY: matches the call above.
            unsafe { CoUninitialize() };
        }
    });
    if started && tx.send(job).is_ok() {
        *line = Some(tx);
    }
}

fn work(job: Job) -> Done {
    // Drop superseded taskbar reload jobs before touching disk/shell COM.
    if let Whose::App(_, _, _, gen) = &job.whose {
        if *gen != app_icon_gen() {
            return Done { whose: job.whose, px: job.px, found: None, of_pack: false };
        }
    }
    let found = job.from.iter().find_map(|f| Some((look_in(f, job.px)?, matches!(f, Place::Pack(_)))));
    let of_pack = found.as_ref().is_some_and(|f| f.1);
    Done { whose: job.whose, px: job.px, found: found.map(|f| f.0), of_pack }
}

fn look_in(place: &Place, px: i32) -> Option<Found> {
    match place {
        Place::Pack(keys) => keys.iter().filter(|k| !k.is_empty()).find_map(|k| from_pack(k, px)),
        Place::Ours(target, exe, name) => {
            aether_shell_core::programs::apps::icon_exe_for_entry(target, exe, Some(name)).and_then(|p| from_exe(&p.to_string_lossy(), px))
        }
        Place::Exe(p) => from_exe(p, px),
        Place::Name(n) => {
            let exe = n.len() >= 4 && n.is_char_boundary(n.len() - 4) && n[n.len() - 4..].eq_ignore_ascii_case(".exe");
            exe.then(|| from_exe(n, px)).flatten().or_else(|| from_name(n, px))
        }
    }
}

fn from_pack(what: &str, px: i32) -> Option<Found> {
    let src = crate::features::look::icon_pack::icon(what, px)?;
    let (mut w, mut h) = (0u32, 0u32);
    // SAFETY: local out-parameters on our own WIC bitmap created on this thread.
    unsafe { src.GetSize(&mut w, &mut h) }.ok()?;
    if w == 0 || h == 0 || w > 512 || h > 512 {
        return None;
    }
    let mut buf = vec![0u8; (w * h * 4) as usize];
    unsafe { src.CopyPixels(std::ptr::null(), w * 4, &mut buf) }.ok()?;
    Some(Found::Pixels(w as i32, h as i32, buf))
}

static ICON_DONE_QUEUE: aether_core::sync::MsgQueue<Done> = aether_core::sync::MsgQueue::new();

fn deliver(hwnd: isize, done: Done) {
    if let Err(unsent) = ICON_DONE_QUEUE.post_raw(hwnd, WM_W12_ICON, 0, done) {
        let _ = to_source(unsent);
    }
}

fn from_exe(path: &str, px: i32) -> Option<Found> {
    if path.is_empty() || path.encode_utf16().count() >= 260 {
        return None;
    }
    let mut buf = [0u16; 260];
    for (b, c) in buf.iter_mut().zip(path.encode_utf16()) {
        *b = c;
    }
    let mut hi = [HICON::default()];
    // SAFETY: a zero-terminated path and room for one icon.
    let n = unsafe { PrivateExtractIconsW(&buf, 0, px, px, Some(&mut hi), None, 0) };
    (n != 0 && n != u32::MAX && !hi[0].0.is_null()).then(|| Found::Icon(hi[0].0 as isize))
}

fn from_name(name: &str, px: i32) -> Option<Found> {
    let w = to_wide_z(name);
    // SAFETY: a zero-terminated name; the bitmap belongs to us and is deleted after its pixels were copied.
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(pcw(&w), None::<&IBindCtx>).ok()?;
        let hb = item.cast::<IShellItemImageFactory>().ok()?.GetImage(SIZE { cx: px, cy: px }, SIIGBF_ICONONLY).ok()?;
        let out = pixels_from_hbitmap(hb);
        let _ = DeleteObject(HGDIOBJ(hb.0));
        out.map(|(w, h, p)| Found::Pixels(w, h, p))
    }
}

/// On the thread of the shell: the finished picture, and the handle is given back.
fn to_source(d: Done) -> Option<windows::Win32::Graphics::Imaging::IWICBitmapSource> {
    let src = match d.found? {
        Found::Icon(h) => {
            let h = HICON(h as *mut _);
            let out = icon_from_hicon(h, d.px);
            // SAFETY: made by `from_exe` for us.
            let _ = unsafe { DestroyIcon(h) };
            out
        }
        Found::Pixels(w, h, px) => wic_from_pixels(w, h, &px),
    }?;
    Some(if d.of_pack { src } else { crate::features::look::icon_pack::frame_fallback(src, d.px) })
}

/// `WM_W12_ICON`: put queued icons where they belong and draw again (zero raw pointers in `LPARAM`).
pub fn icon_done(_lp: LPARAM) {
    for done in ICON_DONE_QUEUE.drain() {
        let whose = done.whose.clone();
        let px = done.px;
        let src = to_source(done);
        match whose {
            Whose::Start(id, round) => {
                crate::features::start::start_icon_arrived(&id, round, src);
            }
            Whose::Switch(key) => crate::features::switcher::icons_blur::sw_icon_done(&key, src),
            Whose::App(aumid, launch, name, gen) => {
                if !should_accept_app_icon(gen, app_icon_gen(), px, src_px()) {
                    continue;
                }
                let Some(src) = src else { continue }; // the old picture is better than none
                for a in APPS.borrow_mut().iter_mut().filter(|a| a.aumid == aumid && a.launch == launch && a.name == name) {
                    icon_free(&mut a.icon);
                    a.icon.src = Some(src.clone());
                }
                crate::features::dock::pills::invalidate_pills(true, false);
            }
        }
    }
}

/// Full-shell implementation of `programs::reload_icons` (called through `hooks::reload_icons`).
pub fn reload_icons_full() {
    KNOWN_APPS.borrow_mut().clear();
    let gen = bump_app_icon_gen();
    let px = src_px();
    let entries: Vec<(usize, String, String, String, String, String, Option<HWND>, bool)> = APPS
        .borrow()
        .iter()
        .enumerate()
        .map(|(i, a)| {
            (
                i,
                a.icon_name.clone(),
                a.aumid.clone(),
                a.launch.clone(),
                a.exe.clone(),
                a.name.clone(),
                a.wins.first().copied(),
                a.icon.src.is_some(),
            )
        })
        .collect();
    for (idx, icon_name, aumid, launch, exe, title, first_win, has_src) in entries {
        if icon_name.is_empty() && aumid.is_empty() && launch.is_empty() {
            if let Some(hw) = first_win {
                if let Some(src) = window_icon_src(hw, px) {
                    if let Some(a) = APPS.borrow_mut().get_mut(idx) {
                        icon_free(&mut a.icon);
                        a.icon.src = Some(src);
                    }
                }
            }
            continue;
        }
        if !has_src {
            if let Some(hw) = first_win {
                if let Some(src) = window_icon_src(hw, px) {
                    if let Some(a) = APPS.borrow_mut().get_mut(idx) {
                        icon_free(&mut a.icon);
                        a.icon.src = Some(src);
                    }
                }
            }
        }
        let target = if !aumid.is_empty() {
            format!("shell:AppsFolder\\{aumid}")
        } else if !launch.is_empty() {
            launch.clone()
        } else {
            icon_name.clone()
        };
        let own = if icon_name.is_empty() { target.clone() } else { icon_name };
        let pack_keys: Vec<String> = [aumid.clone(), exe.clone(), own.clone()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        // The path of a pinned Windows app is that of ours (`resolve_entry`). Asked by its id alone, the icon follows the
        // choice between ours and the one of Windows.
        let exe = if aumid.is_empty() { exe } else { String::new() };
        ask(
            Whose::App(aumid, launch, title.clone(), gen),
            vec![Place::Pack(pack_keys), Place::Ours(target, exe, title), Place::Name(own)],
            px,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::should_accept_app_icon;

    #[test]
    fn rejects_stale_theme_switch_app_icons() {
        assert!(should_accept_app_icon(5, 5, 48, 48));
        assert!(!should_accept_app_icon(4, 5, 48, 48));
        assert!(!should_accept_app_icon(5, 5, 32, 48));
        assert!(!should_accept_app_icon(5, 5, 0, 0));
    }
}
