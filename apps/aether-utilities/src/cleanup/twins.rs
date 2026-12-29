//! Files that are there more than once. The size sorts out nearly everything, a look at the beginning and the end most of
//! the rest, and what is left is compared byte by byte: only files that are really the same are shown.
//!
//! Folders of Windows and of programs are left out. The same library in two of them is no waste: each program needs its
//! own copy.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};

/// Smaller files are not worth the time.
pub const SMALLEST: u64 = 1 << 20;
/// So much of the beginning and of the end is read first.
const EDGE: usize = 64 << 10;
const PIECE: usize = 1 << 20;

/// Bytes to read at most, and read so far, for the text meanwhile.
pub static TOTAL: AtomicU64 = AtomicU64::new(0);
pub static READ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Copy {
    pub path: String,
    /// When it was changed last; another time later means that it is no longer the file that was compared.
    pub changed: u64,
    /// Chosen for the Recycle Bin.
    pub marked: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub bytes: u64,
    pub files: Vec<Copy>,
}

impl Group {
    /// What the copies take beyond the one file that is needed.
    pub fn spare(&self) -> u64 {
        self.bytes * (self.files.len() as u64).saturating_sub(1)
    }

    /// Choose or leave a file. `false` = refused: the last one of a group always stays.
    pub fn mark(&mut self, i: usize) -> bool {
        let left = self.files.iter().filter(|f| !f.marked).count();
        match self.files.get_mut(i) {
            Some(f) if f.marked => f.marked = false,
            Some(f) if left > 1 => f.marked = true,
            _ => return false,
        }
        true
    }

    /// Choose all but one. The one that stays is the original as far as one can tell: not in Downloads, without "(1)" in
    /// its name, the oldest, and the one with the shortest path.
    pub fn mark_extra(&mut self) {
        let best = (0..self.files.len()).min_by_key(|&i| rank(&self.files[i]));
        for (i, f) in self.files.iter_mut().enumerate() {
            f.marked = Some(i) != best;
        }
    }
}

fn rank(f: &Copy) -> (bool, bool, u64, usize, &str) {
    let low = f.path.to_lowercase();
    let name = low.rsplit('\\').next().unwrap_or("");
    let stem = name.rsplit_once('.').map_or(name, |n| n.0);
    let numbered = stem.strip_suffix(')').and_then(|s| s.rsplit_once(" (")).is_some_and(|n| !n.1.is_empty() && n.1.bytes().all(|b| b.is_ascii_digit()));
    (low.contains("\\downloads\\"), numbered || stem.contains(" - copy"), f.changed, f.path.len(), &f.path)
}

/// Does this file belong to Windows or to a program? Then a second one of it is meant to be there.
pub fn theirs(path: &str) -> bool {
    const TOP: &[&str] = &["windows", "windows.old", "program files", "program files (x86)", "programdata", "recovery", "system volume information", "xboxgames", "msys64"];
    const ANYWHERE: &[&str] = &["appdata", "node_modules", "steamapps", "windowsapps"];
    let low = path.to_lowercase();
    let mut dirs: Vec<&str> = low.split('\\').collect();
    dirs.pop();
    dirs.iter().enumerate().skip(1).any(|(i, d)| d.starts_with(['.', '$']) || ANYWHERE.contains(d) || (i == 1 && TOP.contains(d)))
}

/// A file open for comparing, with what tells it apart from others.
struct Opened {
    file: File,
    /// Drive and number: two names of the very same file share them, and removing one of them frees nothing.
    id: (u32, u64),
    changed: u64,
}

fn open(path: &str, bytes: u64) -> Option<Opened> {
    const QUIET: u32 = 0x0800_0000 | 0x0010_0000; // FILE_FLAG_SEQUENTIAL_SCAN | FILE_FLAG_OPEN_NO_RECALL: no download
    let file = std::fs::OpenOptions::new().read(true).custom_flags(QUIET).open(path).ok()?;
    let mut i = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open, `i` lives for the call.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut i) }.ok()?;
    let size = u64::from(i.nFileSizeHigh) << 32 | u64::from(i.nFileSizeLow);
    let id = (i.dwVolumeSerialNumber, u64::from(i.nFileIndexHigh) << 32 | u64::from(i.nFileIndexLow));
    let changed = u64::from(i.ftLastWriteTime.dwHighDateTime) << 32 | u64::from(i.ftLastWriteTime.dwLowDateTime);
    (size == bytes).then_some(Opened { file, id, changed })
}

/// Beginning and end. Only to sort: equal ones are compared in full afterwards.
fn edges(f: &mut File, bytes: u64) -> Option<Vec<u8>> {
    let mut b = vec![0u8; EDGE.min(bytes as usize)];
    f.read_exact(&mut b).ok()?;
    let mut e = vec![0u8; b.len()];
    f.seek(SeekFrom::Start(bytes - e.len() as u64)).ok()?;
    f.read_exact(&mut e).ok()?;
    b.extend(e);
    Some(b)
}

/// Fill `b` as far as the file goes.
fn fill(f: &mut File, b: &mut [u8]) -> Option<usize> {
    let mut n = 0;
    while n < b.len() {
        match f.read(&mut b[n..]).ok()? {
            0 => break,
            k => n += k,
        }
    }
    Some(n)
}

