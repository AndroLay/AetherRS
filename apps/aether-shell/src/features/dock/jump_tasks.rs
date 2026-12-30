//! What an app offers in its jump list besides recent files: "New InPrivate window", the friends of Steam, and so on.
//! Windows keeps them for each app in a file named after its id: a few numbers, then one shortcut after the other.

use std::ffi::c_void;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistStream};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::UI::Shell::{IShellLinkW, SHCreateMemStream, SHLoadIndirectString, ShellLink};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::MSG;

#[derive(Clone)]
pub struct Task {
    pub name: String,
    file: String,
    args: String,
    dir: String,
    /// The app asks for administrator rights with this one, such as "Run ISE as Administrator".
    admin: bool,
}

const MOST: usize = 10;
/// How every shortcut begins: its size and its class.
const BEGINS: [u8; 20] = [0x4C, 0, 0, 0, 1, 0x14, 2, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
/// In the flags after the class: "Run as administrator" is ticked.
const RUN_AS_ADMIN: u32 = 0x2000;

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

fn wants_admin(b: &[u8]) -> bool {
    b.get(20..24).is_some_and(|f| u32::from_le_bytes([f[0], f[1], f[2], f[3]]) & RUN_AS_ADMIN != 0)
}

/// Leaves out what only repeats the menu's own "Run as administrator" for the program `exe`.
pub fn without_own_admin(mut tasks: Vec<Task>, exe: &str) -> Vec<Task> {
    let own = crate::lang::tr("Run as administrator").to_lowercase();
    tasks.retain(|t| !(t.admin && t.args.is_empty() && (t.file.eq_ignore_ascii_case(exe) || t.name.to_lowercase() == own)));
    tasks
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
        // As long as a shortcut can hold: a command cut in the middle would do something else.
        let (mut file, mut args, mut dir) = ([0u16; 1024], vec![0u16; 32 * 1024], [0u16; 1024]);
        link.GetPath(&mut file, std::ptr::null_mut(), 0).ok()?;
        let _ = link.GetArguments(&mut args);
        let _ = link.GetWorkingDirectory(&mut dir);
        let t = Task { name: name.trim().chars().take(80).collect(), file: text(&file), args: text(&args), dir: text(&dir), admin: wants_admin(b) };
        (!t.name.is_empty() && !t.file.is_empty()).then_some(t)
    }
}

/// Says that a click did not open what it should.
pub fn not_opened(name: &str, code: u32) {
    if code == aether_core::proc::CANCELLED {
        return;
    }
    log(&format!("menu: not opened, error {code}"));
    // The message has room for 95 characters.
    let name: String = name.chars().take(40).collect();
    crate::shell::popups::message(&format!("Could not open {name}"), 0xE7BA, true, 4000);
}

pub fn run(t: &Task) {
    if t.admin {
        return crate::shell::elevate::task(&t.name, &t.file, &t.args, &t.dir);
    }
    if let Err(code) = aether_core::proc::open(MSG.get(), &t.file, &t.args, &t.dir) {
        not_opened(&t.name, code);
    }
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
