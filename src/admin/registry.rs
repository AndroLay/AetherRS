//! Changing the registry so that every step can be taken back. Before anything is written, what was there goes into a
//! `.reg` file that Windows itself understands, so it can be restored even without AetherRS. Searching runs beside.

use super::data::RegRoot;
use crate::wide::{pcw, to_wide_z};
use std::path::{Path, PathBuf};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::*;

/// A value as it is stored: its kind and its bytes.
pub type Raw = (u32, Vec<u8>);

/// A key with everything in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tree {
    pub values: Vec<(String, Raw)>,
    pub keys: Vec<(String, Tree)>,
}

/// One step. `before` and `after` are what is there on either side of it, so it works in both directions.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Value { root: RegRoot, key: String, name: String, before: Option<Raw>, after: Option<Raw> },
    Key { root: RegRoot, key: String, before: Option<Tree>, after: Option<Tree> },
    /// Everything one file changes. It is taken back as a whole.
    Many(Vec<Step>),
}

/// A key larger than this is not deleted here: it could not be kept for undoing.
const MOST: usize = 16 << 20;

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: opened for us, closed once.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn why(e: WIN32_ERROR) -> String {
    match e.0 {
        2 => "This is not there any more".into(),
        5 => "Windows needs administrator rights for this".into(),
        c => format!("Windows reported error {c}"),
    }
}

fn open(root: RegRoot, key: &str, access: REG_SAM_FLAGS) -> Result<Key, String> {
    let k = to_wide_z(key);
    let mut h = HKEY::default();
    // SAFETY: the text lives for the call; the handle is closed when `Key` goes.
    let r = unsafe { RegOpenKeyExW(root.hkey(), pcw(&k), None, access, &mut h) };
    if r == ERROR_SUCCESS { Ok(Key(h)) } else { Err(why(r)) }
}

pub fn get(root: RegRoot, key: &str, name: &str) -> Result<Option<Raw>, String> {
    let h = open(root, key, KEY_READ)?;
    let n = to_wide_z(name);
    let mut buf = vec![0u8; 1024];
    loop {
        let (mut kind, mut len) = (REG_VALUE_TYPE(0), buf.len() as u32);
        // SAFETY: the buffer and its length belong together.
        let r = unsafe { RegQueryValueExW(h.0, pcw(&n), None, Some(&mut kind), Some(buf.as_mut_ptr()), Some(&mut len)) };
        match r {
            ERROR_SUCCESS => {
                buf.truncate(len as usize);
                return Ok(Some((kind.0, buf)));
            }
            ERROR_FILE_NOT_FOUND => return Ok(None),
            ERROR_MORE_DATA if (len as usize) < MOST => buf.resize(len as usize + 256, 0),
            e => return Err(why(e)),
        }
    }
}

fn put(root: RegRoot, key: &str, name: &str, v: Option<&Raw>) -> Result<(), String> {
    let h = open(root, key, KEY_SET_VALUE)?;
    let n = to_wide_z(name);
    // SAFETY: the texts and bytes live for the calls.
    let r = unsafe {
        match v {
            Some((kind, b)) => RegSetValueExW(h.0, pcw(&n), None, REG_VALUE_TYPE(*kind), Some(b)),
            None => RegDeleteValueW(h.0, pcw(&n)),
        }
    };
    if r == ERROR_SUCCESS || (v.is_none() && r == ERROR_FILE_NOT_FOUND) { Ok(()) } else { Err(why(r)) }
}

/// The names of the keys and values directly in a key.
pub fn names(root: RegRoot, key: &str) -> Result<(Vec<String>, Vec<String>), String> {
    let h = open(root, key, KEY_READ)?;
    let (mut keys, mut values) = (Vec::new(), Vec::new());
    let mut buf = vec![0u16; 16_384]; // a value's name has 16 383 characters at most
    // SAFETY: the buffer and its length belong together.
    unsafe {
        loop {
            let mut n = buf.len() as u32;
            match RegEnumKeyExW(h.0, keys.len() as u32, Some(PWSTR(buf.as_mut_ptr())), &mut n, None, None, None, None) {
                ERROR_SUCCESS => {}
                ERROR_NO_MORE_ITEMS => break,
                e => return Err(why(e)), // half a list must not look like a whole one
            }
            keys.push(String::from_utf16_lossy(&buf[..n as usize]));
        }
        loop {
            let mut n = buf.len() as u32;
            match RegEnumValueW(h.0, values.len() as u32, Some(PWSTR(buf.as_mut_ptr())), &mut n, None, None, None, None) {
                ERROR_SUCCESS => {}
                ERROR_NO_MORE_ITEMS => break,
                e => return Err(why(e)),
            }
            values.push(String::from_utf16_lossy(&buf[..n as usize]));
        }
    }
    Ok((keys, values))
}

/// A name that neither these functions nor a `.reg` file can hold: with it there would be no way back.
fn odd(name: &str) -> bool {
    name.contains(['\0', '\r', '\n', '\u{FFFD}'])
}
const ODD: &str = "Something in here has a name that can't be kept for undoing, so it is left alone";

