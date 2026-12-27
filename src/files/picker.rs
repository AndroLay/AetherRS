//! AetherRS File Explorer as the file window of other apps: Open and uploads, Save as, and choosing a folder.
//!
//! When such a Windows dialog appears, the shell calls `watch`: the dialog is made transparent (it keeps
//! running, so the app notices nothing) and `aetherfiles.exe --pick <window>` opens File Explorer with a bar
//! holding the name box and buttons. The chosen paths are typed into the hidden dialog, which then hands them to its
//! app the normal way. No code is loaded into other programs. If anything fails, the Windows dialog is made
//! visible again, so choosing a file always stays possible.

use crate::aether_settings::canvas::{Canvas, Color, Font, Rect};
use crate::wide::{from_wide, pcw, to_wide_z};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Height of the bar with Open and Cancel.
pub(crate) const BAR_DIP: i32 = 60;
const BAR_CLASS: PCWSTR = w!("AetherRSPickBar");
const MSG_DELIVER: u32 = WM_APP + 0x51;
const MSG_CANCEL: u32 = WM_APP + 0x52;
const MSG_FOCUS: u32 = WM_APP + 0x53;
#[cfg(debug_assertions)]
const MSG_TEST_TYPE: u32 = WM_APP + 0x54;
const T_WATCH: usize = 1;

/// Controls of the Windows Open dialog.
const ID_FILE_NAME: i32 = 1148;
const ID_FILTER: i32 = 1136;
const ID_ADDRESS: i32 = 1001;
/// Edit boxes: the name in a Save dialog (inside a combo box), and the folder in a folder dialog.
const ID_SAVE_NAME: i32 = 1001;
const ID_FOLDER_NAME: i32 = 1152;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Open,
    Save,
    Folder,
}

/// The Windows dialog this process stands in for; 0 = normal File Explorer.
static DIALOG: AtomicIsize = AtomicIsize::new(0);

thread_local! {
    static BAR: RefCell<Bar> = RefCell::new(Bar::default());
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

#[derive(Default)]
struct Bar {
    hwnd: isize,
    frame: isize,
    label: String,
    note: String,
    filter: String,
    exts: Vec<String>,
    kind: Kind,
    /// Save: our name box, and its font.
    edit: isize,
    font: isize,
    /// The app's file types and the chosen one.
    types: Vec<String>,
    /// "Show every file" is on.
    every: bool,
    type_at: usize,
    /// Words of the app's own button, such as "Save" or "Select Folder".
    verb: String,
    can_open: bool,
    hover: i32,
    pending: Vec<String>,
}

fn hw(v: isize) -> HWND {
    HWND(v as *mut c_void)
}

pub(crate) fn active() -> bool {
    DIALOG.load(Ordering::Relaxed) != 0
}

fn class_of(h: HWND) -> String {
    let mut b = [0u16; 64];
    // SAFETY: local buffer.
    let n = unsafe { GetClassNameW(h, &mut b) }.max(0) as usize;
    String::from_utf16_lossy(&b[..n])
}

/// `SendMessage` that gives up after `ms` so a stuck app can't hang us.
fn send(h: HWND, m: u32, wp: usize, lp: isize, ms: u32) -> Option<usize> {
    let mut r = 0usize;
    // SAFETY: pointers in lp outlive the synchronous call; Windows copies WM_SETTEXT/WM_GETTEXT data.
    let ok = unsafe { SendMessageTimeoutW(h, m, WPARAM(wp), LPARAM(lp), SMTO_ABORTIFHUNG, ms, Some(&mut r)) };
    (ok.0 != 0).then_some(r)
}

fn text_of(h: HWND) -> String {
    let mut b = vec![0u16; 1024];
    send(h, WM_GETTEXT, b.len(), b.as_mut_ptr() as isize, 400);
    from_wide(&b)
}

// ---------------------------------------------------------------- shell side

/// What a Windows file dialog asks for; None for every other dialog, and for file dialogs with options the app
/// added itself (an encoding list, a check box): only Windows' own window can show those.
fn kind_of(h: HWND) -> Option<Kind> {
    if class_of(h) != "#32770" {
        return None;
    }
    // SAFETY: plain window queries.
    unsafe {
        if GetDlgItem(Some(h), IDOK.0).is_err() || find_child(h, "ToolbarWindow32", ID_ADDRESS).is_none() {
            return None;
        }
        let shown = |c: HWND, class: &str| !c.0.is_null() && IsWindowVisible(c).as_bool() && class_of(c) == class;
        if shown(GetDlgItem(Some(h), ID_FILE_NAME).unwrap_or_default(), "ComboBoxEx32") {
            return Some(Kind::Open);
        }
        if shown(GetDlgItem(Some(h), ID_FOLDER_NAME).unwrap_or_default(), "Edit") {
            return Some(Kind::Folder);
        }
        let boxes = float_boxes(h)?;
        (boxes.iter().filter(|b| save_edit_in(**b).is_some()).count() == 1 && boxes.len() <= 2).then_some(Kind::Save)
    }
}

/// The combo boxes floating in the lower part of a Save dialog; None when there are other controls as well.
fn float_boxes(h: HWND) -> Option<Vec<HWND>> {
    struct Found(Vec<HWND>, bool);
    unsafe extern "system" fn cb(c: HWND, lp: LPARAM) -> BOOL {
        let f = &mut *(lp.0 as *mut Found);
        let holder = GetParent(c).map(class_of).unwrap_or_default();
        if (holder == "FloatNotifySink" || holder == "CtrlNotifySink") && IsWindowVisible(c).as_bool() {
            match class_of(c).as_str() {
                "ComboBox" => f.0.push(c),
                "NamespaceTreeControl" | "SHELLDLL_DefView" | "ScrollBar" => {}
                _ => f.1 = true,
            }
        }
        BOOL(1)
    }
    let mut f = Found(Vec::new(), false);
    // SAFETY: `f` outlives the synchronous enumeration.
    unsafe {
        let _ = EnumChildWindows(Some(h), Some(cb), LPARAM(&mut f as *mut Found as isize));
    }
    (!f.1).then_some(f.0)
}

impl Bar {
    /// There is something to choose in the list of file types.
    fn has_types(&self) -> bool {
        self.types.len() > 1 || (self.kind == Kind::Open && !self.exts.is_empty())
    }
}

fn save_edit_in(combo: HWND) -> Option<HWND> {
    // SAFETY: plain window query.
    unsafe { FindWindowExW(Some(combo), None, w!("Edit"), PCWSTR::null()) }.ok().filter(|e| unsafe { GetDlgCtrlID(*e) } == ID_SAVE_NAME)
}

/// The edit box that takes the path.
fn path_edit(d: HWND, kind: Kind) -> Option<HWND> {
    // SAFETY: window lookups inside the dialog.
    unsafe {
        match kind {
            Kind::Open => GetDlgItem(Some(d), ID_FILE_NAME)
                .and_then(|c| FindWindowExW(Some(c), None, w!("ComboBox"), PCWSTR::null()))
                .and_then(|c| FindWindowExW(Some(c), None, w!("Edit"), PCWSTR::null()))
                .ok(),
            Kind::Save => float_boxes(d)?.into_iter().find_map(save_edit_in),
            Kind::Folder => GetDlgItem(Some(d), ID_FOLDER_NAME).ok(),
        }
    }
}

/// The app's list of file types.
fn type_combo(d: HWND, kind: Kind) -> Option<HWND> {
    match kind {
        // SAFETY: direct child of the dialog.
        Kind::Open => unsafe { GetDlgItem(Some(d), ID_FILTER) }.ok(),
        Kind::Save => float_boxes(d)?.into_iter().find(|b| save_edit_in(*b).is_none()),
        Kind::Folder => None,
    }
    // SAFETY: plain window query.
    .filter(|c| unsafe { IsWindowVisible(*c) }.as_bool())
}

fn read_types(combo: HWND) -> (Vec<String>, usize) {
    let n = send(combo, CB_GETCOUNT, 0, 0, 400).unwrap_or(0).min(60);
    let list = (0..n)
        .map(|i| {
            let len = send(combo, CB_GETLBTEXTLEN, i, 0, 400).unwrap_or(0);
            if len == 0 || len > 4000 {
                return String::new();
            }
            let mut b = vec![0u16; len + 1];
            send(combo, CB_GETLBTEXT, i, b.as_mut_ptr() as isize, 400);
            from_wide(&b)
        })
        .collect::<Vec<_>>();
    let at = send(combo, CB_GETCURSEL, 0, 0, 400).unwrap_or(0).min(list.len().saturating_sub(1));
    (if list.iter().any(|t| t.is_empty()) { Vec::new() } else { list }, at)
}

fn find_child(h: HWND, class: &str, id: i32) -> Option<HWND> {
    struct Find<'a>(&'a str, i32, Option<HWND>);
    unsafe extern "system" fn cb(c: HWND, lp: LPARAM) -> BOOL {
        let f = &mut *(lp.0 as *mut Find);
        if GetDlgCtrlID(c) == f.1 && class_of(c) == f.0 {
            f.2 = Some(c);
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut f = Find(class, id, None);
    // SAFETY: `f` outlives the synchronous enumeration.
    unsafe {
        let _ = EnumChildWindows(Some(h), Some(cb), LPARAM(&mut f as *mut Find as isize));
    }
    f.2
}

fn conceal(h: HWND) -> bool {
    // SAFETY: style change on another app's window; refused by Windows when that app runs as administrator.
    unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as isize);
        GetWindowLongPtrW(h, GWL_EXSTYLE) & WS_EX_LAYERED.0 as isize != 0
            && SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA).is_ok()
    }
}

