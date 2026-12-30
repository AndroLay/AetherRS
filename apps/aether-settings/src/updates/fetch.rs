//! Downloads the installers of apps itself. The Windows Package Manager hands its downloads to Windows' delivery service:
//! that was measured six times slower than the same file directly, and it throws everything away when it is stopped.
//!
//! Here a download goes on where it stopped: after a pause, a broken connection, or a restart of the PC. The finished file
//! is put where the package manager looks before it downloads. It checks the file again, installs it, and removes it; when
//! anything here doesn't work out, it downloads as before.

use aether_core::few::SortFew;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// What the user wants of a download that runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Pause,
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Got {
    /// It lies where the package manager finds it.
    Ready,
    Stopped(Stop),
    /// Not this way; the reason is for the log.
    Leave(String),
}

/// Bytes that are here, bytes in all (0 = not known), bytes per second.
pub type Say<'a> = dyn FnMut(u64, u64, f64) + 'a;

/// An installer as the catalog describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub url: String,
    /// In small letters.
    pub sha256: String,
}

// ---------------------------------------------------------------- where things are

fn folder() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from).join("AetherRS").join("downloads")
}

/// Ids and versions become names of files and words of a command.
pub fn plain(s: &str) -> bool {
    !s.is_empty() && s.len() < 120 && !s.starts_with(['-', '.']) && !s.ends_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
}

/// The part that is here, and the file that says how large the whole is.
fn part_of(dir: &Path, id: &str, version: &str) -> (PathBuf, PathBuf) {
    (dir.join(format!("{id}@{version}.part")), dir.join(format!("{id}@{version}.size")))
}

fn size(p: &Path) -> u64 {
    p.metadata().map_or(0, |m| m.len())
}

