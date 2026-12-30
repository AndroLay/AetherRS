use crate::{by_name, threads, Done, Error, Progress, CENTRAL, END, END64, FIND64, LOCAL};
use flate2::{Compress, Compression, Crc, FlushCompress, Status};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Write};
use std::os::windows::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::UNIX_EPOCH;

pub(crate) const PIECE: usize = 1 << 20;
/// What a piece may refer to in the one before it.
const BEFORE: usize = 32 << 10;
/// Compressed already: trying again costs time and saves nothing.
const DENSE: &[&str] = &[
    "7z", "aac", "apk", "avif", "br", "bz2", "cab", "docx", "epub", "flac", "gif", "gz", "heic", "jar", "jpeg", "jpg", "m4a", "m4v", "mkv", "mov", "mp3", "mp4", "msix", "odt",
    "ogg", "opus", "png", "pptx", "rar", "webm", "webp", "woff2", "xlsx", "xz", "zip", "zst",
];

struct Entry {
    path: PathBuf,
    name: String,
    size: u64,
    /// Seconds since 1970.
    time: i64,
    dir: bool,
    dense: OnceLock<bool>,
}

#[derive(Clone, Copy)]
struct Job {
    entry: usize,
    from: u64,
    len: usize,
    last: bool,
}

struct Piece {
    data: Vec<u8>,
    crc: Crc,
    stored: bool,
}

/// What the finished file says about an entry.
struct Written {
    entry: usize,
    at: u64,
    crc: u32,
    small: u64,
    stored: bool,
}

/// The files in the order they are written. Links are left out: they could lead anywhere, also in a circle.
fn walk(base: &Path, items: &[PathBuf], skipped: &mut Vec<PathBuf>) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut todo: Vec<PathBuf> = items.iter().rev().cloned().collect();
    while let Some(p) = todo.pop() {
        let Ok(m) = std::fs::symlink_metadata(&p) else {
            skipped.push(p);
            continue;
        };
        // Files that are only in the cloud also carry this mark; those can be read.
        if m.file_type().is_symlink() || m.is_dir() && m.file_attributes() & 0x400 != 0 {
            skipped.push(p);
            continue;
        }
        let Ok(rel) = p.strip_prefix(base) else {
            skipped.push(p);
            continue;
        };
        let mut name = rel.to_string_lossy().replace('\\', "/");
        let time = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
        if m.is_dir() {
            name.push('/');
            match std::fs::read_dir(&p) {
                Ok(l) => {
                    let mut l: Vec<PathBuf> = l.flatten().map(|e| e.path()).collect();
                    by_name(&mut l);
                    todo.extend(l.into_iter().rev());
                }
                Err(_) => skipped.push(p.clone()),
            }
        }
        out.push(Entry { path: p, name, size: if m.is_dir() { 0 } else { m.len() }, time, dir: m.is_dir(), dense: OnceLock::new() });
    }
    out
}

fn read_full(f: &File, buf: &mut [u8], mut at: u64) -> io::Result<()> {
    let mut n = 0;
    while n < buf.len() {
        match f.seek_read(&mut buf[n..], at)? {
            0 => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "a file changed while it was read")),
            k => (n, at) = (n + k, at + k as u64),
        }
    }
    Ok(())
}

/// Is it worth compressing? By its name, and for large files by a look into the middle.
fn is_dense(e: &Entry, f: &File) -> bool {
    *e.dense.get_or_init(|| {
        let ext = e.path.extension().map(|x| x.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if DENSE.binary_search(&ext.as_str()).is_ok() {
            return true;
        }
        const LOOK: usize = 64 << 10;
        if e.size < PIECE as u64 {
            return false;
        }
        let mut b = vec![0; LOOK];
        if read_full(f, &mut b, e.size / 2).is_err() {
            return false;
        }
        let mut out = Vec::with_capacity(LOOK + 1024);
        let _ = Compress::new(Compression::new(1), false).compress_vec(&b, &mut out, FlushCompress::Finish);
        out.len() > LOOK / 100 * 97
    })
}

struct Worker<'a> {
    entries: &'a [Entry],
    z: Compress,
    open: Option<(usize, File)>,
    buf: Vec<u8>,
}

