//! ZIP files with all cores of the processor.
//!
//! Large files are cut into pieces that are compressed at the same time. Each piece knows the last 32 KB before it, so the
//! result is as small as from one piece, and any ZIP program can open it. Reading and writing keep only a few pieces in
//! memory, however large the files are.

#![forbid(unsafe_code)]

mod read;
mod write;

pub use read::{extract, extract_entries, is_plain, list_entries, list_folder, mutate_zip, single_root_dir, ZipEntryInfo, ZipMutation};
pub use write::create;

/// Compress a raw byte slice using raw Deflate (`flate2` + `zlib-rs`).
pub fn deflate_bytes(raw: &[u8]) -> std::io::Result<Vec<u8>> {
    use std::io::Write;
    let mut enc = flate2::write::DeflateEncoder::new(Vec::with_capacity(raw.len() / 2), flate2::Compression::default());
    enc.write_all(raw)?;
    enc.finish()
}

/// Decompress a raw Deflate stream with strict zip-bomb and exact-size enforcement on actual output bytes.
pub fn inflate_bytes_bounded(
    compressed: &[u8],
    expected_raw: u64,
    max_bytes: u64,
    max_ratio: u64,
    bomb_floor: u64,
) -> Result<Vec<u8>, String> {
    use std::io::Read;
    if expected_raw > max_bytes {
        return Err(format!("decompressed size {expected_raw} exceeds {max_bytes} byte limit"));
    }
    let comp_len = compressed.len() as u64;
    if expected_raw > bomb_floor && expected_raw > comp_len.saturating_mul(max_ratio) {
        return Err(format!("deflate ratio exceeds {max_ratio}x safety ceiling"));
    }
    let cap = (expected_raw as usize).min(max_bytes as usize);
    let mut out = Vec::with_capacity(cap);
    let mut dec = flate2::read::DeflateDecoder::new(compressed);
    let mut buf = [0u8; 65_536];
    let mut total: u64 = 0;
    loop {
        let n = dec.read(&mut buf).map_err(|e| format!("deflate stream error: {e}"))?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > max_bytes || total > expected_raw {
            return Err("decompressed stream exceeded declared/maximum size (possible zip-bomb)".into());
        }
        if total > bomb_floor && total > comp_len.saturating_mul(max_ratio) {
            return Err(format!("actual deflate stream exceeded {max_ratio}x safety ceiling"));
        }
        out.extend_from_slice(&buf[..n]);
    }
    if total != expected_raw {
        return Err(format!("truncated deflate stream: expected {expected_raw} bytes, got {total}"));
    }
    Ok(out)
}

/// Unpack an in-memory ZIP archive (Store or Deflate) with strict entry count and per-file size caps.
/// Intended for small declarative bundles (`.aetheraddon`, `.aetherpack`, profile backups).
pub fn unzip_bytes(zip: &[u8], max_entries: usize, max_file_bytes: u64) -> Result<Vec<(String, Vec<u8>)>, String> {
    let u16_at = |b: &[u8], i: usize| -> u16 { b.get(i..i + 2).map_or(0, |s| u16::from_le_bytes([s[0], s[1]])) };
    let u32_at = |b: &[u8], i: usize| -> u32 {
        b.get(i..i + 4)
            .map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    };
    if zip.len() < 22 {
        return Err("archive is too small to be a ZIP".into());
    }
    let tail_start = zip.len().saturating_sub(66_000);
    let eocd = (tail_start..=zip.len() - 22)
        .rev()
        .find(|&i| u32_at(zip, i) == END)
        .ok_or_else(|| "archive is not a valid ZIP (missing EOCD)".to_string())?;
    let total_entries = u16_at(zip, eocd + 10) as usize;
    let cd_size = u32_at(zip, eocd + 12) as usize;
    let cd_off = u32_at(zip, eocd + 16) as usize;
    if cd_off.checked_add(cd_size).is_none_or(|end| end > zip.len()) {
        return Err("corrupt ZIP central directory".into());
    }
    let mut out = Vec::new();
    let mut cur = cd_off;
    let cd_end = cd_off + cd_size;
    for _ in 0..total_entries {
        if cur + 46 > cd_end || u32_at(zip, cur) != CENTRAL {
            break;
        }
        let method = u16_at(zip, cur + 10);
        let comp_sz = u32_at(zip, cur + 20) as usize;
        let raw_sz = u32_at(zip, cur + 24) as u64;
        let nl = u16_at(zip, cur + 28) as usize;
        let xl = u16_at(zip, cur + 30) as usize;
        let cl = u16_at(zip, cur + 32) as usize;
        let lh_off = u32_at(zip, cur + 42) as usize;
        let name_slice = zip.get(cur + 46..cur + 46 + nl).ok_or("corrupt ZIP entry name")?;
        let name = std::str::from_utf8(name_slice)
            .map_err(|_| "non-UTF8 ZIP entry name")?
            .to_string();
        cur = cur.saturating_add(46 + nl + xl + cl);
        if name.ends_with('/') {
            continue;
        }
        if read::safe(&name).is_none() {
            return Err(format!("unsafe ZIP entry path '{name}'"));
        }
        if out.len() >= max_entries {
            return Err(format!("archive exceeds maximum of {max_entries} entries"));
        }
        if lh_off + 30 > zip.len() || u32_at(zip, lh_off) != LOCAL {
            return Err(format!("corrupt local header for '{name}'"));
        }
        let lnl = u16_at(zip, lh_off + 26) as usize;
        let lxl = u16_at(zip, lh_off + 28) as usize;
        let data_start = lh_off.saturating_add(30 + lnl + lxl);
        let data_end = data_start.saturating_add(comp_sz);
        let comp = zip.get(data_start..data_end).ok_or_else(|| format!("truncated entry '{name}'"))?;
        let data = match method {
            0 => {
                if comp.len() as u64 > max_file_bytes {
                    return Err(format!("entry '{name}' exceeds size cap"));
                }
                comp.to_vec()
            }
            8 => inflate_bytes_bounded(comp, raw_sz, max_file_bytes, 100, 1024 * 1024)?,
            other => return Err(format!("unsupported ZIP compression method {other} for '{name}'")),
        };
        out.push((name, data));
    }
    if out.is_empty() {
        return Err("archive is empty or not a valid ZIP".into());
    }
    Ok(out)
}

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// How far it is, for the one who waits, and the wish to stop.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub all: AtomicU64,
    pub stop: AtomicBool,
}