/// Show the Windows dialog again.
fn reveal(h: HWND) {
    // SAFETY: undoes `conceal`; harmless when the window is gone.
    unsafe {
        if IsWindow(Some(h)).as_bool() {
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex & !(WS_EX_LAYERED.0 as isize));
            let _ = SetForegroundWindow(h);
        }
    }
}

/// Dialog given back to Windows after a failure; it is not taken over again (that would loop).
static GAVE_UP: AtomicIsize = AtomicIsize::new(0);

/// Called by the shell when a window comes to the front. A Windows dialog is activated before its controls
/// exist, so a thread waits for them (at most about a second) and then lets File Explorer take over.
pub fn watch(h: HWND) {
    static WATCHED: AtomicIsize = AtomicIsize::new(0);
    let raw = h.0 as isize;
    if class_of(h) != "#32770" || GAVE_UP.load(Ordering::Relaxed) == raw || WATCHED.swap(raw, Ordering::Relaxed) == raw {
        return;
    }
    std::thread::spawn(move || {
        let h = hw(raw);
        for _ in 0..50 {
            if kind_of(h).is_some() {
                take_over(h);
                break;
            }
            // SAFETY: plain window query.
            if !unsafe { IsWindow(Some(h)) }.as_bool() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // The same window handle may be used again for another dialog.
        let _ = WATCHED.compare_exchange(raw, 0, Ordering::Relaxed, Ordering::Relaxed);
    });
}

/// Hide the dialog and run File Explorer for it. Returns when File Explorer is done.
fn take_over(h: HWND) {
    let exe = crate::log::exe_dir().join("aetherfiles.exe");
    if !exe.is_file() || !conceal(h) {
        return;
    }
    // SAFETY: lets the new process come to the front.
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    match std::process::Command::new(&exe).args(["--pick", &(h.0 as isize).to_string()]).spawn() {
        Ok(mut child) => {
            crate::log::log("picker: File Explorer took over a file dialog");
            let _ = child.wait();
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        Err(e) => crate::log::log(&format!("picker: could not start File Explorer: {e}")),
    }
    // Crashed or gave up without closing the dialog: never leave the app with an invisible one.
    if dialog_open(h) {
        crate::log::log("picker: gave the dialog back to Windows");
        GAVE_UP.store(h.0 as isize, Ordering::Relaxed);
        reveal(h);
    }
}

// ---------------------------------------------------------------- picker process

/// Enter picker mode for `--pick <window>`. Returns the folder to start in, or None when the dialog is gone.
pub(crate) fn begin(arg: &str) -> Option<String> {
    let h = hw(arg.trim().parse::<isize>().ok()?);
    // Its lower part can still be under construction.
    let kind = (0..40).find_map(|i| {
        if i > 0 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        kind_of(h)
    })?;
    DIALOG.store(h.0 as isize, Ordering::Relaxed);
    let combo = type_combo(h, kind);
    let filter = combo.map(text_of).unwrap_or_default();
    let (types, type_at) = combo.map(read_types).unwrap_or_default();
    // SAFETY: direct child of the dialog.
    let verb = unsafe { GetDlgItem(Some(h), IDOK.0) }.map(text_of).unwrap_or_default().replace('&', "");
    BAR.with(|b| {
        let mut b = b.borrow_mut();
        b.exts = type_exts(&filter);
        (b.filter, b.types, b.type_at, b.kind) = (filter, types, type_at, kind);
        b.verb = if verb.trim().is_empty() { "Open".into() } else { verb };
    });
    Some(start_folder(h))
}

/// Extensions in a filter such as `Pictures (*.png;*.jpg)` or `Archives (*.tar.gz;*.zip)`.
/// Empty = no restriction (e.g. `All Files (*.*)` or `*`, or when Windows hides extensions).
pub fn filter_exts(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in s.split(['(', ')', ';', ',', ' ', '|']) {
        let tok = part.trim();
        if tok == "*" || tok == "*.*" {
            return Vec::new();
        }
        let Some(e) = tok.strip_prefix("*.") else { continue };
        if e.is_empty() || e.contains('*') || e.contains('?') {
            return Vec::new();
        }
        let low = e.to_ascii_lowercase();
        if !out.contains(&low) {
            out.push(low);
        }
    }
    out
}

/// What a type stands for when Windows leaves out the endings, which it does while "File name extensions" are
/// hidden: "Image files", "JPG File", "Microsoft Word Document", "Archives", "Executable files".
/// Empty when it can't be told, or for All Files.
pub fn type_exts(s: &str) -> Vec<String> {
    let known = filter_exts(s);
    if !known.is_empty() || s.contains("*.") || s.contains("(*)") {
        return known;
    }
    let low = s.to_lowercase();
    let own = |l: &[&str]| l.iter().map(|e| e.to_string()).collect::<Vec<_>>();
    let has = |w: &[&str]| w.iter().any(|w| low.contains(w));
    if has(&["all ", "any ", "custom", "semua", "alle ", "todos", "все ", "所有", "supported"]) {
        return Vec::new();
    }
    let mut out = Vec::new();
    if has(&["image", "picture", "photo", "gambar", "bild"]) {
        out.extend(crate::apps::PHOTOS.types.iter().flat_map(|t| own(t.exts)));
        out.extend(own(&["svg", "ico", "tif", "tiff", "avif", "heic"]));
    }
    if has(&["video", "movie"]) {
        out.extend(own(crate::media::VIDEO));
    }
    if has(&["audio", "music", "sound", "suara"]) {
        out.extend(own(crate::media::AUDIO));
    }
    if has(&["executable", "program", "application", "installer", "aplikasi"]) {
        out.extend(own(&["exe", "msi", "msix", "bat", "cmd", "com", "ps1", "lnk"]));
    }
    if has(&["archive", "compressed", "zip", "arsip"]) {
        out.extend(own(&["zip", "rar", "7z", "tar", "gz", "tgz", "bz2", "xz", "zst", "tar.gz", "tar.xz", "tar.zst", "tar.bz2", "cab"]));
    }
    if has(&["pdf"]) {
        out.push("pdf".into());
    }
    if has(&["word"]) {
        out.extend(own(&["doc", "docx", "docm", "rtf"]));
    }
    if has(&["excel", "spreadsheet"]) {
        out.extend(own(&["xls", "xlsx", "xlsm", "csv", "ods"]));
    }
    if has(&["powerpoint", "presentation"]) {
        out.extend(own(&["ppt", "pptx", "pptm", "odp"]));
    }
    if out.is_empty() && has(&["document", "dokumen", "text", "teks", "markdown"]) {
        out.extend(own(&["txt", "md", "rtf", "pdf", "doc", "docx", "odt", "csv", "log", "json", "xml", "yaml", "yml", "ini"]));
    }
    if has(&["source", "code", "script", "kode"]) {
        out.extend(own(&["rs", "c", "h", "cpp", "hpp", "py", "js", "ts", "tsx", "jsx", "html", "css", "cs", "java", "go", "sh", "ps1", "sql", "toml"]));
    }
    if has(&["font", "typeface", "huruf"]) {
        out.extend(own(&["ttf", "otf", "woff", "woff2", "fon", "ttc"]));
    }
    if has(&["disk image", "iso", "virtual disk"]) {
        out.extend(own(&["iso", "img", "vhd", "vhdx", "vmdk", "wim", "esd"]));
    }
    if out.is_empty() {
        // "JPG File", as Windows names a type without a program.
        let mut w = s.split_whitespace();
        if let (Some(e), Some(f), None) = (w.next(), w.next(), w.next()) {
            if f.eq_ignore_ascii_case("file") && (2..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) {
                out.push(e.to_ascii_lowercase());
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// True when `file_name` matches any extension in `exts` (case-insensitive, supports multi-dot extensions
/// like `tar.gz` / `tar.zst` as well as single extensions, and handles extensionless files cleanly).
pub fn matches_exts(file_name: &str, exts: &[String]) -> bool {
    if exts.is_empty() {
        return true;
    }
    let leaf = Path::new(file_name)
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_else(|| file_name.to_ascii_lowercase());
    let Some((_, _)) = leaf.rsplit_once('.') else {
        // Extensionless file: only matches if filter explicitly permits extensionless (empty entry).
        return exts.iter().any(|e| e.is_empty());
    };
    exts.iter().any(|e| {
        if e.is_empty() {
            return false;
        }
        let suffix = format!(".{e}");
        leaf.len() > suffix.len() && leaf.ends_with(&suffix)
    })
}

/// Folder shown by the Windows dialog, else Downloads.
fn start_folder(h: HWND) -> String {
    let profile = PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default());
    let shown = find_child(h, "ToolbarWindow32", ID_ADDRESS).map(text_of).unwrap_or_default();
    // "Address: C:\Folder", or only the name for folders such as Downloads.
    let name = shown.split_once(": ").map_or(shown.as_str(), |(_, p)| p).trim();
    if !name.is_empty() {
        for p in [PathBuf::from(name), profile.join(name)] {
            if p.is_absolute() && p.is_dir() {
                return p.to_string_lossy().into_owned();
            }
        }
    }
    profile.join("Downloads").to_string_lossy().into_owned()
}

/// Title of the Windows dialog ("File Upload", "Open", ...).
pub(crate) fn title() -> String {
    let t = text_of(hw(DIALOG.load(Ordering::Relaxed)));
    let kind = BAR.with(|b| b.try_borrow().map(|b| b.kind).unwrap_or_default());
    let fallback = match kind {
        Kind::Open => "Choose a file",
        Kind::Save => "Save as",
        Kind::Folder => "Choose a folder",
    };
    if t.trim().is_empty() { fallback.into() } else { t }
}

/// Whether the app's filter allows this file. Folders are always shown by the caller.
pub(crate) fn allows(name: &str) -> bool {
    BAR.with(|b| {
        let Ok(b) = b.try_borrow() else { return true };
        if b.kind == Kind::Folder {
            return false;
        }
        if b.exts.is_empty() || b.every {
            return true;
        }
        matches_exts(name, &b.exts)
    })
}

/// Create the bar inside the File Explorer window and bring the window to the front.
pub(crate) fn attach(frame: HWND) {
    // SAFETY: class registration and window creation on this thread with live buffers.
    unsafe {
        let Ok(inst) = windows::Win32::System::LibraryLoader::GetModuleHandleW(None) else { return };
        let wc = WNDCLASSW {
            lpfnWndProc: Some(bar_proc),
            hInstance: inst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: BAR_CLASS,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let Ok(h) = CreateWindowExW(WINDOW_EX_STYLE(0), BAR_CLASS, w!(""), WS_CHILD | WS_VISIBLE, 0, 0, 10, 10, Some(frame), None, Some(inst.into()), None)
        else {
            return;
        };
        let kind = BAR.with(|b| {
            let mut b = b.borrow_mut();
            b.hwnd = h.0 as isize;
            b.frame = frame.0 as isize;
            b.kind
        });
        if kind == Kind::Save {
            make_name_box(h, inst.into());
        }
        let _ = SetTimer(Some(h), T_WATCH, 250, None);
    }
    to_front(frame);
}

/// Save: the name the app suggests, ready to be typed over (without its ending).
unsafe fn make_name_box(bar: HWND, inst: windows::Win32::Foundation::HINSTANCE) {
    use windows::Win32::Graphics::Gdi::{CreateFontW, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS};
    let name = path_edit(hw(DIALOG.load(Ordering::Relaxed)), Kind::Save).map(text_of).unwrap_or_default();
    let text = to_wide_z(&name);
    let style = WINDOW_STYLE((WS_CHILD | WS_VISIBLE | WS_TABSTOP).0 | ES_AUTOHSCROLL as u32);
    let Ok(e) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("Edit"), pcw(&text), style, 0, 0, 10, 10, Some(bar), None, Some(inst), None) else { return };
    let px = (15.0 * scale_of(bar)).round() as i32;
    let font = CreateFontW(-px, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI Variable Text"));
    SendMessageW(e, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
    let _ = windows::Win32::UI::Shell::SetWindowSubclass(e, Some(name_proc), 1, 0);
    BAR.with(|b| {
        let mut b = b.borrow_mut();
        (b.edit, b.font) = (e.0 as isize, font.0 as isize);
        b.can_open = !name.trim().is_empty();
    });
    let stem = Path::new(&name).file_stem().map_or(0, |s| s.to_string_lossy().encode_utf16().count());
    SendMessageW(e, 0x00B1 /* EM_SETSEL */, Some(WPARAM(0)), Some(LPARAM(stem as isize)));
    // After File Explorer has given the focus to its file list.
    let _ = PostMessageW(Some(bar), MSG_FOCUS, WPARAM(0), LPARAM(0));
}

/// Enter saves, Esc cancels.
unsafe extern "system" fn name_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
    match (m, wp.0) {
        (WM_KEYDOWN, 0x0D) => {
            press_ok();
            return LRESULT(0);
        }
        (WM_KEYDOWN, 0x1B) => {
            cancel();
            return LRESULT(0);
        }
        (WM_CHAR, 0x0D | 0x1B) => return LRESULT(0), // no beep
        _ => {}
    }
    windows::Win32::UI::Shell::DefSubclassProc(h, m, wp, lp)
}

fn name_typed() -> String {
    let e = BAR.with(|b| b.try_borrow().map(|b| b.edit).unwrap_or(0));
    if e == 0 { String::new() } else { text_of(hw(e)).trim().to_string() }
}

/// Full path for a name typed in the Save box: a plain name goes into `folder`, a full path stays as it is.
/// Err = why it can't be used.
pub fn save_path(folder: &str, typed: &str) -> Result<String, &'static str> {
    let t = typed.trim().trim_matches('"').trim();
    if t.is_empty() {
        return Err("Type a name for the file");
    }
    let p = Path::new(t);
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if name.is_empty() || name.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') || (c as u32) < 32) {
        return Err("A name can't contain < > : \" | ? *");
    }
    if p.is_absolute() {
        return Ok(t.to_string());
    }
    if !Path::new(folder).is_absolute() {
        return Err("Open a folder to save in first");
    }
    Ok(Path::new(folder).join(t).to_string_lossy().into_owned())
}

/// The highlighted button: hand over what is selected, typed, or open.
fn press_ok() {
    let Some((frame, kind)) = BAR.with(|b| b.try_borrow().ok().map(|b| (hw(b.frame), b.kind))) else { return };
    let sel = crate::files::app::fm_with_win(frame, crate::files::extras::selected_paths).unwrap_or_default();
    let here = || crate::files::app::fm_with_win(frame, crate::files::extras::cur_path).unwrap_or_default();
    match kind {
        Kind::Open => {
            accept(sel);
        }
        Kind::Folder => {
            let one = match &sel[..] {
                [p] if Path::new(p).is_dir() => p.clone(),
                _ => here(),
            };
            if Path::new(&one).is_dir() {
                hand_over(vec![one]);
            } else {
                note("Open or select a folder first");
            }
        }
        Kind::Save => match save_path(&here(), &name_typed()) {
            Ok(p) => {
                hand_over(vec![p]);
            }
            Err(e) => note(e),
        },
    }
}

fn note(s: &str) {
    let h = BAR.with(|b| {
        let mut b = b.borrow_mut();
        b.note = s.into();
        b.hwnd
    });
    redraw(h);
}

fn hand_over(paths: Vec<String>) -> bool {
    let h = BAR.with(|b| {
        let mut b = b.borrow_mut();
        b.pending = paths;
        b.hwnd
    });
    post(h, MSG_DELIVER)
}

fn to_front(frame: HWND) {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    // SAFETY: input queues are detached again right away.
    unsafe {
        if SetForegroundWindow(frame).as_bool() && GetForegroundWindow() == frame {
            return;
        }
        let (me, other) = (GetCurrentThreadId(), GetWindowThreadProcessId(GetForegroundWindow(), None));
        if other != 0 && other != me && AttachThreadInput(me, other, true).as_bool() {
            let _ = SetForegroundWindow(frame);
            let _ = AttachThreadInput(me, other, false);
        }
    }
}

pub(crate) fn layout(cw: i32, top: i32, height: i32) {
    let h = BAR.with(|b| b.try_borrow().map(|b| b.hwnd).unwrap_or(0));
    if h != 0 {
        // SAFETY: our child window.
        unsafe {
            let _ = MoveWindow(hw(h), 0, top, cw, height, true);
        }
        place_name_box(hw(h), cw);
    }
}

fn place_name_box(bar: HWND, cw: i32) {
    let Some((edit, r)) = BAR.with(|b| b.try_borrow().ok().map(|b| (b.edit, name_rect(cw as f32 / scale_of(bar), b.has_types())))) else { return };
    if edit != 0 {
        let s = scale_of(bar);
        let px = |v: f32| (v * s).round() as i32;
        // SAFETY: our child window; the frame around it is painted by the bar.
        unsafe {
            let _ = MoveWindow(hw(edit), px(r.left + 10.0), px(r.top + 6.0), px(r.right - r.left - 20.0), px(r.bottom - r.top - 11.0), true);
            // While it was narrower the text was pushed to the left, and Windows leaves it there: only the end of
            // the name was to be seen.
            let (mut from, mut to) = (0u32, 0u32);
            let at = |p: &mut u32| p as *mut u32 as usize;
            SendMessageW(hw(edit), 0x00B0 /* EM_GETSEL */, Some(WPARAM(at(&mut from))), Some(LPARAM(at(&mut to) as isize)));
            SendMessageW(hw(edit), 0x00B1 /* EM_SETSEL */, Some(WPARAM(0)), Some(LPARAM(0)));
            SendMessageW(hw(edit), 0x00B7 /* EM_SCROLLCARET */, Some(WPARAM(0)), Some(LPARAM(0)));
            SendMessageW(hw(edit), 0x00B1, Some(WPARAM(from as usize)), Some(LPARAM(to as isize)));
        }
    }
}

/// The selection in the file view changed.
pub(crate) fn selection_changed(paths: &[String]) {
    let kind = BAR.with(|b| b.try_borrow().map(|b| b.kind).unwrap_or_default());
    if kind != Kind::Open {
        return selection_for(kind, paths);
    }
    let name = |p: &String| Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.clone());
    // With several items selected only the files count; folders can't be handed over.
    let files: Vec<String> = if paths.len() > 1 { paths.iter().filter(|p| Path::new(p).is_file()).cloned().collect() } else { paths.to_vec() };
    let label = match &files[..] {
        [] => String::new(),
        [one] => name(one),
        many => format!("{} files: {}", many.len(), many.iter().map(name).collect::<Vec<_>>().join(", ")),
    };
    let h = BAR.with(|b| {
        let mut b = b.borrow_mut();
        if b.label == label {
            return 0;
        }
        b.can_open = !label.is_empty();
        b.label = label;
        b.note.clear();
        b.hwnd
    });
    redraw(h);
}

/// Save: a selected file lends its name. Folder: the bar names the folder that would be chosen.
fn selection_for(kind: Kind, paths: &[String]) {
    let one = match paths {
        [p] => Some(Path::new(p)),
        _ => None,
    };
    let name = one.and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if kind == Kind::Save {
        if one.is_some_and(|p| p.is_file()) {
            let e = BAR.with(|b| b.borrow().edit);
            if e != 0 && name_typed() != name {
                let t = to_wide_z(&name);
                send(hw(e), WM_SETTEXT, 0, pcw(&t).0 as isize, 500);
            }
        }
        return;
    }
    let h = BAR.with(|b| {
        let mut b = b.borrow_mut();
        if b.label == name {
            return 0;
        }
        b.label = name;
        b.note.clear();
        b.hwnd
    });
    redraw(h);
}

fn redraw(h: isize) {
    if h != 0 {
        // SAFETY: our child window.
        unsafe {
            let _ = InvalidateRect(Some(hw(h)), None, false);
        }
    }
}

/// Hand `paths` to the app. The work happens in the bar's own message, after the caller released its state.
pub(crate) fn accept(paths: Vec<String>) -> bool {
    if !active() || paths.is_empty() {
        return false;
    }
    let kind = BAR.with(|b| b.try_borrow().map(|b| b.kind).unwrap_or_default());
    if kind == Kind::Save {
        // A double-clicked file: save over it (Windows asks first).
        selection_for(kind, &paths);
        press_ok();
        return true;
    }
    hand_over(paths)
}

pub(crate) fn cancel() -> bool {
    active() && post(BAR.with(|b| b.try_borrow().map(|b| b.hwnd).unwrap_or(0)), MSG_CANCEL)
}

fn post(h: isize, m: u32) -> bool {
    // SAFETY: our child window.
    h != 0 && unsafe { PostMessageW(Some(hw(h)), m, WPARAM(0), LPARAM(0)) }.is_ok()
}

/// File Explorer is closing: if nothing was chosen, cancel the app's dialog too.
pub(crate) fn frame_closed() {
    let d = DIALOG.swap(0, Ordering::Relaxed);
    if d != 0 && !BUSY.with(|b| b.get()) {
        // SAFETY: posts Cancel to the dialog; harmless when it is gone.
        unsafe {
            let _ = PostMessageW(Some(hw(d)), WM_COMMAND, WPARAM(IDCANCEL.0 as usize), LPARAM(0));
        }
    }
}

/// Text for the file name box: a plain path, or quoted paths for several files.
pub fn name_box_text(paths: &[String]) -> String {
    match paths {
        [one] => one.clone(),
        many => many.iter().map(|p| format!("\"{p}\"")).collect::<Vec<_>>().join(" "),
    }
}

fn dialog_open(d: HWND) -> bool {
    // SAFETY: plain window queries.
    unsafe { IsWindow(Some(d)).as_bool() && IsWindowVisible(d).as_bool() }
}

/// The Save dialog only notices text that arrives like typing: select all, then replace.
fn type_over(edit: HWND, text: &str) -> Option<usize> {
    let text = to_wide_z(text);
    send(edit, 0x00B1 /* EM_SETSEL */, 0, -1, 800).and_then(|_| send(edit, 0x00C2 /* EM_REPLACESEL */, 1, pcw(&text).0 as isize, 2000))
}

/// The folder of `path` when its name is still the one the app suggested.
///
/// Windows hides the ending of known file types in that name and adds it again when saving, but only as long as nobody
/// types over it. So such a name is left alone, and the dialog is only sent to the folder.
pub fn folder_for_suggestion<'a>(path: &'a str, suggested: &str) -> Option<&'a str> {
    let p = Path::new(path);
    let same = !suggested.is_empty() && p.file_name().is_some_and(|n| n.to_string_lossy() == suggested);
    p.parent().and_then(Path::to_str).filter(|d| same && !d.is_empty())
}

fn go_to_folder(d: HWND, edit: HWND, folder: &str) -> bool {
    let name = text_of(edit);
    if type_over(edit, folder).is_none() {
        return false;
    }
    // SAFETY: posting the button's command to the dialog.
    unsafe {
        let ok = GetDlgItem(Some(d), IDOK.0).unwrap_or_default();
        let _ = PostMessageW(Some(d), WM_COMMAND, WPARAM(IDOK.0 as usize), LPARAM(ok.0 as isize));
    }
    // There it puts the name back into the box by itself.
    (0..50).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(60));
        text_of(edit) == name
    })
}

