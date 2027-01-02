//! AetherRS File Copy / Move Progress Dialog (`aethercopy.exe`).
//! Win11 Mica transfer progress window with live throughput graph (`area_grad`),
//! Pause/Resume, Cancel, ETA, items remaining, and expandable details.

pub use aether_shell_core::files::file_locks as problem;

pub use problem::{describe, Answer, Ask, Problem, Question};

mod turn;

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromPoint, HDC, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows::Win32::Storage::FileSystem::{
    CopyFileExW, MoveFileExW, MoveFileWithProgressW, COPYFILE_FLAGS, COPYPROGRESSROUTINE_PROGRESS,
    LPPROGRESS_ROUTINE_CALLBACK_REASON, MOVEFILE_COPY_ALLOWED, MOVE_FILE_FLAGS, MOVEFILE_REPLACE_EXISTING,
    PROGRESS_CANCEL, PROGRESS_CONTINUE,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, settings_msg, want_dark};
use aether_core::fmt::fmt_bytes;
use crate::wide::{pcw, to_wide_z};

const CLASS: &str = "AetherRSCopyDlg";
const TIMER_UI: usize = 1;

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn fmt_count(n: usize) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(bytes.len() + bytes.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

fn fmt_speed(bps: f64) -> String {
    if !bps.is_finite() || bps <= 0.5 {
        return "0 B/s".into();
    }
    const GB: f64 = 1_073_741_824.0;
    const MB: f64 = 1_048_576.0;
    const KB: f64 = 1_024.0;
    if bps >= GB {
        format!("{:.2} GB/s", bps / GB)
    } else if bps >= 100.0 * MB {
        format!("{:.0} MB/s", bps / MB)
    } else if bps >= MB {
        format!("{:.1} MB/s", bps / MB)
    } else if bps >= KB {
        format!("{:.1} KB/s", bps / KB)
    } else {
        format!("{:.0} B/s", bps)
    }
}

/// Bytes per second for one sample; zero when no time has passed.
pub fn sample_bps(delta_bytes: u64, dt_secs: f64) -> f64 {
    if dt_secs <= 0.0 {
        return 0.0;
    }
    delta_bytes as f64 / dt_secs
}

/// Exponential smoothing of the speed; the first real sample is taken as is.
pub fn smooth_speed(prev_bps: f64, inst_bps: f64) -> f64 {
    if prev_bps <= 1.0 {
        inst_bps
    } else {
        prev_bps * 0.70 + inst_bps * 0.30
    }
}

/// Whole seconds left, or None while the speed is too low to estimate.
pub fn eta_secs(rem_bytes: u64, speed_bps: f64) -> Option<u64> {
    if rem_bytes == 0 || !speed_bps.is_finite() || speed_bps <= 1024.0 {
        return None;
    }
    Some((rem_bytes as f64 / speed_bps).ceil() as u64)
}

/// Percentage by bytes, 0..=100; an empty transfer counts as done.
pub fn percent_done(done: u64, total: u64) -> u32 {
    if total == 0 {
        return 100;
    }
    ((done.min(total) as u128 * 100) / total as u128) as u32
}

fn same_volume(a: &Path, b: &Path) -> bool {
    let ap = a.to_string_lossy();
    let bp = b.to_string_lossy();
    let ab = ap.as_bytes();
    let bb = bp.as_bytes();
    ab.len() >= 2 && bb.len() >= 2 && ab[1] == b':' && bb[1] == b':' && ab[0].eq_ignore_ascii_case(&bb[0])
}

#[derive(Clone, Default)]
pub struct ProgressSnap {
    pub is_move: bool,
    pub from_label: String,
    pub to_label: String,
    pub current_name: String,
    pub total_files: usize,
    pub done_files: usize,
    pub total_bytes: u64,
    pub done_bytes: u64,
    pub speed_bps: f64,
    pub history: Vec<f32>,
    pub finished: bool,
    pub cancelled: bool,
    pub error: Option<String>,
    /// Another copy uses the same slow disk; this one starts after it.
    pub waiting: bool,
    /// The transfer waits for an answer about this item.
    pub question: Option<Problem>,
    /// What was not transferred. Final once `finished` is set; the window then offers another try.
    pub failed: Vec<Problem>,
    /// Everything was tried and `failed` is not empty: "Try again" or close.
    pub asking_again: bool,
}

/// True when `dest` is `src` or lies below it (junction targets resolved), so a folder
/// cannot be copied or moved into itself.
pub fn is_into_self(src: &Path, dest: &Path) -> bool {
    let norm = |p: &Path| -> String {
        // The destination may not exist yet. Its nearest existing folder decides then: a short name such as
        // RUNNER~1 or a link further up would otherwise hide that the folder is copied into itself, without end.
        let c = p
            .ancestors()
            .find_map(|a| Some(std::fs::canonicalize(a).ok()?.join(p.strip_prefix(a).ok()?)))
            .unwrap_or_else(|| p.to_path_buf());
        let s = c.to_string_lossy().replace('/', "\\");
        s.strip_prefix(r"\\?\").unwrap_or(&s).trim_end_matches('\\').to_ascii_lowercase()
    };
    let (s, d) = (norm(src), norm(dest));
    d == s || d.starts_with(&format!("{s}\\"))
}

/// Symlinks and junctions are never followed or copied; their targets are other data.
fn is_link(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
}

/// File count and byte total under `dir`, without following links.
fn tree_stats(dir: &Path) -> (usize, u64) {
    let (mut files, mut bytes) = (0usize, 0u64);
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for ent in rd.flatten() {
            let Ok(ft) = ent.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                stack.push(ent.path());
            } else if ft.is_file() {
                files += 1;
                bytes += ent.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    (files, bytes)
}

/// Win32 paths longer than MAX_PATH need the `\\?\` prefix; std adds it itself, raw calls do not.
pub fn long_path_wide(p: &Path) -> Vec<u16> {
    let s = p.to_string_lossy().replace('/', "\\");
    let full = if s.len() < 240 || s.starts_with(r"\\?\") {
        s
    } else if let Some(rest) = s.strip_prefix(r"\\") {
        format!(r"\\?\UNC\{rest}")
    } else {
        format!(r"\\?\{s}")
    };
    to_wide_z(&full)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    Pause,
    Cancel,
    ToggleDetails,
    Say(Answer),
    CopyList,
}

struct AppState {
    dark: bool,
    scale: f32,
    w: f32,
    h: f32,
    details: bool,
    demo: bool,
    paused: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    live_bytes: Arc<AtomicU64>,
    snap: Arc<Mutex<ProgressSnap>>,
    /// The answer to `ProgressSnap::question`, taken by the worker.
    reply: Arc<Mutex<Option<Answer>>>,
    /// The window was closed: it goes away once the worker has cleaned up.
    closing: Option<Instant>,
    /// The question the user has already been alerted to.
    alerted: bool,
    started_at: Instant,
    last_sample_t: Instant,
    last_sample_b: u64,
    sampled: bool,
    last_island_t: Instant,
    finished_at: Option<Instant>,
    hover: Option<usize>,
    hits: Vec<(Rect, Hit)>,
    tracking: bool,
    msg_settings: u32,
}

thread_local! {
    static STATE: RefCell<Option<Box<AppState>>> = const { RefCell::new(None) };
}

fn unique_dest(dest_root: &Path, name: &std::ffi::OsStr, is_dir: bool) -> PathBuf {
    let base = dest_root.join(name);
    if !base.exists() {
        return base;
    }
    let name_s = name.to_string_lossy();
    let (stem, ext) = if is_dir {
        (name_s.as_ref(), "")
    } else if let Some(dot) = name_s.rfind('.') {
        if dot > 0 {
            (&name_s[..dot], &name_s[dot..])
        } else {
            (name_s.as_ref(), "")
        }
    } else {
        (name_s.as_ref(), "")
    };
    let first = dest_root.join(format!("{stem} - Copy{ext}"));
    if !first.exists() {
        return first;
    }
    for k in 2..=9999 {
        let cand = dest_root.join(format!("{stem} - Copy ({k}){ext}"));
        if !cand.exists() {
            return cand;
        }
    }
    base
}

/// Top-level transfer plan: `(source, final target, target existed before)`. Computed once, so the
/// progress worker and the undo journal agree on every "- Copy" / "(2)" name.
type Plan = Vec<(PathBuf, PathBuf, bool)>;

fn plan_targets(sources: &[PathBuf], dest_root: &Path, is_move: bool, keep_both: bool) -> Plan {
    let mut out = Plan::new();
    let dest_s = dest_root.to_string_lossy();
    for s in sources {
        let Some(name) = s.file_name() else { continue };
        let is_dir = s.is_dir();
        if !is_dir && !s.is_file() {
            continue;
        }
        let same_dir = s.parent().is_some_and(|p| p.to_string_lossy().eq_ignore_ascii_case(&dest_s));
        if is_move && same_dir {
            continue;
        }
        let target = if same_dir {
            unique_dest(dest_root, name, is_dir)
        } else if keep_both && dest_root.join(name).exists() {
            numbered_dest(dest_root, name, is_dir)
        } else {
            dest_root.join(name)
        };
        let existed = target.exists();
        out.push((s.clone(), target, existed));
    }
    out
}

/// "name (2).ext", "name (3).ext", ... like Windows "Keep both files".
fn numbered_dest(dest_root: &Path, name: &std::ffi::OsStr, is_dir: bool) -> PathBuf {
    let name_s = name.to_string_lossy();
    let (stem, ext) = match name_s.rfind('.') {
        Some(dot) if dot > 0 && !is_dir => (&name_s[..dot], &name_s[dot..]),
        _ => (name_s.as_ref(), ""),
    };
    for k in 2..=9999 {
        let cand = dest_root.join(format!("{stem} ({k}){ext}"));
        if !cand.exists() {
            return cand;
        }
    }
    dest_root.join(name)
}

/// Removes folders bottom-up, but only the ones that are empty. A folder that still holds
/// anything (a file added during the move, an unreadable item, a link we did not move) stays.
/// Links are never followed, so nothing outside the source tree is touched.
fn remove_empty_tree(dir: &Path) {
    if !is_link(dir) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for ent in rd.flatten() {
                let p = ent.path();
                if ent.file_type().is_ok_and(|t| t.is_dir()) && !is_link(&p) {
                    remove_empty_tree(&p);
                }
            }
        }
    }
    if std::fs::remove_dir(dir).is_err() {
        // Folders with a custom icon are marked read-only, which blocks removal even when they are empty.
        if let Ok(m) = std::fs::metadata(dir) {
            let mut p = m.permissions();
            if p.readonly() {
                #[allow(clippy::permissions_set_readonly_false)]
                p.set_readonly(false);
                let _ = std::fs::set_permissions(dir, p);
                let _ = std::fs::remove_dir(dir);
            }
        }
    }
}

/// Expands the plan into file jobs. Links found inside folders are counted in `links`, not followed.
fn collect_files(
    plan: &[(PathBuf, PathBuf, bool)],
    links: &mut usize,
    unreadable: &mut Vec<Problem>,
) -> Vec<(PathBuf, PathBuf, u64)> {
    let mut out = Vec::new();
    for (s, target, _) in plan {
        if s.is_file() {
            let sz = s.metadata().map(|m| m.len()).unwrap_or(0);
            out.push((s.clone(), target.clone(), sz));
        } else if s.is_dir() {
            let _ = std::fs::create_dir_all(target);
            let mut stack = vec![(s.clone(), target.clone())];
            while let Some((src_d, dst_d)) = stack.pop() {
                // A folder or entry we cannot list is not copied, so the source must be kept.
                let rd = match std::fs::read_dir(&src_d) {
                    Ok(rd) => rd,
                    Err(e) => {
                        unreadable.push(Problem::new(&src_d, e.raw_os_error().unwrap_or(0) as u32));
                        continue;
                    }
                };
                for ent in rd {
                    let ent = match ent {
                        Ok(ent) => ent,
                        Err(e) => {
                            unreadable.push(Problem::new(&src_d, e.raw_os_error().unwrap_or(0) as u32));
                            continue;
                        }
                    };
                    let p = ent.path();
                    let t = dst_d.join(ent.file_name());
                    // DirEntry::file_type does not follow links, so loops through junctions cannot happen.
                    let Ok(ft) = ent.file_type() else {
                        unreadable.push(Problem::new(&p, 0));
                        continue;
                    };
                    if ft.is_symlink() {
                        *links += 1;
                        continue;
                    }
                    if ft.is_dir() {
                        let _ = std::fs::create_dir_all(&t);
                        stack.push((p, t));
                    } else if ft.is_file() {
                        let sz = ent.metadata().map(|m| m.len()).unwrap_or(0);
                        out.push((p, t, sz));
                    }
                }
            }
        }
    }
    out
}

/// Undo journal read by File Explorer's Ctrl+Z: blocks of `OP\t<epoch_ms>\t<move|copy>`
/// followed by `ITEM\t<source>\t<target>` for every item created/moved.
/// Replaced items are omitted (their old content cannot be restored automatically).
pub fn undo_journal_path() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("AetherRS")
        .join("copy-undo.txt")
}

