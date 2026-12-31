//! The language of what is on screen. The programs are written in English; a language is one text file,
//! `lang\<code>.txt` next to the programs, with lines `English = translation`.
//!
//! Text is looked up at the moment it is drawn, so no program needs to know about languages. File names and other
//! things people wrote themselves are drawn inside `raw()`, which leaves them as they are.
//!
//! A `{}` in the English line stands for a changing part ("Copied {} words = {} Wörter kopiert"). `{0}`, `{1}` in
//! the translation put the parts in another order or leave one out.

use crate::few::SortFew;
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, RwLock};

use windows::core::{Param, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{self as menus, HMENU, MENU_ITEM_FLAGS, MESSAGEBOX_RESULT, MESSAGEBOX_STYLE, MF_BITMAP, MF_OWNERDRAW, MF_SEPARATOR};

#[inline]
fn fnv1a64(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in s.as_bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Compact offset entry into `Table::blob`: `(hash, en_off, en_len, to_off, to_len)`.
/// Replaces ~10,000 individual `String` heap allocations with 2 contiguous allocations per process.
#[derive(Clone, Copy)]
struct ExactEntry {
    hash: u64,
    en_off: u32,
    en_len: u32,
    to_off: u32,
    to_len: u32,
}

#[derive(Default)]
struct Table {
    blob: Box<str>,
    exact: Vec<ExactEntry>,
    /// Lines with `{}`, by the first two characters of their first fixed part ("" when it starts with a `{}`).
    open: HashMap<String, Vec<Pattern>>,
}

struct Pattern {
    /// Fixed parts; the changing parts are between them.
    parts: Vec<String>,
    to: String,
    /// The line may begin with any text, such as a name.
    any_start: bool,
}

static TABLE: RwLock<Option<Arc<Table>>> = RwLock::new(None);
/// 0 = English. Changes with every load, so remembered texts of the last language are dropped.
static VERSION: AtomicU32 = AtomicU32::new(0);
static COUNT: AtomicU32 = AtomicU32::new(0);
/// The code of the language, as in the settings.
static NOW: RwLock<String> = RwLock::new(String::new());

thread_local! {
    static RAW: Cell<u32> = const { Cell::new(0) };
    /// The text `keep` was given last: where it is and how long.
    static KEPT: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
    /// What this thread asked for lately. Most texts are drawn again and again.
    static SEEN: RefCell<(u32, HashMap<String, Option<String>>)> = RefCell::new((0, HashMap::new()));
}

/// While this lives, text on this thread is drawn as it is.
pub struct Raw(());

impl Drop for Raw {
    fn drop(&mut self) {
        RAW.with(|r| r.set(r.get() - 1));
    }
}

/// For names of files, windows, songs and people.
#[must_use]
pub fn raw() -> Raw {
    RAW.with(|r| r.set(r.get() + 1));
    Raw(())
}

/// The same for one text, right where it is drawn or measured: `text(keep(&file.name), ...)`.
pub fn keep<T: AsRef<str> + ?Sized>(s: &T) -> &str {
    let s = s.as_ref();
    if VERSION.load(Ordering::Relaxed) != 0 {
        KEPT.with(|k| k.set((s.as_ptr() as usize, s.len())));
    }
    s
}

fn unescape(s: &str) -> String {
    s.replace("\\n", "\n")
}

fn parse(text: &str) -> Table {
    let mut t = Table::default();
    let mut blob = String::with_capacity(text.len());
    let mut exact = Vec::with_capacity(text.lines().count());
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim_end_matches('\r');
        if line.starts_with('#') {
            continue;
        }
        let Some((en, to)) = line.split_once(" = ") else { continue };
        if en.is_empty() || to.is_empty() {
            continue;
        }
        let (en, to) = (unescape(en), unescape(to));
        if en.contains("{}") {
            let parts: Vec<String> = en.split("{}").map(str::to_string).collect();
            let any_start = parts.iter().map(String::len).sum::<usize>() >= 15 || NAME_FIRST.contains(&en.as_str());
            t.open.entry(parts[0].chars().take(2).collect()).or_default().push(Pattern { parts, to, any_start });
        } else {
            let hash = fnv1a64(&en);
            let en_off = blob.len() as u32;
            let en_len = en.len() as u32;
            blob.push_str(&en);
            let to_off = blob.len() as u32;
            let to_len = to.len() as u32;
            blob.push_str(&to);
            exact.push(ExactEntry { hash, en_off, en_len, to_off, to_len });
        }
    }
    exact.sort_unstable_by_key(|e| e.hash);
    exact.shrink_to_fit();
    t.blob = blob.into_boxed_str();
    t.exact = exact;
    // The line with the most fixed text knows best.
    for v in t.open.values_mut() {
        v.sort_few_by_key(|p| std::cmp::Reverse(p.parts.iter().map(String::len).sum::<usize>()));
    }
    t
}

/// Short lines that begin with a name ("Word is using it"). Longer ones are recognized by their length.
const NAME_FIRST: [&str; 5] = ["{} is using it", "{} connected", "{} not found in {}", "{} \u{2014} Quick Look", "{}, {} and {} more"];

impl Pattern {
    fn read<'a>(&self, s: &'a str) -> Option<Vec<&'a str>> {
        let mut rest = s.strip_prefix(self.parts[0].as_str())?;
        let mut got = Vec::with_capacity(self.parts.len() - 1);
        let last = self.parts.len() - 1;
        for (i, p) in self.parts.iter().enumerate().skip(1) {
            let at = if i == last {
                rest.ends_with(p.as_str()).then(|| rest.len() - p.len())?
            } else if p.is_empty() {
                // Two changing parts next to each other ("{} item{}"): the first is a number or a word.
                rest.find(|c: char| !c.is_alphanumeric() && c != '.' && c != ',').unwrap_or(rest.len())
            } else {
                rest.find(p.as_str())?
            };
            got.push(&rest[..at]);
            rest = &rest[at + p.len()..];
        }
        Some(got)
    }

    fn write(&self, got: &[Cow<str>]) -> String {
        let mut out = String::with_capacity(self.to.len() + 16);
        let mut rest = self.to.as_str();
        let mut next = 0;
        while let Some(a) = rest.find('{') {
            let Some(b) = rest[a..].find('}').map(|b| a + b) else { break };
            out.push_str(&rest[..a]);
            let n = rest[a + 1..b].parse::<usize>().unwrap_or(next);
            next = n + 1;
            out.push_str(got.get(n).map_or("", |g| g.as_ref()));
            rest = &rest[b + 1..];
        }
        out.push_str(rest);
        out
    }
}