fn deliver(d: HWND, kind: Kind, paths: &[String]) -> bool {
    let Some(edit) = path_edit(d, kind) else { return false };
    let text = to_wide_z(&name_box_text(paths));
    let folder = match paths {
        [one] if kind == Kind::Save => folder_for_suggestion(one, &text_of(edit)),
        _ => None,
    };
    let typed = if folder.is_some_and(|f| go_to_folder(d, edit, f)) {
        Some(0)
    } else if kind == Kind::Save {
        type_over(edit, &name_box_text(paths))
    } else {
        send(edit, WM_SETTEXT, 0, pcw(&text).0 as isize, 2000)
    };
    if typed.is_none() {
        return false;
    }
    // SAFETY: posting a button click to the dialog.
    unsafe {
        let ok = GetDlgItem(Some(d), IDOK.0).unwrap_or_default();
        if kind == Kind::Folder {
            // The folder dialog ignores the bare command when a path was typed; it wants the button itself.
            let _ = PostMessageW(Some(ok), BM_CLICK, WPARAM(0), LPARAM(0));
        } else {
            let _ = PostMessageW(Some(d), WM_COMMAND, WPARAM(IDOK.0 as usize), LPARAM(ok.0 as isize));
        }
    }
    let mut idle = 0;
    while idle < 50 {
        if !dialog_open(d) {
            return true;
        }
        // "Replace it?" and similar questions belong to the dialog: wait as long as one is on screen.
        // SAFETY: plain window queries.
        let asking = unsafe { GetWindow(d, GW_ENABLEDPOPUP) }.is_ok_and(|p| p != d && !p.0.is_null() && unsafe { IsWindowVisible(p) }.as_bool());
        idle = if asking { 0 } else { idle + 1 };
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
    false
}

/// Whether the dialog lets the user select several files. None = unknown.
fn accepts_many(d: HWND) -> Option<bool> {
    use windows::core::Interface;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Accessibility::*;
    // SAFETY: COM is initialized on this thread (OleInitialize in fm_main).
    unsafe {
        let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        let root = ui.ElementFromHandle(d).ok()?;
        let cond = ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &windows::Win32::System::Variant::VARIANT::from(UIA_ListControlTypeId.0)).ok()?;
        let lists = root.FindAll(TreeScope_Descendants, &cond).ok()?;
        for i in 0..lists.Length().ok()? {
            let Ok(p) = lists.GetElement(i).and_then(|e| e.GetCurrentPattern(UIA_SelectionPatternId)) else { continue };
            if let Ok(s) = p.cast::<IUIAutomationSelectionPattern>() {
                return s.CurrentCanSelectMultiple().ok().map(|b| b.as_bool());
            }
        }
        None
    }
}

