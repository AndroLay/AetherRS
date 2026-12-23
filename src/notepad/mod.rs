//! AetherRS Notepad (`aethernotepad.exe`).
//! Lightweight Win11 Mica multi-tab Notepad with File/Edit/View menus, Find & Replace,
//! Word Wrap, Zoom, UTF-8/UTF-8 BOM/UTF-16 LE encoding support, CRLF/LF preservation,
//! live Ln/Col/chars status bar, drag-and-drop, and single-instance tab handoff.

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, ClientToScreen, CreateCompatibleDC, CreateDIBSection, CreateFontW,
    CreateSolidBrush, DeleteDC, DeleteObject, EndPaint, InvalidateRect, SelectObject, SetBkColor,
    SetTextColor, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DIB_RGB_COLORS, HBRUSH, HDC, HFONT, HGDIOBJ, OUT_TT_PRECIS, PAINTSTRUCT,
    SRCCOPY,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::Globalization::{MultiByteToWideChar, WideCharToMultiByte, CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
use windows::Win32::UI::Controls::{EM_SETCUEBANNER, MARGINS, SetWindowTheme, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_CONTROL, VK_ESCAPE,
    VK_F3, VK_F5, VK_MENU, VK_RETURN, VK_SHIFT, VK_TAB,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryFileW, ExtractIconExW, FileOpenDialog, FileSaveDialog,
    IFileOpenDialog, IFileSaveDialog, HDROP, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::aether_settings::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, menu_theme, restore_window, save_window, settings_msg, want_dark};
use crate::wide::{pcw, to_wide_z};

const CLASS: &str = "AetherRSNotepad";
const COPY_OPEN_TAG: usize = 0x4E50_4F50; // "NPOP"
const ID_EDITOR: usize = 101;
const ID_FIND_EDIT: usize = 102;
const ID_REPL_EDIT: usize = 103;

// Menu command IDs
const CMD_NEW_TAB: usize = 1001;
const CMD_OPEN: usize = 1002;
const CMD_SAVE: usize = 1003;
const CMD_SAVE_AS: usize = 1004;
const CMD_CLOSE_TAB: usize = 1005;
const CMD_EXIT: usize = 1006;
const CMD_UNDO: usize = 1101;
const CMD_CUT: usize = 1102;
const CMD_COPY: usize = 1103;
const CMD_PASTE: usize = 1104;
const CMD_SELECT_ALL: usize = 1105;
const CMD_FIND: usize = 1106;
const CMD_REPLACE: usize = 1107;
const CMD_TIMEDATE: usize = 1108;
const CMD_GOTO: usize = 1109;
const CMD_WRAP: usize = 1201;
const CMD_ZOOM_IN: usize = 1202;
const CMD_ZOOM_OUT: usize = 1203;
const CMD_ZOOM_RESET: usize = 1204;
const CMD_EOL_CRLF: usize = 1205;
const CMD_EOL_LF: usize = 1206;

const EM_GETSEL: u32 = 0x00B0;
const EM_SETSEL: u32 = 0x00B1;
const EM_LINEFROMCHAR: u32 = 0x00C9;
const EM_GETLINECOUNT: u32 = 0x00BA;
const EM_GETLINE: u32 = 0x00C4;
const EM_LINEINDEX: u32 = 0x00BB;
const EM_SCROLLCARET: u32 = 0x00B7;
const EM_SETLIMITTEXT: u32 = 0x00C5;
const EM_REPLACESEL: u32 = 0x00C2;
const EM_UNDO: u32 = 0x00C7;

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let (r, g, b) = crate::app_frame::adaptive_accent(want_dark());
    rgba(r, g, b, 1.0)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    /// System code page (CP_ACP), used for files that are not valid UTF-8 or UTF-16.
    Ansi,
}

impl Encoding {
    fn label(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Bom => "UTF-8 with BOM",
            Encoding::Utf16Le => "UTF-16 LE",
            Encoding::Utf16Be => "UTF-16 BE",
            Encoding::Ansi => "ANSI",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Eol {
    Crlf,
    Lf,
    Cr,
}

impl Eol {
    fn label(self) -> &'static str {
        match self {
            Eol::Crlf => "Windows (CRLF)",
            Eol::Lf => "Unix (LF)",
            Eol::Cr => "Old Mac (CR)",
        }
    }
}

struct TabDoc {
    path: Option<PathBuf>,
    /// Stored with `\r\n` for Win32 EDIT compatibility.
    text: String,
    dirty: bool,
    encoding: Encoding,
    eol: Eol,
    sel_start: u32,
    sel_end: u32,
}

impl TabDoc {
    fn empty() -> Self {
        Self {
            path: None,
            text: String::new(),
            dirty: false,
            encoding: Encoding::Utf8,
            eol: Eol::Crlf,
            sel_start: 0,
            sel_end: 0,
        }
    }

    fn title(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".into())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    None,
    Tab(usize),
    CloseTab(usize),
    AddTab,
    Menu(u8), // 0=File, 1=Edit, 2=View
    FindNext,
    FindPrev,
    ReplOne,
    ReplAll,
    FindClose,
    FindCase,
    FindWord,
    FindAround,
}

struct AppState {
    hwnd: HWND,
    editor: HWND,
    find_edit: HWND,
    repl_edit: HWND,
    edit_font: HFONT,
    ui_font: HFONT,
    edit_brush: HBRUSH,
    find_brush: HBRUSH,
    dark: bool,
    accent: Color,
    scale: f32,
    w: f32,
    h: f32,
    tabs: Vec<TabDoc>,
    active: usize,
    word_wrap: bool,
    zoom_pct: i32,
    find_open: bool,
    replace_open: bool,
    find_status: String,
    find_opts: FindOpts,
    ln: usize,
    col: usize,
    char_count: usize,
    hover: Hit,
    hits: Vec<(Rect, Hit)>,
    suppress_change: bool,
    tracking: bool,
    persist_session: bool,
    msg_settings: u32,
}

impl Drop for AppState {
    fn drop(&mut self) {
        for obj in [
            HGDIOBJ(self.edit_font.0),
            HGDIOBJ(self.ui_font.0),
            HGDIOBJ(self.edit_brush.0),
            HGDIOBJ(self.find_brush.0),
        ] {
            if !obj.0.is_null() {
                let _ = unsafe { DeleteObject(obj) };
            }
        }
    }
}

thread_local! {
    static STATE: RefCell<Option<Box<AppState>>> = const { RefCell::new(None) };
    /// Last colors given to the find and editor boxes: (window, text, background, brush).
    static EDIT_LOOK: std::cell::Cell<[(isize, u32, u32, isize); 2]> = const { std::cell::Cell::new([(0, 0, 0, 0); 2]) };
}

/// Decodes file bytes. Bytes are never replaced silently: anything that is not valid
/// UTF-8 or UTF-16 is read as ANSI, which saves back to the same bytes.
fn decode_bytes(raw: &[u8]) -> (String, Encoding, Eol) {
    let utf16 = |body: &[u8], be: bool| -> Option<String> {
        if body.len() % 2 != 0 {
            return None;
        }
        let units: Vec<u16> = body
            .chunks_exact(2)
            .map(|c| if be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) })
            .collect();
        String::from_utf16(&units).ok()
    };
    let decoded = if let Some(body) = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        std::str::from_utf8(body).ok().map(|s| (s.to_string(), Encoding::Utf8Bom))
    } else if let Some(body) = raw.strip_prefix(&[0xFF, 0xFE]) {
        utf16(body, false).map(|s| (s, Encoding::Utf16Le))
    } else if let Some(body) = raw.strip_prefix(&[0xFE, 0xFF]) {
        utf16(body, true).map(|s| (s, Encoding::Utf16Be))
    } else {
        std::str::from_utf8(raw).ok().map(|s| (s.to_string(), Encoding::Utf8))
    };
    let (decoded, enc) = decoded.unwrap_or_else(|| (ansi_to_string(raw), Encoding::Ansi));
    // The dominant line ending is kept on save; minority line endings are normalized to it.
    let (mut crlf, mut lf, mut cr) = (0usize, 0usize, 0usize);
    let bytes = decoded.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'\n' {
            if i > 0 && bytes[i - 1] == b'\r' { crlf += 1 } else { lf += 1 }
        } else if b == b'\r' && bytes.get(i + 1) != Some(&b'\n') {
            cr += 1;
        }
    }
    // Ties go to CRLF, the Windows default; files with no line breaks are saved as CRLF.
    let eol = if crlf >= lf && crlf >= cr {
        Eol::Crlf
    } else if lf >= cr {
        Eol::Lf
    } else {
        Eol::Cr
    };
    // Normalize to \r\n for Win32 EDIT.
    let norm = decoded.replace("\r\n", "\n").replace('\r', "\n").replace('\n', "\r\n");
    (norm, enc, eol)
}

fn ansi_to_string(raw: &[u8]) -> String {
    if raw.is_empty() {
        return String::new();
    }
    // Each byte yields at most one UTF-16 unit, so a buffer of raw.len() is enough.
    let mut wide = vec![0u16; raw.len()];
    let n = unsafe { MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), raw, Some(&mut wide)) };
    if n <= 0 {
        return String::from_utf8_lossy(raw).into_owned();
    }
    String::from_utf16_lossy(&wide[..n as usize])
}

/// Returns None when a character has no ANSI form, so the caller can keep the text intact.
fn ansi_from_str(text: &str) -> Option<Vec<u8>> {
    let wide: Vec<u16> = text.encode_utf16().collect();
    if wide.is_empty() {
        return Some(Vec::new());
    }
    let mut out = vec![0u8; wide.len() * 2];
    let mut used = windows::core::BOOL(0);
    let n = unsafe {
        WideCharToMultiByte(CP_ACP, 0, &wide, Some(&mut out), windows::core::PCSTR::null(), Some(&mut used as *mut windows::core::BOOL))
    };
    if n <= 0 || used.0 != 0 {
        return None;
    }
    out.truncate(n as usize);
    Some(out)
}

