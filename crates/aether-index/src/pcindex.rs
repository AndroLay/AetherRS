//! A list of every file name on the PC, kept on disk, so a search doesn't have to read all folders again.
//!
//! Nothing runs in between searches. When a search starts, `refresh` finds the folders that changed since the
//! last one and reads only those: from the change journal Windows keeps for a drive (readable without
//! administrator rights, though without names), or, where there is none, from each folder's own date.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FileIdBothDirectoryInfo, GetFileAttributesExW, GetFileExInfoStandard, GetFileInformationByHandle,
    GetFileInformationByHandleEx, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING, SYNCHRONIZE, WIN32_FILE_ATTRIBUTE_DATA,
};
use windows::Win32::System::IO::DeviceIoControl;

use aether_core::wide::{pcw, to_wide_z};
use crate::live::match_token_core;
use crate::fold::natural_cmp;
use crate::query::{contains_icase, is_bulk, is_noise, name_relevance, split_query_tokens};

const MAGIC_V1: &[u8; 8] = b"AEPCIX01";
/// Compressed on-disk index format (40-byte header + raw Deflate level 2 payload; ~65-75% smaller on disk).
const MAGIC_V2: &[u8; 8] = b"AEPCIX02";
const MAX_POOL_BYTES: u64 = 512 << 20;
pub const NONE: u32 = u32::MAX;
/// Reading stops here. The folders being read at that moment still finish, so an index can have a few more.
pub const MAX_FILES: usize = 4_000_000;
/// Caches, packages, build output, programs: listed last.
const BULK: u32 = 1;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
#[repr(C)]
struct Dir {
    parent: u32,
    /// Name in the pool. Files of the folder follow each other in `files` from `first`.
    name: u32,
    len: u32,
    flags: u32,
    first: u32,
    count: u32,
    /// Number NTFS gives the folder; the journal names folders only by it.
    frn: u64,
    /// Last change of the folder's list, as FILETIME.
    date: u64,
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
#[repr(C)]
struct File {
    /// Where the name ends in the pool. It starts where the one before ends (or at the folder's `text`).
    end: u32,
    /// Bytes, or kilobytes with the top bit set from 2 GB on.
    size: u32,
}

/// Where the change journal of a drive was when the index was made. `journal` 0 = the drive has none.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
#[repr(C)]
struct Drive {
    letter: u64,
    journal: u64,
    usn: i64,
}

#[derive(Default, Debug)]
pub struct Index {
    drives: Vec<Drive>,
    dirs: Vec<Dir>,
    files: Vec<File>,
    /// All names. For each folder: its own name, then the names of its files.
    pool: String,
}

/// A search result: a file in a folder, or (`file` = NONE) the folder itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    pub dir: u32,
    pub file: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    #[default]
    Best,
    Name(bool),
    Path(bool),
    Size(bool),
}

pub struct Hits {
    pub items: Vec<Item>,
    pub total: usize,
    /// false = the time ran out (only `modified:` has to look at the files themselves).
    pub complete: bool,
}

fn pack_size(n: u64) -> u32 {
    if n < 0x8000_0000 { n as u32 } else { 0x8000_0000 | (n >> 10).min(0x7FFF_FFFF) as u32 }
}

fn unpack_size(n: u32) -> u64 {
    if n & 0x8000_0000 == 0 { n as u64 } else { ((n & 0x7FFF_FFFF) as u64) << 10 }
}