fn whole(p: &Path) -> u64 {
    std::fs::read_to_string(p).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

/// How much of a paused download is here, in thousandths.
pub fn held(id: &str, version: &str) -> Option<u16> {
    held_in(&folder(), id, version)
}

fn held_in(dir: &Path, id: &str, version: &str) -> Option<u16> {
    if !plain(id) || !plain(version) {
        return None;
    }
    let (part, all) = part_of(dir, id, version);
    let (have, all) = (size(&part), whole(&all));
    (have > 0 && all >= have).then(|| (have as f64 / all as f64 * 1000.0) as u16)
}

/// The user doesn't want it any more.
pub fn forget(id: &str, version: &str) {
    if plain(id) && plain(version) {
        let (a, b) = part_of(&folder(), id, version);
        let _ = std::fs::remove_file(a);
        let _ = std::fs::remove_file(b);
        // Finished, but not installed: only files with a checksum as their name are from here.
        let done = std::env::temp_dir().join("WinGet").join(format!("{id}.{version}"));
        for f in std::fs::read_dir(done).into_iter().flatten().flatten() {
            let n = f.file_name();
            if n.len() == 64 && n.to_string_lossy().bytes().all(|b| b.is_ascii_hexdigit()) {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
}

/// Parts nobody came back for. A newer version makes the old part useless.
pub fn tidy() {
    const DAYS: u64 = 14;
    for f in std::fs::read_dir(folder()).into_iter().flatten().flatten() {
        let ours = f.path().extension().is_some_and(|e| e == "part" || e == "size");
        let old = f.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d.as_secs() > DAYS * 86_400);
        if ours && old {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

// ---------------------------------------------------------------- what the catalog says

/// Address and checksum from what `winget show` prints. Its words are in the language of the user, so only the values
/// count: a checksum has 64 digits, and the address stands above it.
fn read_source(text: &str) -> Option<Source> {
    let mut url = None;
    for l in text.lines() {
        let Some(w) = l.split_whitespace().last() else { continue };
        if w.starts_with("https://") {
            url = Some(w.to_string());
        } else if w.len() == 64 && w.bytes().all(|b| b.is_ascii_hexdigit()) {
            return url.map(|url| Source { url, sha256: w.to_lowercase() });
        }
    }
    None
}

/// Locate `winget.exe` across user WindowsApps, PATH, and ProgramFiles\WindowsApps (works in both
/// standard and UAC-elevated processes even when running under a different administrator profile).
pub fn find_winget_exe() -> Option<PathBuf> {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let p = PathBuf::from(local).join(r"Microsoft\WindowsApps\winget.exe");
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(path) = std::env::var("PATH") {
        for dir in path.split(';').filter(|d| !d.trim().is_empty()) {
            let p = PathBuf::from(dir.trim()).join("winget.exe");
            if p.is_file() {
                return Some(p);
            }
        }
    }
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        let wa = PathBuf::from(pf).join("WindowsApps");
        if let Ok(rd) = std::fs::read_dir(&wa) {
            let mut candidates: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("Microsoft.DesktopAppInstaller_"))
                })
                .map(|p| p.join("winget.exe"))
                .filter(|p| p.is_file())
                .collect();
            candidates.sort_few();
            if let Some(latest) = candidates.pop() {
                return Some(latest);
            }
        }
    }
    None
}

fn ask(args: &[&str]) -> Option<String> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let exe = find_winget_exe()?;
    let mut child = std::process::Command::new(exe)
        .current_dir(crate::log::exe_dir())
        .args(args)
        .creation_flags(NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = out.read_to_end(&mut b);
        let _ = tx.send(b);
    });
    let b = rx.recv_timeout(Duration::from_secs(20)).ok();
    if b.is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    b.map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// The newest version of `id` in the catalog. The line under its name has it, in every language.
pub fn newest(id: &str) -> Option<String> {
    if !plain(id) {
        return None;
    }
    version_in(&ask(&["show", "--id", id, "--exact", "--source", "winget", "--accept-source-agreements", "--disable-interactivity"])?, id)
}

fn version_in(text: &str, id: &str) -> Option<String> {
    let mark = format!("[{id}]").to_lowercase();
    let mut lines = text.lines().skip_while(|l| !l.trim_end().to_lowercase().ends_with(&mark)).skip(1);
    let v = lines.find(|l| !l.trim().is_empty())?.split_once([':', '\u{FF1A}'])?.1.trim().to_string();
    plain(&v).then_some(v)
}

/// Run `winget.exe upgrade` directly in the current (elevated) process with proper working directory and
/// explicit exit code capture.
pub fn upgrade_cli(id: &str, store: bool, scope: &str) -> Option<u32> {
    use std::os::windows::process::CommandExt;
    if !plain(id) {
        return None;
    }
    let exe = find_winget_exe()?;
    let mut cmd = std::process::Command::new(exe);
    cmd.current_dir(crate::log::exe_dir())
        .args(["upgrade", "--id", id, "--exact", "--silent", "--source", if store { "msstore" } else { "winget" }])
        .args(["--accept-package-agreements", "--accept-source-agreements", "--disable-interactivity"]);
    if matches!(scope, "user" | "machine") {
        cmd.args(["--scope", scope]);
    }
    let end = cmd
        .creation_flags(0x0800_0000)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .ok()?;
    end.code().map(|c| c as u32)
}

/// Let the package manager install `id`, without a window of its own; if the installer fails because it needs
/// administrator rights, prompt once via Windows UAC and return the real exit code.
pub fn install(id: &str, store: bool) -> Option<u32> {
    use std::os::windows::process::CommandExt;
    if !plain(id) {
        return None;
    }
    let exe = find_winget_exe()?;
    let src = if store { "msstore" } else { "winget" };
    let args = [
        "install",
        "--id",
        id,
        "--exact",
        "--silent",
        "--source",
        src,
        "--accept-package-agreements",
        "--accept-source-agreements",
        "--disable-interactivity",
    ];
    let end = std::process::Command::new(&exe)
        .current_dir(crate::log::exe_dir())
        .args(args)
        .creation_flags(0x0800_0000) // no window
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .ok()?;
    let code = end.code().map(|c| c as u32)?;
    let needs_uac = matches!(code, 5 | 740 | 1925 | 0x8007_3D28 | 0x8007_0005 | 0x8007_02E4 | 0x8A15_0029 | 0x8A15_0042 | 0x8A15_010E);
    if needs_uac && !super::is_elevated() {
        let joined = args.join(" ");
        return match super::run_elevated(windows::Win32::Foundation::HWND::default(), &exe, &joined, &crate::log::exe_dir(), 0) {
            super::ElevatedResult::Exited(c) => Some(c),
            super::ElevatedResult::Cancelled => Some(0x8007_04C7),
            super::ElevatedResult::LaunchFailed(e) => Some(e),
        };
    }
    Some(code)
}

/// `scope`: "user" or "machine", as the app is installed; empty when nobody knows.
fn look_up(id: &str, version: &str, scope: &str) -> Option<Source> {
    let base = ["show", "--id", id, "--exact", "--source", "winget", "--version", version, "--disable-interactivity"];
    let with = |more: &[&str]| ask(&[&base[..], more].concat()).and_then(|t| read_source(&t));
    // Many installers don't say which scope they have; then nothing is found with one.
    if matches!(scope, "user" | "machine") { with(&["--scope", scope]).or_else(|| with(&[])) } else { with(&[]) }
}

// ---------------------------------------------------------------- the download

/// Closes what WinHTTP opened.
struct Net(*mut core::ffi::c_void);

impl Drop for Net {
    fn drop(&mut self) {
        // SAFETY: a handle WinHTTP gave us, closed once.
        let _ = unsafe { windows::Win32::Networking::WinHttp::WinHttpCloseHandle(self.0) };
    }
}

enum End {
    Whole,
    Stopped(Stop),
    /// The connection broke; trying again can help.
    Broken(String),
    /// The server doesn't want to, or the file can't be written.
    Refused(String),
}

/// `https://host:port/path?query` in its parts. Nothing without encryption, except from this PC in a test.
fn parts(url: &str) -> Option<(bool, String, u16, String)> {
    let (tls, rest) = match url.strip_prefix("https://") {
        Some(r) => (true, r),
        None => (false, url.strip_prefix("http://").filter(|r| cfg!(test) && r.starts_with("127.0.0.1:"))?),
    };
    let rest = rest.split('#').next()?;
    let at = rest.find(['/', '?']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(at);
    let path = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
    let (host, port) = match host.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().ok()?),
        None => (host, if tls { 443 } else { 80 }),
    };
    (!host.is_empty() && !host.contains('@')).then(|| (tls, host.to_string(), port, path))
}

