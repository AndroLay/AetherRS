//! Colors in code blocks: words of the language, texts, numbers, and comments. Line by line and without knowing the
//! language exactly; good enough to read, and quick.

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Plain,
    Word,
    Text,
    Number,
    Comment,
}

const WORDS: &[&str] = &[
    "abstract", "and", "as", "async", "await", "break", "case", "catch", "class", "const", "continue", "def", "default", "del", "do", "elif", "else", "enum", "except",
    "export", "extends", "extern", "false", "final", "finally", "fn", "for", "foreach", "from", "func", "function", "global", "if", "impl", "implements", "import", "in",
    "interface", "is", "lambda", "let", "loop", "match", "mod", "move", "mut", "namespace", "new", "nil", "none", "not", "null", "or", "override", "package", "param",
    "pass", "private", "protected", "pub", "public", "raise", "ref", "return", "self", "static", "struct", "super", "switch", "then", "this", "throw", "trait", "true",
    "try", "type", "typeof", "union", "unsafe", "use", "using", "var", "virtual", "void", "where", "while", "with", "yield", "select", "insert", "update", "delete",
    "create", "table", "values", "set", "join", "begin", "end", "echo", "fi", "done", "esac", "int", "bool", "char", "float", "double", "long", "string", "str", "usize",
    "i32", "u32", "i64", "u64", "f32", "f64", "u8",
];

/// What begins a comment in this language.
fn comment(lang: &str) -> &'static [&'static str] {
    match lang {
        "py" | "python" | "sh" | "bash" | "ps1" | "powershell" | "toml" | "yaml" | "yml" | "rb" | "ruby" | "r" | "perl" | "make" | "dockerfile" | "conf" => &["#"],
        "ini" | "asm" | "lisp" => &[";", "#"],
        "sql" | "lua" | "hs" | "haskell" => &["--"],
        "bat" | "cmd" => &["rem ", "REM ", "::"],
        "json" | "html" | "xml" | "css" | "md" | "text" | "txt" | "" => &[],
        _ => &["//", "/*"],
    }
}

/// Splits a line into pieces of one color. The pieces together are the line.
pub fn split<'a>(line: &'a str, lang: &str) -> Vec<(Kind, &'a str)> {
    let lang = lang.to_ascii_lowercase();
    let mut out: Vec<(Kind, &'a str)> = Vec::new();
    if matches!(lang.as_str(), "md" | "text" | "txt" | "") {
        return vec![(Kind::Plain, line)];
    }
    let marks = comment(&lang);
    let mut push = |k: Kind, s: &'a str| {
        if !s.is_empty() {
            out.push((k, s));
        }
    };
    let (mut i, mut plain) = (0, 0);
    while i < line.len() {
        let rest = &line[i..];
        let c = rest.chars().next().unwrap_or(' ');
        let before = line[..i].chars().next_back();
        let (k, n) = if marks.iter().any(|m| rest.starts_with(m)) && (c != '#' || before.is_none_or(|b| b.is_whitespace())) {
            (Kind::Comment, rest.len())
        } else if matches!(c, '"' | '\'' | '`') && !(c == '\'' && before.is_some_and(|b| b.is_alphanumeric())) {
            // To the same mark, a backslash takes away its meaning. Without an end (`&'a str`) it is no text.
            let mut esc = false;
            let end = rest.char_indices().skip(1).find(|&(_, x)| {
                let hit = x == c && !esc;
                esc = x == '\\' && !esc;
                hit
            });
            match end {
                Some((e, _)) => (Kind::Text, e + c.len_utf8()),
                None => (Kind::Plain, c.len_utf8()),
            }
        } else if c.is_ascii_digit() && before.is_none_or(|b| !b.is_alphanumeric() && b != '_') {
            (Kind::Number, rest.find(|x: char| !x.is_ascii_alphanumeric() && x != '.' && x != '_').unwrap_or(rest.len()))
        } else if c.is_alphabetic() || c == '_' {
            let n = rest.find(|x: char| !x.is_alphanumeric() && x != '_').unwrap_or(rest.len());
            let w = &rest[..n];
            let known = WORDS.contains(&w) || matches!(w, "True" | "False" | "None" | "Self") || lang == "sql" && WORDS.contains(&w.to_ascii_lowercase().as_str());
            (if known { Kind::Word } else { Kind::Plain }, n)
        } else {
            (Kind::Plain, c.len_utf8())
        };
        if k != Kind::Plain {
            push(Kind::Plain, &line[plain..i]);
            push(k, &line[i..i + n]);
            plain = i + n;
        }
        i += n;
    }
    push(Kind::Plain, &line[plain..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_split_by_meaning() {
        let k = |l: &str, lang: &str| split(l, lang).into_iter().filter(|p| p.0 != Kind::Plain).map(|(k, s)| (k, s.to_string())).collect::<Vec<_>>();
        let e = |k: Kind, s: &str| (k, s.to_string());
        assert_eq!(k(r#"let x = "a \" b"; // note"#, "rust"), [e(Kind::Word, "let"), e(Kind::Text, r#""a \" b""#), e(Kind::Comment, "// note")]);
        assert_eq!(k("def f(a1): return 0x1F # hi", "python"), [e(Kind::Word, "def"), e(Kind::Word, "return"), e(Kind::Number, "0x1F"), e(Kind::Comment, "# hi")]);
        assert_eq!(k("color: #fff", "css"), []);
        assert_eq!(k("SELECT a FROM b -- x", "sql"), [e(Kind::Word, "SELECT"), e(Kind::Word, "FROM"), e(Kind::Comment, "-- x")]);
        for (l, g) in [("caf\u{e9} = \"\u{1F600}\" # \u{e9}", "py"), ("'", "js"), ("", "c"), ("\u{4e2d}\u{6587} 12", "go")] {
            assert_eq!(split(l, g).iter().map(|p| p.1).collect::<String>(), l, "nothing gets lost");
        }
    }
}
