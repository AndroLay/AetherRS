//! What changed in the registry between two moments, for example while a program was installed. The first look goes into
//! a file, so it outlives a restart; the second look runs along that file and notes only what is different. Neither is
//! ever in memory as a whole.
//!
//! Every key carries the time of its last change, so the second look reads values only where something happened.

use super::data::RegRoot;
use std::cmp::Ordering::{Equal, Greater, Less};
use std::fs::File;
use std::io::{BufReader, BufWriter, Error, ErrorKind, Read, Result, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use windows::core::PWSTR;
use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, FILETIME};
use windows::Win32::System::Registry::*;

use crate::wide::{pcw, to_wide_z};

/// Where programs leave their settings, services, file types, and variables.
pub const PLACES: [(RegRoot, &str); 5] = [
    (RegRoot::Hkcu, "Software"),
    (RegRoot::Hkcu, "Environment"),
    (RegRoot::Hklm, "SOFTWARE"),
    (RegRoot::Hklm, r"SYSTEM\CurrentControlSet\Services"),
    (RegRoot::Hklm, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment"),
];

/// Windows' own notebooks. They change all the time and would bury what a program did.
const NOISE: &[(RegRoot, &str)] = &[
    (RegRoot::Hkcu, r"software\classes\local settings"),
    (RegRoot::Hkcu, r"software\microsoft\input"),
    (RegRoot::Hkcu, r"software\microsoft\inputpersonalization"),
    (RegRoot::Hkcu, r"software\microsoft\windows\currentversion\capabilityaccessmanager"),
    (RegRoot::Hkcu, r"software\microsoft\windows\currentversion\cloudstore"),
    (RegRoot::Hkcu, r"software\microsoft\windows\currentversion\contentdeliverymanager"),
    (RegRoot::Hkcu, r"software\microsoft\windows\currentversion\diagnostics"),
    (RegRoot::Hkcu, r"software\microsoft\windows\currentversion\explorer\comdlg32"),
    (RegRoot::Hkcu, r"software\microsoft\windows\currentversion\explorer\featureusage"),
    (RegRoot::Hkcu, r"software\microsoft\windows\currentversion\explorer\recentdocs"),
    (RegRoot::Hkcu, r"software\microsoft\windows\currentversion\explorer\sessioninfo"),
    (RegRoot::Hkcu, r"software\microsoft\windows\currentversion\explorer\userassist"),
    (RegRoot::Hkcu, r"software\microsoft\windows\currentversion\notifications"),
    (RegRoot::Hkcu, r"software\microsoft\windows\currentversion\pushnotifications"),
    (RegRoot::Hkcu, r"software\microsoft\windows\currentversion\search"),
    (RegRoot::Hklm, r"software\classes\local settings"),
    (RegRoot::Hklm, r"software\microsoft\dusmsvc"),
    (RegRoot::Hklm, r"software\microsoft\provisioning"),
    (RegRoot::Hklm, r"software\microsoft\sqmclient"),
    (RegRoot::Hklm, r"software\microsoft\tracing"),
    (RegRoot::Hklm, r"software\microsoft\windows defender"),
    (RegRoot::Hklm, r"software\microsoft\windows nt\currentversion\notifications"),
    (RegRoot::Hklm, r"software\microsoft\windows nt\currentversion\perflib"),
    (RegRoot::Hklm, r"software\microsoft\windows search"),
    (RegRoot::Hklm, r"software\microsoft\windows\currentversion\appmodel"),
    (RegRoot::Hklm, r"software\microsoft\windows\currentversion\appx"),
    (RegRoot::Hklm, r"software\microsoft\windows\currentversion\capabilityaccessmanager"),
    (RegRoot::Hklm, r"software\microsoft\windows\currentversion\component based servicing"),
    (RegRoot::Hklm, r"software\microsoft\windows\currentversion\diagnostics"),
    (RegRoot::Hklm, r"software\microsoft\windows\currentversion\installer\userdata"),
    (RegRoot::Hklm, r"software\microsoft\windows\currentversion\sidebyside"),
    (RegRoot::Hklm, r"software\microsoft\windows\currentversion\windowsupdate"),
    (RegRoot::Hklm, r"software\microsoft\windowsselfhost"),
    // The same keys as in Classes, seen a second time.
    (RegRoot::Hklm, r"software\wow6432node\classes"),
    (RegRoot::Hklm, r"system\currentcontrolset\services\bam"),
    (RegRoot::Hklm, r"system\currentcontrolset\services\w32time"),
];

/// So much of a value is kept; of longer ones a sum tells whether they changed.
const KEPT: usize = 256;
/// More changes than anybody reads.
const MOST: usize = 5000;
const DEEPEST: usize = 128;
const HEAD: &[u8; 8] = b"AERBEF01";

/// Keys read so far, for the text meanwhile.
pub static KEYS: AtomicU64 = AtomicU64::new(0);

/// A value: its kind, how long it is, a sum over all of it, and its beginning.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Value {
    pub kind: u32,
    pub len: u32,
    sum: u64,
    pub bytes: Vec<u8>,
}