/// The same from the first byte to the last? None = one of them can't be read, or it was told to stop.
fn same(a: &mut File, b: &mut File, goes_on: &dyn Fn() -> bool) -> Option<bool> {
    a.seek(SeekFrom::Start(0)).ok()?;
    b.seek(SeekFrom::Start(0)).ok()?;
    let (mut x, mut y) = (vec![0u8; PIECE], vec![0u8; PIECE]);
    loop {
        if !goes_on() {
            return None;
        }
        let (n, m) = (fill(a, &mut x)?, fill(b, &mut y)?);
        READ.fetch_add(n as u64, Ordering::Relaxed);
        if n != m || x[..n] != y[..m] {
            return Some(false);
        }
        if n == 0 {
            return Some(true);
        }
    }
}

/// Of files with the same size: which are really the same?
fn sort_out(bytes: u64, paths: &[String], goes_on: &dyn Fn() -> bool) -> Vec<Group> {
    let mut alike: HashMap<Vec<u8>, Vec<(&String, u64)>> = HashMap::new();
    let mut known = std::collections::HashSet::new();
    for p in paths {
        if !goes_on() {
            return Vec::new();
        }
        let Some(mut o) = open(p, bytes) else { continue };
        if !known.insert(o.id) {
            continue;
        }
        if let Some(e) = edges(&mut o.file, bytes) {
            alike.entry(e).or_default().push((p, o.changed));
        }
    }
    let mut out = Vec::new();
    for some in alike.into_values().filter(|s| s.len() > 1) {
        // One file stands for each content that was met.
        let mut met: Vec<(File, Vec<Copy>)> = Vec::new();
        for (p, changed) in some {
            let Some(mut o) = open(p, bytes) else { continue };
            let copy = Copy { path: p.clone(), changed, marked: false };
            let mut at = None;
            for (i, (first, _)) in met.iter_mut().enumerate() {
                match same(first, &mut o.file, goes_on) {
                    Some(true) => {
                        at = Some(i);
                        break;
                    }
                    Some(false) => {}
                    None if !goes_on() => return Vec::new(),
                    None => {}
                }
            }
            match at {
                Some(i) => met[i].1.push(copy),
                None => met.push((o.file, vec![copy])),
            }
        }
        out.extend(met.into_iter().filter(|m| m.1.len() > 1).map(|(_, files)| Group { bytes, files }));
    }
    out
}

/// The groups of equal files, those that waste the most first. `sizes` = files with the same size.
pub fn find(sizes: &[(u64, Vec<String>)], goes_on: &dyn Fn() -> bool) -> Vec<Group> {
    READ.store(0, Ordering::Relaxed);
    TOTAL.store(sizes.iter().map(|s| s.0 * (s.1.len() as u64).saturating_sub(1)).sum(), Ordering::Relaxed);
    let mut out = Vec::new();
    let mut before = 0;
    for (bytes, paths) in sizes {
        if !goes_on() {
            break;
        }
        out.extend(sort_out(*bytes, paths, goes_on));
        // Files that differed early were not read to the end; they count as done all the same.
        before += bytes * (paths.len() as u64).saturating_sub(1);
        READ.store(before, Ordering::Relaxed);
    }
    for g in &mut out {
        g.files.sort_by(|a, b| a.path.cmp(&b.path));
    }
    out.sort_by(|a, b| b.spare().cmp(&a.spare()).then_with(|| a.files[0].path.cmp(&b.files[0].path)));
    out
}

/// Is the file still the one that was compared?
fn unchanged(f: &Copy, bytes: u64) -> bool {
    std::fs::symlink_metadata(&f.path).is_ok_and(|m| m.is_file() && m.len() == bytes && m.last_write_time() == f.changed)
}

/// The chosen files that may go: unchanged since they were compared, and with a copy that stays and is unchanged as well.
pub fn may_go(groups: &[Group]) -> Vec<String> {
    let mut out = Vec::new();
    for g in groups.iter().filter(|g| g.files.iter().any(|f| f.marked)) {
        if g.files.iter().any(|f| !f.marked && unchanged(f, g.bytes)) {
            out.extend(g.files.iter().filter(|f| f.marked && unchanged(f, g.bytes)).map(|f| f.path.clone()));
        }
    }
    out
}

/// Forget files that are gone, and groups in which only one is left.
pub fn tidy(groups: &mut Vec<Group>) {
    for g in groups.iter_mut() {
        g.files.retain(|f| std::path::Path::new(&f.path).exists());
    }
    groups.retain(|g| g.files.len() > 1);
}

/// The lines of the list: a heading for each group (None) and its files. The filter looks at the whole path.
pub fn rows(groups: &[Group], filter: &str) -> Vec<(usize, Option<usize>)> {
    let f = filter.to_lowercase();
    let mut out = Vec::new();
    for (i, g) in groups.iter().enumerate() {
        if f.is_empty() || g.files.iter().any(|c| c.path.to_lowercase().contains(&f)) {
            out.push((i, None));
            out.extend((0..g.files.len()).map(|k| (i, Some(k))));
        }
    }
    out
}

/// Number and size of the chosen files.
pub fn chosen(groups: &[Group]) -> (u64, u64) {
    groups.iter().flat_map(|g| g.files.iter().filter(|f| f.marked).map(|_| g.bytes)).fold((0, 0), |s, b| (s.0 + 1, s.1 + b))
}