impl Worker<'_> {
    fn piece(&mut self, j: Job) -> io::Result<Piece> {
        let e = &self.entries[j.entry];
        if self.open.as_ref().is_none_or(|o| o.0 != j.entry) {
            self.open = Some((j.entry, File::open(&e.path)?));
        }
        let f = &self.open.as_ref().expect("opened above").1;
        let stored = j.len == 0 || is_dense(e, f);
        let before = if stored { 0 } else { (j.from as usize).min(BEFORE) };
        let before = if j.from >= BEFORE as u64 && !stored { BEFORE } else { before };
        self.buf.resize(before + j.len, 0);
        read_full(f, &mut self.buf, j.from - before as u64)?;
        let new = &self.buf[before..];
        let mut crc = Crc::new();
        crc.update(new);
        if stored {
            return Ok(Piece { data: new.to_vec(), crc, stored });
        }
        self.z.reset();
        if before > 0 {
            self.z.set_dictionary(&self.buf[..before]).map_err(io::Error::other)?;
        }
        let mut out = Vec::with_capacity(j.len / 2 + 1024);
        let (start, how) = (self.z.total_in(), if j.last { FlushCompress::Finish } else { FlushCompress::Sync });
        loop {
            let used = (self.z.total_in() - start) as usize;
            let room = out.capacity() - out.len();
            let s = self.z.compress_vec(&new[used..], &mut out, how).map_err(io::Error::other)?;
            let all_in = (self.z.total_in() - start) as usize == new.len();
            // Done when all went in and there was still room: nothing is waiting inside.
            if s == Status::StreamEnd || (!j.last && all_in && out.len() < out.capacity()) {
                break;
            }
            if room < 64 << 10 || out.len() == out.capacity() {
                out.reserve(256 << 10);
            }
        }
        Ok(Piece { data: out, crc, stored })
    }
}

/// Finished pieces, until it is their turn.
struct Shelf {
    ready: Mutex<(HashMap<usize, io::Result<Piece>>, usize, bool)>,
    changed: Condvar,
}

fn dos(time: i64, zone: i32) -> u32 {
    let t = time + i64::from(zone) * 60;
    let (days, s) = (t.div_euclid(86_400), t.rem_euclid(86_400));
    // Days since 1970 to a date (Howard Hinnant's way).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    if !(1980..=2107).contains(&y) {
        return 0x0021_0000;
    }
    (((y - 1980) << 25) | (m << 21) | (d << 16) | ((s / 3600) << 11) | ((s / 60 % 60) << 5) | (s % 60 / 2)) as u32
}

struct Out {
    f: File,
    at: u64,
    buf: Vec<u8>,
}

impl Out {
    fn put(&mut self, b: &[u8]) -> io::Result<()> {
        self.at += b.len() as u64;
        if self.buf.len() + b.len() > PIECE {
            self.flush()?;
        }
        if b.len() >= PIECE { self.f.write_all(b) } else { self.buf.write_all(b) }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.f.write_all(&self.buf)?;
        self.buf.clear();
        Ok(())
    }

    /// Correct something that was written before; the end stays where it is.
    fn patch(&mut self, at: u64, b: &[u8]) -> io::Result<()> {
        self.flush()?;
        self.f.seek_write(b, at)?;
        use std::io::Seek;
        self.f.seek(io::SeekFrom::Start(self.at)).map(|_| ())
    }
}

/// So large that the sizes need the longer form.
fn huge(size: u64) -> bool {
    size >= 0xF000_0000
}

fn local(e: &Entry, zone: i32, crc: u32, small: u64, stored: bool) -> Vec<u8> {
    let big = huge(e.size);
    let mut h = Vec::with_capacity(64 + e.name.len());
    h.extend(LOCAL.to_le_bytes());
    h.extend((if big { 45u16 } else { 20 }).to_le_bytes());
    h.extend(0x0800u16.to_le_bytes()); // the name is UTF-8
    h.extend((if stored { 0u16 } else { 8 }).to_le_bytes());
    h.extend(dos(e.time, zone).to_le_bytes());
    h.extend(crc.to_le_bytes());
    h.extend(if big { u32::MAX } else { small as u32 }.to_le_bytes());
    h.extend(if big { u32::MAX } else { e.size as u32 }.to_le_bytes());
    h.extend((e.name.len() as u16).to_le_bytes());
    h.extend((if big { 29u16 } else { 9 }).to_le_bytes());
    h.extend(e.name.as_bytes());
    if big {
        h.extend([1, 0, 16, 0]);
        h.extend(e.size.to_le_bytes());
        h.extend(small.to_le_bytes());
    }
    // The exact time, in every time zone.
    h.extend([0x55, 0x54, 5, 0, 1]);
    h.extend((e.time as i32).to_le_bytes());
    h
}

