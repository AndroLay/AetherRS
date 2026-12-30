//! Reads folders: what is in one, and a whole tree on several threads.

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use aether_core::wide::{pcw, to_wide_z};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_ID_BOTH_DIR_INFO, FILE_ID_EXTD_DIR_INFO, FILE_ID_INFO, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FileIdBothDirectoryInfo, FileIdExtdDirectoryInfo, FileIdInfo,
    GetFileInformationByHandle, GetFileInformationByHandleEx, OPEN_EXISTING, SYNCHRONIZE,
};

use super::{BULK, File, MAX_FILES, join, minutes, pack_size};
use crate::query::{is_bulk, is_noise};

pub(super) fn ft(f: FILETIME) -> u64 {
    (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64
}

/// What is in one folder right now.
#[derive(Default, Debug)]
pub(super) struct Listing {
    pub(super) frn: u64,
    pub(super) date: u64,
    /// (name, NTFS number) of the folders to go into.
    pub(super) dirs: Vec<(String, u64)>,
    pub(super) names: String,
    /// End of the name in `names`, size.
    pub(super) files: Vec<File>,
}

pub(super) fn open_dir(path: &str, access: u32) -> Option<HANDLE> {
    let w = to_wide_z(&long(path));
    // SAFETY: a NUL-terminated path; the caller closes the handle.
    unsafe { CreateFileW(pcw(&w), access, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None) }.ok()
}

/// Paths over 260 characters need the prefix.
pub(super) fn long(path: &str) -> String {
    if path.len() < 240 || path.starts_with(r"\\") { path.to_string() } else { format!(r"\\?\{path}") }
}

/// Is this top folder of a drive left out? Windows itself is never what people look for.
fn skip_top(name: &str) -> bool {
    ["windows", "windows.old", "recovery", "msocache", "$windows.~bt", "$windows.~ws", "$winreagent", "$sysreset"].iter().any(|n| name.eq_ignore_ascii_case(n))
}

/// Stores of packages and caches: hundreds of thousands of files nobody looks for by name. The folder itself is
/// listed, not what is in it. A search in that folder still reads it.
fn closed(name: &str) -> bool {
    [
        "site-packages", "__pycache__", ".cargo", ".rustup", ".gradle", ".npm", ".nuget", ".pnpm-store", ".pnpm", ".venv", "venv", "cache_data",
        "cachestorage", "rbx-storage",
    ]
    .iter()
    .any(|n| name.eq_ignore_ascii_case(n))
        || name.len() >= 5 && name.is_char_boundary(name.len() - 5) && name[name.len() - 5..].eq_ignore_ascii_case("cache")
}

pub(super) fn bulk_name(name: &str) -> bool {
    is_bulk(name) || ["program files", "program files (x86)", "programdata"].iter().any(|n| name.eq_ignore_ascii_case(n))
}

/// A number of 128 bits in the room of one with 64. Those of NTFS stay as they are.
pub(super) fn short_id(id: [u8; 16]) -> u64 {
    let id = u128::from_le_bytes(id);
    (id >> 64) as u64 ^ id as u64
}

pub(super) fn list(path: &str, buf: &mut [u64]) -> Option<Listing> {
    let h = open_dir(path, FILE_LIST_DIRECTORY.0 | FILE_READ_ATTRIBUTES.0 | SYNCHRONIZE.0)?;
    let mut out = Listing::default();
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: h is open; info is written by the call.
    if unsafe { GetFileInformationByHandle(h, &mut info) }.is_ok() {
        out.frn = (info.nFileIndexHigh as u64) << 32 | info.nFileIndexLow as u64;
        out.date = ft(info.ftLastWriteTime);
    }
    // ReFS (Dev Drives) has numbers of 128 bits. On NTFS the upper half is 0.
    let mut id = FILE_ID_INFO::default();
    // SAFETY: h is open; the size passed is that of the structure.
    let wide = unsafe { GetFileInformationByHandleEx(h, FileIdInfo, (&raw mut id).cast(), size_of::<FILE_ID_INFO>() as u32) }.is_ok()
        && u128::from_le_bytes(id.FileId.Identifier) >> 64 != 0;
    if wide {
        out.frn = short_id(id.FileId.Identifier);
    }
    let class = if wide { FileIdExtdDirectoryInfo } else { FileIdBothDirectoryInfo };
    let top = path.len() <= 3;
    // SAFETY: buf is 8-byte aligned and its length in bytes is passed; every record is read inside it.
    unsafe {
        let bytes = std::mem::size_of_val(buf);
        while GetFileInformationByHandleEx(h, class, buf.as_mut_ptr() as *mut c_void, bytes as u32).is_ok() {
            let base = buf.as_ptr() as *const u8;
            let mut at = 0usize;
            loop {
                // Both kinds of record begin alike.
                let e = base.add(at) as *const FILE_ID_BOTH_DIR_INFO;
                let x = base.add(at) as *const FILE_ID_EXTD_DIR_INFO;
                let (id, name, tag) = if wide {
                    (short_id((*x).FileId.Identifier), (&raw const (*x).FileName).cast(), (*x).ReparsePointTag)
                } else {
                    ((*e).FileId as u64, (&raw const (*e).FileName).cast(), (*e).EaSize)
                };
                let units = std::slice::from_raw_parts::<u16>(name, (*e).FileNameLength as usize / 2);
                let dots = matches!(units, [46] | [46, 46]);
                if !dots {
                    let name = String::from_utf16_lossy(units);
                    let attr = (*e).FileAttributes;
                    if attr & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
                        // Links would be read twice or in circles; cloud folders are marked the same way but are real.
                        let link = attr & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 && tag & 0xFFFF_0FFF != 0x9000_001A;
                        if !link && !is_noise(&name) && !(top && skip_top(&name)) {
                            out.dirs.push((name, id));
                        }
                    } else {
                        out.names.push_str(&name);
                        out.files.push(File { end: out.names.len() as u32, size: pack_size((*e).EndOfFile as u64), changed: minutes((*e).LastWriteTime as u64) });
                    }
                }
                if (*e).NextEntryOffset == 0 {
                    break;
                }
                at += (*e).NextEntryOffset as usize;
            }
        }
        let _ = CloseHandle(h);
    }
    // Programs put this file into folders that only hold what they can make again (Cargo's `target`, for one).
    let low = path.to_lowercase();
    if closed(path.rsplit('\\').next().unwrap_or("")) || low.ends_with("\\appdata\\local\\temp") || out.names.contains("CACHEDIR.TAG") {
        out.dirs.clear();
        out.files.clear();
        out.names.clear();
    }
    Some(out)
}