/// "bytes 100-199/500" → (100, 500).
fn range_of(s: &str) -> Option<(u64, u64)> {
    let (range, all) = s.trim().strip_prefix("bytes ")?.split_once('/')?;
    Some((range.split_once('-')?.0.parse().ok()?, all.parse().ok()?))
}

/// One connection: everything from where the part ends.
fn load(url: &str, part: &Path, all_file: &Path, stop: &dyn Fn() -> Option<Stop>, say: &mut Say) -> End {
    use crate::wide::{pcw, to_wide_z};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Networking::WinHttp as h;
    let net = |what: &str| End::Broken(format!("{what}: {}", std::io::Error::last_os_error()));
    let Some((tls, host, port, path)) = parts(url) else { return End::Refused("the address is not one we use".into()) };
    if let Some(d) = part.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let mut have = size(part);
    let known = whole(all_file);
    if known > 0 && have == known {
        return End::Whole;
    }
    if known == 0 || have > known {
        have = 0; // nobody knows what it belongs to
    }
    let (agent, host, path) = (to_wide_z(concat!("AetherRS/", env!("CARGO_PKG_VERSION"))), to_wide_z(&host), to_wide_z(&path));
    // SAFETY: texts and buffers live for each call; each handle is checked and closed by `Net`, the last one first.
    unsafe {
        let session = Net(h::WinHttpOpen(pcw(&agent), h::WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0));
        if session.0.is_null() {
            return net("open");
        }
        let _ = h::WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 15_000);
        let server = Net(h::WinHttpConnect(session.0, pcw(&host), port, 0));
        if server.0.is_null() {
            return net("connect");
        }
        let flags = if tls { h::WINHTTP_FLAG_SECURE } else { h::WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let req = Net(h::WinHttpOpenRequest(server.0, w!("GET"), pcw(&path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags));
        if req.0.is_null() {
            return net("request");
        }
        let mut head = "Accept-Encoding: identity\r\n".to_string();
        if have > 0 {
            head += &format!("Range: bytes={have}-\r\n");
        }
        let head: Vec<u16> = head.encode_utf16().collect();
        if h::WinHttpSendRequest(req.0, Some(&head), None, 0, 0, 0).is_err() || h::WinHttpReceiveResponse(req.0, std::ptr::null_mut()).is_err() {
            return net("answer");
        }
        let header = |what: u32| {
            let mut b = [0u16; 128];
            let mut n = 256u32;
            h::WinHttpQueryHeaders(req.0, what, PCWSTR::null(), Some(b.as_mut_ptr().cast()), &mut n, std::ptr::null_mut()).ok()?;
            Some(String::from_utf16_lossy(&b[..(n as usize / 2).min(128)]).trim_end_matches('\0').trim().to_string())
        };
        let code: u32 = header(h::WINHTTP_QUERY_STATUS_CODE).and_then(|s| s.parse().ok()).unwrap_or(0);
        let all = match code {
            206 => match header(h::WINHTTP_QUERY_CONTENT_RANGE).as_deref().and_then(range_of) {
                Some((from, all)) if from == have && all == known => all,
                _ => {
                    // Another file than before: from the beginning, with the next connection.
                    let _ = std::fs::remove_file(part);
                    return End::Broken("the file on the server has changed".into());
                }
            },
            // The whole file, also when only the rest was asked for.
            200 => {
                have = 0;
                header(h::WINHTTP_QUERY_CONTENT_LENGTH).and_then(|s| s.parse().ok()).unwrap_or(0)
            }
            416 => {
                let _ = std::fs::remove_file(part);
                return End::Broken("the server doesn't know this part".into());
            }
            408 | 425 | 429 | 500..=599 => return End::Broken(format!("the server answered {code}")),
            _ => return End::Refused(format!("the server answered {code}")),
        };
        let file = std::fs::OpenOptions::new().create(true).write(true).truncate(have == 0).append(have > 0).open(part);
        let mut file = match file {
            Ok(f) => std::io::BufWriter::with_capacity(256 * 1024, f),
            Err(e) => return End::Refused(format!("the part can't be written: {e}")),
        };
        let _ = std::fs::write(all_file, all.to_string());
        let mut buf = vec![0u8; 64 * 1024];
        let (mut since, mut then, mut speed) = (Instant::now(), have, 0.0f64);
        say(have, all, 0.0);
        loop {
            if let Some(s) = stop() {
                return match file.flush() {
                    Ok(()) => End::Stopped(s),
                    Err(e) => End::Refused(e.to_string()),
                };
            }
            // Only as much as is there: otherwise a slow line would hold up the answer to Pause.
            let mut n = 0u32;
            if h::WinHttpQueryDataAvailable(req.0, &mut n).is_err() {
                let _ = file.flush();
                return net("reading");
            }
            let mut got = 0u32;
            if n > 0 && h::WinHttpReadData(req.0, buf.as_mut_ptr().cast(), n.min(buf.len() as u32), &mut got).is_err() {
                let _ = file.flush();
                return net("reading");
            }
            if got == 0 {
                break;
            }
            if let Err(e) = file.write_all(&buf[..got as usize]) {
                return End::Refused(format!("the part can't be written: {e}"));
            }
            have += u64::from(got);
            let t = since.elapsed().as_secs_f64();
            if t >= 0.5 {
                let now = (have - then) as f64 / t;
                speed = if speed == 0.0 { now } else { speed * 0.6 + now * 0.4 };
                (since, then) = (Instant::now(), have);
                say(have, all, speed);
            }
        }
        if let Err(e) = file.flush() {
            return End::Refused(format!("the part can't be written: {e}"));
        }
        if all > 0 && have < all {
            return End::Broken("the connection ended early".into());
        }
        End::Whole
    }
}

/// The checksum of a file, in small letters. Windows computes it, which is far quicker than doing it here.
fn sha256(p: &Path) -> Option<String> {
    use windows::Win32::Security::Cryptography as c;
    let mut f = std::fs::File::open(p).ok()?;
    let mut hash = c::BCRYPT_HASH_HANDLE::default();
    let mut out = [0u8; 32];
    let mut buf = vec![0u8; 1 << 20];
    // SAFETY: the handle is destroyed below on every way out; buffers live for each call.
    unsafe {
        c::BCryptCreateHash(c::BCRYPT_SHA256_ALG_HANDLE, &mut hash, None, None, 0).ok().ok()?;
        let mut done = || -> Option<()> {
            loop {
                let n = f.read(&mut buf).ok()?;
                if n == 0 {
                    return c::BCryptFinishHash(hash, &mut out, 0).ok().ok();
                }
                c::BCryptHashData(hash, &buf[..n], 0).ok().ok()?;
            }
        };
        let r = done();
        let _ = c::BCryptDestroyHash(hash);
        r?;
    }
    Some(out.iter().map(|b| format!("{b:02x}")).collect())
}

/// Wait before the next try, but not when the user has something to say.
fn rest(ms: u64, stop: &dyn Fn() -> Option<Stop>) {
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(ms) && stop().is_none() {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Get the installer of `id` and put it where the package manager looks.
pub fn get(id: &str, version: &str, scope: &str, stop: &dyn Fn() -> Option<Stop>, say: &mut Say) -> Got {
    if !plain(id) || !plain(version) {
        return Got::Leave("an unusual name".into());
    }
    let Some(from) = look_up(id, version, scope) else { return Got::Leave("the catalog names no installer".into()) };
    let to = std::env::temp_dir().join("WinGet").join(format!("{id}.{version}")).join(&from.sha256);
    bring(&from, &folder(), &to, id, version, stop, say)
}

fn bring(from: &Source, dir: &Path, to: &Path, id: &str, version: &str, stop: &dyn Fn() -> Option<Stop>, say: &mut Say) -> Got {
    const TRIES: u32 = 6;
    if to.is_file() && sha256(to).as_ref() == Some(&from.sha256) {
        return Got::Ready;
    }
    let (part, all) = part_of(dir, id, version);
    let (mut tries, mut wrong) = (0, false);
    loop {
        let before = size(&part);
        match load(&from.url, &part, &all, stop, say) {
            End::Stopped(Stop::Cancel) => {
                let _ = std::fs::remove_file(&part);
                let _ = std::fs::remove_file(&all);
                return Got::Stopped(Stop::Cancel);
            }
            End::Stopped(s) => return Got::Stopped(s),
            End::Refused(e) => return Got::Leave(e),
            End::Broken(e) => {
                // As long as something arrives, it goes on.
                tries = if size(&part) > before { 1 } else { tries + 1 };
                if tries >= TRIES {
                    return Got::Leave(e);
                }
                rest(500 << tries, stop);
                if let Some(s) = stop() {
                    if s == Stop::Cancel {
                        let _ = std::fs::remove_file(&part);
                        let _ = std::fs::remove_file(&all);
                    }
                    return Got::Stopped(s);
                }
            }
            End::Whole => {
                if sha256(&part).as_ref() == Some(&from.sha256) {
                    break;
                }
                let _ = std::fs::remove_file(&part);
                let _ = std::fs::remove_file(&all);
                if std::mem::replace(&mut wrong, true) {
                    return Got::Leave("the file is not the one the catalog describes".into());
                }
            }
        }
    }
    if let Some(d) = to.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::remove_file(to);
    // Another drive can't take it over just like that.
    if std::fs::rename(&part, to).is_err() && std::fs::copy(&part, to).is_err() {
        return Got::Leave("the finished file can't be moved".into());
    }
    let _ = std::fs::remove_file(&part);
    let _ = std::fs::remove_file(&all);
    // As every file from the internet: Windows and Defender look at it more closely.
    let mut mark = to.as_os_str().to_owned();
    mark.push(":Zone.Identifier");
    let _ = std::fs::write(mark, "[ZoneTransfer]\r\nZoneId=3\r\n");
    Got::Ready
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    /// A small server on this PC. `cut`: ends the first connection after so many bytes. Gives back what was asked for.
    fn server(data: Vec<u8>, ranges: bool, cut: Option<usize>) -> (String, Arc<Mutex<Vec<String>>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/setup.exe", l.local_addr().unwrap().port());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        std::thread::spawn(move || {
            let mut cut = cut;
            for s in l.incoming() {
                let Ok(mut s) = s else { return };
                let (mut head, mut b) = (Vec::new(), [0u8; 1]);
                while !head.ends_with(b"\r\n\r\n") && s.read(&mut b).unwrap_or(0) == 1 {
                    head.push(b[0]);
                }
                let head = String::from_utf8_lossy(&head).to_lowercase();
                let from = head.lines().find_map(|l| l.strip_prefix("range: bytes=")).and_then(|r| r.trim_end_matches('-').parse::<usize>().ok());
                seen.lock().unwrap().push(from.map_or("all".into(), |f| f.to_string()));
                let from = from.filter(|_| ranges);
                let body = &data[from.unwrap_or(0)..];
                let line = match from {
                    Some(f) => format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {f}-{}/{}\r\n", data.len() - 1, data.len()),
                    None => "HTTP/1.1 200 OK\r\n".into(),
                };
                let _ = write!(s, "{line}Content-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let end = cut.take().unwrap_or(body.len()).min(body.len());
                for c in body[..end].chunks(16 * 1024) {
                    if s.write_all(c).is_err() {
                        break;
                    }
                }
            }
        });
        (url, asked)
    }

    fn data(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 31 % 251) as u8).collect()
    }

    /// A place of its own, the source, and where the file goes.
    fn place(name: &str, url: String, d: &[u8]) -> (PathBuf, Source, PathBuf) {
        let dir = std::env::temp_dir().join(format!("aether-fetch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("right");
        std::fs::write(&f, d).unwrap();
        let s = Source { url, sha256: sha256(&f).unwrap() };
        let to = dir.join("temp").join(&s.sha256);
        (dir, s, to)
    }

    #[test]
    fn the_checksum_is_right() {
        let (dir, s, _) = place("sum", String::new(), b"abc");
        assert_eq!(s.sha256, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_pause_keeps_what_is_there() {
        let d = data(3_000_000);
        let (url, asked) = server(d.clone(), true, None);
        let (dir, s, to) = place("pause", url, &d);
        let part = part_of(&dir, "A.B", "1.0").0;
        let looks = Cell::new(0);
        let stop = || {
            looks.set(looks.get() + 1);
            (looks.get() > 20).then_some(Stop::Pause)
        };
        assert_eq!(bring(&s, &dir, &to, "A.B", "1.0", &stop, &mut |_, _, _| {}), Got::Stopped(Stop::Pause));
        let have = size(&part);
        assert!(have > 0 && have < 3_000_000, "{have}");
        assert_eq!(held_in(&dir, "A.B", "1.0"), Some((have as f64 / 3_000.0) as u16));
        let first = Cell::new(None);
        let mut say = |h: u64, all: u64, _: f64| first.set(first.get().or(Some((h, all))));
        assert_eq!(bring(&s, &dir, &to, "A.B", "1.0", &|| None, &mut say), Got::Ready);
        assert_eq!(first.get(), Some((have, 3_000_000)), "it goes on where it stopped");
        assert_eq!(*asked.lock().unwrap(), ["all".to_string(), have.to_string()]);
        assert_eq!(std::fs::read(&to).unwrap(), d);
        assert!(!part.exists() && held_in(&dir, "A.B", "1.0").is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cancelling_leaves_nothing() {
        let d = data(2_000_000);
        let (url, _) = server(d.clone(), true, None);
        let (dir, s, to) = place("cancel", url, &d);
        let looks = Cell::new(0);
        let stop = || {
            looks.set(looks.get() + 1);
            (looks.get() > 10).then_some(Stop::Cancel)
        };
        assert_eq!(bring(&s, &dir, &to, "A.B", "1.0", &stop, &mut |_, _, _| {}), Got::Stopped(Stop::Cancel));
        let (part, all) = part_of(&dir, "A.B", "1.0");
        assert!(!part.exists() && !all.exists() && !to.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_broken_connection_goes_on() {
        let d = data(1_000_000);
        let (url, asked) = server(d.clone(), true, Some(400_000));
        let (dir, s, to) = place("broken", url, &d);
        assert_eq!(bring(&s, &dir, &to, "A.B", "1.0", &|| None, &mut |_, _, _| {}), Got::Ready);
        assert_eq!(std::fs::read(&to).unwrap(), d);
        assert_eq!(asked.lock().unwrap().len(), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_server_that_only_sends_everything_works_too() {
        let d = data(600_000);
        let (url, _) = server(d.clone(), false, None);
        let (dir, s, to) = place("norange", url, &d);
        let (part, all) = part_of(&dir, "A.B", "1.0");
        std::fs::write(&part, &d[..1000]).unwrap();
        std::fs::write(&all, "600000").unwrap();
        assert_eq!(bring(&s, &dir, &to, "A.B", "1.0", &|| None, &mut |_, _, _| {}), Got::Ready);
        assert_eq!(std::fs::read(&to).unwrap(), d);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_wrong_part_is_loaded_again_and_a_wrong_file_never_used() {
        let d = data(500_000);
        let (url, asked) = server(d.clone(), true, None);
        let (dir, s, to) = place("wrong", url, &d);
        let (part, all) = part_of(&dir, "A.B", "1.0");
        std::fs::write(&part, vec![7u8; 1000]).unwrap();
        std::fs::write(&all, "500000").unwrap();
        assert_eq!(bring(&s, &dir, &to, "A.B", "1.0", &|| None, &mut |_, _, _| {}), Got::Ready);
        assert_eq!(*asked.lock().unwrap(), ["1000", "all"]);
        std::fs::remove_file(&to).unwrap();
        let bad = Source { sha256: "0".repeat(64), ..s };
        let to = dir.join("temp").join("bad");
        assert!(matches!(bring(&bad, &dir, &to, "A.B", "1.0", &|| None, &mut |_, _, _| {}), Got::Leave(_)));
        assert!(!to.exists() && !part.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Needs the internet: `AETHER_FETCH="Google.Antigravity 2.43.1" cargo test --lib real_installer -- --ignored --nocapture`.
    /// Loads it for five seconds, pauses, goes on, and removes it again. Nothing is installed.
    #[test]
    #[ignore]
    fn a_real_installer() {
        let what = std::env::var("AETHER_FETCH").unwrap();
        let (id, version) = what.split_once(' ').unwrap();
        let t = Instant::now();
        let from = look_up(id, version, "user").unwrap();
        println!("found after {:?}: {}", t.elapsed(), from.url);
        let dir = std::env::temp_dir().join(format!("aether-fetch-real-{}", std::process::id()));
        let to = dir.join("done");
        let t = Instant::now();
        let stop = || (t.elapsed().as_secs() >= 5).then_some(Stop::Pause);
        assert_eq!(bring(&from, &dir, &to, id, version, &stop, &mut |_, _, _| {}), Got::Stopped(Stop::Pause));
        println!("paused at {:?} of 1000", held_in(&dir, id, version));
        let (t, first) = (Instant::now(), Cell::new(None));
        let mut say = |h: u64, _: u64, _: f64| first.set(first.get().or(Some(h)));
        assert_eq!(bring(&from, &dir, &to, id, version, &|| None, &mut say), Got::Ready);
        let (from, all) = (first.get().unwrap(), size(&to));
        println!("went on at {from} of {all} bytes; {:.1} MB/s", (all - from) as f64 / 1_048_576.0 / t.elapsed().as_secs_f64());
        assert!(from > 0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_catalog_is_read_in_any_language() {
        let sum = "51FB9863b2837c00d2d2c636af2fa8d2ea643c8157fbbb4d0095cb8b27864210";
        let t = format!("Situs: https://example.com\nPenginstal:\n  URL Penginstal: https://dl.example.com/a%20b.exe?x=1\n  SHA256 Penginstal: {sum}\n  Tanggal: 2026-12-24\n");
        assert_eq!(read_source(&t), Some(Source { url: "https://dl.example.com/a%20b.exe?x=1".into(), sha256: sum.to_lowercase() }));
        assert_eq!(read_source("Installer Url: http://example.com/a.exe\nSHA: none"), None);
        assert_eq!(parts("https://a.b/c?d#e"), Some((true, "a.b".into(), 443, "/c?d".into())));
        assert_eq!(parts("https://a.b:8443"), Some((true, "a.b".into(), 8443, "/".into())));
        assert!(parts("http://a.b/c").is_none() && parts("https://me@a.b/").is_none() && parts("file:///c").is_none());
        assert_eq!(range_of("bytes 100-199/500"), Some((100, 500)));
        assert!(plain("Google.Antigravity") && plain("Notepad++.Notepad++") && !plain("..\\x") && !plain("--all") && !plain("a b"));
    }
}
