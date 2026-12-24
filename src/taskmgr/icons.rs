//! The icon of a program. Many files have none: helpers of a larger program, and apps of the Store, whose picture lies
//! beside them. Then the app itself, or the program they belong to, lends its own.

use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::UI::WindowsAndMessaging::HICON;

/// `lp`: a `Found`, from the finder's thread.
pub const WM_FOUND: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 12;

/// An icon on its way to the window. Icons belong to the program, not to the thread that made them.
pub struct Found {
    pub key: String,
    icon: isize,
}

impl Found {
    pub fn icon(&self) -> HICON {
        HICON(self.icon as *mut _)
    }

    pub fn give_back(&self) {
        // SAFETY: nobody else has it.
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyIcon(self.icon()) };
    }
}

/// The thread that looks for icons. It ends with the window.
pub struct Finder(std::sync::mpsc::Sender<(String, String, Option<String>)>);

impl Finder {
    pub fn new(h: windows::Win32::Foundation::HWND) -> Finder {
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        let (tx, rx) = std::sync::mpsc::channel::<(String, String, Option<String>)>();
        let to = h.0 as isize;
        let _ = std::thread::Builder::new().name("icons".into()).spawn(move || {
            // SAFETY: the shell needs COM on the thread that asks; it ends with the thread.
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            for (key, path, app) in rx {
                let Some(icon) = find(&path, app.as_deref()) else { continue };
                let f = Box::into_raw(Box::new(Found { key, icon: icon.0 as isize }));
                // SAFETY: the window takes the box over; when it is gone, it is taken back here.
                unsafe {
                    if windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(to as *mut _)), WM_FOUND, WPARAM(0), LPARAM(f as isize)).is_err() {
                        Box::from_raw(f).give_back();
                        return;
                    }
                }
            }
        });
        Finder(tx)
    }

    pub fn ask(&self, key: &str, path: &str, app: Option<String>) {
        let _ = self.0.send((key.to_string(), path.to_string(), app));
    }
}

/// Folders that hold many programs that have nothing to do with each other.
const SHARED: [&str; 10] = ["program files", "program files (x86)", "windowsapps", "windows", "system32", "syswow64", "programs", "local", "roaming", "programdata"];
/// Programs beside another one that say nothing about it.
const ASIDE: [&str; 7] = ["unins", "uninst", "setup", "install", "crash", "report", "redist"];

pub fn has_icon(path: &str) -> bool {
    let p = crate::wide::to_wide_z(path);
    // SAFETY: with -1 it only counts the icons in the file.
    unsafe { windows::Win32::UI::Shell::ExtractIconExW(PCWSTR(p.as_ptr()), -1, None, None, 0) > 0 }
}

/// The folders to look in: that of the file and up to two above, but never one that programs share.
pub fn folders(path: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for d in Path::new(path).ancestors().skip(1).take(3) {
        let name = d.file_name().map(|n| n.to_string_lossy().to_lowercase());
        match name {
            Some(n) if !SHARED.contains(&n.as_str()) => out.push(d.to_path_buf()),
            _ => break,
        }
    }
    out
}

