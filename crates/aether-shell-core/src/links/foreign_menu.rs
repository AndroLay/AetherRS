//! Right-click menus with the entries of other programs, for the shell and for File Explorer. The entries live in a helper
//! (`aetherfiles.exe --menu-host`), and the caller shows a menu of its own with their texts and pictures. When an entry
//! crashes, the helper ends and the desktop or the window stays (docs/decisions/0002). The helper starts with the first menu and goes when nothing happens for a while.

use std::ffi::c_void;
use std::io::{BufRead, BufReader, Write};
use aether_core::start::{Child, Command, Stdio};
use aether_core::line;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::log::log;
use crate::links::menu_link as link;
use crate::links::menu_link::{Ask, Entry, Picture, What};
use crate::wide::{pcw, to_wide_z};

type Answer = (u64, Option<Vec<Entry>>);

struct Helper {
    child: Child,
    to: line::Sender<String>,
    from: line::Receiver<Answer>,
}

impl Drop for Helper {
    fn drop(&mut self) {
        // One that is still busy, for example with a file it copies, ends by itself: it notices that nobody asks any more.
        let _ = self.child.try_wait();
    }
}

thread_local! {
    static HELPER: RefCell<Option<Helper>> = const { RefCell::new(None) };
    static COUNT: Cell<u64> = const { Cell::new(0) };
    /// The menu that was asked for last.
    static NEWEST: Cell<u64> = const { Cell::new(0) };
    /// Submenus that are still empty, with their number at the helper.
    static UNFILLED: RefCell<Vec<(HMENU, u32)>> = const { RefCell::new(Vec::new()) };
    static PICTURES: RefCell<Vec<HBITMAP>> = const { RefCell::new(Vec::new()) };
}

/// How long a submenu may take. Nothing else moves meanwhile.
const SUB_WAIT: Duration = Duration::from_secs(3);

// ---------------------------------------------------------------- the helper

fn start() -> std::io::Result<Helper> {
    let exe = std::env::current_exe()?.with_file_name("aetherfiles.exe");
    let mut child = Command::new(exe).arg("--menu-host").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let (Some(mut pipe), Some(out)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(std::io::ErrorKind::BrokenPipe.into());
    };
    let (to, lines) = line::channel::<String>();
    let (tell, from) = line::channel::<Answer>();
    // A helper that hangs doesn't read. Only this thread waits for it then.
    std::thread::Builder::new().name("menu-to".into()).stack_size(64 * 1024).spawn(move || {
        for line in lines {
            if pipe.write_all(line.as_bytes()).and_then(|()| pipe.write_all(b"\n")).and_then(|()| pipe.flush()).is_err() {
                break;
            }
        }
    })?;
    std::thread::Builder::new().name("menu-from".into()).spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if link::read_answer(&line).is_some_and(|a| tell.send(a).is_err()) {
                break;
            }
        }
    })?;
    Ok(Helper { child, to, from })
}

/// Gives the number of the question, and whether the helper was started for it.
fn send(ask: &Ask) -> Option<(u64, bool)> {
    let n = COUNT.get() + 1;
    COUNT.set(n);
    let mut helper = HELPER.take();
    if helper.as_mut().is_some_and(|h| !matches!(h.child.try_wait(), Ok(None))) {
        helper = None;
    }
    let fresh = helper.is_none();
    if fresh {
        match start() {
            Ok(new) => helper = Some(new),
            Err(e) => {
                log(&format!("menu: the helper did not start: {e}"));
                return None;
            }
        }
    }
    let h = helper?;
    // The shell is in front because of the click. What the entry shows shall come to the front as well.
    // SAFETY: gives the permission to one process of our own.
    let _ = unsafe { AllowSetForegroundWindow(h.child.id()) };
    let sent = h.to.send(link::ask_line(n, ask)).is_ok();
    HELPER.set(Some(h));
    sent.then_some((n, fresh))
}

enum Got {
    Answer(Option<Vec<Entry>>),
    Gone,
    Late,
    /// While it waited, somebody right-clicked something else.
    Replaced,
}

