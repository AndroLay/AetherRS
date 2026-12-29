//! File search for the Start menu: one thread builds the index, another one answers queries.
use super::prelude::*;

use std::ffi::c_void;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use windows::core::{HRESULT, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, ERROR_NOTIFY_ENUM_DIR, HANDLE, WAIT_FAILED,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    SHGetKnownFolderPath, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music,
    FOLDERID_Pictures, FOLDERID_Videos, KNOWN_FOLDER_FLAG,
};
use crate::files::model::{
    w12_fx_build, w12_fx_close, w12_fx_dedupe_roots, w12_fx_open, w12_fx_path, w12_fx_search,
    w12_fx_short_parent, W12FxBuildStats, W12FxEntry, W12FxView, W12FX_DIR, W12FX_RECENT,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_FLAGS_AND_ATTRIBUTES, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
    FILE_SHARE_DELETE, FILE_SHARE_MODE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::SystemInformation::{GetSystemTimeAsFileTime, GetTickCount64};
use windows::Win32::System::Threading::{
    CreateEventW, CreateThread, GetCurrentThread, ResetEvent, SetEvent, SetThreadPriority,
    WaitForMultipleObjects, WaitForSingleObject, INFINITE, THREAD_CREATION_FLAGS,
    THREAD_MODE_BACKGROUND_BEGIN,
};

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Graphics::Imaging::IWICBitmapSource;
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, MoveFileExW, MOVEFILE_REPLACE_EXISTING,
};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::{
    SHGetFileInfoW, SHGetImageList, SHFILEINFOW, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES,
    SHIL_EXTRALARGE, SHIL_LARGE,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, PostMessageW};

// ---- Constants ----
const FS_MAXROOTS: usize = 8; // folders to scan: the user's folder + OneDrive
const FS_MAXQ: usize = 63; // queries are cut to this length (UTF-16 units)
const FS_MAXWATCH: usize = 9; // 8 folders + Recent
const FS_RECENT_IDX: usize = 8; // the watcher of Recent (without subfolders)
const FS_FOLDER_SLOT: usize = 32; // the folder icon's slot
const FS_ICON_SLOTS: usize = 33; // 32 extensions + the folder
const FS_RECENT_BONUS: i32 = 60; // bonus for a FILE that is also in Recent
const FS_QUIET_MS: u64 = 30_000; // build after 30 quiet seconds
const FS_MAXDELAY_MS: u64 = 300_000; // at the latest 5 minutes after the first change
const FS_OLDIDX_MS: u64 = 600_000; // an index older than 10 minutes is built again at the start
const FS_STARTBUILD_MS: u64 = 60_000; // pause before that
const FS_RETRY_MS: u64 = 300_000; // building failed: try again 5 minutes later

/// The answer to a query, for the UI. The search thread allocates it zeroed and hands it over with PostMessageW (lp).
/// The UI owns it from then on.
#[repr(C)]
pub struct FsResult {
    pub r#gen: i32,
    pub n: i32,
    pub hit: [W12SearchHit; FS_MAXHITS as usize],
    pub flags: [u32; FS_MAXHITS as usize],
    pub name: [[u16; 128]; FS_MAXHITS as usize],
    pub sub: [[u16; 160]; FS_MAXHITS as usize],
    pub path: [[u16; FS_PATH as usize]; FS_MAXHITS as usize],
}

/// One folder watcher. It lives in a Box, so that `ov` and `buf` keep their addresses while an overlapped operation
/// waits.
struct FsWatch {
    dir: HANDLE,
    ov: OVERLAPPED,
    buf: [u32; 1024], // 4 KB; an overflow still counts as a change
    dummy: u32,
    subtree: bool,
    armed: bool, // ReadDirectoryChangesW is waiting
}

impl FsWatch {
    fn zeroed() -> FsWatch {
        FsWatch {
            dir: fs_null(),
            // SAFETY: OVERLAPPED is plain data; zero is valid for every field.
            ov: unsafe { std::mem::zeroed() },
            buf: [0; 1024],
            dummy: 0,
            subtree: false,
            armed: false,
        }
    }

    /// An empty watcher.
    fn clear(&mut self) {
        *self = FsWatch::zeroed();
    }
}

const fn fs_null() -> HANDLE {
    HANDLE(std::ptr::null_mut())
}

/// Wraps `Box<FsWatch>`, so that it can be kept in a `Mutex` across threads (the UI opens and closes it while the
/// thread is stopped, the builder thread watches while it runs).
struct SendWatch(Box<FsWatch>);

// SAFETY: FsWatch is only used under the FS_WATCH mutex; its Win32 handle and OVERLAPPED may move between threads.
unsafe impl Send for SendWatch {}

struct FsQueryState {
    q: String,
    cap: i32,
}

struct FsConfig {
    idx_path: String,
    new_path: String,
    recent_dir: String,
    profile: String,
    roots: Vec<String>,
}

