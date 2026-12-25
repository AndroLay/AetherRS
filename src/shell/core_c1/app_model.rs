// ---------------------------------------------------------------- the list of programs

/// loaded at run time; filled in by init.
pub type PfnGetAppUserModelId = unsafe extern "system" fn(HANDLE, *mut u32, PWSTR) -> i32;
pub static PFN_GET_APP_USER_MODEL_ID: SyncCell<Cell<Option<PfnGetAppUserModelId>>> =
    SyncCell::new(Cell::new(None));

/// lower case, one character for one character.
pub fn lower(s: &str) -> String {
    s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect()
}

/// copies at most `cch - 1` UTF-16 units (keeps room for the NUL).
pub fn copy_wide(s: &str, cch: usize) -> String {
    let units: Vec<u16> = s.encode_utf16().take(cch.saturating_sub(1)).collect();
    String::from_utf16_lossy(&units)
}

/// FileDescription from the exe's version resource, or None.
pub fn file_description(exe: &str, cch: usize) -> Option<String> {
    let path = to_wide_z(exe);
    let sz = unsafe { GetFileVersionInfoSizeW(pcw(&path), None) };
    if sz == 0 {
        return None;
    }
    // A Vec<u32> gives the 4-byte alignment that version data needs.
    let mut buf = vec![0u32; (sz as usize + 3) / 4];
    unsafe { GetFileVersionInfoW(pcw(&path), None, sz, buf.as_mut_ptr() as *mut c_void) }.ok()?;
    let block = buf.as_ptr() as *const c_void;
    // Translation: the first pair (lang, cp) of 16 bits each.
    let mut tr: *mut c_void = std::ptr::null_mut();
    let mut cb: u32 = 0;
    let tq = to_wide_z("\\VarFileInfo\\Translation");
    let ok_tr = unsafe { VerQueryValueW(block, pcw(&tq), &mut tr, &mut cb) }.as_bool();
    if !ok_tr || cb < 4 || tr.is_null() {
        return None;
    }
    let (lang, cp) = unsafe {
        let p = tr as *const u16;
        (*p, *p.add(1))
    };
    let q = to_wide_z(&format!("\\StringFileInfo\\{:04x}{:04x}\\FileDescription", lang, cp));
    let mut v: *mut c_void = std::ptr::null_mut();
    let mut vl: u32 = 0;
    let ok_v = unsafe { VerQueryValueW(block, pcw(&q), &mut v, &mut vl) }.as_bool();
    if !ok_v || vl <= 1 || v.is_null() {
        return None;
    }
    let units = unsafe { std::slice::from_raw_parts(v as *const u16, vl as usize) };
    let n = units.iter().position(|&c| c == 0).unwrap_or(units.len());
    Some(copy_wide(&String::from_utf16_lossy(&units[..n]), cch))
}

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

/// The icon size (px, scaled for DPI): small, dock (32), or normal.
pub fn icon_size() -> i32 {
    let base = if SMALL.get() {
        ICON_PX_SM
    } else if matches!(MODE.get(), MODE_DOCK | super::state::MODE_SPLIT) {
        32
    } else if MODE.get() == super::state::MODE_SEGMENTED {
        28
    } else {
        ICON_PX
    };
    s(base as f32 * super::state::BAR_SIZE.get() as f32 / 100.0)
}

/// Margin of a tile (scaled for DPI).
pub fn tile_margin() -> i32 {
    s(3.0)
}

/// The size of the WIC source = ceil(IconSize() * 1.28).
pub fn src_px() -> i32 {
    (icon_size() as f32 * 1.28).ceil() as i32
}

// ---------------------------------------------------------------- apps.txt

/// MAX_PATH as usize: 260 characters with the NUL.
const MAX_PATH: usize = 260;

/// frees shell memory. A null pointer is ignored.
fn co_free(p: *mut u16) {
    if !p.is_null() {
        unsafe { CoTaskMemFree(Some(p as *const c_void)) };
    }
}

/// Empty when it fails or doesn't fit in `MAX_PATH`.
fn windows_directory() -> String {
    let mut buf = [0u16; MAX_PATH];
    let n = unsafe { GetWindowsDirectoryW(Some(&mut buf[..])) } as usize;
    if n == 0 || n >= MAX_PATH {
        return String::new();
    }
    from_wide(&buf[..n])
}

