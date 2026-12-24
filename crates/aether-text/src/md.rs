//! Markdown parser for Notepad's preview, without dependencies. Text -> blocks (heading, paragraph, list, quote,
//! fenced code, rule, gap) -> inline spans with style flags (bold, italic, code, link). This module only produces
//! data; layout and colors are in `preview.rs`.
#![allow(dead_code)]

/// Style flags of an inline span (bits).
pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const CODE: u8 = 4;
pub const LINK: u8 = 8;
pub const STRIKE: u8 = 16;

/// A piece of text in one style.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub flags: u8,
}

/// Marker of a list item.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Marker {
    Bullet,
    Num(u32),
    Task(bool),
}

/// The kind of a callout: `> [!NOTE]`, `> [!TIP]`, `> [!WARNING]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Callout {
    Note,
    Tip,
    Warning,
}

/// One table cell: a list of spans.
pub type Cell = Vec<Span>;

/// One top-level block.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    H { level: u8, spans: Vec<Span> },
    P(Vec<Span>),
    Li { depth: u8, marker: Marker, spans: Vec<Span> },
    Quote(Vec<Span>),
    /// Quote with a title, `[!KIND]`. `spans` holds what follows the title.
    Callout { kind: Callout, spans: Vec<Span> },
    /// Fenced code block. `lang` = first word after the opening fence (empty when there is none).
    Code { lang: String, lines: Vec<String> },
    /// Pipe table. `head` = header row; `rows` = the other rows.
    Table { head: Vec<Cell>, rows: Vec<Vec<Cell>> },
    /// A picture on a line of its own. In the middle of a text only its description is shown.
    Img { alt: String, src: String },
    Rule,
    Gap,
}

/// The kind of the previous line. Decides whether this line continues the same block.
#[derive(Clone, Copy, PartialEq)]
enum Prev {
    None,
    Para,
    Quote,
    Item,
    Other,
}

/// Turns Markdown into a list of blocks. Gaps in a row are merged; gaps at the start and end are dropped.
pub fn parse(src: &str) -> Vec<Block> {
    let lines: Vec<&str> = src.lines().collect();
    let mut out: Vec<Block> = Vec::new();
    let mut prev = Prev::None;
    let mut i = 0;
    while i < lines.len() {
        let raw = lines[i];
        i += 1;
        let t = raw.trim();
        if t.is_empty() {
            gap(&mut out);
            prev = Prev::None;
        } else if t.starts_with("```") || t.starts_with("~~~") {
            // Fenced code block: everything up to the closing fence is taken as it is.
            let fc = t.as_bytes()[0];
            let n = t.bytes().take_while(|&b| b == fc).count();
            let lang = t[n..].split_whitespace().next().unwrap_or("").to_string();
            let mut body = Vec::new();
            while i < lines.len() {
                let lt = lines[i].trim();
                i += 1;
                if lt.len() >= n && lt.bytes().all(|b| b == fc) {
                    break;
                }
                body.push(lines[i - 1].to_string());
            }
            out.push(Block::Code { lang, lines: body });
            prev = Prev::Other;
        } else if let Some((level, body)) = heading(t) {
            out.push(Block::H { level, spans: inline(body) });
            prev = Prev::Other;
        } else if let Some((alt, src)) = picture(t) {
            out.push(Block::Img { alt, src });
            prev = Prev::Other;
        } else if is_rule(t) {
            out.push(Block::Rule);
            prev = Prev::Other;
        } else if t.contains('|') && i < lines.len() && is_delim(lines[i]) {
            // Pipe table: a header row, the separator `|---|`, then every row that contains `|`.
            let head = split_row(t);
            i += 1;
            let mut rows = Vec::new();
            while i < lines.len() && lines[i].contains('|') && !lines[i].trim().is_empty() {
                rows.push(split_row(lines[i].trim()));
                i += 1;
            }
            out.push(Block::Table { head, rows });
            prev = Prev::Other;
        } else if t.starts_with('>') {
            let body_text = t.trim_start_matches(|c: char| c == '>' || c == ' ');
            if let Some((kind, rest)) = callout(body_text) {
                out.push(Block::Callout { kind, spans: inline(rest) });
                prev = Prev::Quote;
                continue;
            }
            let body = inline(body_text);
            match out.last_mut() {
                Some(Block::Callout { spans, .. }) if prev == Prev::Quote => join(spans, body),
                Some(Block::Quote(sp)) if prev == Prev::Quote => join(sp, body),
                _ => out.push(Block::Quote(body)),
            }
            prev = Prev::Quote;
        } else if let Some((depth, marker, body)) = item(raw, t) {
            out.push(Block::Li { depth, marker, spans: inline(body) });
            prev = Prev::Item;
        } else {
            let body = inline(t);
            let rest = match out.last_mut() {
                Some(Block::P(sp)) if prev == Prev::Para => {
                    join(sp, body);
                    None
                }
                Some(Block::Li { spans, .. }) if prev == Prev::Item && indent(raw) >= 2 => {
                    join(spans, body);
                    None
                }
                _ => Some(body),
            };
            if let Some(body) = rest {
                out.push(Block::P(body));
            }
            prev = Prev::Para;
        }
    }
    if matches!(out.last(), Some(Block::Gap)) {
        out.pop();
    }
    out
}

