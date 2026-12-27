use crate::{threads, Done, Error, Progress, CENTRAL, END, END64, FIND64, LOCAL};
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
            // More than the archive says: one of those files that fill the whole disk.
            if made > e.size {
                return Err(BAD);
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
    dirs.sort_unstable();
    dirs.dedup();
    for d in &dirs {
        std::fs::create_dir_all(d)?;
    }
    let mut files: Vec<&Entry> = entries.iter().filter(|e| !e.dir && e.to.is_some()).collect();
    // The largest first, so that no thread is left alone with one at the end.
    files.sort_by_key(|e| std::cmp::Reverse(e.small));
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
