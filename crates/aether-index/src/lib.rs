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

    /// Is the word in the name? Capitals and accents make no difference.
    pub fn contains_icase(haystack: &str, needle: &str) -> bool {
        contains_folded(haystack, &fold(needle))
    }

    /// The same for a word that `fold` has been through.
    pub(crate) fn contains_folded(haystack: &str, needle: &str) -> bool {
        if !haystack.is_ascii() {
            return with(haystack, |h| h.contains(needle));
        }
        // Folding a plain name gives a plain name, so it can't have a letter from another script.
        if !needle.is_ascii() {
            return false;
        }
        let hb = haystack.as_bytes();
        let nb = needle.as_bytes();
        if nb.is_empty() {
            return true;
        }
        if nb.len() > hb.len() {
            return false;
        }
        let first = nb[0];
        let limit = hb.len() - nb.len();
        for i in 0..=limit {
            if hb[i].to_ascii_lowercase() == first
                && hb[i..i + nb.len()]
                    .iter()
                    .zip(nb.iter())
                    .all(|(a, b)| a.to_ascii_lowercase() == *b)
            {
                return true;
            }
        }
        false
    }

    /// Split query into whitespace tokens while keeping `"quoted phrases"` intact.
    pub fn split_query_tokens(q: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut cur = String::new();
        let mut in_q = false;
        for ch in q.chars() {
            match ch {
                '"' => {
                    in_q = !in_q;
                    if !in_q && !cur.is_empty() {
                        out.push(std::mem::take(&mut cur));
                    }
                }
                c if c.is_whitespace() && !in_q => {
                    if !cur.is_empty() {
                        out.push(std::mem::take(&mut cur));
                    }
                }
                c => cur.push(c),
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
        out
    }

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