/// Encodes the text for saving and returns the encoding actually used. ANSI falls back to
/// UTF-8 when the text has characters that ANSI cannot hold.
fn encode_text(text_crlf: &str, enc: Encoding, eol: Eol) -> (Vec<u8>, Encoding) {
    let normalized = match eol {
        Eol::Crlf => text_crlf.to_string(),
        Eol::Lf => text_crlf.replace("\r\n", "\n"),
        Eol::Cr => text_crlf.replace("\r\n", "\r"),
    };
    let utf16 = |bom: [u8; 2], be: bool| {
        let mut out = bom.to_vec();
        for u in normalized.encode_utf16() {
            out.extend_from_slice(&if be { u.to_be_bytes() } else { u.to_le_bytes() });
        }
        out
    };
    match enc {
        Encoding::Utf8 => (normalized.clone().into_bytes(), Encoding::Utf8),
        Encoding::Utf8Bom => {
            let mut out = vec![0xEF, 0xBB, 0xBF];
            out.extend_from_slice(normalized.as_bytes());
            (out, Encoding::Utf8Bom)
        }
        Encoding::Utf16Le => (utf16([0xFF, 0xFE], false), Encoding::Utf16Le),
        Encoding::Utf16Be => (utf16([0xFE, 0xFF], true), Encoding::Utf16Be),
        Encoding::Ansi => match ansi_from_str(&normalized) {
            Some(bytes) => (bytes, Encoding::Ansi),
            None => (normalized.clone().into_bytes(), Encoding::Utf8),
        },
    }
}

/// Saves through a temporary file in the same folder and swaps it in with ReplaceFileW, which keeps
/// the target's attributes, ACLs and alternate streams. Symlinks are resolved first so the link keeps
/// pointing at the same file. A file with other hard links is written in place, because a swap would
/// leave the other links on the old content. If the swap is refused (read-only folder, network share)
/// the file is also written in place. The temp file never outlives the call.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let target = match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => std::fs::canonicalize(path)?,
        _ => path.to_path_buf(),
    };
    if !target.exists() || hard_link_count(&target) > 1 {
        return std::fs::write(&target, bytes);
    }
    let mut tmp = target.as_os_str().to_owned();
    tmp.push(".tmp-save");
    let tmp = PathBuf::from(tmp);
    if let Err(e) = std::fs::write(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        // Only a folder that refuses new files justifies writing in place. On a full disk that would
        // empty the original first and then fail.
        if e.kind() != std::io::ErrorKind::PermissionDenied {
            return Err(e);
        }
        return std::fs::write(&target, bytes);
    }
    let swapped = replace_file(&target, &tmp);
    let _ = std::fs::remove_file(&tmp);
    match swapped {
        Ok(()) => Ok(()),
        Err(_) => std::fs::write(&target, bytes),
    }
}

fn replace_file(target: &Path, replacement: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let wide = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain(std::iter::once(0)).collect() };
    let t = wide(target);
    let r = wide(replacement);
    unsafe {
        windows::Win32::Storage::FileSystem::ReplaceFileW(
            windows::core::PCWSTR(t.as_ptr()),
            windows::core::PCWSTR(r.as_ptr()),
            windows::core::PCWSTR::null(),
            windows::Win32::Storage::FileSystem::REPLACE_FILE_FLAGS(0),
            None,
            None,
        )
    }
    .map_err(std::io::Error::other)
}

/// Number of directory entries pointing at the file; 1 when it cannot be read.
fn hard_link_count(path: &Path) -> u32 {
    use std::os::windows::io::AsRawHandle;
    let Ok(file) = std::fs::File::open(path) else { return 1 };
    let mut info = windows::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION::default();
    let handle = windows::Win32::Foundation::HANDLE(file.as_raw_handle());
    match unsafe { windows::Win32::Storage::FileSystem::GetFileInformationByHandle(handle, &mut info) } {
        Ok(()) => info.nNumberOfLinks,
        Err(_) => 1,
    }
}

/// Selection as UTF-16 unit offsets (start, end).
/// Request from an AI agent or script (crate::agent), handled between messages.
const MSG_AGENT: u32 = WM_APP + 0x61;

impl AppState {
    /// What agents can ask: `read` the open text with the selection, `insert` at the selection (Ctrl+Z undoes it),
    /// or `goto` a line.
    fn agent(&mut self, q: &crate::agent::json::Json) -> Result<crate::agent::json::Json, String> {
        use crate::agent::json::Json;
        self.sync_active_from_editor();
        match q.get("cmd").str().unwrap_or("") {
            "read" => {
                let i = q.get("tab").int().unwrap_or(self.active as i64);
                let d = usize::try_from(i).ok().and_then(|i| self.tabs.get(i)).ok_or_else(|| format!("There is no tab {i}"))?;
                let text = d.text.replace("\r\n", "\n");
                let units: Vec<u16> = d.text.encode_utf16().collect();
                let (a, b) = ((d.sel_start as usize).min(units.len()), (d.sel_end as usize).min(units.len()));
                let from = q.get("start").int().unwrap_or(0).max(0) as usize;
                let max = q.get("max").int().unwrap_or(4000).clamp(1, 200_000) as usize;
                let part: String = text.chars().skip(from).take(max).collect();
                let tabs: Vec<Json> = self
                    .tabs
                    .iter()
                    .enumerate()
                    .map(|(n, t)| {
                        Json::obj([
                            ("tab", (n as i64).into()),
                            ("file", t.path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| t.title()).into()),
                            ("unsaved", t.dirty.into()),
                            ("active", (n == self.active).into()),
                        ])
                    })
                    .collect();
                Ok(Json::obj([
                    ("tabs", Json::Arr(tabs)),
                    ("length", (text.chars().count() as i64).into()),
                    ("selection", String::from_utf16_lossy(&units[a.min(b)..b.max(a)]).replace("\r\n", "\n").into()),
                    ("text", part.into()),
                ]))
            }
            "insert" => {
                let t = q.get("text").str().ok_or("Text is needed")?.replace("\r\n", "\n").replace('\n', "\r\n");
                if t.contains('\0') {
                    return Err("The text has a zero character".to_string());
                }
                let w = to_wide_z(&t);
                // SAFETY: NUL-terminated text that lives for the call; WPARAM 1 = can be undone.
                unsafe { SendMessageW(self.editor, EM_REPLACESEL, Some(WPARAM(1)), Some(LPARAM(w.as_ptr() as isize))) };
                self.tabs[self.active].dirty = true;
                self.sync_active_from_editor();
                self.update_title();
                self.update_caret_stats();
                let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
                Ok(Json::obj([("inserted", (t.replace("\r\n", "\n").chars().count() as i64).into()), ("file", self.tabs[self.active].title().into())]))
            }
            "goto" => {
                let line = q.get("line").int().unwrap_or(1).max(1) as usize;
                // SAFETY: messages to our own edit control.
                unsafe {
                    let n = SendMessageW(self.editor, EM_GETLINECOUNT, None, None).0.max(1) as usize;
                    let at = SendMessageW(self.editor, EM_LINEINDEX, Some(WPARAM(goto_line_index(line, n))), None).0;
                    let _ = SendMessageW(self.editor, EM_SETSEL, Some(WPARAM(at.max(0) as usize)), Some(LPARAM(at)));
                    let _ = SendMessageW(self.editor, EM_SCROLLCARET, None, None);
                }
                self.sync_active_from_editor();
                self.update_caret_stats();
                Ok(Json::obj([("line", (self.ln as i64).into())]))
            }
            other => Err(format!("Unknown request '{other}'")),
        }
    }
}

fn editor_sel(ed: HWND) -> (usize, usize) {
    let mut s0 = 0u32;
    let mut s1 = 0u32;
    unsafe {
        let _ = SendMessageW(
            ed,
            EM_GETSEL,
            Some(WPARAM(&mut s0 as *mut u32 as usize)),
            Some(LPARAM(&mut s1 as *mut u32 as isize)),
        );
    }
    (s0 as usize, s1 as usize)
}

/// Number of characters in UTF-16 text: a surrogate pair counts once.
fn count_chars(units: &[u16]) -> usize {
    units.iter().filter(|&&u| !(0xDC00..=0xDFFF).contains(&u)).count()
}

/// Zero-based line for a one-based Go To Line number, clamped to the last line.
/// Zero and bad input map to the first line.
fn goto_line_index(line1: usize, line_count: usize) -> usize {
    line1.saturating_sub(1).min(line_count.saturating_sub(1))
}

/// Case-folded form of one UTF-16 unit. Surrogate halves stay as they are, so they never match each other by accident.
fn fold_unit(u: u16) -> u32 {
    match char::from_u32(u as u32) {
        Some(c) => c.to_lowercase().next().unwrap_or(c) as u32,
        None => u as u32,
    }
}

/// Switches in the find bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FindOpts {
    case: bool,
    word: bool,
    /// Go on at the other end of the text.
    around: bool,
}

const FIND_VALUE: &str = "NotepadFind";

impl FindOpts {
    fn from_bits(b: u32) -> Self {
        FindOpts { case: b & 1 != 0, word: b & 2 != 0, around: b & 4 == 0 }
    }

    fn bits(self) -> u32 {
        self.case as u32 | (self.word as u32) << 1 | (!self.around as u32) << 2
    }
}

