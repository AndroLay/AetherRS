//! Every setting of Windows, so that searching in AetherRS Settings finds those AetherRS has no page for as well. Windows
//! keeps the list for its own search: an XML file with the name of each setting and the page it is on, and the names in
//! the language of Windows.
//!
//! Reading all names takes some seconds, so it happens once for each version and language of Windows, beside the window,
//! and only when somebody searches or opens the page. After that a small file has them.

use aether_core::few::SortFew;
use crate::aether_settings::model::kinds::{act, Act, Item, keep};
use std::path::PathBuf;
use std::sync::Mutex;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// The list is there.
pub const WM_WINLIST: u32 = WM_APP + 63;
/// Id of the page that shows all of them.
pub const PAGE: &str = "winall";
/// Before the name of a page of Windows' Settings, in a target the shell opens.
pub const TARGET: &str = "ms-settings:page=";
const LONGEST: usize = 90;

/// Name and page.
type Entry = (String, String);
static LIST: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

/// Text between `a` and `b`.
fn between<'a>(s: &'a str, a: &str, b: &str) -> Option<&'a str> {
    let from = s.find(a)? + a.len();
    let len = s[from..].find(b)?;
    Some(&s[from..from + len])
}

/// Page and name of every setting; the name is still the address of a text of Windows.
pub fn parse(xml: &str) -> Vec<Entry> {
    xml.split("<SearchableContent")
        .skip(1)
        .filter_map(|e| {
            let page = between(e, "<Node Type=\"Page\">", "<")?;
            let name = between(e, "<Description>", "<")?;
            (is_page(page) && name.starts_with("@{")).then(|| (name.to_string(), page.to_string()))
        })
        .collect()
}

/// A name of a page is letters and digits, nothing that could be another argument.
pub fn is_page(s: &str) -> bool {
    s.starts_with("SettingsPage") && s.len() < 80 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn text_of(address: &str) -> Option<String> {
    let a = crate::wide::to_wide_z(address);
    let mut b = [0u16; 512];
    // SAFETY: the address ends with a zero, the buffer has its size.
    unsafe { windows::Win32::UI::Shell::SHLoadIndirectString(crate::wide::pcw(&a), &mut b, None) }.ok()?;
    let s = crate::wide::from_wide(&b).trim().to_string();
    (!s.is_empty() && s.chars().count() <= LONGEST && !s.starts_with("ms-resource")).then_some(s)
}

/// The version and language the list was made for.
fn stamp() -> String {
    const NT: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let build = crate::reg::get_string_lm(NT, "CurrentBuildNumber").unwrap_or_default();
    // SAFETY: no parameters.
    let lang = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    format!("1|{build}|{}|{lang}", crate::reg::get_dword_lm(NT, "UBR").unwrap_or(0))
}

fn file() -> PathBuf {
    crate::aether_settings::model::store::install_dir().join("windows-settings.txt")
}

/// Several versions of the list can lie there; the one with names of pages counts, the largest of them first.
fn make() -> Vec<Entry> {
    let dir = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join(r"ImmersiveControlPanel\Settings");
    let mut files: Vec<(u64, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("AllSystemSettings"))
        .filter_map(|e| Some((e.metadata().ok()?.len(), e.path())))
        .collect();
    files.sort_few_by_key(|f| std::cmp::Reverse(f.0));
    let found = files.iter().filter_map(|f| std::fs::read_to_string(&f.1).ok()).map(|x| parse(&x)).find(|l| !l.is_empty()).unwrap_or_default();
    let mut out: Vec<Entry> = found.into_iter().filter_map(|(name, page)| Some((text_of(&name)?, page))).collect();
    out.sort_few_by_key(|e| e.0.to_lowercase());
    // Windows lists many settings twice, with other words to search for.
    out.dedup_by(|a, b| a.0.eq_ignore_ascii_case(&b.0) && a.1 == b.1);
    out
}

pub fn to_text(stamp: &str, l: &[Entry]) -> String {
    let mut t = format!("{stamp}\n");
    l.iter().for_each(|(n, p)| t += &format!("{p}\t{}\n", n.replace(['\t', '\r', '\n'], " ")));
    t
}

pub fn from_text(stamp: &str, t: &str) -> Option<Vec<Entry>> {
    let mut lines = t.lines();
    if lines.next()? != stamp {
        return None;
    }
    let l: Vec<Entry> = lines.filter_map(|l| l.split_once('\t')).filter(|(p, n)| is_page(p) && !n.is_empty()).map(|(p, n)| (n.to_string(), p.to_string())).collect();
    (!l.is_empty()).then_some(l)
}

/// Get the list, once. The window hears when it is there.
pub fn start(h: HWND) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let to = h.0 as isize;
    ONCE.call_once(|| {
        let _ = std::thread::Builder::new().name("windows-settings".into()).spawn(move || {
            let stamp = stamp();
            let kept = std::fs::read_to_string(file()).ok().and_then(|t| from_text(&stamp, &t));
            let list = kept.unwrap_or_else(|| {
                // SAFETY: only changes this thread: the names can wait.
                unsafe {
                    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
                }
                let l = make();
                if !l.is_empty() {
                    let _ = std::fs::write(file(), to_text(&stamp, &l));
                }
                l
            });
            *LIST.lock().unwrap_or_else(|e| e.into_inner()) = list;
            // SAFETY: a window that is gone makes the call fail.
            let _ = unsafe { PostMessageW(Some(HWND(to as *mut _)), WM_WINLIST, WPARAM(0), LPARAM(0)) };
        });
    });
}

/// The rows of the page. Before the list is there, one that says so.
pub fn items() -> Vec<Item> {
    let l = LIST.lock().unwrap_or_else(|e| e.into_inner());
    if l.is_empty() {
        return vec![act(Act::UpdInfo, "Reading the settings of Windows\u{2026}", "The first time this takes some seconds").i('\u{E895}')];
    }
    l.iter().map(|(n, p)| act(Act::LaunchTarget(keep(&format!("{TARGET}{p}"))), keep(n), "Opens in Windows").i('\u{E713}')).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_of_windows_is_read() {
        let xml = r#"<PCSettings><SearchableContent><Filename>a</Filename><Node Type="Page">SettingsPageFonts</Node><Description>@{windows?ms-resource://x}</Description></SearchableContent>
            <SearchableContent><Description>@{no page}</Description></SearchableContent>
            <SearchableContent><Node Type="Page">SettingsPageX&amp;target</Node><Description>@{y}</Description></SearchableContent></PCSettings>"#;
        assert_eq!(parse(xml), [("@{windows?ms-resource://x}".to_string(), "SettingsPageFonts".to_string())]);
        let l = vec![("Fonts\tand more".to_string(), "SettingsPageFonts".to_string())];
        assert_eq!(from_text("1|a", &to_text("1|a", &l)), Some(vec![("Fonts and more".to_string(), "SettingsPageFonts".to_string())]));
        assert!(from_text("1|b", &to_text("1|a", &l)).is_none(), "made for another Windows");
        assert!(!is_page("SettingsPageFonts --other") && !is_page("cmd"));
    }
}
