//! Per-folder views (2026-11-19, user request) and Details columns that fill the view width.
//!
//! Like Explorer/Dolphin, each folder remembers its view mode, icon size, sort order, and grouping.
//! Stored in `HKCU\Software\AetherRS\Files\Views`, value name = folder parsing path (lowercase).
//! Folders never changed use their folder type's default (FVM_AUTO), so This PC shows drive
//! tiles with capacity bars and the Pictures folder shows icons, just like Explorer.
//!
//! Value format: `v1|<mode>|<size>|g:<fmtid hex>,<pid>,<ascending 0/1>|s:<fmtid>,<pid>,<direction>;...`

use windows::core::{Interface, GUID, PWSTR};
use windows::Win32::Foundation::{HWND, PROPERTYKEY, RECT};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    IColumnManager, IFolderView2, IPersistFolder2, IShellView, SHGetNameFromIDList, CM_COLUMNINFO, CM_ENUM_VISIBLE,
    CM_MASK_WIDTH, FOLDERVIEWMODE, FVM_DETAILS, SIGDN_DESKTOPABSOLUTEPARSING, SORTCOLUMN, SORTDIRECTION,
};
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, SM_CXVSCROLL};

use crate::files::state::FmTab;

const VIEWS_KEY: &str = r"Software\AetherRS\Files\Views";
const RECENT_KEY: &str = r"Software\AetherRS\Files";
const RECENT_VAL: &str = "RecentLocations";
const MAX_RECENT_LOCATIONS: usize = 12;

/// Record a visited folder in the bounded 12-item Recent Locations ring (`71-17` / `B14`).
/// Memoizes the last path on this thread so repeated selection refreshes perform zero registry I/O.
pub fn record_recent_location(path: &str) {
    thread_local! {
        static LAST_RECORDED: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    }
    let clean = path.trim();
    if clean.len() < 3 || clean.contains('\n') || clean.starts_with("::{") {
        return;
    }
    let same = LAST_RECORDED.with(|c| c.borrow().eq_ignore_ascii_case(clean));
    if same {
        return;
    }
    LAST_RECORDED.with(|c| *c.borrow_mut() = clean.to_string());
    let mut list = recent_locations();
    list.retain(|x| !x.eq_ignore_ascii_case(clean));
    list.insert(0, clean.to_string());
    list.truncate(MAX_RECENT_LOCATIONS);
    crate::reg::set_string(RECENT_KEY, RECENT_VAL, &list.join("\n"));
}

/// Read the bounded recent folder list (most recent first).
pub fn recent_locations() -> Vec<String> {
    crate::reg::get_string(RECENT_KEY, RECENT_VAL)
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .take(MAX_RECENT_LOCATIONS)
        .map(str::to_string)
        .collect()
}

/// Clear all saved Recent Locations.
pub fn clear_recent_locations() {
    crate::reg::delete_value(RECENT_KEY, RECENT_VAL);
}
/// Window timer: refill the column width shortly after navigation (DefView sometimes sets widths late).
pub(crate) const FM_TIMER_FILL: usize = 8;
/// FVM_AUTO (-1): let the folder pick its type's default view.
pub(crate) const FVM_AUTO_U32: u32 = 0xFFFF_FFFF;
/// FWF_NOHEADERINALLVIEWS (column headers only in Details) with FWF_NOBROWSERVIEWSTATE (we keep our own view state).
pub(crate) const FWF_NOHEADERINALLVIEWS_U32: u32 = 0x0100_0000 | 0x1000_0000;

/// Folder key: parsing path (C:\..., ::{CLSID} for This PC, etc.), lowercase.
pub(crate) fn key_of_pidl(pidl: *const ITEMIDLIST) -> Option<String> {
    if pidl.is_null() {
        return None;
    }
    // SAFETY: pidl valid during the call; the resulting string is freed with CoTaskMemFree.
    unsafe {
        let p: PWSTR = SHGetNameFromIDList(pidl, SIGDN_DESKTOPABSOLUTEPARSING).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.filter(|s| !s.is_empty()).map(|s| s.to_lowercase())
    }
}

