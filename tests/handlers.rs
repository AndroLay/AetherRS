//! Opening folders and unknown files (src/handlers.rs), tried under a key of its own that no program reads.

use aether_rs::{handlers::Handlers, reg};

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
    use aether_rs::apps::{APPS, WINDOWS_RUNS};
    for a in APPS {
        for (_, e) in a.exts() {
            assert!(!WINDOWS_RUNS.contains(&e.to_ascii_lowercase().as_str()), "{} registers for .{e}", a.name);
        }
    }
}
