//! The keyboard language on the taskbar: which one is used now, a list to change it, and Win+Space where Explorer is not
//! there to do it. Nothing is shown with only one language.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Globalization::{
    GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SISO639LANGNAME2, LOCALE_SLOCALIZEDDISPLAYNAME,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList, HKL};
use windows::Win32::UI::TextServices::{
    CLSID_TF_InputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD, ITfInputProcessorProfileMgr, ITfInputProcessorProfiles,
    TF_INPUTPROCESSORPROFILE, TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE, TF_IPPMF_FORSESSION, TF_IPP_FLAG_ENABLED,
    TF_PROFILETYPE_INPUTPROCESSOR, TF_PROFILETYPE_KEYBOARDLAYOUT,
};
use windows::core::{GUID, Interface, PCWSTR};
use aether_shell_rt::prelude::*;
use aether_shell_rt::theme::LIGHT;
use aether_shell_rt::win::MSG;

/// More than one language to choose from. Also read by the keyboard hook.
pub static SEVERAL: AtomicBool = AtomicBool::new(false);
/// Language of the program in front, as Windows numbers it.
static NOW: SyncCell<Cell<u16>> = SyncCell::new(Cell::new(0));

struct Layout {
    kind: u32,
    lang: u16,
    clsid: GUID,
    profile: GUID,
    hkl: HKL,
    name: String,
}

fn locale(lang: u16, what: u32) -> String {
    let (mut name, mut b) = ([0u16; 85], [0u16; 128]);
    // SAFETY: both buffers are given with their length.
    unsafe {
        if LCIDToLocaleName(u32::from(lang), Some(&mut name), 0) == 0 {
            return String::new();
        }
        let n = GetLocaleInfoEx(PCWSTR(name.as_ptr()), what, Some(&mut b)).max(1) as usize - 1;
        String::from_utf16_lossy(&b[..n])
    }
}

/// "ENG", "IND"
pub fn sign() -> String {
    locale(NOW.get(), LOCALE_SISO639LANGNAME2).to_uppercase()
}

pub fn tip() -> String {
    format!("{}\n{}", locale(NOW.get(), LOCALE_SLOCALIZEDDISPLAYNAME), crate::lang::tr("Keyboard language. Win+Space changes it"))
}

pub fn shown() -> bool {
    SEVERAL.load(Relaxed)
}

/// Another program is in front, the language was changed, or one was added. true = the taskbar has to be drawn again.
pub fn look() -> bool {
    // SAFETY: plain questions; without a buffer only the number is given.
    let (n, lang) = unsafe {
        let thread = GetWindowThreadProcessId(GetForegroundWindow(), None);
        (GetKeyboardLayoutList(None), GetKeyboardLayout(thread).0 as usize as u16)
    };
    let many = SEVERAL.swap(n > 1, Relaxed) != (n > 1);
    // Zero: the program in front does not say.
    let other = lang != 0 && NOW.replace(lang) != lang;
    if many {
        crate::shell::hooks::relayout();
    } else if other && n > 1 {
        crate::shell::hooks::invalidate_pills(true, false);
    }
    many || other
}

fn profiles() -> Option<ITfInputProcessorProfileMgr> {
    // SAFETY: COM runs on the UI thread of the shell.
    unsafe { CoCreateInstance::<_, ITfInputProcessorProfiles>(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER).ok()?.cast().ok() }
}

/// The name of a layout as Windows Settings shows it ("US", "Dvorak").
fn layout_name(hkl: HKL) -> String {
    let v = hkl.0 as usize as u32;
    let (lang, device) = (v & 0xFFFF, v >> 16);
    const ALL: &str = r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts";
    let text = |id: &str| crate::reg::get_string_lm(&format!(r"{ALL}\{id}"), "Layout Text");
    if device & 0xF000 != 0xF000 {
        return text(&format!("{device:08x}")).or_else(|| text(&format!("{lang:08x}"))).unwrap_or_default();
    }
    // A variant has a number of its own, written in its entry.
    let id = format!("{:04x}", device & 0xFFF);
    (1..0x30)
        .map(|n| format!("{n:04x}{lang:04x}"))
        .find(|k| crate::reg::get_string_lm(&format!(r"{ALL}\{k}"), "Layout Id").is_some_and(|i| i.eq_ignore_ascii_case(&id)))
        .and_then(|k| text(&k))
        .unwrap_or_default()
}