// ---- Global (`static` di :43-64) ----
// State used only by the UI is in a SyncCell; what worker threads use is in a Mutex or atomic.
pub static FS_RES: SyncCell<Cell<*mut FsResult>> = SyncCell::new(Cell::new(std::ptr::null_mut()));
/// Protects FS_GEN, the query (`q`) and the capacity (`cap`).
static FS_QUERY: Mutex<FsQueryState> = Mutex::new(FsQueryState {
    q: String::new(),
    cap: 8,
});
static FS_THREADS: SyncCell<Cell<[HANDLE; 2]>> = SyncCell::new(Cell::new([fs_null(), fs_null()]));
static FS_QUIT: crate::sync::AtomicHandle<HANDLE> = crate::sync::AtomicHandle::null();
static FS_QUERY_EV: crate::sync::AtomicHandle<HANDLE> = crate::sync::AtomicHandle::null();
static FS_CANCEL: AtomicI32 = AtomicI32::new(0);
static FS_SWAP: AtomicI32 = AtomicI32::new(0);
static FS_HAVE_VIEW: AtomicI32 = AtomicI32::new(0);
static FS_BUILDING: AtomicI32 = AtomicI32::new(0);
static FS_CFG: Mutex<FsConfig> = Mutex::new(FsConfig {
    idx_path: String::new(),
    new_path: String::new(),
    recent_dir: String::new(),
    profile: String::new(),
    roots: Vec::new(),
});
static FS_WATCH: Mutex<Vec<SendWatch>> = Mutex::new(Vec::new());
/// When the index is due (set before the threads run, then used by the builder).
static FS_DIRTY: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);
static FS_FIRST_CHG: AtomicU64 = AtomicU64::new(0);
static FS_DUE_AT: AtomicU64 = AtomicU64::new(0);
/// Icon slots, filled by fs_start (UI only).
static FS_ICON: SyncCell<RefCell<Vec<Icon>>> = SyncCell::new(RefCell::new(Vec::new()));
static FS_ICON_USED: SyncCell<RefCell<Vec<bool>>> = SyncCell::new(RefCell::new(Vec::new()));
static FS_ICON_KEY: SyncCell<RefCell<Vec<String>>> = SyncCell::new(RefCell::new(Vec::new()));
static FS_ICON_PX: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

// ---- Helpers ----

/// Takes the lock. A poisoned one is used anyway instead of panicking.
fn fs_query_lock() -> MutexGuard<'static, FsQueryState> {
    FS_QUERY.lock().unwrap_or_else(|e| e.into_inner())
}

fn fs_cfg_lock() -> MutexGuard<'static, FsConfig> {
    FS_CFG.lock().unwrap_or_else(|e| e.into_inner())
}

fn fs_watch_lock() -> MutexGuard<'static, Vec<SendWatch>> {
    FS_WATCH.lock().unwrap_or_else(|e| e.into_inner())
}

// ---- Time, paths, environment ----

/// Monotonic time in ms.
fn fs_now_ms() -> u64 {
    // SAFETY: GetTickCount64 has no conditions and writes no memory of ours.
    unsafe { GetTickCount64() }
}

/// Wall clock as FILETIME units, UTC.
fn fs_now_ft() -> u64 {
    // SAFETY: GetSystemTimeAsFileTime has no conditions.
    let ft = unsafe { GetSystemTimeAsFileTime() };
    ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64
}

/// Length in UTF-16 units, compared with FS_PATH.
fn fs_len16(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Joins a + b. None when it doesn't fit in FS_PATH UTF-16 units.
fn fs_cat(a: &str, b: &str) -> Option<String> {
    let s = format!("{a}{b}");
    (fs_len16(&s) < FS_PATH as usize).then_some(s)
}

/// Cuts s to at most `max` UTF-16 units without splitting a surrogate pair.
fn fs_trunc16(s: &str, max: usize) -> String {
    let mut out = String::new();
    let mut n = 0usize;
    for c in s.chars() {
        let w = c.len_utf16();
        if n + w > max {
            break;
        }
        n += w;
        out.push(c);
    }
    out
}

/// An environment variable. An empty one, or one longer than FS_PATH, counts as missing.
fn fs_env(name: &str) -> Option<String> {
    let v = std::env::var_os(name)?.into_string().ok()?;
    (!v.is_empty() && fs_len16(&v) < FS_PATH as usize).then_some(v)
}

// ---- Watching folders ----

/// Asks for the next change. TRUE means that the request is QUEUED, not done. Don't call SetEvent here: requests
/// would pile up until the memory is full.
fn fs_watch_arm(w: &mut FsWatch) -> bool {
    if w.dir.0.is_null() {
        return false;
    }
    let filter = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME;
    let buf_len = std::mem::size_of_val(&w.buf) as u32;
    let buf_ptr = w.buf.as_mut_ptr() as *mut c_void;
    let dummy_ptr: *mut u32 = &mut w.dummy;
    let ov_ptr: *mut OVERLAPPED = &mut w.ov;
    // SAFETY: dir is a valid folder handle. buf, dummy and ov live during the operation: FsWatch is in a Box, and
    // fs_watch_close cancels the operation and waits for it before freeing.
    let r = unsafe {
        let _ = ResetEvent(w.ov.hEvent);
        ReadDirectoryChangesW(
            w.dir,
            buf_ptr,
            buf_len,
            w.subtree,
            filter,
            Some(dummy_ptr),
            Some(ov_ptr),
            None,
        )
    };
    match r {
        Ok(()) => {
            w.armed = true;
            true
        }
        Err(e) if e.code() == HRESULT::from_win32(ERROR_IO_PENDING.0) => {
            w.armed = true;
            true
        }
        Err(_) => {
            w.armed = false;
            false
        }
    }
}

/// Closes a watcher. The order matters: CancelIoEx, GetOverlappedResult(wait=TRUE), CloseHandle(dir),
/// CloseHandle(ov.hEvent).
fn fs_watch_close(w: &mut FsWatch) {
    if !w.dir.0.is_null() && w.armed {
        // Cancel the waiting operation, then wait until the kernel is really done with buf/ov. Without waiting it
        // could still write to this memory after the handle is closed. SAFETY: dir and ov are the handle and
        // OVERLAPPED used by fs_watch_arm.
        unsafe {
            let _ = CancelIoEx(w.dir, Some(&w.ov as *const OVERLAPPED));
            let mut got: u32 = 0;
            let _ = GetOverlappedResult(w.dir, &w.ov, &mut got, true);
        }
    }
    if !w.dir.0.is_null() {
        // SAFETY: dir was opened by CreateFileW and isn't closed yet.
        unsafe {
            let _ = CloseHandle(w.dir);
        }
    }
    if !w.ov.hEvent.0.is_null() {
        // SAFETY: hEvent was made by CreateEventW and isn't closed yet.
        unsafe {
            let _ = CloseHandle(w.ov.hEvent);
        }
    }
    w.clear();
}

/// Opens a folder to watch. Fails when it doesn't exist or can't be watched.
fn fs_watch_open(w: &mut FsWatch, path: &str, subtree: bool) -> bool {
    w.clear();
    w.subtree = subtree;
    // SAFETY: CreateEventW without security attributes and name; the result is checked.
    w.ov.hEvent = match unsafe { CreateEventW(None, true, false, PCWSTR::null()) } {
        Ok(h) => h,
        Err(_) => return false,
    };
    let wpath = to_wide_z(path);
    // SAFETY: wpath ends with a NUL and lives during the call.
    let dir = unsafe {
        CreateFileW(
            pcw(&wpath),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_MODE(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0),
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OVERLAPPED.0),
            None,
        )
    };
    match dir {
        Ok(h) => w.dir = h,
        Err(_) => {
            fs_watch_close(w);
            return false;
        }
    }
    if !fs_watch_arm(w) {
        fs_watch_close(w);
        return false;
    }
    true
}