/// Everything in a key. An error when a part can't be read or it is too large: half a copy would be no way back.
pub fn tree(root: RegRoot, key: &str) -> Result<Tree, String> {
    fn go(root: RegRoot, key: &str, size: &mut usize, depth: usize) -> Result<Tree, String> {
        let (keys, values) = names(root, key)?;
        let mut t = Tree::default();
        for n in values {
            let v = if odd(&n) { None } else { get(root, key, &n)? }.ok_or(ODD)?;
            *size += v.1.len() + n.len() * 2 + 16;
            t.values.push((n, v));
        }
        if *size > MOST || depth > 128 {
            return Err("This key is too large to be kept for undoing".into());
        }
        for k in keys {
            if odd(&k) {
                return Err(ODD.into());
            }
            let sub = go(root, &join(key, &k), size, depth + 1)?;
            *size += k.len() * 2 + 16;
            t.keys.push((k, sub));
        }
        Ok(t)
    }
    go(root, key, &mut 0, 0)
}

pub fn join(key: &str, name: &str) -> String {
    if key.is_empty() || name.is_empty() { format!("{key}{name}") } else { format!("{key}\\{name}") }
}

fn make(root: RegRoot, key: &str, t: &Tree) -> Result<(), String> {
    let k = to_wide_z(key);
    let mut h = HKEY::default();
    // SAFETY: the text lives for the call; the handle is closed when `Key` goes.
    let r = unsafe { RegCreateKeyExW(root.hkey(), pcw(&k), None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_READ | KEY_WRITE, None, &mut h, None) };
    if r != ERROR_SUCCESS {
        return Err(why(r));
    }
    drop(Key(h));
    // One part that can't be written must not keep the others from coming back.
    let mut failed = None;
    for (n, v) in &t.values {
        if !get(root, key, n).is_ok_and(|now| now.as_ref() == Some(v)) {
            failed = put(root, key, n, Some(v)).err().or(failed);
        }
    }
    for (n, sub) in &t.keys {
        failed = make(root, &join(key, n), sub).err().or(failed);
    }
    failed.map_or(Ok(()), Err)
}

/// Names in order, for comparing: Windows lists values in the order in which they were written.
fn sorted(mut t: Tree) -> Tree {
    t.values.sort_by_cached_key(|v| v.0.to_lowercase());
    t.keys.sort_by_cached_key(|k| k.0.to_lowercase());
    t.keys = t.keys.into_iter().map(|(n, k)| (n, sorted(k))).collect();
    t
}

/// Keys Windows can't do without. They and everything above them are never deleted as a whole; single things in them are.
fn needed(root: RegRoot, key: &str) -> bool {
    const MACHINE: [&str; 29] = [
        "software\\classes", "software\\policies", "software\\microsoft\\windows\\currentversion", "software\\microsoft\\windows nt\\currentversion",
        "software\\microsoft\\windows defender", "software\\microsoft\\cryptography", "software\\microsoft\\ole", "software\\microsoft\\rpc",
        "software\\wow6432node\\microsoft\\windows", "system\\currentcontrolset\\control", "system\\currentcontrolset\\services", "system\\currentcontrolset\\enum",
        "system\\currentcontrolset\\hardware profiles", "system\\select", "system\\setup", "system\\mounteddevices", "sam", "security", "hardware",
        // Without these it does not start, or nobody can sign in or open a program.
        "system\\currentcontrolset\\control\\session manager", "system\\currentcontrolset\\control\\lsa", "system\\currentcontrolset\\control\\class",
        "system\\currentcontrolset\\control\\safeboot", "software\\microsoft\\windows nt\\currentversion\\winlogon",
        "software\\microsoft\\windows nt\\currentversion\\profilelist", "software\\classes\\clsid", "software\\classes\\interface",
        "software\\classes\\exefile", "software\\classes\\.exe",
    ];
    const USER: [&str; 9] = [
        "software\\classes", "software\\policies", "software\\microsoft\\windows\\currentversion", "software\\microsoft\\windows nt\\currentversion", "control panel\\desktop",
        "environment", "volatile environment", "appevents", "software\\microsoft\\windows\\currentversion\\explorer",
    ];
    let k = key.trim_matches('\\').to_lowercase();
    let above = |list: &[&str], k: &str| k.is_empty() || list.iter().any(|n| *n == k || n.strip_prefix(k).is_some_and(|rest| rest.starts_with('\\')));
    // The numbered sets are what "CurrentControlSet" points to.
    let same = k.strip_prefix("system\\controlset").and_then(|t| t.split_once('\\').map_or(Some(""), |(_, t)| Some(t)));
    match root {
        RegRoot::Hklm => above(&MACHINE, &k) || same.is_some_and(|t| above(&MACHINE, join("system\\currentcontrolset", t).as_str())),
        RegRoot::Hkcu => above(&USER, &k),
        // One key per user, and in it the same as above.
        RegRoot::Hku => k.split_once('\\').is_none_or(|(_, t)| above(&USER, t)),
        // Everything that is changed there goes to its real place first (`real`).
        RegRoot::Hkcr => true,
        RegRoot::Hkcc => !k.contains('\\'),
    }
}

