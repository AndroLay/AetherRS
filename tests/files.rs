//! Tests of the file index: format, skipped entries, ranking, duplicate roots, short parent names, lower case, broken
//! indexes, build + search, and the depth limit.

use std::ffi::c_void;
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::sync::atomic::AtomicI32;

use windows::Win32::Foundation::HANDLE;

use aether_rs::files::model::{
    w12_file_skip_entry, w12_fx_build, w12_fx_close, w12_fx_dedupe_roots, w12_fx_open, w12_fx_path,
    w12_fx_rank_bonus, w12_fx_search, w12_fx_short_parent, W12FxBuildStats, W12FxEntry, W12FxHeader,
    W12FxView, W12FX_DIR, W12FX_RECENT, W12FX_ROOT,
};
use aether_rs::search::{w12_search_lower_into, w12_search_make_query, W12SearchHit, W12SearchQuery};

/// On failure it prints `FAIL: <expression>` to stderr and leaves the test function with `false`.
macro_rules! check {
    ($c:expr) => {
        if !($c) {
            eprintln!("FAIL: {}", stringify!($c));
            return false;
        }
    };
}

const H: u64 = 36_000_000_000; // 1 hour in FILETIME units (100 ns)
const D: u64 = 864_000_000_000; // 1 day
const NOW: u64 = 1000 * D;
const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
/// Fills an `W12FxView` with fake handles that aren't null.
const POISON: usize = usize::from_ne_bytes([0xAB; std::mem::size_of::<usize>()]);

/// The length of a UTF-16 string up to its first NUL, or of the buffer when there is none.
fn wide_len(buf: &[u16]) -> usize {
    buf.iter().position(|&c| c == 0).unwrap_or(buf.len())
}

/// A UTF-16 buffer up to its first NUL as a `String`.
fn wide_str(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..wide_len(buf)])
}

/// The temporary folder without a final '\'.
fn temp_dir_str() -> String {
    std::env::temp_dir().to_string_lossy().trim_end_matches('\\').to_string()
}

/// A name of 30 characters: "layer_NN_" filled up with 'x'.
fn make_long_name(level: i32) -> String {
    let mut s = format!("layer_{level:02}_");
    while s.len() < 30 {
        s.push('x');
    }
    s
}

/// An empty file made with CREATE_NEW; `attrs` != 0 is set when it is made.
fn touch_file(path: &str, attrs: u32) -> bool {
    let mut opt = std::fs::OpenOptions::new();
    opt.write(true).create_new(true);
    if attrs != 0 {
        opt.attributes(attrs);
    }
    opt.open(path).is_ok()
}

/// The test tree; `long_root` starts with `\\?\`.
fn build_tree(long_root: &str) -> bool {
    let docs = format!("{long_root}\\Docs");
    check!(std::fs::create_dir(long_root).is_ok()); // the root of the test; has never existed before
    check!(std::fs::create_dir(&docs).is_ok());
    check!(touch_file(&format!("{docs}\\Report Final.docx"), 0));
    check!(std::fs::create_dir(format!("{docs}\\Project")).is_ok());
    check!(touch_file(&format!("{docs}\\Project\\budget.xlsx"), 0));
    check!(std::fs::create_dir(format!("{docs}\\node_modules")).is_ok());
    check!(touch_file(&format!("{docs}\\node_modules\\x.js"), 0));
    check!(std::fs::create_dir(format!("{docs}\\.git")).is_ok());
    check!(touch_file(&format!("{docs}\\.git\\config"), 0));
    check!(touch_file(&format!("{docs}\\secret.txt"), FILE_ATTRIBUTE_HIDDEN));
    check!(touch_file(&format!("{docs}\\\u{00dc}n\u{00ef}code \u{00e4}.txt"), 0));
    check!(touch_file(&format!("{docs}\\~$locked.docx"), 0));
    let mut p = docs.clone();
    for i in 0..9 {
        p = format!("{p}\\{}", make_long_name(i));
        check!(std::fs::create_dir(&p).is_ok());
    }
    check!(touch_file(&format!("{p}\\inside.txt"), 0));
    true
}