// ---- When the index is due ----

/// When the first build is due. No index yet: right away. Older than 10 minutes: after FS_STARTBUILD_MS. Otherwise it
/// is fresh.
fn fs_init_due() {
    let now = fs_now_ms();
    let idx = fs_cfg_lock().idx_path.clone();
    // When the index file was last written.
    let mtime = std::fs::metadata(&idx).ok().and_then(|m| m.modified().ok());
    let Some(mtime) = mtime else {
        FS_DIRTY.set(true);
        FS_FIRST_CHG.store(now, Ordering::Relaxed);
        FS_DUE_AT.store(now, Ordering::Relaxed);
        return;
    };
    // A time in the future counts as age 0.
    let age_ms = std::time::SystemTime::now()
        .duration_since(mtime)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    if age_ms > FS_OLDIDX_MS {
        FS_DIRTY.set(true);
        FS_FIRST_CHG.store(now, Ordering::Relaxed);
        FS_DUE_AT.store(now + FS_STARTBUILD_MS, Ordering::Relaxed);
    } else {
        FS_DIRTY.set(false);
    }
}

/// Notes a change at time `now`. Due = min(30 quiet seconds, first change + 5 minutes).
fn fs_mark_dirty(now: u64) {
    if !FS_DIRTY.get() {
        FS_DIRTY.set(true);
        FS_FIRST_CHG.store(now, Ordering::Relaxed);
    }
    let quiet = now + FS_QUIET_MS;
    let cap = FS_FIRST_CHG.load(Ordering::Relaxed) + FS_MAXDELAY_MS;
    FS_DUE_AT.store(quiet.min(cap), Ordering::Relaxed);
}

/// Is the overlapped operation done? (Internal != STATUS_PENDING, 0x103)
fn fs_overlapped_done(ov: &OVERLAPPED) -> bool {
    ov.Internal != 0x103
}

/// Looks at the watchers that finished. Every change marks the index as old, then the watcher is armed again.
fn fs_poll_watchers() {
    let mut watches = fs_watch_lock();
    for slot in watches.iter_mut() {
        let w: &mut FsWatch = &mut slot.0;
        if !w.armed || w.dir.0.is_null() {
            continue;
        }
        let ev = w.ov.hEvent;
        // SAFETY: ev is the watcher's event, made by fs_watch_open.
        if unsafe { WaitForSingleObject(ev, 0) }.0 != WAIT_OBJECT_0.0 {
            continue;
        }
        if !fs_overlapped_done(&w.ov) {
            // The event is set but the request isn't done: don't arm it again (requests would pile up). SAFETY: ev is
            // a valid event handle.
            let _ = unsafe { ResetEvent(ev) };
            if !fs_overlapped_done(&w.ov) {
                continue;
            }
        }
        let mut got: u32 = 0;
        // SAFETY: dir and ov belong to the overlapped operation of fs_watch_arm; wait = FALSE.
        let code = unsafe { GetOverlappedResult(w.dir, &w.ov, &mut got, false) }
            .err()
            .map(|e| e.code());
        if code == Some(HRESULT::from_win32(ERROR_IO_INCOMPLETE.0)) {
            continue; // extra safety: still waiting
        }
        w.armed = false;
        // The buffer's content doesn't matter: done (or overflowed) means that something changed.
        fs_mark_dirty(fs_now_ms());
        let failed = matches!(code, Some(c) if c != HRESULT::from_win32(ERROR_NOTIFY_ENUM_DIR.0));
        if failed {
            fs_watch_close(w); // another error: drop it, don't spin
            continue;
        }
        if !fs_watch_arm(w) {
            fs_watch_close(w); // couldn't arm it again: drop only this watcher
        }
    }
}

