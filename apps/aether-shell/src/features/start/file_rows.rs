//! Which files Start shows for what was typed, and in which order.
//!
//! The names come from the list all of AetherRS searches in. The user's own folders go first; the rest of the PC only fills the rows
//! that are left.

use std::collections::HashMap;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use aether_core::few::SortFew;
use aether_index::live::find_live;
use aether_index::pcindex::{Ask, Index, NONE};
use aether_index::search::Query;

use aether_shell_core::search::{fold_name, w12_search_make_query, w12_search_score, W12SearchQuery};

/// More than fit in Start: the newest of them may belong further up.
const CANDIDATES: usize = 120;
/// For a file that is found by its folder or by a filter and not by its name. Below every word that starts in a name.
const FOUND_BY_PLACE: i32 = 300;
/// For a file that was opened lately.
const OPENED: i32 = 60;
/// Without the list the disk itself is searched, for so long.
const ON_DISK: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FileKind {
    File,
    Folder,
    /// A shortcut in Windows' list of what was opened lately.
    Recent,
}

#[derive(Clone, PartialEq, Debug)]
pub struct FileRow {
    pub kind: FileKind,
    pub name: String,
    pub path: String,
    pub score: i32,
    pub match_pos: i32,
    pub match_len: i32,
}

/// Where to look, read once per run of the search thread.
pub(super) struct Places {
    /// Desktop, Documents and so on.
    own: Vec<String>,
    /// Name, path and time of the shortcuts to what was opened lately.
    recent: Vec<(String, String, SystemTime)>,
}

impl Places {
    pub(super) fn read() -> Places {
        let env = |name: &str| std::env::var(name).unwrap_or_default();
        let mut own = known_folders();
        own.extend(Some(env("OneDrive")).filter(|p| !p.is_empty()));
        Places { own, recent: recent(&format!("{}\\Microsoft\\Windows\\Recent", env("APPDATA"))) }
    }

    /// The best files for `text`. None instead of the list: the disk itself is searched.
    pub(super) fn find(&self, index: Option<&Index>, text: &str, limit: usize, stopped: &(dyn Fn() -> bool + Sync)) -> Vec<FileRow> {
        let query = Query::parse(text);
        if query.is_empty() {
            return Vec::new();
        }
        let mut about = Known::default();
        let mut rows = Vec::new();
        let mut add = |found: Vec<(String, bool)>, rows: &mut Vec<FileRow>| {
            for (path, is_dir) in found {
                if stopped() {
                    return;
                }
                if !rows.iter().any(|r: &FileRow| r.path == path) {
                    rows.extend(about.changed(&path).map(|changed| Self::row(&query, path, is_dir, changed)));
                }
            }
        };
        match index {
            Some(index) => {
                let find = |under: &[u32]| {
                    let until = Instant::now() + Duration::from_secs(1);
                    let hits = index.find(&Ask { under, skip_bulk: under.is_empty(), close: true, stopped, ..Ask::new(&query, CANDIDATES, until) });
                    hits.items.iter().map(|&it| (index.path(it).to_string_lossy().into_owned(), it.file == NONE)).collect()
                };
                let own: Vec<u32> = self.own.iter().filter_map(|p| index.dir_of(Path::new(p))).collect();
                if !own.is_empty() {
                    add(find(&own), &mut rows);
                }
                if rows.len() < limit {
                    add(find(&[]), &mut rows);
                }
            }
            None => {
                let own = self.own.iter().map(Into::into).collect();
                let hits = find_live(own, text, CANDIDATES, ON_DISK, true, stopped).hits;
                add(hits.into_iter().map(|(path, is_dir, _)| (path, is_dir)).collect(), &mut rows);
            }
        }
        let recent = self.recent.iter().map(|(name, path, when)| {
            score(&query, FileRow { kind: FileKind::Recent, name: name.clone(), path: path.clone(), score: 0, match_pos: -1, match_len: 0 }, *when)
        });
        in_order(rows, recent.filter(|r| r.match_len > 0).collect(), limit)
    }