/// None when the result is 0 or longer than `MAX_PATH`.
fn expand_env(entry: &str) -> Option<String> {
    let source = to_wide_z(entry);
    let mut buf = [0u16; MAX_PATH];
    let n = unsafe { windows::Win32::System::Environment::ExpandEnvironmentStringsW(crate::wide::pcw(&source), Some(&mut buf[..])) } as usize;
    if n == 0 || n > MAX_PATH {
        return None;
    }
    Some(from_wide(&buf[..]))
}

/// The target of a `.lnk`, through `IShellLinkW` + `IPersistFile`. None when a step fails.
pub(crate) fn shell_link_target(path: &str) -> Option<String> {
    let wp = to_wide_z(path);
    let sl: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None::<&IUnknown>, CLSCTX_INPROC_SERVER) }.ok()?;
    let pf: IPersistFile = sl.cast::<IPersistFile>().ok()?;
    unsafe { pf.Load(pcw(&wp), STGM_READ) }.ok()?;
    let mut t = [0u16; MAX_PATH];
    unsafe { sl.GetPath(&mut t[..], std::ptr::null_mut(), 0) }.ok()?;
    Some(from_wide(&t[..]))
}

/// the part after the last `\`, `/`, or `:`.
fn path_find_file_name(p: &str) -> &str {
    match p.rfind(|c: char| c == '\\' || c == '/' || c == ':') {
        Some(i) => &p[i + 1..],
        None => p,
    }
}

/// the last dot after the last separator, dot included. "" when there is none.
fn path_extension(p: &str) -> &str {
    let mut titik: Option<usize> = None;
    for (i, c) in p.char_indices() {
        match c {
            '\\' | '/' | ':' => titik = None,
            '.' => titik = Some(i),
            _ => {}
        }
    }
    match titik {
        Some(i) => &p[i..],
        None => "",
    }
}

/// drops the extension (with its dot).
fn path_remove_extension(name: &str) -> String {
    let ext = path_extension(name);
    name[..name.len() - ext.len()].to_string()
}

/// What identifies an entry of apps.txt: the AUMID when there is one, otherwise `launch`.
pub(crate) fn app_identity(a: &App) -> &str {
    if a.aumid.is_empty() { &a.launch } else { &a.aumid }
}

