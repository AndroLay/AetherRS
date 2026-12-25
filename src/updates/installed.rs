//! What is installed on this PC, and removing it: always with the uninstaller of the app or with Windows, never by deleting
//! its folder.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::WindowsAndMessaging::{PrivateExtractIconsW, HICON, SW_SHOWNORMAL};

use crate::wide::{pcw, to_wide_z};

#[derive(Clone, Debug, PartialEq)]
pub enum How {
    /// The uninstaller the app wrote down.
    Command(String),
    /// Full name of a package of the Store.
    Package(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub name: String,
    pub maker: String,
    pub version: String,
    /// In KB; 0 = the app doesn't say.
    pub size: u32,
    /// `yyyymmdd`, as the installers write it.
    pub date: String,
    pub how: How,
    /// "file,number" for a program, "app:id" for the Store.
    icon: String,
}

impl App {
    /// "Mozilla · 146.0 · 230 MB": only what is known.
    pub fn about(&self) -> String {
        let size = match self.size {
            0 => String::new(),
            k if k < 1024 => format!("{k} KB"),
            k if k < 1024 * 1024 => format!("{} MB", (k + 512) / 1024),
            k => format!("{:.1} GB", f64::from(k) / 1_048_576.0),
        };
        [self.maker.as_str(), self.version.as_str(), size.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" \u{B7} ")
    }
}

static LIST: Mutex<Option<Vec<App>>> = Mutex::new(None);
static LOOKING: AtomicBool = AtomicBool::new(false);
/// Icons by name of the app. They belong to the program and stay until it ends.
static ICONS: Mutex<Option<HashMap<String, isize>>> = Mutex::new(None);

#[derive(Clone, Copy, PartialEq)]
pub enum Order {
    Name,
    Size,
    Newest,
}

pub fn sorted(mut v: Vec<App>, by: Order) -> Vec<App> {
    // Names once, not again for every comparison.
    v.sort_by_cached_key(|a| a.name.to_lowercase());
    match by {
        Order::Name => {}
        Order::Size => v.sort_by_key(|a| std::cmp::Reverse(a.size)),
        Order::Newest => v.sort_by(|a, b| b.date.cmp(&a.date)),
    }
    v
}

/// `None` while nothing was read yet.
pub fn list() -> Option<Vec<App>> {
    LIST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Is there a program whose name begins like this? In small letters.
pub fn has(name: &str) -> bool {
    let name = plain(name);
    if name.is_empty() {
        return false;
    }
    let g = LIST.lock().unwrap_or_else(|e| e.into_inner());
    g.iter().flatten().any(|a| a.name.get(..name.len()).is_some_and(|b| b.eq_ignore_ascii_case(&name)) && !a.name[name.len()..].starts_with(char::is_alphanumeric))
}

pub fn looking() -> bool {
    LOOKING.load(Ordering::Relaxed)
}

/// Names are written differently by installers and the package manager: "7-Zip 24.08 (x64)" is "7-Zip".
fn plain(name: &str) -> String {
    let cut = name.split(" (").next().unwrap_or(name);
    let words: Vec<&str> = cut.split_whitespace().take_while(|w| !w.starts_with(|c: char| c.is_ascii_digit()) || cut.starts_with(*w)).collect();
    words.join(" ").to_lowercase()
}

/// The icon of an app by its name, once it was read.
pub fn icon(name: &str) -> Option<HICON> {
    let g = ICONS.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.as_ref()?;
    m.get(&name.to_lowercase()).or_else(|| m.get(&plain(name))).map(|h| HICON(*h as *mut _))
}

/// Read everything beside the window: first the list, then the icons.
pub fn look() {
    if LOOKING.swap(true, Ordering::Relaxed) {
        return;
    }
    let _ = std::thread::Builder::new().name("installed-apps".into()).spawn(|| {
        // SAFETY: COM for this thread; it ends with the thread.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let mut all = programs();
        all.extend(packages());
        *LIST.lock().unwrap_or_else(|e| e.into_inner()) = Some(all.clone());
        LOOKING.store(false, Ordering::Relaxed);
        super::tell();
        for (i, a) in all.iter().enumerate() {
            let known = ICONS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|m| m.contains_key(&a.name.to_lowercase()));
            if known {
                continue;
            }
            if let Some(h) = read_icon(&a.icon) {
                let mut g = ICONS.lock().unwrap_or_else(|e| e.into_inner());
                let m = g.get_or_insert_with(HashMap::new);
                m.insert(a.name.to_lowercase(), h.0 as isize);
                m.entry(plain(&a.name)).or_insert(h.0 as isize);
            }
            if i % 12 == 11 {
                super::tell();
            }
        }
        super::tell();
    });
}

fn read_icon(from: &str) -> Option<HICON> {
    if let Some(id) = from.strip_prefix("app:") {
        return crate::taskmgr::icons::find("app.exe", Some(id));
    }
    let (file, n) = split_icon(from);
    if file.is_empty() {
        return None;
    }
    let mut path = [0u16; 260];
    let w: Vec<u16> = file.encode_utf16().collect();
    if w.len() >= path.len() {
        return None;
    }
    path[..w.len()].copy_from_slice(&w);
    let mut out = [HICON::default(); 1];
    // SAFETY: the path ends with a zero; the icon is kept until the program ends.
    unsafe { PrivateExtractIconsW(&path, n, 48, 48, Some(&mut out), None, 0) };
    (!out[0].is_invalid()).then_some(out[0])
}

/// `"C:\x\app.exe",-3` in its parts. A path may contain a comma.
fn split_icon(s: &str) -> (String, i32) {
    let s = s.trim();
    let (file, n) = match s.rsplit_once(',') {
        Some((f, n)) if n.trim().parse::<i32>().is_ok() => (f, n.trim().parse().unwrap_or(0)),
        _ => (s, 0),
    };
    (file.trim().trim_matches('"').to_string(), n)
}

fn text(k: HKEY, name: &str) -> String {
    let n = to_wide_z(name);
    let mut b = [0u16; 1024];
    let mut size = std::mem::size_of_val(&b) as u32;
    // SAFETY: the buffer and its size belong together.
    let r = unsafe { RegGetValueW(k, None, pcw(&n), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut size)) };
    if r.is_err() {
        return String::new();
    }
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)]).trim().to_string()
}