impl Table {
    #[inline]
    fn exact_get(&self, s: &str) -> Option<&str> {
        let h = fnv1a64(s);
        let idx = self.exact.partition_point(|e| e.hash < h);
        // Walk any hash collisions; last matching entry wins (matching HashMap::insert overwrite semantics).
        let mut found = None;
        for e in &self.exact[idx..] {
            if e.hash != h {
                break;
            }
            let en = &self.blob[e.en_off as usize..(e.en_off + e.en_len) as usize];
            if en == s {
                found = Some(&self.blob[e.to_off as usize..(e.to_off + e.to_len) as usize]);
            }
        }
        found
    }

    /// A short line that starts with a changing part would match many sentences ("{} items": "Collect items from..."),
    /// so there that part has to be a number, a known word, or a short name in capitals (PNG).
    fn is_value(&self, s: &str) -> bool {
        s.bytes().any(|b| b.is_ascii_digit()) || self.exact_get(s).is_some() || s.len() <= 6 && !s.is_empty() && s.bytes().all(|b| b.is_ascii_uppercase())
    }

    fn find(&self, s: &str, deep: bool) -> Option<String> {
        if let Some(t) = self.exact_get(s) {
            return Some(t.to_string());
        }
        let key: String = s.chars().take(2).collect();
        let one: String = s.chars().take(1).collect();
        for k in [key.as_str(), one.as_str(), ""] {
            for p in self.open.get(k).into_iter().flatten() {
                if let Some(got) = p.read(s).filter(|g| !p.parts[0].is_empty() || p.any_start || self.is_value(g[0])) {
                    let got: Vec<Cow<str>> = got.into_iter().map(|g| if deep { self.find(g, false).map_or(Cow::Borrowed(g), Cow::Owned) } else { Cow::Borrowed(g) }).collect();
                    return Some(p.write(&got));
                }
            }
        }
        // "New tab (Ctrl+T)": the keys stay. "1  Left half": so does the letter to press in a menu.
        if deep {
            if let Some(i) = s.rfind(" (").filter(|&i| s.ends_with(')') && {
                let inside = &s[i + 2..s.len() - 1];
                // keys, or a number: "Apps (6)"
                inside.bytes().all(|b| b.is_ascii_digit()) || ["Ctrl", "Alt", "Shift", "Win", "F", "Del", "Esc"].iter().any(|k| inside.starts_with(k)) || inside == "M"
            }) {
                return self.find(&s[..i], false).map(|t| t + &s[i..]);
            }
            if s.get(1..3) == Some("  ") {
                return self.find(&s[3..], false).map(|t| format!("{}{t}", &s[..3]));
            }
        }
        // "Name:", "  Name  " and "Name…" are the same word.
        let bare = s.trim();
        if deep && bare.len() < s.len() && !bare.is_empty() {
            return self.find(bare, true).map(|t| s.replacen(bare, &t, 1));
        }
        for end in [":", "\u{2026}", "..."] {
            if let Some(b) = bare.strip_suffix(end).filter(|b| deep && !b.is_empty()) {
                return self.find(b, false).map(|t| format!("{t}{end}"));
            }
        }
        None
    }
}