fn same_units(a: &[u16], b: &[u16], case: bool) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(&x, &y)| x == y || (!case && fold_unit(x) == fold_unit(y)))
}

fn is_word_unit(u: u16) -> bool {
    // Halves of a surrogate pair (rare letters, emoji) count as part of a word, so a pair is never cut.
    (0xD800..=0xDFFF).contains(&u) || char::from_u32(u as u32).is_some_and(|c| c.is_alphanumeric() || c == '_')
}

/// Nothing that belongs to a word directly before or after `at..end`.
fn stands_alone(text: &[u16], at: usize, end: usize) -> bool {
    let joins = |a: usize, b: usize| is_word_unit(text[a]) && is_word_unit(text[b]);
    !(at > 0 && at < text.len() && joins(at - 1, at)) && !(end > 0 && end < text.len() && joins(end - 1, end))
}

/// Start positions of every match, overlapping ones included.
fn find_all(text: &[u16], q: &[u16], o: FindOpts) -> Vec<usize> {
    if q.is_empty() || q.len() > text.len() {
        return Vec::new();
    }
    (0..=text.len() - q.len())
        .filter(|&i| same_units(&text[i..i + q.len()], q, o.case) && (!o.word || stands_alone(text, i, i + q.len())))
        .collect()
}

/// Replaces the non-overlapping matches in one pass, so the replacement is never matched again.
fn replace_all_units(text: &[u16], q: &[u16], repl: &[u16], o: FindOpts) -> (Vec<u16>, usize) {
    let mut out = Vec::with_capacity(text.len());
    let mut at = 0;
    let mut count = 0;
    for h in find_all(text, q, o) {
        if h < at {
            continue;
        }
        out.extend_from_slice(&text[at..h]);
        out.extend_from_slice(repl);
        at = h + q.len();
        count += 1;
    }
    out.extend_from_slice(&text[at..]);
    (out, count)
}

fn read_edit_text(edit: HWND) -> String {
    if edit.0.is_null() {
        return String::new();
    }
    let len = unsafe { GetWindowTextLengthW(edit) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize + 1];
    let got = unsafe { GetWindowTextW(edit, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..got])
}

fn take_cotask_pwstr(p: PWSTR) -> String {
    if p.0.is_null() {
        return String::new();
    }
    unsafe {
        let mut n = 0usize;
        while *p.0.add(n) != 0 {
            n += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p.0, n));
        CoTaskMemFree(Some(p.0 as *const c_void));
        s
    }
}

/// Opaque-alpha paint subclass for Win32 `EDIT` children over DWM Mica.
unsafe extern "system" fn opaque_edit_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let prev = GetWindowLongPtrW(h, GWLP_USERDATA);
    if msg == WM_PAINT {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(h, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(h, &mut rc);
        let (w, hh) = (rc.right.max(1), rc.bottom.max(1));
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -hh,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mem = CreateCompatibleDC(Some(dc));
        let mut bits = std::ptr::null_mut();
        if !mem.is_invalid() {
            if let Ok(bmp) = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
                let old = SelectObject(mem, HGDIOBJ(bmp.0));
                CallWindowProcW(
                    std::mem::transmute::<isize, WNDPROC>(prev),
                    h,
                    WM_PRINTCLIENT,
                    WPARAM(mem.0 as usize),
                    LPARAM(PRF_CLIENT as isize),
                );
                crate::app_frame::draw_cue(h, mem);
                if !bits.is_null() {
                    let px = std::slice::from_raw_parts_mut(bits as *mut u32, (w * hh) as usize);
                    for p in px.iter_mut() {
                        *p |= 0xFF00_0000;
                    }
                }
                let _ = BitBlt(dc, 0, 0, w, hh, Some(mem), 0, 0, SRCCOPY);
                SelectObject(mem, old);
                let _ = DeleteObject(HGDIOBJ(bmp.0));
            }
            let _ = DeleteDC(mem);
        }
        let _ = EndPaint(h, &ps);
        return LRESULT(0);
    }
    let res = CallWindowProcW(std::mem::transmute::<isize, WNDPROC>(prev), h, msg, wp, lp);
    crate::app_frame::after_edit(h, msg, wp);
    // Typing arrives as EN_CHANGE; this is for moving the caret.
    if matches!(msg, WM_KEYUP | WM_LBUTTONUP) && GetDlgCtrlID(h) as usize == ID_EDITOR {
        STATE.with(|c| {
            if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|b| b.as_mut()) {
                st.refresh_caret_stats();
            }
        });
    }
    res
}

fn make_font(face: &str, pt: f32, scale: f32) -> HFONT {
    let fw = to_wide_z(face);
    unsafe {
        CreateFontW(
            -((pt * scale).round() as i32),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_TT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            pcw(&fw),
        )
    }
}

impl AppState {
    fn editor_top_dip(&self) -> f32 {
        let base = 70.0; // tab strip (38) + menu strip (32)
        if !self.find_open {
            base
        } else if self.replace_open {
            base + 74.0
        } else {
            base + 40.0
        }
    }

    fn rebuild_brushes_and_fonts(&mut self) {
        EDIT_LOOK.with(|l| l.set([(0, 0, 0, 0); 2])); // the old brushes are about to go
        if !self.edit_font.0.is_null() {
            let _ = unsafe { DeleteObject(HGDIOBJ(self.edit_font.0)) };
        }
        if !self.ui_font.0.is_null() {
            let _ = unsafe { DeleteObject(HGDIOBJ(self.ui_font.0)) };
        }
        if !self.edit_brush.0.is_null() {
            let _ = unsafe { DeleteObject(HGDIOBJ(self.edit_brush.0)) };
        }
        if !self.find_brush.0.is_null() {
            let _ = unsafe { DeleteObject(HGDIOBJ(self.find_brush.0)) };
        }
        let pt = 14.0 * (self.zoom_pct as f32 / 100.0);
        self.edit_font = make_font("Consolas", pt, self.scale);
        self.ui_font = make_font("Segoe UI", 13.0, self.scale);
        self.edit_brush = unsafe {
            CreateSolidBrush(if self.dark { COLORREF(0x0022_1F1E) } else { COLORREF(0x00FF_FFFF) })
        };
        self.find_brush = unsafe {
            CreateSolidBrush(if self.dark { COLORREF(0x002B_2827) } else { COLORREF(0x00F6_F6F8) })
        };
        unsafe {
            if !self.editor.0.is_null() {
                let _ = SendMessageW(self.editor, WM_SETFONT, Some(WPARAM(self.edit_font.0 as usize)), Some(LPARAM(1)));
            }
            if !self.find_edit.0.is_null() {
                let _ = SendMessageW(self.find_edit, WM_SETFONT, Some(WPARAM(self.ui_font.0 as usize)), Some(LPARAM(1)));
            }
            if !self.repl_edit.0.is_null() {
                let _ = SendMessageW(self.repl_edit, WM_SETFONT, Some(WPARAM(self.ui_font.0 as usize)), Some(LPARAM(1)));
            }
        }
    }