fn ft(f: FILETIME) -> u64 {
    (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64
}

// ---------------------------------------------------------------- reading folders

/// What is in one folder right now.
#[derive(Default, Debug)]
struct Listing {
    frn: u64,
    date: u64,
    /// (name, NTFS number) of the folders to go into.
    dirs: Vec<(String, u64)>,
    names: String,
    /// End of the name in `names`, size.
    files: Vec<File>,
}

fn open_dir(path: &str, access: u32) -> Option<HANDLE> {
    let w = to_wide_z(&long(path));
    // SAFETY: a NUL-terminated path; the caller closes the handle.
    unsafe { CreateFileW(pcw(&w), access, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None) }.ok()
}

/// Paths over 260 characters need the prefix.
fn long(path: &str) -> String {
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

fn bulk_name(name: &str) -> bool {
    is_bulk(name) || ["program files", "program files (x86)", "programdata"].iter().any(|n| name.eq_ignore_ascii_case(n))
}

fn list(path: &str, buf: &mut [u64]) -> Option<Listing> {
    let h = open_dir(path, FILE_LIST_DIRECTORY.0 | FILE_READ_ATTRIBUTES.0 | SYNCHRONIZE.0)?;
    let mut out = Listing::default();
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: h is open; info is written by the call.
    if unsafe { GetFileInformationByHandle(h, &mut info) }.is_ok() {
        out.frn = (info.nFileIndexHigh as u64) << 32 | info.nFileIndexLow as u64;
        out.date = ft(info.ftLastWriteTime);
    }
    let top = path.len() <= 3;
    // SAFETY: buf is 8-byte aligned and its length in bytes is passed; every record is read inside it.
    unsafe {
        let bytes = std::mem::size_of_val(buf);
        while GetFileInformationByHandleEx(h, FileIdBothDirectoryInfo, buf.as_mut_ptr() as *mut c_void, bytes as u32).is_ok() {
            let base = buf.as_ptr() as *const u8;
            let mut at = 0usize;
            loop {
                let e = &*(base.add(at) as *const windows::Win32::Storage::FileSystem::FILE_ID_BOTH_DIR_INFO);
                let units = std::slice::from_raw_parts(e.FileName.as_ptr(), e.FileNameLength as usize / 2);
                let dots = matches!(units, [46] | [46, 46]);
                if !dots {
                    let name = String::from_utf16_lossy(units);
                    let attr = e.FileAttributes;
                    if attr & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
                        // Links would be read twice or in circles; cloud folders are marked the same way but are real.
                        let link = attr & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 && e.EaSize & 0xFFFF_0FFF != 0x9000_001A;
                        if !link && !is_noise(&name) && !(top && skip_top(&name)) {
                            out.dirs.push((name, e.FileId as u64));
                        }
                    } else {
                        out.names.push_str(&name);
                        out.files.push(File { end: out.names.len() as u32, size: pack_size(e.EndOfFile as u64) });
                    }
                }
                if e.NextEntryOffset == 0 {
                    break;
                }
                at += e.NextEntryOffset as usize;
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

fn threads(low: bool) -> usize {
    let n = std::thread::available_parallelism().map_or(4, |n| n.get());
    if low { (n / 4).clamp(1, 3) } else { n.clamp(2, 8) }
}

/// Run `f(i)` for 0..n on several threads.
fn spread(n: usize, workers: usize, f: impl Fn(usize) + Sync) {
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
struct Node {
    /// Number of the parent among the new nodes, or in the old index with the top bit set.
    parent: u32,
    name: String,
    flags: u32,
    listing: Listing,
}
const OLD: u32 = 0x8000_0000;

/// Read folders and everything below them. `start`: (parent, name, flags, path).
fn walk(start: Vec<(u32, String, u32, String)>, workers: usize) -> Vec<Node> {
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

fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('\\') { format!("{dir}{name}") } else { format!("{dir}\\{name}") }
}

// ---------------------------------------------------------------- the change journal

/// (journal, oldest record, next record). None = the drive keeps no journal.
fn journal_state(letter: char) -> Option<(u64, i64, i64)> {
    let h = open_dir(&format!("{letter}:\\"), FILE_READ_ATTRIBUTES.0 | SYNCHRONIZE.0)?;
    let mut out = [0u64; 10];
    let mut n = 0u32;
    // SAFETY: out is large enough for USN_JOURNAL_DATA; h is closed right after.
    let ok = unsafe {
        let r = DeviceIoControl(h, 0x0009_00F4, None, 0, Some(out.as_mut_ptr() as *mut c_void), 80, Some(&mut n), None);
        let _ = CloseHandle(h);
        r.is_ok()
    };
    (ok && n >= 24 && out[0] != 0).then_some((out[0], out[1] as i64, out[2] as i64))
}

/// Folders in which something was created, deleted, renamed or resized since `from`, and where the journal is now.
fn journal_since(letter: char, journal: u64, from: i64) -> Option<(HashSet<u64>, i64)> {
    let (id, first, next) = journal_state(letter)?;
    if id != journal || from < first || from > next {
        return None;
    }
    let mut set = HashSet::new();
    if from == next {
        return Some((set, next));
    }
    let h = open_dir(&format!("{letter}:\\"), FILE_READ_ATTRIBUTES.0 | SYNCHRONIZE.0)?;
    let mut buf = vec![0u64; 32768];
    let mut at = from;
    let mut good = true;
    loop {
        // READ_USN_JOURNAL_DATA_V1: start, reasons (extend, truncate, create, delete, both renames), only on close,
        // timeout, bytes to wait for, journal, versions 2 to 2.
        let ask: [u64; 6] = [at as u64, 0x0000_3306, 0, 0, journal, 2 | 2 << 16];
        let mut n = 0u32;
        // SAFETY: both buffers live through the call and their sizes are right.
        let r = unsafe {
            DeviceIoControl(h, 0x0009_03AB, Some(ask.as_ptr() as *const c_void), 48, Some(buf.as_mut_ptr() as *mut c_void), (buf.len() * 8) as u32, Some(&mut n), None)
        };
        if r.is_err() || n < 8 {
            good = r.is_ok();
            break;
        }
        // SAFETY: the first n bytes were written by the call.
        let b = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, n as usize) };
        let u64_at = |o: usize| b.get(o..o + 8).map_or(0, |s| u64::from_le_bytes(s.try_into().unwrap_or_default()));
        let now = u64_at(0) as i64;
        let mut o = 8;
        while o + 24 <= b.len() {
            let len = u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as usize;
            if len == 0 {
                break;
            }
            set.insert(u64_at(o + 16)); // ParentFileReferenceNumber
            o += len;
        }
        if now <= at {
            break;
        }
        at = now;
        if at >= next {
            break;
        }
    }
    // SAFETY: opened above, used by nobody else.
    let _ = unsafe { CloseHandle(h) };
    good.then_some((set, at))
}

// ---------------------------------------------------------------- the index

impl Index {
    /// Read everything below `roots` ("C:" for a whole drive). `low`: few threads, for work in the background.
    pub fn build(roots: &[String], low: bool) -> Index {
        // Taken before reading: a change made meanwhile is looked at again next time.
        let drives = roots.iter().map(|r| mark(letter(r))).collect();
        let start = roots.iter().map(|r| (NONE, r.clone(), 0, root_path(r))).collect();
        let nodes = walk(start, threads(low));
        let mut out = Index { drives, ..Default::default() };
        for n in &nodes {
            out.push(n.parent, &n.name, n.flags, &n.listing);
        }
        out.shrink();
        out
    }

    fn push(&mut self, parent: u32, name: &str, flags: u32, l: &Listing) {
        let at = self.pool.len() as u32;
        self.pool.push_str(name);
        let text = self.pool.len() as u32;
        let first = self.files.len() as u32;
        self.dirs.push(Dir { parent, name: at, len: name.len() as u32, flags, first, count: l.files.len() as u32, frn: l.frn, date: l.date });
        self.pool.push_str(&l.names);
        self.files.extend(l.files.iter().map(|f| File { end: text + f.end, size: f.size }));
    }

    fn shrink(&mut self) {
        self.dirs.shrink_to_fit();
        self.files.shrink_to_fit();
        self.pool.shrink_to_fit();
    }

    pub fn len(&self) -> usize {
        self.files.len() + self.dirs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.dirs.is_empty()
    }

    /// Reading stopped at the limit: there are files on this PC that no search in here can find.
    pub fn is_full(&self) -> bool {
        self.files.len() >= MAX_FILES
    }

    fn dir_name(&self, d: &Dir) -> &str {
        self.pool.get(d.name as usize..(d.name + d.len) as usize).unwrap_or("")
    }

    fn file_name(&self, d: &Dir, i: u32) -> &str {
        let from = if i == d.first { d.name + d.len } else { self.files[i as usize - 1].end };
        self.pool.get(from as usize..self.files[i as usize].end as usize).unwrap_or("")
    }

    pub fn dir_path(&self, dir: u32) -> String {
        let mut parts = Vec::new();
        let mut at = dir;
        while let Some(d) = self.dirs.get(at as usize) {
            parts.push(self.dir_name(d));
            at = d.parent;
        }
        if parts.len() == 1 {
            return root_path(parts[0]);
        }
        parts.reverse();
        parts.join("\\")
    }

    pub fn name(&self, it: Item) -> &str {
        let Some(d) = self.dirs.get(it.dir as usize) else { return "" };
        if it.file == NONE { self.dir_name(d) } else { self.file_name(d, it.file) }
    }

    /// The folder the item is in.
    pub fn folder(&self, it: Item) -> String {
        if it.file != NONE {
            return self.dir_path(it.dir);
        }
        match self.dirs.get(it.dir as usize) {
            Some(d) if d.parent != NONE => self.dir_path(d.parent),
            _ => String::new(),
        }
    }

    pub fn path(&self, it: Item) -> PathBuf {
        if it.file == NONE { self.dir_path(it.dir).into() } else { join(&self.dir_path(it.dir), self.name(it)).into() }
    }

    pub fn size(&self, it: Item) -> u64 {
        self.files.get(it.file as usize).map_or(0, |f| unpack_size(f.size))
    }

    /// The number of an indexed folder.
    pub fn dir_of(&self, path: &Path) -> Option<u32> {
        let want = path.to_string_lossy().trim_end_matches('\\').to_lowercase();
        let (mut at, root) = self.dirs.iter().enumerate().filter(|(_, d)| d.parent == NONE).find_map(|(i, d)| {
            let r = self.dir_name(d).to_lowercase();
            (want == r || want.starts_with(&format!("{r}\\"))).then_some((i as u32, r.len()))
        })?;
        for part in want[root..].split('\\').filter(|p| !p.is_empty()) {
            // Children always come after their parent.
            at = (at as usize + 1..self.dirs.len()).find(|&i| self.dirs[i].parent == at && self.dir_name(&self.dirs[i]).to_lowercase() == part)? as u32;
        }
        Some(at)
    }

    /// Only the folder itself is listed, not what is in it (or it is empty).
    pub fn is_closed(&self, dir: u32) -> bool {
        self.dirs.get(dir as usize).is_none_or(|d| d.count == 0 && !self.dirs[dir as usize + 1..].iter().any(|k| k.parent == dir))
    }

    /// Bring the index up to date. None = nothing changed.
    pub fn refresh(&self, roots: &[String], low: bool) -> Option<(Index, usize)> {
        let workers = threads(low);
        let mut drives = Vec::new();
        let mut look: Vec<u32> = Vec::new();
        let mut by_date: Vec<u32> = Vec::new();
        let mut gone_roots: Vec<u32> = Vec::new();
        // Which drive a folder is on, by its root.
        let mut root = vec![0u32; self.dirs.len()];
        for (i, d) in self.dirs.iter().enumerate() {
            root[i] = if d.parent == NONE { i as u32 } else { root[d.parent as usize] };
        }
        for (r, d) in self.dirs.iter().enumerate().filter(|(_, d)| d.parent == NONE) {
            let letter = letter(self.dir_name(d));
            if !roots.iter().any(|r| r == self.dir_name(d)) {
                gone_roots.push(r as u32);
                continue;
            }
            let mine = |i: &usize| root[*i] == r as u32;
            let was = self.drives.iter().find(|m| m.letter == letter as u64).copied().unwrap_or_default();
            let now = mark(letter);
            match (was.journal != 0).then(|| journal_since(letter, was.journal, was.usn)).flatten() {
                Some((set, usn)) => {
                    if !set.is_empty() {
                        look.extend((0..self.dirs.len()).filter(mine).filter(|&i| set.contains(&self.dirs[i].frn)).map(|i| i as u32));
                    }
                    drives.push(Drive { usn, ..was });
                }
                None => {
                    by_date.extend((0..self.dirs.len()).filter(mine).map(|i| i as u32));
                    drives.push(now);
                }
            }
        }
        if !by_date.is_empty() {
            let found = Mutex::new(Vec::new());
            spread(by_date.len(), workers.max(if low { 1 } else { 16 }), |k| {
                let i = by_date[k];
                let w = to_wide_z(&long(&self.dir_path(i)));
                let mut a = WIN32_FILE_ATTRIBUTE_DATA::default();
                // SAFETY: a NUL-terminated path and a structure of the size this level asks for.
                let ok = unsafe { GetFileAttributesExW(pcw(&w), GetFileExInfoStandard, &mut a as *mut _ as *mut c_void) }.is_ok();
                if !ok || ft(a.ftLastWriteTime) != self.dirs[i as usize].date {
                    found.lock().unwrap_or_else(|e| e.into_inner()).push(i);
                }
            });
            look.extend(found.into_inner().unwrap_or_else(|e| e.into_inner()));
        }
        let new_roots: Vec<&String> = roots.iter().filter(|r| !self.dirs.iter().any(|d| d.parent == NONE && self.dir_name(d) == r.as_str())).collect();
        if look.is_empty() && new_roots.is_empty() && gone_roots.is_empty() {
            return None;
        }

        // Read the changed folders.
        let fresh: Mutex<HashMap<u32, Option<Listing>>> = Mutex::new(HashMap::with_capacity(look.len()));
        spread(look.len(), workers, |k| {
            let mut buf = vec![0u64; 8192];
            let l = list(&self.dir_path(look[k]), &mut buf);
            fresh.lock().unwrap_or_else(|e| e.into_inner()).insert(look[k], l);
        });
        let fresh = fresh.into_inner().unwrap_or_else(|e| e.into_inner());

        // Compare their subfolders with the known ones: gone or new.
        let mut kids: HashMap<u32, Vec<u32>> = HashMap::new();
        for (i, d) in self.dirs.iter().enumerate() {
            if d.parent != NONE && fresh.contains_key(&d.parent) {
                kids.entry(d.parent).or_default().push(i as u32);
            }
        }
        let mut drop: HashSet<u32> = gone_roots.into_iter().collect();
        let mut start: Vec<(u32, String, u32, String)> = Vec::new();
        for (&dir, l) in &fresh {
            let Some(l) = l else {
                // No longer readable. A deleted folder is also missing from its parent's list.
                drop.insert(dir);
                continue;
            };
            let old = kids.remove(&dir).unwrap_or_default();
            let mut here: HashMap<u64, &str> = l.dirs.iter().map(|(n, f)| (*f, n.as_str())).collect();
            for k in old {
                let d = &self.dirs[k as usize];
                // A renamed one is read again as a new folder: what changed inside it was looked for under its old name.
                if here.get(&d.frn).is_some_and(|n| *n == self.dir_name(d)) {
                    here.remove(&d.frn);
                } else {
                    drop.insert(k);
                }
            }
            let base = self.dir_path(dir);
            for (_, n) in here {
                let flags = self.dirs[dir as usize].flags | if bulk_name(n) { BULK } else { 0 };
                start.push((OLD | dir, n.to_string(), flags, join(&base, n)));
            }
        }
        for r in new_roots {
            drives.push(mark(letter(r)));
            start.push((NONE, r.clone(), 0, root_path(r)));
        }
        // A new folder can lie inside one that is gone from its old place; `drop` decides below.
        let nodes = walk(start, workers);

        // Write a new index: the old one with the changes put in.
        let mut out = Index { drives, ..Default::default() };
        out.dirs.reserve(self.dirs.len() + nodes.len());
        out.files.reserve(self.files.len());
        out.pool.reserve(self.pool.len() + (1 << 16));
        let mut to = vec![NONE; self.dirs.len()];
        for (i, d) in self.dirs.iter().enumerate() {
            if drop.contains(&(i as u32)) || (d.parent != NONE && to[d.parent as usize] == NONE) {
                continue;
            }
            to[i] = out.dirs.len() as u32;
            let parent = if d.parent == NONE { NONE } else { to[d.parent as usize] };
            let name = self.dir_name(d);
            match fresh.get(&(i as u32)) {
                Some(Some(l)) => out.push(parent, name, d.flags, l),
                _ => out.copy(self, d, parent, name),
            }
        }
        let mut new_id = vec![NONE; nodes.len()];
        for (i, n) in nodes.iter().enumerate() {
            let parent = match n.parent {
                NONE => NONE,
                p if p & OLD != 0 => to[(p & !OLD) as usize],
                p => new_id[p as usize],
            };
            if n.parent != NONE && parent == NONE {
                continue;
            }
            new_id[i] = out.dirs.len() as u32;
            out.push(parent, &n.name, n.flags, &n.listing);
        }
        Some((out, look.len() + nodes.len()))
    }

    /// Take a folder over unchanged.
    fn copy(&mut self, from: &Index, d: &Dir, parent: u32, name: &str) {
        let at = self.pool.len() as u32;
        self.pool.push_str(name);
        let first = self.files.len() as u32;
        let old_text = d.name + d.len;
        let text = self.pool.len() as u32;
        let mine = &from.files[d.first as usize..(d.first + d.count) as usize];
        if let Some(last) = mine.last() {
            self.pool.push_str(&from.pool[old_text as usize..last.end as usize]);
        }
        self.files.extend(mine.iter().map(|f| File { end: f.end - old_text + text, size: f.size }));
        self.dirs.push(Dir { parent, name: at, len: name.len() as u32, first, ..*d });
    }

    // ------------------------------------------------------------ on disk

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        use std::io::Write;
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p)?;
        }
        let tmp = path.with_extension(format!("tmp{}", std::process::id()));
        let mut f = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(&tmp)?);
        f.write_all(MAGIC_V2)?;
        for n in [self.drives.len(), self.dirs.len(), self.files.len(), self.pool.len()] {
            f.write_all(&(n as u64).to_le_bytes())?;
        }
        let mut enc = flate2::write::DeflateEncoder::new(f, flate2::Compression::new(2));
        enc.write_all(raw(&self.drives))?;
        enc.write_all(raw(&self.dirs))?;
        enc.write_all(raw(&self.files))?;
        enc.write_all(self.pool.as_bytes())?;
        let f = enc.finish()?;
        let done = f.into_inner().map_err(|e| e.into_error());
        let moved = done.and_then(|_| std::fs::rename(&tmp, path));
        if moved.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        moved
    }

    /// None when there is no index yet or the file is damaged.
    /// Reads both `AEPCIX02` (Deflate compressed) and legacy `AEPCIX01` (uncompressed).
    pub fn load(path: &Path) -> Option<Index> {
        use std::io::Read;
        let mut f = std::fs::File::open(path).ok()?;
        let size = f.metadata().ok()?.len();
        let mut head = [0u8; 40];
        f.read_exact(&mut head).ok()?;
        let compressed = match &head[..8] {
            m if m == MAGIC_V2 => true,
            m if m == MAGIC_V1 => false,
            _ => return None,
        };
        let n = |i: usize| u64::from_le_bytes(head[8 + i * 8..16 + i * 8].try_into().unwrap_or_default());
        let (drives, dirs, files, pool) = (n(0), n(1), n(2), n(3));
        if drives > 26
            || dirs > 2 * MAX_FILES as u64
            || files > 2 * MAX_FILES as u64
            || pool > MAX_POOL_BYTES
        {
            return None;
        }
        let out = if compressed {
            let mut dec = flate2::read::DeflateDecoder::new(std::io::BufReader::with_capacity(256 << 10, f));
            let mut out = Index {
                drives: read_raw(&mut dec, drives as usize)?,
                dirs: read_raw(&mut dec, dirs as usize)?,
                files: read_raw(&mut dec, files as usize)?,
                pool: String::new(),
            };
            let mut text = vec![0u8; pool as usize];
            dec.read_exact(&mut text).ok()?;
            out.pool = String::from_utf8(text).ok()?;
            out
        } else {
            if size != 40 + drives * 24 + dirs * 40 + files * 8 + pool {
                return None;
            }
            let mut out = Index {
                drives: read_raw(&mut f, drives as usize)?,
                dirs: read_raw(&mut f, dirs as usize)?,
                files: read_raw(&mut f, files as usize)?,
                pool: String::new(),
            };
            let mut text = vec![0u8; pool as usize];
            f.read_exact(&mut text).ok()?;
            out.pool = String::from_utf8(text).ok()?;
            out
        };
        if !out.sound() {
            return None;
        }
        // Auto-upgrade legacy uncompressed `AEPCIX01` (~68 MB) to `AEPCIX02` Deflate (~15 MB) on first read.
        if !compressed {
            let _ = out.save(path);
        }
        Some(out)
    }

    /// Everything points inside, so nothing later can go out of bounds.
    fn sound(&self) -> bool {
        let (nd, nf, np) = (self.dirs.len(), self.files.len() as u64, self.pool.len() as u64);
        let mut files = 0u64;
        self.dirs.iter().enumerate().all(|(i, d)| {
            let mut at = d.name as u64 + d.len as u64;
            let ok = i < nd && (d.parent == NONE || (d.parent as usize) < i) && at <= np && d.first as u64 == files && files + d.count as u64 <= nf;
            files += d.count as u64;
            ok && self.files[d.first as usize..(d.first + d.count) as usize].iter().all(|f| {
                let fine = f.end as u64 >= at && f.end as u64 <= np;
                at = f.end as u64;
                fine
            })
        }) && files == nf
    }

    // ------------------------------------------------------------ searching

    /// The place of every folder in a list ordered by path, each followed by what is in it.
    fn folder_order(&self) -> Vec<u32> {
        let mut by_parent: Vec<u32> = (0..self.dirs.len() as u32).collect();
        let dir = |i: u32| &self.dirs[i as usize];
        by_parent.sort_unstable_by(|&a, &b| {
            dir(a).parent.cmp(&dir(b).parent).then_with(|| natural_cmp(self.dir_name(dir(a)), self.dir_name(dir(b)))).then(a.cmp(&b))
        });
        // Where the subfolders of each folder are in `by_parent`.
        let below = |p: u32| {
            let from = by_parent.partition_point(|&i| dir(i).parent < p);
            from..from + by_parent[from..].partition_point(|&i| dir(i).parent == p)
        };
        let mut out = vec![0; self.dirs.len()];
        let mut todo: Vec<u32> = by_parent[below(NONE)].iter().rev().copied().collect();
        let mut n = 0;
        while let Some(i) = todo.pop() {
            n += 1;
            out[i as usize] = n;
            todo.extend(by_parent[below(i)].iter().rev());
        }
        out
    }

    /// Find names. `keep` narrows by name and kind, `under` to some folders (empty = everywhere).
    pub fn find(&self, query: &str, keep: &(dyn Fn(&str, bool) -> bool + Sync), under: &[u32], sort: Sort, limit: usize, until: Instant) -> Hits {
        // Normalize Windows-style multi-word date filters ("date:this week" -> "date:this_week") before splitting.
        let norm_q = query
            .trim()
            .to_lowercase()
            .replace("date:this week", "date:this_week")
            .replace("date:this month", "date:this_month")
            .replace("date:this year", "date:this_year")
            .replace("modified:this week", "modified:this_week")
            .replace("modified:this month", "modified:this_month")
            .replace("modified:this year", "modified:this_year")
            .replace("created:this week", "created:this_week")
            .replace("created:this month", "created:this_month")
            .replace("created:this year", "created:this_year");
        let tokens = split_query_tokens(&norm_q);
        // Extract tag:<name> filters up front into O(1) lowercase path sets.
        let mut tag_sets: Vec<(bool, HashSet<String>)> = Vec::new();
        let mut filtered_tokens = Vec::with_capacity(tokens.len());
        for tok in tokens {
            let (neg, body) = if let Some(b) = tok.strip_prefix('-').or_else(|| tok.strip_prefix('!')) {
                (true, b)
            } else {
                (false, tok.as_str())
            };
            if let Some(tname) = body.strip_prefix("tag:") {
                let want = tname.trim().trim_matches('"');
                if !want.is_empty() {
                    let paths = read_tagged_paths_icase(want);
                    tag_sets.push((neg, paths));
                    continue;
                }
            }
            // Strip scope:pc / scope:folder tokens (handled by caller).
            if body.starts_with("scope:") {
                continue;
            }
            filtered_tokens.push(tok);
        }
        let bare = |t: &String| !t.starts_with(['-', '!']) && !t.contains([':', '*', '\\', '/']);
        let (plain, rest): (Vec<String>, Vec<String>) = filtered_tokens.iter().cloned().partition(bare);
        let plain = &plain[..plain.len().min(32)];
        let needle = plain.first().cloned().unwrap_or_default();
        let asks = |t: &str, p: &[&str]| p.iter().any(|p| t.trim_start_matches(['-', '!']).starts_with(p));
        // These look at the file itself, so they come last.
        let (slow, fast): (Vec<String>, Vec<String>) = rest
            .into_iter()
            .partition(|t| asks(t, &["modified:", "date:", "created:", "hidden:", "content:"]));
        // A kind or a size can be told from the name; the others need the folder's path.
        let paths = !tag_sets.is_empty() || fast.iter().any(|t| !asks(t, &["*.", "ext:", "type:", "kind:", "is:", "size:"]));
        let all = (1u64 << plain.len()) - 1;

        // Which words the path of a folder already has. Bit 63: inside `under`.
        const IN: u64 = 1 << 63;
        let mut has = vec![0u64; self.dirs.len()];
        for (i, d) in self.dirs.iter().enumerate() {
            let mut m = if d.parent == NONE { if under.is_empty() { IN } else { 0 } } else { has[d.parent as usize] };
            if under.contains(&(i as u32)) {
                m |= IN;
            }
            let n = self.dir_name(d);
            for (b, t) in plain.iter().enumerate() {
                if m & (1 << b) == 0 && contains_icase(n, t) {
                    m |= 1 << b;
                }
            }
            has[i] = m;
        }

        // The order of the list. Two different items are never equal, so the list stays the same from search to search.
        let places = if matches!(sort, Sort::Path(_)) { self.folder_order() } else { Vec::new() };
        let place = |it: Item| {
            let d = if it.file == NONE { self.dirs[it.dir as usize].parent } else { it.dir };
            if d == NONE { 0 } else { places[d as usize] }
        };
        let order = |a: &(u32, u32, Item), b: &(u32, u32, Item)| {
            let (x, y) = (a.2, b.2);
            let names = || natural_cmp(self.name(x), self.name(y));
            let up = match sort {
                Sort::Best => (a.0, a.1).cmp(&(b.0, b.1)),
                Sort::Name(_) => names(),
                Sort::Path(_) => place(x).cmp(&place(y)).then_with(names),
                Sort::Size(_) => self.size(x).cmp(&self.size(y)).then_with(names),
            };
            let up = up.then_with(|| (x.dir, x.file).cmp(&(y.dir, y.file)));
            if matches!(sort, Sort::Name(false) | Sort::Path(false) | Sort::Size(false)) { up.reverse() } else { up }
        };
        let first_ones = |v: &mut Vec<(u32, u32, Item)>| {
            let most = limit.max(1);
            if v.len() > most {
                v.select_nth_unstable_by(most - 1, &order);
                v.truncate(most);
            }
        };
        let hits = Mutex::new((Vec::<(u32, u32, Item)>::new(), 0usize));
        let late = AtomicBool::new(false);
        const PART: usize = 512;
        spread(self.dirs.len().div_ceil(PART), threads(false), |p| {
            let mut mine: Vec<(u32, u32, Item)> = Vec::new();
            let mut total = 0;
            for i in p * PART..((p + 1) * PART).min(self.dirs.len()) {
                if has[i] & IN == 0 {
                    continue;
                }
                let d = &self.dirs[i];
                // Most folders have none of the words anywhere: one look at all their names together settles that.
                let text = &self.pool[d.name as usize..if d.count == 0 { d.name + d.len } else { self.files[(d.first + d.count) as usize - 1].end } as usize];
                if !plain.iter().enumerate().all(|(b, t)| has[i] & (1 << b) != 0 || contains_icase(text, t)) {
                    continue;
                }
                let mut own = None::<String>;
                let mut test = |it: Item, name: &str, known: u64, size: u64| {
                    let is_dir = it.file == NONE;
                    if !plain.iter().enumerate().all(|(b, t)| known & (1 << b) != 0 || contains_icase(name, t)) || !keep(name, is_dir) {
                        return;
                    }
                    if !fast.is_empty() || !slow.is_empty() || !tag_sets.is_empty() {
                        let folder;
                        let dir: &str = if !paths && slow.is_empty() {
                            ""
                        } else if is_dir {
                            folder = self.folder(it);
                            &folder
                        } else {
                            own.get_or_insert_with(|| self.dir_path(i as u32))
                        };
                        if !tag_sets.is_empty() {
                            let full_low = join(dir, name).to_ascii_lowercase();
                            if !tag_sets.iter().all(|(neg, set)| if *neg { !set.contains(&full_low) } else { set.contains(&full_low) }) {
                                return;
                            }
                        }
                        if !fast.iter().all(|t| match_token_core(name, dir, is_dir, size, t, false)) {
                            return;
                        }
                        if !slow.is_empty() {
                            if Instant::now() > until {
                                late.store(true, Ordering::Relaxed);
                                return;
                            }
                            if !slow.iter().all(|t| match_token_core(name, dir, is_dir, size, t, true)) {
                                return;
                            }
                        }
                    }
                    total += 1;
                    let rank = if needle.is_empty() || sort != Sort::Best { 0 } else { name_relevance(name, &needle) as u32 };
                    mine.push((rank + if d.flags & BULK != 0 { 3 } else { 0 }, name.chars().count() as u32, it));
                };
                // The folder itself counts as found by its own name and what its parent's path has.
                if d.parent != NONE {
                    let above = has[d.parent as usize] & all;
                    test(Item { dir: i as u32, file: NONE }, self.dir_name(d), above, 0);
                }
                let known = has[i] & all;
                for f in d.first..d.first + d.count {
                    test(Item { dir: i as u32, file: f }, self.file_name(d, f), known, unpack_size(self.files[f as usize].size));
                }
            }
            if total > 0 {
                first_ones(&mut mine);
                let mut g = hits.lock().unwrap_or_else(|e| e.into_inner());
                g.1 += total;
                g.0.append(&mut mine);
                // Only what can still be among the first is kept, however many there are.
                if g.0.len() >= limit.max(1024) * 4 {
                    first_ones(&mut g.0);
                }
            }
        });
        let (mut v, total) = hits.into_inner().unwrap_or_else(|e| e.into_inner());
        first_ones(&mut v);
        v.sort_unstable_by(&order);
        v.truncate(limit);
        Hits { items: v.into_iter().map(|h| h.2).collect(), total, complete: !late.into_inner() }
    }
}

