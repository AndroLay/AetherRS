//! Numbers and names, made in memory or read from a file that is mapped into it.
//!
//! What is mapped is not memory of this program: Windows loads the parts that are looked at, gives them to every program that searches,
//! and takes them back when memory is short.

use std::fs::{File, OpenOptions};
use std::marker::PhantomData;
use std::ops::Deref;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::sync::Arc;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READONLY, UnmapViewOfFile,
};
use windows::core::PCWSTR;

/// A whole file, only to be read.
#[derive(Debug)]
pub(super) struct Map {
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    len: usize,
    /// Kept open: as long as it is, nobody can write to the file.
    _file: File,
}

// SAFETY: nothing is ever written to it, so every thread can read it.
unsafe impl Send for Map {}
// SAFETY: as above.
unsafe impl Sync for Map {}

impl Map {
    pub(super) fn open(path: &Path) -> Option<Arc<Map>> {
        // Others may read it, and delete it when there is a newer one.
        let file = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0).open(path).ok()?;
        let len = usize::try_from(file.metadata().ok()?.len()).ok().filter(|&n| n > 0)?;
        // SAFETY: the file is open; the view outlives the handle of the mapping, which is closed here.
        let view = unsafe {
            let map = CreateFileMappingW(HANDLE(file.as_raw_handle()), None, PAGE_READONLY, 0, 0, PCWSTR::null()).ok()?;
            let view = MapViewOfFile(map, FILE_MAP_READ, 0, 0, 0);
            let _ = CloseHandle(map);
            view
        };
        (!view.Value.is_null()).then(|| Arc::new(Map { view, len, _file: file }))
    }
}

impl Deref for Map {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        // SAFETY: the view has the length of the file, and nobody can change the file while it is open here.
        unsafe { std::slice::from_raw_parts(self.view.Value as *const u8, self.len) }
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: mapped by `open`; every column holds the map as long as it reads from it.
        let _ = unsafe { UnmapViewOfFile(self.view) };
    }
}

/// Numbers in C order without gaps, for which every pattern of bits means something.
///
/// # Safety
/// Bytes of a file are read as this type.
pub(super) unsafe trait Plain: Copy {}
// SAFETY: one byte.
unsafe impl Plain for u8 {}
// SAFETY: as above.
unsafe impl Plain for u64 {}

/// A list of such numbers.
#[derive(Debug)]
pub(super) enum Column<T> {
    Own(Vec<T>),
    Mapped { map: Arc<Map>, from: usize, count: usize, of: PhantomData<T> },
}

impl<T> Default for Column<T> {
    fn default() -> Self {
        Column::Own(Vec::new())
    }
}

impl<T: Plain> Column<T> {
    /// `count` of them, from this byte of the file on. None: the file has no such place.
    pub(super) fn mapped(map: &Arc<Map>, from: usize, count: usize) -> Option<Self> {
        let bytes = map.get(from..from.checked_add(count.checked_mul(size_of::<T>())?)?)?;
        bytes.as_ptr().cast::<T>().is_aligned().then(|| Column::Mapped { map: Arc::clone(map), from, count, of: PhantomData })
    }

    /// To add something. What was mapped is read into memory for it.
    pub(super) fn own(&mut self) -> &mut Vec<T> {
        if let Column::Mapped { .. } = self {
            *self = Column::Own(self.to_vec());
        }
        match self {
            Column::Own(list) => list,
            Column::Mapped { .. } => unreachable!(),
        }
    }
}

impl<T: Plain> Deref for Column<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        match self {
            Column::Own(list) => list,
            // SAFETY: `mapped` has checked the place and its alignment, and any bytes are a valid `T`.
            Column::Mapped { map, from, count, .. } => unsafe { std::slice::from_raw_parts(map.as_ptr().add(*from).cast(), *count) },
        }
    }
}

/// Names, one after the other.
#[derive(Default, Debug)]
pub(super) struct Text(Column<u8>);

impl Text {
    /// None: this is no text.
    pub(super) fn new(bytes: Column<u8>) -> Option<Text> {
        std::str::from_utf8(&bytes).is_ok().then_some(Text(bytes))
    }

    pub(super) fn push_str(&mut self, text: &str) {
        self.0.own().extend_from_slice(text.as_bytes());
    }
}

impl Deref for Text {
    type Target = str;

    fn deref(&self) -> &str {
        // SAFETY: `new` has checked it, only whole strings are added, and a mapped file doesn't change.
        unsafe { std::str::from_utf8_unchecked(&self.0) }
    }
}

/// Plain numbers as bytes.
pub(super) fn raw<T: Plain>(v: &[T]) -> &[u8] {
    // SAFETY: `Plain` has no gaps, so every byte has a value.
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), size_of_val(v)) }
}