fn unmake(root: RegRoot, key: &str) -> Result<(), String> {
    if needed(root, key) {
        return Err("This key is needed by Windows".into());
    }
    let k = to_wide_z(key);
    // SAFETY: the text lives for the call.
    let r = unsafe { RegDeleteTreeW(root.hkey(), pcw(&k)) };
    if r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND { Ok(()) } else { Err(why(r)) }
}

/// HKEY_CLASSES_ROOT shows two places as one. A change goes to the place that has the key, or the nearest one above it;
/// otherwise undoing could put into one what came from the other.
fn real(root: RegRoot, key: &str) -> (RegRoot, String) {
    if root != RegRoot::Hkcr {
        return (root, key.to_string());
    }
    let at = |k: &str| join("Software\\Classes", k);
    let mut part = key.trim_matches('\\');
    while !part.is_empty() {
        for place in [RegRoot::Hkcu, RegRoot::Hklm] {
            if open(place, &at(part), KEY_READ).is_ok() {
                return (place, at(key));
            }
        }
        part = part.rsplit_once('\\').map_or("", |(up, _)| up);
    }
    (RegRoot::Hklm, at(key))
}

const HALF: &str = "Not everything could be put back. What was there is in the folder backup\\registry";
fn half(e: &str) -> String {
    format!("{e}. {HALF}")
}

impl Step {
    /// Change or, with `None`, delete a value.
    pub fn value(root: RegRoot, key: &str, name: &str, after: Option<Raw>) -> Result<Self, String> {
        if odd(name) {
            return Err(ODD.into());
        }
        let (mut to, mut at) = real(root, key);
        if root == RegRoot::Hkcr && get(to, &at, name)?.is_none() {
            // The key is in both places and the value in the other one.
            let other = if to == RegRoot::Hkcu { RegRoot::Hklm } else { RegRoot::Hkcu };
            if get(other, &at, name).is_ok_and(|v| v.is_some()) {
                (to, at) = (other, at);
            }
        }
        Ok(Self::Value { before: get(to, &at, name)?, root: to, key: at, name: name.into(), after })
    }
    pub fn delete_key(root: RegRoot, key: &str) -> Result<Self, String> {
        let (root, key) = real(root, key);
        if needed(root, &key) {
            return Err("This key is needed by Windows".into());
        }
        Ok(Self::Key { before: Some(tree(root, &key)?), root, key, after: None })
    }
    pub fn new_key(root: RegRoot, key: &str) -> Result<Self, String> {
        if open(root, key, KEY_READ).is_ok() {
            return Err("There is already a key with this name".into());
        }
        if odd(key) {
            return Err(ODD.into());
        }
        let (root, key) = real(root, key);
        Ok(Self::Key { root, key, before: None, after: Some(Tree::default()) })
    }

    /// A key gets another name: everything in it goes along.
    pub fn rename_key(root: RegRoot, key: &str, name: &str) -> Result<Self, String> {
        let gone = Self::delete_key(root, key)?;
        let to = key.rsplit_once('\\').map_or_else(|| name.to_string(), |(up, _)| join(up, name));
        let mut made = Self::new_key(root, &to)?;
        if let (Self::Key { before, .. }, Self::Key { after, .. }) = (&gone, &mut made) {
            after.clone_from(before);
        }
        Ok(Self::Many(vec![made, gone]))
    }

    fn turned(&self) -> Self {
        let mut s = self.clone();
        match &mut s {
            Self::Value { before, after, .. } => std::mem::swap(before, after),
            Self::Key { before, after, .. } => std::mem::swap(before, after),
            Self::Many(v) => *v = v.iter().rev().map(Self::turned).collect(),
        }
        s
    }

    /// Do it. When it fails, everything is as it was before, or the error says that it isn't.
    fn run(&self) -> Result<(), String> {
        match self {
            // One call: it happens or it doesn't.
            Self::Value { root, key, name, after, .. } => put(*root, key, name, after.as_ref()),
            Self::Key { root, key, before, after } => {
                let act = |t: &Option<Tree>| match t {
                    Some(t) => make(*root, key, t),
                    None => unmake(*root, key),
                };
                act(after).map_err(|e| {
                    // Windows can stop in the middle, at one key that is protected.
                    let whole = || match before {
                        Some(b) => tree(*root, key).is_ok_and(|now| sorted(now) == sorted(b.clone())),
                        None => open(*root, key, KEY_READ).is_err(),
                    };
                    if !whole() {
                        let _ = act(before);
                    }
                    if whole() { e } else { half(&e) }
                })
            }
            Self::Many(v) => {
                for (i, s) in v.iter().enumerate() {
                    if let Err(e) = s.run() {
                        // Half a file is worse than none: back to how it was.
                        let failed = v[..i].iter().rev().filter(|s| s.turned().run().is_err()).count();
                        return Err(if failed == 0 || e.ends_with(HALF) { e } else { half(&e) });
                    }
                }
                Ok(())
            }
        }
    }

