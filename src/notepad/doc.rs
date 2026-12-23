//! Dokumen satu tab: buffer, asal berkas, mode akhir baris, posisi gulir, dan status simpan.
#![allow(dead_code)]

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use aether_text::buffer::{Buffer, Pos};
use crate::notepad::files::{self, Encoding, Eol};
use crate::notepad::store::{self, Origin};

/// Satu dokumen yang dibuka di sebuah tab.
pub struct Doc {
    pub origin: Origin,
    pub buf: Buffer,
    /// How the file is stored; saving keeps both.
    pub enc: Encoding,
    pub eol: Eol,
    /// Encoding or line endings were changed by the user, which counts as a change of the file.
    pub restyled: bool,
    /// Copy of unsaved changes in the data folder, and the buffer version it holds.
    pub keep: Option<(PathBuf, u64)>,
    /// Nilai `buf.ver` saat terakhir ditulis ke berkas asli.
    pub saved_ver: u64,
    /// Baris paling atas yang terlihat di editor.
    pub top: usize,
    /// Segmen visual pertama di baris `top` (hanya > 0 bila baris panjang dibungkus dan lebih tinggi dari layar).
    pub top_seg: usize,
    /// Geser horizontal editor (px).
    pub xscroll: i32,
    /// Geser vertikal preview (px).
    pub pscroll: i32,
    /// Sudah ada ketikan atau tempelan. Selama false, layar sambutan tampil.
    pub typed: bool,
}

impl Doc {
    fn make(origin: Origin, buf: Buffer, enc: Encoding, eol: Eol, typed: bool) -> Doc {
        let saved_ver = buf.ver;
        Doc {
            origin,
            buf,
            enc,
            eol,
            restyled: false,
            keep: None,
            saved_ver,
            top: 0,
            top_seg: 0,
            xscroll: 0,
            pscroll: 0,
            typed,
        }
    }

    /// Untitled kosong dengan berkas cadangan `backup`.
    pub fn untitled(backup: PathBuf) -> Doc {
        Doc::make(Origin::Untitled(backup), Buffer::new(""), Encoding::Utf8, Eol::Crlf, false)
    }

    /// Pulihkan Untitled dari cadangan. Teks kosong berarti layar sambutan tetap tampil.
    pub fn restore(backup: PathBuf) -> Option<Doc> {
        let (text, enc, eol) = files::read(&backup).ok()?;
        let typed = !text.is_empty();
        Some(Doc::make(Origin::Untitled(backup), Buffer::new(&text), enc, eol, typed))
    }

    /// Buka berkas. Akhir baris CRLF dinormalkan ke LF di dalam buffer.
    pub fn open(path: &Path) -> io::Result<Doc> {
        let (text, enc, eol) = files::read(path)?;
        Ok(Doc::make(Origin::File(path.to_path_buf()), Buffer::new(&text), enc, eol, true))
    }

    /// Open a file and put its unsaved changes from the last session back.
    pub fn open_kept(path: &Path, keep: &Path) -> Option<Doc> {
        let (text, _, _) = files::read(keep).ok()?;
        // The file itself may be gone; the changes are still worth keeping.
        let mut d = Doc::open(path).unwrap_or_else(|_| Doc::make(Origin::File(path.to_path_buf()), Buffer::new(""), Encoding::Utf8, Eol::Crlf, true));
        if d.buf.text() != text {
            let (end, buf) = (d.buf.lines.len().saturating_sub(1), &mut d.buf);
            let last = Pos::new(end, buf.lines[end].len());
            buf.replace_range(Pos::new(0, 0), last, &text);
            buf.set_sel(Pos::new(0, 0), Pos::new(0, 0));
        } else {
            d.restyled = true;
        }
        d.keep = Some((keep.to_path_buf(), d.buf.ver));
        Some(d)
    }

    /// Headings, lists and code are colored only where they mean something.
    pub fn is_markdown(&self) -> bool {
        match &self.origin {
            Origin::Untitled(_) => true,
            Origin::File(p) => p
                .extension()
                .is_some_and(|e| ["md", "markdown", "mdx", "txt"].iter().any(|m| e.eq_ignore_ascii_case(m))),
        }
    }

    /// Berkas asal, bila dokumen sudah punya path di disk.
    pub fn file(&self) -> Option<&Path> {
        match &self.origin {
            Origin::File(p) => Some(p.as_path()),
            Origin::Untitled(_) => None,
        }
    }

    /// Path tulis: berkas asal, atau berkas cadangan untuk Untitled.
    pub fn path(&self) -> &Path {
        match &self.origin {
            Origin::File(p) | Origin::Untitled(p) => p.as_path(),
        }
    }

    /// Kotor: File dibandingkan dengan versi tersimpan; Untitled kotor bila berisi teks.
    pub fn dirty(&self) -> bool {
        match &self.origin {
            Origin::File(_) => self.restyled || self.buf.ver != self.saved_ver,
            Origin::Untitled(_) => !self.buf.is_empty(),
        }
    }

