//! Layer 1 (`aether-index::live`): zero-UI multi-threaded live filesystem search & query token matching.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use aether_core::wide::{pcw, to_wide_z};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};

use crate::query::{contains_icase, is_bulk, is_noise, name_relevance, split_query_tokens};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CatFilter {
    All,
    Folders,
    Apps,
    Docs,
    Media,
    Pictures,
    Videos,
    Audio,
    Archives,
    Code,
}

impl CatFilter {
    pub const ALL: [CatFilter; 10] = [
        Self::All,
        Self::Folders,
        Self::Apps,
        Self::Docs,
        Self::Media,
        Self::Pictures,
        Self::Videos,
        Self::Audio,
        Self::Archives,
        Self::Code,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CatFilter::All => "All",
            CatFilter::Folders => "Folders",
            CatFilter::Apps => "Apps",
            CatFilter::Docs => "Docs",
            CatFilter::Media => "Media",
            CatFilter::Pictures => "Pictures",
            CatFilter::Videos => "Videos",
            CatFilter::Audio => "Audio",
            CatFilter::Archives => "Archives",
            CatFilter::Code => "Code",
        }
    }

    pub fn matches(self, name: &str, is_dir: bool) -> bool {
        match self {
            CatFilter::All => true,
            CatFilter::Folders => is_dir,
            CatFilter::Apps => !is_dir && has_ext(name, &["exe", "msi", "lnk", "bat", "cmd", "ps1"]),
            CatFilter::Docs => !is_dir && has_ext(name, &["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "md", "rtf", "odt", "ods", "odp", "csv"]),
            CatFilter::Media => !is_dir && has_ext(name, &["png", "jpg", "jpeg", "webp", "gif", "bmp", "svg", "heic", "tif", "tiff", "mp3", "wav", "flac", "aac", "ogg", "m4a", "mp4", "mkv", "mov", "avi", "webm"]),
            CatFilter::Pictures => !is_dir && has_ext(name, &["png", "jpg", "jpeg", "webp", "gif", "bmp", "svg", "ico", "heic", "heif", "tif", "tiff", "psd", "ai", "eps", "cdr"]),
            CatFilter::Videos => !is_dir && has_ext(name, &["mp4", "mkv", "mov", "avi", "wmv", "webm", "m4v", "mpg", "mpeg", "ts", "flv"]),
            CatFilter::Audio => !is_dir && has_ext(name, &["mp3", "wav", "flac", "aac", "ogg", "m4a", "opus", "wma"]),
            CatFilter::Archives => !is_dir && has_ext(name, &["zip", "7z", "rar", "tar", "gz", "xz", "bz2", "zst", "iso", "cab"]),
            CatFilter::Code => !is_dir && has_ext(name, &["rs", "py", "ts", "tsx", "js", "jsx", "c", "cpp", "h", "hpp", "cs", "go", "java", "json", "toml", "yaml", "yml", "xml", "html", "css", "sql", "sh", "ps1"]),
        }
    }
}

pub fn has_ext(name: &str, exts: &[&str]) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else { return false };
    exts.iter().any(|e| ext.eq_ignore_ascii_case(e))
}

fn ends_with_ext_icase(name: &str, ext_low: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else { return false };
    ext.eq_ignore_ascii_case(ext_low)
}

/// Parse human-readable size suffixes (`10mb`, `500kb`, `2gb`, `1024b`, `4096`) into bytes.
fn parse_size_bytes(raw: &str) -> Option<u64> {
    let s = raw.trim().to_ascii_lowercase();
    let (num_str, mult) = if let Some(n) = s.strip_suffix("gb").or_else(|| s.strip_suffix('g')) {
        (n, 1024u64 * 1024 * 1024)
    } else if let Some(n) = s.strip_suffix("mb").or_else(|| s.strip_suffix('m')) {
        (n, 1024u64 * 1024)
    } else if let Some(n) = s.strip_suffix("kb").or_else(|| s.strip_suffix('k')) {
        (n, 1024u64)
    } else if let Some(n) = s.strip_suffix('b') {
        (n, 1u64)
    } else {
        (s.as_str(), 1u64)
    };
    num_str.trim().parse::<u64>().ok().and_then(|v| v.checked_mul(mult))
}

