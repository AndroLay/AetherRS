//! Two copies at once on a disk that has to move its head, or on a stick, take longer than one after the other. Each copy
//! is a program of its own, so they wait for each other through a named lock per disk. Windows opens the lock again when a
//! program ends, however it ends. Fast disks and folders of other PCs never wait.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_FAILED, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
    BusTypeUsb, CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Ioctl::{
    DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_GET_DEVICE_NUMBER, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery,
    STORAGE_DEVICE_DESCRIPTOR, STORAGE_DEVICE_NUMBER, STORAGE_PROPERTY_ID, STORAGE_PROPERTY_QUERY, StorageDeviceProperty,
    StorageDeviceSeekPenaltyProperty,
};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForMultipleObjects};
use windows::Win32::System::IO::DeviceIoControl;

use super::{same_volume, Answer, ProgressSnap};

/// The disks this copy has for itself. Has to end on the thread that got it.
pub(super) struct Turn {
    locks: Vec<HANDLE>,
    ours: bool,
}

impl Drop for Turn {
    fn drop(&mut self) {
        for h in &self.locks {
            // SAFETY: handles of `wait`, let go and closed once.
            unsafe {
                if self.ours {
                    let _ = ReleaseMutex(*h);
                }
                let _ = CloseHandle(*h);
            }
        }
    }
}

fn ask<Q, A: Default>(drive: HANDLE, code: u32, query: Option<&Q>) -> Option<A> {
    let mut says = A::default();
    let mut got = 0u32;
    // SAFETY: both structures live until the call ends, and their sizes are given.
    unsafe {
        DeviceIoControl(
            drive,
            code,
            query.map(|q| std::ptr::from_ref(q).cast()),
            query.map_or(0, |q| std::mem::size_of_val(q) as u32),
            Some((&raw mut says).cast()),
            std::mem::size_of::<A>() as u32,
            Some(&mut got),
            None,
        )
    }
    .ok()?;
    Some(says)
}

/// The number of the disk below this path when copies there should take turns.
fn slow_disk(p: &Path) -> Option<u32> {
    let text = p.to_string_lossy();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    let letter = text.chars().next().filter(char::is_ascii_alphabetic)?;
    if text.as_bytes().get(1) != Some(&b':') {
        return None;
    }
    let name = HSTRING::from(format!(r"\\.\{letter}:"));
    // SAFETY: asks about the drive without reading it; the handle is closed below.
    let drive = unsafe {
        CreateFileW(&name, 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None)
    }
    .ok()?;
    let about = |id: STORAGE_PROPERTY_ID| STORAGE_PROPERTY_QUERY { PropertyId: id, QueryType: PropertyStandardQuery, ..Default::default() };
    let number = ask::<(), STORAGE_DEVICE_NUMBER>(drive, IOCTL_STORAGE_GET_DEVICE_NUMBER, None).map(|n| n.DeviceNumber);
    let head: Option<DEVICE_SEEK_PENALTY_DESCRIPTOR> =
        ask(drive, IOCTL_STORAGE_QUERY_PROPERTY, Some(&about(StorageDeviceSeekPenaltyProperty)));
    let device: Option<STORAGE_DEVICE_DESCRIPTOR> = ask(drive, IOCTL_STORAGE_QUERY_PROPERTY, Some(&about(StorageDeviceProperty)));
    // SAFETY: opened above, closed once.
    let _ = unsafe { CloseHandle(drive) };
    let slow = head.is_some_and(|h| h.IncursSeekPenalty) || device.is_some_and(|d| d.BusType == BusTypeUsb);
    number.filter(|_| slow)
}

/// Waits until no other copy uses these disks. "Start now" and Cancel end the waiting.
pub(super) fn wait(
    sources: &[PathBuf],
    dest: &Path,
    is_move: bool,
    snap: &Mutex<ProgressSnap>,
    reply: &Mutex<Option<Answer>>,
    cancelled: &AtomicBool,
) -> Turn {
    let mut turn = Turn { locks: Vec::new(), ours: false };
    // Moving within a drive only changes names.
    if is_move && sources.iter().all(|s| same_volume(s, dest)) {
        return turn;
    }
    let mut roots: Vec<&Path> = vec![dest];
    for s in sources {
        if !roots.iter().any(|r| same_volume(r, s)) {
            roots.push(s);
        }
    }
    let mut disks: Vec<u32> = roots.into_iter().filter_map(slow_disk).collect();
    disks.sort_unstable();
    disks.dedup();
    for d in disks {
        let name = HSTRING::from(format!(r"Local\AetherRS.Copy.Disk{d}"));
        // SAFETY: a lock with a name; `Turn` closes it.
        if let Ok(h) = unsafe { CreateMutexW(None, false, &name) } {
            turn.locks.push(h);
        }
    }
    if turn.locks.is_empty() {
        return turn;
    }
    let mut told = false;
    loop {
        // All or none, so that two copies can't each hold what the other needs.
        // SAFETY: the handles stay open as long as `turn`.
        let got = unsafe { WaitForMultipleObjects(&turn.locks, true, if told { 100 } else { 0 }) };
        if got != WAIT_TIMEOUT {
            turn.ours = got != WAIT_FAILED;
            break;
        }
        if !std::mem::replace(&mut told, true) {
            if let Ok(mut s) = snap.lock() {
                s.waiting = true;
            }
        }
        if cancelled.load(Ordering::Relaxed) || reply.lock().is_ok_and(|mut r| r.take().is_some()) {
            break;
        }
    }
    if told {
        if let Ok(mut s) = snap.lock() {
            s.waiting = false;
        }
    }
    turn
}
