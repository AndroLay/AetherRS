//! High-performance, bounded, asynchronous icon pipeline for AetherRS File Explorer (O1).
//!
//! Solves the major Explorer icon bottlenecks:
//! 1. Calls `shell32!FileIconInit(TRUE)` (ordinal 660) once on startup so Windows' system image-list
//!    icon cache is fully initialized even in `AetherRS only` mode (without `explorer.exe`).
//! 2. Never performs expensive `.exe`/`.msi`/`.lnk`/`.ico` shell icon extraction synchronously on the UI thread.
//! 3. Uses a bounded LRU cache keyed by `(identity, mtime, size, assoc_epoch, is_dir)`:
//!    - Embedded-icon files (`.exe`, `.msi`, `.lnk`, `.ico`, `.cur`, `.scr`, `.appref-ms`) key on full path + mtime + size.
//!    - All other files share a fast extension key `(ext, assoc_epoch)` so thousands of `.txt`/`.rs`/`.pdf` files extract once.
//! 4. Coalesces concurrent requests for identical keys (`in_flight`), cancels stale folder generations on navigation,
//!    prioritizes visible viewport items (LIFO stack), and bounds background work to 2 COM-initialized worker threads.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};

use windows::core::PCSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Shell::{
    SHGetFileInfoW, SHFILEINFOW, SHGFI_SMALLICON, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES,
};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::wide::{pcw, to_wide_z};

/// Notification posted to a window when one or more background icon extractions complete.
pub const WM_ICON_READY: u32 = WM_APP + 0x51;

const MAX_CACHE_ENTRIES: usize = 2048;
const MAX_PENDING_JOBS: usize = 256;
const WORKER_COUNT: usize = 2;

static FILE_ICON_INIT_DONE: AtomicBool = AtomicBool::new(false);
static ASSOC_EPOCH: AtomicU64 = AtomicU64::new(1);
static NAV_GEN: AtomicU64 = AtomicU64::new(1);
static SYS_HIML: AtomicIsize = AtomicIsize::new(0);

/// Initialize Windows' per-process system icon cache (`shell32.dll` ordinal `660` = `FileIconInit`).
/// Essential when running without `explorer.exe` (`AetherRS only`) so system image lists and `.exe`/`.msi`
/// icon extraction use the full shell icon cache instead of slow fallback paths.
pub fn init_shell_icon_cache() {
    if FILE_ICON_INIT_DONE.swap(true, Ordering::SeqCst) {
        return;
    }
    // SAFETY: calls documented Shell32 ordinal 660 `BOOL WINAPI FileIconInit(BOOL fRestoreCache)`.
    unsafe {
        let name = to_wide_z("shell32.dll");
        let h = GetModuleHandleW(pcw(&name))
            .ok()
            .or_else(|| LoadLibraryW(pcw(&name)).ok());
        if let Some(hmod) = h {
            if let Some(proc_fn) = GetProcAddress(hmod, PCSTR(660usize as *const u8)) {
                let f: extern "system" fn(i32) -> i32 = std::mem::transmute(proc_fn);
                let _ = f(1);
            }
        }
    }
    // Warm up the small system image list handle and generic placeholders once.
    let _ = system_image_list();
}

/// Returns the cached small system image list handle (`HIMAGELIST` as `isize`).
pub fn system_image_list() -> isize {
    let existing = SYS_HIML.load(Ordering::Relaxed);
    if existing != 0 {
        return existing;
    }
    let w = to_wide_z("file");
    let mut sfi = SHFILEINFOW::default();
    // SAFETY: valid wide string and stack SHFILEINFOW.
    let h = unsafe {
        SHGetFileInfoW(
            pcw(&w),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES,
        )
    } as isize;
    if h != 0 {
        SYS_HIML.store(h, Ordering::Relaxed);
    }
    h
}

