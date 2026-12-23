//! aethercopy engine tests. Every file is created inside a fresh folder under the temp directory,
//! and the folder is removed when the test ends.

use aether_rs::copy_dlg::{describe, is_into_self, run_transfer, run_transfer_asking, Answer, ProgressSnap, Question};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MB: u64 = 1 << 20;

/// Owns one scratch folder; removes it on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .join(format!("aether-copy-test-{}", std::process::id()))
            .join(name);
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("create scratch folder");
        Scratch(root)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Run {
    paused: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    live: Arc<AtomicU64>,
    snap: Arc<Mutex<ProgressSnap>>,
}

impl Run {
    fn new() -> Self {
        Run {
            paused: Arc::new(AtomicBool::new(false)),
            cancelled: Arc::new(AtomicBool::new(false)),
            live: Arc::new(AtomicU64::new(0)),
            snap: Arc::new(Mutex::new(ProgressSnap::default())),
        }
    }

    fn go(&self, src: &[PathBuf], dst: &Path, is_move: bool, keep_both: bool, journal: Option<&Path>) {
        run_transfer(src, dst, is_move, keep_both, &self.paused, &self.cancelled, &self.live, &self.snap, journal);
    }

    fn error(&self) -> Option<String> {
        self.snap.lock().unwrap().error.clone()
    }
}

fn write(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create parent");
    }
    let mut f = std::fs::File::create(path).expect("create file");
    f.write_all(bytes).expect("write file");
}

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).expect("read file")
}

#[test]
fn copy_keeps_source() {
    let s = Scratch::new("copy_keeps_source");
    let src = s.path().join("a.txt");
    write(&src, b"hello");
    let dst = s.path().join("out");
    let run = Run::new();
    run.go(std::slice::from_ref(&src), &dst, false, false, None);
    assert_eq!(run.error(), None);
    assert_eq!(read(&dst.join("a.txt")), b"hello");
    assert_eq!(read(&src), b"hello");
    let snap = run.snap.lock().unwrap();
    assert!(snap.finished);
    assert_eq!(snap.done_files, 1);
    assert_eq!(snap.done_bytes, 5);
}

#[test]
fn move_removes_source_after_verified_copy() {
    let s = Scratch::new("move_removes_source");
    let src = s.path().join("a.txt");
    write(&src, b"payload");
    let dst = s.path().join("out");
    let run = Run::new();
    run.go(std::slice::from_ref(&src), &dst, true, false, None);
    assert_eq!(run.error(), None);
    assert_eq!(read(&dst.join("a.txt")), b"payload");
    assert!(!src.exists());
}

#[test]
fn conflict_replace_overwrites_target() {
    let s = Scratch::new("conflict_replace");
    let src = s.path().join("a.txt");
    write(&src, b"new");
    let dst = s.path().join("out");
    write(&dst.join("a.txt"), b"old");
    let run = Run::new();
    run.go(std::slice::from_ref(&src), &dst, false, false, None);
    assert_eq!(run.error(), None);
    assert_eq!(read(&dst.join("a.txt")), b"new");
}

#[test]
fn conflict_keep_both_numbers_copy() {
    let s = Scratch::new("conflict_keep_both");
    let src = s.path().join("a.txt");
    write(&src, b"new");
    let dst = s.path().join("out");
    write(&dst.join("a.txt"), b"old");
    let run = Run::new();
    run.go(std::slice::from_ref(&src), &dst, false, true, None);
    assert_eq!(run.error(), None);
    assert_eq!(read(&dst.join("a.txt")), b"old");
    assert_eq!(read(&dst.join("a (2).txt")), b"new");
}

#[test]
fn copy_into_same_folder_uses_copy_suffix() {
    let s = Scratch::new("same_folder_copy");
    let src = s.path().join("a.txt");
    write(&src, b"x");
    let run = Run::new();
    run.go(std::slice::from_ref(&src), s.path(), false, false, None);
    assert_eq!(run.error(), None);
    assert_eq!(read(&s.path().join("a - Copy.txt")), b"x");
    assert_eq!(read(&src), b"x");
}