/// Width of the indentation (space = 1, tab = 4).
fn indent(s: &str) -> usize {
    s.chars()
        .take_while(|c| c.is_whitespace())
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum()
}

/// ATX heading (`#` to `######`). A closing `#` after a space is dropped.
/// `![description](file)` and nothing else on the line.
fn picture(t: &str) -> Option<(String, String)> {
    let cs: Vec<char> = t.chars().collect();
    if cs.first() != Some(&'!') || cs.get(1) != Some(&'[') {
        return None;
    }
    let (close, after) = bracket(&cs, 1)?;
    (after == cs.len()).then(|| (cs[2..close].iter().collect(), cs[close + 2..after - 1].iter().collect()))
}

/// The headings of a text with the number of their line, for a table of contents. Code blocks have none.
pub fn contents(src: &str) -> Vec<(usize, u8, String)> {
    let mut out = Vec::new();
    let mut fence: Option<(u8, usize)> = None;
    for (n, l) in src.lines().enumerate() {
        let t = l.trim();
        if t.starts_with("```") || t.starts_with("~~~") {
            let (c, k) = (t.as_bytes()[0], t.bytes().take_while(|b| *b == t.as_bytes()[0]).count());
            match fence {
                None => fence = Some((c, k)),
                Some((fc, fk)) if fc == c && k >= fk && t.len() == k => fence = None,
                _ => {}
            }
        } else if let Some((level, body)) = heading(t).filter(|h| fence.is_none() && !h.1.is_empty()) {
            out.push((n, level, inline(body).into_iter().map(|s| s.text).collect()));
        }
    }
    out
}

fn heading(t: &str) -> Option<(u8, &str)> {
    let level = t.bytes().take_while(|&b| b == b'#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let rest = &t[level..];
    if !rest.is_empty() && !rest.starts_with(' ') {
        return None;
    }
    let body = rest.trim();
    let bare = body.trim_end_matches('#');
    let body = if bare.is_empty() || bare.ends_with(' ') {
        bare.trim_end()
    } else {
        body
    };
    Some((level as u8, body))
}

/// Horizontal rule: three or more `-`, `*` or `_`, spaces allowed.
fn is_rule(t: &str) -> bool {
    let s: Vec<char> = t.chars().filter(|c| !c.is_whitespace()).collect();
    s.len() >= 3 && ['-', '*', '_'].iter().any(|&m| s.iter().all(|&c| c == m))
}

/// List item: `- `, `* `, `+ `, `1. ` or `1) `. The depth comes from the indentation (2 spaces per level).
fn item<'a>(raw: &str, t: &'a str) -> Option<(u8, Marker, &'a str)> {
    let depth = (indent(raw) / 2).min(6) as u8;
    let b = t.as_bytes();
    if b.len() >= 2 && matches!(b[0], b'-' | b'*' | b'+') && b[1] == b' ' {
        let (marker, rest) = task(&t[2..]);
        return Some((depth, marker, rest));
    }
    let digits = b.iter().take_while(|c| c.is_ascii_digit()).count();
    if (1..=9).contains(&digits)
        && b.len() > digits + 1
        && matches!(b[digits], b'.' | b')')
        && b[digits + 1] == b' '
    {
        let n: u32 = t[..digits].parse().ok()?;
        return Some((depth, Marker::Num(n), t[digits + 2..].trim_start()));
    }
    None
}

/// Task box `[ ]` or `[x]` at the start of an item.
fn task(rest: &str) -> (Marker, &str) {
    let b = rest.as_bytes();
    if b.len() >= 3 && b[0] == b'[' && b[2] == b']' && matches!(b[1], b' ' | b'x' | b'X') {
        return (Marker::Task(b[1] != b' '), rest[3..].trim_start());
    }
    (Marker::Bullet, rest.trim_start())
}