/// An empty view for `w12_fx_open` (`W12FxView` has no Default).
fn empty_view() -> W12FxView {
    W12FxView {
        file: HANDLE(std::ptr::null_mut()),
        map: HANDLE(std::ptr::null_mut()),
        h: std::ptr::null(),
        e: std::ptr::null(),
        pool: std::ptr::null(),
    }
}

/// The number of results, at most 64.
fn count(v: &W12FxView, q: &str) -> i32 {
    let mut query = W12SearchQuery::default();
    w12_search_make_query(q, &mut query);
    let mut hits = [W12SearchHit::default(); 64];
    w12_fx_search(v, &query, NOW, &mut hits)
}

/// The path of the best result for `q`.
fn top_path(v: &W12FxView, q: &str, out: &mut [u16]) -> bool {
    let mut query = W12SearchQuery::default();
    w12_search_make_query(q, &mut query);
    let mut hits = [W12SearchHit::default(); 64];
    let n = w12_fx_search(v, &query, NOW, &mut hits);
    n > 0 && w12_fx_path(v, hits[0].reference as u32, out) > 0
}

/// Checks the index that was built.
fn check_index(v: &W12FxView, root: &str) -> bool {
    let mut path = [0u16; 4096];
    let expect: Vec<u16> = format!("{root}\\Docs\\Report Final.docx").encode_utf16().collect();
    check!(top_path(v, "report", &mut path));
    check!(path[..wide_len(&path)] == expect[..]);
    check!(count(v, "w12fx") == 0); // a root is never a result
    check!(count(v, "x.js") == 0); // node_modules is skipped
    check!(count(v, "config") == 0); // .git is skipped
    check!(count(v, "secret") == 0); // HIDDEN is skipped
    check!(count(v, "locked") == 0); // ~$ is skipped
    check!(count(v, "\u{00e4}") >= 1); // accents are ignored both ways, like Windows search, so plain "a" matches too
    check!(count(v, "budget") == 1);
    check!(count(v, "project") == 1); // folders are indexed too
    check!(count(v, "inside") == 1);
    check!(top_path(v, "inside", &mut path));
    check!(wide_len(&path) > 260); // a path longer than 260 characters
    true
}

/// Builds an index of the test tree, opens and checks it.
fn run_index_check(root: &str, long_root: &str, idx: &str) -> bool {
    let mut st = W12FxBuildStats::default();
    let cancel = AtomicI32::new(0);
    check!(build_tree(long_root));
    check!(w12_fx_build(&[Some(root)], None, idx, Some(&cancel), Some(&mut st)));
    check!(!st.truncated);
    let mut v = empty_view();
    check!(w12_fx_open(idx, &mut v));
    let ok = check_index(&v, root);
    w12_fx_close(&mut v);
    ok
}

/// The sizes of the structs and the constants of the format.
fn test_format_sizes() -> bool {
    check!(std::mem::size_of::<W12FxHeader>() == 32);
    check!(std::mem::size_of::<W12FxEntry>() == 24);
    check!(W12FX_DIR == 1 && W12FX_ROOT == 2 && W12FX_RECENT == 4);
    true
}

/// Which folder entries are skipped.
fn test_skip_entry() -> bool {
    check!(w12_file_skip_entry(Some("j"), 0x410, 0xA000_0003, true)); // junction
    check!(!w12_file_skip_entry(Some("c.pdf"), 0x400400, 0x9000_001A, false)); // a cloud file is still indexed
    check!(w12_file_skip_entry(Some("."), 0x10, 0, true));
    check!(w12_file_skip_entry(Some(".."), 0x10, 0, true));
    check!(w12_file_skip_entry(Some("NODE_MODULES"), 0x10, 0, true));
    check!(w12_file_skip_entry(Some(".git"), 0x10, 0, true));
    check!(w12_file_skip_entry(Some("secret.txt"), 0x2, 0, false)); // HIDDEN
    check!(w12_file_skip_entry(Some("~$locked.docx"), 0x20, 0, false));
    check!(w12_file_skip_entry(Some("download.tmp"), 0x20, 0, false));
    check!(!w12_file_skip_entry(Some("Report Final.docx"), 0x20, 0, false));
    true
}