#[test]
fn folder_into_itself_is_refused() {
    let s = Scratch::new("folder_into_itself");
    let a = s.path().join("a");
    write(&a.join("x.txt"), b"keep");
    let inner = a.join("inner");
    for is_move in [false, true] {
        let run = Run::new();
        run.go(std::slice::from_ref(&a), &inner, is_move, false, None);
        let err = run.error().expect("error expected");
        assert!(err.contains("into itself"), "{err}");
        assert!(!inner.exists());
        assert_eq!(read(&a.join("x.txt")), b"keep");
    }
}

/// The same through another name of the folder: a link further up, and the short name where the drive has them.
#[test]
fn folder_into_itself_is_refused_under_other_names() {
    let s = Scratch::new("folder_into_itself_link");
    let real = s.path().join("a long folder name");
    let a = real.join("a");
    write(&a.join("x.txt"), b"keep");
    let link = s.path().join("link");
    let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(&real).output().unwrap();
    assert!(made.status.success());
    let mut names = vec![link.join("a")];
    let mut b = [0u16; 600];
    let w: Vec<u16> = a.to_string_lossy().encode_utf16().chain([0]).collect();
    // SAFETY: both buffers live for the call.
    let n = unsafe { windows::Win32::Storage::FileSystem::GetShortPathNameW(windows::core::PCWSTR(w.as_ptr()), Some(&mut b)) };
    names.push(PathBuf::from(String::from_utf16_lossy(&b[..n as usize])));
    for other in names {
        let inner = other.join("new").join("inner");
        let run = Run::new();
        run.go(std::slice::from_ref(&a), &inner, false, false, None);
        assert!(run.error().is_some_and(|e| e.contains("into itself")), "{}", other.display());
        assert!(!a.join("new").exists());
    }
    let _ = std::fs::remove_dir(&link);
}

#[test]
fn folder_onto_itself_is_refused() {
    let s = Scratch::new("folder_onto_itself");
    let a = s.path().join("a");
    write(&a.join("x.txt"), b"keep");
    let run = Run::new();
    run.go(std::slice::from_ref(&a), &a, true, false, None);
    assert!(run.error().is_some());
    assert_eq!(read(&a.join("x.txt")), b"keep");
}

#[test]
fn is_into_self_cases() {
    let s = Scratch::new("is_into_self");
    let a = s.path().join("a");
    let b = a.join("b");
    let sibling = s.path().join("ab");
    std::fs::create_dir_all(&b).unwrap();
    std::fs::create_dir_all(&sibling).unwrap();
    assert!(is_into_self(&a, &b));
    assert!(is_into_self(&a, &a));
    assert!(!is_into_self(&b, &a));
    assert!(!is_into_self(&a, &sibling));
}

