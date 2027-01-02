//! `aetherfiles.exe --menu-host`: the helper for the menu entries of other programs, used by the shell and by File
//! Explorer's own windows. It loads them, tells the shell
//! what they are called and runs the one that was chosen. When one of them crashes, only this process ends, and the shell
//! starts a new one with the next menu. The language of the two: `aether_shell_core::links::menu_link`.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::io::{BufRead, Write};
use std::mem::{size_of, zeroed};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use aether_core::log::log;
use aether_core::wide::{pcw, to_wide_z};
use aether_shell_core::links::menu_link as link;
use aether_shell_core::links::menu_link::{Ask, Entry, Picture, What};
use windows::core::{w, Interface, BOOL, PCSTR, PCWSTR, PSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{OleFlushClipboard, OleInitialize, OleUninitialize};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODA_DRAWENTIRE, ODS_NOACCEL, ODT_MENU};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_ASKED: u32 = WM_APP + 1;
const T_LOOK: usize = 1;
/// Without work the helper goes after this long. Until then the next menu opens faster.
const IDLE: Duration = Duration::from_secs(30);
/// The same while the shell still shows a menu.
const IDLE_OPEN: Duration = Duration::from_secs(600);
const CMIC_UNICODE: u32 = 0x4000;
const CMIC_POINT: u32 = 0x2000_0000;
const CMIC_CTRL: u32 = 0x4000_0000;
const CMIC_SHIFT: u32 = 0x1000_0000;

/// Lines from the shell, in their order.
static WAITING: Mutex<Vec<String>> = Mutex::new(Vec::new());
static SHELL_GONE: AtomicBool = AtomicBool::new(false);
/// How many still use this process, counted by Windows.
static REFS: AtomicI32 = AtomicI32::new(0);

/// The menu that was asked for last.
struct Open {
    cm: IContextMenu,
    menu: HMENU,
    /// Submenus by their number - 1, with their place in the menu they belong to.
    subs: RefCell<Vec<(HMENU, u32)>>,
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: made by CreatePopupMenu in `menu`; its submenus go with it.
        let _ = unsafe { DestroyMenu(self.menu) };
    }
}

thread_local! {
    static WND: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static OPEN: RefCell<Option<std::rc::Rc<Open>>> = const { RefCell::new(None) };
    static LAST: Cell<Option<Instant>> = const { Cell::new(None) };
    /// Commands that have not returned yet. While one shows a dialog, messages still arrive.
    static RUNNING: Cell<u32> = const { Cell::new(0) };
}

pub fn run() -> i32 {
    // SAFETY: called once at the start of the program's only UI thread.
    unsafe {
        // A crash of someone else's entry must not leave Windows' error window on the screen.
        let _ = windows::Win32::System::Diagnostics::Debug::SetErrorMode(
            windows::Win32::System::Diagnostics::Debug::SEM_FAILCRITICALERRORS
                | windows::Win32::System::Diagnostics::Debug::SEM_NOGPFAULTERRORBOX,
        );
        if OleInitialize(None).is_err() {
            return 1;
        }
    }
    let Some(h) = make_window() else { return 1 };
    WND.set(h);
    LAST.set(Some(Instant::now()));
    // Entries that go on working in the background count themselves here (deleting, compressing).
    let mut shared: Option<windows::core::IUnknown> = None;
    // SAFETY: the counter is static, and `shared` lives until the end of this function.
    let _ = unsafe { SHCreateThreadRef(REFS.as_ptr(), &mut shared) };
    if let Some(s) = &shared {
        // SAFETY: as above.
        unsafe {
            let _ = SHSetThreadRef(s);
            SHSetInstanceExplorer(s);
        }
    }
    let own_refs = REFS.load(Ordering::Acquire);
    let to = h.0 as isize;
    std::thread::spawn(move || listen(to));
    // SAFETY: an ordinary message loop with a timer on our own window.
    unsafe {
        let _ = SetTimer(Some(h), T_LOOK, 5000, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            if m.message == WM_TIMER && m.hwnd == h && m.wParam.0 == T_LOOK {
                let busy = REFS.load(Ordering::Acquire) > own_refs || RUNNING.get() > 0 || has_window();
                let most = if OPEN.with(|o| o.borrow().is_some()) { IDLE_OPEN } else { IDLE };
                let idle = LAST.get().is_none_or(|t| t.elapsed() >= most);
                if !busy && (idle || SHELL_GONE.load(Ordering::Acquire)) {
                    break;
                }
                continue;
            }
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        OPEN.with(|o| o.borrow_mut().take());
        // Copied files stay on the clipboard without this process.
        let _ = OleFlushClipboard();
        SHSetInstanceExplorer(None::<&windows::core::IUnknown>);
        let _ = SHSetThreadRef(None::<&windows::core::IUnknown>);
        drop(shared);
        OleUninitialize();
    }
    0
}

fn listen(to: isize) {
    let wake = || {
        // SAFETY: a message without pointers; a window that is gone only makes it fail.
        let _ = unsafe { PostMessageW(Some(HWND(to as *mut c_void)), WM_ASKED, WPARAM(0), LPARAM(0)) };
    };
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        WAITING.lock().unwrap_or_else(|e| e.into_inner()).push(line);
        wake();
    }
    SHELL_GONE.store(true, Ordering::Release);
}