fn match_size_expr(size: u64, expr: &str) -> bool {
    if let Some((lo, hi)) = expr.split_once("..") {
        let lo_ok = lo.trim().is_empty() || parse_size_bytes(lo).is_some_and(|v| size >= v);
        let hi_ok = hi.trim().is_empty() || parse_size_bytes(hi).is_some_and(|v| size <= v);
        return lo_ok && hi_ok;
    }
    if let Some(rhs) = expr.strip_prefix(">=") {
        parse_size_bytes(rhs).is_some_and(|v| size >= v)
    } else if let Some(rhs) = expr.strip_prefix("<=") {
        parse_size_bytes(rhs).is_some_and(|v| size <= v)
    } else if let Some(rhs) = expr.strip_prefix('>') {
        parse_size_bytes(rhs).is_some_and(|v| size > v)
    } else if let Some(rhs) = expr.strip_prefix('<') {
        parse_size_bytes(rhs).is_some_and(|v| size < v)
    } else {
        parse_size_bytes(expr).is_some_and(|v| size == v)
    }
}

fn match_time_expr(path: &Path, expr: &str, use_created: bool) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return false };
    let t = if use_created { meta.created() } else { meta.modified() };
    let Ok(ts) = t else { return false };
    let Ok(age) = std::time::SystemTime::now().duration_since(ts) else { return true };
    let secs = age.as_secs();
    match expr {
        "today" | "1d" => secs <= 86_400,
        "week" | "this_week" | "7d" => secs <= 7 * 86_400,
        "month" | "this_month" | "30d" => secs <= 30 * 86_400,
        "year" | "this_year" | "365d" => secs <= 365 * 86_400,
        _ => false,
    }
}

fn match_kind(name: &str, is_dir: bool, kind: &str) -> bool {
    match kind {
        "folder" | "dir" => is_dir,
        "file" => !is_dir,
        "picture" | "pictures" | "photo" | "image" => CatFilter::Pictures.matches(name, is_dir),
        "video" | "videos" => CatFilter::Videos.matches(name, is_dir),
        "music" | "audio" => CatFilter::Audio.matches(name, is_dir),
        "document" | "documents" | "doc" | "docs" => CatFilter::Docs.matches(name, is_dir),
        "archive" | "archives" | "zip" => CatFilter::Archives.matches(name, is_dir),
        "code" | "source" => CatFilter::Code.matches(name, is_dir),
        "app" | "apps" | "program" => CatFilter::Apps.matches(name, is_dir),
        "media" => CatFilter::Media.matches(name, is_dir),
        _ => false,
    }
}