impl Value {
    fn new(kind: u32, b: &[u8]) -> Self {
        let sum = b.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, x| (h ^ u64::from(*x)).wrapping_mul(0x0100_0000_01b3));
        Self { kind, len: b.len() as u32, sum, bytes: b[..b.len().min(KEPT)].to_vec() }
    }
    /// For reading; a longer value ends with "…".
    pub fn says(&self) -> String {
        let s = super::page_registry::readable(&(self.kind, self.bytes.clone()));
        if self.len as usize > self.bytes.len() { format!("{s}\u{2026}") } else { s }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// A whole key with so many keys in it.
    NewKey(u64),
    GoneKey(u64),
    New(Value),
    Gone(Value),
    Changed(Value, Value),
}

/// What a change is about, the most telling first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum About {
    Start,
    Service,
    Program,
    Variable,
    FileType,
    Setting,
}

impl About {
    pub fn label(self) -> &'static str {
        match self {
            Self::Start => "Starts with Windows",
            Self::Service => "Service",
            Self::Program => "Installed program",
            Self::Variable => "Variable",
            Self::FileType => "File type",
            Self::Setting => "Setting",
        }
    }
    pub fn of(key: &str) -> Self {
        let k = format!("{}\\", key.to_lowercase());
        let has = |p: &str| k.contains(p);
        if has(r"\currentversion\run\") || has(r"\currentversion\runonce\") || has(r"\explorer\startupapproved\") {
            Self::Start
        } else if k.starts_with(r"system\currentcontrolset\services\") {
            Self::Service
        } else if has(r"\currentversion\uninstall\") {
            Self::Program
        } else if k.starts_with(r"environment\") || k.ends_with(r"\session manager\environment\") {
            Self::Variable
        } else if has(r"\classes\") || has(r"\explorer\fileexts\") {
            Self::FileType
        } else {
            Self::Setting
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub about: About,
    pub root: RegRoot,
    pub key: String,
    /// The value it is about; nothing = the key itself.
    pub value: Option<String>,
    pub what: What,
}

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: opened for us, closed once.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn open(at: HKEY, name: &str) -> Option<Key> {
    let n = to_wide_z(name);
    let mut h = HKEY::default();
    // SAFETY: the text lives for the call; the handle is closed when `Key` goes.
    (unsafe { RegOpenKeyExW(at, pcw(&n), None, KEY_READ, &mut h) } == ERROR_SUCCESS).then_some(Key(h))
}

/// When the key was changed last.
fn time(k: &Key) -> u64 {
    let mut t = FILETIME::default();
    // SAFETY: `t` lives for the call.
    let _ = unsafe { RegQueryInfoKeyW(k.0, None, None, None, None, None, None, None, None, None, None, Some(&mut t)) };
    u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)
}

/// Room for names and contents, used again and again.
struct Buf {
    name: Vec<u16>,
    data: Vec<u8>,
}

impl Buf {
    fn new() -> Self {
        Self { name: vec![0; 16_384], data: vec![0; 64 << 10] }
    }