fn list(m: &ITfInputProcessorProfileMgr) -> Vec<Layout> {
    let mut out: Vec<Layout> = Vec::new();
    // SAFETY: an enumeration with one place at a time.
    unsafe {
        let Ok(all) = m.EnumProfiles(0) else { return out };
        for _ in 0..200 {
            let (mut p, mut n) = ([TF_INPUTPROCESSORPROFILE::default()], 0);
            if all.Next(&mut p, &mut n).is_err() || n == 0 {
                break;
            }
            let p = p[0];
            if p.dwFlags & TF_IPP_FLAG_ENABLED == 0 || p.catid != GUID_TFCAT_TIP_KEYBOARD {
                continue;
            }
            let what = if p.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR {
                m.cast::<ITfInputProcessorProfiles>().and_then(|a| a.GetLanguageProfileDescription(&p.clsid, p.langid, &p.guidProfile)).map(|s| s.to_string()).unwrap_or_default()
            } else {
                layout_name(p.hkl)
            };
            let lang = locale(p.langid, LOCALE_SLOCALIZEDDISPLAYNAME);
            let name = if what.is_empty() { lang } else { format!("{lang} \u{2013} {what}") };
            out.push(Layout { kind: p.dwProfileType, lang: p.langid, clsid: p.clsid, profile: p.guidProfile, hkl: p.hkl, name });
        }
    }
    out
}

/// Which one of the list is used now.
fn current(m: &ITfInputProcessorProfileMgr, all: &[Layout]) -> Option<usize> {
    let mut p = TF_INPUTPROCESSORPROFILE::default();
    // SAFETY: the structure is filled by the call.
    let known = unsafe { m.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut p) }.is_ok();
    all.iter()
        .position(|l| known && l.lang == NOW.get() && l.lang == p.langid && l.kind == p.dwProfileType && if l.kind == TF_PROFILETYPE_KEYBOARDLAYOUT { l.hkl == p.hkl } else { l.profile == p.guidProfile })
        .or_else(|| all.iter().position(|l| l.lang == NOW.get()))
}

fn switch(m: &ITfInputProcessorProfileMgr, l: &Layout, front: HWND) {
    // SAFETY: values as Windows gave them. The message is the request Windows itself sends for a change of layout.
    unsafe {
        let _ = m.ActivateProfile(l.kind, l.lang, &l.clsid, &l.profile, l.hkl, TF_IPPMF_FORSESSION | TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE);
        if l.kind == TF_PROFILETYPE_KEYBOARDLAYOUT && !front.0.is_null() {
            let _ = PostMessageW(Some(front), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(l.hkl.0 as isize));
        }
    }
    if NOW.replace(l.lang) != l.lang {
        crate::shell::hooks::invalidate_pills(true, false);
    }
}

/// Win+Space, with Shift the other way.
pub fn next(back: bool) {
    let Some(m) = profiles() else { return };
    let all = list(&m);
    if all.len() < 2 {
        return;
    }
    let at = current(&m, &all).unwrap_or(0);
    let l = &all[(at + if back { all.len() - 1 } else { 1 }) % all.len()];
    // SAFETY: no parameters.
    switch(&m, l, unsafe { GetForegroundWindow() });
    crate::shell::toast::hk_toast(crate::lang::keep(&l.name), 0xE765);
}

pub fn menu(x: i32, y: i32) {
    let Some(m) = profiles() else { return };
    let all = list(&m);
    let at = current(&m, &all);
    // SAFETY: a menu of our own, taken away at the end; the program that was in front gets the keyboard back.
    unsafe {
        let front = GetForegroundWindow();
        let Ok(menu) = CreatePopupMenu() else { return };
        crate::app_frame::menu_theme(!LIGHT.get());
        for (i, l) in all.iter().enumerate() {
            let w = crate::wide::to_wide_z(&l.name.replace('&', "&&"));
            let _ = AppendMenuW(menu, if at == Some(i) { MF_STRING | MF_CHECKED } else { MF_STRING }, i + 1, PCWSTR(w.as_ptr()));
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let w = crate::wide::to_wide_z(&crate::lang::tr("Languages and keyboards"));
        let _ = AppendMenuW(menu, MF_STRING, 1000, PCWSTR(w.as_ptr()));
        let owner = MSG.get();
        let _ = SetForegroundWindow(owner);
        let p = POINT { x, y };
        let cmd = TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, Some(0), owner, None).0 as usize;
        let _ = DestroyMenu(menu);
        if cmd == 1000 {
            return crate::shell::open::shell_open("ms-settings:regionlanguage");
        }
        let _ = SetForegroundWindow(front);
        if let Some(l) = cmd.checked_sub(1).and_then(|i| all.get(i)) {
            switch(&m, l, front);
        }
    }
}
