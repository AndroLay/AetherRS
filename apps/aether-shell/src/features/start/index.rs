//! The programs of this PC: reading them on a thread, and again when Windows says that something changed.

use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use windows::Win32::Foundation::LPARAM;
use windows::Win32::Graphics::Imaging::IWICBitmapSource;
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, FOLDERID_CommonPrograms, FOLDERID_Programs, IEnumShellItems, IShellItem,
    IShellItem2, KF_FLAG_DEFAULT, SHCNRF_SOURCE, SHChangeNotifyEntry, SHChangeNotifyRegister, SHGetKnownFolderIDList,
    SHGetKnownFolderItem, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON, PrivateExtractIconsW};
use windows::core::{Interface, PCWSTR, PWSTR};
use aether_shell_rt::bar::{PAN, PANEL_OPEN, PN_START};
use aether_shell_rt::icons::{Icon, icon_free, icon_from_hicon};
use aether_shell_rt::ids::{T_APPIDX_DEBOUNCE, WM_W12_APPIDX, WM_W12_STARTNOTIFY};
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::PK_TARGET;
use aether_shell_rt::win::{MSG, set_timer, trim_soon, w12_invalidate};
use crate::search::{W12SearchFields, w12_search_build_fields};
use super::pins_watch::sort_out_pins;
use super::results::st_search;
use super::state::{START, ST_APP_INDEX_MAX};

/// One entry of the shell:AppsFolder index. The UI thread makes the icon when the index is taken over
/// (`st_idx_install`), not the background thread.
pub(super) struct StIdx {
    pub name: String,
    pub id: String,
    pub fields: W12SearchFields,
    /// The real exe path (the target's PKEY); empty when it isn't a file with a drive letter. The icon comes from
    /// here when there is one.
    pub exe: String,
    pub icon: Icon,
    pub icon_tried: bool,
    /// Asked for, not here yet.
    pub icon_asked: bool,
}

/// One entry from the background thread. Only holds data that may cross threads.
pub(super) struct StIdxEntry {
    pub name: String,
    pub id: String,
    pub fields: W12SearchFields,
    pub exe: String,
}

/// The background thread's result. Sent to the UI through LPARAM as a `Box`.
struct StIdxBuild {
    pub v: Vec<StIdxEntry>,
    /// How long listing took on the background thread (ms), for the log.
    pub ms: u32,
}

pub(super) static ST_IDX_BUSY: AtomicBool = AtomicBool::new(false);
static ST_IDX_TICK: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
/// The index has to be scanned again: the Start Menu or AppsFolder changed since.
static ST_IDX_DIRTY: AtomicBool = AtomicBool::new(false);
/// The shell's messages about the Start Menu folders are registered.
static ST_NOTIFY_ON: AtomicBool = AtomicBool::new(false);
/// How long to wait after a change (ms).
const APPIDX_DEBOUNCE_MS: u32 = 1_500;
/// Safety-net rescan of the app index, in ms. Installs send a notification, and opening Start rescans anyway;
/// every scan makes Windows look up all packaged apps, so it must not run all day.
pub const APPIDX_POLL_MS: u32 = 600_000;
/// SHCNE_ALLEVENTS (the same value as in desktop/icons.rs).
const ST_SHCNE_ALL: i32 = 0x7FFF_FFFF;
/// Has the index ever been taken over?
static ST_IDX_LOADED: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// Reads a PWSTR that belongs to COM, then frees it.
fn st_take_pwstr(p: PWSTR) -> String {
    if p.0.is_null() {
        return String::new();
    }
    // SAFETY: p comes from IShellItem::GetDisplayName (CoTaskMem) and isn't used after it is freed here.
    unsafe {
        let text = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const c_void));
        text
    }
}

/// The real exe path of an AppsFolder item (the target's PKEY, as in `app_from_shell_item`). Empty when it isn't a
/// path with a drive letter (e.g. Store apps).
fn st_idx_exe(item: &IShellItem) -> String {
    let Ok(si2) = item.cast::<IShellItem2>() else {
        return String::new();
    };
    // SAFETY: GetString with a fixed property key; st_take_pwstr frees its PWSTR.
    let Ok(p) = (unsafe { si2.GetString(&PK_TARGET) }) else {
        return String::new();
    };
    let target = st_take_pwstr(p);
    let b = target.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' {
        target
    } else {
        String::new()
    }
}