fn make_window() -> Option<HWND> {
    let class = w!("AetherRSMenuHost");
    // SAFETY: a plain window of our own that is never shown; the class name is static.
    unsafe {
        let inst: HINSTANCE = GetModuleHandleW(None).ok()?.into();
        let wc = WNDCLASSW { lpfnWndProc: Some(wnd_proc), hInstance: inst, lpszClassName: class, ..Default::default() };
        RegisterClassW(&wc);
        CreateWindowExW(WS_EX_TOOLWINDOW, class, PCWSTR::null(), WS_POPUP, 0, 0, 0, 0, None, None, Some(inst), None).ok()
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    crate::files::win::guard_wndproc(
        "menu_host::wnd_proc",
        || unsafe { wnd_proc_inner(h, m, wp, lp) },
        || unsafe { DefWindowProcW(h, m, wp, lp) },
    )
}

unsafe fn wnd_proc_inner(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_ASKED {
        loop {
            // The lock ends before the work: a command may run for minutes.
            let next = {
                let mut w = WAITING.lock().unwrap_or_else(|e| e.into_inner());
                (!w.is_empty()).then(|| w.remove(0))
            };
            let Some(line) = next else { break };
            answer(&line);
        }
        return LRESULT(0);
    }
    // SAFETY: the unchanged parameters of this message.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

/// Does this process show anything, such as the properties of a file?
fn has_window() -> bool {
    unsafe extern "system" fn look(h: HWND, found: LPARAM) -> BOOL {
        let mut pid = 0;
        // SAFETY: `found` is the local of `has_window`, which waits for this call.
        unsafe {
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid == GetCurrentProcessId() && IsWindowVisible(h).as_bool() {
                *(found.0 as *mut bool) = true;
                return BOOL(0);
            }
        }
        BOOL(1)
    }
    let mut found = false;
    // SAFETY: see `look`.
    let _ = unsafe { EnumWindows(Some(look), LPARAM(&mut found as *mut bool as isize)) };
    found
}

fn answer(line: &str) {
    LAST.set(Some(Instant::now()));
    let Some((n, ask)) = link::read_ask(line) else { return log("menu helper: a question was not understood") };
    match ask {
        Ask::Menu { what, flags } => {
            OPEN.with(|o| o.borrow_mut().take());
            let made = menu(&what, flags);
            let list = made.as_ref().map(|o| entries(o, o.menu));
            say(&link::answer_line(n, list.as_deref()));
            OPEN.with(|o| *o.borrow_mut() = made.map(std::rc::Rc::new));
        }
        Ask::Close => drop(OPEN.with(|o| o.borrow_mut().take())),
        Ask::Sub(k) => {
            let list = OPEN.with(|o| o.borrow().clone()).and_then(|o| submenu(&o, k));
            say(&link::answer_line(n, list.as_deref()));
        }
        Ask::Run { id, x, y, keys } => {
            let open = OPEN.with(|o| o.borrow().clone());
            if let Some(o) = open.filter(|_| (link::FIRST..=link::LAST).contains(&id)) {
                let verb = verb_of(&o.cm, id);
                invoke(&o.cm, Name::Number(id - link::FIRST), Some(POINT { x, y }), keys);
                keep_clipboard(&verb);
            }
        }
        Ask::Verb { what, verb, keys } => {
            let Some(o) = menu(&what, if verb.is_empty() { CMF_DEFAULTONLY } else { CMF_NORMAL }) else { return };
            if verb.is_empty() {
                // SAFETY: a menu of our own.
                let id = unsafe { GetMenuDefaultItem(o.menu, 0, GET_MENU_DEFAULT_ITEM_FLAGS(0)) };
                if (link::FIRST..=link::LAST).contains(&id) {
                    invoke(&o.cm, Name::Number(id - link::FIRST), None, keys);
                }
            } else {
                invoke(&o.cm, Name::Text(&verb), None, keys);
                keep_clipboard(&verb);
            }
        }
    }
    LAST.set(Some(Instant::now()));
}

fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(line.as_bytes()).and_then(|()| out.write_all(b"\n")).and_then(|()| out.flush());
}

/// What was copied has to outlive this process.
fn keep_clipboard(verb: &str) {
    if matches!(verb, "copy" | "cut") {
        // SAFETY: OLE runs on this thread.
        let _ = unsafe { OleFlushClipboard() };
    }
}

// ---------------------------------------------------------------- the menu

fn menu(what: &What, flags: u32) -> Option<Open> {
    let cm = context_menu(what)?;
    // SAFETY: a new menu, given to one handler with ids of its own.
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let open = Open { cm, menu, subs: RefCell::new(Vec::new()) };
        if open.cm.QueryContextMenu(menu, 0, link::FIRST, link::LAST, flags).is_err() {
            log("menu helper: Windows gave no menu");
            return None;
        }
        Some(open)
    }
}

