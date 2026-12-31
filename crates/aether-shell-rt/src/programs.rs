//! The programs in the taskbar: apps.txt, and matching windows to them.

use std::io::Write;
use windows::Win32::Storage::FileSystem::{GetFileAttributesW, INVALID_FILE_ATTRIBUTES};
use windows::Win32::System::Com::IBindCtx;
use windows::Win32::UI::Shell::{IShellItem, IShellItem2, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};
use crate::bar::MAXAPPS;
use crate::icons::{
    Icon, icon_free, icon_from_exe_file, icon_from_parsing_name, icon_from_shell_item, src_px, window_icon_src,
};
use crate::paths::{
    MAX_PATH, co_free, copy_wide, expand_env, file_description, lower, path_extension, path_find_file_name,
    path_remove_extension, shell_link_target, windows_directory,
};
use crate::prelude::*;
use crate::session::{APPS_TXT, DIR};
use crate::window_identity::WinInfo;

/// One program in Start and on the taskbar. `pin`: -1 not pinned, 0 left, 1 right. `spin`: its place among Start's
/// pinned programs (0 = none).
#[derive(Default)]
pub struct App {
    /// AUMID; empty when there is none.
    pub aumid: String,
    /// The exe's path in lower case.
    pub exe: String,
    /// The command that starts it.
    pub launch: String,
    /// The icon's name in the file; empty = the window's icon.
    pub icon_name: String,
    /// The name shown.
    pub name: String,
    pub icon: Icon,
    pub pin: i32,
    pub spin: i32,
    /// The program's windows, at most `MAXW`.
    pub wins: Vec<HWND>,
    pub fg: bool,
    pub flash: bool,
}

/// At most `MAXAPPS` (state.rs) entries.
pub static APPS: SyncCell<RefCell<Vec<App>>> = SyncCell::new(RefCell::new(Vec::new()));
/// Notepad's icon for "Create new note".
pub static NOTE_ICON: SyncCell<RefCell<Icon>> = SyncCell::new(RefCell::new(Icon::new()));

/// What identifies an entry of apps.txt: the AUMID when there is one, otherwise `launch`.
impl crate::start_lists::AppLike for App {
    fn spin(&self) -> i32 {
        self.spin
    }
    fn pin(&self) -> i32 {
        self.pin
    }
}

pub fn app_identity(a: &App) -> &str {
    if a.aumid.is_empty() { &a.launch } else { &a.aumid }
}

/// fills `name` and `exe` (from the target's PKEY), then the icon from the `IShellItem`.
pub(super) fn app_from_shell_item(si: &IShellItem, a: &mut App) {
    if a.name.is_empty() {
        if let Ok(p) = unsafe { si.GetDisplayName(SIGDN_NORMALDISPLAY) } {
            let shown = unsafe { from_pcwstr(p.0) };
            a.name = copy_wide(&shown, 128);
            co_free(p.0);
        }
    }
    if a.exe.is_empty() {
        if let Ok(si2) = si.cast::<IShellItem2>() {
            if let Ok(p) = unsafe { si2.GetString(&PK_TARGET) } {
                let target = unsafe { from_pcwstr(p.0) };
                let b = target.as_bytes();
                // A path that starts with a drive letter ("C:\").
                if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' {
                    a.exe = copy_wide(&target, MAX_PATH);
                }
                co_free(p.0);
            }
        }
    }
    let own = [&a.aumid, &a.exe].into_iter().filter(|n| !n.is_empty()).find_map(|n| crate::hooks::pack_icon(n, src_px()));
    a.icon.src = own.or_else(|| icon_from_shell_item(si, src_px()).map(|s| crate::hooks::pack_frame_fallback(s, src_px())));
}