pub(super) fn threads(low: bool) -> usize {
    let n = std::thread::available_parallelism().map_or(4, |n| n.get());
    if low { (n / 4).clamp(1, 3) } else { n.clamp(2, 8) }
}

/// Run `f(i)` for 0..n on several threads.
pub(super) fn spread(n: usize, workers: usize, f: impl Fn(usize) + Sync) {
    let next = AtomicUsize::new(0);
    let step = (n / (workers * 16)).clamp(1, 256);
    std::thread::scope(|s| {
        for _ in 0..workers.min(n.max(1)) {
            s.spawn(|| loop {
                let a = next.fetch_add(step, Ordering::Relaxed);
                if a >= n {
                    return;
                }
                (a..(a + step).min(n)).for_each(&f);
            });
        }
    });
}

/// A folder read for the first time.
pub(super) struct Node {
    /// Number of the parent among the new nodes, or in the old index with the top bit set.
    pub(super) parent: u32,
    pub(super) name: String,
    pub(super) flags: u32,
    pub(super) listing: Listing,
}

pub(super) const OLD: u32 = 0x8000_0000;

/// Read folders and everything below them. `start`: (parent, name, flags, path).
pub(super) fn walk(start: Vec<(u32, String, u32, String)>, workers: usize) -> Vec<Node> {
    struct Todo {
        nodes: Vec<Node>,
        queue: Vec<(u32, String)>,
        busy: usize,
        files: usize,
    }
    let mut t = Todo { nodes: Vec::new(), queue: Vec::new(), busy: 0, files: 0 };
    for (parent, name, flags, path) in start {
        t.queue.push((t.nodes.len() as u32, path));
        t.nodes.push(Node { parent, name, flags, listing: Listing::default() });
    }
    let t = Mutex::new(t);
    let wake = std::sync::Condvar::new();
    let lock = || t.lock().unwrap_or_else(|e| e.into_inner());
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                let mut buf = vec![0u64; 8192];
                let mut g = lock();
                loop {
                    let Some((id, path)) = g.queue.pop() else {
                        if g.busy == 0 {
                            wake.notify_all();
                            return;
                        }
                        g = wake.wait(g).unwrap_or_else(|e| e.into_inner());
                        continue;
                    };
                    g.busy += 1;
                    drop(g);
                    let mut l = list(&path, &mut buf).unwrap_or_default();
                    l.dirs.shrink_to_fit();
                    l.names.shrink_to_fit();
                    l.files.shrink_to_fit();
                    g = lock();
                    g.busy -= 1;
                    g.files += l.files.len();
                    let from = g.nodes[id as usize].flags & BULK;
                    if g.files < MAX_FILES {
                        for (name, frn) in &l.dirs {
                            let flags = from | if bulk_name(name) { BULK } else { 0 };
                            let sub = join(&path, name);
                            let n = g.nodes.len() as u32;
                            let listing = Listing { frn: *frn, ..Default::default() };
                            g.nodes.push(Node { parent: id, name: name.clone(), flags, listing });
                            g.queue.push((n, sub));
                        }
                    }
                    if l.frn != 0 {
                        l.dirs = Vec::new();
                        g.nodes[id as usize].listing = l;
                    }
                    wake.notify_all();
                }
            });
        }
    });
    t.into_inner().unwrap_or_else(|e| e.into_inner()).nodes
}
