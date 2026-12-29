//! What an app offers in its jump list besides recent files: "New InPrivate window", the friends of Steam, and so on.
//! Windows keeps them for each app in a file named after its id: a few numbers, then one shortcut after the other.

use super::prelude::*;
use std::ffi::c_void;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, IPersistStream, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{IShellLinkW, SHCreateMemStream, SHLoadIndirectString, ShellExecuteW, ShellLink};

#[derive(Clone)]
pub struct Task {
    pub name: String,
    file: String,
    args: String,
    dir: String,
}

const MOST: usize = 10;
/// How every shortcut begins: its size and its class.
const BEGINS: [u8; 20] = [0x4C, 0, 0, 0, 1, 0x14, 2, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];

/// The name of the file: a checksum (CRC-64) of the id in capitals.
fn file_name(aumid: &str) -> String {
    let mut c = u64::MAX;
    for b in aumid.to_uppercase().encode_utf16().flat_map(u16::to_le_bytes) {
        c ^= u64::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0x92C6_4265_D321_39A4 } else { c >> 1 };
        }
    }
    format!("{c:x}.customDestinations-ms")
}

fn places(b: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = b[at..].windows(BEGINS.len()).position(|w| w == BEGINS) {
        out.push(at + i);
        at += i + BEGINS.len();
    }
    out
}

/// UI thread, when a menu opens.
pub fn of(aumid: &str) -> Vec<Task> {
    if aumid.is_empty() {
        return Vec::new();
    }
    let Some(dir) = std::env::var_os("APPDATA") else { return Vec::new() };
    let f = std::path::PathBuf::from(dir).join(r"Microsoft\Windows\Recent\CustomDestinations").join(file_name(aumid));
    if f.metadata().map_or(true, |m| m.len() > 2 << 20) {
        return Vec::new();
    }
    let Ok(b) = std::fs::read(f) else { return Vec::new() };
    places(&b).into_iter().take(40).filter_map(|i| read(&b[i..])).take(MOST).collect()
}

fn read(b: &[u8]) -> Option<Task> {
    const TITLE: PROPERTYKEY = PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0xF29F85E0_4FF9_1068_AB91_08002B27B3D9), pid: 2 };
    let text = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]);
    // SAFETY: COM on the UI thread; the stream has a copy of the bytes, and all buffers are local.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistStream>().ok()?.Load(&SHCreateMemStream(Some(b))?).ok()?;
        let v = link.cast::<IPropertyStore>().ok()?.GetValue(&TITLE).ok()?;
        let p = PropVariantToStringAlloc(&v).ok()?;
        let mut name = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const c_void));
        if name.starts_with('@') {
            let mut own = [0u16; 200];
            SHLoadIndirectString(pcw(&to_wide_z(&name)), &mut own, None).ok()?;
            name = text(&own);
        }
        let (mut file, mut args, mut dir) = ([0u16; 600], [0u16; 1200], [0u16; 600]);
        link.GetPath(&mut file, std::ptr::null_mut(), 0).ok()?;
        let _ = link.GetArguments(&mut args);
        let _ = link.GetWorkingDirectory(&mut dir);
        let t = Task { name: name.trim().chars().take(80).collect(), file: text(&file), args: text(&args), dir: text(&dir) };
        (!t.name.is_empty() && !t.file.is_empty()).then_some(t)
    }
}

pub fn run(t: &Task) {
    let (f, a, d) = (to_wide_z(&t.file), to_wide_z(&t.args), to_wide_z(&t.dir));
    // SAFETY: all texts end with a zero and live for the call.
    unsafe { ShellExecuteW(None, PCWSTR::null(), pcw(&f), pcw(&a), if t.dir.is_empty() { PCWSTR::null() } else { pcw(&d) }, SW_SHOWNORMAL) };
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_are_those_of_windows() {
        assert_eq!(super::file_name("Chrome"), "5d696d521de238c3.customDestinations-ms");
        let mut b = vec![1, 2, 3];
        b.extend(super::BEGINS);
        b.extend([9; 5]);
        b.extend(super::BEGINS);
        assert_eq!(super::places(&b), [3, 28]);
        assert!(super::places(&b[..10]).is_empty());
    }
}
