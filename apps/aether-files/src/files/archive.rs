//! Packing and unpacking from the menu of File Explorer. ZIP is our own (`aether-zip`). Everything else is done by the tool
//! Windows brings along (`tar.exe`, libarchive), and RAR files are made by WinRAR, when it is installed: nobody else may.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use aether_zip::Progress;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Opens everywhere.
    Zip,
    /// Faster and smaller, for Windows 11 and new programs.
    Zst,
    /// Smallest, slow.
    Xz,
    /// With WinRAR.
    Rar,
}

impl Kind {
    fn ending(self) -> &'static str {
        match self {
            Kind::Zip => ".zip",
            Kind::Zst => ".tar.zst",
            Kind::Xz => ".tar.xz",
            Kind::Rar => ".rar",
        }
    }
}

const NO_WINDOW: u32 = 0x0800_0000;
const PACKED: [&str; 14] = [".zip", ".rar", ".7z", ".tar", ".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.zst", ".tzst", ".tar.bz2", ".tbz2", ".cab", ".iso"];

static STOP: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicBool = AtomicBool::new(false);
static ZIP: Mutex<Option<std::sync::Arc<Progress>>> = Mutex::new(None);

/// The name without the ending, when it is an archive.
fn stem(name: &str) -> Option<&str> {
    let low = name.to_ascii_lowercase();
    // The longest ending first: "a.tar.gz" is "a", not "a.tar".
    let e = PACKED.iter().filter(|e| low.ends_with(**e) && low.len() > e.len()).max_by_key(|e| e.len())?;
    name.get(..name.len() - e.len())
}

pub fn is_archive(p: &Path) -> bool {
    p.file_name().is_some_and(|n| stem(&n.to_string_lossy()).is_some())
}

/// The command line program of WinRAR.
pub fn rar() -> Option<PathBuf> {
    ["ProgramFiles", "ProgramFiles(x86)"].iter().filter_map(std::env::var_os).map(|d| PathBuf::from(d).join(r"WinRAR\Rar.exe")).find(|p| p.is_file())
}

/// Esc: stop what runs. False = nothing is running.
pub fn stop() -> bool {
    if !BUSY.load(Ordering::Relaxed) {
        return false;
    }
    STOP.store(true, Ordering::Relaxed);
    if let Some(p) = &*ZIP.lock().unwrap_or_else(|e| e.into_inner()) {
        p.stop.store(true, Ordering::Relaxed);
    }
    true
}

fn tar() -> PathBuf {
    // By its full path: a tar.exe in the folder that is open must not be started instead.
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join(r"System32\tar.exe")
}

/// Runs a tool to its end; Esc ends it. The error is what it said last.
fn run(mut c: Command) -> Result<(), String> {
    use std::io::Read;
    let mut p = c.creation_flags(NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let mut err = p.stderr.take();
    // Read beside: a tool that says much would wait for somebody to listen.
    let said = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = err.as_mut().map(|e| e.take(64 << 10).read_to_end(&mut b));
        String::from_utf8_lossy(&b).lines().last().unwrap_or("").trim().to_string()
    });
    loop {
        if STOP.load(Ordering::Relaxed) {
            let _ = p.kill();
            let _ = p.wait();
            return Err("Cancelled".into());
        }
        if let Some(s) = p.try_wait().map_err(|e| e.to_string())? {
            let said = said.join().unwrap_or_default();
            return if s.success() { Ok(()) } else { Err(if said.is_empty() { "The archive could not be processed".into() } else { said }) };
        }
        std::thread::sleep(Duration::from_millis(60));
    }
}

/// Minutes east of UTC, for the times in a ZIP file.
fn zone() -> i32 {
    use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    let mut t = TIME_ZONE_INFORMATION::default();
    // SAFETY: a local structure.
    let now = unsafe { GetTimeZoneInformation(&mut t) };
    -(t.Bias + if now == 2 { t.DaylightBias } else { t.StandardBias })
}

fn pack(kind: Kind, base: &Path, items: &[PathBuf], out: &Path, p: &Progress) -> Result<usize, String> {
    if kind == Kind::Zip {
        return aether_zip::create(out, base, items, 6, zone(), p).map(|d| d.skipped.len()).map_err(|e| e.to_string());
    }
    let names: Vec<&std::ffi::OsStr> = items.iter().filter_map(|i| i.file_name()).collect();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let mut c;
    if kind == Kind::Rar {
        c = Command::new(rar().ok_or("WinRAR is not installed")?);
        // "--": what follows are names, whatever they begin with.
        c.current_dir(base).args(["a", "-r", "-ep1", "-idq", "-y", "--"]).arg(out).args(names);
    } else {
        c = Command::new(tar());
        let how = if kind == Kind::Zst { ["--zstd".into(), format!("zstd:compression-level=3,zstd:threads={threads}")] } else { ["--xz".into(), format!("xz:compression-level=2,xz:threads={threads}")] };
        c.arg(&how[0]).args(["--options", &how[1], "-cf"]).arg(out).arg("-C").arg(base).arg("--").args(names);
    }
    run(c).map(|()| 0)
}

fn unpack(from: &Path, to: &Path, p: &Progress) -> Result<usize, String> {
    if from.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) && aether_zip::is_plain(from) {
        return aether_zip::extract(from, to, p).map(|d| d.skipped.len()).map_err(|e| e.to_string());
    }
    std::fs::create_dir(to).map_err(|e| e.to_string())?;
    // Windows' tool refuses names that lead out of the folder by itself.
    let mut c = Command::new(tar());
    c.arg("-xf").arg(from).arg("-C").arg(to);
    run(c).map(|()| 0)
}