/// The text in the chosen language. English, unknown and `raw` text comes back unchanged.
pub fn tr(s: &str) -> Cow<'_, str> {
    let version = VERSION.load(Ordering::Relaxed);
    if version == 0 || s.is_empty() || RAW.with(Cell::get) > 0 || !s.bytes().any(|b| b.is_ascii_alphabetic()) {
        return Cow::Borrowed(s);
    }
    // Used up by the call it was meant for.
    if KEPT.with(|k| k.replace((0, 0))) == (s.as_ptr() as usize, s.len()) {
        return Cow::Borrowed(s);
    }
    let known = SEEN.with(|c| {
        let mut c = c.borrow_mut();
        if c.0 != version || c.1.len() > 4000 {
            *c = (version, HashMap::new());
        }
        c.1.get(s).cloned()
    });
    let found = known.unwrap_or_else(|| {
        let t = TABLE.read().ok().and_then(|t| t.clone());
        let f = t.and_then(|t| t.find(s, true));
        SEEN.with(|c| c.borrow_mut().1.insert(s.to_string(), f.clone()));
        f
    });
    found.map_or(Cow::Borrowed(s), Cow::Owned)
}

/// The same for text in Windows' own encoding. A closing NUL stays.
pub fn tr16(s: &[u16]) -> Cow<'_, [u16]> {
    if VERSION.load(Ordering::Relaxed) == 0 {
        return Cow::Borrowed(s);
    }
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    let Ok(text) = String::from_utf16(&s[..end]) else { return Cow::Borrowed(s) };
    match tr(&text) {
        Cow::Borrowed(_) => Cow::Borrowed(s),
        Cow::Owned(t) => {
            let mut v: Vec<u16> = t.encode_utf16().collect();
            if end < s.len() {
                v.push(0);
            }
            Cow::Owned(v)
        }
    }
}

/// Read a closed-off text: menus and message boxes get theirs as pointers.
///
/// # Safety
/// `p` is null or points to text that ends with a NUL.
unsafe fn read(p: PCWSTR) -> Option<String> {
    // SAFETY: the caller gives a text with a zero at its end, or a number where Windows allows one.
    (!p.is_null()).then(|| unsafe { p.to_string() }.ok()).flatten()
}

/// `AppendMenuW` in the chosen language. A shortcut after a tab stays as it is.
///
/// # Safety
/// As for the Windows function.
#[allow(non_snake_case, clippy::missing_errors_doc)]
pub unsafe fn AppendMenuW<P: Param<PCWSTR>>(menu: HMENU, flags: MENU_ITEM_FLAGS, id: usize, text: P) -> windows::core::Result<()> {
    // SAFETY: only read while `held` lives.
    let held = unsafe { text.param() };
    let text = held.abi();
    if VERSION.load(Ordering::Relaxed) != 0 && !flags.contains(MF_OWNERDRAW) && !flags.contains(MF_SEPARATOR) && !flags.contains(MF_BITMAP) {
        // SAFETY: the caller gives a text with a zero at its end, or a number where Windows allows one.
        if let Some(s) = unsafe { read(text) } {
            let (name, key) = s.split_once('\t').map_or((s.as_str(), None), |(a, b)| (a, Some(b)));
            // "&Save": the marked letter belongs to the English word.
            let plain = name.replace("&&", "\u{1}").replace('&', "").replace('\u{1}', "&&");
            if let Cow::Owned(t) = tr(&plain) {
                let t = key.map_or(t.clone(), |k| format!("{t}\t{k}"));
                let w = crate::wide::to_wide_z(&t);
                // SAFETY: the caller gives a text with a zero at its end, or a number where Windows allows one.
                return unsafe { menus::AppendMenuW(menu, flags, id, PCWSTR(w.as_ptr())) };
            }
        }
    }
    // SAFETY: the caller gives a text with a zero at its end, or a number where Windows allows one.
    unsafe { menus::AppendMenuW(menu, flags, id, text) }
}