/// The icon straight from the exe on disk (`PrivateExtractIconsW`), past the shell's icon cache, which can be old
/// after an update. Nothing is kept: one HICON is made and destroyed. None on failure.
pub(super) fn st_exe_icon(path: &str, px: i32) -> Option<IWICBitmapSource> {
    if path.is_empty() || path.encode_utf16().count() >= 260 {
        return None;
    }
    let mut buf = [0u16; 260];
    for (i, c) in path.encode_utf16().enumerate() {
        buf[i] = c;
    }
    let mut hi = [HICON(null_mut())];
    // SAFETY: buf ends with a NUL (the rest is zero) and lives during the call; hi has one slot for the first icon.
    let _ = unsafe { PrivateExtractIconsW(&buf, 0, px, px, Some(&mut hi), None, 0) };
    if hi[0].0.is_null() {
        return None;
    }
    let out = icon_from_hicon(hi[0], px);
    // SAFETY: PrivateExtractIconsW made this HICON above, and it hasn't been destroyed.
    let _ = unsafe { DestroyIcon(hi[0]) };
    out
}

/// Legacy or shell-toggle Start Menu entries that must never appear inside Start
/// (on/off control now lives exclusively in the AetherRS Home app).
pub fn is_hidden_start_entry(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    matches!(
        n.as_str(),
        "aetherrs on" | "aetherrs off" | "aether on" | "aether off" | "aetherrs penuh"
    ) || (n.len() == 8 && n.starts_with("win") && n.ends_with(" on"))
        || (n.len() == 9 && n.starts_with("win") && n.ends_with(" off"))
}

/// Lists shell:AppsFolder. Entries without a name or id, or whose search fields can't be made, are skipped without
/// stopping. Every COM object is released here.
fn st_idx_enumerate() -> Vec<StIdxEntry> {
    let mut out: Vec<StIdxEntry> = Vec::new();
    // SAFETY: called on a background thread after CoInitializeEx; the wrappers of windows-rs release the COM
    // pointers.
    unsafe {
        let Ok(apps) = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) else {
            return out;
        };
        let Ok(en) = apps.BindToHandler::<_, IEnumShellItems>(None::<&IBindCtx>, &BHID_EnumItems) else {
            return out;
        };
        while out.len() < ST_APP_INDEX_MAX as usize {
            let mut slot: [Option<IShellItem>; 1] = [None];
            let mut fetched: u32 = 0;
            if en.Next(&mut slot, Some(&mut fetched as *mut u32)).is_err() || fetched == 0 {
                break;
            }
            let Some(item) = slot[0].take() else {
                break;
            };
            let name = match item.GetDisplayName(SIGDN_NORMALDISPLAY) {
                Ok(p) => st_take_pwstr(p),
                Err(_) => String::new(),
            };
            let id = match item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING) {
                Ok(p) => st_take_pwstr(p),
                Err(_) => String::new(),
            };
            if name.is_empty() || id.is_empty() || is_hidden_start_entry(&name) {
                continue;
            }
            // "File Explorer" opens the replaced File Explorer (shell_open_with) when [files] own=1; the old names
            // (AetherRS Explorer, AetherRS Files) can still be found.
            let explorer = id.eq_ignore_ascii_case("Microsoft.Windows.Explorer");
            let name = if explorer { "File Explorer".to_string() } else { name };
            let search = if explorer { format!("{name} AetherRS Explorer AetherRS Files") } else { name.clone() };
            let Some(fields) = w12_search_build_fields(&search) else {
                continue;
            };
            let exe = st_idx_exe(&item);
            out.push(StIdxEntry { name, id, fields, exe });
        }
    }
    st_idx_add_start_menu(&mut out);
    out
}

/// Launch/parsing target of an index entry: `shell:AppsFolder\<id>`, or the shortcut path itself for entries
/// found by `st_idx_add_start_menu`.
pub(super) fn st_idx_target(id: &str) -> String {
    let b = id.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' {
        id.to_string()
    } else {
        format!("shell:AppsFolder\\{id}")
    }
}

/// Shell display name of a file (localized via desktop.ini, e.g. "LiveCaptions.lnk" -> "Live captions").
/// Runs on the COM-initialized index thread.
fn st_shell_display_name(path: &str) -> Option<String> {
    let w = to_wide_z(path);
    // SAFETY: w is NUL-terminated and lives for the call; the COM wrapper releases the item.
    let item: IShellItem = unsafe {
        windows::Win32::UI::Shell::SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None::<&IBindCtx>)
    }
    .ok()?;
    // SAFETY: the returned PWSTR is freed by st_take_pwstr.
    let name = st_take_pwstr(unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok()?);
    (!name.is_empty()).then_some(name)
}