    /// The keys in a key, in an order that both looks share. None = it can't be read as a whole.
    fn keys(&mut self, k: &Key, root: RegRoot, low: &str) -> Option<Vec<(String, String)>> {
        let mut out = Vec::new();
        for i in 0.. {
            let mut n = self.name.len() as u32;
            // SAFETY: the buffer and its length belong together.
            match unsafe { RegEnumKeyExW(k.0, i, Some(PWSTR(self.name.as_mut_ptr())), &mut n, None, None, None, None) } {
                ERROR_SUCCESS => {}
                ERROR_NO_MORE_ITEMS => break,
                _ => return None,
            }
            let name = String::from_utf16_lossy(&self.name[..n as usize]);
            let l = name.to_lowercase();
            let whole = format!("{low}\\{l}");
            if !NOISE.iter().any(|x| x.0 == root && x.1 == whole) {
                out.push((l, name));
            }
        }
        out.sort();
        Some(out)
    }

    fn values(&mut self, k: &Key) -> Option<Vec<(String, Value)>> {
        let mut out = Vec::new();
        let mut i = 0;
        loop {
            let (mut n, mut len, mut kind) = (self.name.len() as u32, self.data.len() as u32, 0u32);
            // SAFETY: both buffers and their lengths belong together.
            match unsafe { RegEnumValueW(k.0, i, Some(PWSTR(self.name.as_mut_ptr())), &mut n, None, Some(&mut kind), Some(self.data.as_mut_ptr()), Some(&mut len)) } {
                ERROR_SUCCESS => {}
                ERROR_NO_MORE_ITEMS => break,
                ERROR_MORE_DATA if (len as usize) > self.data.len() && len < 64 << 20 => {
                    self.data.resize(len as usize + 1024, 0);
                    continue;
                }
                _ => return None,
            }
            out.push((String::from_utf16_lossy(&self.name[..n as usize]), Value::new(kind, &self.data[..len as usize])));
            i += 1;
        }
        self.data.truncate(64 << 10);
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Some(out)
    }
}

fn stopped() -> Error {
    Error::new(ErrorKind::Interrupted, "stopped")
}

fn put_text(w: &mut impl Write, s: &str) -> Result<()> {
    w.write_all(&(s.len() as u32).to_le_bytes())?;
    w.write_all(s.as_bytes())
}

/// A key as it is in the file: 1, name, time, whether it could be read, values, its keys, 0.
fn write(w: &mut impl Write, buf: &mut Buf, k: &Key, root: RegRoot, name: &str, low: &str, deep: usize, goes_on: &dyn Fn() -> bool) -> Result<()> {
    if !goes_on() {
        return Err(stopped());
    }
    KEYS.fetch_add(1, Ordering::Relaxed);
    let read = if deep < DEEPEST { buf.values(k).zip(buf.keys(k, root, low)) } else { None };
    w.write_all(&[1])?;
    put_text(w, name)?;
    w.write_all(&time(k).to_le_bytes())?;
    w.write_all(&[u8::from(read.is_some())])?;
    let (values, keys) = read.unwrap_or_default();
    w.write_all(&(values.len() as u32).to_le_bytes())?;
    for (n, v) in &values {
        put_text(w, n)?;
        w.write_all(&v.kind.to_le_bytes())?;
        w.write_all(&v.len.to_le_bytes())?;
        w.write_all(&v.sum.to_le_bytes())?;
        w.write_all(&v.bytes)?;
    }
    for (l, n) in keys {
        match open(k.0, &n) {
            Some(sub) => write(w, buf, &sub, root, &n, &format!("{low}\\{l}"), deep + 1, goes_on)?,
            None => {
                // It is there, but closed to us.
                w.write_all(&[1])?;
                put_text(w, &n)?;
                w.write_all(&[0; 8 + 1 + 4 + 1])?;
            }
        }
    }
    w.write_all(&[0])
}

/// The first look. An earlier one is only replaced when this one is complete.
pub fn remember(places: &[(RegRoot, &str)], file: &Path, goes_on: &dyn Fn() -> bool) -> Result<()> {
    KEYS.store(0, Ordering::Relaxed);
    let part = file.with_extension("part");
    let r = (|| {
        let mut w = BufWriter::with_capacity(1 << 20, File::create(&part)?);
        w.write_all(HEAD)?;
        w.write_all(&std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs()).to_le_bytes())?;
        let mut buf = Buf::new();
        for (root, place) in places {
            let Some(k) = open(root.hkey(), place) else { continue };
            put_text(&mut w, root.label())?;
            write(&mut w, &mut buf, &k, *root, place, &place.to_lowercase(), 0, goes_on)?;
        }
        put_text(&mut w, "")?;
        w.flush()
    })();
    let r = r.and_then(|()| std::fs::rename(&part, file));
    if r.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    r
}

