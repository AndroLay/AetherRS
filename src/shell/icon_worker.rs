//! Icons are read on a thread of their own. Windows needs 20 to 300 ms for one, and while Start opens there are dozens:
//! drawn on the thread of the taskbar, everything stood still. The pixels come back as a message and are only turned
//! into a picture there. The thread ends after a few quiet seconds.

use super::prelude::*;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{DeleteObject, HGDIOBJ};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, IBindCtx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{IShellItem, IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, PostMessageW, PrivateExtractIconsW, HICON};
use windows::core::Interface;

/// Whose icon it is. Names instead of places: the lists can change while the icon is on its way.
#[derive(Clone, PartialEq, Eq)]
pub enum Whose {
    /// An entry of the list of all programs (its id), and the round it was asked in.
    Start(String, u32),
    /// A card of Alt+Tab (its key there).
    Switch(String),
    /// An app on the taskbar: aumid, command, name.
    App(String, String, String),
}

/// Where to look, in this order. A program file is asked for its own icon first.
pub enum Place {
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
    let started = std::thread::Builder::new().name("icons".into()).spawn(move || {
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
    if started.is_ok() && tx.send(job).is_ok() {
        *line = Some(tx);
    }
}

fn work(job: Job) -> Done {
    let found = job.from.iter().find_map(|f| match f {
        Place::Ours(target, exe, name) => {
            crate::apps::icon_exe_for_entry(target, exe, Some(name)).and_then(|p| from_exe(&p.to_string_lossy(), job.px))
        }
        Place::Exe(p) => from_exe(p, job.px),
        Place::Name(n) => {
            let exe = n.len() >= 4 && n.is_char_boundary(n.len() - 4) && n[n.len() - 4..].eq_ignore_ascii_case(".exe");
            exe.then(|| from_exe(n, job.px)).flatten().or_else(|| from_name(n, job.px))
        }
    });
    Done { whose: job.whose, px: job.px, found }
}

fn deliver(hwnd: isize, done: Done) {
    let p = Box::into_raw(Box::new(done));
    // SAFETY: the receiver takes the box back; when nobody gets the message it is freed here.
    unsafe {
        if PostMessageW(Some(HWND(hwnd as *mut _)), WM_W12_ICON, WPARAM(0), LPARAM(p as isize)).is_err() {
            let _ = to_source(*Box::from_raw(p));
        }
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
    match d.found? {
        Found::Icon(h) => {
            let h = HICON(h as *mut _);
            let out = icon_from_hicon(h, d.px);
            // SAFETY: made by `from_exe` for us.
            let _ = unsafe { DestroyIcon(h) };
            out
        }
        Found::Pixels(w, h, px) => wic_from_pixels(w, h, &px),
    }
}

/// `WM_W12_ICON`: put the icon where it belongs and draw that again.
pub fn icon_done(lp: LPARAM) {
    if lp.0 == 0 {
        return;
    }
    // SAFETY: made by `deliver`, and every message is handled once.
    let done = unsafe { *Box::from_raw(lp.0 as *mut Done) };
    let whose = done.whose.clone();
    let src = to_source(done);
    match whose {
        Whose::Start(id, round) => {
            super::start::start_icon_arrived(&id, round, src);
        }
        Whose::Switch(key) => super::overlay::sw_icon_done(&key, src),
        Whose::App(aumid, launch, name) => {
            let Some(src) = src else { return }; // the old picture is better than none
            for a in APPS.borrow_mut().iter_mut().filter(|a| a.aumid == aumid && a.launch == launch && a.name == name) {
                icon_free(&mut a.icon);
                a.icon.src = Some(src.clone());
            }
            invalidate_pills(true, false);
        }
    }
}
