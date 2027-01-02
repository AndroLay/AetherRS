//! The document of one tab: buffer, file, line ends, scroll position and saved state.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use aether_text::buffer::{Buffer, Pos};
use crate::notepad::files::{self, Encoding, Eol};
use crate::notepad::store::{self, Origin};

/// One document open in a tab.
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
    /// The value of `buf.ver` when the file was last written.
    pub saved_ver: u64,
    /// The file as it was when it was last read or written here. Another program, or OneDrive with a change from
    /// another PC, makes it differ.
    pub mark: Option<Mark>,
    /// The topmost line visible in the editor.
    pub top: usize,
    /// First visual segment of line `top` (only > 0 when a wrapped line is taller than the screen).
    pub top_seg: usize,
    /// The editor's horizontal scroll position (px).
    pub xscroll: i32,
    /// The preview's vertical scroll position (px).
    pub pscroll: i32,
    /// Something was typed or pasted. The welcome screen is shown while this is false.
    pub typed: bool,
    /// User syntax mode override from status bar (`Some(true)` = Markdown, `Some(false)` = Plain Text).
    pub md_override: Option<bool>,
}

/// Size, time, and a sum of the text of a file.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Mark {
    len: u64,
    time: Option<std::time::SystemTime>,
    sum: u64,
}

fn sum_of(text: &str) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

