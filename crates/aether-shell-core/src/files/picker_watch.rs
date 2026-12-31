//! Shell-side Windows common file dialog watcher (`picker_watch`).
//!
//! When another app opens a standard Windows Open / Save / Folder dialog (`#32770`), the shell
//! calls `watch(hwnd)`: the dialog is concealed safely (`WS_EX_LAYERED`, alpha=0) and
//! `aetherfiles.exe --pick <hwnd>` opens AetherRS File Explorer in picker mode. If anything fails,
//! the native Windows dialog is immediately revealed again so file picking never gets stuck.

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Controls of the Windows Open dialog.
pub const ID_FILE_NAME: i32 = 1148;
pub const ID_ADDRESS: i32 = 1001;
/// Edit boxes: the name in a Save dialog (inside a combo box), and the folder in a folder dialog.
const ID_SAVE_NAME: i32 = 1001;
pub const ID_FOLDER_NAME: i32 = 1152;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Open,
    Save,
    Folder,
}

/// Dialog given back to Windows after a failure; it is not taken over again (that would loop).
static GAVE_UP: AtomicIsize = AtomicIsize::new(0);

pub fn hw(v: isize) -> HWND {
    HWND(v as *mut c_void)
}

pub fn class_of(h: HWND) -> String {
    let mut b = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut b) }.max(0) as usize;
    String::from_utf16_lossy(&b[..n])
}

pub fn find_child(h: HWND, class: &str, id: i32) -> Option<HWND> {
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
    unsafe {
        let _ = EnumChildWindows(Some(h), Some(cb), LPARAM(&mut f as *mut Find as isize));
    }
    f.2
}

/// The combo boxes floating in the lower part of a Save dialog; None when there are other controls as well.
pub fn float_boxes(h: HWND) -> Option<Vec<HWND>> {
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
    unsafe {
        let _ = EnumChildWindows(Some(h), Some(cb), LPARAM(&mut f as *mut Found as isize));
    }
    (!f.1).then_some(f.0)
}

pub fn save_edit_in(combo: HWND) -> Option<HWND> {
    unsafe { FindWindowExW(Some(combo), None, w!("Edit"), PCWSTR::null()) }
        .ok()
        .filter(|e| unsafe { GetDlgCtrlID(*e) } == ID_SAVE_NAME)
}

/// What a Windows file dialog asks for; None for every other dialog, and for file dialogs with options the app
/// added itself (an encoding list, a check box): only Windows' own window can show those.
pub fn kind_of(h: HWND) -> Option<Kind> {
    if class_of(h) != "#32770" {
        return None;
    }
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
        (boxes.iter().filter(|b| save_edit_in(**b).is_some()).count() == 1 && boxes.len() <= 2)
            .then_some(Kind::Save)
    }
}

fn conceal(h: HWND) -> bool {
    unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as isize);
        GetWindowLongPtrW(h, GWL_EXSTYLE) & WS_EX_LAYERED.0 as isize != 0
            && SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA).is_ok()
    }
}

/// Show the Windows dialog again.
pub fn reveal(h: HWND) {
    unsafe {
        if IsWindow(Some(h)).as_bool() {
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex & !(WS_EX_LAYERED.0 as isize));
            let _ = SetForegroundWindow(h);
        }
    }
}

pub fn dialog_open(h: HWND) -> bool {
    unsafe { IsWindow(Some(h)).as_bool() && IsWindowVisible(h).as_bool() }
}

/// Called by the shell when a window comes to the front. A Windows dialog is activated before its controls
/// exist, so a thread waits for them (at most about a second) and then lets File Explorer take over.
pub fn watch(h: HWND) {
    static WATCHED: AtomicIsize = AtomicIsize::new(0);
    let raw = h.0 as isize;
    if class_of(h) != "#32770"
        || GAVE_UP.load(Ordering::Relaxed) == raw
        || WATCHED.swap(raw, Ordering::Relaxed) == raw
    {
        return;
    }
    let started = aether_core::background::aside("dialog-watch", move || {
        let h = hw(raw);
        for _ in 0..50 {
            if kind_of(h).is_some() {
                take_over(h);
                break;
            }
            if !unsafe { IsWindow(Some(h)) }.as_bool() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = WATCHED.compare_exchange(raw, 0, Ordering::Relaxed, Ordering::Relaxed);
    });
    if !started {
        WATCHED.store(0, Ordering::Relaxed);
    }
}

fn take_over(h: HWND) {
    let exe = crate::log::exe_dir().join("aetherfiles.exe");
    if !exe.is_file() || !conceal(h) {
        return;
    }
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    match aether_core::start::Command::new(&exe)
        .args(["--pick", &(h.0 as isize).to_string()])
        .spawn()
    {
        Ok(mut child) => {
            crate::log::log("picker: File Explorer took over a file dialog");
            let _ = child.wait();
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        Err(e) => crate::log::log(&format!("picker: could not start File Explorer: {e}")),
    }
    if dialog_open(h) {
        crate::log::log("picker: gave the dialog back to Windows");
        GAVE_UP.store(h.0 as isize, Ordering::Relaxed);
        reveal(h);
    }
}