    fn create_editor_control(&mut self) {
        let saved_text = if !self.editor.0.is_null() {
            let t = read_edit_text(self.editor);
            let _ = unsafe { DestroyWindow(self.editor) };
            self.editor = HWND::default();
            Some(t)
        } else {
            None
        };
        let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
        let cls = to_wide_z("EDIT");
        let empty = to_wide_z("");
        let mut style = WS_CHILD
            | WS_VISIBLE
            | WS_VSCROLL
            | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_NOHIDESEL | ES_WANTRETURN) as u32);
        if !self.word_wrap {
            style |= WS_HSCROLL | WINDOW_STYLE(ES_AUTOHSCROLL as u32);
        }
        let ed = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                pcw(&cls),
                pcw(&empty),
                style,
                0,
                0,
                100,
                100,
                Some(self.hwnd),
                Some(HMENU(ID_EDITOR as *mut c_void)),
                Some(inst.into()),
                None,
            )
        }
        .unwrap_or_default();
        self.editor = ed;
        if !ed.0.is_null() {
            let theme_w = to_wide_z(if self.dark { "DarkMode_Explorer" } else { "Explorer" });
            unsafe {
                let _ = SetWindowTheme(ed, pcw(&theme_w), PCWSTR::null());
                let _ = SendMessageW(ed, WM_SETFONT, Some(WPARAM(self.edit_font.0 as usize)), Some(LPARAM(1)));
                let _ = SendMessageW(ed, EM_SETLIMITTEXT, Some(WPARAM(0)), Some(LPARAM(0)));
                let old = SetWindowLongPtrW(ed, GWLP_WNDPROC, opaque_edit_proc as *const () as isize);
                SetWindowLongPtrW(ed, GWLP_USERDATA, old);
            }
            self.suppress_change = true;
            let txt = saved_text.unwrap_or_else(|| self.tabs[self.active].text.clone());
            let tw = to_wide_z(&txt);
            let _ = unsafe { SetWindowTextW(ed, pcw(&tw)) };
            self.suppress_change = false;
            self.layout_children();
            self.update_caret_stats();
        }
    }

    fn layout_children(&self) {
        let s = self.scale;
        let top_dip = self.editor_top_dip();
        let bot_dip = 28.0;
        let ed_y = (top_dip * s).round() as i32;
        let ed_h = ((self.h - top_dip - bot_dip).max(40.0) * s).round() as i32;
        let pw = (self.w * s).round() as i32;
        if !self.editor.0.is_null() {
            let _ = unsafe { MoveWindow(self.editor, 0, ed_y, pw, ed_h, true) };
        }
        let show_f = if self.find_open { SW_SHOW } else { SW_HIDE };
        let show_r = if self.find_open && self.replace_open { SW_SHOW } else { SW_HIDE };
        if !self.find_edit.0.is_null() {
            unsafe {
                let _ = MoveWindow(
                    self.find_edit,
                    (18.0 * s).round() as i32,
                    (78.0 * s).round() as i32,
                    (230.0 * s).round() as i32,
                    (22.0 * s).round() as i32,
                    true,
                );
                let _ = ShowWindow(self.find_edit, show_f);
            }
        }
        if !self.repl_edit.0.is_null() {
            unsafe {
                let _ = MoveWindow(
                    self.repl_edit,
                    (18.0 * s).round() as i32,
                    (112.0 * s).round() as i32,
                    (230.0 * s).round() as i32,
                    (22.0 * s).round() as i32,
                    true,
                );
                let _ = ShowWindow(self.repl_edit, show_r);
            }
        }
    }

    fn sync_active_from_editor(&mut self) {
        if self.editor.0.is_null() || self.active >= self.tabs.len() {
            return;
        }
        let mut s0 = 0u32;
        let mut s1 = 0u32;
        unsafe {
            let _ = SendMessageW(
                self.editor,
                EM_GETSEL,
                Some(WPARAM(&mut s0 as *mut u32 as usize)),
                Some(LPARAM(&mut s1 as *mut u32 as isize)),
            );
        }
        self.tabs[self.active].text = read_edit_text(self.editor);
        self.tabs[self.active].sel_start = s0;
        self.tabs[self.active].sel_end = s1;
    }

    fn load_active_into_editor(&mut self) {
        if self.editor.0.is_null() || self.active >= self.tabs.len() {
            return;
        }
        self.suppress_change = true;
        let tw = to_wide_z(&self.tabs[self.active].text);
        let s0 = self.tabs[self.active].sel_start as usize;
        let s1 = self.tabs[self.active].sel_end as isize;
        unsafe {
            let _ = SetWindowTextW(self.editor, pcw(&tw));
            let _ = SendMessageW(self.editor, EM_SETSEL, Some(WPARAM(s0)), Some(LPARAM(s1)));
            let _ = SendMessageW(self.editor, EM_SCROLLCARET, Some(WPARAM(0)), Some(LPARAM(0)));
        }
        self.suppress_change = false;
        self.update_title();
        self.update_caret_stats();
    }

    fn update_title(&self) {
        let doc = &self.tabs[self.active];
        let star = if doc.dirty { "*" } else { "" };
        let title = to_wide_z(&format!("{star}{} - Notepad", doc.title()));
        let _ = unsafe { SetWindowTextW(self.hwnd, pcw(&title)) };
    }

    fn update_caret_stats(&mut self) {
        if self.editor.0.is_null() {
            return;
        }
        let mut s0 = 0u32;
        let mut s1 = 0u32;
        unsafe {
            let _ = SendMessageW(
                self.editor,
                EM_GETSEL,
                Some(WPARAM(&mut s0 as *mut u32 as usize)),
                Some(LPARAM(&mut s1 as *mut u32 as isize)),
            );
            let line = SendMessageW(self.editor, EM_LINEFROMCHAR, Some(WPARAM(s1 as usize)), Some(LPARAM(0))).0 as usize;
            let idx = SendMessageW(self.editor, EM_LINEINDEX, Some(WPARAM(line)), Some(LPARAM(0))).0 as usize;
            self.ln = line + 1;
            // The column counts characters, not UTF-16 units, so an emoji is one column.
            // Only the caret's own line is read, which keeps this cheap on long files.
            let room = (s1 as usize).saturating_sub(idx).min(u16::MAX as usize - 1);
            let mut text = vec![0u16; room + 1];
            text[0] = room as u16; // EM_GETLINE reads the size of the buffer from its first unit
            let got = if room == 0 {
                0
            } else {
                SendMessageW(self.editor, EM_GETLINE, Some(WPARAM(line)), Some(LPARAM(text.as_mut_ptr() as isize))).0 as usize
            };
            self.col = count_chars(&text[..got.min(room)]) + 1;
            self.char_count = GetWindowTextLengthW(self.editor).max(0) as usize;
        }
    }

    /// The same, repainting the status bar only when a number in it changed.
    fn refresh_caret_stats(&mut self) {
        let old = (self.ln, self.col, self.char_count);
        self.update_caret_stats();
        if old != (self.ln, self.col, self.char_count) {
            let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
        }
    }

    fn switch_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() || idx == self.active {
            return;
        }
        self.sync_active_from_editor();
        self.active = idx;
        self.load_active_into_editor();
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn new_tab(&mut self) {
        self.sync_active_from_editor();
        self.tabs.push(TabDoc::empty());
        self.active = self.tabs.len() - 1;
        self.load_active_into_editor();
        let _ = unsafe { SetFocus(Some(self.editor)) };
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn open_path(&mut self, path: &Path) {
        // Focus existing tab if already open.
        if let Some(i) = self.tabs.iter().position(|t| t.path.as_deref() == Some(path)) {
            self.switch_tab(i);
            return;
        }
        let Ok(raw) = std::fs::read(path) else { return };
        let (text, encoding, eol) = decode_bytes(&raw);
        let doc = TabDoc {
            path: Some(path.to_path_buf()),
            text,
            dirty: false,
            encoding,
            eol,
            sel_start: 0,
            sel_end: 0,
        };
        self.sync_active_from_editor();
        // Reuse the initial empty untitled tab if untouched.
        if self.tabs.len() == 1 && self.tabs[0].path.is_none() && !self.tabs[0].dirty && self.tabs[0].text.is_empty() {
            self.tabs[0] = doc;
            self.active = 0;
        } else {
            self.tabs.push(doc);
            self.active = self.tabs.len() - 1;
        }
        self.load_active_into_editor();
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn save_active(&mut self, force_dialog: bool) -> bool {
        self.sync_active_from_editor();
        let target = if !force_dialog {
            self.tabs[self.active].path.clone()
        } else {
            None
        };
        let path = match target {
            Some(p) => p,
            None => {
                let Some(p) = pick_save_file(self.hwnd, &self.tabs[self.active].title()) else {
                    return false;
                };
                p
            }
        };
        let doc = &mut self.tabs[self.active];
        let (bytes, used) = encode_text(&doc.text, doc.encoding, doc.eol);
        if write_atomic(&path, &bytes).is_ok() {
            doc.path = Some(path);
            doc.dirty = false;
            doc.encoding = used;
            self.update_title();
            let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
            true
        } else {
            false
        }
    }

    fn confirm_close_tab(&mut self, idx: usize) -> bool {
        if idx == self.active {
            self.sync_active_from_editor();
        }
        if !self.tabs[idx].dirty {
            return true;
        }
        let msg = to_wide_z(&format!("Do you want to save changes to {}?", self.tabs[idx].title()));
        let cap = to_wide_z("Notepad");
        let r = unsafe { MessageBoxW(Some(self.hwnd), pcw(&msg), pcw(&cap), MB_YESNOCANCEL | MB_ICONWARNING) };
        if r == IDYES {
            let prev = self.active;
            self.active = idx;
            let ok = self.save_active(false);
            self.active = prev;
            ok
        } else {
            r == IDNO
        }
    }

    fn close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() || !self.confirm_close_tab(idx) {
            return;
        }
        self.tabs.remove(idx);
        if self.tabs.is_empty() {
            let _ = unsafe { PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            return;
        }
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        }
        self.load_active_into_editor();
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn find_step(&mut self, forward: bool) {
        let q = read_edit_text(self.find_edit);
        if q.is_empty() {
            self.find_status.clear();
            let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
            return;
        }
        let text = read_edit_text(self.editor);
        let t_u16: Vec<u16> = text.encode_utf16().collect();
        let q_u16: Vec<u16> = q.encode_utf16().collect();
        if q_u16.is_empty() || q_u16.len() > t_u16.len() {
            self.find_status = "No matches".into();
            let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
            return;
        }
        let matches = find_all(&t_u16, &q_u16, self.find_opts);
        if matches.is_empty() {
            self.find_status = "No matches".into();
            let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
            return;
        }
        let mut s0 = 0u32;
        let mut s1 = 0u32;
        unsafe {
            let _ = SendMessageW(
                self.editor,
                EM_GETSEL,
                Some(WPARAM(&mut s0 as *mut u32 as usize)),
                Some(LPARAM(&mut s1 as *mut u32 as isize)),
            );
        }
        let ahead = if forward {
            matches.iter().position(|&m| m >= s1 as usize)
        } else {
            matches.iter().rposition(|&m| m < s0 as usize)
        };
        let picked = match ahead {
            Some(k) => k,
            None if self.find_opts.around => if forward { 0 } else { matches.len() - 1 },
            None => {
                self.find_status = format!("No more {}", if forward { "below" } else { "above" });
                let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
                return;
            }
        };
        let pos = matches[picked];
        unsafe {
            let _ = SendMessageW(self.editor, EM_SETSEL, Some(WPARAM(pos)), Some(LPARAM((pos + q_u16.len()) as isize)));
            let _ = SendMessageW(self.editor, EM_SCROLLCARET, Some(WPARAM(0)), Some(LPARAM(0)));
        }
        self.find_status = format!("{} / {}", picked + 1, matches.len());
        self.update_caret_stats();
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn replace_one(&mut self) {
        let q = read_edit_text(self.find_edit);
        if q.is_empty() {
            return;
        }
        let repl = read_edit_text(self.repl_edit);
        let mut s0 = 0u32;
        let mut s1 = 0u32;
        unsafe {
            let _ = SendMessageW(
                self.editor,
                EM_GETSEL,
                Some(WPARAM(&mut s0 as *mut u32 as usize)),
                Some(LPARAM(&mut s1 as *mut u32 as isize)),
            );
        }
        let sel_is_match = {
            let text: Vec<u16> = read_edit_text(self.editor).encode_utf16().collect();
            let q_u16: Vec<u16> = q.encode_utf16().collect();
            let (a, b) = (s0 as usize, s1 as usize);
            b <= text.len()
                && a < b
                && same_units(&text[a..b], &q_u16, self.find_opts.case)
                && (!self.find_opts.word || stands_alone(&text, a, b))
        };
        if sel_is_match {
            let rw = to_wide_z(&repl);
            unsafe {
                let _ = SendMessageW(self.editor, EM_REPLACESEL, Some(WPARAM(1)), Some(LPARAM(rw.as_ptr() as isize)));
            }
        }
        self.find_step(true);
    }

    fn replace_all(&mut self) {
        let q = read_edit_text(self.find_edit);
        if q.is_empty() {
            return;
        }
        let repl = read_edit_text(self.repl_edit);
        let cur: Vec<u16> = read_edit_text(self.editor).encode_utf16().collect();
        let q_u16: Vec<u16> = q.encode_utf16().collect();
        let r_u16: Vec<u16> = repl.encode_utf16().collect();
        let (next, count) = replace_all_units(&cur, &q_u16, &r_u16, self.find_opts);
        if count > 0 {
            let next = String::from_utf16_lossy(&next);
            let tw = to_wide_z(&next);
            let _ = unsafe { SetWindowTextW(self.editor, pcw(&tw)) };
            self.tabs[self.active].dirty = true;
            self.update_title();
            self.find_status = format!("Replaced {count}");
        } else {
            self.find_status = "No matches".into();
        }
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn paint(&mut self, hdc: HDC) {
        let pw = (self.w * self.scale).round().max(1.0) as i32;
        let ph = (self.h * self.scale).round().max(1.0) as i32;
        let Some(c) = Canvas::new(pw, ph, self.scale) else { return };
        c.set_mica(true);
        c.clear_transparent();
        self.hits.clear();

        let dark = self.dark;
        let text = if dark { rgba(244, 244, 246, 1.0) } else { rgba(24, 24, 28, 1.0) };
        let sub = if dark { rgba(168, 172, 182, 1.0) } else { rgba(96, 100, 110, 1.0) };
        let tab_act = if dark { rgba(44, 44, 50, 0.92) } else { rgba(255, 255, 255, 0.94) };
        let hov_bg = if dark { rgba(255, 255, 255, 0.08) } else { rgba(0, 0, 0, 0.06) };
        let bar_bg = if dark { rgba(34, 34, 38, 0.92) } else { rgba(246, 246, 248, 0.94) };
        let border = if dark { rgba(255, 255, 255, 0.09) } else { rgba(0, 0, 0, 0.09) };

        let f_tab = Font::new("Segoe UI Variable Text", 12.0, 500, false, self.scale);
        let f_menu = Font::new("Segoe UI Variable Text", 12.5, 400, true, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 11.5, 600, true, self.scale);

        // 1. Tab strip (y: 0..38)
        let max_tabs_w = (self.w - 48.0).max(120.0);
        let tab_w = (max_tabs_w / self.tabs.len().max(1) as f32).clamp(96.0, 210.0);
        let mut tx = 8.0f32;
        for (i, doc) in self.tabs.iter().enumerate() {
            let r = Rect { left: tx, top: 6.0, right: tx + tab_w - 4.0, bottom: 36.0 };
            let active = i == self.active;
            if active {
                c.fill(r, 6.0, tab_act);
                c.stroke(r, 6.0, border, 1.0);
            } else if self.hover == Hit::Tab(i) {
                c.fill(r, 6.0, hov_bg);
            }
            let lbl = if doc.dirty { format!("\u{25CF} {}", doc.title()) } else { doc.title() };
            c.text(&lbl, &f_tab, Rect { left: r.left + 10.0, top: r.top + 6.0, right: r.right - 26.0, bottom: r.bottom - 4.0 }, if active { text } else { sub });
            let cr = Rect { left: r.right - 24.0, top: r.top + 5.0, right: r.right - 4.0, bottom: r.bottom - 5.0 };
            if self.hover == Hit::CloseTab(i) {
                c.fill(cr, 4.0, hov_bg);
            }
            c.text("\u{2715}", &f_btn, cr, sub);
            self.hits.push((r, Hit::Tab(i)));
            self.hits.push((cr, Hit::CloseTab(i)));
            tx += tab_w;
        }
        let add_r = Rect { left: tx + 2.0, top: 8.0, right: tx + 30.0, bottom: 34.0 };
        if self.hover == Hit::AddTab {
            c.fill(add_r, 5.0, hov_bg);
        }
        c.text("+", &f_menu, add_r, text);
        self.hits.push((add_r, Hit::AddTab));

        // 2. Menu strip (y: 38..70)
        c.fill(Rect { left: 0.0, top: 38.0, right: self.w, bottom: 70.0 }, 0.0, bar_bg);
        c.line(0.0, 69.5, self.w, 69.5, border, 1.0);
        for (idx, lbl) in [(0u8, "File"), (1u8, "Edit"), (2u8, "View")] {
            let mr = Rect { left: 10.0 + idx as f32 * 56.0, top: 42.0, right: 62.0 + idx as f32 * 56.0, bottom: 66.0 };
            if self.hover == Hit::Menu(idx) {
                c.fill(mr, 4.0, hov_bg);
            }
            c.text(lbl, &f_menu, mr, text);
            self.hits.push((mr, Hit::Menu(idx)));
        }

        // 3. Optional Find / Replace bar
        if self.find_open {
            let fh = if self.replace_open { 74.0 } else { 40.0 };
            let fr = Rect { left: 0.0, top: 70.0, right: self.w, bottom: 70.0 + fh };
            c.fill(fr, 0.0, bar_bg);
            c.line(0.0, fr.bottom - 0.5, self.w, fr.bottom - 0.5, border, 1.0);

            let fbox = Rect { left: 14.0, top: 74.0, right: 252.0, bottom: 103.0 };
            c.stroke(fbox, 5.0, border, 1.0);
            let prev_r = Rect { left: 260.0, top: 75.0, right: 318.0, bottom: 102.0 };
            let next_r = Rect { left: 324.0, top: 75.0, right: 382.0, bottom: 102.0 };
            let close_r = Rect { left: self.w - 38.0, top: 75.0, right: self.w - 12.0, bottom: 102.0 };
            for (r, h, lbl) in [(prev_r, Hit::FindPrev, "Prev"), (next_r, Hit::FindNext, "Next"), (close_r, Hit::FindClose, "\u{2715}")] {
                c.fill(r, 5.0, if self.hover == h { hov_bg } else { rgba(255, 255, 255, 0.04) });
                c.stroke(r, 5.0, border, 1.0);
                c.text(lbl, &f_btn, r, text);
                self.hits.push((r, h));
            }
            let o = self.find_opts;
            let mut x = 392.0;
            for (h, lbl, w, on) in [(Hit::FindCase, "Match case", 82.0, o.case), (Hit::FindWord, "Whole word", 86.0, o.word), (Hit::FindAround, "Wrap around", 92.0, o.around)] {
                let r = Rect { left: x, top: 75.0, right: x + w, bottom: 102.0 };
                x += w + 6.0;
                if x > self.w - 40.0 {
                    break; // narrow window: the switches keep their state
                }
                let (ar, ag, ab) = crate::app_frame::adaptive_accent(self.dark);
                c.fill(r, 5.0, if on { rgba(ar, ag, ab, 0.24) } else if self.hover == h { hov_bg } else { rgba(255, 255, 255, 0.04) });
                c.stroke(r, 5.0, if on { rgba(ar, ag, ab, 0.75) } else { border }, 1.0);
                c.text(lbl, &f_btn, r, text);
                self.hits.push((r, h));
            }
            // The result sits next to Replace all when that row is open, else after the switches.
            let (sx, sy) = if self.replace_open { (434.0, 115.0) } else { (x + 4.0, 81.0) };
            if !self.find_status.is_empty() {
                c.text(&self.find_status, &f_sub, Rect { left: sx, top: sy, right: self.w - 46.0, bottom: sy + 19.0 }, sub);
            }
            if self.replace_open {
                let rbox = Rect { left: 14.0, top: 108.0, right: 252.0, bottom: 137.0 };
                c.stroke(rbox, 5.0, border, 1.0);
                let r1 = Rect { left: 260.0, top: 109.0, right: 332.0, bottom: 136.0 };
                let ra = Rect { left: 338.0, top: 109.0, right: 422.0, bottom: 136.0 };
                for (r, h, lbl) in [(r1, Hit::ReplOne, "Replace"), (ra, Hit::ReplAll, "Replace all")] {
                    c.fill(r, 5.0, if self.hover == h { hov_bg } else { rgba(255, 255, 255, 0.04) });
                    c.stroke(r, 5.0, border, 1.0);
                    c.text(lbl, &f_btn, r, text);
                    self.hits.push((r, h));
                }
            }
        }

        // 4. Status bar (bottom 28 DIP)
        let sy = self.h - 28.0;
        c.fill(Rect { left: 0.0, top: sy, right: self.w, bottom: self.h }, 0.0, bar_bg);
        c.line(0.0, sy + 0.5, self.w, sy + 0.5, border, 1.0);
        let left_stat = format!("Ln {}, Col {}    {} characters", self.ln, self.col, self.char_count);
        c.text(&left_stat, &f_sub, Rect { left: 14.0, top: sy + 6.0, right: self.w - 280.0, bottom: self.h - 4.0 }, sub);
        let doc = &self.tabs[self.active];
        let right_stat = format!("{}%    {}    {}", self.zoom_pct, doc.eol.label(), doc.encoding.label());
        let rw = c.text_w(&right_stat, &f_sub) + 8.0;
        c.text(&right_stat, &f_sub, Rect { left: self.w - 14.0 - rw, top: sy + 6.0, right: self.w - 14.0, bottom: self.h - 4.0 }, sub);

        c.blit(hdc);
    }

    fn hit_at(&self, x: f32, y: f32) -> Hit {
        for &(r, h) in self.hits.iter().rev() {
            if x >= r.left && x <= r.right && y >= r.top && y <= r.bottom {
                return h;
            }
        }
        Hit::None
    }

    fn show_popup_menu(&self, which: u8) {
        let Ok(m) = (unsafe { CreatePopupMenu() }) else { return };
        let add = |id: usize, lbl: &str, checked: bool| {
            let w = to_wide_z(lbl);
            let flags = MF_STRING | if checked { MF_CHECKED } else { MENU_ITEM_FLAGS(0) };
            let _ = unsafe { AppendMenuW(m, flags, id, pcw(&w)) };
        };
        let sep = || {
            let _ = unsafe { AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
        };
        match which {
            0 => {
                add(CMD_NEW_TAB, "New tab\tCtrl+N", false);
                add(CMD_OPEN, "Open...\tCtrl+O", false);
                add(CMD_SAVE, "Save\tCtrl+S", false);
                add(CMD_SAVE_AS, "Save as...\tCtrl+Shift+S", false);
                sep();
                add(CMD_CLOSE_TAB, "Close tab\tCtrl+W", false);
                add(CMD_EXIT, "Exit", false);
            }
            1 => {
                add(CMD_UNDO, "Undo\tCtrl+Z", false);
                sep();
                add(CMD_CUT, "Cut\tCtrl+X", false);
                add(CMD_COPY, "Copy\tCtrl+C", false);
                add(CMD_PASTE, "Paste\tCtrl+V", false);
                add(CMD_SELECT_ALL, "Select all\tCtrl+A", false);
                sep();
                add(CMD_FIND, "Find...\tCtrl+F", false);
                add(CMD_REPLACE, "Replace...\tCtrl+H", false);
                add(CMD_GOTO, "Go to...\tCtrl+G", false);
                sep();
                add(CMD_TIMEDATE, "Time/Date\tF5", false);
            }
            _ => {
                let doc = &self.tabs[self.active];
                add(CMD_WRAP, "Word wrap\tAlt+Z", self.word_wrap);
                sep();
                add(CMD_ZOOM_IN, "Zoom in\tCtrl++", false);
                add(CMD_ZOOM_OUT, "Zoom out\tCtrl+-", false);
                add(CMD_ZOOM_RESET, "Restore default zoom\tCtrl+0", false);
                sep();
                add(CMD_EOL_CRLF, "Windows (CRLF)", doc.eol == Eol::Crlf);
                add(CMD_EOL_LF, "Unix (LF)", doc.eol == Eol::Lf);
            }
        }
        menu_theme(self.dark);
        let mut pt = POINT {
            x: ((10.0 + which as f32 * 56.0) * self.scale).round() as i32,
            y: (68.0 * self.scale).round() as i32,
        };
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut pt);
            let cmd = TrackPopupMenu(m, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, None, self.hwnd, None).0 as usize;
            let _ = DestroyMenu(m);
            if cmd != 0 {
                let _ = SendMessageW(self.hwnd, WM_COMMAND, Some(WPARAM(cmd)), Some(LPARAM(0)));
            }
        }
    }
}

fn pick_open_file(owner: HWND) -> Option<PathBuf> {
    let dlg: IFileOpenDialog = unsafe { CoCreateInstance(&FileOpenDialog, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER) }.ok()?;
    let n1 = to_wide_z("Text Documents (*.txt;*.log;*.md;*.json;*.toml;*.ini)");
    let s1 = to_wide_z("*.txt;*.log;*.md;*.json;*.toml;*.ini;*.cfg;*.xml;*.yaml;*.yml;*.ps1;*.bat");
    let n2 = to_wide_z("All Files (*.*)");
    let s2 = to_wide_z("*.*");
    let filters = [
        COMDLG_FILTERSPEC { pszName: pcw(&n1), pszSpec: pcw(&s1) },
        COMDLG_FILTERSPEC { pszName: pcw(&n2), pszSpec: pcw(&s2) },
    ];
    unsafe {
        let _ = dlg.SetFileTypes(&filters);
        dlg.Show(Some(owner)).ok()?;
        let item = dlg.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = take_cotask_pwstr(p);
        (!s.is_empty()).then(|| PathBuf::from(s))
    }
}

fn pick_save_file(owner: HWND, suggested: &str) -> Option<PathBuf> {
    let dlg: IFileSaveDialog = unsafe { CoCreateInstance(&FileSaveDialog, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER) }.ok()?;
    let n1 = to_wide_z("Text Documents (*.txt)");
    let s1 = to_wide_z("*.txt");
    let n2 = to_wide_z("All Files (*.*)");
    let s2 = to_wide_z("*.*");
    let filters = [
        COMDLG_FILTERSPEC { pszName: pcw(&n1), pszSpec: pcw(&s1) },
        COMDLG_FILTERSPEC { pszName: pcw(&n2), pszSpec: pcw(&s2) },
    ];
    let def_ext = to_wide_z("txt");
    let def_name = to_wide_z(if suggested == "Untitled" { "Untitled.txt" } else { suggested });
    unsafe {
        let _ = dlg.SetFileTypes(&filters);
        let _ = dlg.SetDefaultExtension(pcw(&def_ext));
        let _ = dlg.SetFileName(pcw(&def_name));
        dlg.Show(Some(owner)).ok()?;
        let item = dlg.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = take_cotask_pwstr(p);
        (!s.is_empty()).then(|| PathBuf::from(s))
    }
}

fn run_command(id: usize) {
    let mut open_dlg_owner: Option<HWND> = None;
    let mut goto_owner: Option<(HWND, usize)> = None;
    STATE.with(|c| {
        if let Some(st) = c.borrow_mut().as_mut() {
            match id {
                CMD_NEW_TAB => st.new_tab(),
                CMD_OPEN => open_dlg_owner = Some(st.hwnd),
                CMD_SAVE => {
                    st.save_active(false);
                }
                CMD_SAVE_AS => {
                    st.save_active(true);
                }
                CMD_CLOSE_TAB => {
                    let a = st.active;
                    st.close_tab(a);
                }
                CMD_EXIT => {
                    let _ = unsafe { PostMessageW(Some(st.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                }
                CMD_UNDO => {
                    let _ = unsafe { SendMessageW(st.editor, EM_UNDO, Some(WPARAM(0)), Some(LPARAM(0))) };
                }
                CMD_CUT => {
                    let _ = unsafe { SendMessageW(st.editor, WM_CUT, Some(WPARAM(0)), Some(LPARAM(0))) };
                }
                CMD_COPY => {
                    let _ = unsafe { SendMessageW(st.editor, WM_COPY, Some(WPARAM(0)), Some(LPARAM(0))) };
                }
                CMD_PASTE => {
                    let _ = unsafe { SendMessageW(st.editor, WM_PASTE, Some(WPARAM(0)), Some(LPARAM(0))) };
                }
                CMD_SELECT_ALL => {
                    let _ = unsafe { SendMessageW(st.editor, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1))) };
                }
                CMD_FIND => {
                    st.find_open = true;
                    st.replace_open = false;
                    st.layout_children();
                    let _ = unsafe { SetFocus(Some(st.find_edit)) };
                    let _ = unsafe { InvalidateRect(Some(st.hwnd), None, false) };
                }
                CMD_REPLACE => {
                    st.find_open = true;
                    st.replace_open = true;
                    st.layout_children();
                    let _ = unsafe { SetFocus(Some(st.find_edit)) };
                    let _ = unsafe { InvalidateRect(Some(st.hwnd), None, false) };
                }
                CMD_TIMEDATE => {
                    let lt = unsafe { GetLocalTime() };
                    let stamp = format!("{:02}:{:02} {:04}-{:02}-{:02}", lt.wHour, lt.wMinute, lt.wYear, lt.wMonth, lt.wDay);
                    let sw = to_wide_z(&stamp);
                    let _ = unsafe { SendMessageW(st.editor, EM_REPLACESEL, Some(WPARAM(1)), Some(LPARAM(sw.as_ptr() as isize))) };
                }
                CMD_GOTO => {
                    goto_owner = Some((st.hwnd, st.ln));
                }
                CMD_WRAP => {
                    // Recreating the edit control loses the caret, so put it back where it was.
                    let (s0, s1) = editor_sel(st.editor);
                    st.word_wrap = !st.word_wrap;
                    st.create_editor_control();
                    unsafe {
                        let _ = SendMessageW(st.editor, EM_SETSEL, Some(WPARAM(s0)), Some(LPARAM(s1 as isize)));
                        let _ = SendMessageW(st.editor, EM_SCROLLCARET, Some(WPARAM(0)), Some(LPARAM(0)));
                    }
                    st.update_caret_stats();
                }
                CMD_ZOOM_IN => {
                    st.zoom_pct = (st.zoom_pct + 10).min(300);
                    st.rebuild_brushes_and_fonts();
                    let _ = unsafe { InvalidateRect(Some(st.hwnd), None, false) };
                }
                CMD_ZOOM_OUT => {
                    st.zoom_pct = (st.zoom_pct - 10).max(50);
                    st.rebuild_brushes_and_fonts();
                    let _ = unsafe { InvalidateRect(Some(st.hwnd), None, false) };
                }
                CMD_ZOOM_RESET => {
                    st.zoom_pct = 100;
                    st.rebuild_brushes_and_fonts();
                    let _ = unsafe { InvalidateRect(Some(st.hwnd), None, false) };
                }
                CMD_EOL_CRLF => {
                    st.tabs[st.active].eol = Eol::Crlf;
                    st.tabs[st.active].dirty = true;
                    st.update_title();
                    let _ = unsafe { InvalidateRect(Some(st.hwnd), None, false) };
                }
                CMD_EOL_LF => {
                    st.tabs[st.active].eol = Eol::Lf;
                    st.tabs[st.active].dirty = true;
                    st.update_title();
                    let _ = unsafe { InvalidateRect(Some(st.hwnd), None, false) };
                }
                _ => {}
            }
        }
    });
    if let Some(owner) = open_dlg_owner {
        if let Some(p) = pick_open_file(owner) {
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.open_path(&p);
                }
            });
        }
    }
    if let Some((owner, cur)) = goto_owner {
        if let Some(val) = crate::app_frame::prompt_text(owner, "Go To Line", "Line number:", &cur.to_string()) {
            if let Ok(line1) = val.trim().parse::<usize>() {
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        // Like Windows Notepad, a line number past the end goes to the last line.
                        let count = unsafe { SendMessageW(st.editor, EM_GETLINECOUNT, Some(WPARAM(0)), Some(LPARAM(0))).0 };
                        let line0 = goto_line_index(line1, count.max(1) as usize);
                        let idx = unsafe {
                            SendMessageW(st.editor, EM_LINEINDEX, Some(WPARAM(line0)), Some(LPARAM(0))).0
                        };
                        if idx >= 0 {
                            unsafe {
                                let _ = SendMessageW(st.editor, EM_SETSEL, Some(WPARAM(idx as usize)), Some(LPARAM(idx)));
                                let _ = SendMessageW(st.editor, EM_SCROLLCARET, Some(WPARAM(0)), Some(LPARAM(0)));
                                let _ = SetFocus(Some(st.editor));
                            }
                            st.update_caret_stats();
                            let _ = unsafe { InvalidateRect(Some(st.hwnd), None, false) };
                        }
                    }
                });
            }
        }
    }
}

