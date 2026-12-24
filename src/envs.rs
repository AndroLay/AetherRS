//! Environment variables. Every program gets a copy of those of the program that starts it, so a desktop has to renew its
//! own when they change: otherwise a compiler that was just installed is not found in any terminal opened from it.
//!
//! Also what the page in System Tools needs to know about `PATH`: which folders are missing or there twice, and which of
//! several programs with the same name Windows takes.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Variables as they are for a program that starts now, by their name in capitals.
type Block = BTreeMap<String, (String, String)>;

/// What Windows gives a new program of this user.
fn fresh() -> Option<Block> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{TOKEN_DUPLICATE, TOKEN_QUERY};
    use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut out = Block::new();
    // SAFETY: the token is closed; the block is a list of texts that ends with an empty one, and is given back.
    unsafe {
        let mut t = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &mut t).ok()?;
        let mut b = std::ptr::null_mut();
        let ok = CreateEnvironmentBlock(&mut b, Some(t), false).is_ok();
        let _ = CloseHandle(t);
        if !ok {
            return None;
        }
        let mut p = b.cast::<u16>().cast_const();
        while *p != 0 {
            let mut n = 0;
            while *p.add(n) != 0 {
                n += 1;
            }
            out.extend(line(&String::from_utf16_lossy(std::slice::from_raw_parts(p, n))));
            p = p.add(n + 1);
        }
        let _ = DestroyEnvironmentBlock(b);
    }
    Some(out)
}

/// "Path=C:\\Windows". Lines that begin with "=" are notes of the command line for itself.
fn line(s: &str) -> Option<(String, (String, String))> {
    let (n, v) = s.split_once('=').filter(|l| !l.0.is_empty())?;
    Some((n.to_uppercase(), (n.to_string(), v.to_string())))
}

/// What has to be done to get from the block before to the new one: new values, and names that are gone. Variables that
/// only this program has are in neither, and stay.
pub fn difference(before: Option<&Block>, now: &Block) -> (Vec<(String, String)>, Vec<String>) {
    let new = now.iter().filter(|(k, v)| before.is_none_or(|b| b.get(*k).is_none_or(|o| o.1 != v.1))).map(|(_, v)| v.clone()).collect();
    let gone = before.into_iter().flatten().filter(|(k, _)| !now.contains_key(*k)).map(|(_, v)| v.0.clone()).collect();
    (new, gone)
}

/// Take over the variables as they are now. Programs started from here on get them.
pub fn refresh() {
    static LAST: Mutex<Option<Block>> = Mutex::new(None);
    let Some(now) = fresh() else { return };
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let (mut new, gone) = difference(last.as_ref(), &now);
    if last.is_none() {
        // Whoever started this program with other folders for its data meant it.
        new.retain(|v| !["LOCALAPPDATA", "APPDATA", "USERPROFILE", "TEMP", "TMP"].iter().any(|n| v.0.eq_ignore_ascii_case(n)));
    }
    for (n, v) in &new {
        std::env::set_var(n, v);
    }
    for n in &gone {
        std::env::remove_var(n);
    }
    if last.is_some() && !(new.is_empty() && gone.is_empty()) {
        // Only the names: a value can be a password.
        let names: Vec<&str> = new.iter().map(|n| n.0.as_str()).chain(gone.iter().map(String::as_str)).collect();
        crate::log::log(&format!("environment renewed: {}", names.join(", ")));
    }
    *last = Some(now);
}

/// Tell all programs that variables were changed. Beside the window: a program that hangs keeps it waiting.
pub fn announce() {
    let _ = std::thread::Builder::new().name("environment".into()).spawn(|| {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};
        let what = crate::wide::to_wide_z("Environment");
        // SAFETY: the text lives until every window has answered or was given up.
        let _ = unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(what.as_ptr() as isize), SMTO_ABORTIFHUNG, 1000, None) };
    });
}

// ---------------------------------------------------------------- PATH

/// The folders in a value like that of `PATH`. A folder in quotation marks may contain a semicolon.
pub fn split(value: &str) -> Vec<String> {
    let (mut out, mut now, mut quoted) = (Vec::new(), String::new(), false);
    for c in value.chars() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => out.push(std::mem::take(&mut now)),
            c => now.push(c),
        }
    }
    out.push(now);
    out.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

pub fn join(parts: &[String]) -> String {
    parts.iter().map(|p| if p.contains(';') { format!("\"{p}\"") } else { p.clone() }).collect::<Vec<_>>().join(";")
}