fn directory(o: &mut Out, entries: &[Entry], all: &[Written], zone: i32) -> io::Result<()> {
    let start = o.at;
    for w in all {
        let e = &entries[w.entry];
        let big = huge(e.size) || w.at >= u64::from(u32::MAX);
        let mut h = Vec::with_capacity(96 + e.name.len());
        h.extend(CENTRAL.to_le_bytes());
        h.extend(45u16.to_le_bytes());
        h.extend((if big { 45u16 } else { 20 }).to_le_bytes());
        h.extend(0x0800u16.to_le_bytes());
        h.extend((if w.stored { 0u16 } else { 8 }).to_le_bytes());
        h.extend(dos(e.time, zone).to_le_bytes());
        h.extend(w.crc.to_le_bytes());
        h.extend(if big { u32::MAX } else { w.small as u32 }.to_le_bytes());
        h.extend(if big { u32::MAX } else { e.size as u32 }.to_le_bytes());
        h.extend((e.name.len() as u16).to_le_bytes());
        h.extend((if big { 37u16 } else { 9 }).to_le_bytes());
        h.extend([0; 6]);
        h.extend((if e.dir { 0x10u32 } else { 0x20 }).to_le_bytes());
        h.extend(if big { u32::MAX } else { w.at as u32 }.to_le_bytes());
        h.extend(e.name.as_bytes());
        if big {
            h.extend([1, 0, 24, 0]);
            h.extend(e.size.to_le_bytes());
            h.extend(w.small.to_le_bytes());
            h.extend(w.at.to_le_bytes());
        }
        h.extend([0x55, 0x54, 5, 0, 1]);
        h.extend((e.time as i32).to_le_bytes());
        o.put(&h)?;
    }
    let (n, len) = (all.len() as u64, o.at - start);
    let mut h = Vec::new();
    if n >= 0xFFFF || start >= u64::from(u32::MAX) || len >= u64::from(u32::MAX) {
        let at = o.at;
        h.extend(END64.to_le_bytes());
        h.extend(44u64.to_le_bytes());
        h.extend([45, 0, 45, 0]);
        h.extend([0; 8]);
        for v in [n, n, len, start] {
            h.extend(v.to_le_bytes());
        }
        h.extend(FIND64.to_le_bytes());
        h.extend([0; 4]);
        h.extend(at.to_le_bytes());
        h.extend(1u32.to_le_bytes());
    }
    h.extend(END.to_le_bytes());
    h.extend([0; 4]);
    let few = n.min(0xFFFF) as u16;
    h.extend(few.to_le_bytes());
    h.extend(few.to_le_bytes());
    h.extend((len.min(u64::from(u32::MAX)) as u32).to_le_bytes());
    h.extend((start.min(u64::from(u32::MAX)) as u32).to_le_bytes());
    h.extend([0; 2]);
    o.put(&h)?;
    o.flush()
}

/// Put `items` (files and folders below `base`) into a new file. `level`: 1 fast to 9 small. `zone`: minutes east of UTC, for
/// programs that only know local times. Nothing is left when it fails.
pub fn create(out: &Path, base: &Path, items: &[PathBuf], level: u32, zone: i32, p: &Progress) -> Result<Done, Error> {
    p.check()?;
    let mut done = Done::default();
    let entries = walk(base, items, &mut done.skipped);
    p.all.store(entries.iter().map(|e| e.size).sum(), Ordering::Relaxed);
    let half = out.with_extension("zip.part");
    let r = File::create(&half).map_err(Error::from).and_then(|f| fill(f, &entries, level, zone, p, &mut done));
    match r.and_then(|()| std::fs::rename(&half, out).map_err(Error::from)) {
        Ok(()) => Ok(done),
        Err(e) => {
            let _ = std::fs::remove_file(&half);
            Err(e)
        }
    }
}