fn number(k: HKEY, name: &str) -> u32 {
    let n = to_wide_z(name);
    let (mut v, mut size) = (0u32, 4u32);
    // SAFETY: a local number of the given size.
    unsafe {
        let _ = RegGetValueW(k, None, pcw(&n), RRF_RT_REG_DWORD, None, Some((&raw mut v).cast()), Some(&mut size));
    }
    v
}

fn programs() -> Vec<App> {
    let base = to_wide_z(r"Software\Microsoft\Windows\CurrentVersion\Uninstall");
    let mut out: Vec<App> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (root, view) in [(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY), (HKEY_CURRENT_USER, REG_SAM_FLAGS(0))] {
        let mut k = HKEY::default();
        // SAFETY: keys are closed again, names are local buffers.
        unsafe {
            if RegOpenKeyExW(root, pcw(&base), None, KEY_READ | view, &mut k).is_err() {
                continue;
            }
            for i in 0.. {
                let mut name = [0u16; 256];
                let mut n = name.len() as u32;
                if RegEnumKeyExW(k, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, None, None, None).is_err() {
                    break;
                }
                let mut s = HKEY::default();
                if RegOpenKeyExW(k, PCWSTR(name.as_ptr()), None, KEY_READ | view, &mut s).is_err() {
                    continue;
                }
                let title = text(s, "DisplayName");
                let cmd = text(s, "UninstallString");
                // Parts of a program and updates have no line of their own in Windows either.
                let part = number(s, "SystemComponent") == 1 || !text(s, "ParentKeyName").is_empty() || !text(s, "ReleaseType").is_empty();
                if !title.is_empty() && !cmd.is_empty() && !part && seen.insert((title.to_lowercase(), text(s, "DisplayVersion"))) {
                    out.push(App {
                        name: title,
                        maker: text(s, "Publisher"),
                        version: text(s, "DisplayVersion"),
                        size: number(s, "EstimatedSize"),
                        date: text(s, "InstallDate"),
                        how: How::Command(cmd),
                        icon: text(s, "DisplayIcon"),
                    });
                }
                let _ = RegCloseKey(s);
            }
            let _ = RegCloseKey(k);
        }
    }
    out
}

fn packages() -> Vec<App> {
    use windows::ApplicationModel::PackageSignatureKind;
    use windows::Management::Deployment::PackageManager;
    let mut out = Vec::new();
    // An empty name is the user who is signed in; nobody else's apps are read.
    let Ok(all) = PackageManager::new().and_then(|m| m.FindPackagesByUserSecurityId(&HSTRING::new())) else { return out };
    for p in all {
        let skip = p.IsFramework().unwrap_or(true) || p.IsResourcePackage().unwrap_or(false) || p.SignatureKind().is_ok_and(|k| k == PackageSignatureKind::System);
        if skip {
            continue;
        }
        // Without an entry in Start it is a part of something.
        let Some(entry) = p.GetAppListEntriesAsync().and_then(|a| a.get()).ok().and_then(|l| l.GetAt(0).ok()) else { continue };
        let (Ok(id), Ok(name)) = (p.Id(), p.DisplayName()) else { continue };
        let v = id.Version().map(|v| format!("{}.{}.{}", v.Major, v.Minor, v.Build)).unwrap_or_default();
        out.push(App {
            name: name.to_string(),
            maker: p.PublisherDisplayName().map(|s| s.to_string()).unwrap_or_default(),
            version: v,
            size: 0,
            date: String::new(),
            how: How::Package(id.FullName().map(|s| s.to_string()).unwrap_or_default()),
            icon: entry.AppUserModelId().map(|s| format!("app:{s}")).unwrap_or_default(),
        });
    }
    out
}