    /// Judul tab dan judul jendela: nama berkas, atau "Untitled.md".
    pub fn title(&self) -> String {
        match &self.origin {
            Origin::File(p) => p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Untitled.md".to_string()),
            Origin::Untitled(_) => "Untitled.md".to_string(),
        }
    }

    /// Write the text to `path` in the document's encoding and line endings.
    fn write_to(&mut self, path: &Path) -> io::Result<()> {
        self.enc = files::write(path, &self.buf.text(), self.enc, self.eol)?;
        Ok(())
    }

    /// Save to the file, or an untitled note to its place in the data folder.
    pub fn persist(&mut self) -> io::Result<()> {
        let p = self.path().to_path_buf();
        self.write_to(&p)?;
        self.saved_ver = self.buf.ver;
        self.restyled = false;
        self.drop_keep();
        Ok(())
    }

    /// Put unsaved changes of a file into the data folder; the file itself stays as it is.
    pub fn keep_changes(&mut self, dir: &Path) -> io::Result<()> {
        if !self.dirty() {
            self.drop_keep();
            return Ok(());
        }
        let (path, ver) = self.keep.clone().unwrap_or_else(|| (store::new_backup_path(dir), 0));
        if ver != self.buf.ver || !path.exists() {
            files::write(&path, &self.buf.text(), Encoding::Utf8, Eol::Lf)?;
            self.keep = Some((path, self.buf.ver));
        }
        Ok(())
    }

    fn drop_keep(&mut self) {
        if let Some((p, _)) = self.keep.take() {
            let _ = fs::remove_file(p);
        }
    }

    /// Save As: tulis ke `path`, jadikan berkas asal, lalu hapus cadangan Untitled.
    pub fn save_as(&mut self, path: PathBuf) -> io::Result<()> {
        self.write_to(&path)?;
        self.drop_backup();
        self.origin = Origin::File(path);
        self.saved_ver = self.buf.ver;
        self.restyled = false;
        Ok(())
    }

    /// Hapus berkas cadangan Untitled bila ada.
    pub fn drop_backup(&mut self) {
        self.drop_keep();
        if let Origin::Untitled(p) = &self.origin {
            let _ = fs::remove_file(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("aether-np-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// Typing never touches the file; the change comes back at the next start and disappears after saving.
    #[test]
    fn unsaved_changes_are_kept_beside_the_file() {
        let d = scratch("keep");
        let f = d.join("settings.ini");
        fs::write(&f, b"a=1\r\nb=2\r\n").unwrap();
        let mut doc = Doc::open(&f).unwrap();
        assert!(!doc.dirty() && !doc.is_markdown());
        doc.keep_changes(&d).unwrap();
        assert!(doc.keep.is_none());
        doc.buf.insert("; caf\u{e9}\n", true);
        doc.keep_changes(&d).unwrap();
        assert_eq!(fs::read(&f).unwrap(), b"a=1\r\nb=2\r\n");
        let keep = doc.keep.clone().unwrap().0;

        let mut again = Doc::open_kept(&f, &keep).unwrap();
        assert!(again.dirty());
        assert_eq!(again.buf.text(), "; caf\u{e9}\na=1\nb=2\n");
        again.persist().unwrap();
        assert!(!again.dirty() && !keep.exists());
        assert_eq!(fs::read_to_string(&f).unwrap(), "; caf\u{e9}\r\na=1\r\nb=2\r\n");
        // The file was deleted meanwhile: the changes are still there.
        again.buf.insert("x", true);
        again.keep_changes(&d).unwrap();
        fs::remove_file(&f).unwrap();
        let lost = Doc::open_kept(&f, &again.keep.clone().unwrap().0).unwrap();
        assert!(lost.dirty() && lost.buf.text().contains("a=1"));
        let _ = fs::remove_dir_all(&d);
    }

    /// Files in other encodings are saved the way they were.
    #[test]
    fn encodings_and_line_endings_stay() {
        let d = scratch("enc");
        let f = d.join("old.txt");
        for raw in [&b"caf\xE9\nna\xEFve\n"[..], b"\xFF\xFEh\0i\0\r\0\n\0", b"\xEF\xBB\xBFhi\r\n", b"plain\n"] {
            fs::write(&f, raw).unwrap();
            let mut doc = Doc::open(&f).unwrap();
            doc.buf.insert("x", true);
            doc.buf.backspace();
            doc.persist().unwrap();
            assert_eq!(fs::read(&f).unwrap(), raw, "{raw:02X?}");
        }
        let mut doc = Doc::open(&f).unwrap();
        doc.eol = Eol::Crlf;
        doc.restyled = true;
        assert!(doc.dirty());
        doc.persist().unwrap();
        assert_eq!(fs::read(&f).unwrap(), b"plain\r\n");
        let _ = fs::remove_dir_all(&d);
    }
}