/// `MessageBoxW` in the chosen language.
///
/// # Safety
/// As for the Windows function.
#[allow(non_snake_case)]
pub unsafe fn MessageBoxW(owner: Option<HWND>, text: PCWSTR, title: PCWSTR, style: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    // SAFETY: the caller gives a text with a zero at its end, or a number where Windows allows one.
    let go = |p: PCWSTR| unsafe { read(p) }.map(|s| crate::wide::to_wide_z(&tr(&s)));
    let (a, b) = (go(text), go(title));
    let at = |w: &Option<Vec<u16>>| w.as_ref().map_or(PCWSTR::null(), |w| PCWSTR(w.as_ptr()));
    // SAFETY: the caller gives a text with a zero at its end, or a number where Windows allows one.
    unsafe { menus::MessageBoxW(owner, at(&a), at(&b), style) }
}

/// Put a window's title into the chosen language. Not for titles with a file name in them.
pub fn title(h: HWND, english: &str) {
    let w = crate::wide::to_wide_z(&tr(english));
    // SAFETY: a NUL-terminated text that lives through the call.
    let _ = unsafe { menus::SetWindowTextW(h, PCWSTR(w.as_ptr())) };
}

/// Take the language from the settings (`[shell] language`). Cheap when it is the same as before. True = it is another one.
pub fn follow(setting: &str) -> bool {
    let code = if setting.trim() == "en" { "" } else { setting.trim() };
    if NOW.read().is_ok_and(|n| *n == code) {
        return false;
    }
    if let Ok(mut n) = NOW.write() {
        *n = code.to_string();
    }
    load(code);
    true
}

/// The same, reading the settings.
pub fn start() -> bool {
    follow(&crate::ini::IniStore::new().get("shell", "language").unwrap_or_default())
}

fn dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)).unwrap_or_default().join("lang")
}

/// The languages there are files for: (code, name in that language). English is always first.
pub fn list() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = std::fs::read_dir(dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let code = p.file_stem()?.to_str()?.to_string();
            let text = (p.extension()? == "txt").then(|| std::fs::read_to_string(&p).ok())??;
            // First line: "# Deutsch"
            let name = text.lines().next()?.trim_start_matches('\u{feff}').strip_prefix('#')?.trim().to_string();
            Some((code, name))
        })
        .collect();
    v.sort_few_by_key(|l| l.1.to_lowercase());
    v.insert(0, ("en".into(), "English".into()));
    v
}

/// Switch the language of this program. "" and "en" are English.
pub fn load(code: &str) {
    let code = code.trim();
    let plain = code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let table = (plain && !code.is_empty() && code != "en").then(|| std::fs::read_to_string(dir().join(format!("{code}.txt"))).ok()).flatten();
    set(table.as_deref());
}

/// `text`: the contents of a language file.
pub fn set(text: Option<&str>) {
    let on = text.is_some();
    if let Ok(mut t) = TABLE.write() {
        *t = text.map(|t| Arc::new(parse(t)));
    }
    let n = COUNT.fetch_add(1, Ordering::Relaxed) + 1;
    VERSION.store(if on { n } else { 0 }, Ordering::Relaxed);
}