fn on_deliver(h: HWND) {
    let (paths, frame, kind) = BAR.with(|b| {
        let mut b = b.borrow_mut();
        (std::mem::take(&mut b.pending), hw(b.frame), b.kind)
    });
    let d = hw(DIALOG.load(Ordering::Relaxed));
    if paths.is_empty() || d.0.is_null() || BUSY.with(|b| b.get()) {
        return;
    }
    // A single folder: go into it instead of choosing it.
    if let ([one], Kind::Open | Kind::Save) = (&paths[..], kind) {
        if Path::new(one).is_dir() {
            crate::files::app::fm_with_win(frame, |w| crate::files::app::fm_navigate_to(w, one, false));
            return;
        }
    }
    let files: Vec<String> = if kind == Kind::Open { paths.into_iter().filter(|p| Path::new(p).is_file()).collect() } else { paths };
    if files.is_empty() {
        return;
    }
    if files.len() > 1 && accepts_many(d) == Some(false) {
        BAR.with(|b| b.borrow_mut().note = "This app takes one file at a time".into());
        redraw(h.0 as isize);
        return;
    }
    BUSY.with(|b| b.set(true));
    // SAFETY: our own window; it is destroyed below.
    unsafe {
        let _ = ShowWindow(frame, SW_HIDE);
    }
    if !deliver(d, kind, &files) {
        if kind == Kind::Save && dialog_open(d) {
            // "Don't replace", or a name the app refuses: back to the picker with everything as it was.
            BUSY.with(|b| b.set(false));
            note("Not saved yet: choose another name or folder");
            // SAFETY: our own window.
            unsafe {
                let _ = ShowWindow(frame, SW_SHOW);
            }
            to_front(frame);
            return;
        }
        crate::log::log("picker: the dialog did not take the files; showing it again");
        reveal(d);
    }
    // SAFETY: our own window.
    unsafe {
        let _ = DestroyWindow(frame);
    }
}

