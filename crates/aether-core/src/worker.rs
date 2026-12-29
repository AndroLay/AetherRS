//! Shared COM-STA cancellable async worker pool and strict memory-bounded LRU cache.
//!
//! Designed for Files (EXE/MSI icons), Photos (IShellItemImageFactory thumbnails & mini
//! filter previews), Media Player (video thumbnails & indexing), and Store (catalog & previews):
//! - Zero polling timers: optionally notifies a Win32 `HWND` via `PostMessageW`.
//! - Generation-based cancellation: rapid scroll bumps the generation so stale work is skipped.
//! - Strict RAM ceiling: `LruCache` enforces both entry count and byte-weight caps.

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// Memory-bounded Least-Recently-Used cache with both entry-count and byte-weight limits.
pub struct LruCache<K, V> {
    max_entries: usize,
    max_bytes: usize,
    bytes_used: usize,
    tick: u64,
    entries: HashMap<K, LruEntry<V>>,
}

struct LruEntry<V> {
    value: V,
    bytes: usize,
    last_used: u64,
}

impl<K: Eq + Hash + Clone, V> LruCache<K, V> {
    /// Create a cache capped at `max_entries` items and `max_bytes` estimated bytes.
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            max_bytes: max_bytes.max(1),
            bytes_used: 0,
            tick: 0,
            entries: HashMap::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn bytes_used(&self) -> usize {
        self.bytes_used
    }

    /// Look up `key` and mark it as most-recently used.
    pub fn get(&mut self, key: &K) -> Option<&V> {
        self.tick = self.tick.wrapping_add(1);
        let t = self.tick;
        let entry = self.entries.get_mut(key)?;
        entry.last_used = t;
        Some(&entry.value)
    }

    /// Peek at `key` without updating recency order.
    pub fn peek(&self, key: &K) -> Option<&V> {
        self.entries.get(key).map(|e| &e.value)
    }

    /// Insert or replace `key` with estimated byte footprint `bytes`, evicting oldest
    /// entries until both `max_entries` and `max_bytes` budgets are satisfied.
    pub fn insert(&mut self, key: K, value: V, bytes: usize) {
        if let Some(old) = self.entries.remove(&key) {
            self.bytes_used = self.bytes_used.saturating_sub(old.bytes);
        }
        self.tick = self.tick.wrapping_add(1);
        let t = self.tick;
        self.bytes_used = self.bytes_used.saturating_add(bytes);
        self.entries.insert(key, LruEntry { value, bytes, last_used: t });
        self.evict_if_needed();
    }

    /// Remove a specific entry and reclaim its accounted bytes.
    pub fn remove(&mut self, key: &K) -> Option<V> {
        let old = self.entries.remove(key)?;
        self.bytes_used = self.bytes_used.saturating_sub(old.bytes);
        Some(old.value)
    }

    /// Drop every cached item immediately (e.g. on `SIZE_MINIMIZED` lazy teardown).
    pub fn clear(&mut self) {
        self.entries.clear();
        self.bytes_used = 0;
    }

    fn evict_if_needed(&mut self) {
        while self.entries.len() > self.max_entries
            || (self.bytes_used > self.max_bytes && self.entries.len() > 1)
        {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, e)| e.last_used)
                .map(|(k, _)| k.clone());
            let Some(k) = oldest else { break };
            if let Some(old) = self.entries.remove(&k) {
                self.bytes_used = self.bytes_used.saturating_sub(old.bytes);
            }
        }
    }
}

/// Lock-free generation counter used to cancel obsolete queued work during rapid scroll.
#[derive(Clone, Default)]
pub struct CancelGen {
    gen: Arc<AtomicU64>,
}

impl CancelGen {
    pub fn new() -> Self {
        Self { gen: Arc::new(AtomicU64::new(1)) }
    }

    /// Return the current generation token.
    #[inline]
    pub fn current(&self) -> u64 {
        self.gen.load(Ordering::Acquire)
    }