/// Shortcuts in the Start menu folders that shell:AppsFolder does not list yet. Windows refreshes that list
/// in a scan run by Explorer, so in full shell mode a newly installed app (or AetherRS Settings) would stay
/// missing from Start. Like Windows, uninstallers and the Startup folder are left out. Matched by display
/// name; the entry id is the .lnk path.
fn st_idx_add_start_menu(out: &mut Vec<StIdxEntry>) {
    let mut known: std::collections::HashSet<String> = out.iter().map(|e| e.name.to_lowercase()).collect();
    let roots = [("APPDATA", r"Microsoft\Windows\Start Menu\Programs"), ("ProgramData", r"Microsoft\Windows\Start Menu\Programs")];
    for (var, sub) in roots {
        let Ok(base) = std::env::var(var) else {
            continue;
        };
        let mut stack = vec![(std::path::Path::new(&base).join(sub), 0u32)];
        while let Some((dir, depth)) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for ent in rd.flatten() {
                if out.len() >= ST_APP_INDEX_MAX as usize {
                    return;
                }
                let path = ent.path();
                let Ok(ft) = ent.file_type() else {
                    continue;
                };
                if ft.is_dir() {
                    let startup = depth == 0 && ent.file_name().eq_ignore_ascii_case("Startup");
                    if depth < 4 && !startup {
                        stack.push((path, depth + 1));
                    }
                    continue;
                }
                let is_lnk = path.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk"));
                let (Some(stem), Some(full)) = (path.file_stem().and_then(|s| s.to_str()), path.to_str()) else {
                    continue;
                };
                let lower = stem.to_lowercase();
                // Most shortcuts are already listed under their file name: no display-name lookup for those.
                if !is_lnk || lower.is_empty() || lower.contains("uninstall") || is_hidden_start_entry(&lower) || known.contains(&lower) {
                    continue;
                }
                let name = st_shell_display_name(full).unwrap_or_else(|| stem.to_string());
                if is_hidden_start_entry(&name) || !known.insert(name.to_lowercase()) {
                    continue;
                }
                let Some(fields) = w12_search_build_fields(&name) else {
                    continue;
                };
                out.push(StIdxEntry { name, id: full.to_string(), fields, exe: String::new() });
            }
        }
    }
}

static ST_IDX_QUEUE: aether_core::sync::MsgQueue<StIdxBuild> = aether_core::sync::MsgQueue::new();

/// The index's background thread: lists the programs, then sends a `StIdxBuild` to the main window with
/// WM_W12_APPIDX.
fn st_idx_thread(host: isize) {
    let _com = aether_core::com::ComGuard::mta();
    let t0 = std::time::Instant::now();
    let v = st_idx_enumerate();
    let ms = t0.elapsed().as_millis() as u32;
    drop(_com);

    if ST_IDX_QUEUE.post_raw(host, WM_W12_APPIDX, 0, StIdxBuild { v, ms }).is_err() {
        ST_IDX_DIRTY.store(true, AtomicOrdering::SeqCst);
        ST_IDX_BUSY.store(false, AtomicOrdering::SeqCst);
    }
}

/// Updates the index in the background when it was never taken over or the last update is more than 3 seconds ago, so
/// that a newly installed program soon appears in Start. Icons are only loaded again when the list changed (see
/// `st_idx_install`).
pub(super) fn st_idx_refresh() {
    // SAFETY: GetTickCount has no conditions.
    let now = unsafe { GetTickCount64() };
    if ST_IDX_LOADED.get() && now.saturating_sub(ST_IDX_TICK.get()) < 3_000 {
        return;
    }
    st_idx_spawn();
}

/// Lists the programs on a background thread when that isn't running already. False when it didn't start.
fn st_idx_spawn() -> bool {
    if ST_IDX_BUSY
        .compare_exchange(false, true, AtomicOrdering::SeqCst, AtomicOrdering::SeqCst)
        .is_err()
    {
        return false;
    }
    // The listing starts now: a change after this marks the index as old again.
    ST_IDX_DIRTY.store(false, AtomicOrdering::SeqCst);
    let host = MSG.get().0 as isize;
    let spawned = std::thread::Builder::new()
        .name("w12-appidx".into())
        .spawn(move || st_idx_thread(host));
    if spawned.is_err() {
        ST_IDX_DIRTY.store(true, AtomicOrdering::SeqCst);
        ST_IDX_BUSY.store(false, AtomicOrdering::SeqCst);
        return false;
    }
    true
}

/// Scans again without the time limit: for change messages, the regular scan and the start. When a listing is still
/// running, the index is marked as old and `st_idx_install` plans another scan.
pub fn st_idx_refresh_now() {
    if ST_IDX_BUSY.load(AtomicOrdering::SeqCst) {
        ST_IDX_DIRTY.store(true, AtomicOrdering::SeqCst);
        return;
    }
    st_idx_spawn();
}