    /// What was there before, as a file Windows can read in again.
    pub fn backup(&self) -> String {
        let mut out = String::from(HEAD);
        self.write_before(&mut out);
        out
    }

    fn write_before(&self, out: &mut String) {
        match self {
            Self::Value { root, key, name, before, .. } => {
                *out += &format!("\r\n[{}]\r\n{}", place(*root, key), value_line(name, before.as_ref()));
            }
            Self::Key { root, key, before: Some(t), .. } => write_tree(out, &place(*root, key), t),
            Self::Key { root, key, before: None, .. } => *out += &format!("\r\n[-{}]\r\n", place(*root, key)),
            // The last change first, as when it is taken back.
            Self::Many(v) => v.iter().rev().for_each(|s| s.write_before(out)),
        }
    }
}

pub fn root_named(name: &str) -> Option<RegRoot> {
    Some(match name.trim().to_ascii_uppercase().as_str() {
        "HKEY_CURRENT_USER" | "HKCU" => RegRoot::Hkcu,
        "HKEY_LOCAL_MACHINE" | "HKLM" => RegRoot::Hklm,
        "HKEY_CLASSES_ROOT" | "HKCR" => RegRoot::Hkcr,
        "HKEY_USERS" | "HKU" => RegRoot::Hku,
        "HKEY_CURRENT_CONFIG" | "HKCC" => RegRoot::Hkcc,
        _ => return None,
    })
}

/// The place as Windows writes it.
pub fn place(root: RegRoot, key: &str) -> String {
    let r = match root {
        RegRoot::Hkcu => "HKEY_CURRENT_USER",
        RegRoot::Hklm => "HKEY_LOCAL_MACHINE",
        RegRoot::Hkcr => "HKEY_CLASSES_ROOT",
        RegRoot::Hku => "HKEY_USERS",
        RegRoot::Hkcc => "HKEY_CURRENT_CONFIG",
    };
    join(r, key)
}

fn write_tree(out: &mut String, at: &str, t: &Tree) {
    *out += &format!("\r\n[{at}]\r\n");
    for (n, v) in &t.values {
        *out += &value_line(n, Some(v));
    }
    for (n, sub) in &t.keys {
        write_tree(out, &join(at, n), sub);
    }
}

/// The text of a stored value, if it is one and nothing would be lost by writing it as text.
pub fn as_text(b: &[u8]) -> Option<String> {
    if b.len() % 2 != 0 {
        return None;
    }
    let mut u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    if u.pop() != Some(0) || u.contains(&0) {
        return None;
    }
    String::from_utf16(&u).ok().filter(|s| !s.contains(['\r', '\n']))
}

/// One line of a `.reg` file; without a value the line that deletes it.
pub fn value_line(name: &str, v: Option<&Raw>) -> String {
    let marks = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
    let left = if name.is_empty() { "@".to_string() } else { marks(name) };
    let right = match v {
        None => "-".to_string(),
        Some((1, b)) if as_text(b).is_some() => marks(&as_text(b).unwrap_or_default()),
        Some((4, b)) if b.len() == 4 => format!("dword:{:08x}", u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
        Some((kind, b)) => {
            let hex: Vec<String> = b.iter().map(|x| format!("{x:02x}")).collect();
            format!("hex{}:{}", if *kind == 3 { String::new() } else { format!("({kind:x})") }, hex.join(","))
        }
    };
    format!("{left}={right}\r\n")
}

const HEAD: &str = "Windows Registry Editor Version 5.00\r\n";

/// A key with everything in it as a `.reg` file.
pub fn export(root: RegRoot, key: &str) -> Result<String, String> {
    let mut out = String::from(HEAD);
    write_tree(&mut out, &place(root, key), &tree(root, key)?);
    Ok(out)
}

/// One line of a file: what it does to which key.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Key(RegRoot, String),
    DropKey(RegRoot, String),
    Value(RegRoot, String, String, Option<Raw>),
}