fn context_menu(what: &What) -> Option<IContextMenu> {
    let h = WND.get();
    match what {
        What::Items(items) => {
            let copies = checked(items)?;
            let ptrs: Vec<*const ITEMIDLIST> = copies.iter().map(|c| c.as_ptr().cast()).collect();
            // SAFETY: the id lists were checked above and live during the call.
            unsafe { SHGetDesktopFolder().ok()?.GetUIObjectOf::<IContextMenu>(h, &ptrs, None).ok() }
        }
        What::Things(items) => {
            let copies = checked(items)?;
            let ptrs: Vec<*const ITEMIDLIST> = copies.iter().map(|c| c.as_ptr().cast()).collect();
            // SAFETY: as above.
            unsafe { SHCreateShellItemArrayFromIDLists(&ptrs).ok()?.BindToHandler::<_, IContextMenu>(None, &BHID_SFUIObject).ok() }
        }
        What::Inside(folder) => {
            let copy = checked(std::slice::from_ref(folder))?;
            // SAFETY: as above.
            unsafe { SHBindToObject::<_, _, IShellFolder>(None, copy[0].as_ptr().cast(), None).ok()?.CreateViewObject::<IContextMenu>(h).ok() }
        }
        What::Name(name) => {
            let wide = to_wide_z(name);
            let mut pidl = std::ptr::null_mut();
            // SAFETY: the name ends with a zero; the id list is freed in `of_absolute`.
            unsafe { SHParseDisplayName(pcw(&wide), None, &mut pidl, 0, None) }.ok()?;
            of_absolute(pidl, h)
        }
        // SAFETY: the id list is freed in `of_absolute`.
        What::Desktop => of_absolute(unsafe { SHGetKnownFolderIDList(&FOLDERID_Desktop, 0, None) }.ok()?, h),
    }
}

/// Id lists as Windows may read them: made of u32s, because it reads them aligned. `None` when one is damaged.
fn checked(items: &[Vec<u8>]) -> Option<Vec<Vec<u32>>> {
    // An id list ends with two zeros.
    let whole = |b: &Vec<u8>| b.len() >= 2 && b.ends_with(&[0, 0]) && ends_where_it_says(b);
    let copy = |b: &Vec<u8>| b.chunks(4).map(|c| c.iter().rev().fold(0u32, |n, x| (n << 8) | u32::from(*x))).collect();
    items.iter().all(whole).then(|| items.iter().map(copy).collect())
}

