//! Layer 1 (`aether-index`): zero-UI file search ranking, tokenization, fuzzy matching,
//! content search, live filesystem search, and the mapped `AEPCIX03` PC file index.

pub mod content;
pub mod fm_logic;
pub mod fold;
pub mod live;
pub mod pcindex;
pub mod search;
mod text;

pub mod query {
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