    fn row(query: &Query, path: String, is_dir: bool, changed: SystemTime) -> FileRow {
        let name = path.rsplit_once('\\').map_or(&*path, |p| p.1);
        let kind = if is_dir { FileKind::Folder } else { FileKind::File };
        let row = FileRow { kind, name: name.into(), path, score: 0, match_pos: -1, match_len: 0 };
        score(query, row, changed)
    }
}

/// Fills in how well the name fits, on the scale the programs and settings of Start have. `match_len` stays 0 when no word is in the
/// name itself.
fn score(query: &Query, mut row: FileRow, changed: SystemTime) -> FileRow {
    let typed: Vec<&str> = query.words().iter().map(|w| w.as_str()).collect();
    let mut words = W12SearchQuery::default();
    w12_search_make_query(&typed.join(" "), &mut words);
    let units: Vec<u16> = row.name.encode_utf16().collect();
    let (mut pos, mut len) = (-1, 0);
    let fit = w12_search_score(&fold_name(&units), &[], Some(&words), Some(&mut pos), Some(&mut len));
    if fit > 0 {
        (row.match_pos, row.match_len) = (pos, len);
    }
    let age = SystemTime::now().duration_since(changed).unwrap_or_default();
    let base = if fit > 0 { fit } else { FOUND_BY_PLACE };
    row.score = (base + bonus(row.kind, age)).max(1);
    row
}

/// Files come after programs with the same name, and new ones before old ones.
fn bonus(kind: FileKind, age: Duration) -> i32 {
    let base = match kind {
        FileKind::Recent => -60,
        FileKind::Folder => -100,
        FileKind::File => -120,
    };
    base + match age.as_secs() / 86_400 {
        0 => 40,
        1..=6 => 25,
        7..=29 => 10,
        _ => 0,
    }
}

/// Best ones first. A file that was opened lately takes the place of its shortcut and moves up.
fn in_order(mut rows: Vec<FileRow>, mut recent: Vec<FileRow>, limit: usize) -> Vec<FileRow> {
    let same = |a: &FileRow, b: &FileRow| a.name.to_lowercase() == b.name.to_lowercase();
    for r in rows.iter_mut().filter(|r| r.kind == FileKind::File) {
        if recent.iter().any(|o| same(o, r)) {
            r.score += OPENED;
        }
    }
    recent.retain(|o| !rows.iter().any(|r| r.kind == FileKind::File && same(o, r)));
    rows.append(&mut recent);
    rows.sort_few_by_key(|r| std::cmp::Reverse(r.score));
    rows.truncate(limit);
    rows
}

/// What Windows says about the files and their folders. Every folder is asked about once.
#[derive(Default)]
struct Known(HashMap<String, bool>);

impl Known {
    /// When it was last changed. None: it is gone, or something nobody wants to see in Start.
    fn changed(&mut self, path: &str) -> Option<SystemTime> {
        let (folder, name) = path.rsplit_once('\\')?;
        if name.starts_with("~$") || name.to_ascii_lowercase().ends_with(".tmp") || !self.is_shown(folder) {
            return None;
        }
        let about = std::fs::symlink_metadata(path).ok().filter(|m| !is_hidden(m.file_attributes()))?;
        about.modified().ok()
    }

    /// Neither the folder nor one above it is hidden.
    fn is_shown(&mut self, folder: &str) -> bool {
        let Some((above, _)) = folder.rsplit_once('\\') else { return true };
        if let Some(&known) = self.0.get(folder) {
            return known;
        }
        let shown = std::fs::symlink_metadata(folder).is_ok_and(|m| !is_hidden(m.file_attributes())) && self.is_shown(above);
        self.0.insert(folder.to_string(), shown);
        shown
    }
}