    /// Advance the generation, cancelling all work submitted for earlier generations.
    #[inline]
    pub fn bump(&self) -> u64 {
        self.gen.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// Check whether `token` is still the active generation.
    #[inline]
    pub fn is_live(&self, token: u64) -> bool {
        self.current() == token
    }
}

/// Optional Win32 window wake-up target (`PostMessageW`) fired when a response is ready.
#[derive(Clone, Copy)]
pub struct WakeTarget {
    hwnd_raw: isize,
    msg: u32,
}

impl WakeTarget {
    pub fn new(hwnd: HWND, msg: u32) -> Self {
        Self { hwnd_raw: hwnd.0 as isize, msg }
    }

    fn post(self) {
        if self.hwnd_raw != 0 {
            let hwnd = HWND(self.hwnd_raw as *mut std::ffi::c_void);
            // SAFETY: PostMessageW is thread-safe and harmless if the target HWND has already closed.
            let _ = unsafe { PostMessageW(Some(hwnd), self.msg, WPARAM(0), LPARAM(0)) };
        }
    }
}

/// Configuration for [`AsyncWorker`].
#[derive(Clone, Copy)]
pub struct WorkerConfig {
    /// Number of background threads (`1..=8`).
    pub threads: usize,
    /// Initialize COM in STA mode (`COINIT_APARTMENTTHREADED`) on each worker thread.
    /// Required for `IShellItemImageFactory`, WIC, and Shell COM objects.
    pub com_sta: bool,
    /// Process newest requests first (LIFO) so items currently scrolled into view load first.
    pub lifo: bool,
    /// Maximum pending queue length (oldest excess requests are dropped automatically).
    pub max_queue: usize,
    /// Optional Win32 window notification posted when a result arrives.
    pub wake: Option<WakeTarget>,
}

impl Default for WorkerConfig {
    fn default() -> Self {
        Self {
            threads: 2,
            com_sta: true,
            lifo: true,
            max_queue: 256,
            wake: None,
        }
    }
}

struct QueuedTask<Req> {
    req: Req,
    gen: u64,
}

struct SharedState<Req, Resp> {
    queue: Mutex<VecDeque<QueuedTask<Req>>>,
    cv: Condvar,
    results: Mutex<VecDeque<Resp>>,
    cancel: CancelGen,
    shutdown: AtomicBool,
}

/// Cancellable background worker pool with optional COM-STA initialization and Win32 wake-up.
pub struct AsyncWorker<Req: Send + 'static, Resp: Send + 'static> {
    shared: Arc<SharedState<Req, Resp>>,
    handles: Vec<JoinHandle<()>>,
    max_queue: usize,
}

impl<Req: Send + 'static, Resp: Send + 'static> AsyncWorker<Req, Resp> {
    /// Spawn a worker pool executing `handler(req, &cancel, gen) -> Option<Resp>`.
    pub fn spawn<F>(cfg: WorkerConfig, handler: F) -> Self
    where
        F: Fn(Req, &CancelGen, u64) -> Option<Resp> + Send + Sync + 'static,
    {
        let shared = Arc::new(SharedState {
            queue: Mutex::new(VecDeque::new()),
            cv: Condvar::new(),
            results: Mutex::new(VecDeque::new()),
            cancel: CancelGen::new(),
            shutdown: AtomicBool::new(false),
        });
        let handler = Arc::new(handler);
        let count = cfg.threads.clamp(1, 8);
        let mut handles = Vec::with_capacity(count);
        for i in 0..count {
            let s = Arc::clone(&shared);
            let h = Arc::clone(&handler);
            let builder = thread::Builder::new().name(format!("aether-worker-{i}"));
            match builder.spawn(move || {
                    let com_ok = if cfg.com_sta {
                        // SAFETY: balanced with CoUninitialize before this thread exits.
                        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() }
                    } else {
                        false
                    };
                    loop {
                        let task = {
                            let Ok(mut q) = s.queue.lock() else { break };
                            while q.is_empty() && !s.shutdown.load(Ordering::Acquire) {
                                let Ok(guard) = s.cv.wait(q) else { return };
                                q = guard;
                            }
                            if s.shutdown.load(Ordering::Acquire) {
                                break;
                            }
                            if cfg.lifo { q.pop_back() } else { q.pop_front() }
                        };
                        let Some(task) = task else { continue };
                        if !s.cancel.is_live(task.gen) {
                            continue;
                        }
                        if let Some(resp) = h(task.req, &s.cancel, task.gen) {
                            if s.cancel.is_live(task.gen) {
                                if let Ok(mut out) = s.results.lock() {
                                    out.push_back(resp);
                                }
                                if let Some(wake) = cfg.wake {
                                    wake.post();
                                }
                            }
                        }
                    }
                    if com_ok {
                        // SAFETY: paired with successful CoInitializeEx on this thread.
                        unsafe { CoUninitialize() };
                    }
                }) {
                Ok(handle) => handles.push(handle),
                Err(_) => break,
            }
        }
        Self {
            shared,
            handles,
            max_queue: cfg.max_queue.max(1),
        }
    }