fn key_of_view(sv: &IShellView) -> Option<String> {
    let fv: IFolderView2 = sv.cast().ok()?;
    // SAFETY: GetCurFolder returns a caller-owned PIDL (freed below).
    unsafe {
        let pf: IPersistFolder2 = fv.GetFolder().ok()?;
        let pidl = pf.GetCurFolder().ok()?;
        let k = key_of_pidl(pidl);
        CoTaskMemFree(Some(pidl as *const _));
        k
    }
}

fn pk_str(k: &PROPERTYKEY) -> String {
    format!("{:032x},{}", k.fmtid.to_u128(), k.pid)
}

fn pk_parse(s: &str) -> Option<PROPERTYKEY> {
    let (g, p) = s.split_once(',')?;
    Some(PROPERTYKEY { fmtid: GUID::from_u128(u128::from_str_radix(g, 16).ok()?), pid: p.parse().ok()? })
}

/// Current view state as text (None when the view is not ready).
pub(crate) fn capture(sv: &IShellView) -> Option<String> {
    let fv: IFolderView2 = sv.cast().ok()?;
    let mut vm = FOLDERVIEWMODE(0);
    let mut size = 0i32;
    // SAFETY: output into a local variable.
    unsafe { fv.GetViewModeAndIconSize(&mut vm, &mut size) }.ok()?;
    let mut out = format!("v1|{}|{}", vm.0, size);
    let mut gk = PROPERTYKEY::default();
    let mut asc = windows::core::BOOL(1);
    // SAFETY: output into a local variable.
    if unsafe { fv.GetGroupBy(&mut gk, Some(&mut asc)) }.is_ok() && gk.fmtid != GUID::zeroed() {
        out.push_str(&format!("|g:{},{}", pk_str(&gk), asc.0 != 0));
    }
    let n = unsafe { fv.GetSortColumnCount() }.unwrap_or(0).clamp(0, 4) as usize;
    if n > 0 {
        let mut cols = vec![SORTCOLUMN::default(); n];
        // SAFETY: buffer of size n as returned by GetSortColumnCount.
        if unsafe { fv.GetSortColumns(&mut cols) }.is_ok() {
            let s: Vec<String> = cols.iter().map(|c| format!("{},{}", pk_str(&c.propkey), c.direction.0)).collect();
            out.push_str(&format!("|s:{}", s.join(";")));
        }
    }
    Some(out)
}

/// View mode from the saved text (for SetFolderSettings before the new view is created).
pub(crate) fn saved_mode(s: &str) -> Option<u32> {
    let mut it = s.split('|');
    if it.next()? != "v1" {
        return None;
    }
    it.next()?.parse::<i32>().ok().map(|v| v as u32)
}

/// Apply the saved state to the view.
pub(crate) fn apply(sv: &IShellView, s: &str) {
    let Ok(fv) = sv.cast::<IFolderView2>() else { return };
    let parts: Vec<&str> = s.split('|').collect();
    if parts.len() < 3 || parts[0] != "v1" {
        return;
    }
    let (Ok(vm), Ok(size)) = (parts[1].parse::<i32>(), parts[2].parse::<i32>()) else { return };
    let eff_size = if size <= 0 { -1 } else { size };
    crate::files::bar::apply_folder_view_mode(&fv, FOLDERVIEWMODE(vm), eff_size);
    for p in &parts[3..] {
        if let Some(g) = p.strip_prefix("g:") {
            if let Some((k, a)) = g.rsplit_once(',') {
                if let Some(pk) = pk_parse(k) {
                    let _ = unsafe { fv.SetGroupBy(&pk, a == "true") };
                }
            }
        } else if let Some(list) = p.strip_prefix("s:") {
            let cols: Vec<SORTCOLUMN> = list
                .split(';')
                .filter_map(|c| {
                    let (k, d) = c.rsplit_once(',')?;
                    Some(SORTCOLUMN { propkey: pk_parse(k)?, direction: SORTDIRECTION(d.parse().ok()?) })
                })
                .collect();
            if !cols.is_empty() {
                let _ = unsafe { fv.SetSortColumns(&cols) };
            }
        }
    }
}