/// Builds the index in files.idx.new (builder thread only). On success the search thread is asked to switch over.
fn fs_build_index() {
    fs_poll_watchers(); // arm the watchers first: changes made during the build are caught in the next round
    FS_DIRTY.set(false);
    FS_BUILDING.store(1, Ordering::SeqCst);
    let mut st = W12FxBuildStats::default();
    let (roots, recent, new_path) = {
        let cfg = fs_cfg_lock();
        (cfg.roots.clone(), cfg.recent_dir.clone(), cfg.new_path.clone())
    };
    let refs: Vec<Option<&str>> = roots.iter().map(|s| Some(s.as_str())).collect();
    let recent_opt = (!recent.is_empty()).then_some(recent.as_str());
    let ok = w12_fx_build(&refs, recent_opt, &new_path, Some(&FS_CANCEL), Some(&mut st));
    FS_BUILDING.store(0, Ordering::SeqCst);
    if ok {
        FS_SWAP.store(1, Ordering::SeqCst);
        // SAFETY: FS_QUERY_EV was made by fs_start; SetEvent only wakes the search thread.
        let _ = unsafe { SetEvent(FS_QUERY_EV.get()) };
    } else if FS_CANCEL.load(Ordering::SeqCst) == 0 {
        // Failed (not cancelled): try again later.
        let now = fs_now_ms();
        FS_DIRTY.set(true);
        FS_FIRST_CHG.store(now, Ordering::Relaxed);
        FS_DUE_AT.store(now + FS_RETRY_MS, Ordering::Relaxed);
    }
}

/// The builder thread. Waits until the index is due or something changed, then builds it. Ends when FS_QUIT is set.
unsafe extern "system" fn fs_build_thread(_param: *mut c_void) -> u32 {
    // SAFETY: GetCurrentThread gives a pseudo handle; SetThreadPriority only changes this thread.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
    loop {
        let quit = FS_QUIT.get();
        // SAFETY: quit is a manual-reset event made by fs_start.
        if unsafe { WaitForSingleObject(quit, 0) }.0 == WAIT_OBJECT_0.0 {
            break;
        }
        let now = fs_now_ms();
        if FS_DIRTY.get() && now >= FS_DUE_AT.load(Ordering::Relaxed) {
            fs_build_index();
            continue;
        }
        // Collect the handles without holding the FS_WATCH lock while waiting. Index 0 is always quit.
        let mut hs: Vec<HANDLE> = vec![quit];
        {
            let watches = fs_watch_lock();
            for slot in watches.iter() {
                if slot.0.armed && !slot.0.dir.0.is_null() {
                    hs.push(slot.0.ov.hEvent);
                }
            }
        }
        let wait = if FS_DIRTY.get() {
            FS_DUE_AT.load(Ordering::Relaxed).wrapping_sub(now) as u32
        } else {
            INFINITE
        };
        // SAFETY: hs holds event handles that live as long as the thread.
        let r = unsafe { WaitForMultipleObjects(&hs, false, wait) }.0;
        if r == WAIT_OBJECT_0.0 || r == WAIT_FAILED.0 {
            break;
        }
        if r == WAIT_TIMEOUT.0 {
            continue;
        }
        fs_poll_watchers();
    }
    0
}

/// Drops the UI's last results. Only called on the UI thread.
pub fn fs_clear_hits() {
    let p = FS_RES.get();
    FS_RES.set(std::ptr::null_mut());
    if !p.is_null() {
        // SAFETY: p was made by fs_alloc_result with alloc_zeroed(Layout::new::<FsResult>()) and is owned here;
        // Box::from_raw frees it with the same layout.
        drop(unsafe { Box::from_raw(p) });
    }
}

/// Sends a query to the search thread. Every call raises the generation; an empty query drops the old results.
pub fn fs_query(q: &str, cap: i32) {
    if !FS_RUNNING.get() {
        if q.is_empty() {
            return;
        }
        fs_start();
        if !FS_RUNNING.get() {
            return;
        }
    }
    let cap = cap.clamp(1, FS_MAXHITS);
    {
        let mut qs = fs_query_lock();
        FS_GEN.set(FS_GEN.get() + 1);
        qs.q = fs_trunc16(q, FS_MAXQ);
        qs.cap = cap;
    }
    if q.is_empty() {
        fs_clear_hits();
    }
    // SAFETY: FS_QUERY_EV was made by fs_start; SetEvent only wakes the search thread.
    let _ = unsafe { SetEvent(FS_QUERY_EV.get()) };
}

/// true when the index can't be searched yet or is being built.
pub fn fs_indexing() -> bool {
    FS_HAVE_VIEW.load(Ordering::SeqCst) == 0 || FS_BUILDING.load(Ordering::SeqCst) != 0
}

/// Sets the paths of files.idx and files.idx.new in %LOCALAPPDATA%\AetherRSShell. The folder is made when it is
/// missing.
fn fs_init_paths() -> bool {
    let Some(lad) = fs_env("LOCALAPPDATA") else {
        return false;
    };
    let Some(dir) = fs_cat(&lad, "\\AetherRSShell") else {
        return false;
    };
    let _ = std::fs::create_dir(&dir); // fails when it exists already, which is fine
    match (fs_cat(&dir, "\\files.idx"), fs_cat(&dir, "\\files.idx.new")) {
        (Some(idx), Some(new)) => {
            let mut cfg = fs_cfg_lock();
            cfg.idx_path = idx;
            cfg.new_path = new;
            true
        }
        _ => false,
    }
}

/// Reads a PWSTR that belongs to COM into a String, then frees it with CoTaskMemFree.
fn fs_take_pwstr(p: PWSTR) -> String {
    // SAFETY: p is a wide string with NUL from SHGetKnownFolderPath.
    let s = unsafe { p.to_string() }.unwrap_or_default();
    // SAFETY: COM allocated p, and it is freed exactly once, here.
    unsafe { CoTaskMemFree(Some(p.0 as *const c_void)) };
    s
}