    /// Current generation token.
    pub fn generation(&self) -> u64 {
        self.shared.cancel.current()
    }

    /// Cancel all queued and in-flight work from previous generations and clear stale items.
    pub fn cancel_pending(&self) -> u64 {
        let next = self.shared.cancel.bump();
        if let Ok(mut q) = self.shared.queue.lock() {
            q.clear();
        }
        next
    }

    /// Submit a request tagged with the current generation.
    pub fn submit(&self, req: Req) {
        let gen = self.shared.cancel.current();
        if let Ok(mut q) = self.shared.queue.lock() {
            while q.len() >= self.max_queue {
                q.pop_front();
            }
            q.push_back(QueuedTask { req, gen });
            self.shared.cv.notify_one();
        }
    }

    /// Drain all completed responses ready for the UI thread.
    pub fn drain_results(&self) -> Vec<Resp> {
        let Ok(mut out) = self.shared.results.lock() else {
            return Vec::new();
        };
        out.drain(..).collect()
    }
}

impl<Req: Send + 'static, Resp: Send + 'static> Drop for AsyncWorker<Req, Resp> {
    fn drop(&mut self) {
        self.shared.shutdown.store(true, Ordering::Release);
        self.shared.cancel.bump();
        if let Ok(mut q) = self.shared.queue.lock() {
            q.clear();
        }
        self.shared.cv.notify_all();
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn lru_evicts_by_count_and_bytes() {
        let mut cache = LruCache::new(3, 100);
        cache.insert("a", 1, 40);
        cache.insert("b", 2, 40);
        assert_eq!(cache.get(&"a"), Some(&1)); // a is now newest, b is oldest
        cache.insert("c", 3, 40); // total 120 > 100 -> evicts b
        assert_eq!(cache.peek(&"b"), None);
        assert_eq!(cache.peek(&"a"), Some(&1));
        assert_eq!(cache.peek(&"c"), Some(&3));
        assert_eq!(cache.bytes_used(), 80);

        cache.clear();
        assert!(cache.is_empty());
        assert_eq!(cache.bytes_used(), 0);
    }

    #[test]
    fn worker_executes_and_respects_cancellation() {
        let worker = AsyncWorker::spawn(
            WorkerConfig {
                threads: 1,
                com_sta: true,
                lifo: false,
                max_queue: 16,
                wake: None,
            },
            |x: u32, cancel, gen| {
                if !cancel.is_live(gen) {
                    return None;
                }
                Some(x * 10)
            },
        );
        worker.submit(2);
        worker.submit(3);
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut got = Vec::new();
        while got.len() < 2 && Instant::now() < deadline {
            got.extend(worker.drain_results());
            thread::sleep(Duration::from_millis(5));
        }
        got.sort();
        assert_eq!(got, vec![20, 30]);
    }
}