/// Saved state for folder `key`.
pub(crate) fn load(key: &str) -> Option<String> {
    crate::reg::get_string(VIEWS_KEY, key).filter(|s| s.starts_with("v1|"))
}

/// Save the tab's view state if it changed since the folder opened (called before leaving / closing the tab).
pub(crate) fn save(t: &FmTab) {
    let Some(sv) = crate::files::app::fm_current_view(t) else { return };
    let (Some(key), Some(cur)) = (key_of_view(&sv), capture(&sv)) else { return };
    if t.searching || cur == t.vs_init {
        return;
    }
    let _ = crate::reg::set_string(VIEWS_KEY, &key, &cur);
}

/// Details columns fill the view width like Dolphin: the remaining space is added to the Name column.
/// If the user resizes Name, that width becomes the new base; when the window shrinks, the extra is reduced again.
pub(crate) fn fill_columns(t: &mut FmTab) {
    // Never fight an active mouse drag (column header resize or panel splitter drag).
    let lbtn_down = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x01) } < 0;
    if lbtn_down {
        return;
    }
    let Some(sv) = crate::files::app::fm_current_view(t) else { return };
    let Ok(fv) = sv.cast::<IFolderView2>() else { return };
    let mut vm = FOLDERVIEWMODE(0);
    let mut size = 0i32;
    if unsafe { fv.GetViewModeAndIconSize(&mut vm, &mut size) }.is_err() || vm != FVM_DETAILS {
        return;
    }
    let Ok(cm) = sv.cast::<IColumnManager>() else { return };
    let Ok(hv) = (unsafe { sv.GetWindow() }) else { return };
    let n = unsafe { cm.GetColumnCount(CM_ENUM_VISIBLE) }.unwrap_or(0) as usize;
    if n == 0 {
        return;
    }
    let mut keys = vec![PROPERTYKEY::default(); n];
    if unsafe { cm.GetColumns(CM_ENUM_VISIBLE, &mut keys) }.is_err() {
        return;
    }
    let width_of = |k: &PROPERTYKEY| -> i32 {
        let mut ci = CM_COLUMNINFO { cbSize: size_of::<CM_COLUMNINFO>() as u32, dwMask: CM_MASK_WIDTH.0 as u32, ..Default::default() };
        // SAFETY: ci has the right size; only the width is requested.
        if unsafe { cm.GetColumnInfo(k, &mut ci) }.is_ok() {
            ci.uWidth as i32
        } else {
            0
        }
    };
    let widths: Vec<i32> = keys.iter().map(width_of).collect();
    let name = widths[0];
    let others: i32 = widths[1..].iter().sum();
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(hv, &mut rc) };
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hv) }.max(96);
    // room for the vertical scrollbar + a small gap so the horizontal scrollbar does not appear
    let avail = rc.right - rc.left - unsafe { GetSystemMetricsForDpi(SM_CXVSCROLL, dpi) } - (8 * dpi as i32 / 96);
    if avail <= 0 {
        return;
    }
    let base = if name == t.fill_w { name - t.fill_extra } else { name };
    let extra = (avail - others - base).max(0);
    let want = base + extra;
    t.fill_extra = extra;
    t.fill_w = want;
    if (want - name).abs() > 2 {
        let mut ci = CM_COLUMNINFO {
            cbSize: size_of::<CM_COLUMNINFO>() as u32,
            dwMask: CM_MASK_WIDTH.0 as u32,
            uWidth: want.max(0) as u32,
            ..Default::default()
        };
        // SAFETY: ci has the right size; only the width is changed.
        let _ = unsafe { cm.SetColumnInfo(&keys[0], &mut ci) };
    }
}

/// Schedule the column fill shortly (after navigation, resize, or mode change).
pub(crate) fn fill_soon(h: HWND) {
    // SAFETY: timer on the frame window owned by this thread.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SetTimer(Some(h), FM_TIMER_FILL, 180, None);
    }
}

use std::mem::size_of;