fn write_undo_journal(pairs: &[(PathBuf, PathBuf)], is_move: bool, path: &Path) {
    use std::io::Write;
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let mut text = format!("OP\t{ms}\t{}\n", if is_move { "move" } else { "copy" });
    let mut any = false;
    for (s, t) in pairs {
        if t.exists() {
            text.push_str(&format!("ITEM\t{}\t{}\n", s.display(), t.display()));
            any = true;
        }
    }
    if !any {
        return;
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // Keep file bounded if nobody runs File Explorer Ctrl+Z for a long time.
    if std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) > 256 * 1024 {
        aether_core::save::keep(&path, text);
        return;
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = f.write_all(text.as_bytes());
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Clash {
    Replace,
    ReplaceIfNewer,
    KeepBoth,
    Skip,
    Cancel,
}

/// True when `src` has a strictly newer modification timestamp than `dst` (safe fallback: false if unreadable).
pub fn is_source_newer(src: &Path, dst: &Path) -> bool {
    let Ok(sm) = std::fs::metadata(src).and_then(|m| m.modified()) else { return false };
    let Ok(dm) = std::fs::metadata(dst).and_then(|m| m.modified()) else { return false };
    sm > dm
}

fn fmt_clash_size(b: u64) -> String {
    if b < 1024 {
        format!("{b} B")
    } else if b < 1024 * 1024 {
        format!("{:.1} KB", b as f64 / 1024.0)
    } else if b < 1024 * 1024 * 1024 {
        format!("{:.2} MB", b as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", b as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

fn fmt_clash_time(t: std::time::SystemTime) -> String {
    let Ok(d) = t.duration_since(std::time::UNIX_EPOCH) else { return "unknown date".into() };
    let secs = d.as_secs() as i64;
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    // Howard Hinnant civil_from_days (UTC)
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02} UTC", sod / 3600, (sod % 3600) / 60)
}

/// Build a concise side-by-side comparison summary for conflicting source & destination items (P0.2).
pub fn describe_clash(clash: &[PathBuf], dest: &Path, is_move: bool) -> String {
    let verb = if is_move { "Moving" } else { "Copying" };
    let folder = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| dest.display().to_string());
    let mut lines = vec![format!("{verb} to \"{folder}\".")];
    if let Some(src) = clash.first() {
        if let Some(name) = src.file_name() {
            let dst = dest.join(name);
            let sm = std::fs::metadata(src).ok();
            let dm = std::fs::metadata(&dst).ok();
            if let (Some(sm), Some(dm)) = (sm, dm) {
                let s_sz = if sm.is_dir() { "Folder".into() } else { fmt_clash_size(sm.len()) };
                let d_sz = if dm.is_dir() { "Folder".into() } else { fmt_clash_size(dm.len()) };
                let s_tm = sm.modified().ok().map(fmt_clash_time).unwrap_or_else(|| "unknown".into());
                let d_tm = dm.modified().ok().map(fmt_clash_time).unwrap_or_else(|| "unknown".into());
                let verdict = match (sm.modified().ok(), dm.modified().ok()) {
                    (Some(a), Some(b)) if a > b => "Source is newer",
                    (Some(a), Some(b)) if a < b => "Destination is newer",
                    (Some(_), Some(_)) => "Same modification time",
                    _ => "Dates unavailable",
                };
                lines.push(String::new());
                lines.push(format!("Source:      {s_sz}  ({s_tm})"));
                lines.push(format!("Destination: {d_sz}  ({d_tm})"));
                lines.push(format!("Comparison:  {verdict}"));
                if clash.len() > 1 {
                    let newer_cnt = clash.iter().filter(|s| s.file_name().is_some_and(|n| is_source_newer(s, &dest.join(n)))).count();
                    lines.push(format!("({newer_cnt} of {} conflicting items are newer in source)", clash.len()));
                }
            }
        }
    }
    lines.join("\n")
}

/// Items whose name already exists in another destination folder (same-folder copies get "- Copy").
fn clashing(sources: &[PathBuf], dest: &Path) -> Vec<PathBuf> {
    let dest_s = dest.to_string_lossy();
    sources
        .iter()
        .filter(|s| {
            let same_dir = s.parent().is_some_and(|p| p.to_string_lossy().eq_ignore_ascii_case(&dest_s));
            !same_dir && s.file_name().is_some_and(|n| dest.join(n).exists())
        })
        .cloned()
        .collect()
}

/// Ask once, like Explorer's "Replace or Skip Files". Falls back to "Keep both" (never loses data).
fn ask_clash(clash: &[PathBuf], dest: &Path, is_move: bool) -> Clash {
    use windows::core::{s, w, HRESULT, HSTRING};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::Win32::UI::Controls::{
        TASKDIALOGCONFIG, TASKDIALOG_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION, TDF_USE_COMMAND_LINKS,
    };
    type TaskDialogIndirectFn = unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut windows::core::BOOL) -> HRESULT;
    let first = clash.first().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let main = HSTRING::from(if clash.len() == 1 {
        format!("The destination already has an item named \"{first}\"")
    } else {
        format!("The destination has {} items with the same names", clash.len())
    });
    let content = HSTRING::from(describe_clash(clash, dest, is_move));
    let buttons = [
        TASKDIALOG_BUTTON { nButtonID: 100, pszButtonText: w!("Replace the files in the destination") },
        TASKDIALOG_BUTTON { nButtonID: 103, pszButtonText: w!("Replace only if newer\nOverwrites older destination files and skips the rest") },
        TASKDIALOG_BUTTON { nButtonID: 101, pszButtonText: w!("Keep both\nNew items get a number, like \"name (2)\"") },
        TASKDIALOG_BUTTON { nButtonID: 102, pszButtonText: w!("Skip these files") },
    ];
    #[allow(clippy::field_reassign_with_default)]
    let mut cfg = TASKDIALOGCONFIG::default();
    cfg.cbSize = std::mem::size_of::<TASKDIALOGCONFIG>() as u32;
    cfg.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_USE_COMMAND_LINKS;
    cfg.pszWindowTitle = if is_move { w!("Moving files") } else { w!("Copying files") };
    cfg.pszMainInstruction = PCWSTR(main.as_ptr());
    cfg.pszContent = PCWSTR(content.as_ptr());
    cfg.cButtons = buttons.len() as u32;
    cfg.pButtons = buttons.as_ptr();
    cfg.nDefaultButton = 101;
    cfg.Anonymous1.pszMainIcon = windows::Win32::UI::WindowsAndMessaging::IDI_WARNING;
    let mut pressed = 0i32;
    // SAFETY: dynamically resolve TaskDialogIndirect (ComCtl32 v6) so unmanifested test runners also load cleanly.
    let hr = unsafe {
        let hmod = LoadLibraryW(w!("comctl32.dll")).ok();
        let f: Option<TaskDialogIndirectFn> = hmod
            .and_then(|m| GetProcAddress(m, s!("TaskDialogIndirect")))
            .map(|p| std::mem::transmute(p));
        match f {
            Some(func) => func(&cfg, &mut pressed, std::ptr::null_mut(), std::ptr::null_mut()),
            None => HRESULT(-1),
        }
    };
    if hr.is_err() {
        return Clash::KeepBoth;
    }
    match pressed {
        100 => Clash::Replace,
        103 => Clash::ReplaceIfNewer,
        101 => Clash::KeepBoth,
        102 => Clash::Skip,
        _ => Clash::Cancel,
    }
}

struct ProgressCtx {
    paused: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    live_bytes: Arc<AtomicU64>,
    base_bytes: u64,
}

fn publish_island_transfer_async(is_move: bool, name: String, done: u64, total: u64, bps: f64) {
    std::thread::spawn(move || {
        let frac = if total > 0 { (done as f64 / total as f64).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let pct = (frac * 100.0).round() as u32;
        let verb = if is_move { "Moving" } else { "Copying" };
        let speed = if bps > 1.0 { fmt_speed(bps) } else { format!("{pct}%") };
        let act = aether_island_sdk::Activity::new("aethercopy:transfer", "Aether Copy", format!("{verb} {name}"))
            .category(aether_island_sdk::ActivityCategory::Transfer)
            .priority(aether_island_sdk::ActivityPriority::High)
            .subtitle(format!("{} / {} · {}", fmt_bytes(done), fmt_bytes(total), speed))
            .badge(format!("{pct}%"))
            .progress(frac)
            .transient_ms(5000);
        let _ = aether_island_sdk::send_to_island(&aether_island_sdk::WireMessage::Upsert(act));
    });
}

fn notify_shell_dir(dir: &Path) {
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_UPDATEDIR, SHCNF_PATHW};
    let w = to_wide_z(&dir.to_string_lossy());
    unsafe {
        SHChangeNotify(SHCNE_UPDATEDIR, SHCNF_PATHW, Some(w.as_ptr() as *const c_void), None);
    }
}

/// The Win32 error behind a `windows` crate error.
fn win_code(e: &windows::core::Error) -> u32 {
    (e.code().0 as u32) & 0xFFFF
}

/// Temporary name beside `dst` for an in-progress copy.
fn temp_sibling(dst: &Path) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let name = dst.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    dst.with_file_name(format!(".{name}.{}-{n}.aethertmp", std::process::id()))
}

unsafe extern "system" fn copy_progress_cb(
    _total_file_size: i64,
    total_bytes_transferred: i64,
    _stream_size: i64,
    _stream_bytes_transferred: i64,
    _stream_number: u32,
    _callback_reason: LPPROGRESS_ROUTINE_CALLBACK_REASON,
    _source_file: HANDLE,
    _dest_file: HANDLE,
    data: *const c_void,
) -> COPYPROGRESSROUTINE_PROGRESS {
    if data.is_null() {
        return PROGRESS_CONTINUE;
    }
    let ctx = &*(data as *const ProgressCtx);
    if ctx.cancelled.load(Ordering::Relaxed) {
        return PROGRESS_CANCEL;
    }
    while ctx.paused.load(Ordering::Relaxed) && !ctx.cancelled.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(60));
    }
    if ctx.cancelled.load(Ordering::Relaxed) {
        return PROGRESS_CANCEL;
    }
    // Lock-free atomic store (~2 ns): zero mutex contention and zero blocking IPC on the I/O hot path!
    let done = ctx.base_bytes.saturating_add(total_bytes_transferred.max(0) as u64);
    ctx.live_bytes.store(done, Ordering::Relaxed);
    PROGRESS_CONTINUE
}