/// Fills in the folders to scan, the profile and the Recent folder. Called by fs_start before the threads run.
fn fs_roots() {
    let folders = [
        &FOLDERID_Desktop,
        &FOLDERID_Documents,
        &FOLDERID_Downloads,
        &FOLDERID_Pictures,
        &FOLDERID_Music,
        &FOLDERID_Videos,
    ];
    let mut roots: Vec<String> = Vec::new();
    for rfid in folders {
        // SAFETY: rfid points to a constant GUID; flags 0; no token (the current user).
        if let Ok(p) = unsafe { SHGetKnownFolderPath(rfid, KNOWN_FOLDER_FLAG(0), None) } {
            let s = fs_take_pwstr(p);
            // A path that would be cut is left out.
            if fs_len16(&s) < FS_PATH as usize {
                roots.push(s);
            }
        }
    }
    if roots.len() < FS_MAXROOTS {
        if let Some(od) = fs_env("OneDrive") {
            roots.push(od);
        }
    }
    let n = w12_fx_dedupe_roots(&mut roots);
    roots.truncate(n);
    let profile = fs_env("USERPROFILE").unwrap_or_default();
    let recent = fs_env("APPDATA")
        .and_then(|ad| fs_cat(&ad, "\\Microsoft\\Windows\\Recent"))
        .unwrap_or_default();
    let mut cfg = fs_cfg_lock();
    cfg.roots = roots;
    cfg.profile = profile;
    cfg.recent_dir = recent;
}

/// Makes the 33 icon slots when they don't exist yet.
fn fs_icon_ensure() {
    {
        let mut v = FS_ICON.borrow_mut();
        if v.len() != FS_ICON_SLOTS {
            v.clear();
            v.resize_with(FS_ICON_SLOTS, Icon::default);
        }
    }
    {
        let mut u = FS_ICON_USED.borrow_mut();
        if u.len() != FS_ICON_SLOTS {
            u.clear();
            u.resize(FS_ICON_SLOTS, false);
        }
    }
    {
        let mut k = FS_ICON_KEY.borrow_mut();
        if k.len() != FS_ICON_SLOTS {
            k.clear();
            k.resize(FS_ICON_SLOTS, String::new());
        }
    }
}

/// Starts the file index: paths, folders, watchers, then two threads. Calling it again does nothing. When a handle or
/// thread can't be made, fs_stop is called.
pub fn fs_start() {
    if FS_RUNNING.get() {
        return;
    }
    if !fs_init_paths() {
        return;
    }
    fs_roots();
    FS_CANCEL.store(0, Ordering::SeqCst);
    FS_SWAP.store(0, Ordering::SeqCst);
    FS_HAVE_VIEW.store(0, Ordering::SeqCst);
    FS_BUILDING.store(0, Ordering::SeqCst);
    // Before any handle is made: fs_stop can clean up when a later step fails.
    FS_RUNNING.set(true);
    // SAFETY: CreateEventW without security attributes and name; a failure becomes a null handle.
    let quit = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.unwrap_or(fs_null());
    let qev = unsafe { CreateEventW(None, false, false, PCWSTR::null()) }.unwrap_or(fs_null());
    FS_QUIT.set(quit);
    FS_QUERY_EV.set(qev);
    if quit.0.is_null() || qev.0.is_null() {
        fs_stop();
        return;
    }
    fs_icon_ensure();
    {
        let (roots, recent) = {
            let cfg = fs_cfg_lock();
            (cfg.roots.clone(), cfg.recent_dir.clone())
        };
        let mut watches = fs_watch_lock();
        if watches.len() != FS_MAXWATCH {
            watches.clear();
            watches.resize_with(FS_MAXWATCH, || SendWatch(Box::new(FsWatch::zeroed())));
        }
        for (i, root) in roots.iter().enumerate() {
            fs_watch_open(&mut watches[i].0, root, true);
        }
        if !recent.is_empty() {
            fs_watch_open(&mut watches[FS_RECENT_IDX].0, &recent, false);
        }
    }
    fs_init_due();
    // SAFETY: the thread function has the signature LPTHREAD_START_ROUTINE; lpparameter is None.
    let th_build = unsafe {
        CreateThread(None, 0, Some(fs_build_thread), None, THREAD_CREATION_FLAGS(0), None)
    }
    .ok();
    let th_search = unsafe {
        CreateThread(None, 0, Some(fs_search_thread), None, THREAD_CREATION_FLAGS(0), None)
    }
    .ok();
    FS_THREADS.set([th_build.unwrap_or(fs_null()), th_search.unwrap_or(fs_null())]);
    if th_build.is_none() || th_search.is_none() {
        fs_stop();
    }
}

/// Stops the index: cancel the build, ask the threads to end, then free everything. Called on the UI thread. When a
/// thread hasn't ended within 2 seconds, nothing is freed.
pub fn fs_stop() {
    if !FS_RUNNING.get() {
        return;
    }
    FS_CANCEL.store(1, Ordering::SeqCst);
    let quit = FS_QUIT.get();
    if !quit.0.is_null() {
        // SAFETY: quit is the event made by fs_start.
        let _ = unsafe { SetEvent(quit) };
    }
    {
        let _cs = fs_query_lock();
        FS_GEN.set(FS_GEN.get() + 1); // results still on their way become old
    }
    let threads = FS_THREADS.get();
    let mut alive = false;
    for th in threads {
        if !th.0.is_null() {
            // SAFETY: th is a thread handle made by fs_start.
            if unsafe { WaitForSingleObject(th, 2000) }.0 != WAIT_OBJECT_0.0 {
                alive = true;
            }
        }
    }
    if alive {
        return; // the thread hasn't ended: it still uses its data, so don't free it now
    }
    for th in threads {
        if !th.0.is_null() {
            // SAFETY: th is a thread handle that isn't closed yet.
            let _ = unsafe { CloseHandle(th) };
        }
    }
    FS_THREADS.set([fs_null(); 2]);
    {
        let mut watches = fs_watch_lock();
        for slot in watches.iter_mut() {
            fs_watch_close(&mut slot.0);
        }
    }
    let qev = FS_QUERY_EV.get();
    for h in [quit, qev] {
        if !h.0.is_null() {
            // SAFETY: h is an event handle made by fs_start.
            let _ = unsafe { CloseHandle(h) };
        }
    }
    FS_QUIT.set(fs_null());
    FS_QUERY_EV.set(fs_null());
    // FS_CS is a static Mutex, so there is nothing to delete.
    fs_icon_free_all();
    fs_clear_hits();
    FS_RUNNING.set(false);
}

