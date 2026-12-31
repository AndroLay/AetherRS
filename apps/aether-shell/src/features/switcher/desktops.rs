//! Virtual desktops: which window is on which desktop, going to another one, their names.
//!
//! The windows of the other desktops are hidden (ShowWindowAsync SW_HIDE, which can't hang on a frozen program) and
//! shown again on return. Hidden windows are listed in vdesk-hidden.txt (hwnd + pid), so that they come back if the
//! shell stops suddenly (through the next shell, or aetherboot before it starts Explorer).

use std::ffi::c_void;
use aether_shell_rt::prefs::ini_write;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{DESK, DIR};
use aether_shell_rt::window_identity::{is_our_window, is_task_window};
use crate::features::windows_compat;
use crate::features::task_requests::{TK_DESK_GO, TK_DESK_NEW, TK_MSG, VD_MAX};
use crate::shell::widgets::DeskHit;
use crate::tasks_logic::{w12_vd_close_dest, w12_vd_index_after_close};
use crate::vdfile::w12_vd_parse_next;
use super::desktop_hud::vd_hud;
use super::state::{TKT_FOCUS, VD_WINS};
use super::window::tk_post;

/// One window on a virtual desktop: `d` = the desktop, `hid` = it is hidden now.
#[derive(Clone, Copy)]
pub struct VdWin {
    pub h: HWND,
    pub d: i32,
    pub hid: bool,
}

const VD_EMPTY: VdWin = VdWin { h: HWND(std::ptr::null_mut()), d: 0, hid: false };

/// The windows on virtual desktops; `VD_N` says how many are used.
static VD: SyncCell<RefCell<[VdWin; VD_WINS as usize]>> =
    SyncCell::new(RefCell::new([VD_EMPTY; VD_WINS as usize]));

static VD_N: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// How many desktops there are.
static VD_COUNT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(1));
/// The active desktop.
static VD_CUR: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

/// The mark of a window that is on every desktop. It is on the window itself, so it lasts as long as the window, also when
/// the shell starts again.
const EVERYWHERE: PCWSTR = w!("AetherRSAllDesktops");

pub fn vd_everywhere(h: HWND) -> bool {
    // SAFETY: a window that is gone has no mark.
    !unsafe { GetPropW(h, EVERYWHERE) }.0.is_null()
}

/// False: Windows refused, because the window belongs to an administrator.
pub fn vd_set_everywhere(h: HWND, on: bool) -> bool {
    // SAFETY: only a mark with our name; the window's program doesn't see it.
    unsafe {
        if on {
            return SetPropW(h, EVERYWHERE, Some(HANDLE(std::ptr::dangling_mut()))).is_ok();
        }
        let _ = RemovePropW(h, EVERYWHERE);
    }
    true
}

/// How many desktops there are.
pub fn vd_count() -> i32 {
    VD_COUNT.get()
}

/// The active desktop.
pub fn vd_current() -> i32 {
    VD_CUR.get()
}

/// The windows that can be shown on a desktop's card: desktop, window, its place, and what `app_of` says about it.
pub fn vd_snapshot(app_of: fn(HWND) -> i32) -> Vec<(i32, HWND, RECT, i32)> {
    let vd = VD.borrow();
    let n = VD_N.get().clamp(0, VD_WINS) as usize;
    let mut v = Vec::new();
    for i in 0..n {
        let e = vd[i];
        if !e.h.0.is_null() && unsafe { IsWindow(Some(e.h)) }.as_bool() && !unsafe { IsIconic(e.h) }.as_bool() {
            let mut wr = RECT::default();
            if unsafe { GetWindowRect(e.h, &mut wr) }.is_ok()
                && (wr.right - wr.left) >= 60
                && (wr.bottom - wr.top) >= 40
            {
                v.push((e.d, e.h, wr, app_of(e.h)));
            }
        }
    }
    v
}

/// Shows the hidden windows again and forgets all desktops.
pub fn vd_reset() {
    let n = VD_N.get().max(0) as usize;
    {
        let mut vd = VD.borrow_mut();
        for i in 0..n {
            if vd[i].hid {
                let _ = unsafe { ShowWindowAsync(vd[i].h, SW_SHOWNA) };
                vd[i].hid = false;
            }
        }
    }
    VD_N.set(0);
    VD_COUNT.set(1);
    VD_CUR.set(0);
    crate::features::wallpaper::desk_picture::went_to(0);
    vd_save(); // without hidden entries the file vdesk-hidden is deleted
}