fn letter(root: &str) -> char {
    root.chars().next().unwrap_or('C')
}

/// "C:" alone would mean the current folder of that drive.
fn root_path(root: &str) -> String {
    if root.ends_with(':') { format!("{root}\\") } else { root.to_string() }
}

fn mark(letter: char) -> Drive {
    let (journal, _, usn) = journal_state(letter).unwrap_or_default();
    Drive { letter: letter as u64, journal, usn }
}

/// Plain numbers as bytes.
fn raw<T: Copy>(v: &[T]) -> &[u8] {
    // SAFETY: only used for Drive, Dir and File: numbers in C order without gaps.
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
}

fn read_raw<T: Copy + Default, R: std::io::Read>(f: &mut R, n: usize) -> Option<Vec<T>> {
    let mut v = vec![T::default(); n];
    // SAFETY: see `raw`; every bit pattern is a valid number.
    let b = unsafe { std::slice::from_raw_parts_mut(v.as_mut_ptr() as *mut u8, n * std::mem::size_of::<T>()) };
    f.read_exact(b).ok()?;
    Some(v)
}

/// Read-only lookup of lowercase file paths tagged with `want` (case-insensitive) from
/// `%LOCALAPPDATA%\AetherRS\file-tags.ini` without depending on `apps/aether-files`.
fn read_tagged_paths_icase(want: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let dir = std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("AetherRS"))
        .unwrap_or_else(aether_core::log::exe_dir);
    let Ok(raw) = std::fs::read_to_string(dir.join("file-tags.ini")) else {
        return out;
    };
    let mut active = false;
    for line in raw.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') || l.starts_with(';') {
            continue;
        }
        if l.starts_with('[') && l.ends_with(']') {
            let sec = l[1..l.len() - 1].trim();
            active = sec
                .strip_prefix("tag:")
                .is_some_and(|t| t.trim().eq_ignore_ascii_case(want));
            continue;
        }
        if active && Path::new(l).exists() {
            out.insert(l.to_ascii_lowercase());
        }
    }
    out
}