/// turns one line of apps.txt into an `App` with pin = -1. None on failure.
pub fn resolve_entry(entry: &str) -> Option<App> {
    let mut a = App { pin: -1, ..App::default() };
    let is_path = entry.contains('\\') || entry.contains('/');
    if !is_path {
        a.aumid = copy_wide(entry, 256);
        a.launch = copy_wide(&format!("shell:AppsFolder\\{}", entry), 600);
        a.icon_name = copy_wide(&a.launch, 600);
        let wl = to_wide_z(&a.launch);
        let si: IShellItem = unsafe { SHCreateItemFromParsingName(pcw(&wl), None::<&IBindCtx>) }.ok()?;
        app_from_shell_item(&si, &mut a);
        if entry.eq_ignore_ascii_case("Microsoft.Windows.Explorer") {
            // A pinned Explorer opens aetherfiles.exe when AetherRS replaces Windows. `icon_name` keeps Explorer's
            // parsing name, so that reload_icons() can bring it back in side-by-side mode.
            let wf = format!("{}\\aetherfiles.exe", DIR.borrow());
            let wwf = to_wide_z(&wf);
            // SAFETY: wwf ends with a NUL and lives during the call.
            if aether_shell_core::programs::apps::files_replace_mode()
                && unsafe { GetFileAttributesW(pcw(&wwf)) } != INVALID_FILE_ATTRIBUTES
            {
                a.launch = copy_wide(&wf, 600);
                a.exe = copy_wide(&wf, MAX_PATH);
                a.name = copy_wide("File Explorer", 128);
            } else if a.exe.is_empty() {
                a.exe = copy_wide(&format!("{}\\explorer.exe", windows_directory()), MAX_PATH);
            }
        }
        if let Some(repl) = aether_shell_core::programs::apps::icon_exe_for_entry(&a.launch, &a.exe, Some(&a.name)) {
            if let Some(src) = icon_from_exe_file(&repl.to_string_lossy(), src_px()) {
                a.icon.src = Some(src);
            }
            // A packaged program has no path. Ours opens instead of it, so its windows belong to this icon.
            if a.exe.is_empty() {
                a.exe = repl.to_string_lossy().into_owned();
            }
        }
        a.exe = lower(&a.exe);
        return Some(a);
    }
    let path = expand_env(entry)?;
    let wp = to_wide_z(&path);
    if unsafe { GetFileAttributesW(pcw(&wp)) } == INVALID_FILE_ATTRIBUTES {
        return None;
    }
    a.launch = copy_wide(&path, 600);
    a.icon_name = copy_wide(&path, 600);
    if path_extension(&path).eq_ignore_ascii_case(".lnk") {
        if let Some(target) = shell_link_target(&path) {
            a.exe = copy_wide(&target, MAX_PATH);
        }
        a.name = path_remove_extension(&copy_wide(path_find_file_name(&path), 128));
    } else {
        a.exe = copy_wide(&path, MAX_PATH);
        a.name = match file_description(&path, 128) {
            Some(d) => d,
            None => path_remove_extension(&copy_wide(path_find_file_name(&path), 128)),
        };
    }
    a.icon.src = icon_from_parsing_name(&path, src_px());
    a.exe = lower(&a.exe);
    // A pin that is a path to explorer.exe (or a shortcut to it) is treated like Explorer's AUMID while AetherRS
    // replaces it.
    let explorer = lower(&format!("{}\\explorer.exe", windows_directory()));
    if a.exe == explorer && aether_shell_core::programs::apps::files_replace_mode() {
        let wf = format!("{}\\aetherfiles.exe", DIR.borrow());
        let wwf = to_wide_z(&wf);
        // SAFETY: wwf ends with a NUL and lives during the call.
        if unsafe { GetFileAttributesW(pcw(&wwf)) } != INVALID_FILE_ATTRIBUTES {
            a.aumid = copy_wide("Microsoft.Windows.Explorer", 256);
            a.launch = copy_wide(&wf, 600);
            a.exe = lower(&wf);
            a.name = copy_wide("File Explorer", 128);
        }
    }
    if let Some(repl) = aether_shell_core::programs::apps::icon_exe_for_entry(&a.launch, &a.exe, Some(&a.name)) {
        if let Some(src) = icon_from_exe_file(&repl.to_string_lossy(), src_px()) {
            a.icon.src = Some(src);
        }
    }
    Some(a)
}

/// The first text of apps.txt. All ASCII, so its bytes are valid UTF-8 without a BOM.
pub(super) const DEFAULT_APPS: &str = concat!(
    "# AetherRS - apps pinned to the taskbar.\r\n",
    "# One entry per line: an app id (see Get-StartApps), a path to an .exe, or a path to a .lnk.\r\n",
    "# [left] = left of Start, [right] = right of Start. Save, then restart AetherRS.\r\n",
    "[left]\r\nMSEdge\r\nMicrosoft.Office.POWERPNT.EXE.15\r\nMicrosoft.Office.EXCEL.EXE.15\r\nMSTeams_8wekyb3d8bbwe!MSTeams\r\n",
    "[right]\r\nwindows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel\r\nMicrosoft.Windows.Explorer\r\n",
    "Microsoft.Windows.Photos_8wekyb3d8bbwe!App\r\nMicrosoft.WindowsCalculator_8wekyb3d8bbwe!App\r\n",
);