fn mark_of(path: &Path, text: &str) -> Option<Mark> {
    let m = fs::metadata(path).ok()?;
    Some(Mark { len: m.len(), time: m.modified().ok(), sum: sum_of(text) })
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
            mark: None,
            top: 0,
            top_seg: 0,
            xscroll: 0,
            pscroll: 0,
            typed,
            md_override: None,
        }
    }

    /// An empty Untitled with `backup` as its backup file.
    pub fn untitled(backup: PathBuf) -> Doc {
        Doc::make(Origin::Untitled(backup), Buffer::new(""), Encoding::Utf8, Eol::Crlf, false)
    }

    /// Restores an Untitled from its backup. Without text the welcome screen stays.
    pub fn restore(backup: PathBuf) -> Option<Doc> {
        let (text, enc, eol) = files::read(&backup).ok()?;
        let typed = !text.is_empty();
        Some(Doc::make(Origin::Untitled(backup), Buffer::new(&text), enc, eol, typed))
    }

    /// Opens a file. CRLF line ends become LF in the buffer.
    pub fn open(path: &Path) -> io::Result<Doc> {
        let (text, enc, eol) = files::read(path)?;
        let mut d = Doc::make(Origin::File(path.to_path_buf()), Buffer::new(&text), enc, eol, true);
        d.mark = mark_of(path, &text);
        Ok(d)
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
        // Changed while Notepad was closed: what is kept here belongs to an older version of the file.
        let time = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
        if matches!((time(path), time(keep)), (Some(file), Some(kept)) if file > kept) {
            d.mark = Some(Mark { len: 0, time: None, sum: 0 });
        }
        Some(d)
    }

    /// Headings, lists and code are colored only where they mean something.
    pub fn is_markdown(&self) -> bool {
        if let Some(ov) = self.md_override {
            return ov;
        }
        match &self.origin {
            Origin::Untitled(_) => true,
            Origin::File(p) => p
                .extension()
                .is_some_and(|e| ["md", "markdown", "mdx", "txt"].iter().any(|m| e.eq_ignore_ascii_case(m))),
        }
    }

    /// The document's file, when it has a path on disk.
    pub fn file(&self) -> Option<&Path> {
        match &self.origin {
            Origin::File(p) => Some(p.as_path()),
            Origin::Untitled(_) => None,
        }
    }

    /// Where to write: the file, or the backup file of an Untitled.
    pub fn path(&self) -> &Path {
        match &self.origin {
            Origin::File(p) | Origin::Untitled(p) => p.as_path(),
        }
    }

    /// Unsaved: a file is compared with its saved version; an Untitled is unsaved when it has text.
    pub fn dirty(&self) -> bool {
        match &self.origin {
            Origin::File(_) => self.restyled || self.buf.ver != self.saved_ver,
            Origin::Untitled(_) => !self.buf.is_empty(),
        }
    }

    /// Title of tab and window: the file name, or "Untitled.md".
    pub fn title(&self) -> String {
        match &self.origin {
            Origin::File(p) => p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Untitled.md".to_string()),
            Origin::Untitled(_) => self.first_words().unwrap_or_else(|| "Untitled".to_string()),
        }
    }

    /// The first words of the text, to tell notes without a file apart.
    fn first_words(&self) -> Option<String> {
        const MOST: usize = 28;
        let line = self.buf.lines.iter().take(50).map(|l| l.trim_start_matches(|c: char| c.is_whitespace() || "#>*-+`=_".contains(c)).trim_end()).find(|l| !l.is_empty())?;
        let mut out = String::new();
        for w in line.split_whitespace() {
            let n = out.chars().count();
            if n + w.chars().count() + 1 > MOST {
                if out.is_empty() {
                    out = w.chars().take(MOST).collect();
                }
                return Some(out + "…");
            }
            if n > 0 {
                out.push(' ');
            }
            out.push_str(w);
        }
        Some(out)
    }

    /// The name that Save As offers.
    pub fn file_name(&self) -> String {
        if self.file().is_some() {
            return self.title();
        }
        let name: String = self.title().chars().filter(|c| !c.is_control() && !"\\/:*?\"<>|…".contains(*c)).collect();
        let name = name.trim().trim_end_matches('.');
        format!("{}.md", if name.is_empty() { "Untitled" } else { name })
    }

    /// Write the text to `path` in the document's encoding and line endings.
    fn write_to(&mut self, path: &Path) -> io::Result<()> {
        self.enc = files::write(path, &self.buf.text(), self.enc, self.eol)?;
        Ok(())
    }

    /// Somebody else has changed the file since it was read or written here. Only a new time is no change.
    pub fn changed_on_disk(&mut self) -> bool {
        let (Origin::File(p), Some(old)) = (&self.origin, self.mark) else { return false };
        let Ok(m) = fs::metadata(p) else { return false }; // gone: saving brings it back
        if m.len() == old.len && m.modified().ok() == old.time {
            return false;
        }
        let Ok((text, ..)) = files::read(p) else { return true };
        let now = mark_of(p, &text);
        if now.is_some_and(|n| n.sum == old.sum) || text == self.buf.text() {
            self.mark = now;
            return false;
        }
        true
    }

    /// The version on disk has been looked at: saving may replace it now.
    pub fn seen_on_disk(&mut self) {
        if let Origin::File(p) = &self.origin {
            self.mark = files::read(p).ok().and_then(|(text, ..)| mark_of(p, &text));
        }
    }

    /// Take the version on disk. What was here before can be brought back with Undo.
    pub fn load_again(&mut self) -> io::Result<()> {
        let Origin::File(p) = self.origin.clone() else { return Ok(()) };
        let (text, enc, eol) = files::read(&p)?;
        if text != self.buf.text() {
            let (end, buf) = (self.buf.lines.len().saturating_sub(1), &mut self.buf);
            let at = buf.cur;
            let last = Pos::new(end, buf.lines[end].len());
            buf.replace_range(Pos::new(0, 0), last, &text);
            // The cursor stays in its line.
            let line = at.line.min(buf.lines.len() - 1);
            let mut col = at.col.min(buf.lines[line].len());
            while !buf.lines[line].is_char_boundary(col) {
                col -= 1;
            }
            buf.set_sel(Pos::new(line, col), Pos::new(line, col));
        }
        (self.enc, self.eol, self.restyled) = (enc, eol, false);
        self.saved_ver = self.buf.ver;
        self.mark = mark_of(&p, &text);
        self.drop_keep();
        Ok(())
    }

    /// Save to the file, or an untitled note to its place in the data folder. Writes over whatever is there: ask
    /// `changed_on_disk` first.
    pub fn persist(&mut self) -> io::Result<()> {
        let p = self.path().to_path_buf();
        self.write_to(&p)?;
        self.saved_ver = self.buf.ver;
        self.restyled = false;
        self.drop_keep();
        if matches!(self.origin, Origin::File(_)) {
            self.mark = mark_of(&p, &self.buf.text());
        }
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

    /// Save As: writes to `path`, makes it the document's file and deletes the backup.
    pub fn save_as(&mut self, path: PathBuf) -> io::Result<()> {
        self.write_to(&path)?;
        self.drop_backup();
        self.mark = mark_of(&path, &self.buf.text());
        self.origin = Origin::File(path);
        self.saved_ver = self.buf.ver;
        self.restyled = false;
        Ok(())
    }

    /// Deletes the backup of an Untitled, if any.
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

    /// A change that came from another program or another PC is noticed, and never written over without asking.
    #[test]
    fn changes_from_elsewhere_are_noticed() {
        let d = scratch("else");
        let f = d.join("shared.md");
        let later = |text: &str, sec: u64| {
            fs::write(&f, text).unwrap();
            let t = std::time::SystemTime::now() + std::time::Duration::from_secs(sec);
            fs::File::options().write(true).open(&f).unwrap().set_modified(t).unwrap();
        };
        fs::write(&f, "one\ntwo\n").unwrap();
        let mut doc = Doc::open(&f).unwrap();
        assert!(!doc.changed_on_disk());
        later("one\ntwo\n", 5);
        assert!(!doc.changed_on_disk(), "only the time is new");
        doc.buf.insert("mine ", true);
        doc.persist().unwrap();
        assert!(!doc.changed_on_disk(), "our own saving");
        later("theirs\n", 20);
        assert!(doc.changed_on_disk());
        doc.buf.insert("more ", true);
        doc.keep_changes(&d).unwrap();
        doc.load_again().unwrap();
        assert_eq!((doc.buf.text().as_str(), doc.dirty(), doc.changed_on_disk()), ("theirs\n", false, false));
        assert!(doc.buf.undo() && doc.buf.text().starts_with("mine more"), "{}", doc.buf.text());
        doc.seen_on_disk();
        assert!(!doc.changed_on_disk());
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