impl Progress {
    /// In thousandths.
    pub fn part(&self) -> u32 {
        let all = self.all.load(Ordering::Relaxed);
        if all == 0 { 0 } else { (self.done.load(Ordering::Relaxed).min(all) as u128 * 1000 / u128::from(all)) as u32 }
    }

    fn check(&self) -> Result<(), Error> {
        if self.stop.load(Ordering::Relaxed) { Err(Error::Stopped) } else { Ok(()) }
    }

    fn add(&self, n: usize) {
        self.done.fetch_add(n as u64, Ordering::Relaxed);
    }
}

#[derive(Debug)]
pub enum Error {
    Stopped,
    Io(std::io::Error),
    /// Not a ZIP file, or a damaged one.
    Damaged(&'static str),
    /// A password or a rare method: another program has to do it.
    Unknown(&'static str),
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Error::Stopped => f.write_str("Cancelled"),
            Error::Io(e) => e.fmt(f),
            Error::Damaged(s) | Error::Unknown(s) => f.write_str(s),
        }
    }
}

/// What was done.
#[derive(Debug, Default)]
pub struct Done {
    pub files: usize,
    pub bytes: u64,
    /// Files that could not be read, or whose name must not be used here.
    pub skipped: Vec<PathBuf>,
}

/// In the order of their names. One function for all: each `sort_unstable` with an order of its own is 3 KB of program.
fn by_name(paths: &mut [PathBuf]) {
    paths.sort_unstable();
}

fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 32)
}