/// The chosen language for Windows' own date formats. Null (= as set in Windows) while it is English.
pub fn locale() -> PCWSTR {
    static NAMES: RwLock<Vec<(u32, &'static [u16])>> = RwLock::new(Vec::new());
    let v = version();
    if v == 0 {
        return PCWSTR::null();
    }
    if let Some(n) = NAMES.read().ok().and_then(|n| n.iter().find(|n| n.0 == v).map(|n| n.1)) {
        return PCWSTR(n.as_ptr());
    }
    let code = NOW.read().map(|n| n.clone()).unwrap_or_default();
    // A few bytes per change of language, kept so the pointer stays good.
    let name: &'static [u16] = Box::leak(crate::wide::to_wide_z(&code).into_boxed_slice());
    if let Ok(mut n) = NAMES.write() {
        n.push((v, name));
    }
    PCWSTR(name.as_ptr())
}

/// Changes whenever the language does: for texts laid out and kept.
pub fn version() -> u32 {
    VERSION.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_up_text() {
        let t = parse("# Test\nSave = Simpan\n{} words = {} kata\nCopied {} of {} = {1} bagian, {0} disalin\n{} item{} selected = {0} dipilih\nOpened {} = Membuka {}\nSearch in {} = Cari di {}\nLine\\nbreak = Baris\\nbaru\nSettings = Setelan\n");
        let f = |s: &str| t.find(s, true).unwrap_or_else(|| s.to_string());
        assert_eq!(f("Save"), "Simpan");
        assert_eq!(f("Save\u{2026}"), "Simpan\u{2026}");
        assert_eq!(f("  Save: "), "  Simpan: ");
        assert_eq!(f("12 words"), "12 kata");
        assert_eq!(f("Copied 3 of 9"), "9 bagian, 3 disalin");
        assert_eq!(f("1 item selected"), "1 dipilih");
        assert_eq!(f("2,500 items selected"), "2,500 dipilih");
        assert_eq!(f("Opened a = b.txt"), "Membuka a = b.txt");
        assert_eq!(f("Search in Settings"), "Cari di Setelan");
        assert_eq!(f("Line\nbreak"), "Baris\nbaru");
        assert_eq!(f("Savings"), "Savings");
        assert_eq!(f("Many words"), "Many words");
        assert_eq!(f("Drag items selected"), "Drag items selected");
        assert_eq!(f("Save (Ctrl+S)"), "Simpan (Ctrl+S)");
        assert_eq!(f("Save (copy)"), "Save (copy)");
        let t = parse("{} is using it = Dipakai {}\n{} could not be opened = {} tidak bisa dibuka\n{} items = {} item\n");
        assert_eq!(t.find("Word is using it", true).as_deref(), Some("Dipakai Word"));
        assert_eq!(t.find("a b.txt could not be opened", true).as_deref(), Some("a b.txt tidak bisa dibuka"));
        assert_eq!(t.find("Collect items", true), None);
        assert_eq!(f("Save (12)"), "Simpan (12)");
        assert_eq!(f("1  Save"), "1  Simpan");
        assert_eq!(f(""), "");
    }
    /// The files that ship with AetherRS: every text there, no line broken, the same changing parts as in English.
    #[test]
    fn shipped_files_are_complete() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lang");
        let mut keys: Option<Vec<String>> = None;
        let mut n = 0;
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let (name, text) = (e.file_name(), std::fs::read_to_string(e.path()).unwrap());
            assert!(text.starts_with("# "), "{name:?} has no name on its first line");
            let mut here = Vec::new();
            for l in text.lines().filter(|l| !l.starts_with('#')) {
                let (en, to) = l.split_once(" = ").unwrap_or_else(|| panic!("{name:?}: {l}"));
                assert!(!to.trim().is_empty(), "{name:?}: {l}");
                let parts = en.matches("{}").count();
                if parts > 0 {
                    assert!(to.contains('{'), "{name:?}: {l}");
                } else if !en.contains('{') {
                    assert!(!to.contains('{'), "{name:?}: {l}");
                }
                for i in to.split('{').skip(1).filter_map(|p| p.split('}').next()?.parse::<usize>().ok()) {
                    assert!(i < parts, "{name:?}: {l}");
                }
                here.push(en.to_string());
            }
            here.sort();
            assert!(here.windows(2).all(|w| w[0] != w[1]), "{name:?} has a text twice");
            assert_eq!(*keys.get_or_insert_with(|| here.clone()), here, "{name:?} has other texts than the rest");
            n += 1;
        }
        assert_eq!(n, 6);
    }

    #[test]
    fn switching_marks_and_raw_text() {
        set(Some("# X\nSave = Simpan\n"));
        assert_eq!(tr("Save"), "Simpan");
        assert_eq!(tr(keep("Save")), "Save");
        {
            let _r = raw();
            assert_eq!(tr("Save"), "Save");
        }
        assert_eq!(tr16(&[83, 97, 118, 101, 0]).len(), 7);
        set(None);
        assert_eq!(tr("Save"), "Save");
    }
}