// ---- Searching and taking results ----

/// Copies the source to dst, up to cap-1 units, then a NUL. false when it was cut.
fn fs_copy(dst: &mut [u16], src: &[u16]) -> bool {
    if dst.is_empty() {
        return false;
    }
    let cap = dst.len() - 1;
    let end = src.iter().position(|&c| c == 0).unwrap_or(src.len());
    let n = end.min(cap);
    dst[..n].copy_from_slice(&src[..n]);
    dst[n] = 0;
    end <= cap
}

/// Allocates a zeroed FsResult. Null when there is no memory.
fn fs_alloc_result() -> *mut FsResult {
    // SAFETY: FsResult only holds integers and arrays of integers, so all zero bits are valid.
    unsafe { std::alloc::alloc_zeroed(std::alloc::Layout::new::<FsResult>()) as *mut FsResult }
}

/// Frees an FsResult from fs_alloc_result. Null is ignored.
fn fs_free_result(p: *mut FsResult) {
    if !p.is_null() {
        // SAFETY: p was allocated by fs_alloc_result with FsResult's layout and hasn't been freed.
        drop(unsafe { Box::from_raw(p) });
    }
}

/// An empty view of the index.
fn fs_view_empty() -> W12FxView {
    W12FxView {
        file: fs_null(),
        map: fs_null(),
        h: std::ptr::null(),
        e: std::ptr::null(),
        pool: std::ptr::null(),
    }
}

/// Entry i of the view. i comes from a search in the index that is open.
fn fs_entry(v: &W12FxView, i: u32) -> W12FxEntry {
    // SAFETY: v.e points to the table of entries while the view is open, and i is always inside it.
    unsafe { *v.e.add(i as usize) }
}

/// A piece of the pool: len units from off.
fn fs_pool(v: &W12FxView, off: u32, len: usize) -> &[u16] {
    // SAFETY: a name and its lower-case form are stored in the pool, so off + len is inside the mapped pool while the
    // view is open.
    unsafe { std::slice::from_raw_parts(v.pool.add(off as usize), len) }
}

fn fs_flags_of(v: &W12FxView, idx: i32) -> u32 {
    u32::from(fs_entry(v, idx as u32).flags)
}

/// A plain FILE, not a folder and not an entry of Recent.
fn fs_is_file(flags: u32) -> bool {
    (flags & (W12FX_DIR | W12FX_RECENT)) == 0
}

/// Two entries with the same lower-case name.
fn fs_same_name(v: &W12FxView, a: u32, b: u32) -> bool {
    let ea = fs_entry(v, a);
    let eb = fs_entry(v, b);
    if ea.name_len != eb.name_len {
        return false;
    }
    let n = usize::from(ea.name_len);
    fs_pool(v, ea.lower, n) == fs_pool(v, eb.lower, n)
}

/// Builds the result rows for the UI (name, second line, path, flags).
fn fs_build_hits(v: &W12FxView, h: &[W12SearchHit], res: &mut FsResult) {
    let profile = fs_cfg_lock().profile.clone();
    for (row, hit) in h.iter().enumerate() {
        let idx = hit.reference as u32;
        let e = fs_entry(v, idx);
        if w12_fx_path(v, idx, &mut res.path[row]) == 0 {
            res.path[row][0] = 0;
        }
        let name = fs_pool(v, e.name, usize::from(e.name_len));
        fs_copy(&mut res.name[row], name);
        if (u32::from(e.flags) & W12FX_RECENT) != 0 {
            fs_copy(&mut res.sub[row], &to_wide_z("Recently opened"));
        } else if res.path[row][0] != 0 {
            let full = from_wide(&res.path[row]);
            w12_fx_short_parent(Some(full.as_str()), Some(profile.as_str()), &mut res.sub[row]);
        } else {
            res.sub[row][0] = 0;
        }
        res.flags[row] = u32::from(e.flags);
        res.hit[row] = *hit;
        // ref is now the row in FsResult, not the index of the entry
        res.hit[row].reference = row as i32;
    }
}

/// A FILE with the same name as an entry in Recent gets FS_RECENT_BONUS; the Recent entry is then dropped. Sorted by
/// score (highest first), then by order. Gives the number of results left.
fn fs_rank_into(v: &W12FxView, h: &mut [W12SearchHit]) -> usize {
    let n = h.len();
    for i in 0..n {
        let ai = h[i].reference as u32;
        if !fs_is_file(fs_flags_of(v, h[i].reference)) {
            continue;
        }
        for j in 0..n {
            let bj = h[j].reference as u32;
            if (fs_flags_of(v, h[j].reference) & W12FX_RECENT) != 0 && fs_same_name(v, ai, bj) {
                h[i].score += FS_RECENT_BONUS;
                break;
            }
        }
    }
    // FS_MAXHITS (20) is the limit in fs_search_once, so n is never larger.
    let mut dropped = [false; FS_MAXHITS as usize];
    for i in 0..n {
        let ai = h[i].reference as u32;
        if (fs_flags_of(v, h[i].reference) & W12FX_RECENT) == 0 {
            continue;
        }
        for j in 0..n {
            if dropped[i] {
                break;
            }
            let bj = h[j].reference as u32;
            if fs_is_file(fs_flags_of(v, h[j].reference)) && fs_same_name(v, ai, bj) {
                dropped[i] = true;
            }
        }
    }
    let mut m = 0usize;
    for i in 0..n {
        if !dropped[i] {
            h[m] = h[i]; // m is always <= i, so writing in place is safe
            m += 1;
        }
    }
    // Insertion sort: highest score first, then by order.
    for i in 1..m {
        let x = h[i];
        let mut j = i;
        while j > 0
            && (h[j - 1].score < x.score || (h[j - 1].score == x.score && h[j - 1].order > x.order))
        {
            h[j] = h[j - 1];
            j -= 1;
        }
        h[j] = x;
    }
    m
}

