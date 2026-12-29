//! The disk map of Disk Cleanup (src/cleanup/map.rs).

use aether_rs::cleanup::map::*;

fn area(b: &Area) -> f32 {
    (b[2] - b[0]) * (b[3] - b[1])
}

#[test]
fn boxes_fill_the_room_by_size() {
    let sizes = [600u64, 600, 400, 300, 200, 200, 100];
    let r = [10.0, 20.0, 610.0, 420.0];
    let b = boxes(&sizes, r);
    assert_eq!(b.len(), sizes.len());
    let unit = 600.0 * 400.0 / 2400.0;
    for (s, b) in sizes.iter().zip(&b) {
        assert!((area(b) - *s as f32 * unit).abs() < 30.0, "{s}: {b:?}");
        assert!(b[0] >= 9.9 && b[1] >= 19.9 && b[2] <= 610.1 && b[3] <= 420.1);
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        assert!(w.max(h) / w.min(h) < 4.0, "too thin: {b:?}");
    }
    for i in 0..b.len() {
        for j in i + 1..b.len() {
            let (x, y) = (b[i][2].min(b[j][2]) - b[i][0].max(b[j][0]), b[i][3].min(b[j][3]) - b[i][1].max(b[j][1]));
            assert!(x < 0.1 || y < 0.1, "{i} and {j} overlap");
        }
    }
}

#[test]
fn odd_sizes_do_no_harm() {
    assert!(boxes(&[], [0.0, 0.0, 10.0, 10.0]).is_empty());
    assert_eq!(boxes(&[0, 0], [0.0, 0.0, 10.0, 10.0]).len(), 2);
    assert_eq!(boxes(&[5], [0.0, 0.0, 10.0, 10.0]), [[0.0, 0.0, 10.0, 10.0]]);
    assert_eq!(boxes(&[5, 0], [0.0, 0.0, 10.0, 10.0]).len(), 2);
    assert_eq!(boxes(&[5, 3], [0.0, 0.0, 0.0, 10.0]).len(), 2);
    assert!(boxes(&[u64::MAX / 2, 1], [0.0, 0.0, 10.0, 10.0]).iter().flatten().all(|v| v.is_finite()));
}

#[test]
fn a_folder_is_read_with_everything_below_it() {
    let d = std::env::temp_dir().join(format!("aether-map-{}", std::process::id()));
    std::fs::create_dir_all(d.join("big/deep")).unwrap();
    std::fs::create_dir_all(d.join("small")).unwrap();
    std::fs::write(d.join("big/a.bin"), vec![0u8; 4000]).unwrap();
    std::fs::write(d.join("big/deep/b.bin"), vec![0u8; 3000]).unwrap();
    std::fs::write(d.join("small/c.txt"), vec![0u8; 1000]).unwrap();
    std::fs::write(d.join("top.txt"), vec![0u8; 500]).unwrap();
    let n = read(&d, &|| true);
    assert_eq!((n.bytes, n.files), (8500, 4));
    assert_eq!(n.kids.iter().map(|k| k.name.as_str()).collect::<Vec<_>>(), ["big", "small", "top.txt"]);
    assert_eq!(at(&n, &[0, 1]).map(|k| k.bytes), Some(3000));
    assert_eq!(path(&n, &[0, 1]), d.join("big").join("deep"));
    assert!(at(&n, &[7]).is_none());
    // Told to stop: nothing more is read.
    assert_eq!(read(&d, &|| false).bytes, 0);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn the_largest_files_and_kinds_are_known() {
    let d = std::env::temp_dir().join(format!("aether-kinds-{}", std::process::id()));
    std::fs::create_dir_all(d.join("a/b")).unwrap();
    for (f, n) in [("a/one.MP4", 5000), ("a/b/two.mp4", 7000), ("three.txt", 100), ("a/noending", 10)] {
        std::fs::write(d.join(f), vec![0u8; n]).unwrap();
    }
    let f = read_all(&d, &|| true);
    assert_eq!(f.big.iter().map(|b| b.0).collect::<Vec<_>>(), [7000, 5000, 100, 10]);
    assert!(f.big[0].1.ends_with("two.mp4"));
    assert_eq!(f.kinds.iter().map(|k| (k.ext.as_str(), k.bytes, k.files)).collect::<Vec<_>>(), [("mp4", 12000, 2), ("txt", 100, 1), ("", 10, 1)]);
    use aether_rs::cleanup::disk::{count, files, lines};
    assert_eq!(files(&f.big, ".mp4").len(), 2);
    assert_eq!(files(&f.big, "B\\TWO").len(), 1);
    // Closed, then with the first folder unfolded, then everything with a name.
    let mut open = std::collections::HashSet::new();
    assert_eq!(lines(&f.root, &open, "").len(), 2);
    open.insert(vec![0]);
    assert_eq!(lines(&f.root, &open, "").len(), 5);
    assert_eq!(lines(&f.root, &open, "two").len(), 1);
    assert_eq!(count(1_234_567), "1 234 567");
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn equal_files_are_found_and_one_always_stays() {
    use aether_rs::cleanup::twins::*;
    let d = std::env::temp_dir().join(format!("aether-twins-{}", std::process::id()));
    std::fs::create_dir_all(d.join("Downloads")).unwrap();
    let mut a: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
    let put = |n: &str, b: &[u8]| {
        std::fs::write(d.join(n), b).unwrap();
        d.join(n).to_string_lossy().into_owned()
    };
    let (one, two) = (put("film.mp4", &a), put("Downloads\\film (1).mp4", &a));
    // The same size, beginning, and end: only the middle tells it apart.
    a[1_500_000] ^= 1;
    let other = put("other.mp4", &a);
    // A second name of the very same file frees nothing.
    let link = d.join("link.mp4");
    std::fs::hard_link(d.join("film.mp4"), &link).unwrap();
    let paths = vec![one.clone(), two.clone(), other, link.to_string_lossy().into_owned()];
    let mut g = find(&[(3_000_000, paths)], &|| true);
    assert_eq!(g.len(), 1);
    assert_eq!((g[0].files.len(), g[0].spare()), (2, 3_000_000));
    assert_eq!(rows(&g, "").len(), 3);
    assert!(rows(&g, "nowhere").is_empty());
    g[0].mark_extra();
    assert_eq!(chosen(&g), (1, 3_000_000));
    assert_eq!(may_go(&g), [two.clone()], "the one in Downloads goes, the original stays");
    // The last one can't be chosen.
    let last = g[0].files.iter().position(|f| !f.marked).unwrap();
    assert!(!g[0].mark(last));
    // Changed after the comparison: nothing may go any more.
    std::fs::write(&one, b"something else").unwrap();
    assert!(may_go(&g).is_empty());
    std::fs::remove_file(&two).unwrap();
    tidy(&mut g);
    assert!(g.is_empty());
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn files_of_windows_and_programs_are_no_duplicates() {
    use aether_rs::cleanup::twins::theirs;
    for p in ["C:\\Windows\\System32\\a.dll", "C:\\Program Files\\X\\a.dll", "C:\\Users\\u\\AppData\\Local\\a", "D:\\Games\\steamapps\\common\\a", "D:\\src\\.git\\objects\\a", "C:\\$Recycle.Bin\\a"] {
        assert!(theirs(p), "{p}");
    }
    for p in ["C:\\Users\\u\\Downloads\\a.iso", "D:\\Windows pictures\\a.png", "D:\\.hidden name.mp4", "D:\\Backup\\Windows\\a.iso"] {
        assert!(!theirs(p), "{p}");
    }
}