/// The text of a `.reg` file as Windows or an older Windows wrote it.
/// An error rather than a text with replaced characters: those would be written into the registry.
pub fn text_of(b: &[u8]) -> Result<String, String> {
    use windows::Win32::Globalization::{MultiByteToWideChar, CP_ACP, MB_ERR_INVALID_CHARS};
    let damaged = || "This file is damaged".to_string();
    match b {
        [0xFF, 0xFE, rest @ ..] if rest.len() % 2 == 0 => {
            String::from_utf16(&rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()).map_err(|_| damaged())
        }
        [0xFF, 0xFE, ..] => Err(damaged()),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8(rest.to_vec()).map_err(|_| damaged()),
        [] => Ok(String::new()),
        _ => String::from_utf8(b.to_vec()).or_else(|_| {
            // Saved by an older program in the alphabet of this PC.
            // SAFETY: the first call only counts, the second fills exactly that many places.
            let wide = unsafe {
                let n = MultiByteToWideChar(CP_ACP, MB_ERR_INVALID_CHARS, b, None).max(0) as usize;
                let mut w = vec![0u16; n];
                let got = if n == 0 { 0 } else { MultiByteToWideChar(CP_ACP, MB_ERR_INVALID_CHARS, b, Some(&mut w)).max(0) as usize };
                w.truncate(got);
                w
            };
            if wide.is_empty() { Err(damaged()) } else { String::from_utf16(&wide).map_err(|_| damaged()) }
        }),
    }
}

/// The text between quotation marks at the beginning, and what comes after it.
fn quoted(s: &str) -> Option<(String, &str)> {
    let mut out = String::new();
    let mut c = s.strip_prefix('"')?.char_indices();
    while let Some((i, ch)) = c.next() {
        match ch {
            '\\' => out.push(c.next()?.1),
            '"' => return Some((out, &s[i + 2..])),
            ch => out.push(ch),
        }
    }
    None
}

fn data(s: &str) -> Option<Option<Raw>> {
    let s = s.trim();
    if s == "-" {
        return Some(None);
    }
    if s.starts_with('"') {
        let (t, rest) = quoted(s)?;
        return rest.trim().is_empty().then(|| Some((1, t.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect())));
    }
    if let Some(n) = s.strip_prefix("dword:") {
        return u32::from_str_radix(n.trim(), 16).ok().map(|n| Some((4, n.to_le_bytes().to_vec())));
    }
    let (kind, hex) = s.strip_prefix("hex")?.split_once(':')?;
    let kind = if kind.is_empty() { 3 } else { u32::from_str_radix(kind.strip_prefix('(')?.strip_suffix(')')?, 16).ok()? };
    let bytes: Option<Vec<u8>> = hex.split(',').map(str::trim).filter(|h| !h.is_empty()).map(|h| u8::from_str_radix(h, 16).ok()).collect();
    Some(Some((kind, bytes?)))
}

/// Reads a `.reg` file. Nothing is changed; a line that can't be understood is an error, because leaving it out would do
/// something else than the file says.
pub fn read_file(text: &str) -> Result<Vec<Line>, String> {
    let mut lines = text.lines().map(str::trim_end);
    let first = lines.find(|l| !l.trim().is_empty()).unwrap_or("").trim_start_matches('\u{feff}');
    if first != HEAD.trim_end() && first != "REGEDIT4" {
        return Err("This is not a registry file".into());
    }
    // Files of Windows 98 hold text in the alphabet of that PC, and some values in another form.
    if first == "REGEDIT4" && (!text.is_ascii() || ["hex(2)", "hex(7)"].iter().any(|h| text.contains(h))) {
        return Err("This file has the old format of Windows 98 and can't be read safely".into());
    }
    let mut out = Vec::new();
    let mut at: Option<(RegRoot, String)> = None;
    while let Some(l) = lines.next() {
        let mut l = l.trim_start().to_string();
        if l.is_empty() || l.starts_with(';') {
            continue;
        }
        // Long rows of numbers go on in the next line.
        while l.ends_with('\\') && l.contains("hex") {
            l.pop();
            let Some(more) = lines.next() else { break };
            l += more.trim();
        }
        let bad = || format!("This line can't be understood: {}", l.chars().take(80).collect::<String>());
        if let Some(k) = l.strip_prefix('[').and_then(|k| k.strip_suffix(']')) {
            let (gone, k) = k.strip_prefix('-').map_or((false, k), |k| (true, k));
            let (r, key) = k.split_once('\\').unwrap_or((k, ""));
            let root = root_named(r).ok_or_else(bad)?;
            if key.is_empty() {
                return Err(bad());
            }
            out.push(if gone { Line::DropKey(root, key.into()) } else { Line::Key(root, key.into()) });
            at = (!gone).then(|| (root, key.to_string()));
            continue;
        }
        let (root, key) = at.clone().ok_or_else(bad)?;
        let (name, rest) = if let Some(r) = l.strip_prefix('@') { (String::new(), r) } else { quoted(&l).ok_or_else(bad)? };
        let v = data(rest.trim_start().strip_prefix('=').ok_or_else(bad)?).ok_or_else(bad)?;
        out.push(Line::Value(root, key, name, v));
    }
    Ok(out)
}