/// The failed items as text for the clipboard.
fn failed_text(list: &[Problem]) -> String {
    list.iter().map(|p| format!("{}\t{}", p.path.display(), p.reason)).collect::<Vec<_>>().join("\r\n")
}

/// Show the question and wait for a button. Closing the window counts as Cancel.
fn wait_answer(q: Question, snap: &Mutex<ProgressSnap>, reply: &Mutex<Option<Answer>>, cancelled: &AtomicBool) -> Answer {
    if let Ok(mut r) = reply.lock() {
        *r = None;
    }
    if let Ok(mut s) = snap.lock() {
        match q {
            Question::Item(p) => s.question = Some(p.clone()),
            Question::Summary(list) => {
                s.failed = list.to_vec();
                s.asking_again = true;
            }
        }
    }
    let answer = loop {
        if cancelled.load(Ordering::Relaxed) {
            break Answer::Cancel;
        }
        if let Some(a) = reply.lock().ok().and_then(|mut r| r.take()) {
            break a;
        }
        std::thread::sleep(Duration::from_millis(40));
    };
    if let Ok(mut s) = snap.lock() {
        s.question = None;
        s.asking_again = false;
    }
    answer
}

#[allow(clippy::too_many_arguments)]
fn spawn_transfer(
    sources: Vec<PathBuf>,
    dest: PathBuf,
    is_move: bool,
    keep_both: bool,
    paused: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    live_bytes: Arc<AtomicU64>,
    snap: Arc<Mutex<ProgressSnap>>,
    reply: Arc<Mutex<Option<Answer>>>,
) {
    std::thread::spawn(move || {
        let turn = turn::wait(&sources, &dest, is_move, &snap, &reply, &cancelled);
        let mut ask = |q: Question| wait_answer(q, &snap, &reply, &cancelled);
        run_transfer_asking(
            &sources,
            &dest,
            is_move,
            keep_both,
            &paused,
            &cancelled,
            &live_bytes,
            &snap,
            Some(&undo_journal_path()),
            &mut ask,
        );
        drop(turn);
        std::thread::spawn(|| {
            let _ = aether_island_sdk::send_to_island(&aether_island_sdk::WireMessage::Dismiss {
                id: "aethercopy:transfer".into(),
            });
        });
    });
}

/// The transfer engine. Runs synchronously; `spawn_transfer` calls it on a worker thread.
/// `undo_journal` is the file Ctrl+Z reads; `None` leaves no journal (used by tests).
#[allow(clippy::too_many_arguments)]
pub fn run_transfer(
    sources: &[PathBuf],
    dest: &Path,
    is_move: bool,
    keep_both: bool,
    paused: &Arc<AtomicBool>,
    cancelled: &Arc<AtomicBool>,
    live_bytes: &Arc<AtomicU64>,
    snap: &Arc<Mutex<ProgressSnap>>,
    undo_journal: Option<&Path>,
) {
    run_transfer_asking(sources, dest, is_move, keep_both, paused, cancelled, live_bytes, snap, undo_journal, &mut |_| Answer::Skip)
}

