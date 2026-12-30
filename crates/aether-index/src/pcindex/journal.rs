//! The change journal Windows keeps for a drive: which folders changed since the last look.

use std::collections::HashSet;
use std::ffi::c_void;

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Storage::FileSystem::{FILE_READ_ATTRIBUTES, SYNCHRONIZE};
use windows::Win32::System::IO::DeviceIoControl;

use super::Drive;
use super::read::{open_dir, short_id};

/// (journal, oldest record, next record). None = the drive keeps no journal.
fn journal_state(letter: char) -> Option<(u64, i64, i64)> {
    let h = open_dir(&format!("{letter}:\\"), FILE_READ_ATTRIBUTES.0 | SYNCHRONIZE.0)?;
    let mut out = [0u64; 10];
    let mut n = 0u32;
    // SAFETY: out is large enough for USN_JOURNAL_DATA; h is closed right after.
    let ok = unsafe {
        let r = DeviceIoControl(h, 0x0009_00F4, None, 0, Some(out.as_mut_ptr() as *mut c_void), 80, Some(&mut n), None);
        let _ = CloseHandle(h);
        r.is_ok()
    };
    (ok && n >= 24 && out[0] != 0).then_some((out[0], out[1] as i64, out[2] as i64))
}

/// Folders in which something was created, deleted, renamed or written to since `from`, and where the journal is now.
pub(super) fn journal_since(letter: char, journal: u64, from: i64) -> Option<(HashSet<u64>, i64)> {
    let (id, first, next) = journal_state(letter)?;
    if id != journal || from < first || from > next {
        return None;
    }
    if from == next { Some((HashSet::new(), next)) } else { records(letter, journal, from, next) }
}

/// Read the journal from one place to another. None: it can't be read.
fn records(letter: char, journal: u64, from: i64, next: i64) -> Option<(HashSet<u64>, i64)> {
    // ReFS only has records of version 3, with longer numbers.
    [2, 3].into_iter().find_map(|version| records_of(version, letter, journal, from, next))
}

fn records_of(version: u64, letter: char, journal: u64, from: i64, next: i64) -> Option<(HashSet<u64>, i64)> {
    let mut set = HashSet::new();
    let h = open_dir(&format!("{letter}:\\"), FILE_READ_ATTRIBUTES.0 | SYNCHRONIZE.0)?;
    let mut buf = vec![0u64; 32768];
    let mut at = from;
    let mut good = true;
    loop {
        // READ_USN_JOURNAL_DATA_V1: start, reasons (overwrite, extend, truncate, create, delete, both renames, dates), only on close,
        // timeout, bytes to wait for, journal, the lowest and the highest version.
        let ask: [u64; 6] = [at as u64, 0x0000_B307, 0, 0, journal, version | version << 16];
        let mut n = 0u32;
        // SAFETY: both buffers live through the call and their sizes are right.
        let r = unsafe {
            DeviceIoControl(h, 0x0009_03AB, Some(ask.as_ptr() as *const c_void), 48, Some(buf.as_mut_ptr() as *mut c_void), (buf.len() * 8) as u32, Some(&mut n), None)
        };
        if r.is_err() || n < 8 {
            good = r.is_ok();
            break;
        }
        // SAFETY: the first n bytes were written by the call.
        let b = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, n as usize) };
        let u64_at = |o: usize| b.get(o..o + 8).map_or(0, |s| u64::from_le_bytes(s.try_into().unwrap_or_default()));
        let now = u64_at(0) as i64;
        let mut o = 8;
        while o + 40 <= b.len() {
            let len = u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as usize;
            if len == 0 {
                break;
            }
            // ParentFileReferenceNumber
            set.insert(match version {
                2 => u64_at(o + 16),
                _ => short_id(b[o + 24..o + 40].try_into().unwrap_or_default()),
            });
            o += len;
        }
        if now <= at {
            break;
        }
        at = now;
        if at >= next {
            break;
        }
    }
    // SAFETY: opened above, used by nobody else.
    let _ = unsafe { CloseHandle(h) };
    good.then_some((set, at))
}

pub(super) fn mark(letter: char) -> Drive {
    // One that Windows tells about but doesn't let us read is as good as none.
    let readable = |&(journal, _, usn): &(u64, i64, i64)| records(letter, journal, usn, usn).is_some();
    let (journal, _, usn) = journal_state(letter).filter(readable).unwrap_or_default();
    Drive { letter: letter as u64, journal, usn }
}