/// `%JAVA_HOME%\bin` with the values in place. Names nobody knows stay.
pub fn expand(s: &str, value_of: &dyn Fn(&str) -> Option<String>) -> String {
    let (mut out, mut rest) = (String::new(), s);
    while let Some(a) = rest.find('%') {
        out.push_str(&rest[..a]);
        let after = &rest[a + 1..];
        match after.find('%').and_then(|b| Some((b, value_of(&after[..b])?))) {
            Some((b, v)) => {
                out.push_str(&v);
                rest = &after[b + 1..];
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out + rest
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    Missing,
    /// The same folder is higher up already.
    Twice,
}

/// What is wrong with each folder. `known` = folders that come before all of them.
pub fn check(parts: &[String], known: &[String], value_of: &dyn Fn(&str) -> Option<String>, there: &dyn Fn(&str) -> bool) -> Vec<Option<Trouble>> {
    let same = |s: &str| expand(s, value_of).replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let mut seen: Vec<String> = known.iter().map(|k| same(k)).collect();
    parts
        .iter()
        .map(|p| {
            let k = same(p);
            if seen.contains(&k) {
                return Some(Trouble::Twice);
            }
            seen.push(k);
            (!there(&expand(p, value_of))).then_some(Trouble::Missing)
        })
        .collect()
}

/// Programs developers ask for, and what they are.
pub const TOOLS: &[(&str, &str)] = &[
    ("git", "Git"),
    ("gcc", "GCC (C)"),
    ("g++", "GCC (C++)"),
    ("clang", "Clang"),
    ("cl", "Visual C++"),
    ("cmake", "CMake"),
    ("make", "Make"),
    ("ninja", "Ninja"),
    ("rustc", "Rust"),
    ("cargo", "Cargo"),
    ("python", "Python"),
    ("pip", "pip"),
    ("uv", "uv"),
    ("node", "Node.js"),
    ("npm", "npm"),
    ("pnpm", "pnpm"),
    ("yarn", "Yarn"),
    ("bun", "Bun"),
    ("deno", "Deno"),
    ("java", "Java"),
    ("javac", "Java compiler"),
    ("mvn", "Maven"),
    ("gradle", "Gradle"),
    ("kotlinc", "Kotlin"),
    ("go", "Go"),
    ("dotnet", ".NET"),
    ("php", "PHP"),
    ("ruby", "Ruby"),
    ("perl", "Perl"),
    ("adb", "Android Debug Bridge"),
    ("docker", "Docker"),
    ("kubectl", "Kubernetes"),
    ("code", "Visual Studio Code"),
    ("pwsh", "PowerShell 7"),
    ("wsl", "Linux in Windows"),
    ("winget", "WinGet"),
    ("ffmpeg", "FFmpeg"),
    ("ssh", "SSH"),
    ("curl", "curl"),
];

/// Every file Windows would find under this name, the one it takes first. Nothing is started.
pub fn places_of(name: &str, folders: &[PathBuf], ends: &[String]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for d in folders {
        if let Some(f) = ends.iter().map(|e| d.join(format!("{name}{e}"))).find(|f| f.is_file()) {
            if !out.iter().any(|o| o.to_string_lossy().eq_ignore_ascii_case(&f.to_string_lossy())) {
                out.push(f);
            }
        }
    }
    out
}

/// The placeholder of the Store: it only opens the Store when the real program isn't installed.
pub fn is_store_link(p: &Path) -> bool {
    p.to_string_lossy().to_lowercase().contains(r"\microsoft\windowsapps\")
}

/// Values by name, for `expand`: those of the user go before those of the PC.
pub fn lookup(vars: &HashMap<String, String>) -> impl Fn(&str) -> Option<String> + '_ {
    |n| vars.get(&n.to_uppercase()).cloned().or_else(|| std::env::var(n).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &[&str]) -> Vec<String> {
        s.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn a_path_is_taken_apart_and_put_together() {
        let p = split(r#"C:\a;;"C:\b;c"; D:\x ;"#);
        assert_eq!(p, v(&[r"C:\a", r"C:\b;c", r"D:\x"]));
        assert_eq!(split(&join(&p)), p);
    }

    #[test]
    fn missing_and_double_folders_are_found() {
        let vars = HashMap::from([("JAVA_HOME".to_string(), r"C:\jdk".to_string())]);
        let look = lookup(&vars);
        assert_eq!(expand(r"%java_home%\bin and 100% %nobody_has_this%", &look), r"C:\jdk\bin and 100% %nobody_has_this%");
        let parts = v(&[r"C:\jdk\bin", r"%JAVA_HOME%\bin\", r"C:\gone", r"C:\Windows"]);
        let there = |p: &str| !p.contains("gone");
        assert_eq!(check(&parts, &v(&[r"c:/windows"]), &look, &there), [None, Some(Trouble::Twice), Some(Trouble::Missing), Some(Trouble::Twice)]);
    }

    #[test]
    fn only_what_changed_is_taken_over() {
        let b = |l: &[&str]| l.iter().filter_map(|s| line(s)).collect::<Block>();
        let (before, now) = (b(&["Path=C:\\a", "OLD=1", "SAME=x"]), b(&["PATH=C:\\a;C:\\b", "SAME=x", "NEW=2"]));
        let (new, gone) = difference(Some(&before), &now);
        assert_eq!(new, [("NEW".to_string(), "2".to_string()), ("PATH".to_string(), "C:\\a;C:\\b".to_string())]);
        assert_eq!(gone, ["OLD"]);
        assert!(line("=C:=C:\\x").is_none());
    }

    #[test]
    fn the_first_folder_wins() {
        let d = std::env::temp_dir().join(format!("aether-env-{}", std::process::id()));
        for (f, n) in [("one", "tool.cmd"), ("two", "tool.exe"), ("two", "tool.cmd")] {
            std::fs::create_dir_all(d.join(f)).unwrap();
            std::fs::write(d.join(f).join(n), "").unwrap();
        }
        let found = places_of("tool", &[d.join("none"), d.join("one"), d.join("two"), d.join("one")], &v(&[".exe", ".cmd"]));
        assert_eq!(found, [d.join("one").join("tool.cmd"), d.join("two").join("tool.exe")]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Reads the variables of this user; nothing is changed.
    #[test]
    fn windows_gives_the_variables() {
        let b = fresh().unwrap();
        assert!(b.contains_key("PATH") && b.contains_key("SYSTEMROOT") && !b.contains_key(""));
    }
}
