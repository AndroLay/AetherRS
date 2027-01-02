//! The disk map: what fills a drive, as boxes as large as the folders and files they stand for. It only reads; nothing
//! can be deleted from here.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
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

/// Files with the same ending.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kind {
    pub ext: String,
    pub bytes: u64,
    pub files: u64,
}

/// Everything one reading brings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub root: Node,
    /// The largest files, wherever they are.
    pub big: Vec<(u64, String)>,
    pub kinds: Vec<Kind>,
    /// Files of the same size, which may be the same file twice (twins.rs).
    pub same: Vec<(u64, Vec<String>)>,
}

/// What is noted on the way: only the largest files, and sums.
#[derive(Default)]
struct Bag {
    big: std::collections::BinaryHeap<std::cmp::Reverse<(u64, String)>>,
    kinds: std::collections::HashMap<String, (u64, u64)>,
    same: std::collections::HashMap<u64, Vec<String>>,
}

/// So many of the largest files are kept.
pub const BIGGEST: usize = 3000;

impl Bag {
    fn add(&mut self, dir: &Path, files: &[Node]) {
        for f in files {
            let ext = f.name.rsplit_once('.').map_or("", |e| e.1);
            // Endings that are really numbers or random names would fill the list.
            let ext = if ext.len() <= 12 && !ext.contains(' ') { ext.to_lowercase() } else { String::new() };
            let k = self.kinds.entry(ext).or_default();
            (k.0, k.1) = (k.0 + f.bytes, k.1 + 1);
            if f.bytes >= super::twins::SMALLEST {
                let p = dir.join(&f.name).to_string_lossy().into_owned();
                if !super::twins::theirs(&p) {
                    self.same.entry(f.bytes).or_default().push(p);
                }
            }
            if self.big.len() < BIGGEST || self.big.peek().is_some_and(|s| s.0 .0 < f.bytes) {
                self.big.push(std::cmp::Reverse((f.bytes, dir.join(&f.name).to_string_lossy().into_owned())));
                if self.big.len() > BIGGEST {
                    self.big.pop();
                }
            }
        }
    }
    fn join(&mut self, other: Self) {
        for s in other.big {
            self.big.push(s);
            if self.big.len() > BIGGEST {
                self.big.pop();
            }
        }
        for (e, v) in other.kinds {
            let k = self.kinds.entry(e).or_default();
            (k.0, k.1) = (k.0 + v.0, k.1 + v.1);
        }
        for (b, p) in other.same {
            self.same.entry(b).or_default().extend(p);
        }
    }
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
    read_all(dir, goes_on).root
}

/// The same with the largest files and the kinds of files.
pub fn read_all(dir: &Path, goes_on: &(dyn Fn() -> bool + Sync)) -> Found {
    BYTES.store(0, Ordering::Relaxed);
    // A folder whose entries are known, while the ones below it are still being read.
    struct Open {
        up: Option<Arc<Open>>,
        node: Mutex<Node>,
        left: AtomicUsize,
    }
    let ready = Mutex::new(Node::default());
    // The last one below a folder closes it, and perhaps the ones above it as well.
    let close = |mut o: Arc<Open>| loop {
        let mut n = std::mem::take(&mut *o.node.lock().unwrap_or_else(|e| e.into_inner()));
        finish(&mut n);
        let Some(up) = o.up.clone() else {
            *ready.lock().unwrap_or_else(|e| e.into_inner()) = n;
            return;
        };
        up.node.lock().unwrap_or_else(|e| e.into_inner()).kids.push(n);
        if up.left.fetch_sub(1, Ordering::AcqRel) > 1 {
            return;
        }
        o = up;
    };
    let start = vec![(dir.to_path_buf(), String::new(), 0usize, None::<Arc<Open>>)];
    let bags = super::walk::pool(start, &Bag::default, &|(dir, name, depth, up): (PathBuf, String, usize, Option<Arc<Open>>), bag: &mut Bag, more| {
        let (mut n, dirs) = if goes_on() && depth < DEEPEST { list(&dir) } else { Default::default() };
        bag.add(&dir, &n.kids);
        BYTES.fetch_add(n.kids.iter().map(|k| k.bytes).sum(), Ordering::Relaxed);
        (n.name, n.folder) = (name, true);
        let o = Arc::new(Open { up, node: Mutex::new(n), left: AtomicUsize::new(dirs.len()) });
        if dirs.is_empty() {
            return close(o);
        }
        more.extend(dirs.into_iter().map(|d| (dir.join(&d), d, depth + 1, Some(Arc::clone(&o)))));
    });
    let mut top = ready.into_inner().unwrap_or_default();
    top.name = dir.to_string_lossy().into_owned();
    let mut bag = Bag::default();
    bags.into_iter().for_each(|b| bag.join(b));
    let mut big: Vec<(u64, String)> = bag.big.into_iter().map(|r| r.0).collect();
    big.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut kinds: Vec<Kind> = bag.kinds.into_iter().map(|(ext, (bytes, files))| Kind { ext, bytes, files }).collect();
    kinds.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.ext.cmp(&b.ext)));
    let mut same: Vec<(u64, Vec<String>)> = bag.same.into_iter().filter(|s| s.1.len() > 1).collect();
    same.sort_by_key(|s| std::cmp::Reverse(s.0 * (s.1.len() as u64 - 1)));
    Found { root: top, big, kinds, same }
}