/// Runs one query on the open index and sends the results to the UI with WM_W12_FXHITS. Old results (the generation
/// changed) are dropped here.
fn fs_search_once(v: &W12FxView, q: &str, cap: i32, gen: i32) {
    let mut sq = W12SearchQuery::default();
    w12_search_make_query(q, &mut sq);
    let mut tmp = [W12SearchHit::default(); FS_MAXHITS as usize];
    let mut n = 0usize;
    if sq.length > 0 {
        let found = w12_fx_search(v, &sq, fs_now_ft(), &mut tmp);
        let found = (found.max(0) as usize).min(tmp.len());
        n = fs_rank_into(v, &mut tmp[..found]);
        n = n.min(cap.max(0) as usize);
    }
    let res = FsAnswer(fs_alloc_result());
    if res.0.is_null() {
        return;
    }
    // SAFETY: res is a new, zeroed FsResult held only here until it is posted.
    let r = unsafe { &mut *res.0 };
    r.r#gen = gen;
    r.n = n as i32;
    fs_build_hits(v, &tmp[..n], r);
    let fresh = {
        let _cs = fs_query_lock();
        FS_GEN.get() == gen
    };
    if fresh {
        let _ = FS_ANSWERS.post(MSG.get(), WM_W12_FXHITS, gen as usize, res);
    }
}

/// Results of one query. They are freed with this value.
pub struct FsAnswer(*mut FsResult);
// SAFETY: the only pointer to plain numbers; the search thread keeps none after sending it.
unsafe impl Send for FsAnswer {}

impl Drop for FsAnswer {
    fn drop(&mut self) {
        fs_free_result(self.0);
    }
}

/// Results on their way from the search thread to the shell window.
pub static FS_ANSWERS: aether_core::sync::Mailbox<FsAnswer> = aether_core::sync::Mailbox::new();

/// The search thread: opens the index, switches to a new one when the builder is done, and answers the latest query.
/// Ends when FS_QUIT is set (or the wait fails).
unsafe extern "system" fn fs_search_thread(_param: *mut c_void) -> u32 {
    let (idx, new_path_str) = {
        let cfg = fs_cfg_lock();
        (cfg.idx_path.clone(), cfg.new_path.clone())
    };
    let mut v = fs_view_empty();
    let mut open = w12_fx_open(&idx, &mut v);
    FS_HAVE_VIEW.store(i32::from(open), Ordering::SeqCst);
    loop {
        let hs = [FS_QUIT.get(), FS_QUERY_EV.get()];
        // SAFETY: hs holds two events made by fs_start; fs_stop closes them only after this thread ended.
        let wait = unsafe { WaitForMultipleObjects(&hs, false, INFINITE) };
        if wait.0 != WAIT_OBJECT_0.0 + 1 {
            break;
        }
        if FS_SWAP.compare_exchange(1, 0, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
            if open {
                w12_fx_close(&mut v);
            }
            FS_HAVE_VIEW.store(0, Ordering::SeqCst);
            let new_path = to_wide_z(&new_path_str);
            let idx_wide = to_wide_z(&idx);
            // SAFETY: both buffers live during the call. A failure is left alone: files.idx.new stays.
            let _ = unsafe {
                MoveFileExW(pcw(&new_path), pcw(&idx_wide), MOVEFILE_REPLACE_EXISTING)
            };
            open = w12_fx_open(&idx, &mut v);
            FS_HAVE_VIEW.store(i32::from(open), Ordering::SeqCst);
        }
        let (q, cap, gen) = {
            let qs = fs_query_lock();
            (qs.q.clone(), qs.cap, FS_GEN.get())
        };
        // An empty query, or one that starts with a NUL, isn't searched.
        if open && !q.is_empty() && !q.starts_with('\0') {
            fs_search_once(&v, &q, cap, gen);
        }
    }
    if open {
        w12_fx_close(&mut v);
    }
    FS_HAVE_VIEW.store(0, Ordering::SeqCst);
    0
}

/// The UI calls this on WM_W12_FXHITS. true when the results belong to the latest query and replaced FS_RES;
/// otherwise they are freed.
pub fn fs_accept_hits(gen: i32, mut res: FsAnswer) -> bool {
    let fresh = if FS_RUNNING.get() {
        let _cs = fs_query_lock();
        FS_GEN.get() == gen
    } else {
        false
    };
    if !fresh {
        return false;
    }
    let old = FS_RES.get();
    FS_RES.set(std::mem::replace(&mut res.0, std::ptr::null_mut()));
    fs_free_result(old);
    true
}

// ---- Keys and icons of results ----

/// ASCII A-Z to a-z, for ".lnk" and extension keys.
fn fs_ascii_lower(c: u16) -> u16 {
    if (u16::from(b'A')..=u16::from(b'Z')).contains(&c) {
        c + 32
    } else {
        c
    }
}