/// The Start Menu changed (WM_W12_STARTNOTIFY): mark the index as old and wait. Several messages in a row cause only
/// one scan, after `APPIDX_DEBOUNCE_MS` without a new one.
pub fn st_idx_notify_changed() {
    ST_IDX_DIRTY.store(true, AtomicOrdering::SeqCst);
    // The first message after a quiet time is answered almost at once; an installer that sends many waits for its end.
    // SAFETY: GetTickCount has no conditions.
    let quiet = unsafe { GetTickCount64() }.saturating_sub(ST_IDX_TICK.get()) > 10_000;
    set_timer(T_APPIDX_DEBOUNCE, if quiet { 300 } else { APPIDX_DEBOUNCE_MS });
}

/// Registers for the shell's messages about the Start Menu folders (all users and this user, with subfolders) and
/// AppsFolder. Called once at the start. If it fails, the regular scan still finds changes.
pub fn st_idx_register_notify() {
    if ST_NOTIFY_ON.load(AtomicOrdering::SeqCst) {
        return;
    }
    let h = MSG.get();
    if h.0.is_null() {
        return;
    }
    let mut entries: Vec<SHChangeNotifyEntry> = Vec::new();
    // SAFETY: the pidls from SHGetKnownFolderIDList stay alive as long as the process (SHChangeNotifyRegister refers
    // to them).
    unsafe {
        for (fid, rekursif) in [
            (&FOLDERID_CommonPrograms, true),
            (&FOLDERID_Programs, true),
            (&FOLDERID_AppsFolder, false),
        ] {
            if let Ok(p) = SHGetKnownFolderIDList(fid, 0, None) {
                entries.push(SHChangeNotifyEntry { pidl: p, fRecursive: rekursif.into() });
            }
        }
        if entries.is_empty() {
            crate::log::log("appidx: Start Menu folder not found; periodic scans only");
            return;
        }
        // SHCNRF_InterruptLevel | SHCNRF_ShellLevel (as in desktop/icons.rs, ensure_notify).
        let id = SHChangeNotifyRegister(
            h,
            SHCNRF_SOURCE(0x1 | 0x2),
            ST_SHCNE_ALL,
            WM_W12_STARTNOTIFY,
            entries.len() as i32,
            entries.as_ptr(),
        );
        if id == 0 {
            crate::log::log("appidx: SHChangeNotifyRegister failed; periodic scans only");
            return;
        }
    }
    ST_NOTIFY_ON.store(true, AtomicOrdering::SeqCst);
}

/// Takes over the latest index from the background thread. Called on `WM_W12_APPIDX` (`shell/messages.rs`).
pub fn st_idx_install(_lp: LPARAM) {
    ST_IDX_BUSY.store(false, AtomicOrdering::SeqCst);
    // Changes that came during the listing aren't in it yet: plan another scan.
    if ST_IDX_DIRTY.load(AtomicOrdering::SeqCst) {
        set_timer(T_APPIDX_DEBOUNCE, APPIDX_DEBOUNCE_MS);
    }
    let Some(StIdxBuild { v, ms }) = ST_IDX_QUEUE.drain().into_iter().last() else {
        return;
    };
    if v.is_empty() && ST_IDX_LOADED.get() {
        return;
    }
    sort_out_pins(&v);
    // the list is the same as before → keep the icons that are loaded (no flicker).
    if ST_IDX_LOADED.get() {
        let same = {
            let idx = START.index.borrow();
            idx.len() == v.len()
                && idx.iter().zip(v.iter()).all(|(a, b)| a.name == b.name && a.id == b.id && a.exe == b.exe)
        };
        if same {
            // SAFETY: GetTickCount has no conditions.
            ST_IDX_TICK.set(unsafe { GetTickCount64() });
            return;
        }
    }
    let n = v.len();
    let fresh: Vec<StIdx> = v
        .into_iter()
        .map(|e| StIdx {
            name: e.name,
            id: e.id,
            fields: e.fields,
            exe: e.exe,
            icon: Icon::new(),
            icon_tried: false,
            icon_asked: false,
        })
        .collect();
    let mut old = std::mem::replace(&mut *START.index.borrow_mut(), fresh);
    for e in old.iter_mut() {
        icon_free(&mut e.icon);
    }
    ST_IDX_LOADED.set(true);
    START.index_round.set(START.index_round.get() + 1);
    // SAFETY: GetTickCount has no conditions.
    ST_IDX_TICK.set(unsafe { GetTickCount64() });
    START.found.count.set(0);
    crate::log::log(&format!("appidx: list changed, {n} apps (read in {ms} ms)"));
    st_search();
    // Start is open: draw it again, so that new programs appear at once, not only while typing or in All apps.
    if PANEL_OPEN.get() == PN_START {
        let pan = PAN.get();
        if !pan.0.is_null() {
            // pan is the panel's window; w12_invalidate posts WM_W12_RENDER for layered panels.
            let _ = w12_invalidate(pan, None, false);
        }
    } else {
        trim_soon();
    }
}