/// The two header lines written by save_apps, the same as in DEFAULT_APPS.
pub(super) const APPS_HEADER: &str = concat!(
    "# AetherRS - apps pinned to the taskbar.\r\n",
    "# One entry per line: an app id (see Get-StartApps), a path to an .exe, or a path to a .lnk.\r\n",
);

/// None at 1 MiB or more, or when it can't be opened or read. A BOM of FF FE means UTF-16LE; otherwise a UTF-8 BOM is
/// skipped and the text is decoded as UTF-8 (broken bytes become U+FFFD). A NUL inside the text isn't cut here but
/// per line in `load_apps`.
pub(super) fn read_text_file(path: &str) -> Option<String> {
    use std::io::Read;
    use std::os::windows::fs::OpenOptionsExt;
    // share_mode = FILE_SHARE_READ
    let mut f = std::fs::OpenOptions::new().read(true).share_mode(1).open(path).ok()?;
    let size = f.metadata().ok()?.len();
    if size >= (1u64 << 20) {
        return None;
    }
    let mut b: Vec<u8> = Vec::with_capacity(size as usize);
    f.read_to_end(&mut b).ok()?;
    if b.len() >= 2 && b[0] == 0xFF && b[1] == 0xFE {
        let units: Vec<u16> = b[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return Some(String::from_utf16_lossy(&units));
    }
    let skip = if b.len() >= 3 && b[0] == 0xEF && b[1] == 0xBB && b[2] == 0xBF { 3 } else { 0 };
    Some(String::from_utf8_lossy(&b[skip..]).into_owned())
}

/// writes text as UTF-8 without a NUL, replacing the file.
pub(super) fn write_utf8_file(path: &str, text: &str) {
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;
    // share_mode(0) = not shared
    match std::fs::OpenOptions::new().write(true).create(true).truncate(true).share_mode(0).open(path) {
        Ok(mut f) => {
            if let Err(e) = f.write_all(text.as_bytes()) {
                crate::log::log(&format!("write_utf8_file: write failed: {e}"));
            }
        }
        Err(e) => crate::log::log(&format!("write_utf8_file: open failed: {e}")),
    }
}

/// Finds an app in `list`. With an AUMID: the AUMID has to be the same (case ignored). Without one: the entry has no
/// AUMID either, and exe and launch are identical.
pub(super) fn find_app_by_identity(s: &App, list: &[App]) -> Option<usize> {
    list.iter().position(|g| {
        if !s.aumid.is_empty() {
            g.aumid.eq_ignore_ascii_case(&s.aumid)
        } else {
            g.aumid.is_empty() && g.exe == s.exe && g.launch == s.launch
        }
    })
}

/// Makes apps.txt from DEFAULT_APPS when it is missing, then loads `APPS`. An empty `APPS_TXT` is refused (it is set
/// in `w_win_main`). The list is built first and then replaced at once.
pub fn load_apps() {
    let path: String = APPS_TXT.borrow().clone();
    if path.is_empty() {
        crate::log::log("load_apps: APPS_TXT is empty, apps.txt not loaded");
        return;
    }
    let wp = to_wide_z(&path);
    if unsafe { GetFileAttributesW(pcw(&wp)) } == INVALID_FILE_ATTRIBUTES {
        // only creates the file when it doesn't exist; a failure is ignored
        if let Ok(mut f) = std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            if let Err(e) = f.write_all(DEFAULT_APPS.as_bytes()) {
                crate::log::log(&format!("load_apps: writing the first apps.txt failed: {e}"));
            }
        }
    }
    let text = match read_text_file(&path) {
        Some(t) => t,
        None => return,
    };
    let mut list: Vec<App> = Vec::new(); // the list starts empty
    let mut group: i32 = 1; // the first group is 1 (right)
    let mut nstart: i32 = 0;
    let mut pos: usize = 0;
    loop {
        let rest = &text[pos..];
        if rest.is_empty() || rest.starts_with('\0') {
            break;
        }
        // A NUL before the next '\n' means that this is the last line.
        let (seg, next) = match rest.find(|c: char| c == '\n' || c == '\0') {
            Some(i) if rest.as_bytes()[i] == b'\n' => (&rest[..i], Some(pos + i + 1)),
            Some(i) => (&rest[..i], None),
            None => (rest, None),
        };
        // spaces/tabs at the start, then spaces/tabs/CR at the end
        let s = seg.trim_start_matches([' ', '\t']).trim_end_matches([' ', '\t', '\r']);
        let gone = aether_shell_core::programs::apps::RETIRED.iter().any(|r| s.to_ascii_lowercase().contains(r));
        if !s.is_empty() && !s.starts_with('#') && !gone {
            if s.eq_ignore_ascii_case("[left]") {
                group = 0;
            } else if s.eq_ignore_ascii_case("[right]") {
                group = 1;
            } else if s.eq_ignore_ascii_case("[start]") {
                group = 2;
            } else if list.len() < MAXAPPS as usize {
                if let Some(mut a) = resolve_entry(s) {
                    let dup = find_app_by_identity(&a, &list);
                    if group == 2 {
                        match dup {
                            Some(d) => {
                                if list[d].spin == 0 {
                                    nstart += 1;
                                    list[d].spin = nstart;
                                }
                                icon_free(&mut a.icon);
                            }
                            None => {
                                nstart += 1;
                                a.spin = nstart;
                                list.push(a);
                            }
                        }
                    } else {
                        match dup {
                            Some(d) if list[d].pin < 0 => {
                                list[d].pin = group;
                                icon_free(&mut a.icon);
                            }
                            _ => {
                                a.pin = group;
                                list.push(a);
                            }
                        }
                    }
                }
            }
        }
        pos = match next {
            Some(p) => p,
            None => break,
        };
    }
    *APPS.borrow_mut() = list;
}