/// What a file would change here, without what is the same already. Reads the registry and changes nothing.
/// Every line is compared with what the lines before it leave behind, not with the registry as it is now.
pub fn plan(lines: &[Line]) -> Result<Step, String> {
    #[derive(Default)]
    struct Then {
        steps: Vec<Step>,
        /// Deleted by the file, with everything below.
        gone: Vec<(RegRoot, String)>,
        made: Vec<(RegRoot, String)>,
        /// Last planned contents: by key, then by name.
        values: std::collections::HashMap<(u8, String), std::collections::HashMap<String, Option<Raw>>>,
    }
    let number = |r: RegRoot| match r { RegRoot::Hkcu => 0u8, RegRoot::Hklm => 1, RegRoot::Hkcr => 2, RegRoot::Hku => 3, RegRoot::Hkcc => 4 };
    fn under(key: &str, top: &str) -> bool {
        key.strip_prefix(top).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
    }
    impl Then {
        fn is_gone(&self, r: RegRoot, k: &str) -> bool {
            self.gone.iter().any(|g| g.0 == r && under(k, &g.1))
        }
        /// `k` is in small letters, `key` as it is written.
        fn exists(&self, r: RegRoot, k: &str, key: &str) -> bool {
            self.made.iter().any(|m| m.0 == r && m.1 == k) || !self.is_gone(r, k) && open(r, key, KEY_READ).is_ok()
        }
    }
    let mut t = Then::default();
    for l in lines {
        let (Line::Key(r, key) | Line::DropKey(r, key) | Line::Value(r, key, ..)) = l;
        let (r, key) = real(*r, key.trim_matches('\\'));
        let k = key.to_lowercase();
        if odd(&key) {
            return Err(ODD.into());
        }
        match l {
            Line::Key(..) => {
                // One step for each key that is missing on the way, so undoing removes exactly those.
                let ends = key.match_indices('\\').map(|(i, _)| i).chain([key.len()]);
                for end in ends {
                    let (part, low) = (&key[..end], key[..end].to_lowercase());
                    if !t.exists(r, &low, part) {
                        t.steps.push(Step::Key { root: r, key: part.into(), before: None, after: Some(Tree::default()) });
                        t.made.push((r, low));
                    }
                }
            }
            Line::DropKey(..) => {
                if !t.exists(r, &k, &key) {
                    continue;
                }
                if needed(r, &key) {
                    return Err(format!("This key is needed by Windows: {}", place(r, &key)));
                }
                // What the file did in it before no longer matters. Its own deletion stays, if there was one.
                let own = |s: &Step| matches!(s, Step::Key { before: Some(_), after: None, key, .. } if key.to_lowercase() == k);
                t.steps.retain(|s| match s {
                    Step::Value { root, key, .. } | Step::Key { root, key, .. } => *root != r || !under(&key.to_lowercase(), &k) || own(s),
                    Step::Many(_) => true,
                });
                t.made.retain(|m| m.0 != r || !under(&m.1, &k));
                t.values.retain(|at, _| at.0 != number(r) || !under(&at.1, &k));
                if !t.is_gone(r, &k) && open(r, &key, KEY_READ).is_ok() {
                    t.steps.push(Step::Key { before: Some(tree(r, &key)?), root: r, key, after: None });
                }
                t.gone.push((r, k));
            }
            Line::Value(_, _, name, v) => {
                if odd(name) {
                    return Err(ODD.into());
                }
                let n = name.to_lowercase();
                let known = t.values.get(&(number(r), k.clone())).and_then(|v| v.get(&n)).cloned();
                let before = match known {
                    Some(b) => b,
                    None if t.is_gone(r, &k) || t.made.iter().any(|m| m.0 == r && m.1 == k) => None,
                    None => get(r, &key, name)?,
                };
                if before != *v {
                    t.steps.push(Step::Value { root: r, key, name: name.clone(), before, after: v.clone() });
                    t.values.entry((number(r), k)).or_default().insert(n, v.clone());
                }
            }
        }
    }
    Ok(Step::Many(t.steps))
}

/// The plan in a few lines for the question before it: how many of each, and the first of them.
pub fn tell(s: &Step) -> Vec<String> {
    let one = |s: &Step| match s {
        Step::Value { root, key, name, after, .. } => {
            let n = if name.is_empty() { "(Default)" } else { name };
            format!("{} {} \u{203a} {n}", if after.is_some() { "=" } else { "\u{2212}" }, place(*root, key))
        }
        Step::Key { root, key, after, .. } => format!("{} {}", if after.is_some() { "+" } else { "\u{2212}" }, place(*root, key)),
        Step::Many(v) => format!("{}", v.len()),
    };
    match s {
        Step::Many(v) => v.iter().map(one).collect(),
        s => vec![one(s)],
    }
}

pub fn backup_dir() -> PathBuf {
    crate::log::exe_dir().join("backup").join("registry")
}

/// The steps taken since the window was opened.
#[derive(Default)]
pub struct History {
    done: Vec<Step>,
    undone: Vec<Step>,
}

