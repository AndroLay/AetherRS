//! Opens a folder: from the address box, a place, a crumb, or the history.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx};
use windows::Win32::UI::Shell::{
    FOLDERID_Profile, ILClone, ILFindLastID, ILRemoveLastID, SBSP_ABSOLUTE,
    SHGetKnownFolderIDList,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::files::nav::events::fm_tab_navigation_failed;
use crate::files::nav::refresh::fm_refresh_chrome;
use crate::files::state::{FM_HISTMAX, FM_SEARCH_PATH, FmTab, FmWin, HOME_ADDRESS};
use crate::files::win::{
    bytes_to_cotask_pidl, fm_active, fm_current_view, fm_status, fm_with_win, free_pidl, selected_folder, wlen,
};
use crate::fm_logic::{w12_fm_normalize_address, w12_hist_back, w12_hist_forward, w12_hist_push};

/// FmBrowse: point the tab at a PIDL (BrowseToIDList). False when the tab has no eb yet or Windows refuses.
pub(crate) fn fm_browse(t: &mut FmTab, pidl: *const ITEMIDLIST) -> bool {
    t.hist_pending = false;
    let Some(eb) = t.eb.clone() else {
        return false;
    };
    // The name filter belongs to the folder being left.
    crate::files::view::filter::clear_silent(t);
    unsafe { eb.BrowseToIDList(pidl, SBSP_ABSOLUTE).is_ok() }
}

/// Normalize Smart Address Bar shortcuts (`~`, `file:///...`, relative paths, Recycle Bin aliases) (`71-9`).
pub fn resolve_smart_address(raw: &str, current_dir: &str) -> String {
    let t = raw.trim().trim_matches('"');
    if t.is_empty() {
        return String::new();
    }
    let low_u = t.to_lowercase();
    if matches!(
        low_u.as_str(),
        "recycle bin"
            | "tempat sampah"
            | "trash"
            | "papierkorb"
            | "papelera"
            | "papelera de reciclaje"
            | "lixeira"
            | "корзина"
            | "回收站"
    ) {
        return "shell:::{645FF040-5081-101B-9F08-00AA002F954E}".to_string();
    }
    let low = t.to_ascii_lowercase();
    if t == "~" || t.starts_with("~/") || t.starts_with("~\\") {
        let rest = t[1..].trim_start_matches(['/', '\\']).replace('/', "\\");
        return if rest.is_empty() {
            "%USERPROFILE%".to_string()
        } else {
            format!(r"%USERPROFILE%\{rest}")
        };
    }
    if let Some(uri_rest) = low.strip_prefix("file:///").map(|_| &t[8..]) {
        let decoded = percent_decode_utf8(uri_rest).replace('/', "\\");
        return decoded;
    }
    let absolute = t.contains(':')
        || t.starts_with('\\')
        || t.starts_with('/')
        || t.starts_with('%')
        || low.starts_with("shell:");
    if !absolute && !current_dir.is_empty() {
        let joined = std::path::Path::new(current_dir).join(t);
        if joined.exists() {
            return joined.to_string_lossy().into_owned();
        }
    }
    t.to_string()
}

fn percent_decode_utf8(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(byte) = hex {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// FmNavigateTo: translate the address text into a PIDL, then open it in the active tab.
/// `select` = select the last item after going up to the parent (/select,).
pub(crate) fn fm_navigate_to(w: &mut FmWin, text: &str, select: bool) -> bool {
    crate::files::search::results::close(w);
    if let Some(tag) = text.trim().strip_prefix(crate::files::tags::TAG_URI_PREFIX) {
        // A tag opens as a virtual folder of shortcuts (Tags › <tag>); an empty tag opens the Tags root.
        let tag = tag.trim().trim_end_matches('/');
        let dir = if tag.is_empty() {
            Some(crate::files::tags::materialize_root())
        } else {
            crate::files::tags::materialize_tag(tag)
        };
        return match dir {
            Some(d) => fm_navigate_to(w, &d.to_string_lossy(), false),
            None => {
                fm_status(w, "Could not open the tag", true);
                false
            }
        };
    }
    let cur = crate::files::win::cur_path(w);
    let smart = resolve_smart_address(text, &cur);
    let text = if smart.is_empty() { text } else { smart.as_str() };
    let mut norm = [0u16; FM_SEARCH_PATH];
    let _ = w12_fm_normalize_address(Some(text), &mut norm);
    // %VARIABLES% are replaced before SHParseDisplayName.
    // An empty result (failure) makes the parse below fail, same as C.
    let mut expanded = [0u16; FM_SEARCH_PATH];
    let _ = unsafe {
        windows::Win32::System::Environment::ExpandEnvironmentStringsW(
            crate::wide::pcw(&norm),
            Some(&mut expanded[..]),
        )
    };
    let shown = String::from_utf16_lossy(&norm[..wlen(&norm)]);
    let mut pidl: *mut ITEMIDLIST = null_mut();
    let parsed = unsafe {
        windows::Win32::UI::Shell::SHParseDisplayName(
            crate::wide::pcw(&expanded),
            None::<&IBindCtx>,
            &mut pidl,
            0,
            None,
        )
        .is_ok()
    };
    if !parsed || pidl.is_null() {
        fm_status(w, &format!("Windows can't find '{}'", shown), true);
        return false;
    }
    // A file (not a folder, not a browsable archive) typed in the address bar opens with its app, like Explorer.
    if !select && fm_open_if_file(w, pidl) {
        free_pidl(pidl);
        fm_status(w, "", false);
        fm_refresh_chrome(w);
        return true;
    }
    if let Some(t) = fm_active(w) {
        free_pidl(t.pending);
        t.pending = null_mut();
    }
    let ok = if select {
        // /select,: open the parent, then select the last item after navigation completes.
        let parent = unsafe { ILClone(pidl) };
        let _ = unsafe { ILRemoveLastID(Some(parent)) };
        let child = unsafe { ILClone(ILFindLastID(pidl)) };
        let res = match fm_active(w) {
            Some(t) => {
                t.pending = child;
                fm_browse(t, parent)
            }
            None => {
                free_pidl(child);
                false
            }
        };
        free_pidl(parent);
        res
    } else {
        match fm_active(w) {
            Some(t) => fm_browse(t, pidl),
            None => false,
        }
    };
    free_pidl(pidl);
    if !ok {
        if let Some(t) = fm_active(w) {
            free_pidl(t.pending);
            t.pending = null_mut();
        }
        fm_status(w, "Windows can't access that location", true);
        return false;
    }
    fm_status(w, "", false);
    true
}

/// Open `pidl` with its default app when it is a file rather than a folder. Returns false for folders
/// (including .zip, which Explorer browses) so the caller navigates instead.
fn fm_open_if_file(w: &mut FmWin, pidl: *const ITEMIDLIST) -> bool {
    use windows::Win32::System::SystemServices::SFGAO_FOLDER;
    use windows::Win32::UI::Shell::{SHCreateItemFromIDList, SIGDN_FILESYSPATH};
    // SAFETY: pidl is a valid absolute pidl from SHParseDisplayName, alive for the call.
    let Ok(item) = (unsafe { SHCreateItemFromIDList::<windows::Win32::UI::Shell::IShellItem>(pidl) }) else {
        return false;
    };
    let attrs = unsafe { item.GetAttributes(SFGAO_FOLDER) }.unwrap_or_default();
    if attrs.0 & SFGAO_FOLDER.0 != 0 {
        return false;
    }
    let Ok(p) = (unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }) else { return false };
    let path = String::from_utf16_lossy(unsafe { p.as_wide() });
    unsafe { CoTaskMemFree(Some(p.0 as *const c_void)) };
    let fp = std::path::PathBuf::from(&path);
    if !fp.is_file() {
        return false;
    }
    crate::files::openwith::activate_file(w.h, &fp) || fm_address_run(w, &format!("\"{path}\""))
}

/// Like the Explorer address bar: text that is not a location runs as a command (e.g. `cmd`, `alacritty`,
/// `notepad a.txt`) with the active folder as the working directory. Windows finds the name via PATH and App Paths.
pub(crate) fn fm_address_run(w: &mut FmWin, text: &str) -> bool {
    use windows::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
    };
    let t = text.trim();
    if t.is_empty() {
        return false;
    }
    let (file, params) = if let Some(rest) = t.strip_prefix('"') {
        match rest.find('"') {
            Some(i) => (rest[..i].to_string(), rest[i + 1..].trim().to_string()),
            None => (rest.to_string(), String::new()),
        }
    } else {
        match t.find(char::is_whitespace) {
            Some(i) => (t[..i].to_string(), t[i..].trim().to_string()),
            None => (t.to_string(), String::new()),
        }
    };
    if aether_shell_core::programs::apps::open_builtin(&file, (!params.is_empty()).then_some(params.as_str())) {
        fm_status(w, "", false);
        fm_refresh_chrome(w);
        return true;
    }
    // Working directory: the active folder when it is a file system folder (not This PC, Home, etc.).
    let dir_s = match fm_active(w) {
        Some(tab) if !tab.cur.is_null() => crate::files::state::pidl_to_path(tab.cur).unwrap_or_default(),
        _ => String::new(),
    };
    let dir_w = (!dir_s.is_empty()).then(|| crate::wide::to_wide_z(&dir_s));
    let file_w = crate::wide::to_wide_z(&file);
    let params_w = crate::wide::to_wide_z(&params);
    let mut sei: SHELLEXECUTEINFOW = unsafe { zeroed() }; // SAFETY: a plain C struct; zero is valid.
    sei.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC;
    sei.hwnd = w.h;
    sei.lpFile = crate::wide::pcw(&file_w);
    if !params.is_empty() {
        sei.lpParameters = crate::wide::pcw(&params_w);
    }
    if let Some(ref dw) = dir_w {
        sei.lpDirectory = crate::wide::pcw(dw);
    }
    sei.nShow = SW_SHOWNORMAL.0;
    let ok = unsafe { ShellExecuteExW(&mut sei) }.is_ok();
    if ok {
        fm_status(w, "", false);
        // Reset the address to the active folder (the command text is discarded, like Explorer).
        fm_refresh_chrome(w);
    } else {
        fm_status(w, &format!("Windows can't find '{}'", t), true);
    }
    ok
}

/// FmNavigate: open address text without selecting an item.
pub(crate) fn fm_navigate(w: &mut FmWin, text: &str) -> bool {
    fm_navigate_to(w, text, false)
}

pub(crate) fn fm_hist_record(t: &mut FmTab, pidl: *const ITEMIDLIST) {
    // Forward entries (index cur+1..n) are dropped first, like FmHistRecord in C.
    let start = usize::try_from(t.hist.cur + 1).unwrap_or(0);
    let end = usize::try_from(t.hist.n).unwrap_or(0).min(FM_HISTMAX);
    for i in start..end {
        free_pidl(t.hpidl[i]);
        t.hpidl[i] = null_mut();
    }
    if w12_hist_push(&mut t.hist, FM_HISTMAX as i32) != 0 {
        // Full: drop the oldest, then shift one slot to the left.
        free_pidl(t.hpidl[0]);
        t.hpidl.copy_within(1..FM_HISTMAX, 0);
        t.hpidl[FM_HISTMAX - 1] = null_mut();
    }
    let slot = usize::try_from(t.hist.cur).ok().and_then(|i| t.hpidl.get_mut(i));
    if let Some(slot) = slot {
        free_pidl(*slot);
        // C uses ILCloneFull; crate 0.61 only provides ILClone (a full clone). Null when pidl is null.
        *slot = if pidl.is_null() { null_mut() } else { unsafe { ILClone(pidl) } };
    }
}

pub(crate) fn fm_hist_go(w: &mut FmWin, dir: i32) {
    if dir < 0 && crate::files::search::results::close(w) {
        return;
    }
    let id = usize::try_from(w.tabs.active)
        .ok()
        .and_then(|i| w.tabs.id.get(i).copied())
        .unwrap_or(-1);
    let failed = match fm_active(w) {
        Some(t) if t.eb.is_some() => {
            let from = t.hist.cur;
            let idx = if dir < 0 {
                w12_hist_back(&mut t.hist)
            } else {
                w12_hist_forward(&mut t.hist)
            };
            let pidl = usize::try_from(idx)
                .ok()
                .and_then(|i| t.hpidl.get(i).copied())
                .unwrap_or(null_mut());
            if idx < 0 {
                false
            } else if pidl.is_null() {
                t.hist.cur = from;
                false
            } else {
                t.hist_from = from;
                t.hist_pending = true;
                match t.eb.as_ref() {
                    Some(eb) => unsafe { eb.BrowseToIDList(pidl, SBSP_ABSOLUTE) }.is_err(),
                    None => false,
                }
            }
        }
        _ => false,
    };
    if failed {
        fm_tab_navigation_failed(w, id);
    }
}

pub(crate) fn fm_navigate_home(w: &mut FmWin) {
    if fm_navigate(w, HOME_ADDRESS) {
        return;
    }
    let Ok(home) = (unsafe { SHGetKnownFolderIDList(&FOLDERID_Profile, 0, None) }) else {
        return;
    };
    if home.is_null() {
        return;
    }
    let ok = match fm_active(w) {
        Some(t) => fm_browse(t, home),
        None => false,
    };
    if ok {
        fm_status(w, "", false);
    }
    free_pidl(home);
}

/// Up one level (FmCommand UP): clone the PIDL, drop the last ID, open the result on success.
pub(crate) fn fm_nav_up(w: &mut FmWin) {
    let cur = match fm_active(w) {
        Some(t) => t.cur,
        None => return,
    };
    if cur.is_null() {
        return;
    }
    let parent = unsafe { ILClone(cur) };
    if parent.is_null() {
        return;
    }
    let removed = unsafe { ILRemoveLastID(Some(parent)) }.0 != 0;
    if removed {
        if let Some(t) = fm_active(w) {
            let _ = fm_browse(t, parent);
        }
    }
    free_pidl(parent);
}

pub(crate) fn crumb_go(w: &mut FmWin, idx: i32) {
    let n = w.crumbs.len() as i32;
    if idx < 0 || idx >= n - 1 {
        return;
    }
    let ups = n - 1 - idx;
    let cur = match fm_active(w) {
        Some(t) => t.cur,
        None => return,
    };
    if cur.is_null() {
        return;
    }
    let p = unsafe { ILClone(cur) };
    if p.is_null() {
        return;
    }
    let mut ok = true;
    for _ in 0..ups {
        if !unsafe { ILRemoveLastID(Some(p)) }.as_bool() {
            ok = false;
            break;
        }
    }
    if ok {
        if let Some(t) = fm_active(w) {
            let _ = fm_browse(t, p);
        }
    }
    free_pidl(p);
}

pub(crate) fn navigate_node(frame: HWND, path: Option<String>, pidl_bytes: Option<Vec<u8>>, new_tab: bool) {
    crate::files::win::fm_with_win(frame, |w| {
        if let Some(ref p) = path {
            if new_tab {
                crate::files::nav::tabs::fm_new_tab_at(w, p);
            } else {
                let _ = fm_navigate_to(w, p, false);
            }
            return;
        }
        if let Some(ref bytes) = pidl_bytes {
            let pidl = unsafe { bytes_to_cotask_pidl(bytes) };
            if !pidl.is_null() {
                if let Some(t) = crate::files::win::fm_active(w) {
                    let _ = fm_browse(t, pidl);
                }
                crate::files::win::free_pidl(pidl);
            }
        }
    });
}

pub(crate) fn enter_folder(frame: HWND) {
    let Some(sv) = fm_with_win(frame, |w| fm_active(w).and_then(|t| fm_current_view(t))).flatten() else { return };
    let Some(it) = selected_folder(&sv, false) else { return };
    // SAFETY: the list belongs to us and is freed below.
    let Ok(pidl) = (unsafe { windows::Win32::UI::Shell::SHGetIDListFromObject(&it) }) else { return };
    fm_with_win(frame, |w| fm_active(w).map(|t| fm_browse(t, pidl)));
    // SAFETY: made above; browsing keeps a copy of its own.
    unsafe { CoTaskMemFree(Some(pidl as *const c_void)) };
}