/// Writes `APPS` to apps.txt, at most 23000 UTF-16 units.
pub fn save_apps() {
    let path: String = APPS_TXT.borrow().clone();
    if path.is_empty() {
        crate::log::log("save_apps: APPS_TXT is empty, apps.txt not written");
        return;
    }
    let list = APPS.borrow();
    let mut buf = String::from(APPS_HEADER);
    let mut n: usize = APPS_HEADER.encode_utf16().count();
    for g in 0..2 {
        let head = if g == 1 { "[right]\r\n" } else { "[left]\r\n" };
        buf.push_str(head);
        n += head.encode_utf16().count();
        for a in list.iter() {
            if n >= 23000 {
                break;
            }
            if a.pin == g {
                let line = format!("{}\r\n", app_identity(a));
                n += line.encode_utf16().count();
                buf.push_str(&line);
            }
        }
    }
    // ns = the highest spin; the [start] entries are written in the order 1..=ns
    let ns: i32 = list.iter().map(|a| a.spin).fold(0, i32::max);
    if ns > 0 {
        let head = "[start]\r\n";
        buf.push_str(head);
        n += head.encode_utf16().count();
        for k in 1..=ns {
            if n >= 23000 {
                break;
            }
            if let Some(a) = list.iter().find(|a| a.spin == k) {
                let line = format!("{}\r\n", app_identity(a));
                n += line.encode_utf16().count();
                buf.push_str(&line);
            }
        }
    }
    write_utf8_file(&path, &buf);
}

/// The app in `APPS` that window `w` belongs to, or `None`. Order: the same AUMID, an AUMID that starts with "X."
/// (e.g. "MSEdge" and "MSEdge.Profile"), then the exe name.
pub fn match_app(w: &WinInfo) -> Option<usize> {
    let apps = APPS.borrow();
    if !w.aumid.is_empty() {
        if let Some(i) = apps
            .iter()
            .position(|a| !a.aumid.is_empty() && a.aumid.eq_ignore_ascii_case(&w.aumid))
        {
            return Some(i);
        }
        if let Some(i) = apps.iter().position(|a| {
            let n = a.aumid.len();
            n > 0
                && w.aumid.get(..n).is_some_and(|p| p.eq_ignore_ascii_case(&a.aumid))
                && w.aumid.as_bytes().get(n) == Some(&b'.')
        }) {
            return Some(i);
        }
    }
    if !w.exe.is_empty() {
        if let Some(i) = apps.iter().position(|a| {
            !a.exe.is_empty() && a.exe == w.exe && (w.aumid.is_empty() || a.aumid.is_empty())
        }) {
            return Some(i);
        }
    }
    None
}