/// The window that last had the focus on each desktop.
static VD_FOCUS: SyncCell<RefCell<[HWND; VD_MAX as usize]>> =
    SyncCell::new(RefCell::new([HWND(std::ptr::null_mut()); VD_MAX as usize]));

fn top_window() -> HWND {
    unsafe { GetTopWindow(None) }.unwrap_or_default()
}

fn next_window(w: HWND) -> HWND {
    unsafe { GetWindow(w, GW_HWNDNEXT) }.unwrap_or_default()
}

fn vd_find(h: HWND) -> i32 {
    let n = VD_N.get().clamp(0, VD_WINS) as usize;
    let vd = VD.borrow();
    for i in 0..n {
        if vd[i].h == h {
            return i as i32;
        }
    }
    -1
}

fn vd_add(h: HWND, d: i32, hid: bool) {
    let n = VD_N.get();
    if n >= VD_WINS {
        return;
    }
    VD.borrow_mut()[n as usize] = VdWin { h, d, hid };
    VD_N.set(n + 1);
}

fn vd_path() -> String {
    format!("{}\\vdesk-hidden.txt", DIR.borrow().as_str())
}

/// Writes the list of hidden windows (hwnd + pid). An empty list deletes the file.
pub fn vd_save() {
    let p = vd_path();
    let mut out = String::new();
    {
        let vd = VD.borrow();
        let n = VD_N.get().clamp(0, VD_WINS) as usize;
        for e in vd.iter().take(n) {
            if !e.hid {
                continue;
            }
            let mut pid: u32 = 0;
            unsafe { GetWindowThreadProcessId(e.h, Some(&mut pid as *mut u32)) };
            out.push_str(&format!("{:x} {}\r\n", e.h.0 as usize, pid));
        }
    }
    if out.is_empty() {
        let _ = std::fs::remove_file(&p);
        return;
    }
    aether_core::save::noted("hidden windows", std::fs::write(&p, out.as_bytes()));
}

/// The last shell stopped while windows of other desktops were hidden: show them again and delete the file.
pub fn vd_recover() {
    let p = vd_path();
    let Ok(bytes) = std::fs::read(&p) else {
        return;
    };
    let mut cur: &[u8] = &bytes;
    loop {
        let mut hv: u64 = 0;
        let mut pid: u32 = 0;
        if !w12_vd_parse_next(&mut cur, &mut hv, &mut pid) {
            // broken lines are skipped; valid ones after them still count
            match cur.iter().position(|&b| b == b'\n') {
                Some(nl) => cur = &cur[nl + 1..],
                None => break,
            }
            continue;
        }
        let h = HWND(hv as usize as *mut c_void);
        let mut wp: u32 = 0;
        unsafe {
            if IsWindow(Some(h)).as_bool()
                && GetWindowThreadProcessId(h, Some(&mut wp as *mut u32)) != 0
                && wp == pid
                && !IsWindowVisible(h).as_bool()
            {
                let _ = ShowWindowAsync(h, SW_SHOWNA);
            }
        }
    }
    let _ = std::fs::remove_file(&p);
}

/// Tells the others which desktops there are now: programs (`IVirtualDesktopManager`) and the taskbar.
fn vd_tell() {
    let n = VD_N.get().clamp(0, VD_WINS) as usize;
    let entries: Vec<(isize, i32, bool)> = VD.borrow().iter().take(n).map(|e| (e.h.0 as isize, e.d, e.hid)).collect();
    windows_compat::virtual_desktops::sync(VD_CUR.get(), VD_COUNT.get(), &entries);
    crate::shell::widgets::bar_desks_now(VD_CUR.get(), VD_COUNT.get(), VD_COUNT.get() < VD_MAX);
}

/// The desktops on the taskbar were clicked. Without a place (not with the mouse) it goes to the next one, and from the last
/// to the first.
pub fn vd_clicked(at: Option<DeskHit>) {
    match at {
        Some(DeskHit::New) => tk_post(TK_DESK_NEW, 0),
        Some(DeskHit::Go(n)) => tk_post(TK_DESK_GO, (n - VD_CUR.get()) as isize),
        None => tk_post(TK_DESK_GO, ((VD_CUR.get() + 1) % VD_COUNT.get().max(1) - VD_CUR.get()) as isize),
    }
}

/// The wheel was turned over the desktops on the taskbar.
pub fn vd_wheel(delta: i32) {
    match crate::shell::widgets::bar_desks_wheel(delta) {
        0 => {}
        n => tk_post(TK_DESK_GO, n as isize),
    }
}