pub fn match_token_core(name: &str, dir: &str, is_dir: bool, size: u64, t: &str, lazy_path: bool) -> bool {
    if let Some(neg) = t.strip_prefix('-').or_else(|| t.strip_prefix('!')) {
        if neg.is_empty() {
            return true;
        }
        return !match_token_core(name, dir, is_dir, size, neg, lazy_path);
    }
    if let Some(ext) = t.strip_prefix("*.").or_else(|| t.strip_prefix("ext:")) {
        let exts = ext.trim_start_matches('.');
        !exts.is_empty() && exts.split(',').any(|e| !e.is_empty() && ends_with_ext_icase(name, e.trim_start_matches('.')))
    } else if let Some(folder) = t.strip_prefix("folder:").or_else(|| t.strip_prefix("in:")) {
        !folder.is_empty() && contains_icase(dir, folder)
    } else if let Some(ty) = t.strip_prefix("type:").or_else(|| t.strip_prefix("is:")).or_else(|| t.strip_prefix("kind:")) {
        match_kind(name, is_dir, ty)
    } else if let Some(expr) = t.strip_prefix("size:") {
        if is_dir {
            return false;
        }
        let eff_size = if size == 0 && lazy_path {
            std::fs::metadata(Path::new(dir).join(name)).map(|m| m.len()).unwrap_or(0)
        } else {
            size
        };
        match_size_expr(eff_size, expr)
    } else if let Some(expr) = t.strip_prefix("modified:").or_else(|| t.strip_prefix("date:")) {
        if !lazy_path {
            return true;
        }
        match_time_expr(&Path::new(dir).join(name), expr, false)
    } else if let Some(expr) = t.strip_prefix("created:") {
        if !lazy_path {
            return true;
        }
        match_time_expr(&Path::new(dir).join(name), expr, true)
    } else if let Some(val) = t.strip_prefix("hidden:") {
        if !lazy_path {
            return true;
        }
        use std::os::windows::fs::MetadataExt;
        let is_hidden = std::fs::metadata(Path::new(dir).join(name))
            .map(|m| (m.file_attributes() & 0x2) != 0)
            .unwrap_or(false);
        match val {
            "only" | "yes" | "true" | "1" => is_hidden,
            "no" | "false" | "0" => !is_hidden,
            _ => true,
        }
    } else if let Some(needle) = t.strip_prefix("content:") {
        if !lazy_path {
            return true;
        }
        if is_dir {
            return false;
        }
        let n = needle.trim().trim_matches('"');
        !n.is_empty() && crate::content::file_has(&Path::new(dir).join(name), n)
    } else {
        contains_icase(name, t) || contains_icase(dir, t)
    }
}

/// Pure search matcher supporting tokens, `"quoted phrases"`, `-exclude`, `*.ext`, `ext:rs,toml`,
/// `folder:src`, `type:folder|file`, `size:>10mb`, `size:<500kb`, `modified:today|week|month`.
pub fn filter_query_matches_with_size(name: &str, dir: &str, size: u64, query: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    split_query_tokens(&q).iter().all(|t| match_token_core(name, dir, false, size, t, false))
}

/// Pure search matcher supporting space-separated tokens, `*.ext`, `ext:`, and `folder:` operators.
pub fn filter_query_matches(name_low: &str, dir_low: &str, query: &str) -> bool {
    filter_query_matches_with_size(name_low, dir_low, 0, query)
}

/// Result of `find_live`.
pub struct Found {
    /// Best matches first: (path, is folder, size).
    pub hits: Vec<(String, bool, u64)>,
    /// All matches, also those left out.
    pub total: usize,
    /// false = the time ran out before every folder was read.
    pub complete: bool,
    /// Caches, packages and build folders were not read, because there were results without them.
    pub skipped: bool,
}

pub fn fixed_drive_letters() -> Vec<char> {
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if (mask & (1 << i)) != 0 {
            let letter = (b'A' + i as u8) as char;
            let root = to_wide_z(&format!("{letter}:\\"));
            // DRIVE_FIXED = 3
            if unsafe { GetDriveTypeW(pcw(&root)) } == 3 {
                out.push(letter);
            }
        }
    }
    if out.is_empty() {
        out.push('C');
    }
    out
}

/// Where a search of the whole PC looks: every fixed drive without Windows and the program folders.
pub fn pc_roots() -> Vec<PathBuf> {
    const SKIP: [&str; 6] = ["windows", "program files", "program files (x86)", "programdata", "recovery", "msocache"];
    let mut out = Vec::new();
    for d in fixed_drive_letters() {
        let Ok(rd) = std::fs::read_dir(format!("{d}:\\")) else { continue };
        out.extend(rd.flatten().map(|e| e.path()).filter(|p| {
            let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            p.is_dir() && !is_noise(&n) && !SKIP.contains(&n.as_str())
        }));
    }
    out
}