/// fills `name` and `exe` (from the target's PKEY), then the icon from the `IShellItem`.
fn app_from_shell_item(si: &IShellItem, a: &mut App) {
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
    let own = [&a.aumid, &a.exe].into_iter().filter(|n| !n.is_empty()).find_map(|n| crate::shell::pack::icon(n, src_px()));
    a.icon.src = own.or_else(|| icon_from_shell_item(si, src_px()));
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
            if crate::apps::files_replace_mode()
                && unsafe { GetFileAttributesW(pcw(&wwf)) } != INVALID_FILE_ATTRIBUTES
            {
                a.launch = copy_wide(&wf, 600);
                a.exe = copy_wide(&wf, MAX_PATH);
                a.name = copy_wide("File Explorer", 128);
            } else if a.exe.is_empty() {
                a.exe = copy_wide(&format!("{}\\explorer.exe", windows_directory()), MAX_PATH);
            }
        }
        if let Some(repl) = crate::apps::icon_exe_for_entry(&a.launch, &a.exe, Some(&a.name)) {
            if let Some(src) = icon_from_exe_file(&repl.to_string_lossy(), src_px()) {
                a.icon.src = Some(src);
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
    if a.exe == explorer && crate::apps::files_replace_mode() {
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
    if let Some(repl) = crate::apps::icon_exe_for_entry(&a.launch, &a.exe, Some(&a.name)) {
        if let Some(src) = icon_from_exe_file(&repl.to_string_lossy(), src_px()) {
            a.icon.src = Some(src);
        }
    }
    Some(a)
}

// ---------------------------------------------------------------- apps.txt: default text, reading and writing

/// The first text of apps.txt. All ASCII, so its bytes are valid UTF-8 without a BOM.
const DEFAULT_APPS: &str = concat!(
    "# AetherRS - apps pinned to the taskbar.\r\n",
    "# One entry per line: an app id (see Get-StartApps), a path to an .exe, or a path to a .lnk.\r\n",
    "# [left] = left of Start, [right] = right of Start. Save, then restart AetherRS.\r\n",
    "[left]\r\nMSEdge\r\nMicrosoft.Office.POWERPNT.EXE.15\r\nMicrosoft.Office.EXCEL.EXE.15\r\nMSTeams_8wekyb3d8bbwe!MSTeams\r\n",
    "[right]\r\nwindows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel\r\nMicrosoft.Windows.Explorer\r\n",
    "Microsoft.Windows.Photos_8wekyb3d8bbwe!App\r\nMicrosoft.WindowsCalculator_8wekyb3d8bbwe!App\r\n",
);

/// The two header lines written by save_apps, the same as in DEFAULT_APPS.
const APPS_HEADER: &str = concat!(
    "# AetherRS - apps pinned to the taskbar.\r\n",
    "# One entry per line: an app id (see Get-StartApps), a path to an .exe, or a path to a .lnk.\r\n",
);

/// None at 1 MiB or more, or when it can't be opened or read. A BOM of FF FE means UTF-16LE; otherwise a UTF-8 BOM is
/// skipped and the text is decoded as UTF-8 (broken bytes become U+FFFD). A NUL inside the text isn't cut here but
/// per line in `load_apps`.
fn read_text_file(path: &str) -> Option<String> {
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
fn write_utf8_file(path: &str, text: &str) {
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
fn find_app_by_identity(s: &App, list: &[App]) -> Option<usize> {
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
        if !s.is_empty() && !s.starts_with('#') {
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

// ---------------------------------------------------------------- following windows

/// What identifies a window: AUMID and exe name (lower case), from `resolve_window`.
#[derive(Clone, Debug)]
pub struct WinInfo {
    pub h: HWND,
    pub aumid: String,
    pub exe: String,
    pub seen: bool,
    pub retry: bool,
}

/// Cache of window identities, at most `MAXWC` entries.
pub static WC: SyncCell<RefCell<Vec<WinInfo>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Windows of this process.
pub fn is_our_window(h: HWND) -> bool {
    let mut pid: u32 = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid as *mut u32)) };
    pid == unsafe { GetCurrentProcessId() }
}

/// Skins of Rainmeter lie on the desktop like widgets. One can be as large as the screen and even have the focus, and is
/// still no program in full screen.
pub fn is_desktop_skin(class: &str) -> bool {
    class == "RainmeterMeterWindow"
}

/// Windows that belong on the taskbar.
pub fn is_task_window(h: HWND) -> bool {
    if !unsafe { IsWindowVisible(h) }.as_bool() {
        return false;
    }
    let ex = unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32;
    if (ex & WS_EX_APPWINDOW.0) == 0 {
        if (ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0)) != 0 {
            return false;
        }
        if matches!(unsafe { GetWindow(h, GW_OWNER) }, Ok(o) if !o.0.is_null()) {
            return false;
        }
    }
    let mut cloaked: u32 = 0;
    // When DWM fails, `cloaked` stays 0.
    let _ = unsafe {
        DwmGetWindowAttribute(
            h,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            std::mem::size_of::<u32>() as u32,
        )
    };
    if cloaked != 0 {
        // A UWP frame (Calculator, Camera, Settings) that is suspended or minimized is cloaked by the app itself
        // (DWM_CLOAKED_APP = 1) and still belongs here. Cloaked by the shell (2, another virtual desktop), INHERITED
        // (4) and other combinations don't, and neither does any cloaked window that isn't UWP.
        const DWM_CLOAKED_APP: u32 = 1;
        let uwp_frame = window_class(h) == "ApplicationFrameWindow";
        if !(uwp_frame && cloaked == DWM_CLOAKED_APP) {
            return false;
        }
    }
    if unsafe { GetWindowTextLengthW(h) } == 0 {
        return false;
    }
    if is_our_window(h) || super::compat::button_hidden(h) {
        return false;
    }
    !matches!(
        window_class(h).as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "RainmeterMeterWindow"
    )
}

/// The window's class name (at most 63 characters).
pub fn window_class(h: HWND) -> String {
    let mut cls = [0u16; 64];
    unsafe { GetClassNameW(h, &mut cls) };
    from_wide(&cls)
}

/// The window's AUMID from its `IPropertyStore`. The crate's `PROPVARIANT` calls `PropVariantClear` when it is
/// dropped.
pub(crate) fn property_store_aumid(ps: &IPropertyStore) -> String {
    let Ok(pv) = (unsafe { ps.GetValue(&PK_AUMID) }) else {
        return String::new();
    };
    let s = pv.to_string();
    if s.is_empty() {
        String::new()
    } else {
        copy_wide(&s, 256)
    }
}

/// Fills in AUMID and exe of window `w`. `retry` = a UWP window that has no CoreWindow yet.
fn resolve_window(w: &mut WinInfo) {
    w.aumid.clear();
    w.exe.clear();
    w.retry = false;
    let mut aumid = String::new();
    if let Ok(ps) = unsafe { SHGetPropertyStoreForWindow::<IPropertyStore>(w.h) } {
        aumid = property_store_aumid(&ps);
    }
    let mut pid: u32 = 0;
    unsafe { GetWindowThreadProcessId(w.h, Some(&mut pid as *mut u32)) };
    if window_class(w.h) == "ApplicationFrameWindow" {
        // UWP: the real process owns the child window CoreWindow.
        let core = to_wide_z("Windows.UI.Core.CoreWindow");
        match unsafe { FindWindowExW(Some(w.h), None, pcw(&core), PCWSTR::null()) } {
            Ok(c) if !c.0.is_null() => {
                unsafe { GetWindowThreadProcessId(c, Some(&mut pid as *mut u32)) };
            }
            _ => w.retry = true,
        }
    }
    let mut exe = String::new();
    if let Ok(hproc) = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        let mut buf = [0u16; MAX_PATH];
        let mut n = MAX_PATH as u32;
        let ok = unsafe {
            QueryFullProcessImageNameW(hproc, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n)
        };
        if ok.is_ok() {
            exe = from_wide(&buf);
        }
        if aumid.is_empty() {
            if let Some(get_aumid) = PFN_GET_APP_USER_MODEL_ID.get() {
                let mut len: u32 = 256;
                let mut ab = [0u16; 256];
                if unsafe { get_aumid(hproc, &mut len, PWSTR(ab.as_mut_ptr())) } == 0 {
                    aumid = from_wide(&ab);
                }
            }
        }
        let _ = unsafe { CloseHandle(hproc) };
    }
    w.aumid = aumid;
    w.exe = lower(&exe);
    // A deploy renames a running aetherfiles to "aetherfiles-before-deploy-*.exe"; its windows still belong to the
    // File Explorer icon.
    let dir = lower(&DIR.borrow());
    if let Some(name) = w.exe.strip_prefix(&format!("{}\\", dir)) {
        if name.starts_with("aetherfiles") && name.ends_with(".exe") && name != "aetherfiles.exe" {
            w.exe = format!("{}\\aetherfiles.exe", dir);
        }
    }
    if !w.aumid.is_empty() {
        w.retry = false;
    }
}

/// The identity of window `h` from the cache `WC`; a new entry is made when needed. Gives a copy, so `WC` is not
/// borrowed while Win32 is called.
pub fn window_identity(h: HWND) -> Option<WinInfo> {
    let found = WC.borrow().iter().position(|w| w.h == h);
    if let Some(i) = found {
        let mut info = {
            let mut list = WC.borrow_mut();
            list[i].seen = true;
            list[i].clone()
        };
        if info.retry {
            resolve_window(&mut info);
            if let Some(slot) = WC.borrow_mut().get_mut(i) {
                *slot = info.clone();
            }
        }
        return Some(info);
    }
    if WC.borrow().len() >= MAXWC as usize {
        return None;
    }
    let mut info = WinInfo {
        h,
        aumid: String::new(),
        exe: String::new(),
        seen: true,
        retry: false,
    };
    resolve_window(&mut info);
    WC.borrow_mut().push(info.clone());
    Some(info)
}

// ---------------------------------------------------------------- matching & running programs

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
static KNOWN_APPS: SyncCell<RefCell<Vec<((String, String, i32), App)>>> = SyncCell::new(RefCell::new(Vec::new()));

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
        let hic = send_geticon(h, ICON_BIG)
            .or_else(|| class_hicon(h))
            .or_else(|| send_geticon(h, ICON_SMALL2));
        a.icon.src = hic.and_then(|hi| icon_from_hicon(hi, src_px()));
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

/// The window's icon through `WM_GETICON`, waiting at most 100 ms; `None` on failure or 0.
fn send_geticon(h: HWND, which: u32) -> Option<HICON> {
    let mut r: usize = 0;
    // SAFETY: r lives during the call; SMTO_ABORTIFHUNG limits the wait for a window that hangs.
    let ok = unsafe {
        SendMessageTimeoutW(
            h,
            WM_GETICON,
            WPARAM(which as usize),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            100,
            Some(&mut r as *mut usize),
        )
    };
    if ok.0 != 0 && r != 0 {
        Some(HICON(r as *mut c_void))
    } else {
        None
    }
}

/// The icon of the window's class; `None` when it is 0.
fn class_hicon(h: HWND) -> Option<HICON> {
    let v = unsafe { GetClassLongPtrW(h, GCLP_HICON) };
    if v == 0 {
        None
    } else {
        Some(HICON(v as *mut c_void))
    }
}

/// The icon of window `h` for Alt+Tab (`px` pixels): ICON_BIG, then the class icon, then ICON_SMALL2. These HICONs
/// aren't ours, so they are not destroyed. None when all of them fail.
pub fn window_icon_src(h: HWND, px: i32) -> Option<IWICBitmapSource> {
    let hi = send_geticon(h, ICON_BIG)
        .or_else(|| class_hicon(h))
        .or_else(|| send_geticon(h, ICON_SMALL2))?;
    icon_from_hicon(hi, px)
}

/// Loads the icons of the apps with an `icon_name` again, and refreshes running window icons without clearing
/// existing icons before replacements arrive.
pub fn reload_icons() {
    use super::icon_worker::{ask, bump_app_icon_gen, Place, Whose};
    KNOWN_APPS.borrow_mut().clear();
    let gen = bump_app_icon_gen();
    let px = src_px();
    // Copy what is needed first, so that APPS isn't borrowed while icons are made; a change between replacing Windows
    // and side by side then updates the icons right away.
    let entries: Vec<(usize, String, String, String, String, String, Option<HWND>, bool)> = APPS
        .borrow()
        .iter()
        .enumerate()
        .map(|(i, a)| {
            (
                i,
                a.icon_name.clone(),
                a.aumid.clone(),
                a.launch.clone(),
                a.exe.clone(),
                a.name.clone(),
                a.wins.first().copied(),
                a.icon.src.is_some(),
            )
        })
        .collect();
    for (idx, icon_name, aumid, launch, exe, title, first_win, has_src) in entries {
        // Running window without a stable parsing name/exe icon: refresh directly from its live HWND if needed.
        if icon_name.is_empty() && aumid.is_empty() && launch.is_empty() {
            if let Some(hw) = first_win {
                if let Some(src) = window_icon_src(hw, px) {
                    if let Some(a) = APPS.borrow_mut().get_mut(idx) {
                        icon_free(&mut a.icon);
                        a.icon.src = Some(src);
                    }
                }
            }
            continue;
        }
        // If an app somehow lost its source icon earlier, grab a quick live window icon immediately as fallback
        // while the async worker fetches the crisp shell/pack icon.
        if !has_src {
            if let Some(hw) = first_win {
                if let Some(src) = window_icon_src(hw, px) {
                    if let Some(a) = APPS.borrow_mut().get_mut(idx) {
                        icon_free(&mut a.icon);
                        a.icon.src = Some(src);
                    }
                }
            }
        }
        let target = if !aumid.is_empty() {
            format!("shell:AppsFolder\\{aumid}")
        } else if !launch.is_empty() {
            launch.clone()
        } else {
            icon_name.clone()
        };
        let own = if icon_name.is_empty() { target.clone() } else { icon_name };
        let pack_keys: Vec<String> = [aumid.clone(), exe.clone(), own.clone()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        // The old picture stays until the new one is here; stale reload jobs are rejected via `gen`.
        ask(
            Whose::App(aumid, launch, title.clone(), gen),
            vec![Place::Pack(pack_keys), Place::Ours(target, exe, title), Place::Name(own)],
            px,
        );
    }
}


