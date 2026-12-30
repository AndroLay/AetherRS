//! `IVirtualDesktopManager` without Explorer.
//!
//! Browsers, editors, terminals, and window managers query `CLSID_VirtualDesktopManager` to find out whether
//! a window is on the active virtual desktop, which desktop owns it, or to move it between desktops. Windows
//! normally serves this COM class inside `explorer.exe`; without Explorer, calls fail with `REGDB_E_CLASSNOTREG`.
//!
//! AetherRS offers the documented `IVirtualDesktopManager` interface on the same COM thread as `compat_wallpaper`
//! and revokes it cleanly before the hidden Explorer starts so the two never compete.

use std::sync::Mutex;
use windows::Win32::Foundation::{CLASS_E_NOAGGREGATION, E_INVALIDARG, E_POINTER, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, CoRegisterClassObject, IClassFactory, IClassFactory_Impl, REGCLS_MULTIPLEUSE,
};
use windows::Win32::UI::Shell::{IVirtualDesktopManager, IVirtualDesktopManager_Impl, VirtualDesktopManager};
use windows::Win32::UI::WindowsAndMessaging::{GA_ROOTOWNER, GetAncestor, IsWindow, PostMessageW};
use windows::core::{BOOL, GUID, IUnknown, Interface, Ref, Result, implement};
use aether_shell_rt::ids::WM_W12_TASK;
use crate::features::task_requests::{TK_MSG, TK_VD_MOVE_TO, VD_MAX};
use crate::log::log;

#[derive(Default)]
struct Snapshot {
    cur: i32,
    count: i32,
    /// `(hwnd_raw, desktop_index, hidden)`.
    entries: Vec<(isize, i32, bool)>,
    /// Moves requested by other programs, drained on the shell UI thread.
    pending_moves: Vec<(isize, i32)>,
}

static SNAP: Mutex<Snapshot> = Mutex::new(Snapshot {
    cur: 0,
    count: 1,
    entries: Vec::new(),
    pending_moves: Vec::new(),
});

/// Deterministic GUID representing AetherRS virtual desktop `index` (`0..VD_MAX`).
pub fn desktop_guid(index: i32) -> GUID {
    let idx = index.clamp(0, VD_MAX.saturating_sub(1)) as u8;
    GUID::from_values(
        0xAE74_5644,
        0x4145,
        0x4070,
        [0x8A, 0xE7, 0x00, 0x00, 0x00, 0x00, 0x00, idx],
    )
}

/// Parse one of our desktop GUIDs back into its zero-based desktop index.
pub fn guid_to_index(g: &GUID) -> Option<i32> {
    if g.data1 != 0xAE74_5644
        || g.data2 != 0x4145
        || g.data3 != 0x4070
        || g.data4[..7] != [0x8A, 0xE7, 0x00, 0x00, 0x00, 0x00, 0x00]
    {
        return None;
    }
    let idx = i32::from(g.data4[7]);
    (idx < VD_MAX).then_some(idx)
}

/// Update the thread-safe virtual desktop snapshot from the shell UI thread (`switcher/desktops.rs`).
pub fn sync(cur: i32, count: i32, entries: &[(isize, i32, bool)]) {
    let mut s = SNAP.lock().unwrap_or_else(|e| e.into_inner());
    s.cur = cur.max(0);
    s.count = count.clamp(1, VD_MAX);
    s.entries.clear();
    s.entries.extend_from_slice(entries);
}

/// Drain pending `MoveWindowToDesktop` requests on the shell UI thread.
pub fn drain_moves() -> Vec<(HWND, i32)> {
    let mut s = SNAP.lock().unwrap_or_else(|e| e.into_inner());
    s.pending_moves
        .drain(..)
        .map(|(raw, d)| (HWND(raw as *mut std::ffi::c_void), d))
        .collect()
}

