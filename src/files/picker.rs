//! AetherRS File Explorer as the "choose a file" window of other apps (uploads, attachments, Open).
//!
//! When a Windows Open dialog appears, the shell calls `watch`: the dialog is made transparent (it keeps
//! running, so the app notices nothing) and `aetherfiles.exe --pick <window>` opens File Explorer with a bar
//! holding Open and Cancel. The chosen paths are typed into the hidden dialog, which then hands them to its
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
const T_WATCH: usize = 1;

/// Controls of the Windows Open dialog.
const ID_FILE_NAME: i32 = 1148;
const ID_FILTER: i32 = 1136;
const ID_ADDRESS: i32 = 1001;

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

/// A Windows "Open" dialog (not Save, not a folder picker): it has the file name box with a drop-down list.
fn is_open_dialog(h: HWND) -> bool {
    if class_of(h) != "#32770" {
        return false;
    }
    // SAFETY: plain window queries.
    unsafe {
        let name = GetDlgItem(Some(h), ID_FILE_NAME).unwrap_or_default();
        !name.0.is_null()
            && IsWindowVisible(name).as_bool()
            && class_of(name) == "ComboBoxEx32"
            && GetDlgItem(Some(h), IDOK.0).is_ok()
            && find_child(h, "ToolbarWindow32", ID_ADDRESS).is_some()
    }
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
            if is_open_dialog(h) {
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
            crate::log::log("picker: File Explorer took over an Open dialog");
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
    if !is_open_dialog(h) {
        return None;
    }
    DIALOG.store(h.0 as isize, Ordering::Relaxed);
    // SAFETY: direct child of the dialog.
    let filter = unsafe { GetDlgItem(Some(h), ID_FILTER) }.map(text_of).unwrap_or_default();
    BAR.with(|b| {
        let mut b = b.borrow_mut();
        b.exts = filter_exts(&filter);
        b.filter = filter;
    });
    Some(start_folder(h))
}

/// Extensions in a filter such as `Pictures (*.png;*.jpg)`; empty = no restriction (or Windows hides them).
pub fn filter_exts(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in s.split(['(', ')', ';', ',', ' ']) {
        let Some(e) = part.trim().strip_prefix("*.") else { continue };
        if e.is_empty() || e.contains('*') {
            return Vec::new();
        }
        out.push(e.to_ascii_lowercase());
    }
    out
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
    if t.trim().is_empty() { "Choose a file".into() } else { t }
}

/// Whether the app's filter allows this file. Folders are always shown by the caller.
pub(crate) fn allows(name: &str) -> bool {
    BAR.with(|b| {
        let Ok(b) = b.try_borrow() else { return true };
        if b.exts.is_empty() {
            return true;
        }
        let ext = Path::new(name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
        ext.is_some_and(|e| b.exts.contains(&e))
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
        BAR.with(|b| {
            let mut b = b.borrow_mut();
            b.hwnd = h.0 as isize;
            b.frame = frame.0 as isize;
        });
        let _ = SetTimer(Some(h), T_WATCH, 250, None);
    }
    to_front(frame);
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
    }
}

/// The selection in the file view changed.
pub(crate) fn selection_changed(paths: &[String]) {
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
    let h = BAR.with(|b| {
        let mut b = b.borrow_mut();
        b.pending = paths;
        b.hwnd
    });
    post(h, MSG_DELIVER)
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

fn deliver(d: HWND, paths: &[String]) -> bool {
    // SAFETY: window lookups inside the dialog.
    let edit = unsafe {
        GetDlgItem(Some(d), ID_FILE_NAME)
            .and_then(|c| FindWindowExW(Some(c), None, w!("ComboBox"), PCWSTR::null()))
            .and_then(|c| FindWindowExW(Some(c), None, w!("Edit"), PCWSTR::null()))
    };
    let Ok(edit) = edit else { return false };
    let text = to_wide_z(&name_box_text(paths));
    if send(edit, WM_SETTEXT, 0, pcw(&text).0 as isize, 2000).is_none() {
        return false;
    }
    // SAFETY: posting a button click to the dialog.
    unsafe {
        let ok = GetDlgItem(Some(d), IDOK.0).unwrap_or_default();
        let _ = PostMessageW(Some(d), WM_COMMAND, WPARAM(IDOK.0 as usize), LPARAM(ok.0 as isize));
    }
    for _ in 0..50 {
        if !dialog_open(d) {
            return true;
        }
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
    let (paths, frame) = BAR.with(|b| {
        let mut b = b.borrow_mut();
        (std::mem::take(&mut b.pending), hw(b.frame))
    });
    let d = hw(DIALOG.load(Ordering::Relaxed));
    if paths.is_empty() || d.0.is_null() || BUSY.with(|b| b.get()) {
        return;
    }
    // A single folder: go into it instead of choosing it.
    if let [one] = &paths[..] {
        if Path::new(one).is_dir() {
            crate::files::app::fm_with_win(frame, |w| crate::files::app::fm_navigate_to(w, one, false));
            return;
        }
    }
    let files: Vec<String> = paths.into_iter().filter(|p| Path::new(p).is_file()).collect();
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
    if !deliver(d, &files) {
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
    let right = w - 256.0;
    let head = if b.label.is_empty() { "Select a file, then choose Open" } else { &b.label };
    c.text(head, &body, Rect { left: 18.0, top: 10.0, right, bottom: 32.0 }, if b.label.is_empty() { sub } else { text });
    let second = if !b.note.is_empty() {
        b.note.clone()
    } else if b.exts.is_empty() || b.filter.is_empty() {
        b.filter.clone()
    } else {
        format!("Showing: {}", b.filter)
    };
    c.text(&second, &small, Rect { left: 18.0, top: 31.0, right, bottom: 50.0 }, if b.note.is_empty() { sub } else { col(230, 120, 60, 1.0) });
    for (id, r) in buttons(w) {
        let hot = b.hover == id;
        if id == B_OPEN && b.can_open {
            c.fill(r, 6.0, col(ar, ag, ab, if hot { 0.88 } else { 1.0 }));
            c.text("Open", &bold, r, col(or, og, ob, 1.0));
        } else {
            c.fill(r, 6.0, if hot && (id == B_CANCEL || b.can_open) { btn_hot } else { btn });
            c.stroke(r, 6.0, line, 1.0);
            c.text(if id == B_OPEN { "Open" } else { "Cancel" }, &center, r, if id == B_OPEN { sub } else { text });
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
            B_OPEN => {
                let frame = BAR.with(|b| b.borrow().frame);
                let sel = crate::files::app::fm_with_win(hw(frame), crate::files::extras::selected_paths).unwrap_or_default();
                accept(sel);
            }
            B_CANCEL => {
                cancel();
            }
            _ => {}
        },
        MSG_DELIVER => on_deliver(h),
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