/// Joins `more` to `dst` with one space (lines of one paragraph).
fn join(dst: &mut Vec<Span>, more: Vec<Span>) {
    push_str(dst, " ", 0);
    for s in more {
        push_str(dst, &s.text, s.flags);
    }
}

/// Table separator: only `|`, `-`, `:` and spaces, with at least one `-`.
fn is_delim(line: &str) -> bool {
    let t = line.trim();
    t.contains('-') && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

/// Splits a table row into cells. Pipes at the ends of the row are ignored.
fn split_row(t: &str) -> Vec<Cell> {
    let s = t.trim();
    let s = s.strip_prefix('|').unwrap_or(s);
    let s = s.strip_suffix('|').unwrap_or(s);
    s.split('|').map(|c| inline(c.trim())).collect()
}

/// Callout title at the start of a quote: `[!NOTE]`, `[!TIP]` or `[!WARNING]`. Gives the kind and the rest of the
/// text.
fn callout(body: &str) -> Option<(Callout, &str)> {
    let rest = body.strip_prefix("[!")?;
    let end = rest.find(']')?;
    let kind = match rest[..end].to_ascii_uppercase().as_str() {
        "NOTE" => Callout::Note,
        "TIP" => Callout::Tip,
        "WARNING" => Callout::Warning,
        _ => return None,
    };
    Some((kind, rest[end + 1..].trim()))
}

/// Finds the `n`th task box (from 0, in document order, outside code blocks and quotes). Gives (line index, byte
/// offset of `[`). The character at offset+1 is ' ', 'x' or 'X'.
pub fn find_task(lines: &[String], n: usize) -> Option<(usize, usize)> {
    let mut fence: Option<(u8, usize)> = None;
    let mut k = 0;
    for (li, line) in lines.iter().enumerate() {
        let t = line.trim();
        if let Some((fc, cnt)) = fence {
            if t.len() >= cnt && t.bytes().all(|b| b == fc) {
                fence = None;
            }
            continue;
        }
        if t.starts_with("```") || t.starts_with("~~~") {
            let fc = t.as_bytes()[0];
            fence = Some((fc, t.bytes().take_while(|&b| b == fc).count()));
            continue;
        }
        if t.starts_with('>') || heading(t).is_some() {
            continue;
        }
        if !matches!(item(line.as_str(), t), Some((_, Marker::Task(_), _))) {
            continue;
        }
        if k == n {
            return line.find('[').map(|pos| (li, pos));
        }
        k += 1;
    }
    None
}

/// Adds a Gap, unless the last block is one or there is no block yet.
fn gap(out: &mut Vec<Block>) {
    if !out.is_empty() && !matches!(out.last(), Some(Block::Gap)) {
        out.push(Block::Gap);
    }
}

/// Splits inline text into spans.
fn inline(s: &str) -> Vec<Span> {
    let cs: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    walk(&cs, 0, &mut out);
    out
}

/// Inline scanner. `flags` is the style of what is around it (recursive for the inside of links and emphasis).
fn walk(cs: &[char], flags: u8, out: &mut Vec<Span>) {
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        // Escape: `\` before ASCII punctuation makes it a normal character.
        if c == '\\' && cs.get(i + 1).is_some_and(|x| x.is_ascii_punctuation()) {
            push_char(out, cs[i + 1], flags);
            i += 2;
            continue;
        }
        match c {
            '`' => {
                let n = run(cs, i, '`');
                match code_close(cs, i + n, n) {
                    Some(j) => {
                        push_str(out, &code_text(&cs[i + n..j]), flags | CODE);
                        i = j + n;
                    }
                    None => {
                        for _ in 0..n {
                            push_char(out, '`', flags);
                        }
                        i += n;
                    }
                }
                continue;
            }
            '!' if cs.get(i + 1) == Some(&'[') => {
                // Image: show the alt text.
                if let Some((close, after)) = bracket(cs, i + 1) {
                    walk(&cs[i + 2..close], flags, out);
                    i = after;
                    continue;
                }
            }
            '[' => {
                // Link: show its text in the link style.
                if let Some((close, after)) = bracket(cs, i) {
                    walk(&cs[i + 1..close], flags | LINK, out);
                    i = after;
                    continue;
                }
            }
            '<' => {
                // Automatic link <https://...>.
                if let Some(end) = cs[i..].iter().position(|&x| x == '>').map(|k| i + k) {
                    let inner: String = cs[i + 1..end].iter().collect();
                    if inner.starts_with("http://") || inner.starts_with("https://") {
                        push_str(out, &inner, flags | LINK);
                        i = end + 1;
                        continue;
                    }
                }
            }
            '~' if cs.get(i + 1) == Some(&'~') => {
                // Strikethrough: `~~text~~`. No space before the closing marker.
                if let Some(j) = strike_close(cs, i + 2) {
                    walk(&cs[i + 2..j], flags | STRIKE, out);
                    i = j + 2;
                    continue;
                }
            }
            '*' | '_' => {
                if let Some((n, j)) = emphasis(cs, i) {
                    let add = match n {
                        1 => ITALIC,
                        2 => BOLD,
                        _ => BOLD | ITALIC,
                    };
                    walk(&cs[i + n..j], flags | add, out);
                    i = j + n;
                    continue;
                }
            }
            _ => {}
        }
        push_char(out, c, flags);
        i += 1;
    }
}