fn lookup_window(s: &Snapshot, hwnd: HWND) -> Option<(i32, bool)> {
    let raw = hwnd.0 as isize;
    if let Some(&(_, d, hid)) = s.entries.iter().find(|&&(h, _, _)| h == raw) {
        return Some((d, hid));
    }
    // Owned dialogs and popups follow their root owner window.
    // SAFETY: `hwnd` was validated with `IsWindow`.
    let owner = unsafe { GetAncestor(hwnd, GA_ROOTOWNER) };
    if !owner.0.is_null() && owner != hwnd {
        let oraw = owner.0 as isize;
        if let Some(&(_, d, hid)) = s.entries.iter().find(|&&(h, _, _)| h == oraw) {
            return Some((d, hid));
        }
    }
    None
}

#[implement(IVirtualDesktopManager)]
struct Manager;

impl IVirtualDesktopManager_Impl for Manager_Impl {
    fn IsWindowOnCurrentVirtualDesktop(&self, toplevelwindow: HWND) -> Result<BOOL> {
        // SAFETY: validating caller-supplied HWND.
        if toplevelwindow.0.is_null() || !unsafe { IsWindow(Some(toplevelwindow)) }.as_bool() {
            return Err(E_INVALIDARG.into());
        }
        let s = SNAP.lock().unwrap_or_else(|e| e.into_inner());
        let on_current = match lookup_window(&s, toplevelwindow) {
            Some((d, hid)) => d == s.cur && !hid,
            None => true,
        };
        Ok(BOOL::from(on_current))
    }

    fn GetWindowDesktopId(&self, toplevelwindow: HWND) -> Result<GUID> {
        // SAFETY: validating caller-supplied HWND.
        if toplevelwindow.0.is_null() || !unsafe { IsWindow(Some(toplevelwindow)) }.as_bool() {
            return Err(E_INVALIDARG.into());
        }
        let s = SNAP.lock().unwrap_or_else(|e| e.into_inner());
        let d = lookup_window(&s, toplevelwindow).map_or(s.cur, |(d, _)| d);
        Ok(desktop_guid(d))
    }

    fn MoveWindowToDesktop(&self, toplevelwindow: HWND, desktopid: *const GUID) -> Result<()> {
        if desktopid.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: validating caller-supplied HWND and non-null GUID pointer.
        if toplevelwindow.0.is_null() || !unsafe { IsWindow(Some(toplevelwindow)) }.as_bool() {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: `desktopid` was checked non-null; COM passes a valid GUID reference.
        let target = guid_to_index(unsafe { &*desktopid }).ok_or_else(|| windows::core::Error::from(E_INVALIDARG))?;
        {
            let mut s = SNAP.lock().unwrap_or_else(|e| e.into_inner());
            if target < 0 || target >= s.count {
                return Err(E_INVALIDARG.into());
            }
            s.pending_moves.push((toplevelwindow.0 as isize, target));
        }
        // SAFETY: the task window of the shell; posting is allowed from every thread.
        let _ = unsafe { PostMessageW(Some(TK_MSG.get()), WM_W12_TASK, WPARAM(TK_VD_MOVE_TO as usize), LPARAM(0)) };
        Ok(())
    }
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<'_, IUnknown>, id: *const GUID, out: *mut *mut std::ffi::c_void) -> Result<()> {
        if out.is_null() || id.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: checked; failed queries leave `*out` null.
        unsafe { *out = std::ptr::null_mut() };
        if !outer.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let m: IVirtualDesktopManager = Manager.into();
        // SAFETY: standard COM QueryInterface handoff.
        unsafe { m.query(id, out).ok() }
    }

    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

/// Register `CLSID_VirtualDesktopManager` on the current COM thread; revoke the cookie in `compat_immersive::withdraw`.
pub fn offer() -> Option<u32> {
    let f: IClassFactory = Factory.into();
    // SAFETY: local server registration owned by this COM thread until revoked.
    match unsafe { CoRegisterClassObject(&VirtualDesktopManager, &f, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE) } {
        Ok(cookie) => Some(cookie),
        Err(e) => {
            log(&format!("virtual desktops for other programs: not offered, 0x{:08X}", e.code().0 as u32));
            None
        }
    }
}
