//! The index as a file. It is mapped, not read, so all programs that search share it. A damaged one is refused.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::slice::from_ref;
use std::sync::Arc;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::IO::DeviceIoControl;

use super::map::{Column, Map, Text, raw};
use super::{Dir, Index, MAX_FILES, NONE, Names};

/// A head of 48 bytes (this, four sizes and the number of the rules), then the drives, the folders, the files and all names.
const MAGIC: &[u8; 8] = b"AEPCIX03";
const HEAD: usize = 48;
const MAX_POOL_BYTES: usize = 512 << 20;

impl Index {
    /// Write it to a file that is not there yet: one that is mapped can't be replaced.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p)?;
        }
        let tmp = path.with_extension(format!("tmp{}", std::process::id()));
        let moved = self.write(&tmp).and_then(|_| std::fs::rename(&tmp, path));
        if moved.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        moved
    }

    fn write(&self, path: &Path) -> std::io::Result<()> {
        let file = File::options().read(true).write(true).create(true).truncate(true).open(path)?;
        let_windows_compress(&file);
        let mut f = BufWriter::with_capacity(1 << 20, file);
        f.write_all(MAGIC)?;
        let pool: usize = self.dirs.iter().map(|d| self.text_of(d).len()).sum();
        for n in [self.drives.len(), self.dirs.len(), self.count, pool] {
            f.write_all(&(n as u64).to_le_bytes())?;
        }
        f.write_all(&self.rules.to_le_bytes())?;
        f.write_all(raw(&self.drives))?;
        // The folders follow each other without what is no longer used in between.
        let (mut name, mut first) = (0, 0);
        for d in self.dirs.iter() {
            f.write_all(raw(from_ref(&Dir { name, first, ..*d })))?;
            name += self.text_of(d).len() as u32;
            first += d.count;
        }
        let mut name = 0;
        for d in self.dirs.iter() {
            for file in self.files_of(d) {
                f.write_all(raw(from_ref(&super::File { end: file.end - d.name + name, ..*file })))?;
            }
            name += self.text_of(d).len() as u32;
        }
        for d in self.dirs.iter() {
            f.write_all(self.text_of(d).as_bytes())?;
        }
        f.flush()
    }

    /// None when there is no index yet, the file is damaged, or an earlier version has written it.
    pub fn load(path: &Path) -> Option<Index> {
        let map = Map::open(path)?;
        let head = map.get(..HEAD).filter(|h| h.starts_with(MAGIC))?;
        let mut counts = head[MAGIC.len()..].as_chunks::<8>().0.iter().map(|&n| usize::try_from(u64::from_le_bytes(n)));
        let mut count = |most: usize| counts.next()?.ok().filter(|&n| n <= most);
        let (drives, dirs, files, pool) = (count(26)?, count(2 * MAX_FILES)?, count(2 * MAX_FILES)?, count(MAX_POOL_BYTES)?);
        let dirs_at = HEAD + drives * size_of::<super::Drive>();
        let files_at = dirs_at + dirs * size_of::<Dir>();
        let rules = u64::from_le_bytes(head[HEAD - 8..].try_into().ok()?);
        let pool_at = files_at + files * size_of::<super::File>();
        if map.len() != pool_at + pool {
            return None;
        }
        let names = Names { files: Column::mapped(&map, files_at, files)?, pool: Text::new(Column::mapped(&map, pool_at, pool)?)? };
        let out = Index {
            drives: Column::mapped(&map, HEAD, drives)?.to_vec(),
            rules,
            dirs: Column::mapped(&map, dirs_at, dirs)?,
            base: Arc::new(names),
            count: files,
            ..Default::default()
        };
        out.sound().then(|| out.in_order())
    }

    /// Every number points to something, and every name is a whole one, so nothing later can go wrong.
    pub(super) fn sound(&self) -> bool {
        let mut count = 0;
        self.dirs.iter().enumerate().all(|(i, d)| {
            count += d.count as usize;
            let files = self.files_of(d);
            let mut at = d.name.saturating_add(d.len);
            (d.parent == NONE || (d.parent as usize) < i)
                && files.len() == d.count as usize
                && self.text(d.name, at).is_some()
                && files.iter().all(|f| self.text(std::mem::replace(&mut at, f.end), f.end).is_some())
        }) && count == self.count
    }
}

/// Names take about half the room this way, and the file can still be mapped. Some drives can't do it: then it stays as it is.
fn let_windows_compress(file: &File) {
    const FSCTL_SET_COMPRESSION: u32 = 0x0009_C040;
    let (default, mut n) = (1u16, 0u32);
    // SAFETY: the file is open for reading and writing; the number lives through the call.
    let _ = unsafe { DeviceIoControl(HANDLE(file.as_raw_handle()), FSCTL_SET_COMPRESSION, Some((&raw const default).cast()), 2, None, 0, Some(&mut n), None) };
}
