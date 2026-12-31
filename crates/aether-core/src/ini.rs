//! Lightweight `settings.ini` reader/writer and install-directory resolver.
//! Breaks the inverted dependency between foundational modules (`app_frame`, `apps`) and `aether_settings::model`.
//! Uses a process-local `(mtime, size)` cache for fast reads and atomic NTFS replacement (`MoveFileExW`) for writes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

struct CachedIni {
    mtime: Option<SystemTime>,
    len: u64,
    text: String,
}

static INI_CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedIni>>> = OnceLock::new();

fn ini_cache() -> &'static Mutex<HashMap<PathBuf, CachedIni>> {
    INI_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// A file that can't be read right now still has the settings of a moment ago; only a missing one has none.
fn last_known(path: &Path, why: &std::io::Error) -> Option<String> {
    if why.kind() == std::io::ErrorKind::NotFound {
        return None;
    }
    ini_cache().lock().ok()?.get(path).map(|hit| hit.text.clone())
}

/// Waits a little for a program that holds the file or is just replacing it.
fn read_patiently(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut left = 10;
    loop {
        match std::fs::read(path) {
            Err(e) if left > 0 && e.kind() != std::io::ErrorKind::NotFound => {
                left -= 1;
                std::thread::sleep(Duration::from_millis(10));
            }
            done => return done,
        }
    }
}

fn read_cached_text(path: &Path) -> Option<String> {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) => return last_known(path, &e),
    };
    let mtime = meta.modified().ok();
    let len = meta.len();
    if let Ok(guard) = ini_cache().lock() {
        if let Some(hit) = guard.get(path) {
            if hit.mtime == mtime && hit.len == len {
                return Some(hit.text.clone());
            }
        }
    }
    let text = match read_patiently(path) {
        Ok(b) => decode(&b),
        Err(e) => return last_known(path, &e),
    };
    if let Ok(mut guard) = ini_cache().lock() {
        if guard.len() > 16 {
            guard.clear();
        }
        guard.insert(path.to_path_buf(), CachedIni { mtime, len, text: text.clone() });
    }
    Some(text)
}

/// One line of the file as text. Windows' own profile functions write in the system's ANSI code page, so a line that
/// isn't UTF-8 is read that way.
fn decode_line(line: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(line) {
        return s.to_string();
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn MultiByteToWideChar(page: u32, flags: u32, src: *const u8, n: i32, dst: *mut u16, cap: i32) -> i32;
    }
    const CP_ACP: u32 = 0;
    // One byte never becomes more than one UTF-16 unit in an ANSI code page.
    let mut buf = vec![0u16; line.len()];
    let Ok(n) = i32::try_from(line.len()) else { return String::from_utf8_lossy(line).into_owned() };
    // SAFETY: both buffers are alive for the call and `n` is the length of each.
    let got = unsafe { MultiByteToWideChar(CP_ACP, 0, line.as_ptr(), n, buf.as_mut_ptr(), n) };
    if got <= 0 {
        return String::from_utf8_lossy(line).into_owned();
    }
    String::from_utf16_lossy(&buf[..got as usize])
}

/// The text of a file that was saved as "Unicode" (UTF-16 with its mark), as an editor may do.
fn from_utf16_file(bytes: &[u8]) -> Option<String> {
    let unit: fn([u8; 2]) -> u16 = match bytes {
        [0xFF, 0xFE, ..] => u16::from_le_bytes,
        [0xFE, 0xFF, ..] => u16::from_be_bytes,
        _ => return None,
    };
    let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|c| unit([c[0], c[1]])).collect();
    Some(String::from_utf16_lossy(&units))
}