/// Read-only list of `(tag_name, rgb_color)` from `%LOCALAPPDATA%\AetherRS\file-tags.ini`
/// so search utilities can offer `tag:` autocomplete without depending on `apps/aether-files`.
pub fn list_tag_names() -> Vec<(String, u32)> {
    const DEFAULTS: &[(&str, u32)] = &[
        ("Important", 0xE84E4E),
        ("Work", 0x3B82F6),
        ("Personal", 0x22C55E),
        ("Review", 0xF59E0B),
        ("Ideas", 0xA855F7),
    ];
    let mut map: std::collections::BTreeMap<String, u32> = DEFAULTS
        .iter()
        .map(|&(n, c)| (n.to_string(), c))
        .collect();
    let dir = std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("AetherRS"))
        .unwrap_or_else(aether_core::log::exe_dir);
    if let Ok(raw) = std::fs::read_to_string(dir.join("file-tags.ini")) {
        let mut sec = String::new();
        for line in raw.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') || l.starts_with(';') {
                continue;
            }
            if l.starts_with('[') && l.ends_with(']') {
                sec = l[1..l.len() - 1].trim().to_string();
                continue;
            }
            if sec.eq_ignore_ascii_case("colors") {
                if let Some((k, v)) = l.split_once('=') {
                    let hex = v.trim().trim_start_matches('#');
                    if let Ok(col) = u32::from_str_radix(hex, 16) {
                        map.insert(k.trim().to_string(), col & 0x00FF_FFFF);
                    }
                }
            } else if let Some(tag) = sec.strip_prefix("tag:") {
                let t = tag.trim().to_string();
                if !t.is_empty() {
                    map.entry(t).or_insert(0x3B82F6);
                }
            }
        }
    }
    map.into_iter().collect()
}