/// `run_transfer` that asks what to do about an item it could not transfer. `ask` may block.
#[allow(clippy::too_many_arguments)]
pub fn run_transfer_asking(
    sources: &[PathBuf],
    dest: &Path,
    is_move: bool,
    keep_both: bool,
    paused: &Arc<AtomicBool>,
    cancelled: &Arc<AtomicBool>,
    live_bytes: &Arc<AtomicU64>,
    snap: &Arc<Mutex<ProgressSnap>>,
    undo_journal: Option<&Path>,
    ask: Ask,
) {
    let fail = |msg: String| {
        if let Ok(mut s) = snap.lock() {
            s.error = Some(msg);
            s.finished = true;
        }
    };
    if let Some(bad) = sources.iter().find(|s| s.is_dir() && !is_link(s) && is_into_self(s, dest)) {
        fail(format!("Cannot {} {} into itself", if is_move { "move" } else { "copy" }, bad.display()));
        return;
    }
    if let Err(e) = std::fs::create_dir_all(dest) {
        fail(format!("Cannot open {}: {}", dest.display(), describe(e.raw_os_error().unwrap_or(0) as u32)));
        return;
    }
    let mut skipped_links = 0usize;
    let sources: Vec<PathBuf> = sources
        .iter()
        .filter(|s| {
            let link = is_link(s);
            skipped_links += usize::from(link);
            !link
        })
        .cloned()
        .collect();
    let sources = &sources[..];
    // An item that vanished since it was picked: say so instead of leaving it out silently.
    let mut failed: Vec<Problem> = sources
        .iter()
        .filter_map(|s| std::fs::symlink_metadata(s).err().map(|e| Problem::new(s, e.raw_os_error().unwrap_or(2) as u32)))
        .collect();
    let plan = plan_targets(sources, dest, is_move, keep_both);
    let dest = dest.to_path_buf();
    let paused = Arc::clone(paused);
    let cancelled = Arc::clone(cancelled);
    let live_bytes = Arc::clone(live_bytes);
    let snap = Arc::clone(snap);
    let mut remaining: Plan = Plan::new();
        // Items really transferred so far. Written to the undo journal even when the
        // transfer is cancelled or fails half way, so Ctrl+Z restores what did move.
        let mut done_pairs: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut fast_moved_count: usize = 0;
        let mut fast_bytes: u64 = 0;
        let mut move_src_dirs: Vec<PathBuf> = Vec::new();

        // Fast-path O(1) atomic directory rename when moving folders on the SAME volume!
        for (s, target, existed) in &plan {
            if cancelled.load(Ordering::Relaxed) {
                break;
            }
            if is_move && s.is_dir() && !target.exists() && same_volume(s, &dest) {
                let sw = long_path_wide(s);
                let dw = long_path_wide(target);
                // Count the tree first so progress reports real files and bytes, not one "folder".
                let (n, b) = tree_stats(s);
                if unsafe { MoveFileExW(pcw(&sw), pcw(&dw), MOVE_FILE_FLAGS(0)) }.is_ok() {
                    fast_moved_count += n;
                    fast_bytes += b;
                    done_pairs.push((s.clone(), target.clone()));
                    if let Ok(mut st) = snap.lock() {
                        st.current_name = s.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        st.done_files = fast_moved_count;
                        st.done_bytes = fast_bytes;
                    }
                    continue;
                }
            }
            if is_move && s.is_dir() {
                move_src_dirs.push(s.clone());
            }
            remaining.push((s.clone(), target.clone(), *existed));
        }

        // Folders that could not be listed: their contents were not copied, so the source is kept.
        let jobs = collect_files(&remaining, &mut skipped_links, &mut failed);
        let total_files = fast_moved_count + jobs.len();
        let total_bytes: u64 = jobs.iter().map(|j| j.2).sum();
        if let Ok(mut s) = snap.lock() {
            s.total_files = total_files.max(1);
            s.total_bytes = total_bytes + fast_bytes;
            s.done_files = fast_moved_count;
        }
        let mut done_bytes = fast_bytes;
        // Only files that did not exist before the transfer can be undone by deleting them.
        let fresh: Vec<bool> = jobs.iter().map(|j| !j.1.exists()).collect();
        let mut ctx = ProgressCtx {
            paused: Arc::clone(&paused),
            cancelled: Arc::clone(&cancelled),
            live_bytes: Arc::clone(&live_bytes),
            base_bytes: 0,
        };

        let mut queue: Vec<usize> = (0..jobs.len()).collect();
        let mut settled = 0usize;
        let mut skip_all = false;
        'rounds: loop {
        let mut again: Vec<(usize, Problem)> = Vec::new();
        for &idx in &queue {
            let (src, dst, sz) = &jobs[idx];
            if cancelled.load(Ordering::Relaxed) {
                break;
            }
            while paused.load(Ordering::Relaxed) && !cancelled.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(60));
            }
            if cancelled.load(Ordering::Relaxed) {
                break;
            }
            let cur_name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            ctx.base_bytes = done_bytes;
            if let Ok(mut s) = snap.lock() {
                s.current_name = cur_name;
                s.done_files = fast_moved_count + settled;
            }
            if let Some(parent) = dst.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let src_w = long_path_wide(src);
            let dst_w = long_path_wide(dst);
            let data_ptr = &ctx as *const ProgressCtx as *const c_void;

            let mut tries = 0u32;
            let ok = loop {
            // Same-volume moves are a single atomic rename and cannot leave a partial file.
            // Everything else copies to a temporary name first, so an existing destination
            // survives a cancel or error and only a complete copy replaces it.
            let result: Result<(), u32> = if is_move && same_volume(src, dst) {
                unsafe {
                    MoveFileWithProgressW(
                        pcw(&src_w),
                        pcw(&dst_w),
                        Some(copy_progress_cb),
                        Some(data_ptr),
                        MOVEFILE_COPY_ALLOWED | MOVEFILE_REPLACE_EXISTING,
                    )
                }
                .map_err(|e| win_code(&e))
            } else {
                let tmp = temp_sibling(dst);
                let tmp_w = long_path_wide(&tmp);
                let mut cancel_flag = BOOL(0);
                // Native Win32 kernel-cached transfer: NO WRITE_THROUGH / NO_BUFFERING so SSD/NVMe runs at full speed!
                let copied = unsafe {
                    CopyFileExW(
                        pcw(&src_w),
                        pcw(&tmp_w),
                        Some(copy_progress_cb),
                        Some(data_ptr),
                        Some(&mut cancel_flag),
                        COPYFILE_FLAGS(0),
                    )
                }
                .map_err(|e| win_code(&e));
                let swapped = copied.and_then(|_| {
                    unsafe { MoveFileExW(pcw(&tmp_w), pcw(&dst_w), MOVEFILE_REPLACE_EXISTING) }.map_err(|e| win_code(&e))
                });
                if swapped.is_err() {
                    let _ = std::fs::remove_file(&tmp);
                }
                // The source goes only after the copy is in place under its final name.
                swapped.and_then(|_| {
                    if is_move { std::fs::remove_file(src).map_err(|e| e.raw_os_error().unwrap_or(5) as u32) } else { Ok(()) }
                })
            };

            let Err(code) = result else { break true };
            if cancelled.load(Ordering::Relaxed) {
                break false;
            }
            // Virus scanners and indexers hold a new file for a moment: that is not worth a question.
            tries += 1;
            if problem::is_busy(code) && tries <= 3 {
                std::thread::sleep(Duration::from_millis(120 * tries as u64));
                continue;
            }
            let p = Problem::new(src, code);
            let answer = if skip_all { Answer::Skip } else { ask(Question::Item(&p)) };
            match answer {
                Answer::Retry => {
                    tries = 0;
                    live_bytes.store(done_bytes, Ordering::Relaxed);
                    continue;
                }
                Answer::SkipAll => skip_all = true,
                Answer::Skip => {}
                Answer::Cancel => cancelled.store(true, Ordering::Relaxed),
            }
            if !cancelled.load(Ordering::Relaxed) {
                again.push((idx, p));
            }
            break false;
            };

            if ok {
                settled += 1;
                if fresh[idx] {
                    done_pairs.push((src.clone(), dst.clone()));
                }
                done_bytes = done_bytes.saturating_add(*sz);
                live_bytes.store(done_bytes, Ordering::Relaxed);
                if let Ok(mut s) = snap.lock() {
                    s.done_bytes = done_bytes;
                    s.done_files = fast_moved_count + settled;
                }
            }
        }
        failed.retain(|p| !jobs.iter().any(|j| j.0 == p.path));
        failed.extend(again.iter().map(|(_, p)| p.clone()));
        if failed.is_empty() || cancelled.load(Ordering::Relaxed) {
            break 'rounds;
        }
        if ask(Question::Summary(&failed)) != Answer::Retry {
            break 'rounds;
        }
        skip_all = false;
        queue = again.into_iter().map(|(i, _)| i).collect();
        }
        if !failed.is_empty() {
            if let Ok(mut s) = snap.lock() {
                let verb = if is_move { "move" } else { "copy" };
                s.error = Some(match &failed[..] {
                    [one] => format!("Could not {verb} {}: {}", one.path.display(), one.reason),
                    many => format!("Could not {verb} {} items", many.len()),
                });
                s.failed = failed.clone();
            }
        }

        // Links were not copied, so the source tree must stay: report it before any source folder is removed.
        if skipped_links > 0 {
            if let Ok(mut s) = snap.lock() {
                if s.error.is_none() {
                    s.error = Some(format!("Skipped {skipped_links} junction(s) or symbolic link(s)"));
                }
            }
        }

        // Remove empty source folders after a clean cross-volume move.
        if is_move && !cancelled.load(Ordering::Relaxed) {
            let has_err = snap.lock().is_ok_and(|s| s.error.is_some());
            if !has_err {
                for d in &move_src_dirs {
                    remove_empty_tree(d);
                }
            }
        }

        notify_shell_dir(&dest);
        if is_move {
            if let Some(sp) = sources.first().and_then(|p| p.parent()) {
                notify_shell_dir(sp);
            }
        }

        if let Some(journal) = undo_journal {
            // After a complete transfer undo works on whole items, so a copied folder goes away as one; after a
            // cancelled or failed one only on what really arrived.
            let clean = !cancelled.load(Ordering::Relaxed) && snap.lock().is_ok_and(|s| s.error.is_none());
            if clean {
                done_pairs = plan.iter().filter(|p| !p.2).map(|p| (p.0.clone(), p.1.clone())).collect();
            }
            write_undo_journal(&done_pairs, is_move, journal);
        }

        if let Ok(mut s) = snap.lock() {
            s.done_bytes = done_bytes;
            s.done_files = if cancelled.load(Ordering::Relaxed) || !failed.is_empty() { fast_moved_count + settled } else { total_files.max(1) };
            s.cancelled = cancelled.load(Ordering::Relaxed);
            s.finished = true;
        };
}

