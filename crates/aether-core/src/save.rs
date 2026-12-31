//! Keep what belongs to the user: a file is written whole or not at all, and what fails leaves a line in boot.log.

use std::fmt::Display;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// Write a small file whole: another program sees the old or the new one, never a part, and a full disk or a power cut
/// leaves the old one. The folder is made when it is missing.
pub fn write(path: &Path, content: &[u8]) -> std::io::Result<()> {
    static SEQ: AtomicU64 = AtomicU64::new(1);

    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent); // the next step says what is wrong
    }
    let name = path.file_name().map_or_else(|| "settings.ini".into(), |n| n.to_string_lossy());
    let tmp = path.with_file_name(format!("{name}.{}.{}.tmp", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
    let done = std::fs::File::create(&tmp)
        .and_then(|mut f| f.write_all(content).and_then(|()| f.sync_data()))
        .and_then(|()| swap(&tmp, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

fn swap(tmp: &Path, path: &Path) -> std::io::Result<()> {
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(existing: *const u16, new_name: *const u16, flags: u32) -> i32;
    }
    const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;

    let src_w = crate::wide::to_wide_z(&tmp.to_string_lossy());
    let dst_w = crate::wide::to_wide_z(&path.to_string_lossy());
    let mut left = 10;
    loop {
        // SAFETY: both pointers are NUL-terminated UTF-16 buffers alive for the duration of the call.
        let ok = unsafe { MoveFileExW(src_w.as_ptr(), dst_w.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) };
        if ok != 0 {
            return Ok(());
        }
        let err = std::io::Error::last_os_error();
        if left == 0 {
            return Err(err);
        }
        left -= 1; // a virus scanner or a reader has the old file open
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// `write` for a place that can do nothing about a failure. False = not kept, and boot.log says why.
pub fn keep(path: impl AsRef<Path>, content: impl AsRef<[u8]>) -> bool {
    let path = path.as_ref();
    noted(&path.file_name().unwrap_or_default().to_string_lossy(), write(path, content.as_ref())).is_some()
}

/// The result, or a line in boot.log that says what did not work.
pub fn noted<T, E: Display>(what: &str, result: Result<T, E>) -> Option<T> {
    result.map_err(|e| failed(what, &e)).ok()
}

fn failed(what: &str, why: &dyn Display) {
    crate::log::log(&format!("not done: {what}: {why}"));
}

#[cfg(test)]
mod tests {
    use super::write;

    #[test]
    fn a_file_is_replaced_whole_and_nothing_is_left_beside_it() {
        let dir = std::env::temp_dir().join(format!("aether-save-{}", std::process::id()));
        let file = dir.join("deep").join("a.txt");
        write(&file, b"a long first text").unwrap();
        write(&file, b"short").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"short");
        assert_eq!(std::fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failure_leaves_the_old_one_and_no_rest() {
        let dir = std::env::temp_dir().join(format!("aether-save-no-{}", std::process::id()));
        // A folder has the name: nothing can take its place.
        std::fs::create_dir_all(dir.join("a.txt").join("in")).unwrap();
        assert!(write(&dir.join("a.txt"), b"x").is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
