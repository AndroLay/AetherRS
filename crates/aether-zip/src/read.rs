use crate::{by_name, threads, Done, Error, Progress, CENTRAL, END, END64, FIND64, LOCAL};
use flate2::{Crc, Decompress, FlushDecompress, Status};
use std::fs::File;
use std::io::Write;
use std::os::windows::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, UNIX_EPOCH};

struct Entry {
    to: Option<PathBuf>,
    name: String,
    dir: bool,
    method: u16,
    crc: u32,
    small: u64,
    size: u64,
    at: u64,
    time: Option<i32>,
}

/// The place of an entry below the folder it is unpacked to. `None`: the name leads elsewhere, or Windows can't have it.
pub(crate) fn safe(name: &str) -> Option<PathBuf> {
    let name = name.replace('\\', "/");
    let name = name.strip_suffix('/').unwrap_or(&name);
    if name.is_empty() || name.len() > 4000 {
        return None;
    }
    let mut out = PathBuf::new();
    for part in name.split('/') {
        let stem = part.split('.').next().unwrap_or("").to_ascii_lowercase();
        let device = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul") || stem.len() == 4 && (stem.starts_with("com") || stem.starts_with("lpt")) && stem.ends_with(|c: char| c.is_ascii_digit());
        // ".." and names with a dot or a space at their end are something else for Windows than what they say.
        if part.is_empty() || part.ends_with(['.', ' ']) || device || part.chars().any(|c| c < ' ' || "<>:\"|?*".contains(c)) {
            return None;
        }
        out.push(part);
    }
    Some(out)
}