impl History {
    /// Writes the backup, then changes the registry. Without the backup nothing is changed.
    pub fn take(&mut self, s: Step, dir: &Path) -> Result<(), String> {
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_millis());
        // Windows writes these files in this way, with the mark at the beginning.
        let bytes: Vec<u8> = std::iter::once(0xFEFFu16).chain(s.backup().encode_utf16()).flat_map(u16::to_le_bytes).collect();
        std::fs::create_dir_all(dir)
            .and_then(|()| std::fs::write(dir.join(format!("before-{at}-{}.reg", self.done.len())), bytes))
            .map_err(|_| "Not changed: the backup could not be written".to_string())?;
        s.run()?;
        self.done.push(s);
        self.undone.clear();
        Ok(())
    }
    pub fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }
    pub fn undo(&mut self) -> Result<(), String> {
        let Some(s) = self.done.last() else { return Ok(()) };
        s.turned().run()?;
        self.undone.extend(self.done.pop());
        Ok(())
    }
    pub fn redo(&mut self) -> Result<(), String> {
        let Some(s) = self.undone.last() else { return Ok(()) };
        s.run()?;
        self.done.extend(self.undone.pop());
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub root: RegRoot,
    pub key: String,
    /// The value it was found in; nothing = the key's own name.
    pub value: Option<String>,
}

/// Whether there are keys in this key; for the arrow in the tree.
pub fn has_keys(root: RegRoot, key: &str) -> bool {
    let Ok(h) = open(root, key, KEY_READ) else { return false };
    let mut n = 0u32;
    // SAFETY: asks for one number.
    unsafe { RegQueryInfoKeyW(h.0, None, None, None, Some(&mut n), None, None, None, None, None, None, None) == ERROR_SUCCESS && n > 0 }
}

/// What the search looks for, and where.
#[derive(Clone, Debug, PartialEq)]
pub struct Want {
    pub text: String,
    pub keys: bool,
    pub values: bool,
    pub data: bool,
    /// The whole text and not a part of it.
    pub whole: bool,
}

/// Capital and small letters are the same.
fn folded(u: u16) -> u16 {
    if u < 128 {
        return (u as u8).to_ascii_lowercase() as u16;
    }
    let one = char::from_u32(u as u32).map(|c| c.to_lowercase()).and_then(|mut l| if l.len() == 1 { l.next() } else { None });
    one.and_then(|c| u16::try_from(c as u32).ok()).unwrap_or(u)
}

fn fits(text: &[u16], want: &[u16], whole: bool) -> bool {
    let same = |a: &[u16]| a.iter().zip(want).all(|(x, w)| folded(*x) == *w);
    if whole {
        return text.len() == want.len() && same(text);
    }
    text.len() >= want.len() && (0..=text.len() - want.len()).any(|i| folded(text[i]) == want[0] && same(&text[i..]))
}

/// Two places are shown as one there, so Windows gives the keys without order.
pub fn in_order<T>(keys: &mut [T], text: impl Fn(&T) -> &[u16]) {
    keys.sort_by_cached_key(|k| text(k).iter().map(|u| char::from_u32(*u as u32).map_or(*u, |c| c.to_ascii_uppercase() as u16)).collect::<Vec<u16>>());
}

struct Look<'a> {
    want: &'a Want,
    text: Vec<u16>,
    number: Option<u64>,
    tell: &'a mut dyn FnMut(Found) -> bool,
    goes_on: &'a dyn Fn(&str) -> bool,
    name: Vec<u16>,
    data: Vec<u8>,
}