impl AppState {
    fn paint(&mut self, hdc: HDC) {
        let pw = (self.w * self.scale).round().max(1.0) as i32;
        let ph = (self.h * self.scale).round().max(1.0) as i32;
        Canvas::with_cached(pw, ph, self.scale, |c| {
            self.paint_inner(c);
            c.blit_with(hdc, &self.hits);
        });
    }

    fn paint_inner(&mut self, c: &Canvas) {
        c.set_mica(true);
        c.backdrop(self.dark);
        let mut hits: Vec<(Rect, Hit)> = Vec::new();

        let dark = self.dark;
        let text = if dark { rgba(246, 247, 250, 1.0) } else { rgba(22, 24, 30, 1.0) };
        let sub = if dark { rgba(172, 178, 190, 1.0) } else { rgba(90, 96, 110, 1.0) };
        let card = if dark { rgba(255, 255, 255, 0.055) } else { rgba(255, 255, 255, 0.88) };
        let border = if dark { rgba(255, 255, 255, 0.10) } else { rgba(15, 23, 42, 0.10) };
        let border_hov = if dark { rgba(255, 255, 255, 0.24) } else { rgba(15, 23, 42, 0.22) };
        let btn_bg = if dark { rgba(255, 255, 255, 0.085) } else { rgba(255, 255, 255, 0.92) };
        let btn_hov = if dark { rgba(255, 255, 255, 0.15) } else { rgba(236, 238, 245, 0.99) };
        let green = if dark { rgba(34, 197, 94, 1.0) } else { rgba(22, 163, 74, 1.0) };
        let green_hov = if dark { rgba(52, 211, 109, 1.0) } else { rgba(18, 145, 65, 1.0) };
        let amber = rgba(234, 179, 44, 1.0);
        let danger = rgba(239, 68, 68, 1.0);

        let f_h1 = Font::new("Segoe UI Variable Display", 15.0, 600, false, self.scale);
        let f_pct = Font::new("Cascadia Mono", 20.0, 600, false, self.scale);
        let f_body = Font::new("Segoe UI Variable Text", 12.5, 500, false, self.scale);
        let f_mono = Font::new("Cascadia Mono", 12.0, 500, false, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);
        let f_mono_sub = Font::new("Cascadia Mono", 11.5, 500, false, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 12.0, 600, true, self.scale);

        let snap = self.snap.lock().map(|g| g.clone()).unwrap_or(ProgressSnap {
            is_move: false,
            from_label: String::new(),
            to_label: String::new(),
            current_name: String::new(),
            total_files: 0,
            done_files: 0,
            total_bytes: 0,
            done_bytes: 0,
            speed_bps: 0.0,
            history: Vec::new(),
            finished: false,
            cancelled: false,
            error: None,
            ..Default::default()
        });
        let paused = self.paused.load(Ordering::Relaxed);
        let frac = if snap.total_bytes > 0 {
            (snap.done_bytes as f64 / snap.total_bytes as f64).clamp(0.0, 1.0) as f32
        } else if snap.finished {
            1.0
        } else {
            0.0
        };
        let pct = (frac * 100.0).round() as i32;

        let pad = 18.0;
        let verb = if snap.is_move { "Moving" } else { "Copying" };
        let head = if snap.question.is_some() {
            format!("{verb} is waiting for you")
        } else if snap.asking_again {
            let n = snap.failed.len();
            format!("{} item{} not {}", fmt_count(n), if n == 1 { " was" } else { "s were" }, if snap.is_move { "moved" } else { "copied" })
        } else if snap.cancelled {
            "Transfer cancelled".into()
        } else if snap.finished {
            format!("Completed {} {} items to {}", verb.to_lowercase(), fmt_count(snap.total_files), snap.to_label)
        } else if snap.waiting {
            "Waiting for another copy on this disk".into()
        } else {
            format!("{verb} {} items from {} to {}", fmt_count(snap.total_files), snap.from_label, snap.to_label)
        };
        c.text(&head, &f_h1, Rect { left: pad, top: 14.0, right: self.w - pad, bottom: 38.0 }, text);

        if snap.question.is_some() || snap.asking_again {
            let pal = [text, sub, card, border, btn_bg, btn_hov];
            match &snap.question {
                Some(p) => self.paint_question(c, p, snap.is_move, pal, &mut hits),
                None => self.paint_failed(c, &snap, pal, &mut hits),
            }
            self.hits = hits;
            return;
        }

        // Percentage + Pause/Cancel controls with crisp semantic emphasis
        let state_lbl = if snap.waiting { "Waiting".into() } else if paused { format!("{pct}% \u{2014} Paused") } else { format!("{pct}% complete") };
        let pause_w = if snap.waiting { 86.0 } else { 78.0 };
        let cancel_w = 74.0;
        let cancel_r = Rect { left: self.w - pad - cancel_w, top: 46.0, right: self.w - pad, bottom: 74.0 };
        let pause_r = Rect { left: cancel_r.left - pause_w - 8.0, top: 46.0, right: cancel_r.left - 8.0, bottom: 74.0 };
        c.text(&state_lbl, &f_pct, Rect { left: pad, top: 44.0, right: pause_r.left - 10.0, bottom: 76.0 }, text);

        let primary_ink = rgba(255, 255, 255, 1.0);
        // Pause / Resume / Start now control
        {
            let idx = hits.len();
            let hot = self.hover == Some(idx);
            let (lbl, hit, primary) = if snap.waiting {
                ("Start now", Hit::Say(Answer::Retry), true)
            } else if paused {
                ("Resume", Hit::Pause, true)
            } else {
                ("Pause", Hit::Pause, false)
            };
            if primary {
                c.fill(pause_r, 7.0, if hot { green_hov } else { green });
                c.stroke(pause_r, 7.0, rgba(255, 255, 255, if hot { 0.30 } else { 0.16 }), 1.0);
                c.text(lbl, &f_btn, pause_r, primary_ink);
            } else {
                c.fill(pause_r, 7.0, if hot { btn_hov } else { btn_bg });
                c.stroke(pause_r, 7.0, if hot { border_hov } else { border }, 1.0);
                c.text(lbl, &f_btn, pause_r, text);
            }
            hits.push((pause_r, hit));
        }
        // Cancel / Close control
        {
            let idx = hits.len();
            let hot = self.hover == Some(idx);
            if snap.finished {
                c.fill(cancel_r, 7.0, if hot { green_hov } else { green });
                c.stroke(cancel_r, 7.0, rgba(255, 255, 255, if hot { 0.30 } else { 0.16 }), 1.0);
                c.text("Close", &f_btn, cancel_r, primary_ink);
            } else if hot {
                c.fill(cancel_r, 7.0, rgba(239, 68, 68, if dark { 0.24 } else { 0.14 }));
                c.stroke(cancel_r, 7.0, rgba(239, 68, 68, 0.70), 1.0);
                c.text("Cancel", &f_btn, cancel_r, if dark { rgba(254, 202, 202, 1.0) } else { rgba(185, 28, 28, 1.0) });
            } else {
                c.fill(cancel_r, 7.0, btn_bg);
                c.stroke(cancel_r, 7.0, border, 1.0);
                c.text("Cancel", &f_btn, cancel_r, text);
            }
            hits.push((cancel_r, Hit::Cancel));
        }

        // Speed graph + progress bar card (Obsidian glass card with high-contrast telemetry)
        let gr = Rect { left: pad, top: 86.0, right: self.w - pad, bottom: 206.0 };
        crate::chrome::draw_card(c, gr, 10.0, dark, card, border);

        let graph_col = if snap.error.is_some() {
            danger
        } else if paused {
            amber
        } else {
            green
        };
        let graph_top = Color { a: if dark { 0.42 } else { 0.32 }, ..graph_col };
        let graph_bot = Color { a: 0.04, ..graph_col };

        let spd_str = if snap.waiting {
            "Waiting".to_string()
        } else if paused {
            "Paused".to_string()
        } else if snap.speed_bps > 0.5 {
            fmt_speed(snap.speed_bps)
        } else if snap.finished {
            "Complete".to_string()
        } else {
            "Calculating\u{2026}".to_string()
        };
        let spd_tag = "Speed:";
        let spd_tag_w = c.text_w(spd_tag, &f_sub);
        c.text(spd_tag, &f_sub, Rect { left: gr.left + 12.0, top: gr.top + 9.0, right: gr.left + 16.0 + spd_tag_w, bottom: gr.top + 26.0 }, sub);
        c.text(&spd_str, &f_mono, Rect { left: gr.left + 18.0 + spd_tag_w, top: gr.top + 8.0, right: gr.right - 120.0, bottom: gr.top + 26.0 }, text);

        // Right-aligned auto-scaling Y-axis peak label on top-right of graph
        let peak_mb = snap.history.iter().copied().fold(0.0f32, f32::max);
        let max_v = (peak_mb * 1.18).max(0.25);
        let peak_lbl = fmt_speed(max_v as f64 * 1_048_576.0);
        let peak_w = c.text_w(&peak_lbl, &f_mono_sub);
        c.text(
            &peak_lbl,
            &f_mono_sub,
            Rect { left: (gr.right - 12.0 - peak_w).max(gr.left + 140.0), top: gr.top + 9.0, right: gr.right - 10.0, bottom: gr.top + 26.0 },
            sub,
        );

        let plot = Rect { left: gr.left + 10.0, top: gr.top + 30.0, right: gr.right - 10.0, bottom: gr.bottom - 22.0 };
        c.fill(plot, 5.0, if dark { rgba(0, 0, 0, 0.16) } else { rgba(15, 23, 42, 0.035) });
        // Crisp horizontal reference gridlines
        let grid_c = if dark { rgba(255, 255, 255, 0.09) } else { rgba(15, 23, 42, 0.08) };
        let mid_y = (plot.top + plot.bottom) * 0.5;
        c.line(plot.left, plot.top, plot.right, plot.top, grid_c, 1.0);
        c.line(plot.left, mid_y, plot.right, mid_y, grid_c, 1.0);
        c.line(plot.left, plot.bottom, plot.right, plot.bottom, grid_c, 1.0);

        let norm: Vec<f32> = if snap.history.len() >= 2 {
            snap.history.iter().map(|&v| (v / max_v).clamp(0.0, 1.0)).collect()
        } else if let Some(&v) = snap.history.first() {
            let nv = (v / max_v).clamp(0.0, 1.0);
            vec![nv * 0.5, nv]
        } else {
            vec![0.0, 0.0]
        };
        c.area_grad(plot, 4.0, &norm, graph_top, graph_bot, graph_col, 2.2);

        // High-contrast progress bar at bottom of graph card
        let bar = Rect { left: gr.left + 10.0, top: gr.bottom - 14.0, right: gr.right - 10.0, bottom: gr.bottom - 6.0 };
        c.fill(bar, 4.0, if dark { rgba(255, 255, 255, 0.13) } else { rgba(15, 23, 42, 0.11) });
        c.stroke(bar, 4.0, border, 1.0);
        let fw = (bar.right - bar.left) * frac;
        if fw > 1.0 {
            let fill_r = Rect { left: bar.left, top: bar.top, right: bar.left + fw, bottom: bar.bottom };
            c.fill(fill_r, 4.0, graph_col);
            if fw > 8.0 {
                c.line(fill_r.left + 3.0, fill_r.top + 1.0, fill_r.right - 3.0, fill_r.top + 1.0, rgba(255, 255, 255, 0.28), 1.0);
            }
        }

        // Expandable details toggle + right-aligned tabular transfer bytes summary
        let det_r = Rect { left: pad, top: 214.0, right: pad + 118.0, bottom: 240.0 };
        let di = hits.len();
        let det_hot = self.hover == Some(di);
        c.fill(det_r, 6.0, if det_hot { btn_hov } else { btn_bg });
        c.stroke(det_r, 6.0, if det_hot { border_hov } else { border }, 1.0);
        c.text(if self.details { "\u{25B4} Fewer details" } else { "\u{25BE} More details" }, &f_btn, det_r, text);
        hits.push((det_r, Hit::ToggleDetails));

        if snap.total_bytes > 0 {
            let sum_s = format!("{} / {}", fmt_bytes(snap.done_bytes), fmt_bytes(snap.total_bytes));
            let sw = c.text_w(&sum_s, &f_mono_sub);
            c.text(
                &sum_s,
                &f_mono_sub,
                Rect { left: (self.w - pad - sw).max(det_r.right + 12.0), top: det_r.top + 5.0, right: self.w - pad + 2.0, bottom: det_r.bottom },
                sub,
            );
        }

        if let Some(ref err) = snap.error {
            let er = Rect { left: pad, top: 248.0, right: self.w - pad, bottom: 280.0 };
            c.fill(er, 7.0, rgba(239, 68, 68, if dark { 0.22 } else { 0.12 }));
            c.stroke(er, 7.0, rgba(239, 68, 68, 0.55), 1.0);
            c.text(err, &f_sub, Rect { left: er.left + 10.0, top: er.top + 6.0, right: er.right - 10.0, bottom: er.bottom - 6.0 }, rgba(248, 113, 113, 1.0));
        } else if self.details {
            let rem_bytes = snap.total_bytes.saturating_sub(snap.done_bytes);
            let rem_items = snap.total_files.saturating_sub(snap.done_files);
            let eta = if let Some(s) = eta_secs(rem_bytes, snap.speed_bps) {
                if s >= 60 { format!("About {} min {} sec", s / 60, s % 60) } else { format!("About {s} seconds") }
            } else if snap.finished {
                "Done".into()
            } else {
                "Calculating\u{2026}".into()
            };
            let rem_s = format!("{} ({})", fmt_count(rem_items), fmt_bytes(rem_bytes));
            let val_right = self.w - pad;
            let mut dy = 248.0;
            // Name row (left-aligned filename with ellipsis room)
            c.text("Name:", &f_sub, Rect { left: pad, top: dy, right: pad + 115.0, bottom: dy + 20.0 }, sub);
            c.text(snap.current_name.as_str(), &f_body, Rect { left: pad + 120.0, top: dy - 1.0, right: val_right, bottom: dy + 20.0 }, text);
            dy += 22.0;
            // Time remaining (right-aligned tabular)
            c.text("Time remaining:", &f_sub, Rect { left: pad, top: dy, right: pad + 120.0, bottom: dy + 20.0 }, sub);
            let eta_w = c.text_w(&eta, &f_mono);
            c.text(&eta, &f_mono, Rect { left: (val_right - eta_w).max(pad + 122.0), top: dy - 1.0, right: val_right + 2.0, bottom: dy + 20.0 }, text);
            dy += 22.0;
            // Items remaining (right-aligned tabular with thousand separators)
            c.text("Items remaining:", &f_sub, Rect { left: pad, top: dy, right: pad + 120.0, bottom: dy + 20.0 }, sub);
            let rem_w = c.text_w(&rem_s, &f_mono);
            c.text(&rem_s, &f_mono, Rect { left: (val_right - rem_w).max(pad + 122.0), top: dy - 1.0, right: val_right + 2.0, bottom: dy + 20.0 }, text);
        }

        self.hits = hits;
    }

