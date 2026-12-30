//! The index as a file. A damaged one is refused.

use std::path::Path;

use super::{Index, MAX_FILES, NONE};

const MAGIC_V1: &[u8; 8] = b"AEPCIX01";
/// Compressed on-disk index format (40-byte header + raw Deflate level 2 payload; ~65-75% smaller on disk).
const MAGIC_V2: &[u8; 8] = b"AEPCIX02";
const MAX_POOL_BYTES: u64 = 512 << 20;

impl Index {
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
                plain: Default::default(), trail: Default::default(),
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
                plain: Default::default(), trail: Default::default(),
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
    pub(super) fn sound(&self) -> bool {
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