/// Search names on disk right now, without an index or a window, on several threads for at most `budget`.
/// `skip_bulk`: read caches and build folders only when nothing else was found.
pub fn find_live(roots: Vec<PathBuf>, query: &str, limit: usize, budget: Duration, skip_bulk: bool) -> Found {
    let tokens = split_query_tokens(&query.trim().to_ascii_lowercase());
    let needle = tokens
        .iter()
        .find(|t| !t.starts_with(['-', '!']) && !t.contains([':', '*']))
        .map(|t| t.trim_matches('"').to_string())
        .unwrap_or_default();
    let slow = |t: &str| ["size:", "modified:", "date:"].iter().any(|p| t.trim_start_matches(['-', '!']).starts_with(p));
    let end = Instant::now() + budget;
    let todo = Mutex::new((roots, Vec::<PathBuf>::new(), 0usize));
    let hits = Mutex::new((Vec::<(u8, usize, String, bool, u64)>::new(), 0usize));
    let late = std::sync::atomic::AtomicBool::new(false);
    let work = || loop {
        if Instant::now() > end {
            late.store(true, std::sync::atomic::Ordering::Relaxed);
            return;
        }
        let next = {
            let mut t = todo.lock().unwrap_or_else(|e| e.into_inner());
            let d = t.0.pop().or_else(|| {
                if t.2 > 0 || (skip_bulk && hits.lock().is_ok_and(|h| h.1 > 0)) { None } else { t.1.pop() }
            });
            match d {
                Some(d) => {
                    t.2 += 1;
                    Some(d)
                }
                None if t.2 == 0 => return,
                None => None,
            }
        };
        let Some(dir) = next else {
            std::thread::sleep(Duration::from_millis(1));
            continue;
        };
        let (mut folders, mut bulk, mut found) = (Vec::new(), Vec::new(), Vec::new());
        if let Ok(rd) = std::fs::read_dir(&dir) {
            let shown = dir.to_string_lossy();
            for e in rd.flatten() {
                let Ok(ft) = e.file_type() else { continue };
                if ft.is_symlink() {
                    continue;
                }
                let name = e.file_name().to_string_lossy().into_owned();
                if ft.is_dir() && is_noise(&name) {
                    continue;
                }
                let size = if ft.is_dir() { 0 } else { e.metadata().map(|m| m.len()).unwrap_or(0) };
                let hit = |lazy: bool| {
                    tokens
                        .iter()
                        .filter(|t| slow(t) == lazy)
                        .all(|t| match_token_core(&name, &shown, ft.is_dir(), size, t, lazy))
                };
                if hit(false) && hit(true) {
                    found.push((
                        name_relevance(&name.to_ascii_lowercase(), &needle),
                        name.len(),
                        e.path().to_string_lossy().into_owned(),
                        ft.is_dir(),
                        size,
                    ));
                }
                if ft.is_dir() {
                    if is_bulk(&name) { &mut bulk } else { &mut folders }.push(e.path());
                }
            }
        }
        {
            let mut t = todo.lock().unwrap_or_else(|e| e.into_inner());
            t.0.extend(folders);
            t.1.extend(bulk);
            t.2 -= 1;
        }
        if !found.is_empty() {
            let mut h = hits.lock().unwrap_or_else(|e| e.into_inner());
            h.1 += found.len();
            h.0.extend(found);
            if h.0.len() > 20_000 {
                h.0.sort();
                h.0.truncate(limit);
            }
        }
    };
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8);
    std::thread::scope(|s| {
        for _ in 0..n {
            s.spawn(work);
        }
    });
    let (mut v, total) = hits.into_inner().unwrap_or_else(|e| e.into_inner());
    v.sort();
    v.truncate(limit);
    Found {
        hits: v.into_iter().map(|(_, _, p, d, n)| (p, d, n)).collect(),
        total,
        complete: !late.into_inner(),
        skipped: todo.into_inner().is_ok_and(|t| !t.1.is_empty()),
    }
}