/// Waits for the answer to question `n`. With `live` the taskbar goes on moving meanwhile.
fn wait(n: u64, most: Duration, live: bool) -> Got {
    let from = Instant::now();
    loop {
        if live && NEWEST.get() != n {
            return Got::Replaced;
        }
        let next = HELPER.with_borrow(|h| h.as_ref().map(|h| h.from.recv_timeout(Duration::from_millis(if live { 0 } else { 20 }))));
        match next {
            Some(Ok((k, list))) if k == n => return Got::Answer(list),
            Some(Ok(_)) => continue, // the answer to a question nobody waits for any more
            Some(Err(mpsc::RecvTimeoutError::Timeout)) => {}
            Some(Err(mpsc::RecvTimeoutError::Disconnected)) | None => return Got::Gone,
        }
        if from.elapsed() >= most {
            return Got::Late;
        }
        if live && !pump() {
            return Got::Gone;
        }
    }
}

/// Handles the messages that are there, then waits a moment. False: the shell is ending.
fn pump() -> bool {
    // SAFETY: an ordinary message loop on the UI thread.
    unsafe {
        let mut m = std::mem::zeroed::<windows::Win32::UI::WindowsAndMessaging::MSG>();
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            if m.message == WM_QUIT {
                PostQuitMessage(m.wParam.0 as i32);
                return false;
            }
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        MsgWaitForMultipleObjectsEx(None, 10, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
    }
    true
}

/// Ends a helper that doesn't answer; the next menu gets a new one.
fn give_up(why: &str) {
    log(&format!("menu: {why}"));
    if let Some(mut h) = HELPER.take() {
        let _ = h.child.kill();
    }
}

// ---------------------------------------------------------------- menus

/// A menu that was asked for and may not be there yet.
pub struct Asked {
    question: Option<(u64, bool)>,
    ask: Ask,
}

/// `flags` are Windows' `CMF_*`.
pub fn ask(what: What, flags: u32) -> Asked {
    let ask = Ask::Menu { what, flags };
    Asked { question: send_menu(&ask), ask }
}

fn send_menu(ask: &Ask) -> Option<(u64, bool)> {
    let sent = send(ask);
    if let Some((n, _)) = sent {
        NEWEST.set(n);
    }
    sent
}

/// Why there is no menu.
pub enum NoMenu {
    Failed,
    /// Another menu was asked for meanwhile, so nothing should be shown for this one.
    Replaced,
}

/// Until this goes, the helper keeps the menu, and its entries can be run.
pub struct Session(());

impl Drop for Session {
    fn drop(&mut self) {
        UNFILLED.with_borrow_mut(Vec::clear);
        for b in PICTURES.take() {
            // SAFETY: made in `bitmap`; the menu that showed it is gone.
            let _ = unsafe { DeleteObject(b.into()) };
        }
        let _ = HELPER.with_borrow(|h| h.as_ref().map(|h| h.to.send(link::ask_line(0, &Ask::Close))));
    }
}

impl Asked {
    pub fn wait(self, most: Duration) -> Result<(Session, Vec<Entry>), NoMenu> {
        let (n, fresh) = self.question.ok_or(NoMenu::Failed)?;
        let mut got = wait(n, most, true);
        if matches!(got, Got::Gone) && !fresh {
            // It had just ended because nothing was asked for a while.
            HELPER.take();
            got = wait(send_menu(&self.ask).ok_or(NoMenu::Failed)?.0, most, true);
        }
        match got {
            Got::Answer(list) => list.map(|l| (Session(()), l)).ok_or(NoMenu::Failed),
            Got::Replaced => Err(NoMenu::Replaced),
            Got::Gone => {
                give_up("the helper ended while it read the entries of other programs");
                Err(NoMenu::Failed)
            }
            Got::Late => {
                give_up("the entries of other programs took too long");
                Err(NoMenu::Failed)
            }
        }
    }
}

/// Adds the entries at the end of `m`.
pub fn fill(m: HMENU, entries: &[Entry]) {
    for e in entries {
        let mut text = to_wide_z(&e.text);
        let mut mi = MENUITEMINFOW { cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_FTYPE, ..Default::default() };
        if e.is_line() {
            mi.fType = MFT_SEPARATOR;
        } else {
            mi.fMask |= MIIM_STRING | MIIM_ID | MIIM_STATE;
            mi.dwTypeData = windows::core::PWSTR(text.as_mut_ptr());
            mi.wID = e.id;
            for (flag, state) in [(link::GRAYED, MFS_GRAYED), (link::CHECKED, MFS_CHECKED), (link::DEFAULT, MFS_DEFAULT)] {
                if e.flags & flag != 0 {
                    mi.fState = MENU_ITEM_STATE(mi.fState.0 | state.0);
                }
            }
            if let Some(b) = e.pic.as_ref().and_then(bitmap) {
                mi.fMask |= MIIM_BITMAP;
                mi.hbmpItem = b;
            }
            if e.sub != 0 {
                // SAFETY: a new menu; from here on it belongs to `m`.
                let Ok(sub) = (unsafe { CreatePopupMenu() }) else { continue };
                note(sub, "Loading\u{2026}");
                UNFILLED.with_borrow_mut(|u| u.push((sub, e.sub)));
                mi.fMask |= MIIM_SUBMENU;
                mi.hSubMenu = sub;
            }
        }
        // SAFETY: the text lives during the call. Windows copies it.
        let _ = unsafe { InsertMenuItemW(m, u32::MAX, true, &mi) };
    }
}

fn note(m: HMENU, text: &str) {
    let t = to_wide_z(&crate::lang::tr(text));
    // SAFETY: the text lives during the call.
    let _ = unsafe { InsertMenuW(m, u32::MAX, MF_BYPOSITION | MF_STRING | MF_GRAYED, 0, pcw(&t)) };
}

fn bitmap(p: &Picture) -> Option<HBITMAP> {
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: p.w as i32,
            biHeight: -(p.h as i32),
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    // SAFETY: Windows makes room for w x h pixels of 4 bytes, and `read_answer` checked that there are as many.
    let b = unsafe {
        let b = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() || p.bgra.len() != (p.w * p.h * 4) as usize {
            let _ = DeleteObject(b.into());
            return None;
        }
        std::ptr::copy_nonoverlapping(p.bgra.as_ptr(), bits.cast::<u8>(), p.bgra.len());
        b
    };
    PICTURES.with_borrow_mut(|v| v.push(b));
    Some(b)
}

/// For the window that a menu belongs to: a submenu is about to open. True = it was one of ours.
pub fn on_message(m: u32, wp: WPARAM) -> bool {
    if m != WM_INITMENUPOPUP {
        return false;
    }
    let menu = HMENU(wp.0 as *mut c_void);
    let found = UNFILLED.with_borrow_mut(|u| {
        let i = u.iter().position(|s| s.0 == menu)?;
        Some(u.remove(i).1)
    });
    let Some(sub) = found else { return false };
    let list = send(&Ask::Sub(sub)).map(|(n, _)| wait(n, SUB_WAIT, false));
    // SAFETY: a menu made in `fill`; its only entry is the one that says it is loading.
    let _ = unsafe { DeleteMenu(menu, 0, MF_BYPOSITION) };
    match list {
        Some(Got::Answer(Some(l))) if !l.is_empty() => fill(menu, &l),
        Some(Got::Late) => {
            give_up("a submenu of another program took too long");
            note(menu, "Not available");
        }
        _ => note(menu, "Not available"),
    }
    true
}

fn keys() -> u32 {
    let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
    (if down(VK_SHIFT) { link::SHIFT } else { 0 }) | (if down(VK_CONTROL) { link::CTRL } else { 0 })
}

/// Runs an entry of the open menu.
pub fn run(id: u32, pt: POINT) {
    let _ = send(&Ask::Run { id, x: pt.x, y: pt.y, keys: keys() });
}

/// Runs a command by its name without a menu, for example "properties". Empty = what a double click does. False: the
/// helper could not be started.
pub fn verb(what: What, verb: &str) -> bool {
    send(&Ask::Verb { what, verb: verb.into(), keys: keys() }).is_some()
}