/// The icon key = the extension after the last dot (a separator starts over), A-Z to a-z, at most 15 units. Empty
/// without an extension.
fn fs_ext_key(path: &[u16]) -> String {
    let mut dot: Option<usize> = None;
    for (i, &c) in path.iter().enumerate() {
        if c == u16::from(b'\\') || c == u16::from(b'/') {
            dot = None; // a dot before a separator is not an extension
        } else if c == u16::from(b'.') {
            dot = Some(i);
        }
    }
    let mut key: Vec<u16> = Vec::new();
    if let Some(d) = dot {
        for &c in path[d + 1..].iter().take(15) {
            if c == 0 {
                break; // stop at a NUL
            }
            key.push(fs_ascii_lower(c));
        }
    }
    String::from_utf16_lossy(&key)
}

/// Two keys are the same when their content is.
fn fs_key_eq(a: &str, b: &str) -> bool {
    a == b
}

/// The system's icon for an extension (or folder) at px. Only attributes are used, so the file doesn't have to exist.
/// px <= 32 uses the 32 px image list, otherwise the 48 px one.
fn fs_icon_src(path: &str, folder: bool, px: i32) -> Option<IWICBitmapSource> {
    // SAFETY: SHFILEINFOW only holds integers and arrays, so all zero bits are valid.
    let mut sfi: SHFILEINFOW = unsafe { std::mem::zeroed() };
    let wide = to_wide_z(path);
    let attr = if folder { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
    // SAFETY: wide lives during the call; sfi is a valid output buffer.
    let got = unsafe {
        SHGetFileInfoW(
            pcw(&wide),
            attr,
            Some(&mut sfi as *mut SHFILEINFOW),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX | SHGFI_USEFILEATTRIBUTES,
        )
    };
    if got == 0 {
        return None;
    }
    let list: i32 = if px <= 32 { SHIL_LARGE as i32 } else { SHIL_EXTRALARGE as i32 };
    // SAFETY: SHGetImageList gives an IImageList with a reference of ours; dropping it releases that.
    let il: IImageList = unsafe { SHGetImageList::<IImageList>(list) }.ok()?;
    // SAFETY: il is valid; SHGetFileInfoW filled in sfi.iIcon above.
    let hi = unsafe { il.GetIcon(sfi.iIcon, ILD_TRANSPARENT.0) }.ok()?;
    if hi.0.is_null() {
        return None;
    }
    let src = icon_from_hicon(hi, px);
    // SAFETY: hi was made by GetIcon and is no longer used; IconFromHICON doesn't destroy it.
    let _ = unsafe { DestroyIcon(hi) };
    src
}

/// The icon of one result. Folders use FS_FOLDER_SLOT; files use one slot per extension (32 slots). Entries of Recent
/// use their target's extension (without ".lnk"). None when there is no icon or no slot is free; the caller then
/// draws a generic one. UI thread only.
pub fn fs_icon(path: &str, flags: u32, px: i32) -> Option<IWICBitmapSource> {
    fs_icon_ensure();
    if px != FS_ICON_PX.get() {
        fs_icon_free_all();
        FS_ICON_PX.set(px);
    }
    // a path that doesn't fit (cap-1 units) has no icon.
    if fs_len16(path) >= FS_PATH as usize {
        return None;
    }
    let mut units: Vec<u16> = path.encode_utf16().collect();
    if (flags & W12FX_RECENT) != 0 && units.len() >= 4 {
        let lnk: Vec<u16> = ".lnk".encode_utf16().collect();
        let start = units.len() - 4;
        let is_lnk = units[start..]
            .iter()
            .zip(lnk.iter())
            .all(|(&a, &b)| fs_ascii_lower(a) == b);
        if is_lnk {
            units.truncate(start);
        }
    }
    let full = String::from_utf16_lossy(&units);
    if (flags & W12FX_DIR) != 0 {
        let mut icon = FS_ICON.borrow_mut();
        let mut used = FS_ICON_USED.borrow_mut();
        let mut keys = FS_ICON_KEY.borrow_mut();
        if !used[FS_FOLDER_SLOT] {
            used[FS_FOLDER_SLOT] = true;
            keys[FS_FOLDER_SLOT].clear();
            icon[FS_FOLDER_SLOT] = Icon::default();
            icon[FS_FOLDER_SLOT].src = fs_icon_src(&full, true, px);
        }
        return icon[FS_FOLDER_SLOT].src.clone();
    }
    let key = fs_ext_key(&units);
    let mut icon = FS_ICON.borrow_mut();
    let mut used = FS_ICON_USED.borrow_mut();
    let mut keys = FS_ICON_KEY.borrow_mut();
    for i in 0..FS_FOLDER_SLOT {
        if used[i] && fs_key_eq(&keys[i], &key) {
            // a missing icon is remembered too, so that it isn't tried again
            return icon[i].src.clone();
        }
    }
    for i in 0..FS_FOLDER_SLOT {
        if used[i] {
            continue;
        }
        used[i] = true;
        keys[i] = key.clone(); // FsCopy(g_fsIconKey[i], 16, key): key <= 15 unit
        icon[i] = Icon::default();
        icon[i].src = fs_icon_src(&full, false, px);
        return icon[i].src.clone();
    }
    None // no slot is free: use the generic icon
}

/// Frees all icons, on fs_stop or when the icon size changes.
pub fn fs_icon_free_all() {
    let mut icon = FS_ICON.borrow_mut();
    let mut used = FS_ICON_USED.borrow_mut();
    let mut keys = FS_ICON_KEY.borrow_mut();
    let n = icon.len().min(used.len()).min(keys.len());
    for i in 0..n {
        if used[i] {
            icon_free(&mut icon[i]);
        }
        icon[i] = Icon::default();
        used[i] = false;
        keys[i].clear();
    }
    FS_ICON_PX.set(0);
}