/// Begin, beside the window. `say(text, failed)` gets the words for the status line, several times.
fn begin(busy: &'static str, done: String, work: impl FnOnce(&Progress) -> Result<usize, String> + Send + 'static, say: impl Fn(String, bool) + Send + Sync + 'static) {
    if BUSY.swap(true, Ordering::Relaxed) {
        return say("Another archive is still in work. Esc cancels it".into(), true);
    }
    STOP.store(false, Ordering::Relaxed);
    let p = std::sync::Arc::new(Progress::default());
    *ZIP.lock().unwrap_or_else(|e| e.into_inner()) = Some(p.clone());
    let _ = std::thread::Builder::new().name("archive".into()).spawn(move || {
        let (ended, waits) = std::sync::mpsc::channel::<()>();
        std::thread::scope(|s| {
            let (p, say) = (&p, &say);
            s.spawn(move || {
                while waits.recv_timeout(Duration::from_millis(400)).is_err_and(|e| e == std::sync::mpsc::RecvTimeoutError::Timeout) {
                    let part = p.part() / 10;
                    say(if part > 0 { format!("{busy} {part}%. Esc cancels") } else { format!("{busy}. Esc cancels") }, false);
                }
            });
            let r = work(p);
            drop(ended);
            *ZIP.lock().unwrap_or_else(|e| e.into_inner()) = None;
            BUSY.store(false, Ordering::Relaxed);
            match r {
                Ok(0) => say(done, false),
                Ok(n) => say(format!("{done}. Left out, because they are in use or not allowed here: {n}"), true),
                Err(e) => say(e, !STOP.load(Ordering::Relaxed)),
            }
        });
    });
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Pack files that lie in one folder into a new archive beside them.
pub fn compress(kind: Kind, items: Vec<PathBuf>, say: impl Fn(String, bool) + Send + Sync + 'static) {
    let Some(base) = items.first().and_then(|i| i.parent()).map(Path::to_path_buf) else { return };
    let title = match items.as_slice() {
        [one] if one.is_dir() => name_of(one),
        [one] => one.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
        _ => Some(name_of(&base)).filter(|n| !n.is_empty()).unwrap_or_else(|| "Archive".into()),
    };
    let out = crate::files::ops::create::free_name(&base, &title, kind.ending());
    let done = format!("Compressed to {}", name_of(&out));
    begin(
        "Compressing",
        done,
        move |p| {
            let r = pack(kind, &base, &items, &out, p);
            if r.is_err() {
                let _ = std::fs::remove_file(&out);
            }
            r
        },
        say,
    );
}

/// Unpack into a user-chosen destination folder (Part G1 "Extract to...").
pub fn extract_to(from: PathBuf, dest_parent: PathBuf, say: impl Fn(String, bool) + Send + Sync + 'static) {
    let name = name_of(&from);
    let to = crate::files::ops::create::free_name(&dest_parent, stem(&name).unwrap_or(&name), "");
    let done = format!("Extracted to {}", to.display());
    begin(
        "Extracting",
        done,
        move |p| {
            let r = unpack(&from, &to, p);
            if r.is_err() {
                let _ = std::fs::remove_dir_all(&to);
            }
            r
        },
        say,
    );
}

/// Unpack into a new folder beside the archive. Never into one that exists.
pub fn extract(from: PathBuf, say: impl Fn(String, bool) + Send + Sync + 'static) {
    let Some(base) = from.parent().map(Path::to_path_buf) else { return };
    let name = name_of(&from);
    let to = crate::files::ops::create::free_name(&base, stem(&name).unwrap_or(&name), "");
    let done = format!("Extracted to {}", name_of(&to));
    begin(
        "Extracting",
        done,
        move |p| {
            let r = unpack(&from, &to, p);
            if r.is_err() {
                // The folder is new and holds only what came out of the archive.
                let _ = std::fs::remove_dir_all(&to);
            }
            r
        },
        say,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archives_are_known_by_their_name() {
        for (n, s) in [("a.zip", Some("a")), ("a.tar.gz", Some("a")), ("B.RAR", Some("B")), ("x.y.7z", Some("x.y")), (".zip", None), ("a.txt", None), ("zip", None)] {
            assert_eq!(stem(n), s, "{n}");
        }
    }

    /// With the tools of this PC; nothing is shown.
    #[test]
    fn every_kind_comes_back() {
        let d = std::env::temp_dir().join(format!("aether-archive-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("in/sub")).unwrap();
        std::fs::write(d.join("in/a.txt"), "hello ".repeat(9000)).unwrap();
        std::fs::write(d.join("in/sub/-b \u{e9}.txt"), "b").unwrap();
        for k in [Kind::Zip, Kind::Zst, Kind::Xz] {
            let (out, to) = (d.join(format!("o{}", k.ending())), d.join(format!("to{k:?}")));
            pack(k, &d, &[d.join("in")], &out, &Progress::default()).unwrap();
            assert!(std::fs::metadata(&out).unwrap().len() < 20_000);
            unpack(&out, &to, &Progress::default()).unwrap();
            assert_eq!(std::fs::read(to.join("in/a.txt")).unwrap().len(), 54_000, "{k:?}");
            assert_eq!(std::fs::read(to.join("in/sub/-b \u{e9}.txt")).unwrap(), b"b", "{k:?}");
        }
        std::fs::remove_dir_all(d).unwrap();
    }
}