const LOCAL: u32 = 0x0403_4B50;
const CENTRAL: u32 = 0x0201_4B50;
const END: u32 = 0x0605_4B50;
const END64: u32 = 0x0606_4B50;
const FIND64: u32 = 0x0706_4B50;

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    fn place(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("aether-zip-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// Bytes that look like text, and others that can't be made smaller.
    fn bytes(n: usize, seed: u64, hard: bool) -> Vec<u8> {
        let mut x = seed | 1;
        (0..n)
            .map(|i| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                if hard { x as u8 } else { b"the quick brown fox jumps "[(i + (x % 3) as usize) % 26] }
            })
            .collect()
    }

    fn same(a: &Path, b: &Path) {
        for e in fs::read_dir(a).unwrap().flatten() {
            let to = b.join(e.file_name());
            if e.path().is_dir() {
                same(&e.path(), &to);
            } else {
                assert!(fs::read(e.path()).unwrap() == fs::read(&to).unwrap(), "{}", to.display());
            }
        }
    }

    #[test]
    fn everything_comes_back_as_it_was() {
        let d = place("round");
        let from = d.join("from");
        fs::create_dir_all(from.join("empty")).unwrap();
        fs::create_dir_all(from.join("sub \u{e9}\u{4e2d}")).unwrap();
        fs::write(from.join("nothing.txt"), b"").unwrap();
        fs::write(from.join("small.txt"), b"hello").unwrap();
        // Just at, below, and above the size of a piece, and several of them.
        for (i, n) in [write::PIECE - 1, write::PIECE, write::PIECE + 1, write::PIECE * 5 + 77].into_iter().enumerate() {
            fs::write(from.join(format!("sub \u{e9}\u{4e2d}/text{i}.log")), bytes(n, i as u64 + 1, false)).unwrap();
            fs::write(from.join(format!("noise{i}.bin")), bytes(n, i as u64 + 9, true)).unwrap();
        }
        fs::write(from.join("photo.jpg"), bytes(300_000, 5, true)).unwrap();
        let zip = d.join("a.zip");
        let p = Progress::default();
        let made = create(&zip, &d, std::slice::from_ref(&from), 6, 480, &p).unwrap();
        assert_eq!((made.files, made.skipped.len(), p.part()), (11, 0, 1000));
        assert!(fs::metadata(&zip).unwrap().len() < made.bytes);
        let to = d.join("to");
        let back = extract(&zip, &to, &Progress::default()).unwrap();
        assert_eq!((back.files, back.bytes, back.skipped.len()), (made.files, made.bytes, 0));
        same(&from, &to.join("from"));
        assert!(to.join("from/empty").is_dir());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn damage_is_noticed_and_nothing_half_stays() {
        let d = place("damage");
        fs::write(d.join("a.txt"), bytes(200_000, 3, false)).unwrap();
        let zip = d.join("a.zip");
        create(&zip, &d, &[d.join("a.txt")], 6, 0, &Progress::default()).unwrap();
        let mut b = fs::read(&zip).unwrap();
        b[300] ^= 0x55;
        fs::write(&zip, &b).unwrap();
        assert!(extract(&zip, &d.join("to"), &Progress::default()).is_err());
        assert!(!d.join("to/a.txt").exists());
        fs::write(&zip, &b[..b.len() / 2]).unwrap();
        assert!(matches!(extract(&zip, &d.join("to2"), &Progress::default()), Err(Error::Damaged(_))));
        // Stopped before it began: no file is left.
        let p = Progress::default();
        p.stop.store(true, Ordering::Relaxed);
        assert!(matches!(create(&d.join("b.zip"), &d, &[d.join("a.txt")], 6, 0, &p), Err(Error::Stopped)));
        assert!(!d.join("b.zip").exists());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn names_never_lead_out_of_the_folder() {
        for (n, ok) in [
            ("a/b.txt", true), ("a\\b.txt", true), ("../b.txt", false), ("a/../../b", false), ("/etc/x", false), ("C:/x", false), ("a:stream", false), ("con", false),
            ("aux.txt", false), ("a/b.", false), ("a\0b", false), ("", false), ("\\\\server\\share\\x", false), ("comma,ok.txt", true), ("a?b", false),
        ] {
            assert_eq!(read::safe(n).is_some(), ok, "{n:?}");
        }
    }

    #[test]
    fn virtual_folder_listing_selective_extract_and_atomic_crud() {
        let d = place("vfolder");
        let src = d.join("src");
        fs::create_dir_all(src.join("docs/sub")).unwrap();
        fs::write(src.join("readme.txt"), b"hello aether zip").unwrap();
        fs::write(src.join("docs/guide.md"), b"# Guide").unwrap();
        fs::write(src.join("docs/sub/note.txt"), b"nested note").unwrap();
        let zip = d.join("pack.zip");
        create(&zip, &src, &[src.join("readme.txt"), src.join("docs")], 6, 0, &Progress::default()).unwrap();

        // Root listing should show readme.txt and docs/
        let root = list_folder(&zip, "").unwrap();
        assert!(root.iter().any(|e| !e.dir && e.name == "readme.txt"));
        assert!(root.iter().any(|e| e.dir && e.name == "docs"));

        // Subfolder listing
        let sub = list_folder(&zip, "docs").unwrap();
        assert!(sub.iter().any(|e| !e.dir && e.name == "docs/guide.md"));
        assert!(sub.iter().any(|e| e.dir && e.name == "docs/sub"));

        // Selective extract of one file
        let sel_out = d.join("sel");
        let done = extract_entries(&zip, &["docs/sub/note.txt".into()], &sel_out, &Progress::default()).unwrap();
        assert_eq!(done.files, 1);
        assert_eq!(fs::read(sel_out.join("docs/sub/note.txt")).unwrap(), b"nested note");
        assert!(!sel_out.join("readme.txt").exists());

        // Atomic CreateDir + Rename + Delete
        mutate_zip(&zip, ZipMutation::CreateDir("docs/empty_dir".into()), 0, &Progress::default()).unwrap();
        mutate_zip(&zip, ZipMutation::Rename { from: "readme.txt".into(), to: "README.md".into() }, 0, &Progress::default()).unwrap();
        mutate_zip(&zip, ZipMutation::Delete(vec!["docs/guide.md".into()]), 0, &Progress::default()).unwrap();

        let all = list_entries(&zip).unwrap();
        assert!(all.iter().any(|e| e.name == "README.md"));
        assert!(!all.iter().any(|e| e.name == "readme.txt"));
        assert!(!all.iter().any(|e| e.name == "docs/guide.md"));
        assert!(all.iter().any(|e| e.dir && e.name.trim_end_matches('/') == "docs/empty_dir"));
        let _ = fs::remove_dir_all(d);
    }
}