impl Look<'_> {
    /// The values of a key that fit, in the order of their names. `after` = only those behind this one.
    fn values(&mut self, h: HKEY, root: RegRoot, key: &str, after: Option<&str>) -> bool {
        if !self.want.values && !self.want.data {
            return true;
        }
        let mut hits: Vec<String> = Vec::new();
        let mut i = 0;
        loop {
            let (mut n, mut kind, mut size) = (self.name.len() as u32, 0u32, self.data.len() as u32);
            // SAFETY: buffers and lengths belong together.
            let r = unsafe { RegEnumValueW(h, i, Some(PWSTR(self.name.as_mut_ptr())), &mut n, None, Some(&mut kind), Some(self.data.as_mut_ptr()), Some(&mut size)) };
            if r == ERROR_MORE_DATA && size as usize > self.data.len() {
                self.data.resize(size as usize + 1024, 0);
                continue;
            }
            if r != ERROR_SUCCESS {
                break;
            }
            i += 1;
            let mut hit = self.want.values && fits(&self.name[..n as usize], &self.text, self.want.whole);
            if !hit && self.want.data {
                let b = &self.data[..size as usize];
                hit = match (kind, b.len()) {
                    (1 | 2 | 7, _) => {
                        let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                        u.split(|c| *c == 0).any(|s| fits(s, &self.text, self.want.whole))
                    }
                    (4, 4) => self.number == Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as u64),
                    (11, 8) => self.number == b.try_into().ok().map(u64::from_le_bytes),
                    _ => false,
                };
            }
            if hit {
                hits.push(String::from_utf16_lossy(&self.name[..n as usize]));
            }
        }
        hits.sort_by_key(|n| n.to_lowercase());
        let after = after.map(str::to_lowercase);
        hits.into_iter().filter(|n| after.as_ref().is_none_or(|a| n.to_lowercase() > *a)).all(|n| (self.tell)(Found { root, key: key.to_string(), value: Some(n) }))
    }

    /// Everything below a key. `way` = the names that lead to where the search goes on, and the value there.
    fn below(&mut self, h: HKEY, root: RegRoot, key: &str, way: &[&str], after: Option<&str>) -> bool {
        if !(self.goes_on)(key) {
            return false;
        }
        if way.is_empty() && !self.values(h, root, key, after) {
            return false;
        }
        let mut keys: Vec<Vec<u16>> = Vec::new();
        loop {
            let mut n = self.name.len() as u32;
            // SAFETY: the buffer and its length belong together.
            if unsafe { RegEnumKeyExW(h, keys.len() as u32, Some(PWSTR(self.name.as_mut_ptr())), &mut n, None, None, None, None) } != ERROR_SUCCESS {
                break;
            }
            keys.push(self.name[..n as usize].to_vec());
        }
        if root == RegRoot::Hkcr {
            in_order(&mut keys, |k| k);
        }
        let from = way.first().map(|w| w.encode_utf16().map(folded).collect::<Vec<u16>>());
        // Go on behind the key where the last search ended. When it is gone: behind its place in the alphabet.
        // If a sibling key was concurrently deleted during RegEnumKeyExW, indices can shift and skip `way[0]`;
        // verify with RegOpenKeyExW so the starting branch is never missed.
        let mut at = from.as_ref().and_then(|f| keys.iter().position(|k| k.iter().map(|u| folded(*u)).eq(f.iter().copied())));
        if let (Some(w0), Some(f)) = (way.first(), &from) {
            if at.is_none() {
                let wz: Vec<u16> = w0.encode_utf16().chain([0]).collect();
                let mut probe = HKEY::default();
                // SAFETY: `wz` is NUL-terminated; handle is closed immediately on success.
                if unsafe { RegOpenKeyExW(h, pcw(&wz), None, KEY_READ, &mut probe) } == ERROR_SUCCESS {
                    let _ = unsafe { RegCloseKey(probe) };
                    let raw: Vec<u16> = w0.encode_utf16().collect();
                    let pos = keys
                        .iter()
                        .position(|k| k.iter().map(|u| folded(*u)).cmp(f.iter().copied()) == std::cmp::Ordering::Greater)
                        .unwrap_or(keys.len());
                    keys.insert(pos, raw);
                    at = Some(pos);
                }
            }
        }
        for (i, k) in keys.into_iter().enumerate() {
            let name = String::from_utf16_lossy(&k);
            let mut rest: &[&str] = &[];
            let mut value = None;
            let mut told = false;
            if let Some(f) = &from {
                let order = at.map_or_else(|| k.iter().map(|u| folded(*u)).cmp(f.iter().copied()), |at| i.cmp(&at));
                match order {
                    std::cmp::Ordering::Less => continue,
                    std::cmp::Ordering::Equal => (rest, value, told) = (&way[1..], after, true),
                    std::cmp::Ordering::Greater => {}
                }
            }
            let sub = join(key, &name);
            if !told && self.want.keys && fits(&k, &self.text, self.want.whole) && !(self.tell)(Found { root, key: sub.clone(), value: None }) {
                return false;
            }
            let z: Vec<u16> = k.iter().copied().chain([0]).collect();
            let mut c = HKEY::default();
            // SAFETY: the name ends with a zero; the handle is closed when `Key` goes.
            if unsafe { RegOpenKeyExW(h, pcw(&z), None, KEY_READ, &mut c) } == ERROR_SUCCESS {
                let c = Key(c);
                if !self.below(c.0, root, &sub, rest, value) {
                    return false;
                }
            } else if !(self.goes_on)(&sub) {
                return false;
            }
        }
        true
    }
}

/// Searches in the order of the tree, from behind `from` to the end of the registry. `tell` gets each find and says
/// whether to go on; `goes_on` hears where the search is. False = it was stopped.
pub fn look(roots: &[RegRoot], from: Option<&Found>, want: &Want, tell: &mut dyn FnMut(Found) -> bool, goes_on: &dyn Fn(&str) -> bool) -> bool {
    let text: Vec<u16> = want.text.encode_utf16().map(folded).collect();
    if text.is_empty() {
        return true;
    }
    let t = want.text.trim();
    let number = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => u64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    };
    let mut l = Look { want, text, number, tell, goes_on, name: vec![0; 16_384], data: vec![0; 65_536] };
    let start = from.and_then(|f| roots.iter().position(|r| *r == f.root)).unwrap_or(0);
    for (i, root) in roots.iter().enumerate().skip(start) {
        let f = from.filter(|_| i == start);
        let way: Vec<&str> = f.map(|f| f.key.split('\\').filter(|p| !p.is_empty()).collect()).unwrap_or_default();
        if !l.below(root.hkey(), *root, "", &way, f.and_then(|f| f.value.as_deref())) {
            return false;
        }
    }
    true
}