fn fill(f: File, entries: &[Entry], level: u32, zone: i32, p: &Progress, done: &mut Done) -> Result<(), Error> {
    let mut jobs = Vec::new();
    for (i, e) in entries.iter().enumerate().filter(|e| !e.1.dir) {
        let n = e.size.div_ceil(PIECE as u64).max(1);
        jobs.extend((0..n).map(|k| {
            let from = k * PIECE as u64;
            Job { entry: i, from, len: (e.size - from).min(PIECE as u64) as usize, last: k + 1 == n }
        }));
    }
    let workers = threads().min(jobs.len()).max(1);
    let ahead = workers * 2;
    let (next, shelf) = (AtomicUsize::new(0), Shelf { ready: Mutex::new((HashMap::new(), 0, false)), changed: Condvar::new() });
    let mut o = Out { f, at: 0, buf: Vec::with_capacity(PIECE) };
    let mut all: Vec<Written> = Vec::with_capacity(entries.len());
    for (i, e) in entries.iter().enumerate().filter(|e| e.1.dir) {
        all.push(Written { entry: i, at: o.at, crc: 0, small: 0, stored: true });
        o.put(&local(e, zone, 0, 0, true))?;
    }
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                let mut w = Worker { entries, z: Compress::new(Compression::new(level), false), open: None, buf: Vec::new() };
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(j) = jobs.get(i) else { return };
                    {
                        // Not further ahead of the writer than there is memory for.
                        let mut g = shelf.ready.lock().unwrap_or_else(|e| e.into_inner());
                        while i >= g.1 + ahead && !g.2 {
                            g = shelf.changed.wait(g).unwrap_or_else(|e| e.into_inner());
                        }
                        if g.2 {
                            return;
                        }
                    }
                    let r = w.piece(*j);
                    shelf.ready.lock().unwrap_or_else(|e| e.into_inner()).0.insert(i, r);
                    shelf.changed.notify_all();
                }
            });
        }
        let r: Result<(), Error> = (|| {
            let (mut crc, mut small, mut at, mut skip) = (Crc::new(), 0u64, 0u64, false);
            for (i, j) in jobs.iter().enumerate() {
                let piece = {
                    let mut g = shelf.ready.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        p.check()?;
                        if let Some(r) = g.0.remove(&i) {
                            g.1 = i + 1;
                            break r;
                        }
                        g = shelf.changed.wait_timeout(g, std::time::Duration::from_millis(100)).unwrap_or_else(|e| e.into_inner()).0;
                    }
                };
                shelf.changed.notify_all();
                let e = &entries[j.entry];
                if j.from == 0 {
                    (crc, small, at, skip) = (Crc::new(), 0, o.at, false);
                }
                let piece = match piece {
                    Ok(p) => p,
                    // In use by another program: everything else still goes in.
                    Err(_) if j.from == 0 => {
                        done.skipped.push(e.path.clone());
                        skip = true;
                        p.add(j.len);
                        continue;
                    }
                    Err(_) if skip => {
                        p.add(j.len);
                        continue;
                    }
                    Err(e) => return Err(e.into()),
                };
                if skip {
                    p.add(j.len);
                    continue;
                }
                crc.combine(&piece.crc);
                small += piece.data.len() as u64;
                if j.from == 0 {
                    // The numbers are right at once when the file is one piece; otherwise they come at its end.
                    o.put(&local(e, zone, crc.sum(), small, piece.stored))?;
                }
                o.put(&piece.data)?;
                p.add(j.len);
                if j.last {
                    if j.from != 0 {
                        let h = local(e, zone, crc.sum(), small, piece.stored);
                        o.patch(at, &h)?;
                    }
                    done.files += 1;
                    done.bytes += e.size;
                    all.push(Written { entry: j.entry, at, crc: crc.sum(), small, stored: piece.stored });
                }
            }
            Ok(())
        })();
        // Also after an error: nobody may wait for a turn that never comes.
        shelf.ready.lock().unwrap_or_else(|e| e.into_inner()).2 = true;
        shelf.changed.notify_all();
        r
    })?;
    directory(&mut o, entries, &all, zone)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn times_and_lists() {
        // 2026-12-24 21:30:10 UTC, and the same moment seven hours further east.
        assert_eq!(super::dos(1_798_147_810, 0), (46 << 25 | 12 << 21 | 24 << 16 | 21 << 11 | 30 << 5 | 5) as u32);
        assert_eq!(super::dos(1_798_147_810, 420) >> 16 & 31, 25);
        assert_eq!(super::dos(0, 0), 0x0021_0000);
        assert!(super::DENSE.windows(2).all(|w| w[0] < w[1]));
    }
}