/// Programs that ran in this session, by (AUMID, exe, icon size): their name, launch target and icon.
pub static KNOWN_APPS: SyncCell<RefCell<Vec<((String, String, i32), App)>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Adds an app for window `h` from its identity `w`. Gives the new index, or `None` when `APPS` is full.
pub fn add_running_app(w: &WinInfo, h: HWND) -> Option<usize> {
    if APPS.borrow().len() >= MAXAPPS as usize {
        return None;
    }
    // The entry is built first: APPS is not borrowed while Win32/COM is called.
    let mut a = App {
        pin: -1,
        ..App::default()
    };
    a.aumid = copy_wide(&w.aumid, 256);
    a.exe = copy_wide(&w.exe, MAX_PATH);
    // Seen before in this session: name and icon without touching the disk.
    let key = (a.aumid.clone(), a.exe.clone(), src_px());
    let known = KNOWN_APPS.borrow().iter().find(|k| k.0 == key).map(|(_, k)| (k.name.clone(), k.launch.clone(), k.icon_name.clone(), k.icon.src.clone()));
    if let Some((name, launch, icon_name, src)) = known {
        (a.name, a.launch, a.icon_name, a.icon.src) = (name, launch, icon_name, src);
        let mut apps = APPS.borrow_mut();
        apps.push(a);
        return Some(apps.len() - 1);
    }
    if !a.aumid.is_empty() {
        let pn = copy_wide(&format!("shell:AppsFolder\\{}", a.aumid), 600);
        let item: Option<IShellItem> =
            unsafe { SHCreateItemFromParsingName(pcw(&to_wide_z(&pn)), None::<&IBindCtx>) }.ok();
        if let Some(si) = item {
            app_from_shell_item(&si, &mut a);
            if a.icon.src.is_some() {
                a.launch = pn.clone();
                a.icon_name = pn;
            }
        }
    }
    let afh = a.exe.contains("applicationframehost.exe");
    if a.icon.src.is_none() && !a.exe.is_empty() && !afh {
        a.icon.src = icon_from_exe_file(&a.exe, src_px());
        if a.icon.src.is_some() {
            a.icon_name = a.exe.clone();
        }
    }
    if a.name.is_empty() && !a.exe.is_empty() && !afh {
        match file_description(&a.exe, 128) {
            Some(d) => a.name = d,
            None => {
                let base = copy_wide(path_find_file_name(&a.exe), 128);
                a.name = path_remove_extension(&base);
            }
        }
    }
    if a.icon.src.is_none() {
        a.icon.src = window_icon_src(h, src_px());
    }
    if a.icon.src.is_none() && !a.exe.is_empty() && !afh {
        a.icon.src = icon_from_parsing_name(&a.exe, src_px());
        if a.icon.src.is_some() {
            a.icon_name = a.exe.clone();
        }
    }
    if a.name.is_empty() {
        let mut buf = [0u16; 128];
        // SAFETY: buf lives during the call; GetWindowTextW writes at most 128 units.
        unsafe { GetWindowTextW(h, &mut buf) };
        a.name = from_wide(&buf);
    }
    if a.launch.is_empty() && !afh {
        a.launch = copy_wide(&a.exe, 600);
    }
    // Only icons that belong to the program itself; a window's own icon can differ next time.
    if !a.icon_name.is_empty() && a.icon.src.is_some() {
        let copy = App {
            name: a.name.clone(),
            launch: a.launch.clone(),
            icon_name: a.icon_name.clone(),
            icon: Icon { src: a.icon.src.clone(), ..Icon::new() },
            ..App::default()
        };
        let mut k = KNOWN_APPS.borrow_mut();
        if k.len() >= 48 {
            k.remove(0);
        }
        k.push((key, copy));
    }
    let mut apps = APPS.borrow_mut();
    if apps.len() >= MAXAPPS as usize {
        return None;
    }
    apps.push(a);
    Some(apps.len() - 1)
}

/// Loads the icons of the apps with an `icon_name` again, and refreshes running window icons without clearing
/// existing icons before replacements arrive (dispatched via `hooks::reload_icons()` in full shell).
pub fn reload_icons() {
    crate::hooks::reload_icons();
}

pub const PK_TARGET: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25),
    pid: 2,
};