/// Ranking bonus by age, folder, and the mark for new files.
fn test_rank_bonus() -> bool {
    check!(w12_fx_rank_bonus(NOW - H, NOW, 0) == -80);
    check!(w12_fx_rank_bonus(NOW - 10 * D, NOW, W12FX_DIR) == -90);
    check!(w12_fx_rank_bonus(NOW - 2 * D, NOW, W12FX_RECENT) == -35);
    check!(w12_fx_rank_bonus(NOW + D, NOW, 0) == -80); // an mtime in the future counts as new
    check!(w12_fx_rank_bonus(NOW - 40 * D, NOW, 0) == -120);
    true
}

/// Duplicate roots: parent/child and the same path in another case.
fn test_dedupe_roots() -> bool {
    let mut r: Vec<String> = [
        "C:\\U\\a\\OneDrive",
        "C:\\U\\a\\OneDrive\\Documents",
        "C:\\U\\a\\Desktop",
        "c:\\u\\a\\desktop\\",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    check!(w12_fx_dedupe_roots(&mut r) == 2);
    check!(r.first().map(String::as_str) == Some("C:\\U\\a\\OneDrive"));
    check!(r.get(1).map(String::as_str) == Some("C:\\U\\a\\Desktop"));
    let mut s: Vec<String> = vec!["C:\\U\\a\\One".to_string(), "C:\\U\\a\\OneDrive".to_string()];
    check!(w12_fx_dedupe_roots(&mut s) == 2);
    true
}

/// The parent folder relative to the profile.
fn test_short_parent() -> bool {
    let mut out = [0u16; 260];
    w12_fx_short_parent(Some("C:\\Users\\u\\Documents\\Project\\a.xlsx"), Some("C:\\Users\\u"), &mut out);
    check!(wide_str(&out) == "Documents\\Project");
    w12_fx_short_parent(Some("E:\\Data\\b.txt"), Some("C:\\Users\\u"), &mut out);
    check!(wide_str(&out) == "E:\\Data");
    true
}

/// Lower case into a limited buffer.
fn test_lower_into() -> bool {
    let mut buf = [0u16; 8];
    w12_search_lower_into("ABC\u{00c4}DEF", &mut buf, 7);
    check!(wide_str(&buf) == "abc\u{00e4}def");
    w12_search_lower_into("ABCDEF", &mut buf, 3); // limited to n characters
    check!(wide_str(&buf) == "abc");
    true
}

/// A broken index (cut header) has to be refused with every handle cleared.
fn test_broken_index_rejected() -> bool {
    const JUNK: &[u8; 16] = b"WFX1-dipotong\0\0\0"; // the 32 B header is cut
    check!(std::env::temp_dir().is_dir()); // GetTempPathW > 0
    let tmp = temp_dir_str();
    let bad = format!("{tmp}\\w12fx_bad.idx");
    let created = std::fs::File::create(&bad);
    check!(created.is_ok());
    let Ok(mut f) = created else {
        return false;
    };
    let wrote = f.write_all(JUNK).is_ok();
    drop(f);
    check!(wrote);
    // every handle starts with a pattern that isn't null
    let mut v = W12FxView {
        file: HANDLE(POISON as *mut c_void),
        map: HANDLE(POISON as *mut c_void),
        h: POISON as *const W12FxHeader,
        e: POISON as *const W12FxEntry,
        pool: POISON as *const u16,
    };
    let opened = w12_fx_open(&bad, &mut v);
    let _ = std::fs::remove_file(&bad); // delete our own test file
    check!(!opened);
    check!(v.h.is_null() && v.e.is_null() && v.pool.is_null() && v.file.0.is_null() && v.map.0.is_null());
    true
}

/// Builds an index of the test tree and searches it.
fn test_build_and_search() -> bool {
    check!(std::env::temp_dir().is_dir()); // GetTempPathW > 0
    let tmp = temp_dir_str();
    let root = format!("{tmp}\\w12fx_test");
    let idx = format!("{tmp}\\w12fx_test.idx");
    let long_root = format!("\\\\?\\{root}");
    let _ = std::fs::remove_dir_all(&long_root); // remove the test tree
    let _ = std::fs::remove_file(&idx); // delete the index file
    let ok = run_index_check(&root, &long_root, &idx);
    let _ = std::fs::remove_dir_all(&long_root);
    let _ = std::fs::remove_file(&idx);
    ok
}

/// The depth limit: a file at depth 16 is indexed, one at depth 17 isn't.
fn test_depth_limit() -> bool {
    check!(std::env::temp_dir().is_dir()); // GetTempPathW > 0
    let tmp = temp_dir_str();
    let root = format!("{tmp}\\w12fx_depth");
    let idx = format!("{tmp}\\w12fx_depth.idx");
    let long_root = format!("\\\\?\\{root}");
    let _ = std::fs::remove_dir_all(&long_root); // remove the test tree
    let _ = std::fs::remove_file(&idx); // delete the index file
    check!(std::fs::create_dir(&long_root).is_ok());
    let mut p = long_root.clone();
    for level in 1..=16 {
        let next = format!("{p}\\L{level}");
        check!(std::fs::create_dir(&next).is_ok());
        p = next;
        if level == 15 {
            check!(touch_file(&format!("{p}\\depth16.txt"), 0));
        }
        if level == 16 {
            check!(touch_file(&format!("{p}\\depth17.txt"), 0));
        }
    }
    let roots = [Some(root.as_str())];
    let mut st = W12FxBuildStats::default();
    let cancel = AtomicI32::new(0);
    check!(w12_fx_build(&roots, None, &idx, Some(&cancel), Some(&mut st)));
    let mut v = empty_view();
    check!(w12_fx_open(&idx, &mut v));
    let in16 = count(&v, "depth16");
    let in17 = count(&v, "depth17");
    w12_fx_close(&mut v);
    let _ = std::fs::remove_dir_all(&long_root);
    let _ = std::fs::remove_file(&idx);
    check!(in16 == 1); // depth 16 is indexed
    check!(in17 == 0); // depth 17 is not indexed
    true
}

/// The tests run in this order; the first failure stops them.
#[test]
fn file_index_works() {
    assert!(
        test_format_sizes()
            && test_skip_entry()
            && test_rank_bonus()
            && test_dedupe_roots()
            && test_short_parent()
            && test_lower_into()
            && test_broken_index_rejected()
            && test_build_and_search()
            && test_depth_limit(),
        "one of the checks failed (see the FAIL line above)"
    );
}

/// Accents match both ways in the file index, which stores names with their accents.
#[test]
fn accented_file_names_are_found() {
    let base = std::env::temp_dir().join(format!("w12fx_accents_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    std::fs::write(base.join("Résumé Andréa.txt"), "x").unwrap();
    let idx = std::env::temp_dir().join(format!("w12fx_accents_{}.idx", std::process::id()));
    let idx = idx.to_string_lossy().into_owned();
    let cancel = AtomicI32::new(0);
    let mut st = W12FxBuildStats::default();
    let root = base.to_string_lossy().into_owned();
    assert!(w12_fx_build(&[Some(root.as_str())], None, &idx, Some(&cancel), Some(&mut st)));
    let mut v = empty_view();
    assert!(w12_fx_open(&idx, &mut v));
    let found = [count(&v, "résumé"), count(&v, "resume"), count(&v, "ANDREA"), count(&v, "zzz")];
    w12_fx_close(&mut v);
    let _ = std::fs::remove_dir_all(&base);
    let _ = std::fs::remove_file(&idx);
    assert_eq!(found, [1, 1, 1, 0]);
}
