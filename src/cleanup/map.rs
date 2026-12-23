//! The disk map: what fills a drive, as boxes as large as the folders and files they stand for. It only reads; nothing
//! can be deleted from here.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub name: String,
    pub bytes: u64,
    pub files: u64,
    pub folder: bool,
    /// Largest first. What is too small to see is counted in the folder but not listed.
    pub kids: Vec<Node>,
}

/// Seen so far, for the text while reading.
pub static BYTES: AtomicU64 = AtomicU64::new(0);

/// A folder lists this many entries; more boxes could not be told apart.
const LISTED: usize = 60;
/// Entries below this part of their folder are not worth a box.
const SMALLEST: f64 = 0.0005;
const DEEPEST: usize = 60;

/// Read everything below `dir`. `goes_on` says no when another drive was chosen meanwhile. Links to other places are
/// skipped, otherwise a folder would be counted twice or without end.
pub fn read(dir: &Path, goes_on: &(dyn Fn() -> bool + Sync)) -> Node {
    BYTES.store(0, Ordering::Relaxed);
    let (mut top, dirs) = list(dir);
    // The folders of the first level are shared between a few threads: the disk is quick, waiting for it is not.
    let next = AtomicUsize::new(0);
    let done = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..3 {
            s.spawn(|| {
                // Reading a whole disk must not slow down what the user is doing.
                // SAFETY: only changes this thread.
                unsafe {
                    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
                }
                while let Some(d) = dirs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let n = below(&dir.join(d), d.clone(), 1, goes_on);
                    done.lock().unwrap_or_else(|e| e.into_inner()).push(n);
                }
            });
        }
    });
    top.kids.extend(done.into_inner().unwrap_or_default());
    finish(&mut top);
    top.name = dir.to_string_lossy().into_owned();
    top
}

/// The files directly in `dir`, and the names of its folders.
fn list(dir: &Path) -> (Node, Vec<String>) {
    use std::os::windows::fs::MetadataExt;
    const LINK: u32 = 0x400; // FILE_ATTRIBUTE_REPARSE_POINT
    const ONLINE: u32 = 0x40_0000; // FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: in the cloud, takes no room here
    let mut n = Node { folder: true, ..Default::default() };
    let mut dirs = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        // On Windows this comes with the listing and opens no file.
        let Ok(m) = e.metadata() else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        let a = m.file_attributes();
        if m.is_dir() {
            if a & LINK == 0 || a & ONLINE != 0 {
                dirs.push(name);
            }
        } else if a & ONLINE == 0 {
            n.kids.push(Node { name, bytes: m.len(), files: 1, ..Default::default() });
        }
    }
    (n, dirs)
}

fn below(dir: &Path, name: String, depth: usize, goes_on: &(dyn Fn() -> bool + Sync)) -> Node {
    let (mut n, dirs) = if goes_on() && depth < DEEPEST { list(dir) } else { Default::default() };
    BYTES.fetch_add(n.kids.iter().map(|k| k.bytes).sum(), Ordering::Relaxed);
    for d in dirs {
        let k = below(&dir.join(&d), d, depth + 1, goes_on);
        n.kids.push(k);
    }
    n.name = name;
    n.folder = true;
    finish(&mut n);
    n
}

/// Add up, sort, and forget what is too small.
fn finish(n: &mut Node) {
    n.bytes = n.kids.iter().map(|k| k.bytes).sum();
    n.files = n.kids.iter().map(|k| k.files).sum();
    n.kids.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    let least = (n.bytes as f64 * SMALLEST) as u64;
    let keep = n.kids.iter().take(LISTED).take_while(|k| k.bytes > least).count();
    n.kids.truncate(keep);
    n.kids.shrink_to_fit();
}

/// The folder reached by going into these entries, one after the other.
pub fn at<'a>(root: &'a Node, way: &[usize]) -> Option<&'a Node> {
    way.iter().try_fold(root, |n, i| n.kids.get(*i))
}

/// Its place on the disk.
pub fn path(root: &Node, way: &[usize]) -> PathBuf {
    let mut p = PathBuf::from(&root.name);
    let mut n = root;
    for i in way {
        let Some(k) = n.kids.get(*i) else { break };
        p.push(&k.name);
        n = k;
    }
    p
}

/// left, top, right, bottom
pub type Area = [f32; 4];

/// Share `r` between `sizes` (largest first) in boxes that are as square as possible, so they can be compared and
/// clicked. The boxes fill `r` without gaps or overlap.
pub fn boxes(sizes: &[u64], r: Area) -> Vec<Area> {
    let all: f64 = sizes.iter().map(|s| *s as f64).sum();
    let mut out = Vec::with_capacity(sizes.len());
    let [mut l, mut t, right, bottom] = r.map(f64::from);
    if all <= 0.0 || right <= l || bottom <= t {
        return vec![[r[0], r[1], r[0], r[1]]; sizes.len()];
    }
    let unit = (right - l) * (bottom - t) / all;
    let mut i = 0;
    while i < sizes.len() {
        let (w, h) = (right - l, bottom - t);
        let side = w.min(h).max(1e-6);
        // Put boxes in one row as long as that makes the flattest of them squarer.
        let worst = |sum: f64, big: f64, small: f64| (side * side * big / (sum * sum)).max(sum * sum / (side * side * small.max(1e-9)));
        let big = sizes[i] as f64 * unit;
        let (mut sum, mut n) = (big, 1);
        while i + n < sizes.len() {
            let next = sizes[i + n] as f64 * unit;
            if next <= 0.0 || worst(sum + next, big, next) > worst(sum, big, sizes[i + n - 1] as f64 * unit) {
                break;
            }
            sum += next;
            n += 1;
        }
        let thick = sum / side;
        let last = i + n >= sizes.len();
        let mut at = 0.0;
        for k in 0..n {
            let len = if sum > 0.0 { sizes[i + k] as f64 * unit / thick.max(1e-9) } else { 0.0 };
            let end = if k + 1 == n { side } else { at + len };
            out.push(if w >= h {
                [l, t + at, if last { right } else { l + thick }, t + end]
            } else {
                [l + at, t, l + end, if last { bottom } else { t + thick }]
            }
            .map(|v| v as f32));
            at = end;
        }
        if w >= h {
            l += thick;
        } else {
            t += thick;
        }
        i += n;
    }
    out
}

/// Kinds of files, so that the map says something at a glance: a hue for each.
pub fn hue(name: &str, folder: bool) -> (u8, u8, u8) {
    if folder {
        return (74, 118, 214);
    }
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" => (214, 84, 120),
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "bmp" | "psd" | "raw" => (222, 150, 58),
        "mp3" | "flac" | "wav" | "ogg" | "m4a" => (156, 98, 220),
        "zip" | "7z" | "rar" | "iso" | "vdi" | "vhdx" | "cab" | "msi" => (52, 160, 140),
        "exe" | "dll" | "sys" | "pak" | "bin" | "dat" => (112, 124, 148),
        "pdf" | "docx" | "xlsx" | "pptx" | "txt" | "md" => (86, 170, 84),
        _ => (128, 136, 152),
    }
}
