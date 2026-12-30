//! Which folders a search leaves out, and which come last.
//!
//! A folder that is left out is found by its own name, but not what is in it. Somebody who searches in it still gets everything:
//! that search reads the disk.

use aether_core::ini::IniStore;

/// Counted up when the names below change, so that every list is made again.
const VERSION: u8 = 1;

/// Windows' own stores: never of any use.
const NEVER: [&str; 3] = ["$recycle.bin", "system volume information", "winsxs"];

/// Hundreds of thousands of files nobody looks for by name, and the folders of version control.
const CLUTTER: [&str; 16] = [
    ".git", "node_modules", "site-packages", "__pycache__", ".cargo", ".rustup", ".gradle", ".npm", ".nuget", ".pnpm-store", ".pnpm", ".venv", "venv",
    "cache_data", "cachestorage", "rbx-storage",
];

/// Big folders of caches, packages and build output. Their files come after all others.
const BULK: [&str; 14] = [
    "appdata", "target", "build", "dist", "venv", "site-packages", ".cargo", ".rustup", ".gradle", ".npm", ".cache", ".nuget", "windowsapps",
    "__pycache__",
];

fn one_of(names: &[&str], name: &str) -> bool {
    names.iter().any(|n| name.eq_ignore_ascii_case(n))
}

/// Settings > Start & input > Search.
#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    /// Leave out caches, packages and version control.
    clutter: bool,
    /// Folders somebody chose, in small letters.
    skip: Vec<String>,
}

impl Default for Rules {
    fn default() -> Self {
        Rules { clutter: true, skip: Vec::new() }
    }
}

/// A list of folders in settings.ini: `C:\One|D:\Two`.
pub fn folders(list: &str) -> Vec<String> {
    list.split('|').map(str::trim).filter(|f| !f.is_empty()).map(String::from).collect()
}

/// One way to write a folder, to compare it.
fn plain(path: &str) -> String {
    path.trim_end_matches('\\').to_lowercase()
}

impl Rules {
    pub fn new(clutter: bool, skip: &str) -> Rules {
        let mut skip: Vec<String> = folders(skip).iter().map(|f| plain(f)).collect();
        skip.sort_unstable();
        Rules { clutter, skip }
    }

    /// As they are in Settings now.
    pub fn chosen() -> Rules {
        let ini = IniStore::new();
        Rules::new(ini.get("search", "clutter").as_deref() != Some("0"), &ini.get("search", "skip").unwrap_or_default())
    }

    /// For a search in just these folders: when one of them would be left out, everything in it counts.
    pub fn within(self, roots: &[String]) -> Rules {
        if roots.iter().any(|r| self.is_closed(r)) { Rules { clutter: false, skip: Vec::new() } } else { self }
    }

    /// Kept in a list, to see that it was made with other rules.
    pub fn number(&self) -> u64 {
        let bytes = [VERSION, u8::from(self.clutter)].into_iter().chain(self.skip.iter().flat_map(|f| f.bytes().chain(*b"|")));
        bytes.fold(0xCBF2_9CE4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3))
    }

    /// Is this folder not even listed?
    pub fn is_hidden(&self, name: &str) -> bool {
        one_of(&NEVER, name) || self.clutter && one_of(&CLUTTER[..2], name)
    }

    /// Did somebody choose to leave this folder out?
    pub fn is_skipped(&self, path: &str) -> bool {
        !self.skip.is_empty() && self.skip.binary_search(&plain(path)).is_ok()
    }

    /// Is the folder listed, but not what is in it? `path` begins with a drive letter.
    pub fn is_closed(&self, path: &str) -> bool {
        self.is_skipped(path) || self.clutter && is_clutter(path)
    }

    /// Programs put this file into folders that only hold what they can make again (Cargo's `target`, for one).
    pub fn is_closed_by(&self, files: &str) -> bool {
        self.clutter && files.contains("CACHEDIR.TAG")
    }

    /// Do the files in it come after all others?
    pub fn is_bulk(&self, name: &str) -> bool {
        one_of(&BULK, name) || !self.clutter && is_clutter(name)
    }
}

fn is_clutter(path: &str) -> bool {
    let name = path.rsplit('\\').next().unwrap_or("");
    let ends = |with: &str| path.len().checked_sub(with.len()).and_then(|at| path.get(at..)).is_some_and(|end| end.eq_ignore_ascii_case(with));
    one_of(&CLUTTER, name) || ends("cache") || ends("\\appdata\\local\\temp")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_left_out_as_chosen() {
        let r = Rules::new(true, r"D:\Old Work\ | c:\Games");
        assert!(r.is_closed(r"d:\old work") && r.is_closed(r"C:\Games") && !r.is_closed(r"C:\Games\Notes"));
        assert!(r.is_closed(r"C:\Users\me\AppData\Local\Temp") && r.is_closed(r"C:\x\GPUCache") && !r.is_closed(r"C:\x\cached"));
        assert!(r.is_hidden(".git") && r.is_hidden("Node_Modules") && r.is_closed_by("a.txtCACHEDIR.TAG"));
        let all = Rules::new(false, "");
        assert!(!all.is_hidden(".git") && all.is_hidden("WinSxS") && !all.is_closed(r"C:\x\venv") && all.is_bulk("node_modules"));
        assert_eq!(r.clone().within(&[r"C:\Games".into()]), all, "somebody searches in it");
        assert_eq!(r.clone().within(&[r"C:\Other".into()]), r);
        assert!(!all.is_closed(r"C:\Users\me\AppData\Local\Temp") && !all.is_closed_by("CACHEDIR.TAG"));
    }

    #[test]
    fn other_rules_have_another_number() {
        let (a, b) = (Rules::new(true, r"C:\A|D:\B"), Rules::new(true, r"d:\b\|c:\a"));
        assert_eq!(a.number(), b.number(), "the same folders in another order");
        assert_eq!(Rules::default().number(), Rules::new(true, "").number());
        assert!([Rules::default(), Rules::new(false, ""), Rules::new(true, r"C:\A")].iter().all(|r| r.number() != a.number()));
    }
}
