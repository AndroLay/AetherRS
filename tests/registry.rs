//! The registry with a way back (src/admin/registry.rs), tried under a key of its own that no program reads.

use aether_rs::admin::{data::RegRoot::Hkcu, registry::*};

struct Place(String, std::path::PathBuf);

impl Place {
    fn new(name: &str) -> Self {
        let id = format!("{}-{name}", std::process::id());
        let p = Self(format!(r"Software\AetherRS-Test-reg-{id}"), std::env::temp_dir().join(format!("aether-reg-{id}")));
        for (k, v) in [("", "top"), (r"\a", "one"), (r"\a\b", "two")] {
            assert!(aether_rs::reg::set_string(&format!("{}{k}", p.0), "Text", v));
        }
        assert!(aether_rs::reg::set_dword(&format!(r"{}\a", p.0), "Number", 7));
        p
    }
    fn at(&self, k: &str) -> String {
        join(&self.0, k)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        use windows::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};
        // SAFETY: only the key this test made; its name holds the number of this process.
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &windows::core::HSTRING::from(self.0.as_str())) };
        let _ = std::fs::remove_dir_all(&self.1);
    }
}

fn text(s: &str) -> Raw {
    (1, s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect())
}

#[test]
fn a_changed_value_goes_back_and_forth() {
    let p = Place::new("value");
    let mut h = History::default();
    h.take(Step::value(Hkcu, &p.at("a"), "Text", Some(text("new"))).unwrap(), &p.1).unwrap();
    assert_eq!(get(Hkcu, &p.at("a"), "Text").unwrap(), Some(text("new")));
    h.take(Step::value(Hkcu, &p.at("a"), "Number", None).unwrap(), &p.1).unwrap();
    assert_eq!(get(Hkcu, &p.at("a"), "Number").unwrap(), None);
    h.undo().unwrap();
    h.undo().unwrap();
    assert!(!h.can_undo() && h.can_redo());
    assert_eq!(get(Hkcu, &p.at("a"), "Text").unwrap(), Some(text("one")));
    assert_eq!(get(Hkcu, &p.at("a"), "Number").unwrap(), Some((4, vec![7, 0, 0, 0])));
    h.redo().unwrap();
    assert_eq!(get(Hkcu, &p.at("a"), "Text").unwrap(), Some(text("new")));
    assert_eq!(std::fs::read_dir(&p.1).unwrap().count(), 2, "a backup for each change");
}

#[test]
fn a_deleted_key_comes_back_with_everything_in_it() {
    let p = Place::new("key");
    let before = tree(Hkcu, &p.0).unwrap();
    let mut h = History::default();
    h.take(Step::delete_key(Hkcu, &p.at("a")).unwrap(), &p.1).unwrap();
    assert!(names(Hkcu, &p.at("a")).is_err());
    h.undo().unwrap();
    assert_eq!(tree(Hkcu, &p.0).unwrap(), before);
}

#[test]
fn nothing_changes_without_a_backup() {
    let p = Place::new("nobackup");
    std::fs::write(&p.1, "a file where the folder should be").unwrap();
    let r = History::default().take(Step::value(Hkcu, &p.at("a"), "Text", None).unwrap(), &p.1);
    assert!(r.is_err());
    assert_eq!(get(Hkcu, &p.at("a"), "Text").unwrap(), Some(text("one")));
    std::fs::remove_file(&p.1).unwrap();
}

#[test]
fn large_parts_of_windows_can_not_be_deleted() {
    // Only the step is asked for and never taken, so nothing can be deleted here even if the rule were broken.
    for k in ["", "Software", r"software\classes", r"Software\Microsoft\Windows\CurrentVersion\Explorer", "Environment"] {
        assert!(Step::delete_key(Hkcu, k).is_err_and(|e| e.contains("needed by Windows")), "{k}");
    }
}