/// Hidden or of Windows itself.
fn is_hidden(attributes: u32) -> bool {
    attributes & (0x2 | 0x4) != 0
}

fn recent(folder: &str) -> Vec<(String, String, SystemTime)> {
    let Ok(list) = std::fs::read_dir(folder) else { return Vec::new() };
    list.flatten()
        .filter_map(|e| {
            let file = e.file_name().to_string_lossy().into_owned();
            let end = file.len().checked_sub(4).filter(|&n| file.is_char_boundary(n) && file[n..].eq_ignore_ascii_case(".lnk"))?;
            let about = e.metadata().ok().filter(|m| !is_hidden(m.file_attributes()))?;
            Some((file[..end].to_string(), e.path().to_string_lossy().into_owned(), about.modified().ok()?))
        })
        .collect()
}

/// Where Windows really keeps the user's folders; OneDrive and the user can move them.
fn known_folders() -> Vec<String> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos, KF_FLAG_DEFAULT,
        SHGetKnownFolderPath,
    };
    [FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Pictures, FOLDERID_Music, FOLDERID_Videos]
        .iter()
        .filter_map(|id| {
            // SAFETY: the text ends with a NUL, is copied, and is freed once.
            unsafe {
                let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
                let path = p.to_string();
                CoTaskMemFree(Some(p.0 as *const _));
                path.ok()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(kind: FileKind, name: &str, days: u64, text: &str) -> FileRow {
        let r = FileRow { kind, name: name.into(), path: format!("C:\\{name}"), score: 0, match_pos: -1, match_len: 0 };
        score(&Query::parse(text), r, SystemTime::now() - Duration::from_secs(days * 86_400 + 60))
    }

    fn names(rows: Vec<FileRow>) -> Vec<String> {
        rows.into_iter().map(|r| r.name).collect()
    }

    #[test]
    fn new_files_come_before_old_ones() {
        let day = |d: u64| Duration::from_secs(d * 86_400 + 60);
        assert_eq!(bonus(FileKind::File, day(0)), -80);
        assert_eq!(bonus(FileKind::Folder, day(10)), -90);
        assert_eq!(bonus(FileKind::Recent, day(2)), -35);
        assert_eq!(bonus(FileKind::File, day(40)), -120);
        let rows = vec![row(FileKind::File, "plan a.txt", 90, "plan"), row(FileKind::File, "plan b.txt", 0, "plan")];
        assert_eq!(names(in_order(rows, vec![], 9)), ["plan b.txt", "plan a.txt"]);
    }

    #[test]
    fn a_file_takes_the_place_of_its_shortcut() {
        let rows = || vec![row(FileKind::File, "tax.pdf", 90, "tax"), row(FileKind::File, "taxi.pdf", 90, "tax")];
        let opened = || vec![row(FileKind::Recent, "Taxi.pdf", 0, "tax"), row(FileKind::Recent, "Tax old.pdf", 0, "tax")];
        assert_eq!(names(in_order(rows(), vec![], 9)), ["tax.pdf", "taxi.pdf"]);
        let all = in_order(rows(), opened(), 9);
        assert_eq!(all.len(), 3, "the shortcut to taxi.pdf is gone");
        assert!(all.iter().filter(|r| r.name == "taxi.pdf").all(|r| r.kind == FileKind::File));
        assert_eq!(in_order(rows(), opened(), 2).len(), 2);
    }

    #[test]
    fn a_name_counts_more_than_a_folder() {
        let by_name = row(FileKind::File, "bali.jpg", 90, "bali");
        let by_place = row(FileKind::File, "beach.jpg", 0, "bali");
        assert!(by_name.score > by_place.score && by_place.score > 0);
        assert_eq!((by_name.match_pos, by_name.match_len, by_place.match_len), (0, 4, 0));
        assert_eq!(row(FileKind::File, "Résumé.pdf", 0, "RESUME ext:pdf").match_pos, 0, "filters don't disturb the words");
    }
}