/// Asks about every tab with unsaved changes. Returns false if the user cancels one of them.
fn confirm_all_tabs() -> bool {
    STATE.with(|c| {
        if let Some(st) = c.borrow_mut().as_mut() {
            for i in 0..st.tabs.len() {
                if !st.confirm_close_tab(i) {
                    return false;
                }
            }
        }
        true
    })
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_GETMINMAXINFO {
        crate::app_frame::keep_min_size(h, lp, 400.0, 280.0);
        return LRESULT(0);
    }
    // A text box repainting during a resize asks for its colors while the state is in use.
    if msg == WM_CTLCOLOREDIT && STATE.with(|c| c.try_borrow().is_err()) {
        if let Some(l) = EDIT_LOOK.with(|l| l.get()).into_iter().find(|l| l.0 == lp.0 && l.3 != 0) {
            let hdc = HDC(wp.0 as *mut c_void);
            SetTextColor(hdc, COLORREF(l.1));
            SetBkColor(hdc, COLORREF(l.2));
            return LRESULT(l.3);
        }
    }
    // Windows can send a message while an earlier one is still using the state (a resize that repaints a
    // child, for example). It gets the default handling instead of ending the app.
    if STATE.with(|c| c.try_borrow().is_err()) {
        // Do not let the session end while unsaved tabs may be waiting for an answer.
        if msg == WM_QUERYENDSESSION {
            return LRESULT(0);
        }
        return crate::app_frame::busy_message(h, msg, wp, lp);
    }
    let settings_m = STATE.with(|c| c.borrow().as_ref().map_or(0, |s| s.msg_settings));
    if settings_m != 0 && msg == settings_m {
        STATE.with(|c| {
            if let Some(st) = c.borrow_mut().as_mut() {
                st.dark = want_dark();
                st.accent = accent_color();
                apply_frame(h, st.dark, true);
                st.rebuild_brushes_and_fonts();
                let _ = InvalidateRect(Some(h), None, false);
                let _ = InvalidateRect(Some(st.editor), None, true);
            }
        });
        return LRESULT(0);
    }

    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => {
            let pw = (lp.0 & 0xFFFF) as u16 as f32;
            let ph = ((lp.0 >> 16) & 0xFFFF) as u16 as f32;
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.w = (pw / st.scale).max(1.0);
                    st.h = (ph / st.scale).max(1.0);
                    st.layout_children();
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let dpi = (wp.0 & 0xFFFF) as u32;
            let rc = *(lp.0 as *const RECT);
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.scale = (dpi.max(96) as f32) / 96.0;
                    st.rebuild_brushes_and_fonts();
                }
            });
            let _ = SetWindowPos(h, None, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOZORDER | SWP_NOACTIVATE);
            return LRESULT(0);
        }
        WM_CTLCOLOREDIT => {
            let hdc = HDC(wp.0 as *mut c_void);
            let ctrl = HWND(lp.0 as *mut c_void);
            return STATE.with(|c| {
                if let Ok(b) = c.try_borrow() {
                    if let Some(st) = b.as_ref() {
                        let is_ed = ctrl == st.editor;
                        let fg = if st.dark { COLORREF(0x00F2_F2F4) } else { COLORREF(0x0018_181C) };
                        let bg = if st.dark {
                            if is_ed { COLORREF(0x0022_1F1E) } else { COLORREF(0x002B_2827) }
                        } else if is_ed {
                            COLORREF(0x00FF_FFFF)
                        } else {
                            COLORREF(0x00F6_F6F8)
                        };
                        SetTextColor(hdc, fg);
                        SetBkColor(hdc, bg);
                        let brush = (if is_ed { st.edit_brush.0 } else { st.find_brush.0 }) as isize;
                        EDIT_LOOK.with(|l| {
                            let mut v = l.get();
                            v[is_ed as usize] = (ctrl.0 as isize, fg.0, bg.0, brush);
                            l.set(v);
                        });
                        return LRESULT(brush);
                    }
                }
                LRESULT(0)
            });
        }
        WM_COMMAND => {
            let id = wp.0 & 0xFFFF;
            let code = (wp.0 >> 16) & 0xFFFF;
            if id == ID_EDITOR && code == EN_CHANGE as usize {
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        if !st.suppress_change {
                            st.tabs[st.active].dirty = true;
                            st.update_title();
                            st.update_caret_stats();
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    }
                });
                return LRESULT(0);
            }
            if id >= 1000 {
                run_command(id);
                return LRESULT(0);
            }
        }
        MSG_AGENT => {
            crate::agent::link::run(lp, |q| STATE.with(|c| c.borrow_mut().as_mut().ok_or("Notepad is starting".to_string())?.agent(q)));
            return LRESULT(0);
        }
        WM_COPYDATA => {
            if crate::agent::link::take(h, wp, lp, MSG_AGENT) {
                return LRESULT(1);
            }
            let cds = &*(lp.0 as *const COPYDATASTRUCT);
            if cds.dwData == COPY_OPEN_TAG && !cds.lpData.is_null() && cds.cbData >= 2 {
                let slice = std::slice::from_raw_parts(cds.lpData as *const u16, (cds.cbData as usize) / 2);
                let len = slice.iter().position(|&x| x == 0).unwrap_or(slice.len());
                let path = PathBuf::from(String::from_utf16_lossy(&slice[..len]));
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.open_path(&path);
                    }
                });
                if IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, SW_RESTORE);
                }
                let _ = SetForegroundWindow(h);
                return LRESULT(1);
            }
        }
        WM_DROPFILES => {
            let hdrop = HDROP(wp.0 as *mut c_void);
            let n = DragQueryFileW(hdrop, u32::MAX, None);
            for i in 0..n {
                let mut buf = vec![0u16; 1024];
                let got = DragQueryFileW(hdrop, i, Some(&mut buf)) as usize;
                if got > 0 {
                    let p = PathBuf::from(String::from_utf16_lossy(&buf[..got]));
                    STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() {
                            st.open_path(&p);
                        }
                    });
                }
            }
            DragFinish(hdrop);
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.paint(hdc);
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    if !st.tracking {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                        st.tracking = true;
                    }
                    let hit = st.hit_at(px / st.scale, py / st.scale);
                    if hit != st.hover {
                        st.hover = hit;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.tracking = false;
                    if st.hover != Hit::None {
                        st.hover = Hit::None;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let mut popup_menu: Option<u8> = None;
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    match st.hit_at(px / st.scale, py / st.scale) {
                        Hit::Tab(i) => st.switch_tab(i),
                        Hit::CloseTab(i) => st.close_tab(i),
                        Hit::AddTab => st.new_tab(),
                        Hit::Menu(m) => popup_menu = Some(m),
                        Hit::FindNext => st.find_step(true),
                        Hit::FindPrev => st.find_step(false),
                        hit @ (Hit::FindCase | Hit::FindWord | Hit::FindAround) => {
                            let o = &mut st.find_opts;
                            let v = match hit {
                                Hit::FindCase => &mut o.case,
                                Hit::FindWord => &mut o.word,
                                _ => &mut o.around,
                            };
                            *v = !*v;
                            crate::reg::set_dword(crate::reg::OUR_KEY, FIND_VALUE, st.find_opts.bits());
                            st.find_status.clear();
                        }
                        Hit::ReplOne => st.replace_one(),
                        Hit::ReplAll => st.replace_all(),
                        Hit::FindClose => {
                            st.find_open = false;
                            st.replace_open = false;
                            st.layout_children();
                            let _ = SetFocus(Some(st.editor));
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                        Hit::None => {}
                    }
                }
            });
            if let Some(m) = popup_menu {
                STATE.with(|c| {
                    if let Some(st) = c.borrow().as_ref() {
                        st.show_popup_menu(m);
                    }
                });
            }
            return LRESULT(0);
        }
        WM_QUERYENDSESSION => {
            // Logoff or shutdown does not send WM_CLOSE, so ask about unsaved tabs here.
            // Returning 0 cancels the shutdown.
            let ok = confirm_all_tabs();
            if ok {
                STATE.with(|c| {
                    if let Some(st) = c.borrow().as_ref() {
                        if st.persist_session {
                            save_notepad_session(&st.tabs);
                        }
                    }
                });
            }
            return LRESULT(ok as isize);
        }
        WM_CLOSE => {
            let can_close = confirm_all_tabs();
            if can_close {
                STATE.with(|c| {
                    if let Some(st) = c.borrow().as_ref() {
                        if st.persist_session {
                            save_notepad_session(&st.tabs);
                        }
                    }
                });
                save_window(h, "NotepadWindow", None);
                let _ = DestroyWindow(h);
            }
            return LRESULT(0);
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

fn handle_accelerator(msg: &MSG) -> bool {
    if msg.message != WM_KEYDOWN && msg.message != WM_SYSKEYDOWN {
        return false;
    }
    let vk = msg.wParam.0 as u16;
    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
    let alt = unsafe { GetKeyState(VK_MENU.0 as i32) } < 0;

    if ctrl && !alt {
        match vk {
            x if x == b'N' as u16 || x == b'T' as u16 => { run_command(CMD_NEW_TAB); return true; }
            x if x == b'O' as u16 => { run_command(CMD_OPEN); return true; }
            x if x == b'S' as u16 => { run_command(if shift { CMD_SAVE_AS } else { CMD_SAVE }); return true; }
            x if x == b'W' as u16 => { run_command(CMD_CLOSE_TAB); return true; }
            x if x == b'F' as u16 => { run_command(CMD_FIND); return true; }
            x if x == b'H' as u16 => { run_command(CMD_REPLACE); return true; }
            x if x == b'G' as u16 => { run_command(CMD_GOTO); return true; }
            x if x == b'A' as u16 => { run_command(CMD_SELECT_ALL); return true; }
            0xBB | 0x6B => { run_command(CMD_ZOOM_IN); return true; } // OEM_PLUS / ADD
            0xBD | 0x6D => { run_command(CMD_ZOOM_OUT); return true; } // OEM_MINUS / SUBTRACT
            x if x == b'0' as u16 => { run_command(CMD_ZOOM_RESET); return true; }
            x if x == VK_TAB.0 => {
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        if st.tabs.len() > 1 {
                            let next = if shift {
                                (st.active + st.tabs.len() - 1) % st.tabs.len()
                            } else {
                                (st.active + 1) % st.tabs.len()
                            };
                            st.switch_tab(next);
                        }
                    }
                });
                return true;
            }
            _ => {}
        }
    }
    if alt && !ctrl && vk == b'Z' as u16 {
        run_command(CMD_WRAP);
        return true;
    }
    if vk == VK_F5.0 && !ctrl && !alt {
        run_command(CMD_TIMEDATE);
        return true;
    }
    if vk == VK_F3.0 {
        STATE.with(|c| {
            if let Some(st) = c.borrow_mut().as_mut() {
                st.find_step(!shift);
            }
        });
        return true;
    }
    if vk == VK_ESCAPE.0 {
        let closed = STATE.with(|c| {
            if let Some(st) = c.borrow_mut().as_mut() {
                if st.find_open {
                    st.find_open = false;
                    st.replace_open = false;
                    st.layout_children();
                    let _ = unsafe { SetFocus(Some(st.editor)) };
                    let _ = unsafe { InvalidateRect(Some(st.hwnd), None, false) };
                    return true;
                }
            }
            false
        });
        if closed {
            return true;
        }
    }
    if vk == VK_RETURN.0 {
        let handled = STATE.with(|c| {
            if let Some(st) = c.borrow_mut().as_mut() {
                if msg.hwnd == st.find_edit {
                    st.find_step(!shift);
                    return true;
                } else if msg.hwnd == st.repl_edit {
                    st.replace_one();
                    return true;
                }
            }
            false
        });
        if handled {
            return true;
        }
    }
    false
}