// ---------------------------------------------------------------- bar

const B_OPEN: i32 = 1;
const B_CANCEL: i32 = 2;

fn buttons(w: f32) -> [(i32, Rect); 2] {
    let r = |l: f32| Rect { left: l, top: 14.0, right: l + 112.0, bottom: 46.0 };
    [(B_OPEN, r(w - 240.0)), (B_CANCEL, r(w - 122.0))]
}

const B_TYPE: i32 = 3;

fn type_rect(w: f32) -> Rect {
    let right = w - 256.0;
    Rect { left: right - 190.0_f32.min(w * 0.28), top: 14.0, right, bottom: 46.0 }
}

fn name_rect(w: f32, types: bool) -> Rect {
    Rect { left: 66.0, top: 14.0, right: if types { type_rect(w).left - 8.0 } else { w - 256.0 }, bottom: 46.0 }
}

/// The app's file types as a menu; the choice goes to its hidden list as if it was clicked there.
fn choose_type(bar: HWND) {
    let (types, at, every, filtered) = BAR.with(|b| {
        let b = b.borrow();
        (b.types.clone(), b.type_at, b.every, !b.exts.is_empty() && b.kind == Kind::Open)
    });
    const EVERY: usize = 900;
    let s = scale_of(bar);
    let mut rc = RECT::default();
    // SAFETY: a menu created, shown and destroyed here.
    let pick = unsafe {
        let _ = GetWindowRect(bar, &mut rc);
        let Ok(m) = CreatePopupMenu() else { return };
        for (i, t) in types.iter().enumerate() {
            let t = to_wide_z(&t.replace('&', "&&"));
            let _ = crate::lang::AppendMenuW(m, if i == at { MF_STRING | MF_CHECKED } else { MF_STRING }, i + 1, pcw(&t));
        }
        if filtered {
            if !types.is_empty() {
                let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
            }
            let _ = crate::lang::AppendMenuW(m, if every { MF_STRING | MF_CHECKED } else { MF_STRING }, EVERY, w!("Show every file"));
        }
        let r = type_rect((rc.right - rc.left) as f32 / s);
        let n = TrackPopupMenu(m, TPM_RETURNCMD | TPM_BOTTOMALIGN, rc.left + (r.left * s) as i32, rc.top + (r.top * s) as i32, None, bar, None);
        let _ = DestroyMenu(m);
        n.0
    };
    if pick == EVERY as i32 {
        let frame = BAR.with(|b| {
            let mut b = b.borrow_mut();
            b.every = !every;
            hw(b.frame)
        });
        redraw(bar.0 as isize);
        crate::files::app::fm_with_win(frame, |w| crate::files::extras::refresh_view(w));
        return;
    }
    if let Some(i) = usize::try_from(pick - 1).ok().filter(|i| *i != at) {
        apply_type(bar, i);
    }
}