/// An uninstall command in program and words. For Windows Installer, `/I` would open "repair or change" first.
fn command(s: &str) -> (String, String) {
    let s = s.trim();
    let (file, rest) = match s.strip_prefix('"').and_then(|r| r.split_once('"')) {
        Some((f, r)) => (f.to_string(), r.trim().to_string()),
        None => match s.to_ascii_lowercase().find(".exe") {
            Some(i) => (s[..i + 4].to_string(), s[i + 4..].trim().to_string()),
            None => s.split_once(' ').map_or((s.to_string(), String::new()), |(a, b)| (a.to_string(), b.trim().to_string())),
        },
    };
    let msi = file.to_ascii_lowercase().ends_with("msiexec.exe") || file.eq_ignore_ascii_case("msiexec");
    let rest = if msi && rest.get(..2).is_some_and(|o| o.eq_ignore_ascii_case("/i")) { format!("/X{}", &rest[2..]) } else { rest };
    (file, rest)
}

/// Remove it, beside the window. `done` gets the words for the user. The question was asked before.
pub fn remove(a: App, done: impl FnOnce(String) + Send + 'static) {
    let _ = std::thread::Builder::new().name("uninstall".into()).spawn(move || {
        let r = match &a.how {
            How::Command(c) => run(c),
            How::Package(p) => {
                use windows::Management::Deployment::PackageManager;
                PackageManager::new().and_then(|m| m.RemovePackageAsync(&HSTRING::from(p.as_str()))).and_then(|o| o.get()).map(|_| ()).map_err(|e| e.message())
            }
        };
        look();
        done(match r {
            Ok(()) => format!("The uninstaller of {} has finished", a.name),
            Err(e) => format!("{} could not be removed: {e}", a.name),
        });
    });
}

fn run(cmd: &str) -> Result<(), String> {
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED};
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    let (file, args) = command(cmd);
    let dir_str = std::path::Path::new(&file)
        .parent()
        .filter(|p| p.is_dir())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (f, a, d) = (to_wide_z(&file), to_wide_z(&args), to_wide_z(&dir_str));
    let mut s = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpFile: pcw(&f),
        lpParameters: pcw(&a),
        lpDirectory: if dir_str.is_empty() { PCWSTR::null() } else { pcw(&d) },
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: the texts live for the call; the handle is closed. Windows asks for an administrator when the uninstaller
    // needs one, and only then. Real exit codes are checked so cancellations/failures are never reported as success.
    unsafe {
        if let Err(e) = ShellExecuteExW(&mut s) {
            if GetLastError() == ERROR_CANCELLED {
                return Err("Cancelled: administrator permission was not given".into());
            }
            return Err(e.message());
        }
        if !s.hProcess.is_invalid() {
            WaitForSingleObject(s.hProcess, INFINITE);
            let mut code = 0u32;
            let got = GetExitCodeProcess(s.hProcess, &mut code).is_ok();
            let _ = CloseHandle(s.hProcess);
            if got && !matches!(code, 0 | 3010) {
                if matches!(code, 1223 | 1602) {
                    return Err("Cancelled".into());
                }
                return Err(format!("The uninstaller reported error {code}"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_and_icons_are_taken_apart() {
        let c = |s: &str| command(s);
        assert_eq!(c(r#""C:\Program Files\A b\unins.exe" /S"#), (r"C:\Program Files\A b\unins.exe".into(), "/S".into()));
        assert_eq!(c(r"C:\Program Files\A b\Uninstall.exe --all"), (r"C:\Program Files\A b\Uninstall.exe".into(), "--all".into()));
        assert_eq!(c("MsiExec.exe /I{1234-5}"), ("MsiExec.exe".into(), "/X{1234-5}".into()));
        assert_eq!(c("MsiExec.exe /X{1234-5}"), ("MsiExec.exe".into(), "/X{1234-5}".into()));
        assert_eq!(split_icon(r#""C:\a, b\x.exe",-3"#), (r"C:\a, b\x.exe".into(), -3));
        assert_eq!(split_icon(r"C:\a, b\x.ico"), (r"C:\a, b\x.ico".into(), 0));
    }

    #[test]
    fn names_match_and_the_order_is_right() {
        assert_eq!(plain("7-Zip 24.08 (x64)"), "7-zip");
        assert_eq!(plain("Mozilla Firefox (x64 en-US)"), "mozilla firefox");
        let a = |n: &str, size, date: &str| App { name: n.into(), maker: String::new(), version: "1".into(), size, date: date.into(), how: How::Command("x".into()), icon: String::new() };
        let v = vec![a("b", 5, "20250101"), a("A", 9, "20240101"), a("c", 0, "")];
        let n = |o| sorted(v.clone(), o).iter().map(|a| a.name.clone()).collect::<String>();
        assert_eq!((n(Order::Name), n(Order::Size), n(Order::Newest)), ("Abc".into(), "Abc".into(), "bAc".into()));
        assert_eq!(v[1].about(), "1 \u{B7} 9 KB");
    }

    #[test]
    fn this_pc_has_programs() {
        assert!(!programs().is_empty());
    }
}