/// Do the lengths in an id list lead exactly to its end?
fn ends_where_it_says(b: &[u8]) -> bool {
    let mut at = 0;
    while let Some(len) = b.get(at..at + 2).map(|l| usize::from(u16::from_le_bytes([l[0], l[1]]))) {
        if len == 0 {
            return at + 2 == b.len();
        }
        if len < 2 {
            return false;
        }
        at += len;
    }
    false
}

fn of_absolute(pidl: *mut ITEMIDLIST, h: HWND) -> Option<IContextMenu> {
    if pidl.is_null() {
        return None;
    }
    let mut child: *mut ITEMIDLIST = std::ptr::null_mut();
    // SAFETY: `child` points into `pidl`, which is freed after its last use.
    unsafe {
        let cm = SHBindToParent::<IShellFolder>(pidl, Some(&mut child))
            .ok()
            .and_then(|f| f.GetUIObjectOf::<IContextMenu>(h, &[child as *const ITEMIDLIST], None).ok());
        CoTaskMemFree(Some(pidl as *const c_void));
        cm
    }
}

fn submenu(o: &Open, k: u32) -> Option<Vec<Entry>> {
    let (m, place) = *o.subs.borrow().get(k.checked_sub(1)? as usize)?;
    // Most programs fill a submenu only now.
    pass_on(&o.cm, WM_INITMENUPOPUP, WPARAM(m.0 as usize), LPARAM(place as isize));
    Some(entries(o, m))
}

/// A menu message for the program that made the entries.
fn pass_on(cm: &IContextMenu, m: u32, wp: WPARAM, lp: LPARAM) -> bool {
    // SAFETY: what `lp` points to lives in the caller until this returns.
    unsafe {
        if let Ok(cm3) = cm.cast::<IContextMenu3>() {
            let mut r = LRESULT(0);
            return cm3.HandleMenuMsg2(m, wp, lp, Some(&mut r)).is_ok();
        }
        cm.cast::<IContextMenu2>().is_ok_and(|cm2| cm2.HandleMenuMsg(m, wp, lp).is_ok())
    }
}

fn entries(o: &Open, m: HMENU) -> Vec<Entry> {
    // SAFETY: a menu that belongs to `o`.
    let n = unsafe { GetMenuItemCount(Some(m)) }.clamp(0, link::ENTRIES_MAX as i32) as u32;
    let mut v: Vec<Entry> = (0..n).filter_map(|i| entry(o, m, i)).collect();
    link::tidy_lines(&mut v);
    v
}

fn entry(o: &Open, m: HMENU, i: u32) -> Option<Entry> {
    let mut text = [0u16; 512];
    let mut mi = MENUITEMINFOW {
        cbSize: size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_SUBMENU | MIIM_BITMAP | MIIM_DATA | MIIM_STRING,
        dwTypeData: windows::core::PWSTR(text.as_mut_ptr()),
        cch: text.len() as u32,
        ..Default::default()
    };
    // SAFETY: the buffer and its length belong together.
    unsafe { GetMenuItemInfoW(m, i, true, &mut mi) }.ok()?;
    if mi.fType.0 & MFT_SEPARATOR.0 != 0 {
        return Some(Entry { flags: link::LINE, ..Default::default() });
    }
    let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
    let text = String::from_utf16_lossy(&text[..end]);
    if text.trim().is_empty() {
        return None; // an entry that only its program can draw
    }
    let mut flags = 0;
    for (state, flag) in [(MFS_GRAYED, link::GRAYED), (MFS_CHECKED, link::CHECKED), (MFS_DEFAULT, link::DEFAULT)] {
        if mi.fState.0 & state.0 != 0 {
            flags |= flag;
        }
    }
    let sub = if mi.hSubMenu.is_invalid() {
        0
    } else {
        let mut subs = o.subs.borrow_mut();
        let known = subs.iter().position(|s| s.0 == mi.hSubMenu);
        known.unwrap_or_else(|| {
            subs.push((mi.hSubMenu, i));
            subs.len() - 1
        }) as u32
            + 1
    };
    let ours = sub == 0 && (link::FIRST..=link::LAST).contains(&mi.wID);
    let verb = if ours { verb_of(&o.cm, mi.wID) } else { String::new() };
    Some(Entry { id: if ours { mi.wID } else { 0 }, text, verb, flags, sub, pic: picture(&o.cm, &mi) })
}