#[test]
fn backups_are_files_windows_understands() {
    assert_eq!(value_line("", Some(&text(r#"C:\a "b""#))), "@=\"C:\\\\a \\\"b\\\"\"\r\n");
    assert_eq!(value_line("n", Some(&(4, vec![255, 0, 0, 0]))), "\"n\"=dword:000000ff\r\n");
    assert_eq!(value_line("n", Some(&(3, vec![1, 171]))), "\"n\"=hex:01,ab\r\n");
    assert_eq!(value_line("n", Some(&(2, vec![37, 0]))), "\"n\"=hex(2):25,00\r\n");
    assert_eq!(value_line("n", None), "\"n\"=-\r\n");
    let s = Step::Key { root: Hkcu, key: r"Software\New".into(), before: None, after: Some(Tree::default()) };
    assert!(s.backup().ends_with("[-HKEY_CURRENT_USER\\Software\\New]\r\n"));
}

#[test]
fn searching_goes_through_the_tree_like_windows() {
    let p = Place::new("search");
    let all = |from: Option<Found>, text: &str, whole: bool| {
        let want = Want { text: text.into(), keys: true, values: true, data: true, whole };
        let from = from.unwrap_or(Found { root: Hkcu, key: p.0.clone(), value: None });
        let mut hits = Vec::new();
        // Only the way to this place and what is below it. Windows may write "SOFTWARE".
        let low = |s: &str| s.to_lowercase();
        look(&[Hkcu], Some(&from), &want, &mut |f| { hits.push(f); true }, &|k| low(&p.0).starts_with(&low(k)) || low(k).starts_with(&low(&p.0)));
        for h in &mut hits {
            assert_eq!(low(&h.key[..p.0.len()]), low(&p.0));
            h.key.replace_range(..p.0.len(), &p.0);
        }
        hits
    };
    let text = Found { root: Hkcu, key: p.at(r"a\b"), value: Some("Text".into()) };
    assert_eq!(all(None, "TWO", false), [text.clone()]);
    assert_eq!(all(Some(text), "two", false), [], "goes on behind the last find");
    assert_eq!(all(None, "numb", false).len(), 1);
    assert_eq!(all(None, "numb", true), [], "only whole names");
    assert_eq!(all(None, "b", true), [Found { root: Hkcu, key: p.at(r"a\b"), value: None }]);
}

// ---- reading in a file: it may do exactly what it says, and Undo brings everything back

/// `lines` with KEY standing for the key of this test.
fn file(p: &Place, lines: &str) -> String {
    format!("Windows Registry Editor Version 5.00\r\n\r\n{}\r\n", lines.replace("KEY", &format!("HKEY_CURRENT_USER\\{}", p.0)).replace('\n', "\r\n"))
}

/// Reads `lines` in, says what is there afterwards, and checks that Undo and Redo go all the way.
fn imported(name: &str, lines: &str) -> Tree {
    let p = Place::new(name);
    let before = tree(Hkcu, &p.0).unwrap();
    let mut h = History::default();
    h.take(plan(&read_file(&file(&p, lines)).unwrap()).unwrap(), &p.1).unwrap();
    let after = tree(Hkcu, &p.0).unwrap();
    h.undo().unwrap();
    assert_eq!(tree(Hkcu, &p.0).unwrap(), before, "{name}: Undo");
    h.redo().unwrap();
    assert_eq!(tree(Hkcu, &p.0).unwrap(), after, "{name}: Redo");
    after
}

fn key<'a>(t: &'a Tree, n: &str) -> Option<&'a Tree> {
    t.keys.iter().find(|k| k.0 == n).map(|k| &k.1)
}
fn value<'a>(t: &'a Tree, n: &str) -> Option<&'a Raw> {
    t.values.iter().find(|v| v.0 == n).map(|v| &v.1)
}

#[test]
fn a_key_that_is_deleted_and_made_again_keeps_values_that_were_the_same() {
    // This once deleted the key and left it out, because "one" was there already.
    let t = imported("again-same", "[-KEY\\a]\n[KEY\\a]\n\"Text\"=\"one\"");
    let a = key(&t, "a").expect("the key was made again");
    assert_eq!(a, &Tree { values: vec![("Text".into(), text("one"))], keys: vec![] }, "what the file does not name is gone");
}

#[test]
fn a_key_that_is_deleted_and_made_again_takes_new_values() {
    let t = imported("again-new", "[-KEY\\a]\n[KEY\\a]\n\"Text\"=\"new\"\n\"Number\"=dword:00000007");
    let a = key(&t, "a").unwrap();
    assert_eq!((value(a, "Text"), value(a, "Number")), (Some(&text("new")), Some(&(4, vec![7, 0, 0, 0]))));
    assert!(key(a, "b").is_none());
}

#[test]
fn the_last_line_about_a_value_counts() {
    let t = imported("twice", "[KEY\\a]\n\"Text\"=\"two\"\n\"Text\"=\"one\"");
    assert_eq!(value(key(&t, "a").unwrap(), "Text"), Some(&text("one")));
}

#[test]
fn a_key_can_be_deleted_made_and_deleted_again() {
    let t = imported("back-and-forth", "[-KEY\\a]\n[KEY\\a]\n\"Text\"=\"x\"\n[-KEY\\a]");
    assert!(key(&t, "a").is_none());
}

#[test]
fn a_key_goes_with_what_the_file_did_in_it_before() {
    let t = imported("inside-first", "[KEY\\a\\b]\n\"Text\"=\"changed\"\n[-KEY\\a\\b]\n[-KEY\\a]");
    assert!(key(&t, "a").is_none());
}

#[test]
fn keys_that_are_missing_on_the_way_are_made() {
    let t = imported("deep", "[KEY\\new\\deeper\\deepest]\n@=\"here\"\n\"gone\"=-");
    let d = key(&t, "new").and_then(|k| key(k, "deeper")).and_then(|k| key(k, "deepest")).unwrap();
    assert_eq!(d, &Tree { values: vec![(String::new(), text("here"))], keys: vec![] });
}