    /// A row of buttons at the bottom right, first one highlighted.
    fn paint_buttons(&self, c: &Canvas, pal: [Color; 6], items: &[(&str, f32, Hit)], hits: &mut Vec<(Rect, Hit)>) {
        let f = Font::new("Segoe UI Variable Text", 12.0, 600, true, self.scale);
        let [text, _, _, border, bg, hov] = pal;
        let border_hov = if self.dark { rgba(255, 255, 255, 0.24) } else { rgba(15, 23, 42, 0.22) };
        let mut x = self.w - 18.0 - items.iter().map(|b| b.1 + 8.0).sum::<f32>() + 8.0;
        for (i, (label, w, hit)) in items.iter().enumerate() {
            let r = Rect { left: x, top: self.h - 50.0, right: x + w, bottom: self.h - 18.0 };
            let hot = self.hover == Some(hits.len());
            if i == 0 {
                let p_bg = if self.dark {
                    if hot { rgba(52, 211, 109, 1.0) } else { rgba(34, 197, 94, 1.0) }
                } else if hot {
                    rgba(18, 145, 65, 1.0)
                } else {
                    rgba(22, 163, 74, 1.0)
                };
                c.fill(r, 7.0, p_bg);
                c.stroke(r, 7.0, rgba(255, 255, 255, if hot { 0.30 } else { 0.16 }), 1.0);
                c.text(label, &f, r, rgba(255, 255, 255, 1.0));
            } else {
                c.fill(r, 7.0, if hot { hov } else { bg });
                c.stroke(r, 7.0, if hot { border_hov } else { border }, 1.0);
                c.text(label, &f, r, text);
            }
            hits.push((r, *hit));
            x += w + 8.0;
        }
    }