fn verb_of(cm: &IContextMenu, id: u32) -> String {
    let mut buf = [0u16; 128];
    let at = PSTR(buf.as_mut_ptr().cast());
    // SAFETY: with GCS_VERBW the buffer takes 128 wide characters.
    if unsafe { cm.GetCommandString((id - link::FIRST) as usize, GCS_VERBW, None, at, buf.len() as u32) }.is_err() {
        return String::new();
    }
    let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n]).to_ascii_lowercase()
}

// ---------------------------------------------------------------- pictures

/// A picture made for drawing into, with its pixels.
struct Sheet {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut c_void,
    w: i32,
    h: i32,
}

impl Sheet {
    fn new(w: i32, h: i32) -> Option<Self> {
        // SAFETY: a memory picture of our own; everything is given back in `drop`.
        unsafe {
            let bi = BITMAPINFO { bmiHeader: header(w, h), ..zeroed() };
            let mut bits = std::ptr::null_mut();
            let dc = CreateCompatibleDC(None);
            match CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bmp) if !bits.is_null() => Some(Self { dc, bmp, old: SelectObject(dc, bmp.into()), bits, w, h }),
                _ => {
                    let _ = DeleteDC(dc);
                    None
                }
            }
        }
    }

    fn read(&self) -> Vec<u8> {
        // SAFETY: a 32-bit picture of exactly this size that lives as long as `self`.
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.bits.cast::<u8>(), (self.w * self.h * 4) as usize).to_vec()
        }
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        // SAFETY: made in `new`.
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

fn header(w: i32, h: i32) -> BITMAPINFOHEADER {
    BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        biHeight: -h, // rows from the top
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    }
}

fn picture(cm: &IContextMenu, mi: &MENUITEMINFOW) -> Option<Picture> {
    let id = mi.hbmpItem.0 as isize;
    let (w, h, mut bgra) = match id {
        // HBMMENU_CALLBACK: the program draws it itself.
        -1 => drawn_by_program(cm, mi)?,
        // The other small numbers stand for Windows' own arrows and crosses.
        0..=11 => return None,
        _ => {
            let mut b = BITMAP::default();
            // SAFETY: asks for the size of a picture that belongs to the menu.
            let got = unsafe { GetObjectW(mi.hbmpItem.into(), size_of::<BITMAP>() as i32, Some((&raw mut b).cast())) };
            if got == 0 || !(1..=64).contains(&b.bmWidth) || !(1..=64).contains(&b.bmHeight) {
                return None;
            }
            let mut px = vec![0u8; (b.bmWidth * b.bmHeight * 4) as usize];
            // SAFETY: the buffer holds exactly this many 32-bit pixels.
            let rows = unsafe {
                let mut bi = BITMAPINFO { bmiHeader: header(b.bmWidth, b.bmHeight), ..zeroed() };
                let dc = GetDC(None);
                let n = GetDIBits(dc, mi.hbmpItem, 0, b.bmHeight as u32, Some(px.as_mut_ptr().cast()), &mut bi, DIB_RGB_COLORS);
                ReleaseDC(None, dc);
                n
            };
            if rows == 0 {
                return None;
            }
            (b.bmWidth, b.bmHeight, px)
        }
    };
    if bgra.chunks_exact(4).all(|p| p[3] == 0) {
        if bgra.iter().all(|b| *b == 0) {
            return None; // nothing was drawn
        }
        // An old picture without opacity.
        bgra.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    }
    Some(Picture { w: w as u32, h: h as u32, bgra })
}