/// Updates the list: drops closed windows and puts new task windows on the active desktop.
pub fn vd_scan() {
    {
        let mut vd = VD.borrow_mut();
        let n = VD_N.get().clamp(0, VD_WINS) as usize;
        let mut j = 0usize;
        for i in 0..n {
            let e = vd[i];
            if unsafe { IsWindow(Some(e.h)) }.as_bool() {
                vd[j] = e;
                j += 1;
            }
        }
        VD_N.set(j as i32);
    }
    let cur = VD_CUR.get();
    let mut w = top_window();
    while !w.0.is_null() {
        if is_task_window(w) {
            let i = vd_find(w);
            if i < 0 {
                vd_add(w, cur, false);
            } else {
                // visible = on the active desktop (e.g. a program showed itself)
                let mut vd = VD.borrow_mut();
                vd[i as usize].d = cur;
                vd[i as usize].hid = false;
            }
        }
        w = next_window(w);
    }
    vd_tell();
}

/// Hides the windows of desktop `d` with their dialogs. `only` = just that window (and its dialogs). A window that is on
/// every desktop stays, and its dialogs with it.
fn vd_hide(d: i32, only: Option<HWND>) {
    // dialogs and other owned windows are hidden with their owner
    let mut w = top_window();
    while !w.0.is_null() {
        if unsafe { IsWindowVisible(w) }.as_bool() && !is_our_window(w) {
            let o = unsafe { GetWindow(w, GW_OWNER) }.unwrap_or_default();
            let oi = if o.0.is_null() { -1 } else { vd_find(o) };
            if oi >= 0
                && VD.borrow()[oi as usize].d == d
                && only.map_or(true, |x| o == x)
                && vd_find(w) < 0
            {
                vd_add(w, d, false);
            }
        }
        w = next_window(w);
    }
    let n = VD_N.get().clamp(0, VD_WINS) as usize;
    for i in 0..n {
        let e = VD.borrow()[i];
        if e.d != d || e.hid || !unsafe { IsWindowVisible(e.h) }.as_bool() {
            continue;
        }
        if vd_everywhere(e.h) || vd_everywhere(unsafe { GetWindow(e.h, GW_OWNER) }.unwrap_or_default()) {
            continue;
        }
        if let Some(x) = only {
            if e.h != x && unsafe { GetWindow(e.h, GW_OWNER) }.unwrap_or_default() != x {
                continue;
            }
        }
        // Refused for a window of an administrator: it stays on the screen and must not count as hidden.
        // SAFETY: a window that is gone only gives false.
        let hid = unsafe { ShowWindowAsync(e.h, SW_HIDE) }.as_bool();
        VD.borrow_mut()[i].hid = hid;
    }
}

/// Shows the hidden windows of desktop `d` again.
fn vd_show(d: i32) {
    let n = VD_N.get().clamp(0, VD_WINS) as usize;
    for i in 0..n {
        let e = VD.borrow()[i];
        if e.d == d && e.hid {
            unsafe {
                let _ = ShowWindowAsync(e.h, SW_SHOWNA);
            }
            VD.borrow_mut()[i].hid = false;
        }
    }
}

fn vd_focus_get(i: i32) -> HWND {
    VD_FOCUS.borrow().get(i as usize).copied().unwrap_or_default()
}

fn vd_focus_set(i: i32, h: HWND) {
    if (0..VD_MAX).contains(&i) {
        VD_FOCUS.borrow_mut()[i as usize] = h;
    }
}

/// Focuses the last window of the active desktop, or its first task window that isn't minimized.
pub fn vd_focus_now() {
    let mut f = vd_focus_get(VD_CUR.get());
    let unusable = f.0.is_null()
        || !unsafe { IsWindow(Some(f)) }.as_bool()
        || !unsafe { IsWindowVisible(f) }.as_bool()
        || unsafe { IsIconic(f) }.as_bool();
    if unusable {
        f = HWND(std::ptr::null_mut());
        let mut w = top_window();
        while !w.0.is_null() {
            if is_task_window(w) && !unsafe { IsIconic(w) }.as_bool() {
                f = w;
                break;
            }
            w = next_window(w);
        }
    }
    if !f.0.is_null() {
        crate::shell::other_windows::activate_window(f);
    } else {
        let desk = DESK.get();
        if !desk.0.is_null() {
            let _ = unsafe { SetForegroundWindow(desk) };
        }
    }
    crate::shell::hooks::refresh_windows();
}