/// When the first look was, in seconds since 1970. None = there is none.
pub fn remembered(file: &Path) -> Option<u64> {
    let mut b = [0u8; 16];
    File::open(file).ok()?.read_exact(&mut b).ok()?;
    (b[..8] == *HEAD).then(|| u64::from_le_bytes(b[8..].try_into().unwrap_or_default()))
}

pub fn file() -> PathBuf {
    crate::log::exe_dir().join("registry-before.dat")
}

/// A key of the first look, without the keys in it.
struct Old {
    name: String,
    low: String,
    time: u64,
    read: bool,
    values: Vec<(String, Value)>,
}

struct Second<'a, R> {
    r: R,
    buf: Buf,
    root: RegRoot,
    out: Vec<Change>,
    goes_on: &'a dyn Fn() -> bool,
}

impl<R: Read> Second<'_, R> {
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut b = [0; N];
        self.r.read_exact(&mut b)?;
        Ok(b)
    }
    fn number(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes()?))
    }
    fn text(&mut self) -> Result<String> {
        let n = self.number()? as usize;
        if n > 1 << 20 {
            return Err(ErrorKind::InvalidData.into());
        }
        let mut b = vec![0; n];
        self.r.read_exact(&mut b)?;
        String::from_utf8(b).map_err(|_| ErrorKind::InvalidData.into())
    }
    /// The next key at this level; None = there are no more.
    fn next(&mut self) -> Result<Option<Old>> {
        if self.bytes::<1>()? == [0] {
            return Ok(None);
        }
        let name = self.text()?;
        let time = u64::from_le_bytes(self.bytes()?);
        let read = self.bytes::<1>()? == [1];
        let mut values = Vec::new();
        for _ in 0..self.number()? {
            let n = self.text()?;
            let (kind, len) = (self.number()?, self.number()?);
            let sum = u64::from_le_bytes(self.bytes()?);
            let mut bytes = vec![0; (len as usize).min(KEPT)];
            self.r.read_exact(&mut bytes)?;
            values.push((n, Value { kind, len, sum, bytes }));
        }
        Ok(Some(Old { low: name.to_lowercase(), name, time, read, values }))
    }
    /// Skip the keys in the key that was just read; says how many.
    fn pass(&mut self) -> Result<u64> {
        let mut n = 0;
        while self.next()?.is_some() {
            n += 1 + self.pass()?;
        }
        Ok(n)
    }
    fn note(&mut self, key: &str, value: Option<String>, what: What) {
        self.out.push(Change { about: About::of(key), root: self.root, key: key.to_string(), value, what });
    }

    /// How many keys are in a new one?
    fn count(&mut self, k: &Key, low: &str, deep: usize) -> u64 {
        let all = self.buf.keys(k, self.root, low).unwrap_or_default();
        KEYS.fetch_add(1, Ordering::Relaxed);
        let mut n = all.len() as u64;
        if deep < DEEPEST && (self.goes_on)() {
            for (l, name) in all {
                n += open(k.0, &name).map_or(0, |s| self.count(&s, &format!("{low}\\{l}"), deep + 1));
            }
        }
        n
    }

    fn compare_values(&mut self, path: &str, old: Vec<(String, Value)>, now: Vec<(String, Value)>) {
        let (mut a, mut b) = (old.into_iter().peekable(), now.into_iter().peekable());
        loop {
            let side = match (a.peek(), b.peek()) {
                (None, None) => return,
                (Some(_), None) => Less,
                (None, Some(_)) => Greater,
                (Some(x), Some(y)) => x.0.cmp(&y.0),
            };
            let was = if side == Greater { None } else { a.next() };
            let is = if side == Less { None } else { b.next() };
            match (was, is) {
                (Some(x), Some(y)) if x.1 != y.1 => self.note(path, Some(y.0), What::Changed(x.1, y.1)),
                (Some(x), None) => self.note(path, Some(x.0), What::Gone(x.1)),
                (None, Some(y)) => self.note(path, Some(y.0), What::New(y.1)),
                _ => {}
            }
        }
    }

    /// One key that is there both times: its values, then its keys. `now` = None: closed to us, nothing can be said.
    fn key(&mut self, old: Old, now: Option<&Key>, path: &str, deep: usize) -> Result<()> {
        if !(self.goes_on)() {
            return Err(stopped());
        }
        KEYS.fetch_add(1, Ordering::Relaxed);
        let low = path.to_lowercase();
        let keys = now.filter(|_| old.read && deep < DEEPEST).and_then(|k| Some((k, self.buf.keys(k, self.root, &low)?)));
        let Some((k, keys)) = keys else {
            self.pass()?;
            return Ok(());
        };
        if time(k) != old.time {
            if let Some(v) = self.buf.values(k) {
                self.compare_values(path, old.values, v);
            }
        }
        let mut keys = keys.into_iter().peekable();
        let mut was = self.next()?;
        loop {
            let side = match (&was, keys.peek()) {
                (None, None) => return Ok(()),
                (Some(_), None) => Less,
                (None, Some(_)) => Greater,
                (Some(o), Some(n)) => o.low.cmp(&n.0),
            };
            match side {
                Less => {
                    if let Some(o) = was.take() {
                        let n = self.pass()?;
                        self.note(&format!("{path}\\{}", o.name), None, What::GoneKey(n));
                    }
                    was = self.next()?;
                }
                Greater => {
                    if let Some((l, name)) = keys.next() {
                        let n = open(k.0, &name).map_or(0, |s| self.count(&s, &format!("{low}\\{l}"), deep + 1));
                        self.note(&format!("{path}\\{name}"), None, What::NewKey(n));
                    }
                }
                Equal => {
                    if let (Some(o), Some((_, name))) = (was.take(), keys.next()) {
                        let sub = open(k.0, &name);
                        self.key(o, sub.as_ref(), &format!("{path}\\{name}"), deep + 1)?;
                    }
                    was = self.next()?;
                }
            }
        }
    }
}

