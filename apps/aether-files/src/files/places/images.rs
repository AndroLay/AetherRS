//! Disk images (.iso, .vhd): opening one as a drive, and which drives can be ejected again.

use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, HWND};
use windows::Win32::Storage::FileSystem::{
    BusTypeFileBackedVirtual, CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDriveTypeW, OPEN_EXISTING,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_QUERY, StorageDeviceProperty,
};
use windows::Win32::UI::Shell::{SEE_MASK_CLASSNAME, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::core::{HSTRING, PCWSTR, w};

const REMOVABLE: u32 = 2;
const FIXED: u32 = 3;
const DISC: u32 = 5;

/// Windows' own kind of file for the image, also when another program opens such files.
fn class_of(p: &Path) -> Option<PCWSTR> {
    let ext = p.extension()?.to_string_lossy().to_ascii_lowercase();
    match ext.as_str() {
        "iso" | "img" => Some(w!("Windows.IsoFile")),
        "vhd" | "vhdx" => Some(w!("Windows.VhdFile")),
        _ => None,
    }
}

pub(crate) fn is_image(p: &Path) -> bool {
    class_of(p).is_some()
}

/// Lets Windows open the image as a drive. It asks for permission where one is needed (.vhd), and opens the drive.
pub(crate) fn mount(frame: isize, image: std::path::PathBuf) {
    std::thread::spawn(move || {
        let Some(class) = class_of(&image) else { return };
        let file = HSTRING::from(image.as_os_str());
        let mut sei = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_CLASSNAME | SEE_MASK_NOASYNC,
            hwnd: HWND(frame as *mut _),
            lpVerb: w!("mount"),
            lpFile: PCWSTR(file.as_ptr()),
            lpClass: class,
            nShow: 1,
            ..Default::default()
        };
        // SAFETY: COM is started and ended on this thread; the texts live until the call returns.
        let done = unsafe {
            if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
                return;
            }
            let done = ShellExecuteExW(&mut sei);
            CoUninitialize();
            done
        };
        if done.is_err_and(|e| e.code() != ERROR_CANCELLED.to_hresult()) {
            crate::files::status::post_note(frame, "Windows could not open this disk image".into(), true);
        }
    });
}

/// Whether the drive (`E:\`) can be ejected: a stick, a disc, or a disk image.
pub(crate) fn can_eject(drive: &str) -> bool {
    let root = HSTRING::from(drive);
    // SAFETY: plain query.
    match unsafe { GetDriveTypeW(&root) } {
        REMOVABLE | DISC => true,
        FIXED => from_image(drive),
        _ => false,
    }
}

/// Whether a fixed drive is really a file. Reads what the drive says about itself, not the drive.
fn from_image(drive: &str) -> bool {
    let Some(letter) = drive.chars().next().filter(char::is_ascii_alphabetic) else { return false };
    let name = HSTRING::from(format!(r"\\.\{letter}:"));
    let ask = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceProperty, QueryType: PropertyStandardQuery, ..Default::default() };
    let mut says = STORAGE_DEVICE_DESCRIPTOR::default();
    let mut got = 0u32;
    // SAFETY: both structures live until the call ends and their sizes are given; the handle is closed.
    unsafe {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        let Ok(h) = CreateFileW(&name, 0, share, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) else { return false };
        let ok = DeviceIoControl(
            h,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(&raw const ask as *const _),
            std::mem::size_of_val(&ask) as u32,
            Some(&raw mut says as *mut _),
            std::mem::size_of_val(&says) as u32,
            Some(&mut got),
            None,
        );
        let _ = CloseHandle(h);
        ok.is_ok() && says.BusType == BusTypeFileBackedVirtual
    }
}
