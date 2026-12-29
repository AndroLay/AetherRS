//! Layer 1 (`aether-index`): zero-UI file search ranking, tokenization, fuzzy matching,
//! content search, live filesystem search, and compressed `AEPCIX02` PC file index.

pub mod content;
pub mod fm_logic;
pub mod live;
pub mod pcindex;

pub mod query {
    /// Fold ASCII uppercase and common Latin diacritics for fast case-insensitive search.
    #[inline]
    pub fn fold_char(c: char) -> char {
        match c {
            'A'..='Z' => (c as u8 + 32) as char,
            'À'..='Å' | 'à'..='å' => 'a',
            'Ç' | 'ç' => 'c',
            'È'..='Ë' | 'è'..='ë' => 'e',
            'Ì'..='Ï' | 'ì'..='ï' => 'i',
            'Ñ' | 'ñ' => 'n',
            'Ò'..='Ö' | 'ò'..='ö' | 'Ø' | 'ø' => 'o',
            'Ù'..='Ü' | 'ù'..='ü' => 'u',
            'Ý' | 'ý' | 'ÿ' => 'y',
            _ => c,
        }
    }

    pub fn contains_icase(haystack: &str, needle_low: &str) -> bool {
        if !(haystack.is_ascii() && needle_low.is_ascii()) {
            let n: Vec<char> = needle_low.chars().map(fold_char).collect();
            if n.is_empty() {
                return true;
            }
            let h: Vec<char> = haystack.chars().map(fold_char).collect();
            return h.windows(n.len()).any(|w| w == n.as_slice());
        }
        let hb = haystack.as_bytes();
        let nb = needle_low.as_bytes();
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

    /// Result rank for a file name against the main query word (lower is better).
    pub fn name_relevance(name_low: &str, needle_low: &str) -> u8 {
        if needle_low.is_empty() {
            return 1;
        }
        if name_low == needle_low {
            return 0;
        }
        if name_low.starts_with(needle_low) {
            return 1;
        }
        match name_low.find(needle_low) {
            Some(pos) => {
                let word_start = name_low[..pos]
                    .chars()
                    .last()
                    .is_none_or(|c| !c.is_alphanumeric());
                if word_start { 2 } else { 3 }
            }
            None => 4,
        }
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