fn apply_type(bar: HWND, i: usize) {
    let (types, kind, frame) = BAR.with(|b| {
        let b = b.borrow();
        (b.types.clone(), b.kind, hw(b.frame))
    });
    if i >= types.len() {
        return;
    }
    let d = hw(DIALOG.load(Ordering::Relaxed));
    if let Some(combo) = type_combo(d, kind) {
        send(combo, CB_SETCURSEL, i, 0, 800);
        // SAFETY: tells the dialog that its list changed, as a click would.
        unsafe {
            if let Ok(p) = GetParent(combo) {
                let id = GetDlgCtrlID(combo) as usize & 0xFFFF;
                // Both, in this order: the Save dialog acts on the first, others on the second.
                for code in [CBN_SELENDOK, CBN_SELCHANGE] {
                    send(p, WM_COMMAND, id | ((code as usize) << 16), combo.0 as isize, 800);
                }
            }
        }
    }
    let ext = BAR.with(|b| {
        let mut b = b.borrow_mut();
        b.type_at = i;
        b.filter = types[i].clone();
        b.exts = type_exts(&types[i]);
        // Only an ending the app named itself is put on a file name.
        filter_exts(&types[i]).first().cloned()
    });
    if let (Kind::Save, Some(ext)) = (kind, ext) {
        // report.txt becomes report.md when another type is chosen.
        let name = name_typed();
        let known = types.iter().flat_map(|t| filter_exts(t)).collect::<Vec<_>>();
        if let Some(new) = with_type(&name, &ext, &known) {
            let t = to_wide_z(&new);
            send(hw(BAR.with(|b| b.borrow().edit)), WM_SETTEXT, 0, pcw(&t).0 as isize, 500);
        }
    }
    redraw(bar.0 as isize);
    crate::files::app::fm_with_win(frame, |w| crate::files::extras::refresh_view(w));
}

