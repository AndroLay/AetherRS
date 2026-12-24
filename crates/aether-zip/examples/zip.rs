//! `zip create out.zip folder [level]`, `zip extract in.zip folder`: for measuring.
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (p, t) = (aether_zip::Progress::default(), std::time::Instant::now());
    let r = match a[0].as_str() {
        "create" => {
            let d = std::path::Path::new(&a[2]);
            aether_zip::create(a[1].as_ref(), d.parent().unwrap(), &[d.to_path_buf()], a.get(3).map_or(6, |l| l.parse().unwrap()), 0, &p)
        }
        _ => aether_zip::extract(a[1].as_ref(), a[2].as_ref(), &p),
    };
    match r {
        Ok(d) => println!("{} files, {:.0} MB, {:.2} s, skipped {}", d.files, d.bytes as f64 / 1e6, t.elapsed().as_secs_f64(), d.skipped.len()),
        Err(e) => println!("failed: {e}"),
    }
}