/// The second look: everything that is different from the first one, the most telling first. `true` = there was more.
pub fn compare(file: &Path, goes_on: &dyn Fn() -> bool) -> Result<(Vec<Change>, bool)> {
    KEYS.store(0, Ordering::Relaxed);
    let r = BufReader::with_capacity(1 << 20, File::open(file)?);
    let mut s = Second { r, buf: Buf::new(), root: RegRoot::Hkcu, out: Vec::new(), goes_on };
    if s.bytes::<16>()?[..8] != *HEAD {
        return Err(ErrorKind::InvalidData.into());
    }
    loop {
        let root = s.text()?;
        if root.is_empty() {
            break;
        }
        s.root = [RegRoot::Hkcu, RegRoot::Hklm].into_iter().find(|r| r.label() == root).ok_or(ErrorKind::InvalidData)?;
        let old = s.next()?.ok_or(ErrorKind::InvalidData)?;
        let place = old.name.clone();
        let now = open(s.root.hkey(), &place);
        s.key(old, now.as_ref(), &place, 0)?;
    }
    let mut out = s.out;
    out.sort_by(|a, b| a.about.cmp(&b.about).then_with(|| a.root.label().cmp(b.root.label())).then_with(|| a.key.cmp(&b.key)).then_with(|| a.value.cmp(&b.value)));
    let more = out.len() > MOST;
    out.truncate(MOST);
    Ok((out, more))
}

/// The list as text, for keeping.
pub fn as_text(all: &[Change]) -> String {
    let mut t = String::from("\u{feff}");
    let line = |v: &Value| v.says().replace('\n', "  ");
    for c in all {
        let (sign, more) = match &c.what {
            What::NewKey(n) => ("+", format!("[{n}]")),
            What::GoneKey(n) => ("-", format!("[{n}]")),
            What::New(v) => ("+", line(v)),
            What::Gone(v) => ("-", line(v)),
            What::Changed(a, b) => ("*", format!("{} -> {}", line(a), line(b))),
        };
        let value = c.value.as_deref().map_or(String::new(), |v| format!(" : {}", if v.is_empty() { "(Default)" } else { v }));
        t += &format!("{sign} {}\\{}{value} = {more}\r\n", c.root.label(), c.key);
    }
    t
}