/// The whole file as text, whichever program wrote it.
fn decode(bytes: &[u8]) -> String {
    if let Some(s) = from_utf16_file(bytes) {
        return s;
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    bytes.split(|&b| b == b'\n').map(decode_line).collect::<Vec<_>>().join("\n")
}

/// Held while one program changes the file, so that two of them can't undo each other's change. The file is in the
/// temporary folder: the folder of settings.ini is watched, and an elevated program can open it as well.
struct WriteLock {
    #[allow(dead_code)]
    file: Option<std::fs::File>,
    id: u64,
}

/// The files that threads of this program are changing. They wait here for each other, in turn; the lock file is for
/// other programs.
static CHANGING: Mutex<Vec<u64>> = Mutex::new(Vec::new());
static CHANGED: Condvar = Condvar::new();

impl WriteLock {
    /// Longer than a busy disk needs. A program that hangs must not stop the others from saving for good.
    const PATIENCE: Duration = Duration::from_secs(4);

    fn take(path: &Path) -> Self {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
        let name = path.to_string_lossy().to_lowercase();
        let id = name.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
        let until = Instant::now() + Self::PATIENCE;
        let changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
        let (mut changing, _) =
            CHANGED.wait_timeout_while(changing, Self::PATIENCE, |c| c.contains(&id)).unwrap_or_else(|e| e.into_inner());
        changing.push(id);
        drop(changing);
        let lock = std::env::temp_dir().join(format!("aetherrs-{id:016x}.lock"));
        let file = loop {
            let got = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .share_mode(0)
                .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
                .open(&lock);
            match got {
                Ok(f) => break Some(f),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break None,
                Err(_) if Instant::now() >= until => {
                    crate::log::log(&format!("changed without waiting any longer: {}", path.display()));
                    break None;
                }
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        };
        Self { file, id }
    }
}

impl Drop for WriteLock {
    fn drop(&mut self) {
        self.file = None; // before the next thread looks for it
        let mut changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = changing.iter().position(|c| *c == self.id) {
            changing.swap_remove(i);
        }
        CHANGED.notify_all();
    }
}

/// The file before a change. Only a missing file counts as empty: treating any other failure as empty would write the
/// file back with a single setting in it.
fn read_for_update(path: &Path) -> std::io::Result<Vec<u8>> {
    match read_patiently(path) {
        Ok(b) => Ok(from_utf16_file(&b).map_or(b, String::into_bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

/// The text of a small file, whichever program wrote it. None = there is no such file; an error = it is there but can't
/// be read now, so nothing may be written over it.
pub fn read_text(path: &Path) -> std::io::Result<Option<String>> {
    match read_patiently(path) {
        Ok(b) => Ok(Some(decode(&b).trim_start_matches('\u{FEFF}').to_string())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Write a small file whole: another program sees the old or the new one, never a part.
pub fn write_text(path: &Path, text: &str) -> std::io::Result<()> {
    crate::save::write(path, text.as_bytes())
}

/// Change a small text file. `f` gets what is in it (empty when it isn't there yet) and gives the new text, or None to
/// leave it alone. A file that can't be read is not touched.
pub fn change_text(path: &Path, f: impl FnOnce(&str) -> Option<String>) -> std::io::Result<()> {
    let _lock = WriteLock::take(path);
    match f(&read_text(path)?.unwrap_or_default()) {
        Some(new) => write_text(path, &new),
        None => Ok(()),
    }
}

/// Locate the AetherRS installation directory (contains `settings.ini` or `aethershell.exe`,
/// falling back to `%LOCALAPPDATA%\AetherRS` or the current executable's directory).
pub fn install_dir() -> PathBuf {
    let own = crate::log::exe_dir();
    if own.join("settings.ini").is_file() || own.join("aethershell.exe").is_file() {
        return own;
    }
    if let Some(la) = std::env::var_os("LOCALAPPDATA") {
        let cand = PathBuf::from(la).join("AetherRS");
        if cand.join("settings.ini").is_file() || cand.join("aethershell.exe").is_file() {
            return cand;
        }
    }
    own
}

/// Current `settings.ini` schema version (`1` = 0.7.x legacy/absent, `2` = 0.8.0+).
pub const CONFIG_SCHEMA_VERSION: u32 = 2;

/// Thin INI reader/writer backed by a local `settings.ini` file (zero Win32 PrivateProfile limits).
#[derive(Clone, Debug)]
pub struct IniStore {
    pub path: PathBuf,
}

impl IniStore {
    pub fn new() -> Self {
        Self { path: install_dir().join("settings.ini") }
    }

    pub fn from_path(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Return the persisted schema version (`1` when upgrading from 0.7.x where `[meta]` did not exist).
    pub fn schema_version(&self) -> u32 {
        self.get("meta", "schema_version")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(1)
    }

    /// Read a key with a guaranteed fallback default for backward-compatible upgrades.
    pub fn get_or(&self, section: &str, key: &str, default: &str) -> String {
        self.get(section, key)
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| default.to_string())
    }

    /// Read a boolean (`1`/`true`/`yes`/`on`) with a safe fallback default.
    pub fn get_bool(&self, section: &str, key: &str, default: bool) -> bool {
        match self.get(section, key).as_deref().map(str::trim) {
            Some("1" | "true" | "TRUE" | "yes" | "on") => true,
            Some("0" | "false" | "FALSE" | "no" | "off") => false,
            _ => default,
        }
    }

    /// Perform a lossless `0.7.1 -> 0.8.0` schema upgrade in-place without overwriting any user key.
    /// Returns `Ok(true)` if the file was migrated, `Ok(false)` if already current or absent.
    pub fn ensure_compatible_migration(&self) -> std::io::Result<bool> {
        if !self.path.is_file() {
            return Ok(false);
        }
        let cur = self.schema_version();
        if cur >= CONFIG_SCHEMA_VERSION {
            return Ok(false);
        }
        self.set("meta", "schema_version", &CONFIG_SCHEMA_VERSION.to_string())?;
        Ok(true)
    }

    /// Read a key from `[section]` (case-insensitive section & key match), using the `(mtime, size)` cache.
    pub fn get(&self, section: &str, key: &str) -> Option<String> {
        let raw_text = read_cached_text(&self.path)?;
        let text = raw_text.trim_start_matches('\u{FEFF}');
        let mut in_sec = false;
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                in_sec = line[1..line.len() - 1].trim().eq_ignore_ascii_case(section);
                continue;
            }
            if in_sec {
                if let Some((k, v)) = line.split_once('=') {
                    if k.trim().eq_ignore_ascii_case(key) {
                        return Some(v.trim().to_string());
                    }
                }
            }
        }
        None
    }

    /// Like `get`, with the rules of Windows' profile functions: one pair of quotes around the value is dropped.
    pub fn profile_string(&self, section: &str, key: &str) -> Option<String> {
        let v = self.get(section, key)?;
        let inner = ['"', '\''].iter().find_map(|&q| v.strip_prefix(q)?.strip_suffix(q));
        Some(inner.map_or_else(|| v.clone(), str::to_string))
    }

    /// The number a value starts with: 0 for other text, `default` for a missing or empty value.
    pub fn profile_int(&self, section: &str, key: &str, default: i32) -> i32 {
        let Some(v) = self.profile_string(section, key).filter(|v| !v.trim().is_empty()) else { return default };
        let v = v.trim();
        let (minus, digits) = match v.strip_prefix('-') {
            Some(d) => (true, d),
            None => (false, v.strip_prefix('+').unwrap_or(v)),
        };
        let n = digits
            .bytes()
            .take_while(u8::is_ascii_digit)
            .fold(0i32, |n, b| n.wrapping_mul(10).wrapping_add(i32::from(b - b'0')));
        if minus { n.wrapping_neg() } else { n }
    }

    /// Every `key=value` of `[section]`, in the order of the file.
    pub fn entries(&self, section: &str) -> Vec<(String, String)> {
        let Some(text) = read_cached_text(&self.path) else { return Vec::new() };
        let mut in_sec = false;
        let mut out = Vec::new();
        for raw in text.trim_start_matches('\u{FEFF}').lines() {
            let line = raw.trim();
            if line.starts_with('[') && line.ends_with(']') {
                in_sec = line[1..line.len() - 1].trim().eq_ignore_ascii_case(section);
            } else if in_sec && !line.starts_with([';', '#']) {
                if let Some((k, v)) = line.split_once('=') {
                    out.push((k.trim().to_string(), v.trim().to_string()));
                }
            }
        }
        out
    }

    /// Write or update `key=val` inside `[section]`. Every other line keeps its bytes exactly as they were.
    pub fn set(&self, section: &str, key: &str, val: &str) -> std::io::Result<()> {
        self.change(section, key, Some(val))
    }

    /// Delete `key` from `[section]`; a key that isn't there is fine.
    pub fn delete(&self, section: &str, key: &str) -> std::io::Result<()> {
        self.change(section, key, None)
    }

    fn change(&self, section: &str, key: &str, val: Option<&str>) -> std::io::Result<()> {
        // Many callers can do nothing about a failure, so it is written down here.
        self.change_line(section, key, val)
            .inspect_err(|e| crate::log::log(&format!("not saved: [{section}] {key} in {}: {e}", self.path.display())))
    }

    fn change_line(&self, section: &str, key: &str, val: Option<&str>) -> std::io::Result<()> {
        let _lock = WriteLock::take(&self.path);
        let existing = read_for_update(&self.path)?;
        let mut lines: Vec<Vec<u8>> =
            existing.split(|&b| b == b'\n').map(|l| l.strip_suffix(b"\r").unwrap_or(l).to_vec()).collect();
        if lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop(); // what follows the last line break
        }

        // The same places as `get` looks at: a section may be there twice, and the first line may begin with a BOM.
        let mut in_sec = false;
        let mut sec_end: Option<usize> = None; // where a new key goes: the end of the first such section
        let mut found: Vec<usize> = Vec::new();
        for (i, raw) in lines.iter().enumerate() {
            let line = decode_line(raw);
            let t = line.trim_start_matches('\u{FEFF}').trim();
            if t.starts_with('[') && t.ends_with(']') {
                in_sec = t[1..t.len() - 1].trim().eq_ignore_ascii_case(section);
                if in_sec && sec_end.is_none() {
                    let len = lines[i + 1..].iter().take_while(|l| !l.trim_ascii_start().starts_with(b"[")).count();
                    sec_end = Some(i + 1 + len);
                }
            } else if in_sec && t.split_once('=').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key)) {
                found.push(i);
            }
        }

        let value = |i: &usize| decode_line(&lines[*i]).split_once('=').map(|(_, v)| v.trim().to_string());
        let before = found.first().and_then(value);
        match val {
            Some(val) => {
                // A line break in a value would become a line of its own.
                let new = format!("{key}={}", val.replace(['\r', '\n'], " ")).into_bytes();
                match (found.first(), sec_end) {
                    (Some(&i), _) if lines[i] == new => return Ok(()),
                    (Some(&i), _) => lines[i] = new,
                    (None, Some(end)) => lines.insert(end, new),
                    (None, None) => {
                        if lines.last().is_some_and(|l| !l.is_empty()) {
                            lines.push(Vec::new());
                        }
                        lines.push(format!("[{section}]").into_bytes());
                        lines.push(new);
                    }
                }
            }
            None if found.is_empty() => return Ok(()),
            None => {
                for i in found.into_iter().rev() {
                    lines.remove(i);
                }
            }
        }

        let mut body = lines.join(&b"\r\n"[..]);
        body.extend_from_slice(b"\r\n");
        crate::save::write(&self.path, &body)?;
        crate::ini_history::record(&self.path, section, key, before.as_deref(), val.map(str::trim));
        if let Ok(mut guard) = ini_cache().lock() {
            if let Ok(meta) = std::fs::metadata(&self.path) {
                guard.insert(
                    self.path.clone(),
                    CachedIni { mtime: meta.modified().ok(), len: meta.len(), text: decode(&body) },
                );
            } else {
                guard.remove(&self.path);
            }
        }
        Ok(())
    }
}

impl Default for IniStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::IniStore;

    #[test]
    fn text_files_survive_other_editors_and_locks() {
        use std::os::windows::fs::OpenOptionsExt;
        let p = std::env::temp_dir().join(format!("aether_core_text_{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&p);
        assert_eq!(super::read_text(&p).unwrap(), None);
        // "Unicode" as older editors save it.
        let utf16: Vec<u8> = [0xFEFFu16].into_iter().chain("caf\u{e9}\r\n".encode_utf16()).flat_map(u16::to_le_bytes).collect();
        std::fs::write(&p, utf16).unwrap();
        super::change_text(&p, |t| Some(format!("{t}second\r\n"))).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "caf\u{e9}\r\nsecond\r\n");
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&p).unwrap();
        assert!(super::change_text(&p, |_| Some("lost".into())).is_err());
        drop(held);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "caf\u{e9}\r\nsecond\r\n");
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn ini_store_reads_and_updates_in_place() {
        let p = std::env::temp_dir().join(format!("aether_core_ini_{}.ini", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let st = IniStore::from_path(&p);
        st.set("shell", "theme", "dark").unwrap();
        st.set("shell", "glass", "1").unwrap();
        assert_eq!(st.get("shell", "theme").as_deref(), Some("dark"));
        st.set("shell", "theme", "light").unwrap();
        assert_eq!(st.get("shell", "theme").as_deref(), Some("light"));
        assert_eq!(st.get("shell", "glass").as_deref(), Some("1"));
        let _ = std::fs::remove_file(&p);
    }

    fn store(name: &str, bytes: &[u8]) -> IniStore {
        let p = std::env::temp_dir().join(format!("aether_ini_{name}_{}.ini", std::process::id()));
        std::fs::write(&p, bytes).unwrap();
        IniStore::from_path(p)
    }

    #[test]
    fn a_change_leaves_every_other_line_as_it_was() {
        let before = b"\xEF\xBB\xBF; mine\r\n[Shell]\r\n Theme = dark\r\nname=caf\xE9\r\n\r\n[other]\r\ntheme=x\r\n[shell]\r\ntheme=old\r\nlast=1";
        let st = store("lines", before);
        assert_eq!(st.get("shell", "theme").as_deref(), Some("dark"));
        st.set("shell", "theme", "li\r\nght").unwrap();
        st.set("shell", "new", "2").unwrap();
        let want = b"\xEF\xBB\xBF; mine\r\n[Shell]\r\ntheme=li  ght\r\nname=caf\xE9\r\n\r\nnew=2\r\n[other]\r\ntheme=x\r\n[shell]\r\ntheme=old\r\nlast=1\r\n";
        assert_eq!(std::fs::read(&st.path).unwrap(), want);
        // Deleting takes all of them, so that an older line does not come back to life.
        st.delete("shell", "theme").unwrap();
        assert_eq!((st.get("shell", "theme"), st.get("other", "theme").as_deref()), (None, Some("x")));
        std::fs::remove_file(&st.path).unwrap();
    }

    #[test]
    fn numbers_and_quotes_as_windows_reads_them() {
        let st = store("numbers", b"[a]\na=12px\nb=-7\nc=\nd=\"quoted\"\ne=text\nf= +3 \ng=on\nh='x\n");
        assert_eq!(["a", "b", "c", "e", "f", "z"].map(|k| st.profile_int("a", k, 5)), [12, -7, 5, 0, 3, 5]);
        assert_eq!(st.profile_string("a", "d").as_deref(), Some("quoted"));
        assert_eq!(st.profile_string("a", "h").as_deref(), Some("'x"));
        assert!(st.get_bool("a", "g", false) && st.get_bool("a", "e", true) && !st.get_bool("a", "z", false));
        std::fs::remove_file(&st.path).unwrap();
    }

    #[test]
    fn two_writers_lose_nothing() {
        let st = store("race", b"");
        std::thread::scope(|s| {
            for t in 0..4 {
                let st = &st;
                s.spawn(move || (0..20).for_each(|i| st.set("s", &format!("k{t}_{i}"), "1").unwrap()));
            }
        });
        assert_eq!(st.entries("s").len(), 80);
        std::fs::remove_file(&st.path).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_replaced() {
        use std::os::windows::fs::OpenOptionsExt;
        let st = store("held", b"[a]\r\nb=1\r\n");
        assert_eq!(st.get("a", "b").as_deref(), Some("1"));
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&st.path).unwrap();
        assert!(st.set("a", "b", "2").is_err());
        drop(held);
        assert_eq!(std::fs::read(&st.path).unwrap(), b"[a]\r\nb=1\r\n");
        std::fs::remove_file(&st.path).unwrap();
    }
}