    fn paint_question(&self, c: &Canvas, p: &Problem, is_move: bool, pal: [Color; 6], hits: &mut Vec<(Rect, Hit)>) {
        let [text, sub, card, border, ..] = pal;
        let f_name = Font::new("Segoe UI Variable Text", 14.0, 600, false, self.scale);
        let f_body = Font::new("Segoe UI Variable Text", 12.5, 400, false, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);
        let (pad, right) = (18.0, self.w - 18.0);
        let r = Rect { left: pad, top: 52.0, right, bottom: 172.0 };
        c.fill(r, 9.0, card);
        c.stroke(r, 9.0, border, 1.0);
        c.fill(Rect { left: pad, top: 62.0, right: pad + 4.0, bottom: 162.0 }, 2.0, rgba(245, 158, 11, 1.0));
        let line = |y: f32, h: f32| Rect { left: pad + 18.0, top: y, right: right - 14.0, bottom: y + h };
        c.text(crate::lang::keep(&p.name()), &f_name, line(62.0, 24.0), text);
        c.text(&format!("Could not {} it: {}.", if is_move { "move" } else { "copy" }, p.reason), &f_body, line(90.0, 22.0), text);
        let tip = if problem::is_busy(p.code) { "Close the file in that program, then try again." } else { "Fix the cause and try again, or go on without it." };
        c.text(tip, &f_body, line(112.0, 22.0), sub);
        let folder = p.path.parent().map(|d| d.display().to_string()).unwrap_or_default();
        c.text(crate::lang::keep(&folder), &f_sub, line(140.0, 20.0), sub);
        c.text("Skipped items are listed at the end, and nothing is lost: the originals stay where they are.", &f_sub, Rect { left: pad, top: 184.0, right, bottom: 206.0 }, sub);
        self.paint_buttons(
            c,
            pal,
            &[
                ("Try again", 96.0, Hit::Say(Answer::Retry)),
                ("Skip", 72.0, Hit::Say(Answer::Skip)),
                ("Skip all problems", 132.0, Hit::Say(Answer::SkipAll)),
                ("Cancel", 80.0, Hit::Say(Answer::Cancel)),
            ],
            hits,
        );
    }

    fn paint_failed(&self, c: &Canvas, snap: &ProgressSnap, pal: [Color; 6], hits: &mut Vec<(Rect, Hit)>) {
        let [text, sub, card, border, ..] = pal;
        let f_body = Font::new("Segoe UI Variable Text", 12.5, 600, false, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);
        let (pad, right) = (18.0, self.w - 18.0);
        let done = format!("{} of {} are in {}. The originals of these stay where they are:", fmt_count(snap.done_files), fmt_count(snap.total_files), snap.to_label);
        c.text(&done, &f_sub, Rect { left: pad, top: 40.0, right, bottom: 60.0 }, sub);
        let bottom = self.h - 62.0;
        c.fill(Rect { left: pad, top: 66.0, right, bottom }, 9.0, card);
        c.stroke(Rect { left: pad, top: 66.0, right, bottom }, 9.0, border, 1.0);
        let rows = (((bottom - 72.0) / 38.0).floor().max(1.0)) as usize;
        // The last row tells how many more there are.
        let shown = if snap.failed.len() > rows { rows - 1 } else { snap.failed.len() };
        for (i, p) in snap.failed.iter().take(shown).enumerate() {
            let y = 72.0 + i as f32 * 38.0;
            c.text(crate::lang::keep(&p.name()), &f_body, Rect { left: pad + 12.0, top: y, right: right - 12.0, bottom: y + 18.0 }, text);
            c.text(&p.reason, &f_sub, Rect { left: pad + 12.0, top: y + 17.0, right: right - 12.0, bottom: y + 34.0 }, sub);
        }
        if shown < snap.failed.len() {
            let y = 72.0 + shown as f32 * 38.0;
            c.text(&format!("and {} more", snap.failed.len() - shown), &f_sub, Rect { left: pad + 12.0, top: y + 4.0, right: right - 12.0, bottom: y + 24.0 }, sub);
        }
        self.paint_buttons(
            c,
            pal,
            &[("Try again", 96.0, Hit::Say(Answer::Retry)), ("Copy list", 88.0, Hit::CopyList), ("Close", 76.0, Hit::Say(Answer::Skip))],
            hits,
        );
    }

