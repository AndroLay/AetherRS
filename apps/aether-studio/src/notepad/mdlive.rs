//! Markdown while it is written: `**bold**` is bold, and its signs stay where they are, only paler. Nothing moves: the
//! editor keeps the widths of its normal font, so the caret, the selection, and wrapping know nothing about this.

pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const CODE: u8 = 4;
/// A sign of Markdown itself.
pub const SIGN: u8 = 8;
pub const STRUCK: u8 = 16;
pub const HEADING: u8 = 32;
pub const LINK: u8 = 64;
/// Line belongs to a fenced code block (distinguishes fenced code from inline `code` pills).
pub const FENCE_CODE: u8 = 128;

/// Longer lines are data, not text to read.
const LONGEST: usize = 4_000;

/// ATX heading level (1..=6) if `line` starts with `#..###### ` (after optional spaces), otherwise 0.
pub fn heading_level(line: &str) -> u8 {
    let b = line.as_bytes();
    let at = b.iter().take_while(|c| **c == b' ' || **c == b'\t').count();
    let rest = &b[at..];
    let n = rest.iter().take_while(|c| **c == b'#').count();
    if (1..=6).contains(&n) && rest.get(n).is_none_or(|c| *c == b' ') {
        n as u8
    } else {
        0
    }
}

/// Byte offset where the text content of a Markdown list/task/quote item begins (for hanging indent).
/// Returns 0 if `line` is not a list/task/quote item.
pub fn list_indent_bytes(line: &str) -> usize {
    let b = line.as_bytes();
    let mut at = b.iter().take_while(|c| **c == b' ' || **c == b'\t').count();
    let mut matched = false;
    loop {
        let rest = &b[at..];
        let spaced = |n: usize| rest.get(n).is_some_and(|c| *c == b' ' || *c == b'\t');
        let digits = rest.iter().take_while(|c| c.is_ascii_digit()).count();
        let n = match rest.first() {
            Some(b'>') if spaced(1) => 1,
            Some(b'-' | b'*' | b'+') if spaced(1) => 1,
            _ if (1..10).contains(&digits) && matches!(rest.get(digits), Some(b'.' | b')')) && spaced(digits + 1) => digits + 1,
            Some(b'[') if matched && matches!(rest.get(1), Some(b' ' | b'x' | b'X')) && rest.get(2) == Some(&b']') && spaced(3) => 3,
            _ => break,
        };
        matched = true;
        at += n;
        let ws = b[at..].iter().take_while(|c| **c == b' ' || **c == b'\t').count();
        at += ws;
    }
    if matched { at } else { 0 }
}

/// The sign that opens or closes a block of code: which character, and how many.
pub fn fence(line: &str) -> Option<(u8, usize)> {
    let t = line.trim_start_matches(' ');
    let c = *t.as_bytes().first()?;
    let n = t.bytes().take_while(|b| *b == c).count();
    ((c == b'`' || c == b'~') && n >= 3 && line.len() - t.len() < 4 && !(c == b'`' && t[n..].contains('`'))).then_some((c, n))
}

/// Goes from the block of code before a line to the one after it.
pub fn step(open: Option<(u8, usize)>, line: &str) -> Option<(u8, usize)> {
    match (open, fence(line)) {
        (None, f) => f,
        (Some((c, n)), Some((d, m))) if c == d && m >= n && line.trim().bytes().all(|b| b == c) => None,
        (open, _) => open,
    }
}

/// How every byte of a line looks. `inside`: it stands in a block of code.
pub fn looks(line: &str, inside: bool) -> Vec<u8> {
    let b = line.as_bytes();
    if inside || fence(line).is_some() {
        return vec![if fence(line).is_some() { CODE | SIGN | FENCE_CODE } else { CODE | FENCE_CODE }; b.len()];
    }
    let mut v = vec![0u8; b.len()];
    if b.len() > LONGEST {
        return v;
    }
    let mark = |v: &mut [u8], a: usize, e: usize, f: u8| v[a..e].iter_mut().for_each(|x| *x |= f);
    let mut at = b.iter().take_while(|c| **c == b' ' || **c == b'\t').count();
    // Signs at the beginning: quotes, lists, and boxes to tick, also one in the other.
    loop {
        let rest = &b[at..];
        let spaced = |n: usize| rest.get(n).is_none_or(|c| *c == b' ' || *c == b'\t');
        let digits = rest.iter().take_while(|c| c.is_ascii_digit()).count();
        let n = match rest.first() {
            Some(b'>') => 1,
            Some(b'-' | b'*' | b'+') if rest.len() > 1 && spaced(1) => 1,
            _ if (1..10).contains(&digits) && matches!(rest.get(digits), Some(b'.' | b')')) && rest.len() > digits + 1 && spaced(digits + 1) => digits + 1,
            Some(b'[') if at > 0 && matches!(rest.get(1), Some(b' ' | b'x' | b'X')) && rest.get(2) == Some(&b']') && spaced(3) => 3,
            _ => break,
        };
        mark(&mut v, at, at + n, SIGN | BOLD);
        at += n;
        at += b[at..].iter().take_while(|c| **c == b' ').count();
    }
    let rest = &b[at..];
    // "---", "***", and "===" are lines of their own.
    let bare: Vec<u8> = rest.iter().copied().filter(|c| *c != b' ').collect();
    if bare.len() >= 3 && matches!(bare[0], b'-' | b'*' | b'_' | b'=') && bare.iter().all(|c| *c == bare[0]) {
        mark(&mut v, at, b.len(), SIGN);
        return v;
    }
    let n = rest.iter().take_while(|c| **c == b'#').count();
    let mut all = 0;
    if (1..=6).contains(&n) && rest.get(n).is_none_or(|c| *c == b' ') {
        mark(&mut v, at, at + n, SIGN);
        at += n;
        all = HEADING | BOLD;
        mark(&mut v, at - n, b.len(), all);
    }
    inside_line(b, at, b.len(), all, &mut v, 0);
    v
}

