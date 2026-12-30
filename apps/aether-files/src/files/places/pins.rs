//! The folders pinned to Quick access. Windows keeps the list; it is read on a thread.

use std::ffi::c_void;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::IShellItem;
use windows::core::HSTRING;

use crate::files::state::FmWin;
use crate::files::win::{fm_status, selection_paths};

/// Run a shell verb (`pintohome`, ...) on `target`; false when the verb is unavailable.
pub(crate) fn invoke_verb(owner: HWND, target: &str, verb: &str) -> bool {
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_INVOKEIDLIST, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
    let (f, v) = (HSTRING::from(target), HSTRING::from(verb));
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_INVOKEIDLIST | SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        hwnd: owner,
        lpVerb: windows::core::PCWSTR(v.as_ptr()),
        lpFile: windows::core::PCWSTR(f.as_ptr()),
        nShow: 1,
        ..Default::default()
    };
    // SAFETY: strings live for the duration of the call.
    unsafe { ShellExecuteExW(&mut sei) }.is_ok()
}

pub(crate) fn pinned_folders() -> Vec<String> {
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
    use windows::Win32::UI::Shell::{
        IEnumIDList, IShellFolder, IShellItem2, SHCreateItemWithParent, BHID_SFObject, SHCONTF_FOLDERS, SHGDN_FORPARSING,
    };
    let mut out = Vec::new();
    // SAFETY: COM STA on the UI thread; child PIDLs are freed with CoTaskMemFree, STRRET via StrRetToStrW.
    unsafe {
        let mut key = PROPERTYKEY::default();
        if PSGetPropertyKeyFromName(&HSTRING::from("System.Home.IsPinned"), &mut key).is_err() {
            return out;
        }
        let Ok(qa) = windows::Win32::UI::Shell::SHCreateItemFromParsingName::<_, _, IShellItem>(
            &HSTRING::from("shell:::{679f85cb-0220-4080-b29b-5540cc05aab6}"),
            None,
        ) else {
            return out;
        };
        // Folders only: the built-in Windows 11 Quick access enumeration includes recent files.
        let Ok(sf) = qa.BindToHandler::<_, IShellFolder>(None, &BHID_SFObject) else { return out };
        let mut en: Option<IEnumIDList> = None;
        if sf.EnumObjects(HWND::default(), SHCONTF_FOLDERS.0 as u32, &mut en).is_err() {
            return out;
        }
        let Some(en) = en else { return out };
        loop {
            let mut it = [std::ptr::null_mut()];
            let mut got = 0u32;
            if en.Next(&mut it, Some(&mut got)).is_err() || got == 0 || it[0].is_null() {
                break;
            }
            let pinned = SHCreateItemWithParent::<_, IShellItem2>(None, &sf, it[0])
                .and_then(|i| i.GetBool(&key))
                .map(|b| b.as_bool())
                .unwrap_or(false);
            let mut sr = windows::Win32::UI::Shell::Common::STRRET::default();
            if pinned && sf.GetDisplayNameOf(it[0], SHGDN_FORPARSING, &mut sr).is_ok() {
                let mut p = windows::core::PWSTR::null();
                if windows::Win32::UI::Shell::StrRetToStrW(&mut sr, Some(it[0]), &mut p).is_ok() && !p.is_null() {
                    out.push(p.to_string().unwrap_or_default().trim_end_matches('\\').to_string());
                    CoTaskMemFree(Some(p.0 as *const _));
                }
            }
            CoTaskMemFree(Some(it[0] as *const _));
        }
    }
    out
}

pub(crate) fn is_pinned(list: &[String], t: &str) -> bool {
    list.iter().any(|q| q.eq_ignore_ascii_case(t.trim_end_matches('\\')))
}

/// Ctrl+B: pin a folder to Quick access (shown in the navigation tree, like Dolphin's Places), or unpin it when
/// already pinned. Target: the selected folders, or the current folder when no folder is selected.
pub(crate) fn toggle_pin(w: &mut FmWin) {
    let mut targets: Vec<String> =
        selection_paths(w).into_iter().filter(|p| p.is_dir()).map(|p| p.to_string_lossy().into_owned()).collect();
    if targets.is_empty() {
        if let Some(p) = crate::files::win::fm_tab_path(w, w.tabs.active) {
            targets.push(p);
        }
    }
    let before = pinned_folders();
    for t in &targets {
        // Windows 11 does not know `unpinfromhome` via ShellExecute and `pintohome` toggles there;
        // the final state is read again below, so the message always matches reality.
        if !(is_pinned(&before, t) && invoke_verb(w.h, t, "unpinfromhome")) {
            let _ = invoke_verb(w.h, t, "pintohome");
        }
    }
    let after = pinned_folders();
    let (mut pinned, mut unpinned) = (0, 0);
    for t in &targets {
        match (is_pinned(&before, t), is_pinned(&after, t)) {
            (false, true) => pinned += 1,
            (true, false) => unpinned += 1,
            _ => {}
        }
    }
    let msg = match (pinned, unpinned) {
        (0, 0) => {
            fm_status(w, "This folder cannot be pinned to Quick access", true);
            return;
        }
        (p, 0) => format!("{p} folder(s) pinned to Quick access · Ctrl+B again to unpin"),
        (0, u) => format!("{u} folder(s) unpinned from Quick access"),
        (p, u) => format!("{p} folder(s) pinned, {u} unpinned"),
    };
    fm_status(w, &msg, false);
    crate::files::places::sidebar::refresh_drives(w.sidebar);
}

/// Posted to the sidebar when the pinned folders turn out to differ from the remembered ones.
pub(crate) const MSG_PINS: u32 = 0x8000 + 0x31;
static PINS: std::sync::Mutex<Option<Vec<String>>> = std::sync::Mutex::new(None);

/// Pinned folders as last seen. Asking Windows takes up to 0.3 s, so windows open with the remembered list
/// and `check_pins` corrects it in the background.
pub(crate) fn known_pins() -> Vec<String> {
    let mut g = PINS.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(|| {
        crate::reg::get_string(r"Software\AetherRS\Files", "Pins")
            .unwrap_or_default()
            .split('|')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    })
    .clone()
}

pub(crate) fn check_pins(h: HWND) {
    if cfg!(test) {
        return; // on a PC that never saved its pins this loads the real folders into a test's tree
    }
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    let h = h.0 as isize;
    std::thread::spawn(move || {
        // SAFETY: COM is initialized and released on this thread; posting to a closed window just fails.
        let now = unsafe {
            if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
                return;
            }
            let v = pinned_folders();
            CoUninitialize();
            v
        };
        if now == known_pins() {
            return;
        }
        let _ = crate::reg::set_string(r"Software\AetherRS\Files", "Pins", &now.join("|"));
        *PINS.lock().unwrap_or_else(|e| e.into_inner()) = Some(now);
        let _ = unsafe {
            windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(h as *mut c_void)), MSG_PINS, WPARAM(0), LPARAM(0))
        };
    });
}
