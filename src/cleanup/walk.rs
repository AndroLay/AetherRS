//! Reading folders quickly: several at the same time, and each with as few questions to Windows as possible.

use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW, FIND_FIRST_EX_LARGE_FETCH, WIN32_FIND_DATAW};

const FOLDER: u32 = 0x10;
const LINK: u32 = 0x400; // FILE_ATTRIBUTE_REPARSE_POINT
/// FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: in the cloud, takes no room here.
const ONLINE: u32 = 0x40_0000;

pub struct Entry {
    pub name: String,
    pub bytes: u64,
    /// When it was last written, as Windows counts: steps of 100 ns.
    pub written: u64,
    pub folder: bool,
    /// Leads somewhere else. What is there belongs to somebody else.
    pub link: bool,
    pub online: bool,
}

/// Everything in one folder. A folder that can't be read is empty.
pub fn list(dir: &Path, tell: &mut dyn FnMut(Entry)) {
    use std::os::windows::ffi::OsStrExt;
    let mut p: Vec<u16> = dir.as_os_str().encode_wide().collect();
    // Long paths need the prefix, and only full ones may have it.
    if p.get(1) == Some(&(b':' as u16)) {
        p.iter_mut().filter(|c| **c == b'/' as u16).for_each(|c| *c = b'\\' as u16);
        p.splice(0..0, r"\\?\".encode_utf16());
    }
    if p.last() != Some(&(b'\\' as u16)) {
        p.push(b'\\' as u16);
    }
    p.extend([b'*' as u16, 0]);
    let mut d = WIN32_FIND_DATAW::default();
    // SAFETY: the text ends with a zero, the structure lives for the calls, and the handle is closed once.
    unsafe {
        let Ok(h) = FindFirstFileExW(PCWSTR(p.as_ptr()), FindExInfoBasic, &mut d as *mut _ as *mut _, FindExSearchNameMatch, None, FIND_FIRST_EX_LARGE_FETCH) else { return };
        loop {
            let n = d.cFileName.iter().position(|c| *c == 0).unwrap_or(d.cFileName.len());
            let name = &d.cFileName[..n];
            if name != [b'.' as u16] && name != [b'.' as u16; 2] {
                let a = d.dwFileAttributes;
                tell(Entry {
                    name: String::from_utf16_lossy(name),
                    bytes: (d.nFileSizeHigh as u64) << 32 | d.nFileSizeLow as u64,
                    written: (d.ftLastWriteTime.dwHighDateTime as u64) << 32 | d.ftLastWriteTime.dwLowDateTime as u64,
                    folder: a & FOLDER != 0,
                    link: a & LINK != 0 && a & ONLINE == 0,
                    online: a & ONLINE != 0,
                });
            }
            if FindNextFileW(h, &mut d).is_err() {
                break;
            }
        }
        let _ = FindClose(h);
    }
}

/// Works through `todo` with several threads; what `work` puts into its list is done as well. Each thread has a state of
/// its own, and all of them come back. It gives way to what the user is doing.
pub fn pool<T: Send, S: Send>(todo: Vec<T>, state: &(dyn Fn() -> S + Sync), work: &(dyn Fn(T, &mut S, &mut Vec<T>) + Sync)) -> Vec<S> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 8);
    // What is waiting, and how many threads are at work and may still add something.
    let shared = (Mutex::new((todo, threads)), Condvar::new());
    std::thread::scope(|s| {
        let all: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    // SAFETY: only changes this thread.
                    unsafe {
                        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
                        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                    }
                    let (queue, wake) = &shared;
                    let mut mine = Vec::new();
                    let mut st = state();
                    loop {
                        let next = mine.pop().or_else(|| {
                            let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
                            if let Some(t) = q.0.pop() {
                                return Some(t);
                            }
                            q.1 -= 1;
                            loop {
                                if q.1 == 0 {
                                    wake.notify_all();
                                    return None;
                                }
                                q = wake.wait(q).unwrap_or_else(|e| e.into_inner());
                                if let Some(t) = q.0.pop() {
                                    q.1 += 1;
                                    return Some(t);
                                }
                            }
                        });
                        let Some(t) = next else { return st };
                        // One folder that goes wrong must not leave the others waiting.
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(t, &mut st, &mut mine)));
                        if mine.len() > 1 {
                            let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
                            if q.0.len() < threads {
                                // The oldest ones have the most below them.
                                let half = mine.len() / 2;
                                q.0.extend(mine.drain(..half));
                                wake.notify_all();
                            }
                        }
                    }
                })
            })
            .collect();
        all.into_iter().filter_map(|t| t.join().ok()).collect()
    })
}

/// Bytes and files below each of these places, all read together. A file counts when `counts` says so.
pub fn sizes(places: &[PathBuf], counts: &(dyn Fn(usize, &Entry) -> bool + Sync)) -> Vec<(u64, u64)> {
    let start = places.iter().enumerate().filter(|p| p.1.is_dir()).map(|(i, p)| (i, p.clone())).collect();
    let parts = pool(start, &|| vec![(0u64, 0u64); places.len()], &|(i, dir): (usize, PathBuf), sum: &mut Vec<(u64, u64)>, more| {
        list(&dir, &mut |e| {
            if e.folder {
                if !e.link {
                    more.push((i, dir.join(&e.name)));
                }
            } else if !e.online && !e.link && counts(i, &e) {
                sum[i].0 += e.bytes;
                sum[i].1 += 1;
            }
        });
    });
    parts.into_iter().fold(vec![(0, 0); places.len()], |mut a, b| {
        a.iter_mut().zip(b).for_each(|(x, y)| (x.0, x.1) = (x.0 + y.0, x.1 + y.1));
        a
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_counted_once() {
        let d = std::env::temp_dir().join(format!("aether-walk-{}", std::process::id()));
        for i in 0..40 {
            let p = d.join(format!("a{}", i % 5)).join(format!("b{i}"));
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(p.join("one.txt"), vec![0; i]).unwrap();
            std::fs::write(p.join("two.log"), b"12345").unwrap();
        }
        let s = sizes(&[d.clone(), d.join("a1"), d.join("not there")], &|_, e| !e.name.ends_with(".log"));
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(s[0], ((0..40).sum::<u64>(), 40));
        assert_eq!(s[1].1, 8);
        assert_eq!(s[2], (0, 0));
    }
}
