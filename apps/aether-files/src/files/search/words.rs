//! The filters in the search box, in the words that Windows knows in every language.
//!
//! Windows reads `kind:`, `size:` and `date:` only where its own language has those words, also when it is asked for
//! English: a Portuguese one looks for files named "kind:picture". Names of properties are the same everywhere.

const KINDS: &[(&str, &str)] = &[
    ("picture", "picture"),
    ("pictures", "picture"),
    ("video", "video"),
    ("videos", "video"),
    ("music", "music"),
    ("document", "document"),
    ("documents", "document"),
    ("folder", "folder"),
    ("folders", "folder"),
];

const DATES: &[(&str, &str)] = &[
    ("today", "Today"),
    ("yesterday", "Yesterday"),
    ("this week", "ThisWeek"),
    ("last week", "LastWeek"),
    ("this month", "ThisMonth"),
    ("last month", "LastMonth"),
    ("this year", "ThisYear"),
    ("last year", "LastYear"),
];

/// `text` with the filters we know under their real names. Everything else, and all in quotes, stays as it was typed.
pub(super) fn for_windows(text: &str) -> String {
    // Only ASCII letters change, so places in `low` are places in `text`.
    let low = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let (mut quoted, mut before, mut skip_to) = (false, ' ', 0);
    for (i, c) in text.char_indices() {
        if i < skip_to {
            continue;
        }
        if !quoted && (before.is_whitespace() || matches!(before, '(' | '-')) {
            if let Some((len, name)) = filter(&low[i..]) {
                out.push_str(&name);
                skip_to = i + len;
                before = ':';
                continue;
            }
        }
        quoted ^= c == '"';
        before = c;
        out.push(c);
    }
    out
}

/// The filter that `low` starts with: how much of it to replace, and with what.
fn filter(low: &str) -> Option<(usize, String)> {
    let (key, value) = low.split_once(':')?;
    let known = |list: &[(&str, &'static str)]| {
        let fits = |v: &str| value.strip_prefix(v).is_some_and(|rest| rest.is_empty() || rest.starts_with(|c: char| c.is_whitespace() || c == ')'));
        list.iter().find(|(v, _)| fits(v)).map(|(v, name)| (key.len() + 1 + v.len(), *name))
    };
    // A number, or a comparison with one. The key alone is replaced.
    let number = || value.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '<' | '>' | '=')).then_some(key.len() + 1);
    match key {
        "kind" => known(KINDS).map(|(len, name)| (len, format!("System.Kind:=System.Kind#{name}"))),
        "size" => number().map(|len| (len, "System.Size:".into())),
        "date" | "modified" => known(DATES)
            .map(|(len, name)| (len, format!("System.ItemDate:System.StructuredQueryType.DateTime#{name}")))
            .or_else(|| number().map(|len| (len, "System.ItemDate:".into()))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::for_windows;

    #[test]
    fn filters_get_their_real_names() {
        assert_eq!(for_windows("kind:picture"), "System.Kind:=System.Kind#picture");
        assert_eq!(for_windows("caf\u{e9} Kind:Folder size:>1MB"), "caf\u{e9} System.Kind:=System.Kind#folder System.Size:>1MB");
        assert_eq!(for_windows("a date:this week b"), "a System.ItemDate:System.StructuredQueryType.DateTime#ThisWeek b");
        assert_eq!(for_windows("date:>2026-01-01"), "System.ItemDate:>2026-01-01");
        assert_eq!(for_windows("modified:yesterday"), "System.ItemDate:System.StructuredQueryType.DateTime#Yesterday");
        assert_eq!(for_windows("(kind:music OR kind:video)"), "(System.Kind:=System.Kind#music OR System.Kind:=System.Kind#video)");
    }

    #[test]
    fn the_rest_stays_as_typed() {
        for t in ["", "report", "*.png", "\"kind:picture\"", "mankind:picture", "kind:pictured", "kind:", "tipo:imagem", "ext:.md", "size:empty"] {
            assert_eq!(for_windows(t), t);
        }
    }
}
