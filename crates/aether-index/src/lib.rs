//! Layer 1 (`aether-index`): zero-UI file search ranking, tokenization, fuzzy matching,
//! content search, live filesystem search, and compressed `AEPCIX02` PC file index.

pub mod content;
pub mod fm_logic;
pub mod fold;
pub mod live;
pub mod pcindex;
pub mod search;

pub mod query {
    use crate::fold::{fold, with};

    /// Result rank for a file name against the main query word (lower is better). Both are compared as `fold` gives them.
    pub fn name_relevance(name: &str, needle: &str) -> u8 {
        if needle.is_empty() {
            return 1;
        }
        let needle = &*fold(needle);
        with(name, |name| {
            if name == needle {
                return 0;
            }
            match name.find(needle) {
                Some(0) => 1,
                Some(at) if name[..at].ends_with(char::is_alphanumeric) => 3,
                Some(_) => 2,
                None => 4,
            }
        })
    }

    /// Folders that only add noise: version control, packages, Windows' own stores.
    pub fn is_noise(name: &str) -> bool {
        [".git", "node_modules", "$recycle.bin", "system volume information", "winsxs"]
            .iter()
            .any(|n| name.eq_ignore_ascii_case(n))
    }

    /// Big folders of caches, packages and build output. Read last so user files rank first.
    pub fn is_bulk(name: &str) -> bool {
        const BULK: [&str; 14] = [
            "appdata", "target", "build", "dist", "venv", "site-packages", ".cargo", ".rustup",
            ".gradle", ".npm", ".cache", ".nuget", "windowsapps", "__pycache__",
        ];
        BULK.iter().any(|n| name.eq_ignore_ascii_case(n))
    }
}