fn inside_line(b: &[u8], from: usize, to: usize, with: u8, v: &mut [u8], depth: u32) {
    let set = |v: &mut [u8], a: usize, e: usize, f: u8| v[a..e].iter_mut().for_each(|x| *x |= f);
    set(v, from, to, with);
    if depth > 8 {
        return;
    }
    let word = |i: usize| b.get(i).is_some_and(|c| c.is_ascii_alphanumeric() || *c >= 0x80);
    let mut i = from;
    while i < to {
        let c = b[i];
        match c {
            b'\\' if i + 1 < to && b[i + 1].is_ascii_punctuation() => {
                set(v, i, i + 1, SIGN);
                i += 2;
            }
            b'`' => {
                let n = b[i..to].iter().take_while(|c| **c == b'`').count();
                // It ends at as many signs as it began with.
                let mut j = i + n;
                let end = loop {
                    let Some(k) = b[j..to].iter().position(|c| *c == b'`') else { break None };
                    let m = b[j + k..to].iter().take_while(|c| **c == b'`').count();
                    if m == n {
                        break Some(j + k);
                    }
                    j += k + m;
                };
                let Some(e) = end else {
                    i += n;
                    continue;
                };
                set(v, i, e + n, CODE);
                set(v, i, i + n, SIGN);
                set(v, e, e + n, SIGN);
                i = e + n;
            }
            b'*' | b'_' | b'~' => {
                let run = b[i..to].iter().take_while(|x| **x == c).count();
                let n = if c == b'~' { 2 } else { run.min(3) };
                let begins = run >= n && b.get(i + run).is_some_and(|x| *x != b' ') && i + run < to && !(c == b'_' && i > 0 && word(i - 1));
                let end = begins.then(|| closing(b, i + n, to, c, n)).flatten();
                let Some(e) = end else {
                    i += run;
                    continue;
                };
                set(v, i, i + n, SIGN);
                set(v, e, e + n, SIGN);
                let f = match (c, n) {
                    (b'~', _) => STRUCK,
                    (_, 1) => ITALIC,
                    (_, 2) => BOLD,
                    _ => BOLD | ITALIC,
                };
                inside_line(b, i + n, e, f, v, depth + 1);
                i = e + n;
            }
            b'[' => {
                // [text](address): the text is what counts.
                let close = b[i..to].iter().position(|x| *x == b']').map(|k| i + k);
                let end = close.filter(|c| b.get(c + 1) == Some(&b'(')).and_then(|c| b[c..to].iter().position(|x| *x == b')').map(|k| (c, c + k)));
                let Some((c, e)) = end else {
                    i += 1;
                    continue;
                };
                set(v, i, i + 1, SIGN);
                inside_line(b, i + 1, c, LINK, v, depth + 1);
                set(v, c, e + 1, SIGN);
                i = e + 1;
            }
            b'h' if (b[i..to].starts_with(b"https://") || b[i..to].starts_with(b"http://")) && !(i > 0 && word(i - 1)) => {
                let n = b[i..to].iter().take_while(|x| !matches!(**x, b' ' | b'<' | b'>' | b')' | b'"')).count();
                set(v, i, i + n, LINK);
                i += n;
            }
            _ => i += 1,
        }
    }
}

/// Where the same sign ends what began before `from`: right after a letter, not after a space.
fn closing(b: &[u8], from: usize, to: usize, c: u8, n: usize) -> Option<usize> {
    let mut i = from;
    while i < to {
        match b[i] {
            b'\\' => i += 2,
            // Signs in code are only letters.
            b'`' => i += 1 + b[i + 1..to].iter().position(|x| *x == b'`').map_or(0, |k| k + 1),
            x if x == c => {
                let run = b[i..to].iter().take_while(|x| **x == c).count();
                let after = b.get(i + run).is_some_and(|c| c.is_ascii_alphanumeric() || *c >= 0x80);
                let fits = run == n || run > n && n < 3 && run != 3 - n;
                if fits && i > from && b[i - 1] != b' ' && !(c == b'_' && after) {
                    return Some(i + run - n);
                }
                i += run;
            }
            _ => i += 1,
        }
    }
    None
}