/// The files directly in `dir`, and the names of its folders.
fn list(dir: &Path) -> (Node, Vec<String>) {
    let mut n = Node { folder: true, ..Default::default() };
    let mut dirs = Vec::new();
    super::walk::list(dir, &mut |e| {
        if e.folder {
            if !e.link {
                dirs.push(e.name);
            }
        } else if !e.online {
            n.kids.push(Node { name: e.name, bytes: e.bytes, files: 1, ..Default::default() });
        }
    });
    (n, dirs)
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

/// Soft Obsidian categorical palette for treemap entries: differentiates well-known top-level folders
/// (Users, Windows, Program Files, Temp, System/Pagefile, Games/Media, Dev) harmoniously without harsh gray monotony.
pub fn tone(n: &Node) -> (u8, u8, u8) {
    let low = n.name.to_ascii_lowercase();
    if n.folder {
        if low == "users" || low == "home" || low == "documents" || low == "desktop" || low == "downloads" {
            return (78, 128, 224); // Soft Obsidian Blue
        }
        if low == "windows" || low == "winsxs" || low == "system32" || low == "syswow64" {
            return (104, 114, 198); // Cool Slate Indigo
        }
        if low.starts_with("program files") || low == "programdata" || low == "applications" || low == "apps" {
            return (54, 156, 168); // Deep Teal Cyan
        }
        if low.contains("temp") || low.contains("cache") || low == "tmp" || low == "logs" {
            return (206, 142, 62); // Warm Amber
        }
        if low.contains("appdata") || low.contains("system volume") || low.contains("recovery") || low.starts_with('$') {
            return (148, 96, 196); // Soft Violet
        }
        if low.contains("dev") || low.contains("code") || low.contains("project") || low.contains("repo") || low.contains("rust") || low == "target" || low == "node_modules" {
            return (64, 168, 122); // Muted Emerald
        }
        if low.contains("game") || low.contains("steam") || low.contains("video") || low.contains("media") || low.contains("picture") {
            return (198, 86, 126); // Soft Rose
        }
        // Fallback: deterministic soft categorical tone based on folder name hash (or dominant media file inside)
        let mut at = n;
        while let Some(k) = at.kids.first().filter(|_| at.folder) {
            at = k;
        }
        let h = hue(&at.name, at.folder);
        if h != (128, 136, 152) && h != (112, 124, 148) {
            return h;
        }
        const SOFT_CATS: [(u8, u8, u8); 6] = [
            (78, 126, 206),
            (62, 154, 156),
            (132, 102, 196),
            (84, 158, 114),
            (194, 132, 74),
            (178, 96, 134),
        ];
        let hash = low.bytes().fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize));
        return SOFT_CATS[hash % SOFT_CATS.len()];
    }
    if low == "pagefile.sys" || low == "hiberfil.sys" || low == "swapfile.sys" {
        return (162, 92, 144); // Muted System Plum
    }
    hue(&n.name, false)
}

/// Kinds of files, so that the map says something at a glance: a hue for each.
pub fn hue(name: &str, folder: bool) -> (u8, u8, u8) {
    if folder {
        return (78, 128, 224);
    }
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" => (202, 84, 124),
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "bmp" | "psd" | "raw" => (210, 144, 62),
        "mp3" | "flac" | "wav" | "ogg" | "m4a" => (148, 98, 210),
        "zip" | "7z" | "rar" | "iso" | "vdi" | "vhdx" | "cab" | "msi" => (54, 158, 144),
        "exe" | "dll" | "sys" | "pak" | "bin" | "dat" => (96, 118, 168),
        "pdf" | "docx" | "xlsx" | "pptx" | "txt" | "md" => (76, 164, 108),
        "rs" | "ts" | "js" | "py" | "cpp" | "c" | "go" | "json" | "toml" => (72, 144, 198),
        _ => (114, 124, 152),
    }
}