/// The closing `~~`, searched from `from`. The text can't be empty and there is no space before the closing marker.
fn strike_close(cs: &[char], from: usize) -> Option<usize> {
    let mut j = from + 1;
    while j + 1 < cs.len() {
        if cs[j] == '~' && cs[j + 1] == '~' && !cs[j - 1].is_whitespace() && j > from {
            return Some(j);
        }
        j += 1;
    }
    None
}

/// How many `c` follow each other from `i`.
fn run(cs: &[char], i: usize, c: char) -> usize {
    cs[i..].iter().take_while(|&&x| x == c).count()
}

/// End of inline code: a run of exactly `n` backticks at or after `from`.
fn code_close(cs: &[char], from: usize, n: usize) -> Option<usize> {
    let mut j = from;
    while j < cs.len() {
        if cs[j] == '`' {
            let r = run(cs, j, '`');
            if r == n {
                return Some(j);
            }
            j += r;
        } else {
            j += 1;
        }
    }
    None
}

/// The text of inline code. One space at each end is dropped when both are there (CommonMark).
fn code_text(s: &[char]) -> String {
    let n = s.len();
    let t = if n >= 2 && s[0] == ' ' && s[n - 1] == ' ' && s.iter().any(|&c| c != ' ') {
        &s[1..n - 1]
    } else {
        s
    };
    t.iter().collect()
}

/// The pair `[text](target)` opened at `open` (index of '['). Gives (index of ']', index after ')').
fn bracket(cs: &[char], open: usize) -> Option<(usize, usize)> {
    let mut depth = 0i32;
    let mut close = None;
    for (k, &c) in cs.iter().enumerate().skip(open) {
        match c {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(k);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    if cs.get(close + 1) != Some(&'(') {
        return None;
    }
    let mut pd = 0i32;
    for (k, &c) in cs.iter().enumerate().skip(close + 1) {
        match c {
            '(' => pd += 1,
            ')' => {
                pd -= 1;
                if pd == 0 {
                    return Some((close, k + 1));
                }
            }
            _ => {}
        }
    }
    None
}

/// Emphasis opened at `i`: (number of opening characters, index of the closing ones). An opening `_` has to be at the
/// start of a word.
fn emphasis(cs: &[char], i: usize) -> Option<(usize, usize)> {
    let c = cs[i];
    if c == '_' && i > 0 && cs[i - 1].is_alphanumeric() {
        return None;
    }
    let top = run(cs, i, c).min(3);
    (1..=top).rev().find_map(|n| {
        let from = i + n;
        if cs.get(from).map_or(true, |x| x.is_whitespace() || *x == c) {
            return None;
        }
        closer(cs, from, c, n).map(|j| (n, j))
    })
}

/// The closing `n` characters `c`, searched from `from`. No space or `c` before them and no `c` after them. For `_`
/// no letter may follow either.
fn closer(cs: &[char], from: usize, c: char, n: usize) -> Option<usize> {
    let mut j = from;
    while j + n <= cs.len() {
        let ok = cs[j..j + n].iter().all(|&x| x == c)
            && !cs[j - 1].is_whitespace()
            && cs[j - 1] != c
            && cs.get(j + n).map_or(true, |&x| x != c)
            && (c != '_' || cs.get(j + n).map_or(true, |x| !x.is_alphanumeric()));
        if ok {
            return Some(j);
        }
        j += 1;
    }
    None
}

/// Adds text to `out`, merged into the last span when the style is the same.
fn push_str(out: &mut Vec<Span>, s: &str, flags: u8) {
    if s.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut() {
        if last.flags == flags {
            last.text.push_str(s);
            return;
        }
    }
    out.push(Span {
        text: s.to_string(),
        flags,
    });
}

fn push_char(out: &mut Vec<Span>, c: char, flags: u8) {
    let mut b = [0u8; 4];
    push_str(out, c.encode_utf8(&mut b), flags);
}