/// Goes to desktop `n`. `focus` = also focus a window there.
pub fn vd_go(n: i32, focus: bool) {
    if n < 0 || n >= VD_COUNT.get() {
        return;
    }
    let cur = VD_CUR.get();
    if n == cur {
        if focus {
            vd_hud();
        }
        return;
    }
    vd_scan();
    let fg = unsafe { GetForegroundWindow() };
    let keep = if vd_find(fg) >= 0 { fg } else { HWND(std::ptr::null_mut()) };
    vd_focus_set(cur, keep);
    vd_hide(cur, None);
    VD_CUR.set(n);
    // What stayed on the screen is on this desktop now.
    let many = VD_N.get().clamp(0, VD_WINS) as usize;
    for i in 0..many {
        let e = VD.borrow()[i];
        if e.d == cur && !e.hid && unsafe { IsWindowVisible(e.h) }.as_bool() {
            VD.borrow_mut()[i].d = n;
        }
    }
    vd_show(n);
    crate::features::wallpaper::desk_picture::went_to(n);
    vd_tell();
    vd_save();
    if !super::taskview::tv_is_open() {
        vd_hud();
    }
    if focus {
        // after the programs have handled ShowWindowAsync
        unsafe { SetTimer(Some(TK_MSG.get()), TKT_FOCUS as usize, 90, None) };
    }
}

/// Custom virtual desktop names (empty = default `"Desktop N"`).
static VD_NAMES: SyncCell<RefCell<[String; VD_MAX as usize]>> =
    SyncCell::new(RefCell::new([const { String::new() }; VD_MAX as usize]));

static VD_NAMES_LOADED: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

fn vd_ensure_names_loaded() {
    if VD_NAMES_LOADED.get() {
        return;
    }
    VD_NAMES_LOADED.set(true);
    let store = crate::ini::IniStore::new();
    let mut names = VD_NAMES.borrow_mut();
    for (k, slot) in names.iter_mut().enumerate() {
        let key = format!("name_{k}");
        if let Some(s) = store.get("vdesk", &key) {
            if !s.trim().is_empty() {
                *slot = s.trim().to_string();
            }
        }
    }
}

/// Returns the display name of virtual desktop `index` (`"Desktop N"` when uncustomized).
pub fn vd_name(index: i32) -> String {
    vd_ensure_names_loaded();
    let idx = index.clamp(0, VD_MAX.saturating_sub(1)) as usize;
    let custom = VD_NAMES.borrow()[idx].clone();
    if custom.is_empty() {
        format!("Desktop {}", idx + 1)
    } else {
        custom
    }
}

/// Rename virtual desktop `index`, persist to AetherRS INI, and sync to Windows 11 native Virtual Desktops registry.
pub fn vd_set_name(index: i32, new_name: &str) {
    vd_ensure_names_loaded();
    let idx = index.clamp(0, VD_MAX.saturating_sub(1)) as usize;
    let clean: String = new_name.trim().chars().take(48).collect();
    VD_NAMES.borrow_mut()[idx] = clean.clone();
    let key = format!("name_{idx}");
    let _ = ini_write("vdesk", &key, &clean);
    // Sync to Windows 11 native VirtualDesktops registry if a matching GUID exists in VirtualDesktopIDs.
    sync_win11_vdesk_name(idx, &clean);
}

/// Desktop `n` is gone: the names of the later ones move up with them.
fn names_closed(n: i32) {
    vd_ensure_names_loaded();
    let mut names = VD_NAMES.borrow().clone();
    let n = n.max(0) as usize;
    if names[n..].iter().all(String::is_empty) {
        return;
    }
    names[n..].rotate_left(1);
    names[VD_MAX as usize - 1].clear();
    for (k, name) in names.iter().enumerate().skip(n) {
        if VD_NAMES.borrow()[k] != *name {
            vd_set_name(k as i32, name);
        }
    }
}