pub fn file() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("AetherRS").join("names.idx"))
}

/// The up-to-date index of all fixed drives. Reads the whole PC when there is none yet and `build` is set.
pub fn current(build: bool, low: bool) -> Option<Index> {
    let path = file()?;
    let roots: Vec<String> = crate::live::fixed_drive_letters().iter().map(|l| format!("{l}:")).collect();
    let Some(old) = Index::load(&path) else {
        if !build {
            return None;
        }
        let i = Index::build(&roots, low);
        let _ = i.save(&path);
        return Some(i);
    };
    match old.refresh(&roots, low) {
        None => Some(old),
        Some((new, changes)) => {
            // Writing it all for a handful of folders isn't worth it: they are simply looked at again next time.
            let age = std::fs::metadata(&path).ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).map_or(0, |d| d.as_secs());
            if changes >= 200 || age > 1800 {
                let _ = new.save(&path);
            }
            Some(new)
        }
    }
}

/// Shared in-memory snapshot for File Explorer fast searches, refreshed incrementally via the
/// NTFS USN journal and automatically released on cancel/idle so idle RAM stays near zero.
static CACHED_INDEX: Mutex<Option<(Arc<Index>, Instant)>> = Mutex::new(None);

/// Return an up-to-date `Arc<Index>` quickly without re-reading the index file on every keystroke.
/// If no index exists on disk yet and `allow_build` is false, spawns `build_aside()` and returns `None`
/// so the caller can run an immediate parallel live search without stalling.
pub fn cached_current(allow_build: bool) -> Option<Arc<Index>> {
    let roots: Vec<String> = crate::live::fixed_drive_letters().iter().map(|l| format!("{l}:")).collect();
    let prev = {
        let g = CACHED_INDEX.lock().unwrap_or_else(|e| e.into_inner());
        g.clone()
    };
    if let Some((idx, checked_at)) = prev {
        if checked_at.elapsed().as_secs() < 3 {
            return Some(idx);
        }
        let refreshed = match idx.refresh(&roots, false) {
            Some((new_idx, changes)) => {
                if let Some(p) = file() {
                    if changes >= 200 {
                        let _ = new_idx.save(&p);
                    }
                }
                Arc::new(new_idx)
            }
            None => idx,
        };
        if let Ok(mut g) = CACHED_INDEX.lock() {
            *g = Some((Arc::clone(&refreshed), Instant::now()));
        }
        return Some(refreshed);
    }
    let loaded = current(allow_build, false);
    if loaded.is_none() && !allow_build {
        build_aside();
        return None;
    }
    let arc = Arc::new(loaded?);
    if let Ok(mut g) = CACHED_INDEX.lock() {
        *g = Some((Arc::clone(&arc), Instant::now()));
    }
    Some(arc)
}