fn u16_at(b: &[u8], i: usize) -> u16 {
    b.get(i..i + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    b.get(i..i + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn u64_at(b: &[u8], i: usize) -> u64 {
    u64::from(u32_at(b, i)) | u64::from(u32_at(b, i + 4)) << 32
}

fn read_at(f: &File, at: u64, len: usize) -> Result<Vec<u8>, Error> {
    let mut b = vec![0; len];
    let mut n = 0;
    while n < len {
        match f.seek_read(&mut b[n..], at + n as u64)? {
            0 => return Err(Error::Damaged("The archive ends too early")),
            k => n += k,
        }
    }
    Ok(b)
}

fn list(f: &File) -> Result<Vec<Entry>, Error> {
    const BAD: Error = Error::Damaged("This is not a complete ZIP file");
    let len = f.metadata()?.len();
    let tail = len.min(66_000);
    let b = read_at(f, len - tail, tail as usize)?;
    let e = (0..b.len().saturating_sub(21)).rev().find(|i| u32_at(&b, *i) == END).ok_or(BAD)?;
    let (mut n, mut size, mut start) = (u64::from(u16_at(&b, e + 10)), u64::from(u32_at(&b, e + 12)), u64::from(u32_at(&b, e + 16)));
    if e >= 20 && u32_at(&b, e - 20) == FIND64 {
        let h = read_at(f, u64_at(&b, e - 12), 56)?;
        if u32_at(&h, 0) != END64 {
            return Err(BAD);
        }
        (n, size, start) = (u64_at(&h, 32), u64_at(&h, 40), u64_at(&h, 48));
    }
    if size > 1 << 30 || start.checked_add(size).is_none_or(|e| e > len) {
        return Err(BAD);
    }
    let d = read_at(f, start, size as usize)?;
    let mut out = Vec::with_capacity(n.min(1 << 20) as usize);
    let mut i = 0;
    for _ in 0..n {
        if u32_at(&d, i) != CENTRAL {
            return Err(BAD);
        }
        let (flags, method) = (u16_at(&d, i + 8), u16_at(&d, i + 10));
        let (nl, xl, cl) = (u16_at(&d, i + 28) as usize, u16_at(&d, i + 30) as usize, u16_at(&d, i + 32) as usize);
        let raw = d.get(i + 46..i + 46 + nl).ok_or(BAD)?;
        let extra = d.get(i + 46 + nl..i + 46 + nl + xl).ok_or(BAD)?;
        // Old programs write names in the letters of their own country: Windows' tool knows those.
        let name = std::str::from_utf8(raw).map_err(|_| Error::Unknown("The names are in an old writing"))?.to_string();
        if flags & 1 != 0 {
            return Err(Error::Unknown("The archive has a password"));
        }
        let mut e = Entry {
            dir: name.ends_with(['/', '\\']),
            to: safe(&name),
            name,
            method,
            crc: u32_at(&d, i + 16),
            small: u64::from(u32_at(&d, i + 20)),
            size: u64::from(u32_at(&d, i + 24)),
            at: u64::from(u32_at(&d, i + 42)),
            time: None,
        };
        let mut x = 0;
        while x + 4 <= extra.len() {
            let (id, l) = (u16_at(extra, x), u16_at(extra, x + 2) as usize);
            let v = extra.get(x + 4..x + 4 + l).unwrap_or(&[]);
            if id == 1 {
                // Only what did not fit is there, always in this order.
                let mut k = 0;
                for (field, full) in [(&mut e.size, u32_at(&d, i + 24)), (&mut e.small, u32_at(&d, i + 20)), (&mut e.at, u32_at(&d, i + 42))] {
                    if full == u32::MAX && k + 8 <= v.len() {
                        *field = u64_at(v, k);
                        k += 8;
                    }
                }
            } else if id == 0x5455 && v.len() >= 5 && v[0] & 1 != 0 {
                e.time = Some(u32_at(v, 1) as i32);
            }
            x += 4 + l;
        }
        if !e.dir && !matches!(method, 0 | 8) {
            return Err(Error::Unknown("A rare kind of compression"));
        }
        out.push(e);
        i += 46 + nl + xl + cl;
    }
    Ok(out)
}

/// Can this file be read here? If not, another program has to.
pub fn is_plain(zip: &Path) -> bool {
    File::open(zip).map_err(Error::from).and_then(|f| list(&f)).is_ok()
}

/// If every safe entry inside `zip` lives inside a single top-level directory, returns that folder's name.
/// Returns `Ok(None)` when extraction would scatter multiple top-level items (or a loose top-level file),
/// signaling that callers should wrap extraction into a dedicated folder (P0.4 / ND2).
pub fn single_root_dir(zip: &Path) -> Result<Option<String>, Error> {
    let f = File::open(zip)?;
    let entries = list(&f)?;
    let mut root: Option<String> = None;
    for e in &entries {
        let Some(rel) = &e.to else { continue };
        let mut comps = rel.components();
        let Some(first) = comps.next() else { continue };
        let first_s = first.as_os_str().to_string_lossy().into_owned();
        // A bare top-level file (not inside a directory) always needs a wrapper folder.
        if !e.dir && comps.next().is_none() {
            return Ok(None);
        }
        match &root {
            None => root = Some(first_s),
            Some(prev) if !prev.eq_ignore_ascii_case(&first_s) => return Ok(None),
            _ => {}
        }
    }
    Ok(root)
}

struct Tools {
    z: Decompress,
    from: Vec<u8>,
    to: Vec<u8>,
}

fn unpack(f: &File, e: &Entry, path: &Path, t: &mut Tools, p: &Progress) -> Result<(), Error> {
    const BAD: Error = Error::Damaged("A file in the archive is damaged");
    let h = read_at(f, e.at, 30)?;
    if u32_at(&h, 0) != LOCAL {
        return Err(BAD);
    }
    let mut at = e.at + 30 + u64::from(u16_at(&h, 26)) + u64::from(u16_at(&h, 28));
    // Never over something that is there.
    let mut out = File::options().write(true).create_new(true).open(path)?;
    let (mut left, mut made, mut crc) = (e.small, 0u64, Crc::new());
    t.z.reset(false);
    let mut ended = e.method == 0;
    while left > 0 {
        p.check()?;
        let n = left.min(t.from.len() as u64) as usize;
        let k = f.seek_read(&mut t.from[..n], at)?;
        if k == 0 {
            return Err(BAD);
        }
        (at, left) = (at + k as u64, left - k as u64);
        if e.method == 0 {
            crc.update(&t.from[..k]);
            out.write_all(&t.from[..k])?;
            made += k as u64;
            p.add(k);
            continue;
        }
        let mut used = 0;
        while !ended {
            let (i, o) = (t.z.total_in(), t.z.total_out());
            let s = t.z.decompress(&t.from[used..k], &mut t.to, FlushDecompress::None).map_err(|_| BAD)?;
            let (i, o) = ((t.z.total_in() - i) as usize, (t.z.total_out() - o) as usize);
            used += i;
            made += o as u64;
            // More than the archive says or exceeds safe inflation ratio: block zip bombs based on actual written bytes.
            if made > e.size || (made > BOMB_SIZE_FLOOR && e.small > 0 && made / e.small > MAX_BOMB_RATIO) {
                return Err(Error::Damaged("Suspicious compression ratio blocked (possible zip bomb)"));
            }
            crc.update(&t.to[..o]);
            out.write_all(&t.to[..o])?;
            p.add(o);
            ended = s == Status::StreamEnd;
            if i == 0 && o == 0 || used == k && o < t.to.len() {
                break;
            }
        }
    }
    if !ended || made != e.size || crc.sum() != e.crc {
        return Err(BAD);
    }
    if let Some(s) = e.time.filter(|s| *s > 0) {
        let _ = out.set_modified(UNIX_EPOCH + Duration::from_secs(s as u64));
    }
    Ok(())
}

/// Unpack into the folder `to`, which should be new. A file that is damaged is not left behind.
pub fn extract(zip: &Path, to: &Path, p: &Progress) -> Result<Done, Error> {
    let f = File::open(zip)?;
    let entries = list(&f)?;
    p.all.store(entries.iter().map(|e| e.size).sum(), Ordering::Relaxed);
    let mut done = Done { skipped: entries.iter().filter(|e| e.to.is_none()).map(|e| PathBuf::from(&e.name)).collect(), ..Default::default() };
    std::fs::create_dir_all(to)?;
    let mut dirs: Vec<PathBuf> = entries.iter().filter_map(|e| e.to.as_ref().map(|t| if e.dir { to.join(t) } else { to.join(t).parent().unwrap_or(to).to_path_buf() })).collect();
    by_name(&mut dirs);
    dirs.dedup();
    for d in &dirs {
        std::fs::create_dir_all(d)?;
    }
    let mut files: Vec<&Entry> = entries.iter().filter(|e| !e.dir && e.to.is_some()).collect();
    // The largest first, so that no thread is left alone with one at the end.
    files.sort_unstable_by_key(|e| std::cmp::Reverse(e.small));
    let (next, failed) = (AtomicUsize::new(0), Mutex::new(None::<Error>));
    std::thread::scope(|s| {
        for _ in 0..threads().min(files.len()) {
            s.spawn(|| {
                let mut t = Tools { z: Decompress::new(false), from: vec![0; 128 << 10], to: vec![0; 256 << 10] };
                while let Some(e) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let Some(path) = e.to.as_ref().map(|t| to.join(t)) else { continue };
                    if let Err(err) = unpack(&f, e, &path, &mut t, p) {
                        if !matches!(&err, Error::Io(i) if i.kind() == std::io::ErrorKind::AlreadyExists) {
                            let _ = std::fs::remove_file(&path);
                        }
                        failed.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(err);
                        next.store(files.len(), Ordering::Relaxed);
                        return;
                    }
                }
            });
        }
    });
    if let Some(e) = failed.into_inner().unwrap_or_else(|e| e.into_inner()) {
        return Err(e);
    }
    done.files = files.len();
    done.bytes = files.iter().map(|e| e.size).sum();
    Ok(done)
}

/// Public metadata for one entry inside a ZIP archive (Part G1 virtual folder & details).
#[derive(Clone, Debug)]
pub struct ZipEntryInfo {
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub compressed: u64,
    pub method: u16,
    pub encrypted: bool,
    pub modified: Option<i32>,
}

/// Atomic transactional mutations supported on a ZIP archive (Part G1).
#[derive(Clone, Debug)]
pub enum ZipMutation {
    Delete(Vec<String>),
    Rename { from: String, to: String },
    Add { base: PathBuf, items: Vec<PathBuf>, dest_dir: String },
    CreateDir(String),
}

const MAX_BOMB_RATIO: u64 = 128;
const BOMB_SIZE_FLOOR: u64 = 64 * 1024 * 1024;

/// List all safe entries in a ZIP archive (supports virtual-folder browsing, details, and search).
pub fn list_entries(zip: &Path) -> Result<Vec<ZipEntryInfo>, Error> {
    let f = File::open(zip)?;
    let entries = list(&f)?;
    Ok(entries
        .into_iter()
        .filter(|e| e.to.is_some())
        .map(|e| ZipEntryInfo {
            name: e.name.replace('\\', "/"),
            dir: e.dir,
            size: e.size,
            compressed: e.small,
            method: e.method,
            encrypted: false,
            modified: e.time,
        })
        .collect())
}

/// List direct children of virtual subfolder `sub` ("" for root) inside `zip`, synthesizing implicit folders.
pub fn list_folder(zip: &Path, sub: &str) -> Result<Vec<ZipEntryInfo>, Error> {
    let all = list_entries(zip)?;
    let prefix = sub.replace('\\', "/");
    let prefix = prefix.trim_matches('/');
    let pre_slash = if prefix.is_empty() { String::new() } else { format!("{prefix}/") };
    let mut dirs: std::collections::BTreeMap<String, ZipEntryInfo> = std::collections::BTreeMap::new();
    let mut files: Vec<ZipEntryInfo> = Vec::new();
    for e in all {
        let norm = e.name.trim_start_matches('/').to_string();
        if !pre_slash.is_empty() && !norm.starts_with(&pre_slash) {
            continue;
        }
        let rest = norm.strip_prefix(&pre_slash).unwrap_or(&norm);
        let trimmed = rest.trim_end_matches('/');
        if trimmed.is_empty() {
            continue;
        }
        if let Some(slash) = trimmed.find('/') {
            let child_dir = &trimmed[..slash];
            let full_dir = if pre_slash.is_empty() { child_dir.to_string() } else { format!("{pre_slash}{child_dir}") };
            dirs.entry(full_dir.to_ascii_lowercase()).or_insert(ZipEntryInfo {
                name: full_dir,
                dir: true,
                size: 0,
                compressed: 0,
                method: 0,
                encrypted: e.encrypted,
                modified: e.modified,
            });
        } else if e.dir {
            let full_dir = if pre_slash.is_empty() { trimmed.to_string() } else { format!("{pre_slash}{trimmed}") };
            dirs.entry(full_dir.to_ascii_lowercase()).or_insert(ZipEntryInfo {
                name: full_dir,
                dir: true,
                size: 0,
                compressed: 0,
                method: 0,
                encrypted: e.encrypted,
                modified: e.modified,
            });
        } else {
            files.push(ZipEntryInfo { name: norm, ..e });
        }
    }
    let mut out: Vec<ZipEntryInfo> = dirs.into_values().collect();
    files.sort_by_key(|a| a.name.to_ascii_lowercase());
    out.extend(files);
    Ok(out)
}

/// Extract selected entry paths (files or folder prefixes) with Zip-Slip and zip-bomb ratio hardening.
pub fn extract_entries(zip: &Path, wanted: &[String], to: &Path, p: &Progress) -> Result<Done, Error> {
    let f = File::open(zip)?;
    let entries = list(&f)?;
    let norm_want: Vec<String> = wanted
        .iter()
        .map(|w| w.replace('\\', "/").trim_matches('/').to_ascii_lowercase())
        .filter(|w| !w.is_empty())
        .collect();
    let mut selected: Vec<&Entry> = Vec::new();
    for e in &entries {
        if e.to.is_none() {
            continue;
        }
        // Zip-bomb ratio guard on oversized entries
        if !e.dir && e.size > BOMB_SIZE_FLOOR && e.small > 0 && e.size / e.small > MAX_BOMB_RATIO {
            return Err(Error::Damaged("Suspicious compression ratio blocked (possible zip bomb)"));
        }
        let n = e.name.replace('\\', "/");
        let nl = n.trim_matches('/').to_ascii_lowercase();
        if norm_want.iter().any(|w| nl == *w || nl.starts_with(&format!("{w}/"))) {
            selected.push(e);
        }
    }
    p.all.store(selected.iter().map(|e| e.size).sum(), Ordering::Relaxed);
    std::fs::create_dir_all(to)?;
    let mut t = Tools { z: Decompress::new(false), from: vec![0; 128 << 10], to: vec![0; 256 << 10] };
    let mut done = Done::default();
    for e in selected {
        let Some(rel) = &e.to else { continue };
        let path = to.join(rel);
        if e.dir {
            std::fs::create_dir_all(&path)?;
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        unpack(&f, e, &path, &mut t, p)?;
        done.files += 1;
        done.bytes += e.size;
    }
    Ok(done)
}

/// Apply an atomic transactional mutation to `zip` via staging + temp ZIP rebuild + safe replace.
pub fn mutate_zip(zip: &Path, op: ZipMutation, zone: i32, p: &Progress) -> Result<(), Error> {
    let parent = zip.parent().unwrap_or_else(|| Path::new("."));
    let stamp = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let stage = std::env::temp_dir().join(format!("aether-zip-mut-{}-{stamp}", std::process::id()));
    let tmp_zip = parent.join(format!(
        ".{}.aether-tmp-{stamp}.zip",
        zip.file_stem().map(|s| s.to_string_lossy()).unwrap_or_default()
    ));
    let res = (|| -> Result<(), Error> {
        extract(zip, &stage, p)?;
        match op {
            ZipMutation::Delete(paths) => {
                for raw in paths {
                    let Some(rel) = safe(&raw) else { continue };
                    let target = stage.join(rel);
                    if target.is_dir() {
                        std::fs::remove_dir_all(&target)?;
                    } else if target.is_file() {
                        std::fs::remove_file(&target)?;
                    }
                }
            }
            ZipMutation::Rename { from, to } => {
                let rel_from = safe(&from).ok_or(Error::Damaged("Invalid source entry path"))?;
                let rel_to = safe(&to).ok_or(Error::Damaged("Invalid target entry path"))?;
                let dst = stage.join(rel_to);
                if let Some(par) = dst.parent() {
                    std::fs::create_dir_all(par)?;
                }
                std::fs::rename(stage.join(rel_from), dst)?;
            }
            ZipMutation::CreateDir(dir) => {
                let rel = safe(&dir).ok_or(Error::Damaged("Invalid folder name"))?;
                std::fs::create_dir_all(stage.join(rel))?;
            }
            ZipMutation::Add { base: _, items, dest_dir } => {
                let dst_root = if dest_dir.trim().is_empty() {
                    stage.clone()
                } else {
                    let rel = safe(&dest_dir).ok_or(Error::Damaged("Invalid destination folder"))?;
                    let d = stage.join(rel);
                    std::fs::create_dir_all(&d)?;
                    d
                };
                for src in items {
                    let Some(name) = src.file_name() else { continue };
                    copy_recursive(&src, &dst_root.join(name))?;
                }
            }
        }
        let top_items: Vec<PathBuf> = std::fs::read_dir(&stage)?.flatten().map(|e| e.path()).collect();
        crate::write::create(&tmp_zip, &stage, &top_items, 6, zone, p)?;
        // Atomic replace on Windows: remove backup if any, swap safely so original survives on failure.
        let bak = parent.join(format!(".aether-bak-{stamp}.zip"));
        std::fs::rename(zip, &bak)?;
        if let Err(e) = std::fs::rename(&tmp_zip, zip) {
            let _ = std::fs::rename(&bak, zip);
            return Err(e.into());
        }
        let _ = std::fs::remove_file(&bak);
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&stage);
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp_zip);
    }
    res
}

fn copy_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    if src.is_dir() {
        std::fs::create_dir_all(dst)?;
        for entry in std::fs::read_dir(src)?.flatten() {
            copy_recursive(&entry.path(), &dst.join(entry.file_name()))?;
        }
    } else if src.is_file() {
        std::fs::copy(src, dst)?;
    }
    Ok(())
}