fn sync_win11_vdesk_name(idx: usize, name: &str) {
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
    };
    // SAFETY: every buffer is as long as the call was told; the keys are closed once.
    unsafe {
        let mut root = HKEY::default();
        let sub = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops");
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub, Some(0), KEY_READ, &mut root).is_err() {
            return;
        }
        let mut len = 0u32;
        let _ = RegQueryValueExW(root, w!("VirtualDesktopIDs"), None, None, None, Some(&mut len));
        let mut bytes = vec![0u8; len as usize];
        let ok = len as usize >= (idx + 1) * 16
            && RegQueryValueExW(root, w!("VirtualDesktopIDs"), None, None, Some(bytes.as_mut_ptr()), Some(&mut len)).is_ok();
        let _ = RegCloseKey(root);
        if !ok {
            return;
        }
        let g = &bytes[idx * 16..(idx + 1) * 16];
        let d1 = u32::from_le_bytes([g[0], g[1], g[2], g[3]]);
        let d2 = u16::from_le_bytes([g[4], g[5]]);
        let d3 = u16::from_le_bytes([g[6], g[7]]);
        let guid_str = format!(
            "{{{d1:08X}-{d2:04X}-{d3:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
            g[8], g[9], g[10], g[11], g[12], g[13], g[14], g[15]
        );
        let desk_path = to_wide_z(&format!(
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops\Desktops\{guid_str}"
        ));
        let mut dk = HKEY::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            pcw(&desk_path),
            Some(0),
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut dk,
            None,
        )
        .is_ok()
        {
            let val = to_wide_z(name);
            let raw = std::slice::from_raw_parts(val.as_ptr() as *const u8, val.len() * 2);
            let _ = RegSetValueExW(dk, w!("Name"), Some(0), REG_SZ, Some(raw));
            let _ = RegCloseKey(dk);
        }
    }
}

/// Adds a desktop on the right; `go` = go there at once.
pub fn vd_new(go: bool) {
    let count = VD_COUNT.get();
    if count >= VD_MAX {
        vd_hud();
        return;
    }
    vd_focus_set(count, HWND(std::ptr::null_mut()));
    VD_COUNT.set(count + 1);
    vd_tell();
    if go {
        vd_go(count, true);
    } else if !super::taskview::tv_is_open() {
        vd_hud();
    }
}

/// Closes desktop `n`: its windows go to the desktop on its left (or right when `n` = 0).
pub fn vd_close(n: i32) {
    let count = VD_COUNT.get();
    if count <= 1 || n < 0 || n >= count {
        return;
    }
    vd_scan();
    let dest = w12_vd_close_dest(n, count);
    if n == VD_CUR.get() {
        vd_go(dest, !super::taskview::tv_is_open());
    }
    let total = VD_N.get().clamp(0, VD_WINS) as usize;
    for i in 0..total {
        let e = VD.borrow()[i];
        if e.d != n {
            continue;
        }
        VD.borrow_mut()[i].d = dest;
        if dest == VD_CUR.get() && e.hid {
            unsafe {
                let _ = ShowWindowAsync(e.h, SW_SHOWNA);
            }
            VD.borrow_mut()[i].hid = false;
        }
    }
    for i in 0..total {
        let d = VD.borrow()[i].d;
        if d > n {
            VD.borrow_mut()[i].d = d - 1;
        }
    }
    for k in n..(count - 1) {
        let v = vd_focus_get(k + 1);
        vd_focus_set(k, v);
    }
    VD_CUR.set(w12_vd_index_after_close(VD_CUR.get(), n));
    VD_COUNT.set(count - 1);
    names_closed(n);
    crate::features::wallpaper::desk_picture::closed(n, VD_CUR.get());
    vd_tell();
    vd_save();
    if !super::taskview::tv_is_open() {
        vd_hud();
    }
}

/// Moves window `h` to desktop `n`; `n` equal to the number of desktops makes a new one.
pub fn vd_move(h: HWND, n: i32) {
    if h.0.is_null() {
        return;
    }
    let count = VD_COUNT.get();
    if n < 0 || n > count {
        return;
    }
    if n == count {
        if count >= VD_MAX {
            return;
        }
        vd_focus_set(count, HWND(std::ptr::null_mut()));
        VD_COUNT.set(count + 1);
    }
    vd_scan();
    let i = vd_find(h);
    if i < 0 {
        return;
    }
    let from = VD.borrow()[i as usize].d;
    if from == n {
        return;
    }
    // Sent to one desktop, it is no longer on all of them.
    vd_set_everywhere(h, false);
    if from == VD_CUR.get() {
        vd_hide(from, Some(h)); // hide h (and its dialogs) before it moves
    }
    let total = VD_N.get().clamp(0, VD_WINS) as usize;
    for k in 0..total {
        let kh = VD.borrow()[k].h;
        let owner = unsafe { GetWindow(kh, GW_OWNER) }.unwrap_or_default();
        if kh == h || owner == h {
            VD.borrow_mut()[k].d = n;
        }
    }
    if n == VD_CUR.get() {
        vd_show(n);
    }
    vd_tell();
    vd_save();
    unsafe { SetTimer(Some(TK_MSG.get()), TKT_FOCUS as usize, 90, None) };
}