#[test]
fn cancel_halfway_leaves_no_partial_file() {
    let s = Scratch::new("cancel_half");
    let src = s.path().join("big.bin");
    write_pattern(&src, 200 * MB);
    let dst = s.path().join("out");
    let run = Run::new();
    let (cancel, live) = (Arc::clone(&run.cancelled), Arc::clone(&run.live));
    let watcher = std::thread::spawn(move || {
        // Bounded wait so a failed copy cannot hang the test.
        for _ in 0..10_000 {
            if live.load(Ordering::Relaxed) >= 8 * MB {
                cancel.store(true, Ordering::Relaxed);
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    run.go(std::slice::from_ref(&src), &dst, false, false, None);
    watcher.join().unwrap();
    let cancelled = run.snap.lock().unwrap().cancelled;
    if cancelled {
        assert!(!dst.join("big.bin").exists(), "partial copy left behind");
    } else {
        // The copy finished before the cancel landed; the file must then be complete.
        assert_eq!(std::fs::metadata(dst.join("big.bin")).unwrap().len(), 200 * MB);
    }
}

#[test]
fn cancel_while_replacing_keeps_old_file() {
    let s = Scratch::new("cancel_replace");
    let src = s.path().join("big.bin");
    write_pattern(&src, 200 * MB);
    let dst = s.path().join("out");
    std::fs::create_dir_all(&dst).unwrap();
    let old = dst.join("big.bin");
    std::fs::write(&old, b"OLD CONTENT").unwrap();
    let run = Run::new();
    let (cancel, live) = (Arc::clone(&run.cancelled), Arc::clone(&run.live));
    let watcher = std::thread::spawn(move || {
        for _ in 0..10_000 {
            if live.load(Ordering::Relaxed) >= 8 * MB {
                cancel.store(true, Ordering::Relaxed);
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    run.go(std::slice::from_ref(&src), &dst, false, false, None);
    watcher.join().unwrap();
    let cancelled = run.snap.lock().unwrap().cancelled;
    if cancelled {
        assert_eq!(std::fs::read(&old).unwrap(), b"OLD CONTENT", "old file was damaged");
    } else {
        assert_eq!(std::fs::metadata(&old).unwrap().len(), 200 * MB);
    }
    let leftovers: Vec<_> = std::fs::read_dir(&dst)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".aethertmp"))
        .collect();
    assert!(leftovers.is_empty(), "temporary file left behind: {leftovers:?}");
}

#[test]
fn copy_200mb_file_is_complete() {
    let s = Scratch::new("copy_200mb");
    let src = s.path().join("big.bin");
    write_pattern(&src, 200 * MB);
    let dst = s.path().join("out");
    let run = Run::new();
    run.go(std::slice::from_ref(&src), &dst, false, false, None);
    assert_eq!(run.error(), None);
    assert_eq!(std::fs::metadata(dst.join("big.bin")).unwrap().len(), 200 * MB);
    assert_eq!(run.snap.lock().unwrap().done_bytes, 200 * MB);
}

#[test]
fn thousand_small_files() {
    let s = Scratch::new("thousand_files");
    let src = s.path().join("many");
    for i in 0..1000 {
        write(&src.join(format!("f{i:04}.dat")), &[b'z'; 1024]);
    }
    let dst = s.path().join("out");
    let run = Run::new();
    run.go(std::slice::from_ref(&src), &dst, true, false, None);
    assert_eq!(run.error(), None);
    let copied = std::fs::read_dir(dst.join("many")).unwrap().count();
    assert_eq!(copied, 1000);
    let snap = run.snap.lock().unwrap();
    assert_eq!(snap.done_files, 1000);
    assert_eq!(snap.total_bytes, 1000 * 1024);
    drop(snap);
    assert!(!src.exists() || std::fs::read_dir(&src).unwrap().count() == 0);
}

#[test]
fn long_path_source_is_copied() {
    let s = Scratch::new("long_path");
    let mut deep = s.path().to_path_buf();
    for _ in 0..12 {
        deep = deep.join("segment_name_of_thirty_chars_");
    }
    write(&deep.join("file.txt"), b"deep");
    assert!(deep.join("file.txt").to_string_lossy().len() > 260);
    let dst = s.path().join("out");
    let run = Run::new();
    run.go(&[deep.join("file.txt")], &dst, false, false, None);
    assert_eq!(run.error(), None);
    assert_eq!(read(&dst.join("file.txt")), b"deep");
}

#[test]
fn junction_is_not_followed_on_move() {
    let s = Scratch::new("junction");
    let outside = s.path().join("outside");
    write(&outside.join("secret.txt"), b"do not touch");
    let tree = s.path().join("tree");
    write(&tree.join("keep.txt"), b"keep");
    let link = tree.join("link");
    let made = std::process::Command::new("cmd")
        .arg("/C")
        .arg("mklink")
        .arg("/J")
        .arg(&link)
        .arg(&outside)
        .status()
        .map(|st| st.success())
        .unwrap_or(false);
    if !made {
        eprintln!("junction could not be created; test skipped");
        return;
    }
    // Existing target folder forces the file-by-file path (a same-volume rename would keep the link intact).
    let dst = s.path().join("dest");
    std::fs::create_dir_all(dst.join("tree")).unwrap();
    let run = Run::new();
    run.go(std::slice::from_ref(&tree), &dst, true, false, None);
    assert_eq!(read(&outside.join("secret.txt")), b"do not touch");
    assert!(!dst.join("tree").join("link").join("secret.txt").exists());
    assert_eq!(read(&dst.join("tree").join("keep.txt")), b"keep");
    assert!(run.error().is_some_and(|e| e.contains("junction")));
}

#[test]
fn undo_journal_only_when_given() {
    let s = Scratch::new("undo_journal");
    let src = s.path().join("a.txt");
    write(&src, b"u");
    let dst = s.path().join("out");
    let journal = s.path().join("copy-undo.txt");
    let run = Run::new();
    run.go(std::slice::from_ref(&src), &dst, false, false, None);
    assert!(!journal.exists());
    let run = Run::new();
    run.go(std::slice::from_ref(&src), &dst, false, true, Some(&journal));
    let text = String::from_utf8(read(&journal)).unwrap();
    assert!(text.starts_with("OP\t"), "{text}");
    assert!(text.contains("\tcopy\n"));
    assert!(text.contains("ITEM\t"));
}

/// A move that fails half way must still journal the items that really moved, so Ctrl+Z can restore them.
#[test]
fn failed_move_journals_moved_items() {
    let s = Scratch::new("undo_journal_partial");
    let a = s.path().join("a.txt");
    let missing = s.path().join("missing.txt");
    let b = s.path().join("b.txt");
    write(&a, b"a");
    write(&b, b"b");
    let dst = s.path().join("out");
    let journal = s.path().join("copy-undo.txt");
    let run = Run::new();
    run.go(&[a.clone(), missing.clone(), b.clone()], &dst, true, false, Some(&journal));
    assert!(dst.join("a.txt").exists());
    assert!(dst.join("b.txt").exists());
    assert!(!a.exists() && !b.exists());
    let text = String::from_utf8(read(&journal)).unwrap();
    assert!(text.contains("\tmove\n"), "{text}");
    assert!(text.contains(&format!("ITEM\t{}\t{}", a.display(), dst.join("a.txt").display())), "{text}");
    assert!(text.contains(&format!("ITEM\t{}\t{}", b.display(), dst.join("b.txt").display())), "{text}");
    assert!(!text.contains("missing.txt"), "{text}");
}

/// Writes `len` bytes in 1 MB chunks so the test never holds the whole file in memory.
fn write_pattern(path: &Path, len: u64) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create parent");
    }
    let mut f = std::fs::File::create(path).expect("create file");
    let chunk = vec![0xABu8; MB as usize];
    let mut left = len;
    while left > 0 {
        let n = left.min(MB) as usize;
        f.write_all(&chunk[..n]).expect("write chunk");
        left -= n as u64;
    }
}

/// Opens `p` so that nobody else can read, write or delete it.
fn lock(p: &Path) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().read(true).write(true).share_mode(0).open(p).expect("lock file")
}

/// Runs a transfer and answers each question with `f`.
fn ask_run(src: &[PathBuf], dst: &Path, is_move: bool, f: &mut dyn FnMut(Question) -> Answer) -> Run {
    let r = Run::new();
    run_transfer_asking(src, dst, is_move, false, &r.paused, &r.cancelled, &r.live, &r.snap, None, f);
    r
}

#[test]
fn locked_file_is_asked_about_and_retried() {
    let s = Scratch::new("locked_retry");
    let (a, b) = (s.path().join("a.txt"), s.path().join("b.txt"));
    write(&a, b"alpha");
    write(&b, b"beta");
    let mut held = Some(lock(&a));
    let dst = s.path().join("out");
    let mut asked = 0;
    let r = ask_run(&[a.clone(), b.clone()], &dst, false, &mut |q| {
        let Question::Item(p) = q else { panic!("nothing should be left at the end") };
        asked += 1;
        assert_eq!(p.path, a);
        assert!(p.code == 32, "{p:?}");
        assert!(p.reason.contains("using it"), "{}", p.reason);
        held = None; // the other program lets go
        Answer::Retry
    });
    assert_eq!(asked, 1);
    assert_eq!(read(&dst.join("a.txt")), b"alpha");
    assert_eq!(read(&dst.join("b.txt")), b"beta");
    assert_eq!(r.error(), None);
    let snap = r.snap.lock().unwrap();
    assert!(snap.finished && snap.failed.is_empty());
    assert_eq!((snap.done_files, snap.total_files), (2, 2));
}

#[test]
fn skipped_items_are_listed_and_can_be_tried_again() {
    let s = Scratch::new("locked_skip");
    let files: Vec<PathBuf> = (0..4).map(|i| s.path().join(format!("{i}.txt"))).collect();
    for f in &files {
        write(f, b"data");
    }
    let mut held = vec![lock(&files[1]), lock(&files[2])];
    let dst = s.path().join("out");
    let (mut items, mut lists) = (0, 0);
    let r = ask_run(&files, &dst, true, &mut |q| match q {
        Question::Item(_) => {
            items += 1;
            Answer::SkipAll // one question is enough
        }
        Question::Summary(l) => {
            lists += 1;
            assert_eq!(l.len(), 2);
            assert!(files[1].exists() && files[2].exists(), "originals stay");
            held.clear();
            Answer::Retry
        }
    });
    assert_eq!((items, lists), (1, 1));
    for f in &files {
        assert!(!f.exists() && dst.join(f.file_name().unwrap()).exists(), "{f:?}");
    }
    assert_eq!(r.error(), None);
}

#[test]
fn leaving_items_out_reports_them_and_keeps_the_source_folder() {
    let s = Scratch::new("locked_leave");
    let dir = s.path().join("album");
    write(&dir.join("one.jpg"), b"1");
    write(&dir.join("sub").join("two.jpg"), b"2");
    let _held = lock(&dir.join("sub").join("two.jpg"));
    let dst = s.path().join("out");
    write(&dst.join("album").join("one.jpg"), b"old"); // forces a file-by-file move
    let r = ask_run(std::slice::from_ref(&dir), &dst, true, &mut |_| Answer::Skip);
    assert!(dir.join("sub").join("two.jpg").exists(), "never delete what was not moved");
    assert_eq!(read(&dst.join("album").join("one.jpg")), b"1");
    let snap = r.snap.lock().unwrap();
    assert_eq!(snap.failed.len(), 1);
    assert!(snap.error.as_ref().unwrap().contains("two.jpg"));
    assert!(!dst.join("album").join("sub").read_dir().unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains("aethertmp")));
}

#[test]
fn cancel_from_a_question_stops_everything() {
    let s = Scratch::new("locked_cancel");
    let (a, b) = (s.path().join("a.txt"), s.path().join("b.txt"));
    write(&a, b"a");
    write(&b, b"b");
    let _held = lock(&a);
    let dst = s.path().join("out");
    let r = ask_run(&[a, b], &dst, false, &mut |_| Answer::Cancel);
    assert!(r.snap.lock().unwrap().cancelled);
    assert!(!dst.join("b.txt").exists());
    assert_eq!(dst.read_dir().unwrap().count(), 0, "no partial files");
}

#[test]
fn a_vanished_item_is_reported() {
    let s = Scratch::new("vanished");
    let gone = s.path().join("gone.txt");
    let r = Run::new();
    r.go(std::slice::from_ref(&gone), &s.path().join("out"), false, false, None);
    let e = r.error().expect("an error");
    assert!(e.contains("gone.txt") && e.contains(describe(2)), "{e}");
}