fn session_file() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("AetherRS").join("Notepad").join("session.txt"))
}

fn save_notepad_session(tabs: &[TabDoc]) {
    let Some(p) = session_file() else { return };
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let paths: Vec<String> = tabs
        .iter()
        .filter_map(|t| t.path.as_ref().map(|x| x.to_string_lossy().into_owned()))
        .collect();
    let _ = std::fs::write(p, paths.join("\n"));
}

fn load_notepad_session() -> Vec<PathBuf> {
    let Some(p) = session_file() else { return Vec::new() };
    std::fs::read_to_string(p)
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && Path::new(s).is_file())
        .take(12)
        .map(PathBuf::from)
        .collect()
}

pub fn run() -> i32 {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    let no_session = std::env::args().skip(1).any(|a| a.eq_ignore_ascii_case("--no-session"));
    let files: Vec<PathBuf> = std::env::args().skip(1).filter(|a| !a.starts_with('-')).map(PathBuf::from).collect();
    let cls_w = to_wide_z(CLASS);

    // Single-instance handoff if already running and files were passed.
    if !no_session {
        if let Ok(prev) = unsafe { FindWindowW(pcw(&cls_w), PCWSTR::null()) } {
            if !prev.0.is_null() {
                for f in &files {
                    let w = to_wide_z(&f.to_string_lossy());
                    let cds = COPYDATASTRUCT {
                        dwData: COPY_OPEN_TAG,
                        cbData: (w.len() * 2) as u32,
                        lpData: w.as_ptr() as *mut c_void,
                    };
                    unsafe {
                        let _ = SendMessageW(prev, WM_COPYDATA, Some(WPARAM(0)), Some(LPARAM(&cds as *const _ as isize)));
                    }
                }
                unsafe {
                    if IsIconic(prev).as_bool() {
                        let _ = ShowWindow(prev, SW_RESTORE);
                    }
                    let _ = SetForegroundWindow(prev);
                    CoUninitialize();
                }
                return 0;
            }
        }
    }

    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let (big, small) = crate::app_frame::load_app_icons();

    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: inst.into(),
        hIcon: big,
        hIconSm: small,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls_w),
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };

    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() }.max(96);
    let scale = dpi as f32 / 96.0;
    let title_w = to_wide_z("Untitled - Notepad");
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (920.0 * scale).round() as i32,
            (640.0 * scale).round() as i32,
            None,
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        unsafe { CoUninitialize() };
        return 1;
    };

    let dark = want_dark();
    apply_frame(hwnd, dark, true);
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        DragAcceptFiles(hwnd, true);
    }

    let make_small_edit = |id: usize, cue: &str| -> HWND {
        let cls = to_wide_z("EDIT");
        let empty = to_wide_z("");
        let e = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                pcw(&cls),
                pcw(&empty),
                WS_CHILD | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                0,
                0,
                100,
                22,
                Some(hwnd),
                Some(HMENU(id as *mut c_void)),
                Some(inst.into()),
                None,
            )
        }
        .unwrap_or_default();
        if !e.0.is_null() {
            let cw = to_wide_z(cue);
            unsafe {
                let _ = SendMessageW(e, EM_SETCUEBANNER, Some(WPARAM(1)), Some(LPARAM(cw.as_ptr() as isize)));
                let old = SetWindowLongPtrW(e, GWLP_WNDPROC, opaque_edit_proc as *const () as isize);
                SetWindowLongPtrW(e, GWLP_USERDATA, old);
            }
        }
        e
    };

    let find_edit = make_small_edit(ID_FIND_EDIT, "Find...");
    let repl_edit = make_small_edit(ID_REPL_EDIT, "Replace with...");

    let mut cr = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut cr); }
    let wdpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;

    let mut st = Box::new(AppState {
        hwnd,
        editor: HWND::default(),
        find_edit,
        repl_edit,
        edit_font: HFONT::default(),
        ui_font: HFONT::default(),
        edit_brush: HBRUSH::default(),
        find_brush: HBRUSH::default(),
        dark,
        accent: accent_color(),
        scale: wdpi,
        w: (cr.right as f32 / wdpi).max(1.0),
        h: (cr.bottom as f32 / wdpi).max(1.0),
        tabs: vec![TabDoc::empty()],
        active: 0,
        word_wrap: true,
        zoom_pct: 100,
        find_open: false,
        replace_open: false,
        find_status: String::new(),
        find_opts: FindOpts::from_bits(crate::reg::get_dword(crate::reg::OUR_KEY, FIND_VALUE).unwrap_or(0)),
        ln: 1,
        col: 1,
        char_count: 0,
        hover: Hit::None,
        hits: Vec::new(),
        suppress_change: false,
        tracking: false,
        persist_session: !no_session,
        msg_settings: settings_msg(),
    });
    st.rebuild_brushes_and_fonts();
    st.create_editor_control();
    if files.is_empty() && !no_session {
        for sf in load_notepad_session() {
            st.open_path(&sf);
        }
    } else {
        for f in &files {
            st.open_path(f);
        }
    }
    st.update_title();
    let focus_ed = st.editor;
    STATE.with(|c| *c.borrow_mut() = Some(st));

    if !restore_window(hwnd, "NotepadWindow") {
        crate::app_frame::show_first(hwnd);
    }
    unsafe {
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(focus_ed));
    }

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        if handle_accelerator(&msg) {
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
    STATE.with(|c| *c.borrow_mut() = None);
    unsafe { CoUninitialize() };
    0
}

#[cfg(test)]
mod tests;