fn drawn_by_program(cm: &IContextMenu, mi: &MENUITEMINFOW) -> Option<(i32, i32, Vec<u8>)> {
    let mut size = MEASUREITEMSTRUCT { CtlType: ODT_MENU, itemID: mi.wID, itemData: mi.dwItemData, ..Default::default() };
    if !pass_on(cm, WM_MEASUREITEM, WPARAM(0), LPARAM(&raw mut size as isize)) {
        return None;
    }
    // Some give the size of the whole entry.
    let side = |v: u32| (v as i32).clamp(16, 32);
    let (w, h) = (side(size.itemWidth), side(size.itemHeight));
    let s = Sheet::new(w, h)?;
    let mut d = DRAWITEMSTRUCT {
        CtlType: ODT_MENU,
        itemID: mi.wID,
        itemAction: ODA_DRAWENTIRE,
        itemState: ODS_NOACCEL,
        hDC: s.dc,
        rcItem: RECT { left: 0, top: 0, right: w, bottom: h },
        itemData: mi.dwItemData,
        ..Default::default()
    };
    pass_on(cm, WM_DRAWITEM, WPARAM(0), LPARAM(&raw mut d as isize)).then(|| (w, h, s.read()))
}

// ---------------------------------------------------------------- running a command

enum Name<'a> {
    Number(u32),
    Text(&'a str),
}

fn invoke(cm: &IContextMenu, what: Name, at: Option<POINT>, keys: u32) {
    let h = WND.get();
    // The shell has given its place in front to this process: what the command shows, and Windows' question for
    // permission, appear above the other windows.
    // SAFETY: our own window.
    unsafe {
        let p = at.unwrap_or_default();
        let _ = SetWindowPos(h, None, p.x, p.y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        let _ = SetForegroundWindow(h);
    }
    let (narrow, wide): (Vec<u8>, Vec<u16>) = match &what {
        Name::Text(t) => (t.bytes().chain([0]).collect(), to_wide_z(t)),
        Name::Number(_) => (Vec::new(), Vec::new()),
    };
    let (verb, verb_w) = match what {
        // Windows takes a small number in place of the pointer.
        Name::Number(n) => (PCSTR(n as usize as *const u8), PCWSTR(n as usize as *const u16)),
        Name::Text(_) => (PCSTR(narrow.as_ptr()), pcw(&wide)),
    };
    let mut mask = CMIC_UNICODE;
    for (on, bit) in [(keys & link::SHIFT != 0, CMIC_SHIFT), (keys & link::CTRL != 0, CMIC_CTRL), (at.is_some(), CMIC_POINT)] {
        if on {
            mask |= bit;
        }
    }
    let ici = CMINVOKECOMMANDINFOEX {
        cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32,
        fMask: mask,
        hwnd: h,
        lpVerb: verb,
        lpVerbW: verb_w,
        nShow: SW_SHOWNORMAL.0,
        ptInvoke: at.unwrap_or_default(),
        ..Default::default()
    };
    RUNNING.set(RUNNING.get() + 1);
    // SAFETY: the longer structure begins like the short one, and cbSize says which it is. The texts live until here.
    let r = unsafe { cm.InvokeCommand((&raw const ici).cast::<CMINVOKECOMMANDINFO>()) };
    RUNNING.set(RUNNING.get() - 1);
    // Cancelled by the person: nothing to say.
    if let Err(e) = r.map_err(|e| e.code().0 as u32).or_else(|c| if matches!(c, 0x8007_04C7 | 0x8027_0000) { Ok(()) } else { Err(c) }) {
        log(&format!("menu helper: a command failed, 0x{e:08X}"));
    }
}

#[cfg(test)]
mod tests {
    use super::ends_where_it_says;

    #[test]
    fn id_lists_are_checked() {
        assert!(ends_where_it_says(&[0, 0]));
        assert!(ends_where_it_says(&[4, 0, 9, 9, 3, 0, 1, 0, 0]));
        assert!(!ends_where_it_says(&[4, 0, 9, 9]));
        assert!(!ends_where_it_says(&[200, 0, 9, 9, 0, 0]));
        assert!(!ends_where_it_says(&[1, 0, 0, 0]));
        assert!(!ends_where_it_says(&[0, 0, 0, 0]));
    }
}