/// `name` with the ending of the chosen type (supports multi-dot endings like `tar.gz`);
/// returns `None` when it already fits or its ending isn't one of the app's known endings.
pub fn with_type(name: &str, ext: &str, known: &[String]) -> Option<String> {
    let low = name.to_ascii_lowercase();
    let want_suffix = format!(".{}", ext.to_ascii_lowercase());
    if low.ends_with(&want_suffix) {
        return None;
    }
    // Check longest known multi-dot suffix first (e.g. `.tar.gz` before `.gz`).
    let mut sorted = known.to_vec();
    sorted.sort_by(|a, b| b.len().cmp(&a.len()));
    for k in sorted {
        if k.is_empty() {
            continue;
        }
        let suf = format!(".{}", k.to_ascii_lowercase());
        if low.len() > suf.len() && low.ends_with(&suf) {
            let base = &name[..name.len() - suf.len()];
            return Some(format!("{base}.{ext}"));
        }
    }
    None
}

fn scale_of(h: HWND) -> f32 {
    // SAFETY: valid window.
    unsafe { GetDpiForWindow(h) }.max(96) as f32 / 96.0
}

fn hit(h: HWND, lp: LPARAM) -> i32 {
    let s = scale_of(h);
    let mut rc = RECT::default();
    // SAFETY: local rect.
    unsafe {
        let _ = GetClientRect(h, &mut rc);
    }
    let (x, y) = ((lp.0 & 0xFFFF) as i16 as f32 / s, ((lp.0 >> 16) & 0xFFFF) as i16 as f32 / s);
    let t = type_rect(rc.right as f32 / s);
    if x >= t.left && x < t.right && y >= t.top && y < t.bottom && BAR.with(|b| b.try_borrow().is_ok_and(|b| b.has_types())) {
        return B_TYPE;
    }
    buttons(rc.right as f32 / s).iter().find(|(_, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom).map_or(0, |b| b.0)
}

fn paint(h: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let mut rc = RECT::default();
    // SAFETY: BeginPaint/EndPaint pair on our window.
    unsafe {
        let dc = BeginPaint(h, &mut ps);
        let _ = GetClientRect(h, &mut rc);
        let s = scale_of(h);
        if let Some(c) = Canvas::new(rc.right, rc.bottom, s) {
            BAR.with(|b| draw(&c, &b.borrow(), rc.right as f32 / s, s));
            c.blit(dc);
        }
        let _ = EndPaint(h, &ps);
    }
}

fn draw(c: &Canvas, b: &Bar, w: f32, s: f32) {
    let col = |r: u8, g: u8, bl: u8, a: f32| Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: bl as f32 / 255.0, a };
    let dark = crate::app_frame::want_dark();
    let (ar, ag, ab) = crate::app_frame::adaptive_accent(dark);
    let (or, og, ob) = crate::app_frame::contrast_on_accent(ar, ag, ab);
    let (bg, line, text, sub, btn, btn_hot) = if dark {
        (col(32, 32, 35, 1.0), col(255, 255, 255, 0.09), col(245, 246, 249, 1.0), col(170, 176, 188, 1.0), col(56, 57, 63, 1.0), col(68, 69, 76, 1.0))
    } else {
        (col(241, 242, 245, 1.0), col(0, 0, 0, 0.10), col(22, 26, 34, 1.0), col(92, 100, 115, 1.0), col(255, 255, 255, 1.0), col(238, 240, 245, 1.0))
    };
    let body = Font::new("Segoe UI Variable Text", 14.0, 400, false, s);
    let small = Font::new("Segoe UI Variable Text", 12.0, 400, false, s);
    let bold = Font::new("Segoe UI Variable Text", 14.0, 600, true, s);
    let center = Font::new("Segoe UI Variable Text", 14.0, 400, true, s);
    c.clear(bg);
    c.line(0.0, 0.5, w, 0.5, line, 1.0);
    let types = b.has_types();
    let right = if types { type_rect(w).left - 12.0 } else { w - 256.0 };
    if types {
        let r = type_rect(w);
        c.fill(r, 6.0, if b.hover == B_TYPE { btn_hot } else { btn });
        c.stroke(r, 6.0, line, 1.0);
        c.text(if b.every { "Every file" } else { &b.filter }, &small, Rect { left: r.left + 10.0, top: r.top, right: r.right - 24.0, bottom: r.bottom }, text);
        c.text("\u{E70D}", &Font::new("Segoe Fluent Icons", 9.0, 400, true, s), Rect { left: r.right - 24.0, top: r.top, right: r.right - 6.0, bottom: r.bottom }, sub);
    }
    let warn = col(230, 120, 60, 1.0);
    if b.kind == Kind::Save {
        let r = name_rect(w, types);
        c.text("Name", &body, Rect { left: 18.0, top: 14.0, right: 64.0, bottom: 46.0 }, sub);
        c.fill(r, 6.0, btn);
        c.stroke(r, 6.0, if b.note.is_empty() { line } else { warn }, if b.note.is_empty() { 1.0 } else { 1.5 });
        if !b.note.is_empty() {
            c.text(&b.note, &small, Rect { left: r.left, top: 45.0, right: w - 256.0, bottom: 59.0 }, warn);
        }
    } else {
        let hint = if b.kind == Kind::Folder { "This folder" } else { "Select a file, then choose Open" };
        let head = if b.label.is_empty() { hint } else { &b.label };
        c.text(head, &body, Rect { left: 18.0, top: 10.0, right, bottom: 32.0 }, if b.label.is_empty() && b.kind == Kind::Open { sub } else { text });
        let second = if !b.note.is_empty() {
            b.note.clone()
        } else if b.kind == Kind::Folder {
            "Open a folder, or select one in the list".into()
        } else if types || b.exts.is_empty() || b.filter.is_empty() {
            if types { String::new() } else { b.filter.clone() }
        } else {
            format!("Showing: {}", b.filter)
        };
        c.text(&second, &small, Rect { left: 18.0, top: 31.0, right, bottom: 50.0 }, if b.note.is_empty() { sub } else { warn });
    }
    let ready = b.kind != Kind::Open || b.can_open;
    for (id, r) in buttons(w) {
        let hot = b.hover == id;
        if id == B_OPEN && ready {
            c.fill(r, 6.0, col(ar, ag, ab, if hot { 0.88 } else { 1.0 }));
            c.text(&b.verb, &bold, r, col(or, og, ob, 1.0));
        } else {
            c.fill(r, 6.0, if hot && (id == B_CANCEL || ready) { btn_hot } else { btn });
            c.stroke(r, 6.0, line, 1.0);
            c.text(if id == B_OPEN { &b.verb } else { "Cancel" }, &center, r, if id == B_OPEN { sub } else { text });
        }
    }
}