#[test]
fn a_file_that_changes_nothing_has_no_steps() {
    let p = Place::new("same");
    let s = plan(&read_file(&file(&p, "[KEY\\a]\n\"Text\"=\"one\"\n\"not there\"=-")).unwrap()).unwrap();
    assert_eq!(s, Step::Many(vec![]));
}

#[test]
fn keys_windows_needs_are_refused_before_anything_is_changed() {
    for k in [r"HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet", r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft", r"HKEY_CURRENT_USER\Software\Classes", r"HKEY_LOCAL_MACHINE\SYSTEM\ControlSet001\Services"] {
        let l = read_file(&format!("Windows Registry Editor Version 5.00\r\n\r\n[-{k}]\r\n")).unwrap();
        assert!(plan(&l).is_err(), "{k}");
    }
}

#[test]
fn long_numbers_go_on_in_the_next_line_and_nonsense_is_an_error() {
    let t = imported("hex", "[KEY\\a]\n\"Bytes\"=hex:01,02,\\\n  03,ff\n\"Path\"=hex(2):25,00,41,00,00,00");
    let a = key(&t, "a").unwrap();
    assert_eq!((value(a, "Bytes"), value(a, "Path")), (Some(&(3, vec![1, 2, 3, 255])), Some(&(2, vec![37, 0, 65, 0, 0, 0]))));
    let p = Place::new("nonsense");
    for l in ["[KEY\\a]\n\"Text\"=what", "[KEY\\a]\nText=\"x\"", "\"Text\"=\"no key above\"", "[SOMEWHERE\\else]"] {
        assert!(read_file(&file(&p, l)).is_err(), "{l}");
    }
    assert!(read_file("[HKEY_CURRENT_USER\\Software\\X]\r\n").is_err(), "no first line");
}

#[test]
fn what_changed_between_two_moments_is_listed() {
    use aether_rs::admin::regdiff::{compare, remember, remembered, About, What};
    let p = Place::new("diff");
    std::fs::create_dir_all(&p.1).unwrap();
    let file = p.1.join("before.dat");
    let long = "x".repeat(3000);
    assert!(aether_rs::reg::set_string(&p.at("a"), "Long", &long));
    assert!(remembered(&file).is_none());
    remember(&[(Hkcu, p.0.as_str())], &file, &|| true).unwrap();
    assert!(remembered(&file).is_some());
    assert_eq!(compare(&file, &|| true).unwrap(), (Vec::new(), false), "nothing happened, nothing is told");
    // A changed value, one that is only different at its end, a new one, a new key with a key in it, and a key that goes.
    std::thread::sleep(std::time::Duration::from_millis(30));
    assert!(aether_rs::reg::set_string(&p.0, "Text", "other"));
    assert!(aether_rs::reg::set_string(&p.at("a"), "Long", &format!("{}y", &long[1..])));
    assert!(aether_rs::reg::set_dword(&p.at("a"), "Fresh", 1));
    assert!(aether_rs::reg::set_string(&p.at(r"new\deeper"), "Text", "x"));
    let mut h = History::default();
    h.take(Step::delete_key(Hkcu, &p.at(r"a\b")).unwrap(), &p.1).unwrap();
    let (l, more) = compare(&file, &|| true).unwrap();
    assert!(!more);
    let short: Vec<(String, Option<&str>, &str)> = l
        .iter()
        .map(|c| {
            let what = match &c.what {
                What::NewKey(1) => "new key with one",
                What::GoneKey(0) => "gone key",
                What::New(_) => "new",
                What::Changed(..) => "changed",
                _ => "?",
            };
            (c.key[p.0.len()..].to_string(), c.value.as_deref(), what)
        })
        .collect();
    let want = [
        ("", Some("Text"), "changed"),
        (r"\a", Some("Fresh"), "new"),
        (r"\a", Some("Long"), "changed"),
        (r"\a\b", None, "gone key"),
        (r"\new", None, "new key with one"),
    ];
    assert_eq!(short, want.map(|w| (w.0.to_string(), w.1, w.2)));
    // Told to stop: no half result, and the first look stays as it was.
    assert!(compare(&file, &|| false).is_err());
    assert!(remember(&[(Hkcu, p.0.as_str())], &file, &|| false).is_err());
    assert!(compare(&file, &|| true).is_ok());
    // A damaged file is refused.
    std::fs::write(&file, b"AERBEF01 and nonsense").unwrap();
    assert!(compare(&file, &|| true).is_err());
    assert_eq!(About::of(r"Software\Microsoft\Windows\CurrentVersion\Run"), About::Start);
    assert_eq!(About::of(r"SYSTEM\CurrentControlSet\Services\Foo"), About::Service);
    assert_eq!(About::of(r"SOFTWARE\Classes\.txt"), About::FileType);
}
