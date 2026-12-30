//! The recent files and own commands of a program, for its menu.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::{
    ADLT_RECENT, ApplicationDocumentLists, IApplicationDocumentLists, IShellItem, SEE_MASK_FLAG_NO_UI, SEE_MASK_IDLIST,
    SHELLEXECUTEINFOW, SHGetIDListFromObject, SIGDN_NORMALDISPLAY, ShellExecuteExW,
};
use windows::Win32::UI::Shell::Common::IObjectArray;
use aether_shell_rt::paths::copy_wide;
use aether_shell_rt::prelude::*;

const JL_MAX: u32 = 8;
/// Jump list items, in the same order as `JL_NAMES`.
pub static JL_ITEMS: SyncCell<RefCell<Vec<IShellItem>>> = SyncCell::new(RefCell::new(Vec::new()));
pub static JL_NAMES: SyncCell<RefCell<Vec<String>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Releases the jump list items (dropping an `IShellItem` releases its COM reference).
pub fn jump_list_free() {
    JL_ITEMS.borrow_mut().clear();
    JL_NAMES.borrow_mut().clear();
}

/// Loads up to `JL_MAX` recent documents of an AUMID. Empty without an AUMID or when COM fails.
pub fn jump_list_load(aumid: &str) {
    jump_list_free();
    if aumid.is_empty() {
        return;
    }
    let adl: IApplicationDocumentLists =
        match unsafe { CoCreateInstance(&ApplicationDocumentLists, None::<&IUnknown>, CLSCTX_INPROC_SERVER) } {
            Ok(v) => v,
            Err(_) => return,
        };
    let wid = to_wide_z(aumid);
    // SAFETY: wid ends with a NUL and lives during the call.
    if unsafe { adl.SetAppID(pcw(&wid)) }.is_err() {
        return;
    }
    let arr: IObjectArray = match unsafe { adl.GetList::<IObjectArray>(ADLT_RECENT, JL_MAX) } {
        Ok(v) => v,
        Err(_) => return,
    };
    let n = unsafe { arr.GetCount() }.unwrap_or(0);
    let mut items = JL_ITEMS.borrow_mut();
    let mut names = JL_NAMES.borrow_mut();
    for i in 0..n {
        if items.len() >= JL_MAX as usize {
            break;
        }
        let it: IShellItem = match unsafe { arr.GetAt::<IShellItem>(i) } {
            Ok(v) => v,
            Err(_) => continue,
        };
        // SAFETY: the COM string from GetDisplayName is freed with CoTaskMemFree below.
        let Ok(p) = (unsafe { it.GetDisplayName(SIGDN_NORMALDISPLAY) }) else {
            continue;
        };
        if p.0.is_null() {
            continue;
        }
        // SAFETY: p.0 points to a string with NUL from COM.
        let title = unsafe { from_pcwstr(p.0 as *const u16) };
        names.push(copy_wide(&title, 260));
        // SAFETY: p.0 comes from GetDisplayName and hasn't been freed.
        unsafe { CoTaskMemFree(Some(p.0 as *const c_void)) };
        items.push(it);
    }
}

/// Opens a recent document through the item's PIDL (`SEE_MASK_IDLIST`). The item stays in `JL_ITEMS`.
pub fn jump_list_open(owner: HWND, item: &IShellItem) {
    // SAFETY: item lives during the call; pidl is freed below with CoTaskMemFree.
    let pidl = match unsafe { SHGetIDListFromObject(item) } {
        Ok(p) if !p.is_null() => p,
        _ => return,
    };
    // SAFETY: SHELLEXECUTEINFOW is plain data; zero is a valid start.
    let mut sei: SHELLEXECUTEINFOW = unsafe { zeroed() };
    sei.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_IDLIST | SEE_MASK_FLAG_NO_UI;
    sei.hwnd = owner;
    sei.nShow = SW_SHOWNORMAL.0;
    sei.lpIDList = pidl as *mut c_void;
    // SAFETY: sei and pidl live during ShellExecuteExW.
    let opened = unsafe { ShellExecuteExW(&mut sei) };
    if let Err(e) = opened {
        // SAFETY: item lives during the call; the string is freed right after it is read.
        let name = unsafe {
            item.GetDisplayName(SIGDN_NORMALDISPLAY).map(|p| {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as *const c_void));
                s
            })
        };
        super::jump_tasks::not_opened(&name.unwrap_or_default(), (e.code().0 & 0xFFFF) as u32);
    }
    // SAFETY: pidl comes from SHGetIDListFromObject and is freed once, here.
    unsafe { CoTaskMemFree(Some(pidl as *const c_void)) };
}