    fn answer(&mut self, a: Answer) {
        if let Ok(mut r) = self.reply.lock() {
            *r = Some(a);
        }
        self.alerted = false;
        self.hover = None;
        self.started_at = Instant::now();
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<usize> {
        for (i, &(r, _)) in self.hits.iter().enumerate().rev() {
            if x >= r.left && x <= r.right && y >= r.top && y <= r.bottom {
                return Some(i);
            }
        }
        None
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Windows can send a message while an earlier one is still using the state (a resize that repaints a
    // child, for example). It gets the default handling instead of ending the app.
    if STATE.with(|c| c.try_borrow().is_err()) {
        return crate::app_frame::busy_message(h, msg, wp, lp);
    }
    let settings_m = STATE.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map_or(0, |s| s.msg_settings));
    if settings_m != 0 && msg == settings_m {
        STATE.with(|c| {
            if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                st.dark = want_dark();
                apply_frame(h, st.dark, true);
                let _ = InvalidateRect(Some(h), None, false);
            }
        });
        return LRESULT(0);
    }

    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        0x02E0 /* WM_DPICHANGED */ => {
            let dpi = ((wp.0 & 0xFFFF) as u32).max(96);
            let scale = dpi as f32 / 96.0;
            if lp.0 != 0 {
                let rc = *(lp.0 as *const RECT);
                let _ = SetWindowPos(
                    h,
                    None,
                    rc.left,
                    rc.top,
                    (rc.right - rc.left).max(200),
                    (rc.bottom - rc.top).max(160),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.scale = scale;
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_SIZE => {
            if wp.0 == 1 {
                Canvas::release_cached_and_trim();
                return LRESULT(0);
            }
            let pw = (lp.0 & 0xFFFF) as u16 as f32;
            let ph = ((lp.0 >> 16) & 0xFFFF) as u16 as f32;
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.w = (pw / st.scale).max(1.0);
                    st.h = (ph / st.scale).max(1.0);
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_TIMER => {
            if wp.0 == TIMER_UI {
                let mut should_close = false;
                let mut alert = false;
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        if let Some(t) = st.closing {
                            // A stuck network call must not keep an invisible process alive for ever.
                            let done = st.snap.lock().map_or(true, |s| s.finished);
                            should_close = done || t.elapsed() > Duration::from_secs(20);
                            return;
                        }
                        let waiting = st.snap.lock().is_ok_and(|s| s.question.is_some() || s.asking_again);
                        if waiting {
                            alert = !std::mem::replace(&mut st.alerted, true);
                            st.last_sample_t = Instant::now(); // waiting is not transfer time
                            return;
                        }
                        if !st.demo {
                            // Waiting for its turn is not transfer time either.
                            let paused = st.paused.load(Ordering::Relaxed) || st.snap.lock().is_ok_and(|s| s.waiting);
                            let live = st.live_bytes.load(Ordering::Relaxed);
                            let dt = st.last_sample_t.elapsed().as_secs_f64();
                            if let Ok(mut s) = st.snap.lock() {
                                if live > s.done_bytes {
                                    s.done_bytes = live;
                                }
                                // Bytes already finished before the first tick (folder renames) are not transfer speed.
                                if !st.sampled && !paused {
                                    st.sampled = true;
                                    st.last_sample_b = s.done_bytes;
                                }
                                if !s.finished && !paused && dt >= 0.10 {
                                    let delta = s.done_bytes.saturating_sub(st.last_sample_b);
                                    let ema = smooth_speed(s.speed_bps, sample_bps(delta, dt));
                                    s.speed_bps = ema;
                                    s.history.push((ema / 1_048_576.0) as f32);
                                    if s.history.len() > 60 {
                                        s.history.remove(0);
                                    }
                                    st.last_sample_t = Instant::now();
                                    st.last_sample_b = s.done_bytes;
                                    if st.last_island_t.elapsed() >= Duration::from_millis(400) {
                                        st.last_island_t = Instant::now();
                                        publish_island_transfer_async(
                                            s.is_move,
                                            s.current_name.clone(),
                                            s.done_bytes,
                                            s.total_bytes,
                                            ema,
                                        );
                                    }
                                } else if paused {
                                    st.last_sample_t = Instant::now();
                                    st.last_sample_b = s.done_bytes;
                                }
                                if s.finished {
                                    if s.speed_bps <= 1.0 && s.done_bytes > 0 {
                                        let tot_dt = st.started_at.elapsed().as_secs_f64().max(0.01);
                                        let spd = s.done_bytes as f64 / tot_dt;
                                        s.speed_bps = spd;
                                        s.history.push((spd / 1_048_576.0) as f32);
                                    }
                                    // The list of failed items was already shown and closed.
                                    if !s.cancelled && (s.error.is_none() || !s.failed.is_empty()) {
                                        let fin_t = *st.finished_at.get_or_insert_with(Instant::now);
                                        if fin_t.elapsed() >= Duration::from_millis(380) {
                                            should_close = true;
                                        }
                                    }
                                }
                            }
                        }
                    }
                });
                if alert {
                    let f = FLASHWINFO { cbSize: std::mem::size_of::<FLASHWINFO>() as u32, hwnd: h, dwFlags: FLASHW_ALL | FLASHW_TIMERNOFG, uCount: 3, dwTimeout: 0 };
                    let _ = FlashWindowEx(&f);
                }
                if should_close {
                    let _ = KillTimer(Some(h), TIMER_UI);
                    let _ = DestroyWindow(h);
                } else {
                    let _ = InvalidateRect(Some(h), None, false);
                }
            }
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.paint(hdc);
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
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
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.tracking = false;
                    st.hover = None;
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if let Some(idx) = st.hit_at(px / st.scale, py / st.scale) {
                        match st.hits[idx].1 {
                            Hit::Pause => {
                                let p = !st.paused.load(Ordering::Relaxed);
                                st.paused.store(p, Ordering::Relaxed);
                            }
                            Hit::Say(Answer::Cancel) | Hit::Cancel => {
                                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                            }
                            Hit::ToggleDetails => {
                                st.details = !st.details;
                            }
                            Hit::Say(a) => st.answer(a),
                            Hit::CopyList => {
                                let list = st.snap.lock().map(|s| failed_text(&s.failed)).unwrap_or_default();
                                let _ = aether_core::clipboard::set_text(h, &list);
                            }
                        }
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let act = STATE.with(|c| {
                let mut g = c.borrow_mut();
                let st = g.as_mut()?;
                let waiting = st.snap.lock().is_ok_and(|s| s.question.is_some() || s.asking_again);
                match wp.0 as u16 {
                    0x0D if waiting => st.answer(Answer::Retry),
                    0x53 if waiting => st.answer(Answer::Skip),
                    0x1B => return Some(()),
                    _ => {}
                }
                None
            });
            if act.is_some() {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            return LRESULT(0);
        }
        WM_CLOSE => {
            // The worker removes its half-written file first; the timer closes the window after that.
            let now = STATE.with(|c| {
                let mut g = c.borrow_mut();
                let Some(st) = g.as_mut() else { return true };
                st.cancelled.store(true, Ordering::Relaxed);
                let done = st.demo || st.snap.lock().map_or(true, |s| s.finished);
                if !done && st.closing.is_none() {
                    st.closing = Some(Instant::now());
                }
                done
            });
            if now {
                let _ = KillTimer(Some(h), TIMER_UI);
                let _ = DestroyWindow(h);
            } else {
                let _ = ShowWindow(h, SW_HIDE);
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

pub fn run() -> i32 {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let mut is_move = false;
    let mut demo = false;
    let mut demo_kind = String::new();
    let mut dest: Option<PathBuf> = None;
    let mut sources: Vec<PathBuf> = Vec::new();
    for a in std::env::args().skip(1) {
        if a.eq_ignore_ascii_case("--move") {
            is_move = true;
        } else if a.eq_ignore_ascii_case("--demo") {
            demo = true;
        } else if let Some(k) = a.strip_prefix("--demo=") {
            demo = true;
            demo_kind = k.to_string();
        } else if let Some(d) = a.strip_prefix("--to=") {
            dest = Some(PathBuf::from(d));
        } else if !a.starts_with('-') {
            sources.push(PathBuf::from(a));
        }
    }

    // Name clashes: ask once instead of overwriting silently (Explorer's "Replace or Skip Files").
    let mut keep_both = false;
    if !demo {
        if let Some(d) = dest.as_deref() {
            let clash = clashing(&sources, d);
            if !clash.is_empty() {
                match ask_clash(&clash, d, is_move) {
                    Clash::Replace => {}
                    Clash::ReplaceIfNewer => {
                        sources.retain(|s| {
                            !clash.contains(s)
                                || s.file_name().is_some_and(|n| is_source_newer(s, &d.join(n)))
                        });
                    }
                    Clash::KeepBoth => keep_both = true,
                    Clash::Skip => sources.retain(|s| !clash.contains(s)),
                    Clash::Cancel => return 0,
                }
                if sources.is_empty() {
                    return 0;
                }
            }
        }
    }

    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(CLASS);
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
    let pw = (530.0 * scale).round() as i32;
    let ph = (372.0 * scale).round() as i32;
    let (wx, wy) = unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let wa = mi.rcWork;
            (wa.left + ((wa.right - wa.left) - pw) / 2, wa.top + ((wa.bottom - wa.top) - ph) / 2)
        } else {
            (CW_USEDEFAULT, CW_USEDEFAULT)
        }
    };
    let title_w = to_wide_z(if is_move { "Moving files" } else { "Copying files" });
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN,
            wx,
            wy,
            pw,
            ph,
            None,
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        return 1;
    };

    let dark = want_dark();
    apply_frame(hwnd, dark, true);
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        let _ = SetTimer(Some(hwnd), TIMER_UI, 120, None);
    }

    let mut cr = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut cr); }
    let wdpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;

    let paused = Arc::new(AtomicBool::new(false));
    let cancelled = Arc::new(AtomicBool::new(false));
    let live_bytes = Arc::new(AtomicU64::new(0));
    let is_demo = demo || sources.is_empty() || dest.is_none();

    let init_snap = if is_demo {
        ProgressSnap {
            is_move,
            from_label: "Downloads".into(),
            to_label: "Projects".into(),
            current_name: "archive-2026.iso".into(),
            total_files: 128,
            done_files: 84,
            total_bytes: 2_400_000_000,
            done_bytes: 1_512_000_000,
            speed_bps: 384.6 * 1_048_576.0,
            history: vec![
                210.0, 265.0, 310.0, 340.0, 325.0, 360.0, 395.0, 412.0, 390.0, 372.0,
                385.0, 405.0, 418.0, 392.0, 380.0, 384.6,
            ],
            finished: false,
            cancelled: false,
            error: None,
            ..Default::default()
        }
    } else {
        let from_label = sources[0]
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Source".into());
        let to_label = dest
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Destination".into());
        ProgressSnap {
            is_move,
            from_label,
            to_label,
            current_name: "Preparing...".into(),
            total_files: sources.len(),
            done_files: 0,
            total_bytes: 0,
            done_bytes: 0,
            speed_bps: 0.0,
            history: vec![0.0],
            finished: false,
            cancelled: false,
            error: None,
            ..Default::default()
        }
    };

    let mut init_snap = init_snap;
    if demo {
        let p = |n: &str, code, reason: &str| Problem { path: PathBuf::from(format!(r"C:\Users\you\Documents\{n}")), code, reason: reason.into() };
        match demo_kind.as_str() {
            "question" => init_snap.question = Some(p("Budget 2027.xlsx", 32, "Excel is using it")),
            "failed" => {
                init_snap.asking_again = true;
                init_snap.failed = vec![
                    p("Budget 2027.xlsx", 32, "Excel is using it"),
                    p("holiday.mp4", 112, describe(112)),
                    p("notes.txt", 5, describe(5)),
                    p("backup.zip", 223, describe(223)),
                    p("scan.pdf", 2, describe(2)),
                    p("old.doc", 5, describe(5)),
                ];
            }
            _ => {}
        }
    }
    let snap = Arc::new(Mutex::new(init_snap));
    let reply = Arc::new(Mutex::new(None));
    if !is_demo {
        if let Some(d) = dest {
            spawn_transfer(
                sources,
                d,
                is_move,
                keep_both,
                Arc::clone(&paused),
                Arc::clone(&cancelled),
                Arc::clone(&live_bytes),
                Arc::clone(&snap),
                Arc::clone(&reply),
            );
        }
    }

    let now = Instant::now();
    STATE.with(|c| {
        *c.borrow_mut() = Some(Box::new(AppState {
            dark,
            scale: wdpi,
            w: (cr.right as f32 / wdpi).max(1.0),
            h: (cr.bottom as f32 / wdpi).max(1.0),
            details: true,
            demo: is_demo,
            paused,
            cancelled,
            live_bytes,
            snap,
            reply,
            closing: None,
            alerted: false,
            started_at: now,
            last_sample_t: now,
            last_sample_b: 0,
            sampled: false,
            last_island_t: now - Duration::from_secs(1),
            finished_at: None,
            hover: None,
            hits: Vec::new(),
            tracking: false,
            msg_settings: settings_msg(),
        }));
    });

    let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
    let _ = unsafe { SetForegroundWindow(hwnd) };

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
    STATE.with(|c| *c.borrow_mut() = None);
    0
}
