//! What went wrong with one item, in words a person can act on, and the possible answers.

use std::path::{Path, PathBuf};

use crate::wide::{from_wide, pcw, to_wide_z};

/// Path to the persistent File Explorer/Copy undo journal (`%LOCALAPPDATA%\AetherRS\copy-undo.txt`).
pub fn undo_journal_path() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("AetherRS").join("copy-undo.txt"))
        .unwrap_or_else(|| crate::log::exe_dir().join("copy-undo.txt"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub path: PathBuf,
    /// Win32 error code.
    pub code: u32,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Retry,
    Skip,
    /// Skip this one and every later one without asking; the list at the end shows them.
    SkipAll,
    Cancel,
}

pub enum Question<'a> {
    /// One item failed; the rest waits.
    Item(&'a Problem),
    /// Everything was tried. `Retry` runs the failed ones once more, anything else ends the transfer.
    Summary(&'a [Problem]),
}

pub type Ask<'a> = &'a mut dyn FnMut(Question) -> Answer;

/// Another program has the file open (sharing or lock violation).
pub fn is_busy(code: u32) -> bool {
    matches!(code, 32 | 33)
}

/// The usual reasons a transfer fails.
pub fn describe(code: u32) -> &'static str {
    match code {
        2 | 3 | 53 | 67 => "it is no longer there",
        5 => "you don't have permission, or it is in use",
        19 => "the disk is write-protected",
        21 | 55 | 64 | 1167 => "the drive is not connected",
        23 | 1117 => "the disk could not read or write it",
        32 | 33 => "another program is using it",
        39 | 112 => "there is not enough space on the disk",
        206 => "the name or path is too long",
        223 => "it is too large for this disk (FAT32 allows 4 GB)",
        224..=226 => "Windows security blocked it",
        362 | 389 | 395 | 404 => "OneDrive could not download it",
        1816 => "your disk quota is used up",
        _ => "Windows reported an error",
    }
}

impl Problem {
    pub fn new(path: &Path, code: u32) -> Self {
        let reason = if is_busy(code) || code == 5 {
            match users_of(path).as_slice() {
                [] => describe(code).to_string(),
                [a] => format!("{a} is using it"),
                [a, b] => format!("{a} and {b} are using it"),
                [a, rest @ ..] => format!("{a} and {} other programs are using it", rest.len()),
            }
        } else {
            match describe(code) {
                "Windows reported an error" => format!("Windows reported error {code}"),
                d => d.to_string(),
            }
        };
        Problem { path: path.to_path_buf(), code, reason }
    }

    pub fn name(&self) -> String {
        self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| self.path.display().to_string())
    }
}

/// A running process currently holding a lock on a file or folder (read-only Restart Manager query).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockHolder {
    pub pid: u32,
    pub app_name: String,
    pub service_name: String,
}

