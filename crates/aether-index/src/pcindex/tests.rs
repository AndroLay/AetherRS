//! Tests of the index with real folders.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::*;
use crate::rules::Rules;

struct Tmp(PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn setup(name: &str) -> (Tmp, Vec<String>) {
    let d = std::env::temp_dir().join(format!("aether-pcindex-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("Photos\\2025 Bali")).unwrap();
    std::fs::create_dir_all(d.join("Work\\node_modules\\x")).unwrap();
    std::fs::create_dir_all(d.join("Work\\target")).unwrap();
    for (f, n) in [("Photos\\2025 Bali\\beach.jpg", 5000), ("Photos\\Beach list.txt", 10), ("Work\\report final.docx", 3000), ("Work\\target\\report.o", 1), ("Work\\node_modules\\x\\report.js", 1), ("R\u{e9}sum\u{e9}.pdf", 7)] {
        std::fs::write(d.join(f), vec![0u8; n]).unwrap();
    }
    let root = d.to_string_lossy().into_owned();
    (Tmp(d), vec![root])
}

fn find(i: &Index, q: &str) -> Vec<String> {
    let h = i.find(&Ask::new(&Query::parse(q), 50, Instant::now() + Duration::from_secs(5)));
    assert_eq!(h.total, h.items.len());
    h.items.iter().map(|&it| i.name(it).to_string()).collect()
}

#[test]
fn a_search_nobody_waits_for_ends() {
    let (_d, roots) = setup("stopped");
    let i = Index::build(&roots, &Rules::default(), false);
    let q = Query::parse("report");
    let h = i.find(&Ask { stopped: &|| true, ..Ask::new(&q, 50, Instant::now() + Duration::from_secs(5)) });
    assert!(h.items.is_empty() && h.total == 0 && !h.complete);
}

/// Every path the index has, sorted.
fn all(i: &Index) -> Vec<String> {
    let h = i.find(&Ask::new(&Query::default(), 10_000, Instant::now()));
    let mut v: Vec<String> = h.items.iter().map(|&it| format!("{} {}", i.path(it).display(), i.size(it))).collect();
    v.sort();
    v
}

#[test]
fn finds_by_name_path_and_kind() {
    let (_t, roots) = setup("find");
    let i = Index::build(&roots, &Rules::default(), false);
    assert!(i.sound());
    assert_eq!(find(&i, "beach"), ["beach.jpg", "Beach list.txt"]);
    assert_eq!(find(&i, "report"), ["report final.docx", "report.o"], "build output last, packages left out");
    assert_eq!(find(&i, "bali beach"), ["beach.jpg"], "one word in the folder, one in the name");
    assert_eq!(find(&i, "resume"), ["R\u{e9}sum\u{e9}.pdf"]);
    assert_eq!(find(&i, "ext:jpg"), ["beach.jpg"]);
    assert_eq!(find(&i, "size:>2kb size:<4kb"), ["report final.docx"]);
    assert_eq!(find(&i, "beach -jpg"), ["Beach list.txt"]);
    assert_eq!(find(&i, "in:photos ext:txt"), ["Beach list.txt"]);
    assert_eq!(find(&i, "type:folder bali"), ["2025 Bali"]);
    assert_eq!(find(&i, "\"2025 bali\" type:file"), ["beach.jpg"]);
    assert_eq!(find(&i, "ext:txt modified:today"), ["Beach list.txt"]);
    let photos = i.dir_of(&Path::new(&roots[0]).join("PHOTOS")).unwrap();
    let h = i.find(&Ask {
        keep: &|_, d| !d,
        under: &[photos],
        sort: Sort::Size(false),
        ..Ask::new(&Query::parse("e"), 10, Instant::now())
    });
    assert_eq!(h.items.iter().map(|&x| i.name(x)).collect::<Vec<_>>(), ["beach.jpg", "Beach list.txt"]);
    assert_eq!(i.dir_of(Path::new("Q:\\none")), None);
}

/// The same changes seen through the journal (when the drive has one) and without it. The folders' dates show them too.
#[test]
fn changes_are_picked_up() {
    for journal in [true, false] {
        let (t, roots) = setup(if journal { "usn" } else { "date" });
        let mut i = Index::build(&roots, &Rules::default(), false);
        if !journal {
            i.drives.iter_mut().for_each(|d| d.journal = 0);
        }
        let d = &t.0;
        std::thread::sleep(Duration::from_millis(30));
        std::fs::write(d.join("Work\\new.txt"), b"abc").unwrap();
        std::fs::remove_file(d.join("Photos\\Beach list.txt")).unwrap();
        std::fs::rename(d.join("Photos\\2025 Bali"), d.join("Photos\\Bali trip")).unwrap();
        std::fs::create_dir_all(d.join("Deep\\er\\est")).unwrap();
        std::fs::write(d.join("Deep\\er\\est\\treasure.txt"), b"x").unwrap();
        std::fs::rename(d.join("Work\\target"), d.join("Deep\\moved")).unwrap();
        let everything: Vec<u32> = (0..i.dirs.len() as u32).collect();
        let dated: Vec<u32> = i.with_another_date(&everything, 2);
        for changed in ["", "Work", "Photos", "Photos\\2025 Bali"] {
            assert!(dated.contains(&i.dir_of(&d.join(changed)).unwrap()), "{changed}");
        }
        let n = i.refresh(&roots, &Rules::default(), false).expect("changes seen");
        assert!(n.sound());
        assert_eq!(all(&n), all(&Index::build(&roots, &Rules::default(), false)), "journal {journal}");
        assert_eq!(find(&n, "treasure"), ["treasure.txt"]);
        assert_eq!(find(&n, "trip"), ["Bali trip", "beach.jpg"]);
        // and a folder deleted with everything in it
        let mut n = n;
        if !journal {
            n.drives.iter_mut().for_each(|d| d.journal = 0);
        }
        std::thread::sleep(Duration::from_millis(30));
        std::fs::remove_dir_all(d.join("Deep")).unwrap();
        let m = n.refresh(&roots, &Rules::default(), false).unwrap();
        assert_eq!(all(&m), all(&Index::build(&roots, &Rules::default(), false)));
    }
}

#[test]
fn saved_and_loaded() {
    let (t, roots) = setup("save");
    let i = Index::build(&roots, &Rules::default(), false);
    let f = t.0.join("x.idx");
    i.save(&f).unwrap();
    let j = Index::load(&f).unwrap();
    assert_eq!((all(&i), &i.drives), (all(&j), &j.drives));
    // Damaged files are refused, never followed. While a list is open, nobody can write to its file.
    assert!(std::fs::write(&f, b"x").is_err());
    let good = std::fs::read(&f).unwrap();
    drop(j);
    for at in (0..good.len()).step_by(7) {
        let mut b = good.clone();
        b[at] ^= 0x5A;
        std::fs::write(&f, &b).unwrap();
        if let Some(k) = Index::load(&f) {
            let _ = all(&k);
        }
    }
    std::fs::write(&f, &good[..good.len() - 3]).unwrap();
    assert!(Index::load(&f).is_none());
}

/// Writing to a file without making it larger shows in no folder, only in the journal.
#[test]
fn a_changed_file_has_its_new_date() {
    use std::os::windows::fs::FileTimesExt;
    let (t, roots) = setup("dates");
    let file = t.0.join("Photos\\2025 Bali\\beach.jpg");
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(40 * 86_400);
    let set = |when| {
        let times = std::fs::FileTimes::new().set_modified(when).set_created(when);
        std::fs::File::options().write(true).open(&file).unwrap().set_times(times).unwrap();
    };
    set(long_ago);
    let i = Index::build(&roots, &Rules::default(), false);
    assert_eq!(find(&i, "beach modified:month"), ["Beach list.txt"]);
    assert_eq!(find(&i, "beach modified:year"), ["beach.jpg", "Beach list.txt"]);
    set(std::time::SystemTime::now());
    if i.drives[0].journal == 0 {
        assert_eq!(find(&i, "beach modified:month").len(), 2, "the disk is asked");
    } else {
        assert_eq!(find(&i.refresh(&roots, &Rules::default(), false).unwrap(), "beach modified:month"), ["beach.jpg", "Beach list.txt"]);
    }
}

/// An up-to-date list still uses the names on disk, and is saved without what is no longer there.
#[test]
fn changes_are_put_on_top_of_a_saved_list() {
    let (t, roots) = setup("top");
    let kept = t.0.join("kept");
    let old = store::keep(&kept, Index::build(&roots, &Rules::default(), false));
    assert_eq!((old.changed(), old.more.pool.len()), (0, 0));
    std::thread::sleep(Duration::from_millis(30));
    std::fs::write(t.0.join("Work\\new.txt"), b"abc").unwrap();
    std::fs::rename(t.0.join("Photos"), t.0.join("Pictures")).unwrap();
    let new = old.refresh(&roots, &Rules::default(), false).unwrap();
    assert!(new.sound() && Arc::ptr_eq(&new.base, &old.base));
    assert!(new.changed() > 0 && new.changed() < new.dirs.len(), "only what changed is in memory");
    std::thread::sleep(Duration::from_millis(30));
    std::fs::write(t.0.join("Pictures\\more.txt"), b"abc").unwrap();
    let new = new.refresh(&roots, &Rules::default(), false).unwrap();
    assert!(new.sound());
    let want = all(&new);
    assert_eq!(find(&new, "more"), ["more.txt"]);
    assert_eq!(find(&new, "beach"), ["beach.jpg", "Beach list.txt"]);
    let new = store::keep(&kept, new);
    assert_eq!((all(&new), new.changed()), (want, 0));
    drop(old);
    assert_eq!(store::lists(&kept, "names").first().map(|l| l.0), Some(2));
    // A damaged newest list doesn't hide the one before it.
    std::fs::write(kept.join("names-3.idx"), b"AEPCIX03").unwrap();
    assert_eq!(all(&store::newest(&kept, "names", Index::load).unwrap()), all(&new));
}

#[test]
fn lists_are_numbered() {
    for (name, want) in [("names.idx", Some(0)), ("names-12.idx", Some(12)), ("names-.idx", None), ("names-1.tmp4", None), ("search.idx", None)] {
        assert_eq!(store::number(name, "names"), want, "{name}");
    }
}

#[test]
fn sizes_survive_packing() {
    for n in [0u64, 1, 0x7FFF_FFFF, 5 << 30, 1 << 40] {
        assert_eq!(unpack_size(pack_size(n)), n);
    }
}

/// Times on the whole PC: `cargo test --release -- --ignored pc_times --nocapture`.
#[test]
#[ignore]
fn pc_times() {
    let roots: Vec<String> = crate::live::fixed_drive_letters().iter().map(|l| format!("{l}:")).collect();
    let f = std::env::temp_dir().join("aether-pc-times.idx");
    let ms = |t: Instant| t.elapsed().as_millis();
    let t = Instant::now();
    let i = Index::build(&roots, &Rules::default(), false);
    println!("build {} ms: {} folders, {} files", ms(t), i.dirs.len(), i.count);
    let t = Instant::now();
    i.save(&f).unwrap();
    println!("save {} ms, {} MB", ms(t), std::fs::metadata(&f).unwrap().len() >> 20);
    for _ in 0..2 {
        let t = Instant::now();
        let i = Index::load(&f).unwrap();
        println!("load {} ms", ms(t));
        let t = Instant::now();
        let r = i.refresh(&roots, &Rules::default(), false);
        println!("refresh {} ms, {:?} folders", ms(t), r.as_ref().map(Index::changed));
        let i = r.unwrap_or(i);
        for q in ["aether", "invoice", "report 2025", "ext:pdf", "size:>1gb", "zzqqxx"] {
            let t = Instant::now();
            let h = i.find(&Ask::new(&Query::parse(q), 25, Instant::now() + Duration::from_secs(5)));
            println!("  {q:<12} {} ms, {} found", ms(t), h.total);
        }
    }
    // What takes the most room: files below each folder name.
    let mut below: HashMap<String, usize> = HashMap::new();
    for d in i.dirs.iter() {
        let mut seen = HashSet::new();
        let (mut at, n) = (d, d.count as usize);
        loop {
            let name = i.dir_name(at).to_lowercase();
            if seen.insert(name.clone()) {
                *below.entry(name).or_default() += n;
            }
            if at.parent == NONE {
                break;
            }
            at = &i.dirs[at.parent as usize];
        }
    }
    let mut below: Vec<_> = below.into_iter().collect();
    below.sort_by_key(|b| std::cmp::Reverse(b.1));
    println!("{:?}", &below[..below.len().min(60)]);
    let _ = std::fs::remove_file(&f);
}
