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
    // Told to stop: ends without the contents.
    assert_eq!(read(&d, &|| false).bytes, 500);
    std::fs::remove_dir_all(&d).unwrap();
}