/// Inspect which running processes hold open handles on `path` (supports both single files and
/// directories by sampling up to 64 direct/nested files without following symlinks).
/// Read-only: never terminates or closes any process.
pub fn inspect_locks(path: &Path) -> Vec<LockHolder> {
    use windows::Win32::System::RestartManager::{
        RmEndSession, RmGetList, RmRegisterResources, RmStartSession, CCH_RM_SESSION_KEY, RM_PROCESS_INFO,
    };
    let mut targets: Vec<PathBuf> = Vec::new();
    if path.is_file() {
        targets.push(path.to_path_buf());
    } else if path.is_dir() {
        let mut stack = vec![path.to_path_buf()];
        while let Some(dir) = stack.pop() {
            if targets.len() >= 64 {
                break;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for ent in rd.flatten() {
                if targets.len() >= 64 {
                    break;
                }
                let Ok(ft) = ent.file_type() else { continue };
                if ft.is_symlink() {
                    continue;
                }
                let p = ent.path();
                if ft.is_file() {
                    targets.push(p);
                } else if ft.is_dir() && stack.len() < 16 {
                    stack.push(p);
                }
            }
        }
    }
    if targets.is_empty() {
        return Vec::new();
    }
    let wides: Vec<Vec<u16>> = targets.iter().map(|p| to_wide_z(&p.to_string_lossy())).collect();
    let ptrs: Vec<windows::core::PCWSTR> = wides.iter().map(|w| pcw(w)).collect();
    let mut out: Vec<LockHolder> = Vec::new();
    let mut session = 0u32;
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    // SAFETY: buffers outlive every Restart Manager call; session is always closed via RmEndSession.
    unsafe {
        if RmStartSession(&mut session, None, windows::core::PWSTR(key.as_mut_ptr())).0 != 0 {
            return out;
        }
        if RmRegisterResources(session, Some(&ptrs), None, None).0 == 0 {
            let mut list = vec![RM_PROCESS_INFO::default(); 32];
            let (mut needed, mut count, mut reasons) = (0u32, list.len() as u32, 0u32);
            let rc = RmGetList(session, &mut needed, &mut count, Some(list.as_mut_ptr()), &mut reasons).0;
            if rc == 234 && needed > 0 {
                list.resize((needed as usize).min(128), RM_PROCESS_INFO::default());
                count = list.len() as u32;
                let _ = RmGetList(session, &mut needed, &mut count, Some(list.as_mut_ptr()), &mut reasons);
            }
            for p in &list[..(count as usize).min(list.len())] {
                let app_name = from_wide(&p.strAppName);
                let service_name = from_wide(&p.strServiceShortName);
                let pid = p.Process.dwProcessId;
                if (!app_name.is_empty() || !service_name.is_empty())
                    && !out.iter().any(|h| h.pid == pid && h.app_name == app_name)
                {
                    out.push(LockHolder {
                        pid,
                        app_name: if app_name.is_empty() { service_name.clone() } else { app_name },
                        service_name,
                    });
                }
            }
        }
        let _ = RmEndSession(session);
    }
    out
}

/// Show a read-only Windows TaskDialog reporting which processes currently lock `path`.
/// Never kills processes; offers a button to open AetherRS Task Manager when locks exist.
pub fn show_locks_dialog(owner: windows::Win32::Foundation::HWND, path: &Path) {
    use windows::core::{s, w, BOOL, HRESULT, HSTRING, PCWSTR};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::Win32::UI::Controls::{
        TASKDIALOGCONFIG, TASKDIALOG_BUTTON, TDCBF_CLOSE_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION,
        TDF_POSITION_RELATIVE_TO_WINDOW,
    };
    type TaskDialogIndirectFn =
        unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut BOOL) -> HRESULT;

    let holders = inspect_locks(path);
    let item_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let main = HSTRING::from(if holders.is_empty() {
        format!("\"{item_name}\" is not locked by any detected process")
    } else if holders.len() == 1 {
        format!("1 program is using \"{item_name}\"")
    } else {
        format!("{} programs are using \"{item_name}\"", holders.len())
    });
    let body = if holders.is_empty() {
        format!(
            "Path: {}\n\nNo running applications reported an open file lock via Windows Restart Manager. System kernel handles or elevated services may still hold access.",
            path.display()
        )
    } else {
        let mut lines = Vec::with_capacity(holders.len() + 3);
        for h in &holders {
            if h.service_name.is_empty() {
                lines.push(format!("\u{2022} {} (PID {})", h.app_name, h.pid));
            } else {
                lines.push(format!("\u{2022} {} (PID {}, service: {})", h.app_name, h.pid, h.service_name));
            }
        }
        lines.push(String::new());
        lines.push("Close the program cleanly to release the file safely.".into());
        lines.join("\n")
    };
    let content = HSTRING::from(body);
    let buttons = [TASKDIALOG_BUTTON { nButtonID: 100, pszButtonText: w!("Open Task Manager") }];
    #[allow(clippy::field_reassign_with_default)]
    let mut cfg = TASKDIALOGCONFIG::default();
    cfg.cbSize = std::mem::size_of::<TASKDIALOGCONFIG>() as u32;
    cfg.hwndParent = owner;
    cfg.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW;
    cfg.dwCommonButtons = TDCBF_CLOSE_BUTTON;
    cfg.pszWindowTitle = w!("File Lock Inspector");
    cfg.pszMainInstruction = PCWSTR(main.as_ptr());
    cfg.pszContent = PCWSTR(content.as_ptr());
    if !holders.is_empty() {
        cfg.cButtons = buttons.len() as u32;
        cfg.pButtons = buttons.as_ptr();
    }
    let mut pressed = 0i32;
    // SAFETY: cfg and strings outlive the modal call; dynamically resolved for ComCtl32 v6 safety.
    let ok = unsafe {
        let hmod = LoadLibraryW(w!("comctl32.dll")).ok();
        let f: Option<TaskDialogIndirectFn> = hmod
            .and_then(|m| GetProcAddress(m, s!("TaskDialogIndirect")))
            .map(|p| std::mem::transmute(p));
        f.map(|func| func(&cfg, &mut pressed, std::ptr::null_mut(), std::ptr::null_mut()).is_ok())
            .unwrap_or(false)
    };
    if ok && pressed == 100 {
        let exe = crate::log::exe_dir().join("aethertaskmgr.exe");
        aether_core::proc::run(Some(Default::default()), &exe, &aether_core::proc::PLAIN);
    }
}

/// Names of the programs that have `path` open, from Windows' Restart Manager (it only looks, nothing is closed).
fn users_of(path: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for h in inspect_locks(path) {
        if !out.contains(&h.app_name) {
            out.push(h.app_name);
        }
    }
    out
}