/// Returns true if `ext_lower` (with leading dot, e.g. `".exe"`) has per-file embedded icons
/// rather than a shared extension icon.
pub fn has_embedded_icon(ext_lower: &str) -> bool {
    matches!(
        ext_lower,
        ".exe" | ".msi" | ".lnk" | ".ico" | ".cur" | ".ani" | ".scr" | ".cpl" | ".appref-ms" | ".url"
    )
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct IconCacheKey {
    pub identity: String,
    pub mtime_secs: u64,
    pub file_size: u64,
    pub assoc_epoch: u64,
    pub is_dir: bool,
}

impl IconCacheKey {
    /// Build a cache key that shares extension icons for ordinary file types and tracks
    /// `(path, mtime, size)` for files with unique embedded icons (`.exe`, `.msi`, `.lnk`, `.ico`, etc.).
    pub fn for_path(full_path: &Path, is_dir: bool, mtime_secs: u64, file_size: u64) -> Self {
        let epoch = ASSOC_EPOCH.load(Ordering::Relaxed);
        if is_dir {
            return Self {
                identity: ":dir".to_string(),
                mtime_secs: 0,
                file_size: 0,
                assoc_epoch: epoch,
                is_dir: true,
            };
        }
        let ext = full_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{}", e.to_ascii_lowercase()))
            .unwrap_or_else(|| ".file".to_string());
        if has_embedded_icon(&ext) {
            Self {
                identity: full_path.to_string_lossy().to_ascii_lowercase(),
                mtime_secs,
                file_size,
                assoc_epoch: epoch,
                is_dir: false,
            }
        } else {
            Self {
                identity: ext,
                mtime_secs: 0,
                file_size: 0,
                assoc_epoch: epoch,
                is_dir: false,
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IconMetrics {
    pub cache_hits: u64,
    pub cache_misses: u64,
    pub extractions: u64,
    pub deduped: u64,
    pub cancelled: u64,
    pub entries: usize,
}

struct Job {
    key: IconCacheKey,
    full_path: String,
    embedded: bool,
    gen: u64,
    notify_hwnd: isize,
}

struct CacheInner {
    map: HashMap<IconCacheKey, i32>,
    lru: VecDeque<IconCacheKey>,
    in_flight: HashSet<IconCacheKey>,
    queue: Vec<Job>, // LIFO stack so newest viewport requests win
    metrics: IconMetrics,
    placeholder_file: Option<i32>,
    placeholder_exe: Option<i32>,
    placeholder_dir: Option<i32>,
}

impl CacheInner {
    fn new() -> Self {
        Self {
            map: HashMap::with_capacity(256),
            lru: VecDeque::with_capacity(256),
            in_flight: HashSet::with_capacity(64),
            queue: Vec::with_capacity(64),
            metrics: IconMetrics::default(),
            placeholder_file: None,
            placeholder_exe: None,
            placeholder_dir: None,
        }
    }

    fn insert_lru(&mut self, key: IconCacheKey, idx: i32) {
        if self.map.contains_key(&key) {
            self.map.insert(key, idx);
            return;
        }
        while self.map.len() >= MAX_CACHE_ENTRIES {
            if let Some(old) = self.lru.pop_front() {
                self.map.remove(&old);
            } else {
                break;
            }
        }
        self.lru.push_back(key.clone());
        self.map.insert(key, idx);
        self.metrics.entries = self.map.len();
    }
}

struct Pipeline {
    state: Mutex<CacheInner>,
    cv: Condvar,
}

static PIPELINE: OnceLock<Pipeline> = OnceLock::new();

fn pipeline() -> &'static Pipeline {
    PIPELINE.get_or_init(|| {
        let p = Pipeline {
            state: Mutex::new(CacheInner::new()),
            cv: Condvar::new(),
        };
        for i in 0..WORKER_COUNT {
            let _ = std::thread::Builder::new()
                .name(format!("aether-icon-{i}"))
                .stack_size(256 * 1024)
                .spawn(worker_loop);
        }
        p
    })
}

fn extract_sys_icon_sync(target: &str, is_dir: bool, embedded: bool) -> (i32, isize) {
    let w = to_wide_z(target);
    let attrs = if is_dir { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
    let flags = if embedded {
        SHGFI_SYSICONINDEX | SHGFI_SMALLICON
    } else {
        SHGFI_SYSICONINDEX | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES
    };
    let mut sfi = SHFILEINFOW::default();
    // SAFETY: valid wide string and stack SHFILEINFOW; runs on COM-initialized worker thread.
    let himl = unsafe {
        SHGetFileInfoW(
            pcw(&w),
            attrs,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            flags,
        )
    } as isize;
    if himl != 0 {
        (sfi.iIcon, himl)
    } else {
        (-1, 0)
    }
}

fn worker_loop() {
    // SAFETY: initialize COM STA once for the lifetime of this worker thread.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let p = pipeline();
    loop {
        let job = {
            let mut g = p.state.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(j) = g.queue.pop() {
                    break j;
                }
                g = p.cv.wait(g).unwrap_or_else(|e| e.into_inner());
            }
        };
        let cur_gen = NAV_GEN.load(Ordering::Relaxed);
        if job.gen != cur_gen {
            let mut g = p.state.lock().unwrap_or_else(|e| e.into_inner());
            g.in_flight.remove(&job.key);
            g.metrics.cancelled += 1;
            continue;
        }
        let target = if job.key.is_dir {
            "folder".to_string()
        } else if job.embedded {
            job.full_path.clone()
        } else {
            // O5: Ensure displayed file icon matches the actual default handler (including AetherRS Always overrides).
            let resolved = crate::aether_settings::model::default_apps::resolve_extension(&job.key.identity);
            if resolved.from_aether_override && !resolved.exe_path.is_empty() && Path::new(&resolved.exe_path).is_file() {
                resolved.exe_path
            } else {
                job.key.identity.clone()
            }
        };
        let use_real_file = job.embedded || (!job.key.is_dir && target != job.key.identity);
        let (icon_idx, himl) = extract_sys_icon_sync(&target, job.key.is_dir, use_real_file);
        if himl != 0 && SYS_HIML.load(Ordering::Relaxed) == 0 {
            SYS_HIML.store(himl, Ordering::Relaxed);
        }
        {
            let mut g = p.state.lock().unwrap_or_else(|e| e.into_inner());
            g.in_flight.remove(&job.key);
            g.metrics.extractions += 1;
            g.insert_lru(job.key, icon_idx);
        }
        if job.notify_hwnd != 0 && job.gen == NAV_GEN.load(Ordering::Relaxed) {
            let hwnd = HWND(job.notify_hwnd as *mut _);
            // SAFETY: best-effort repaint notification; harmless if window already closed.
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_ICON_READY, WPARAM(0), LPARAM(0));
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
    }
    #[allow(unreachable_code)]
    if com {
        // SAFETY: pairs with CoInitializeEx above.
        unsafe { CoUninitialize() };
    }
}

fn placeholder_index(g: &mut CacheInner, is_dir: bool, embedded: bool) -> i32 {
    if is_dir {
        *g.placeholder_dir.get_or_insert_with(|| extract_sys_icon_sync("folder", true, false).0)
    } else if embedded {
        *g.placeholder_exe.get_or_insert_with(|| extract_sys_icon_sync(".exe", false, false).0)
    } else {
        *g.placeholder_file.get_or_insert_with(|| extract_sys_icon_sync(".file", false, false).0)
    }
}

/// Non-blocking UI-thread lookup: returns the cached system icon index immediately if available,
/// or queues an asynchronous viewport-prioritized extraction and returns a fast placeholder index.
pub fn request_sys_icon(full_path: &Path, is_dir: bool, mtime_secs: u64, file_size: u64, notify_hwnd: HWND) -> i32 {
    let key = IconCacheKey::for_path(full_path, is_dir, mtime_secs, file_size);
    let embedded = !is_dir
        && full_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{}", e.to_ascii_lowercase()))
            .is_some_and(|e| has_embedded_icon(&e));
    let p = pipeline();
    let mut g = p.state.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&idx) = g.map.get(&key) {
        g.metrics.cache_hits += 1;
        return idx;
    }
    g.metrics.cache_misses += 1;
    let ph = placeholder_index(&mut g, is_dir, embedded);
    if g.in_flight.contains(&key) {
        g.metrics.deduped += 1;
        return ph;
    }
    if g.queue.len() >= MAX_PENDING_JOBS {
        // Drop oldest off-viewport request to keep memory and latency strictly bounded.
        let dropped = g.queue.remove(0);
        g.in_flight.remove(&dropped.key);
        g.metrics.cancelled += 1;
    }
    g.in_flight.insert(key.clone());
    g.queue.push(Job {
        key,
        full_path: full_path.to_string_lossy().into_owned(),
        embedded,
        gen: NAV_GEN.load(Ordering::Relaxed),
        notify_hwnd: notify_hwnd.0 as isize,
    });
    drop(g);
    p.cv.notify_one();
    ph
}

/// Cancel pending extractions from a previous directory/search query.
pub fn cancel_pending() {
    NAV_GEN.fetch_add(1, Ordering::SeqCst);
    if let Some(p) = PIPELINE.get() {
        let mut g = p.state.lock().unwrap_or_else(|e| e.into_inner());
        let dropped = g.queue.len() as u64;
        g.queue.clear();
        g.in_flight.clear();
        g.metrics.cancelled += dropped;
    }
}

/// Invalidate cached icons when file associations, Default Apps, or icon themes change (O1 / O5).
pub fn bump_assoc_epoch() {
    ASSOC_EPOCH.fetch_add(1, Ordering::SeqCst);
    NAV_GEN.fetch_add(1, Ordering::SeqCst);
    if let Some(p) = PIPELINE.get() {
        let mut g = p.state.lock().unwrap_or_else(|e| e.into_inner());
        g.map.clear();
        g.lru.clear();
        g.in_flight.clear();
        g.queue.clear();
        g.metrics.entries = 0;
    }
}

/// Snapshot current pipeline metrics for benchmarks and diagnostics.
pub fn metrics() -> IconMetrics {
    pipeline().state.lock().unwrap_or_else(|e| e.into_inner()).metrics
}

/// Synchronous bounded LRU lookup helper for deterministic unit tests and benchmarks (no background race).
pub fn cache_insert_for_test(key: IconCacheKey, idx: i32) {
    let p = pipeline();
    let mut g = p.state.lock().unwrap_or_else(|e| e.into_inner());
    g.insert_lru(key, idx);
}