/// Free the cached in-memory index snapshot once search closes.
pub fn release_cache() {
    if let Ok(mut g) = CACHED_INDEX.lock() {
        *g = None;
    }
}

/// Make or update the index in a small program of its own, with low priority: no memory stays behind here.
pub fn build_aside() {
    use std::os::windows::process::CommandExt;
    let exe = aether_core::log::exe_dir().join("aether.exe");
    // CREATE_NO_WINDOW and BELOW_NORMAL_PRIORITY_CLASS
    let _ = std::process::Command::new(exe).arg("index").creation_flags(0x0800_0000 | 0x0000_4000).spawn();
}

/// `aether index`: only one at a time.
pub fn run_aside() -> i32 {
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    let name = to_wide_z("AetherRS-NameIndex");
    // SAFETY: a named mutex held until this program ends.
    let held = unsafe { windows::Win32::System::Threading::CreateMutexW(None, true, pcw(&name)) };
    // SAFETY: directly after the call above.
    if held.is_err() || unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return 0;
    }
    let t = Instant::now();
    match current(true, true) {
        Some(i) => {
            println!("{} files and folders, {} ms", i.len(), t.elapsed().as_millis());
            0
        }
        None => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    struct Tmp(PathBuf);
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn setup(name: &str) -> (Tmp, Vec<String>) {
        let d = std::env::temp_dir().join(format!("aether-pcindex-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Photos\\2025 Bali")).unwrap();
        std::fs::create_dir_all(d.join("Work\\node_modules\\x")).unwrap();
        std::fs::create_dir_all(d.join("Work\\target")).unwrap();
        for (f, n) in [("Photos\\2025 Bali\\beach.jpg", 5000), ("Photos\\Beach list.txt", 10), ("Work\\report final.docx", 3000), ("Work\\target\\report.o", 1), ("Work\\node_modules\\x\\report.js", 1), ("R\u{e9}sum\u{e9}.pdf", 7)] {
            std::fs::write(d.join(f), vec![0u8; n]).unwrap();
        }
        let root = d.to_string_lossy().into_owned();
        (Tmp(d), vec![root])
    }

    fn find(i: &Index, q: &str) -> Vec<String> {
        let h = i.find(q, &|_, _| true, &[], Sort::Best, 50, Instant::now() + Duration::from_secs(5));
        assert_eq!(h.total, h.items.len());
        h.items.iter().map(|&it| i.name(it).to_string()).collect()
    }

    /// Every path the index has, sorted.
    fn all(i: &Index) -> Vec<String> {
        let h = i.find("", &|_, _| true, &[], Sort::Best, 10_000, Instant::now());
        let mut v: Vec<String> = h.items.iter().map(|&it| format!("{} {}", i.path(it).display(), i.size(it))).collect();
        v.sort();
        v
    }

    #[test]
    fn finds_by_name_path_and_kind() {
        let (_t, roots) = setup("find");
        let i = Index::build(&roots, false);
        assert!(i.sound());
        assert_eq!(find(&i, "beach"), ["beach.jpg", "Beach list.txt"]);
        assert_eq!(find(&i, "report"), ["report final.docx", "report.o"], "build output last, packages left out");
        assert_eq!(find(&i, "bali beach"), ["beach.jpg"], "one word in the folder, one in the name");
        assert_eq!(find(&i, "resume"), ["R\u{e9}sum\u{e9}.pdf"]);
        assert_eq!(find(&i, "ext:jpg"), ["beach.jpg"]);
        assert_eq!(find(&i, "size:>2kb size:<4kb"), ["report final.docx"]);
        assert_eq!(find(&i, "beach -jpg"), ["Beach list.txt"]);
        assert_eq!(find(&i, "in:photos ext:txt"), ["Beach list.txt"]);
        assert_eq!(find(&i, "type:folder bali"), ["2025 Bali"]);
        assert_eq!(find(&i, "\"2025 bali\" type:file"), ["beach.jpg"]);
        assert_eq!(find(&i, "ext:txt modified:today"), ["Beach list.txt"]);
        let photos = i.dir_of(&Path::new(&roots[0]).join("PHOTOS")).unwrap();
        let h = i.find("e", &|_, d| !d, &[photos], Sort::Size(false), 10, Instant::now());
        assert_eq!(h.items.iter().map(|&x| i.name(x)).collect::<Vec<_>>(), ["beach.jpg", "Beach list.txt"]);
        assert_eq!(i.dir_of(Path::new("Q:\\none")), None);
    }

    /// The same changes seen through the journal (when the drive has one) and through the folders' dates.
    #[test]
    fn changes_are_picked_up() {
        for journal in [true, false] {
            let (t, roots) = setup(if journal { "usn" } else { "date" });
            let mut i = Index::build(&roots, false);
            if !journal {
                i.drives.iter_mut().for_each(|d| d.journal = 0);
            }
            let d = &t.0;
            std::thread::sleep(Duration::from_millis(30));
            std::fs::write(d.join("Work\\new.txt"), b"abc").unwrap();
            std::fs::remove_file(d.join("Photos\\Beach list.txt")).unwrap();
            std::fs::rename(d.join("Photos\\2025 Bali"), d.join("Photos\\Bali trip")).unwrap();
            std::fs::create_dir_all(d.join("Deep\\er\\est")).unwrap();
            std::fs::write(d.join("Deep\\er\\est\\treasure.txt"), b"x").unwrap();
            std::fs::rename(d.join("Work\\target"), d.join("Deep\\moved")).unwrap();
            let (n, _) = i.refresh(&roots, false).expect("changes seen");
            assert!(n.sound());
            assert_eq!(all(&n), all(&Index::build(&roots, false)), "journal {journal}");
            assert_eq!(find(&n, "treasure"), ["treasure.txt"]);
            assert_eq!(find(&n, "trip"), ["Bali trip", "beach.jpg"]);
            // and a folder deleted with everything in it
            let mut n = n;
            if !journal {
                n.drives.iter_mut().for_each(|d| d.journal = 0);
            }
            std::thread::sleep(Duration::from_millis(30));
            std::fs::remove_dir_all(d.join("Deep")).unwrap();
            let (m, _) = n.refresh(&roots, false).unwrap();
            assert_eq!(all(&m), all(&Index::build(&roots, false)));
        }
    }

    #[test]
    fn saved_and_loaded() {
        let (t, roots) = setup("save");
        let i = Index::build(&roots, false);
        let f = t.0.join("x.idx");
        i.save(&f).unwrap();
        let j = Index::load(&f).unwrap();
        assert_eq!((all(&i), &i.drives), (all(&j), &j.drives));
        // Damaged files are refused, never followed.
        let good = std::fs::read(&f).unwrap();
        for at in (0..good.len()).step_by(7) {
            let mut b = good.clone();
            b[at] ^= 0x5A;
            std::fs::write(&f, &b).unwrap();
            if let Some(k) = Index::load(&f) {
                let _ = all(&k);
            }
        }
        std::fs::write(&f, &good[..good.len() - 3]).unwrap();
        assert!(Index::load(&f).is_none());
    }

    #[test]
    fn sizes_survive_packing() {
        for n in [0u64, 1, 0x7FFF_FFFF, 5 << 30, 1 << 40] {
            assert_eq!(unpack_size(pack_size(n)), n);
        }
    }

    /// Times on the whole PC: `cargo test --release -- --ignored pc_times --nocapture`.
    #[test]
    #[ignore]
    fn pc_times() {
        let roots: Vec<String> = crate::live::fixed_drive_letters().iter().map(|l| format!("{l}:")).collect();
        let f = std::env::temp_dir().join("aether-pc-times.idx");
        let ms = |t: Instant| t.elapsed().as_millis();
        let t = Instant::now();
        let i = Index::build(&roots, false);
        println!("build {} ms: {} folders, {} files", ms(t), i.dirs.len(), i.files.len());
        let t = Instant::now();
        i.save(&f).unwrap();
        println!("save {} ms, {} MB", ms(t), std::fs::metadata(&f).unwrap().len() >> 20);
        for _ in 0..2 {
            let t = Instant::now();
            let i = Index::load(&f).unwrap();
            println!("load {} ms", ms(t));
            let t = Instant::now();
            let r = i.refresh(&roots, false);
            println!("refresh {} ms, {:?} folders", ms(t), r.as_ref().map(|r| r.1));
            let i = r.map_or(i, |r| r.0);
            for q in ["aether", "invoice", "report 2025", "ext:pdf", "size:>1gb", "zzqqxx"] {
                let t = Instant::now();
                let h = i.find(q, &|_, _| true, &[], Sort::Best, 25, Instant::now() + Duration::from_secs(5));
                println!("  {q:<12} {} ms, {} found", ms(t), h.total);
            }
        }
        // What takes the most room: files below each folder name.
        let mut below: HashMap<String, usize> = HashMap::new();
        for d in &i.dirs {
            let mut seen = HashSet::new();
            let (mut at, n) = (d, d.count as usize);
            loop {
                let name = i.dir_name(at).to_lowercase();
                if seen.insert(name.clone()) {
                    *below.entry(name).or_default() += n;
                }
                if at.parent == NONE {
                    break;
                }
                at = &i.dirs[at.parent as usize];
            }
        }
        let mut below: Vec<_> = below.into_iter().collect();
        below.sort_by_key(|b| std::cmp::Reverse(b.1));
        println!("{:?}", &below[..below.len().min(60)]);
        let _ = std::fs::remove_file(&f);
    }
}
