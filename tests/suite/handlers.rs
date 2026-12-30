//! Opening folders and unknown files (src/handlers.rs), tried under a key of its own that no program reads.

use aether_rs::reg;
use aether_shell_core::takeover::handlers::Handlers;

const EXE: &str = r"C:\Some folder\AetherRS\aetherfiles.exe";

struct Test(Handlers);

impl Test {
    fn new(name: &str) -> Self {
        Self(Handlers { root: format!(r"Software\AetherRS-Test-{}-{name}\Classes", std::process::id()) })
    }
    fn get(&self, key: &str, name: &str) -> Option<String> {
        reg::get_string(&format!(r"{}\{key}", self.0.root), name)
    }
    fn set(&self, key: &str, name: &str, v: &str) {
        assert!(reg::set_string(&format!(r"{}\{key}", self.0.root), name, v));
    }
    fn top(&self) -> String {
        self.0.root.rsplit_once('\\').unwrap().0.to_string()
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        use windows::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};
        // SAFETY: only the key this test made; its name holds the number of this process.
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &windows::core::HSTRING::from(self.top())) };
    }
}

#[test]
fn taken_and_given_back_without_a_trace() {
    let t = Test::new("round");
    assert!(t.0.take(EXE));
    assert_eq!(t.get(r"Folder\shell\open\command", "").as_deref(), Some(r#""C:\Some folder\AetherRS\aetherfiles.exe" "%1""#));
    assert_eq!(t.get(r"Folder\shell\open\command", "DelegateExecute").as_deref(), Some(""));
    assert_eq!(t.get(r"Unknown\shell\openas\command", "").as_deref(), Some(r#""C:\Some folder\AetherRS\aetherfiles.exe" --openwith "%1""#));
    assert!(!t.0.take(EXE), "the second time there is nothing to do");
    assert!(t.0.give_back());
    assert!(reg::subkeys(&t.0.root).is_empty(), "no empty keys are left");
    assert!(!t.0.give_back());
}

#[test]
fn another_file_manager_is_left_alone() {
    let t = Test::new("other");
    let other = r#""C:\Other\files.exe" "%1""#;
    t.set(r"Folder\shell\open\command", "", other);
    t.0.take(EXE);
    assert_eq!(t.get(r"Folder\shell\open\command", "").as_deref(), Some(other));
    t.0.give_back();
    assert_eq!(t.get(r"Folder\shell\open\command", "").as_deref(), Some(other));
}

#[test]
fn what_else_is_there_stays() {
    let t = Test::new("beside");
    t.set(r"Folder\shell\mine\command", "", "mine.exe");
    t.set(r"Folder\shell", "", "open");
    t.0.take(EXE);
    t.0.give_back();
    assert_eq!(t.get(r"Folder\shell\mine\command", "").as_deref(), Some("mine.exe"));
    assert_eq!(t.get(r"Folder\shell", "").as_deref(), Some("open"));
    assert_eq!(t.get(r"Folder\shell\open\command", ""), None);
}

#[test]
fn a_moved_aetherrs_is_updated() {
    let t = Test::new("moved");
    t.0.take(r"C:\Old\aetherfiles.exe");
    assert!(t.0.take(EXE));
    assert!(t.get(r"Folder\shell\open\command", "").unwrap().contains(r"C:\Some folder"));
}

#[test]
fn no_app_takes_what_windows_runs() {
    use aether_shell_core::programs::apps::{APPS, WINDOWS_RUNS};
    for a in APPS {
        for (_, e) in a.exts() {
            assert!(!WINDOWS_RUNS.contains(&e.to_ascii_lowercase().as_str()), "{} registers for .{e}", a.name);
        }
    }
}

#[test]
fn undecided_unknown_and_exec_unknown_roundtrip_clean() {
    let t = Test::new("v35-exec-unknown");
    assert!(t.0.take_exec_unknown(EXE));
    for verb in [
        r"Undecided\shell\open\command",
        r"Unknown\shell\openas\command",
        r"Unknown\shell\Open\command",
        r"Unknown\shell\OpenWithSetDefaultOn\command",
        r"Unknown\shell\InvokeDefaultVerbInOtherProcess\command",
        r"AllProtocols\shell\openas\command",
    ] {
        assert_eq!(
            t.get(verb, "").as_deref(),
            Some(r#""C:\Some folder\AetherRS\aetherfiles.exe" --openwith "%1""#),
            "verb {verb}"
        );
        assert_eq!(t.get(verb, "DelegateExecute").as_deref(), Some(""), "DelegateExecute {verb}");
    }
    for clsid in [
        r"CLSID\{e44e9428-bdbc-4987-a099-40dc8fd255e7}",
        r"WOW6432Node\CLSID\{e44e9428-bdbc-4987-a099-40dc8fd255e7}",
    ] {
        assert_eq!(
            t.get(&format!(r"{clsid}\LocalServer32"), "").as_deref(),
            Some(r#""C:\Some folder\AetherRS\aetherfiles.exe" --openwith-server"#)
        );
        assert_eq!(t.get(clsid, "AppId").as_deref(), Some(""));
    }
    assert!(!t.0.take_exec_unknown(EXE), "idempotent second registration");
    // Apps-only transition keeps Unknown\shell\openas while removing Undecided/CLSID.
    assert!(t.0.give_back_exec_unknown_opts(true));
    assert!(t.get(r"Unknown\shell\openas\command", "").is_some());
    assert_eq!(t.get(r"Undecided\shell\open\command", ""), None);
    assert_eq!(t.get(r"CLSID\{e44e9428-bdbc-4987-a099-40dc8fd255e7}\LocalServer32", ""), None);
    // Full give_back removes everything cleanly without leaving empty keys.
    assert!(t.0.give_back());
    assert!(reg::subkeys(&t.0.root).is_empty(), "no empty keys remain after give_back");
}

#[test]
fn normalize_openwith_target_handles_file_uris_and_line_suffixes() {
    use aether_rs::files::openwith::normalize_openwith_target;
    let dir = std::env::temp_dir().join(format!("aetherrs-v35-norm-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let md = dir.join("my note.md");
    std::fs::write(&md, "# hi\n").unwrap();
    let uri = format!(
        "file:///{}#L10-L25",
        md.to_string_lossy().replace('\\', "/").replace(' ', "%20")
    );
    assert_eq!(normalize_openwith_target(&uri), md);
    let with_line = format!("{}:42:7", md.display());
    assert_eq!(normalize_openwith_target(&with_line), md);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn backup_for_replace_falls_back_when_prev_is_locked() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = std::env::temp_dir().join(format!("aetherrs-v36-prev-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dst = dir.join("aether.exe");
    let prev = dir.join("aether.exe.prev");
    std::fs::write(&dst, b"old-running").unwrap();
    std::fs::write(&prev, b"stale-locked-prev").unwrap();
    // Hold an exclusive lock (share_mode = 0) on `aether.exe.prev` like a running `aether.exe mcp`.
    let locked = std::fs::OpenOptions::new().read(true).write(true).share_mode(0).open(&prev).unwrap();
    let bak = aether_rs::installer::backup_for_replace(&dir, &dst, "aether.exe")
        .expect("should fall back to unique .prev.<pid>.<n>");
    assert_ne!(bak, prev);
    assert!(bak.is_file());
    assert!(!dst.exists(), "original destination must now be free to write");
    std::fs::write(&dst, b"new-version").unwrap();
    drop(locked);
    aether_rs::installer::sweep_stale_prevs(&dir);
    assert!(!prev.exists(), "stale .prev swept once unlocked");
    assert!(!bak.exists(), "fallback .prev.<pid>.<n> swept once unlocked");
    assert_eq!(std::fs::read(&dst).unwrap(), b"new-version");
    let _ = std::fs::remove_dir_all(&dir);
}