/// Another program of the same maker, in the same place, that has an icon. The largest file is usually the program itself.
fn neighbor(path: &str) -> Option<String> {
    let own = path.to_lowercase();
    // A package of the Store has one maker, and its helpers often don't name them.
    let maker = if own.contains(r"\windowsapps\") { None } else { Some(super::model::version_field(path, "CompanyName")?) };
    for d in folders(path) {
        let mut near: Vec<(u64, String)> = std::fs::read_dir(&d)
            .into_iter()
            .flatten()
            .flatten()
            .take(400)
            .filter_map(|f| {
                let n = f.file_name().to_string_lossy().to_lowercase();
                let fits = n.ends_with(".exe") && !ASIDE.iter().any(|a| n.contains(a));
                let p = f.path().to_string_lossy().into_owned();
                (fits && p.to_lowercase() != own).then(|| Some((f.metadata().ok()?.len(), p)))?
            })
            .collect();
        near.sort_by_key(|f| std::cmp::Reverse(f.0));
        let found = near.into_iter().take(8).find(|(_, p)| has_icon(p) && (maker.is_none() || super::model::version_field(p, "CompanyName") == maker));
        if let Some((_, p)) = found {
            return Some(p);
        }
    }
    None
}

/// The picture Windows shows for this file or app (`shell:AppsFolder\...`).
fn shown(what: &str) -> Option<HICON> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{SHGetFileInfoW, SHParseDisplayName, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_PIDL};
    let w = crate::wide::to_wide_z(what);
    let mut fi = SHFILEINFOW::default();
    let size = std::mem::size_of::<SHFILEINFOW>() as u32;
    // SAFETY: local output struct; the item list is given back.
    unsafe {
        if what.starts_with("shell:") {
            let mut id = std::ptr::null_mut();
            SHParseDisplayName(PCWSTR(w.as_ptr()), None, &mut id, 0, None).ok()?;
            SHGetFileInfoW(PCWSTR(id.cast()), Default::default(), Some(&mut fi), size, SHGFI_PIDL | SHGFI_ICON | SHGFI_LARGEICON);
            CoTaskMemFree(Some(id.cast()));
        } else {
            SHGetFileInfoW(PCWSTR(w.as_ptr()), Default::default(), Some(&mut fi), size, SHGFI_ICON | SHGFI_LARGEICON);
        }
    }
    (!fi.hIcon.is_invalid()).then_some(fi.hIcon)
}

/// `app`: the id of the app, when it is one of the Store. `None`: nothing in this program has an icon.
pub fn find(path: &str, app: Option<&str>) -> Option<HICON> {
    // A shortcut or a document has the icon Windows shows for it.
    if has_icon(path) || !path.to_ascii_lowercase().ends_with(".exe") {
        return shown(path);
    }
    app.and_then(|a| shown(&format!("shell:AppsFolder\\{a}"))).or_else(|| shown(&neighbor(path)?))
}

/// The id of the app a process belongs to; most have none.
pub fn app_of(pid: u32) -> Option<String> {
    use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS};
    use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    let mut b = [0u16; 256];
    let mut n = b.len() as u32;
    // SAFETY: the handle is closed; the buffer lives for the call.
    let r = unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let r = GetApplicationUserModelId(h, &mut n, Some(windows::core::PWSTR(b.as_mut_ptr())));
        let _ = CloseHandle(h);
        r
    };
    (r == ERROR_SUCCESS && n > 1).then(|| String::from_utf16_lossy(&b[..n as usize - 1]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_folders_of_the_program_are_searched() {
        let f = |p: &str| folders(p).iter().map(|d| d.to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(f(r"C:\Program Files (x86)\Maker\Update\1.3\Crash.exe"), [r"C:\Program Files (x86)\Maker\Update\1.3", r"C:\Program Files (x86)\Maker\Update", r"C:\Program Files (x86)\Maker"]);
        assert_eq!(f(r"C:\Program Files\Maker\a.exe"), [r"C:\Program Files\Maker"]);
        assert!(f(r"C:\Windows\System32\svchost.exe").is_empty() && f(r"D:\a.exe").is_empty());
    }

    #[test]
    fn windows_programs_with_and_without_an_icon() {
        let win = std::env::var("SystemRoot").unwrap();
        assert!(has_icon(&format!(r"{win}\explorer.exe")));
        assert!(!has_icon(&format!(r"{win}\System32\csrss.exe")) && find(&format!(r"{win}\System32\csrss.exe"), None).is_none());
    }

    /// Every process has a file, also those this program may not open.
    #[test]
    fn the_file_of_a_protected_process_is_found() {
        let mut buf = Vec::new();
        let all = super::super::sys::processes(&mut buf);
        let p = all.iter().find(|p| p.name.eq_ignore_ascii_case("services.exe")).unwrap();
        let path = super::super::sys::image_path(p.pid).unwrap().to_lowercase();
        assert!(path.ends_with(r":\windows\system32\services.exe"), "{path}");
    }
}