unsafe extern "system" fn bar_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_PAINT => paint(h),
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEMOVE | 0x02A3 => {
            let now = if m == WM_MOUSEMOVE { hit(h, lp) } else { 0 };
            let changed = BAR.with(|b| {
                let mut b = b.borrow_mut();
                std::mem::replace(&mut b.hover, now) != now
            });
            if m == WM_MOUSEMOVE {
                let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
            }
            if changed {
                redraw(h.0 as isize);
            }
        }
        WM_LBUTTONUP => match hit(h, lp) {
            B_OPEN => press_ok(),
            B_TYPE => choose_type(h),
            B_CANCEL => {
                cancel();
            }
            _ => {}
        },
        MSG_DELIVER => on_deliver(h),
        // The automatic test chooses a type without a menu.
        #[cfg(debug_assertions)]
        MSG_TEST_TYPE => apply_type(h, wp.0),
        MSG_FOCUS => {
            let e = BAR.with(|b| b.borrow().edit);
            if e != 0 {
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(hw(e)));
            }
        }
        // Typing takes the warning away.
        WM_COMMAND if (wp.0 >> 16) as u32 == EN_CHANGE => {
            let had = BAR.with(|b| b.try_borrow_mut().is_ok_and(|mut b| !std::mem::take(&mut b.note).is_empty()));
            if had {
                redraw(h.0 as isize);
            }
        }
        WM_CTLCOLOREDIT => {
            use windows::Win32::Graphics::Gdi::{SetBkColor, SetDCBrushColor, SetTextColor, GetStockObject, DC_BRUSH, HDC};
            let dc = HDC(wp.0 as *mut c_void);
            let (bg, fg) = if crate::app_frame::want_dark() { (0x003F_3938, 0x00F9_F6F5) } else { (0x00FF_FFFF, 0x0022_1A16) };
            SetTextColor(dc, COLORREF(fg));
            SetBkColor(dc, COLORREF(bg));
            SetDCBrushColor(dc, COLORREF(bg));
            return LRESULT(GetStockObject(DC_BRUSH).0 as isize);
        }
        WM_DESTROY => {
            let f = BAR.with(|b| b.try_borrow_mut().map(|mut b| std::mem::take(&mut b.font)).unwrap_or(0));
            if f != 0 {
                let _ = windows::Win32::Graphics::Gdi::DeleteObject(windows::Win32::Graphics::Gdi::HGDIOBJ(f as *mut c_void));
            }
        }
        MSG_CANCEL => {
            let frame = BAR.with(|b| b.borrow().frame);
            let _ = DestroyWindow(hw(frame));
        }
        WM_TIMER if wp.0 == T_WATCH => {
            let d = hw(DIALOG.load(Ordering::Relaxed));
            let frame = hw(BAR.with(|b| b.borrow().frame));
            if d.0.is_null() || BUSY.with(|b| b.get()) {
                return LRESULT(0);
            }
            if !dialog_open(d) {
                // The app closed its dialog (its tab or window went away).
                let _ = DestroyWindow(frame);
            } else if GetForegroundWindow() == d {
                // Clicking the waiting app activates its hidden dialog; show the picker instead.
                to_front(frame);
            }
        }
        _ => return DefWindowProcW(h, m, wp, lp),
    }
    LRESULT(0)
}
