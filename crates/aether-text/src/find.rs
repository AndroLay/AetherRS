//! Find and replace (Ctrl+F / Ctrl+H): the query, the replacement, the matches and the current match. Matching
//! supports case sensitivity, whole words, and regular expressions, per line, without overlaps. Positions are `Pos`
//! (byte columns).

use crate::buffer::Pos;

/// The state of the search bar. `refresh` finds the matches again when the query or the text changed.
#[derive(Default)]
pub struct Find {
    /// The search bar is open.
    pub open: bool,
    /// The replace row is open too.
    pub replace: bool,
    /// Focus is in the replace field, not in the query.
    pub focus_repl: bool,
    /// Match case, whole words only, and regular expression mode.
    pub case: bool,
    pub word: bool,
    pub regex: bool,
    /// True when `regex` is enabled and `query` failed to parse.
    pub regex_err: bool,
    pub query: String,
    pub repl: String,
    /// Matches from top to bottom as (start, end exclusive).
    pub matches: Vec<(Pos, Pos)>,
    /// Index of the current match in `matches`.
    pub cur: usize,
    /// The buffer's version when `matches` was last worked out.
    pub ver: u64,
    /// Has to be worked out again on the next use.
    pub stale: bool,
}

impl Find {
    pub fn new() -> Find {
        Find::default()
    }

    /// Ctrl+F: opens the bar with focus in the query.
    pub fn open_find(&mut self) {
        self.open = true;
        self.focus_repl = false;
        self.stale = true;
    }

    /// Ctrl+H: opens the bar with the replace row.
    pub fn open_replace(&mut self) {
        self.open_find();
        self.replace = true;
    }

    /// Closes the bar and drops the results.
    pub fn close(&mut self) {
        self.open = false;
        self.replace = false;
        self.focus_repl = false;
        self.matches.clear();
        self.cur = 0;
        self.regex_err = false;
        self.stale = true;
    }

    /// Shows or hides the replace row.
    pub fn toggle_replace(&mut self) {
        self.replace = !self.replace;
        self.focus_repl = false;
    }

    /// Tab: moves focus between query and replacement. Only when the replace row is open.
    pub fn switch_field(&mut self) {
        if self.replace {
            self.focus_repl = !self.focus_repl;
        }
    }

    /// Marks the results as old. Called when the tab changes.
    pub fn mark_stale(&mut self) {
        self.stale = true;
    }

    /// Finds the matches again when they are stale or the buffer changed.
    pub fn refresh(&mut self, lines: &[String], ver: u64) {
        if !self.stale && self.ver == ver {
            return;
        }
        self.regex_err = false;
        if self.regex && !self.query.is_empty() {
            match find_all_regex(lines, &self.query, self.case, self.word) {
                Ok(m) => self.matches = m,
                Err(()) => {
                    self.matches.clear();
                    self.regex_err = true;
                }
            }
        } else {
            self.matches = find_all(lines, &self.query, self.case, self.word);
        }
        if self.cur >= self.matches.len() {
            self.cur = 0;
        }
        self.ver = ver;
        self.stale = false;
    }

    /// Picks the first match at or after `caret`; the very first one when there is none.
    pub fn first_from(&mut self, caret: Pos) {
        self.cur = self.matches.iter().position(|&(s, _)| s >= caret).unwrap_or(0);
    }

    /// Goes to the next (`fwd`) or previous match, wrapping around at the ends.
    pub fn step(&mut self, fwd: bool) {
        let n = self.matches.len();
        if n > 0 {
            self.cur = if fwd {
                (self.cur + 1) % n
            } else {
                (self.cur + n - 1) % n
            };
        }
    }

    /// The current match, if any.
    pub fn current(&self) -> Option<(Pos, Pos)> {
        self.matches.get(self.cur).copied()
    }

    /// Inserts typed or pasted text into the focused field. Control characters are dropped. True when the query
    /// changed.
    pub fn insert(&mut self, s: &str) -> bool {
        let clean: String = s.chars().filter(|c| !c.is_control()).collect();
        if clean.is_empty() {
            false
        } else if self.focus_repl {
            self.repl.push_str(&clean);
            false
        } else {
            self.query.push_str(&clean);
            self.stale = true;
            true
        }
    }

    /// Backspace in the focused field. True when the query changed.
    pub fn backspace(&mut self) -> bool {
        if self.focus_repl {
            self.repl.pop();
            false
        } else if self.query.pop().is_some() {
            self.stale = true;
            true
        } else {
            false
        }
    }

    /// Compact result label: "2/5", "0/0", "Invalid", or empty when query is empty.
    pub fn count_label(&self) -> String {
        if self.query.is_empty() {
            String::new()
        } else if self.regex_err {
            "Invalid".to_string()
        } else if self.matches.is_empty() {
            "0/0".to_string()
        } else {
            format!("{}/{}", self.cur + 1, self.matches.len())
        }
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Every match of `want` in `lines`. Per line, without overlaps.
pub fn find_all(lines: &[String], want: &str, case: bool, word: bool) -> Vec<(Pos, Pos)> {
    let fold = |c: char| if case { c } else { lower(c) };
    let needle: Vec<char> = want.chars().map(fold).collect();
    let in_word = |c: Option<&(usize, char)>| c.is_some_and(|c| is_word_char(c.1));
    let mut out = Vec::new();
    if needle.is_empty() {
        return out;
    }
    for (li, line) in lines.iter().enumerate() {
        // Byte offset and folded form of every character of the line.
        let hay: Vec<(usize, char)> = line.char_indices().map(|(i, c)| (i, fold(c))).collect();
        let mut i = 0;
        while i + needle.len() <= hay.len() {
            let hit = hay[i..i + needle.len()]
                .iter()
                .zip(&needle)
                .all(|(h, &n)| h.1 == n);
            // A whole word has no letter, digit or _ touching it on either side.
            let last = i + needle.len();
            let joined = (i > 0 && in_word(hay.get(i - 1)) && in_word(hay.get(i)))
                || (in_word(hay.get(last - 1)) && in_word(hay.get(last)));
            let hit = hit && !(word && joined);
            if hit {
                let end = hay.get(i + needle.len()).map_or(line.len(), |h| h.0);
                out.push((Pos::new(li, hay[i].0), Pos::new(li, end)));
                i += needle.len();
            } else {
                i += 1;
            }
        }
    }
    out
}

/// Compact linear-time Thompson NFA regex engine (zero external dependencies, immune to ReDoS).
/// Supports: literals, `.`, `*`, `+`, `?`, `^`, `$`, `[a-z]`, `[^...]`, `\d`, `\D`, `\w`, `\W`, `\s`, `\S`,
/// escapes, alternation `|`, and grouping `(...)`.
#[derive(Clone)]
enum Atom {
    Any,
    Lit(char),
    Digit(bool),
    Word(bool),
    Space(bool),
    Class { neg: bool, ranges: Vec<(char, char)>, chars: Vec<char> },
}

impl Atom {
    fn matches(&self, c: char, case: bool) -> bool {
        let fc = if case { c } else { lower(c) };
        match self {
            Atom::Any => c != '\n',
            Atom::Lit(x) => fc == *x,
            Atom::Digit(neg) => c.is_ascii_digit() ^ neg,
            Atom::Word(neg) => is_word_char(c) ^ neg,
            Atom::Space(neg) => c.is_whitespace() ^ neg,
            Atom::Class { neg, ranges, chars } => {
                let hit = chars.contains(&fc) || ranges.iter().any(|&(a, b)| fc >= a && fc <= b);
                hit ^ neg
            }
        }
    }
}

#[derive(Clone)]
enum Inst {
    Match,
    Atom(Atom, usize),
    AnchorStart(usize),
    AnchorEnd(usize),
    Split(usize, usize),
    Jmp(usize),
}

struct Prog {
    insts: Vec<Inst>,
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    case: bool,
    insts: Vec<Inst>,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }
    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += 1;
        Some(c)
    }
    fn fold(&self, c: char) -> char {
        if self.case { c } else { lower(c) }
    }
    fn emit(&mut self, inst: Inst) -> usize {
        let idx = self.insts.len();
        self.insts.push(inst);
        idx
    }
    fn parse_alt(&mut self) -> Result<(usize, Vec<usize>), ()> {
        let (mut s1, mut e1) = self.parse_seq()?;
        while self.peek() == Some('|') {
            self.next();
            let (s2, e2) = self.parse_seq()?;
            let sp = self.emit(Inst::Split(s1, s2));
            s1 = sp;
            e1.extend(e2);
        }
        Ok((s1, e1))
    }
    fn patch(&mut self, exits: &[usize], target: usize) {
        for &idx in exits {
            match &mut self.insts[idx] {
                Inst::Atom(_, out) | Inst::AnchorStart(out) | Inst::AnchorEnd(out) | Inst::Jmp(out) => *out = target,
                Inst::Split(_, out) => *out = target,
                Inst::Match => {}
            }
        }
    }
    fn parse_seq(&mut self) -> Result<(usize, Vec<usize>), ()> {
        let mut start: Option<usize> = None;
        let mut exits: Vec<usize> = Vec::new();
        while let Some(c) = self.peek() {
            if c == ')' || c == '|' {
                break;
            }
            let (s, e) = self.parse_quant()?;
            if start.is_none() {
                start = Some(s);
            } else {
                self.patch(&exits, s);
            }
            exits = e;
        }
        if let Some(s) = start {
            Ok((s, exits))
        } else {
            let j = self.emit(Inst::Jmp(0));
            Ok((j, vec![j]))
        }
    }
    fn parse_quant(&mut self) -> Result<(usize, Vec<usize>), ()> {
        let (s, e) = self.parse_primary()?;
        match self.peek() {
            Some('*') => {
                self.next();
                if self.peek() == Some('?') {
                    self.next();
                }
                let sp = self.emit(Inst::Split(s, 0));
                self.patch(&e, sp);
                Ok((sp, vec![sp]))
            }
            Some('+') => {
                self.next();
                if self.peek() == Some('?') {
                    self.next();
                }
                let sp = self.emit(Inst::Split(s, 0));
                self.patch(&e, sp);
                Ok((s, vec![sp]))
            }
            Some('?') => {
                self.next();
                if self.peek() == Some('?') {
                    self.next();
                }
                let sp = self.emit(Inst::Split(s, 0));
                let mut out = e;
                out.push(sp);
                Ok((sp, out))
            }
            _ => Ok((s, e)),
        }
    }
    fn parse_primary(&mut self) -> Result<(usize, Vec<usize>), ()> {
        let c = self.next().ok_or(())?;
        match c {
            '(' => {
                // Support non-capturing (?:...) smoothly.
                if self.peek() == Some('?') && self.chars.get(self.pos + 1) == Some(&':') {
                    self.pos += 2;
                }
                let inner = self.parse_alt()?;
                if self.next() != Some(')') {
                    return Err(());
                }
                Ok(inner)
            }
            '^' => {
                let idx = self.emit(Inst::AnchorStart(0));
                Ok((idx, vec![idx]))
            }
            '$' => {
                let idx = self.emit(Inst::AnchorEnd(0));
                Ok((idx, vec![idx]))
            }
            '.' => {
                let idx = self.emit(Inst::Atom(Atom::Any, 0));
                Ok((idx, vec![idx]))
            }
            '[' => {
                let atom = self.parse_class()?;
                let idx = self.emit(Inst::Atom(atom, 0));
                Ok((idx, vec![idx]))
            }
            '\\' => {
                let esc = self.next().ok_or(())?;
                let atom = self.escape_atom(esc);
                let idx = self.emit(Inst::Atom(atom, 0));
                Ok((idx, vec![idx]))
            }
            '*' | '+' | '?' | ')' | '|' => Err(()),
            lit => {
                let idx = self.emit(Inst::Atom(Atom::Lit(self.fold(lit)), 0));
                Ok((idx, vec![idx]))
            }
        }
    }
    fn escape_atom(&self, esc: char) -> Atom {
        match esc {
            'd' => Atom::Digit(false),
            'D' => Atom::Digit(true),
            'w' => Atom::Word(false),
            'W' => Atom::Word(true),
            's' => Atom::Space(false),
            'S' => Atom::Space(true),
            't' => Atom::Lit('\t'),
            'r' => Atom::Lit('\r'),
            'n' => Atom::Lit('\n'),
            other => Atom::Lit(self.fold(other)),
        }
    }
    fn parse_class(&mut self) -> Result<Atom, ()> {
        let neg = if self.peek() == Some('^') {
            self.next();
            true
        } else {
            false
        };
        let mut ranges = Vec::new();
        let mut chars = Vec::new();
        let mut first = true;
        while let Some(c) = self.next() {
            if c == ']' && !first {
                return Ok(Atom::Class { neg, ranges, chars });
            }
            first = false;
            let ch = if c == '\\' {
                match self.next().ok_or(())? {
                    'd' => {
                        ranges.push(('0', '9'));
                        continue;
                    }
                    's' => {
                        chars.extend([' ', '\t']);
                        continue;
                    }
                    'w' => {
                        ranges.push(('a', 'z'));
                        if self.case {
                            ranges.push(('A', 'Z'));
                        }
                        ranges.push(('0', '9'));
                        chars.push('_');
                        continue;
                    }
                    't' => '\t',
                    other => self.fold(other),
                }
            } else {
                self.fold(c)
            };
            if self.peek() == Some('-') && self.chars.get(self.pos + 1).is_some_and(|&x| x != ']') {
                self.next();
                let end_raw = self.next().ok_or(())?;
                let end = if end_raw == '\\' {
                    let esc = self.next().ok_or(())?;
                    self.fold(esc)
                } else {
                    self.fold(end_raw)
                };
                if ch <= end {
                    ranges.push((ch, end));
                } else {
                    ranges.push((end, ch));
                }
            } else {
                chars.push(ch);
            }
        }
        Err(())
    }
}

fn compile_regex(pat: &str, case: bool) -> Result<(Prog, usize), ()> {
    if pat.len() > 512 {
        return Err(());
    }
    let mut p = Parser { chars: pat.chars().collect(), pos: 0, case, insts: Vec::new() };
    let (start, exits) = p.parse_alt()?;
    if p.pos != p.chars.len() {
        return Err(());
    }
    let m = p.emit(Inst::Match);
    p.patch(&exits, m);
    Ok((Prog { insts: p.insts }, start))
}

fn add_state(prog: &Prog, states: &mut Vec<usize>, seen: &mut [u32], gen: u32, pc: usize, pos: usize, len: usize) {
    if seen[pc] == gen {
        return;
    }
    seen[pc] = gen;
    match prog.insts[pc] {
        Inst::Jmp(to) => add_state(prog, states, seen, gen, to, pos, len),
        Inst::Split(a, b) => {
            add_state(prog, states, seen, gen, a, pos, len);
            add_state(prog, states, seen, gen, b, pos, len);
        }
        Inst::AnchorStart(to) => {
            if pos == 0 {
                add_state(prog, states, seen, gen, to, pos, len);
            }
        }
        Inst::AnchorEnd(to) => {
            if pos == len {
                add_state(prog, states, seen, gen, to, pos, len);
            }
        }
        _ => states.push(pc),
    }
}

/// Longest match starting at `start_idx` in `hay`.
fn regex_match_at(prog: &Prog, start_pc: usize, hay: &[(usize, char)], start_idx: usize, case: bool) -> Option<usize> {
    let n = prog.insts.len();
    let mut cur: Vec<usize> = Vec::new();
    let mut next: Vec<usize> = Vec::new();
    let mut seen = vec![0u32; n];
    let mut gen = 1u32;
    add_state(prog, &mut cur, &mut seen, gen, start_pc, start_idx, hay.len());
    let mut best: Option<usize> = None;
    for i in start_idx..=hay.len() {
        if cur.iter().any(|&pc| matches!(prog.insts[pc], Inst::Match)) {
            best = Some(i);
        }
        if i == hay.len() || cur.is_empty() {
            break;
        }
        gen = gen.wrapping_add(1);
        next.clear();
        let ch = hay[i].1;
        for &pc in &cur {
            if let Inst::Atom(ref atom, to) = prog.insts[pc] {
                if atom.matches(ch, case) {
                    add_state(prog, &mut next, &mut seen, gen, to, i + 1, hay.len());
                }
            }
        }
        std::mem::swap(&mut cur, &mut next);
    }
    best
}

/// Every regex match of `pat` in `lines`. Per line, non-overlapping, skipping empty matches.
pub fn find_all_regex(lines: &[String], pat: &str, case: bool, word: bool) -> Result<Vec<(Pos, Pos)>, ()> {
    let (prog, start_pc) = compile_regex(pat, case)?;
    let in_word = |c: Option<&(usize, char)>| c.is_some_and(|c| is_word_char(c.1));
    let mut out = Vec::new();
    for (li, line) in lines.iter().enumerate() {
        let hay: Vec<(usize, char)> = line.char_indices().collect();
        let mut i = 0;
        while i < hay.len() {
            if let Some(end_idx) = regex_match_at(&prog, start_pc, &hay, i, case) {
                if end_idx > i {
                    let joined = (i > 0 && in_word(hay.get(i - 1)) && in_word(hay.get(i)))
                        || (in_word(hay.get(end_idx - 1)) && in_word(hay.get(end_idx)));
                    if !(word && joined) {
                        let b_start = hay[i].0;
                        let b_end = hay.get(end_idx).map_or(line.len(), |h| h.0);
                        out.push((Pos::new(li, b_start), Pos::new(li, b_end)));
                        i = end_idx;
                        continue;
                    }
                }
            }
            i += 1;
        }
    }
    Ok(out)
}

/// Lower case of one character. Expansions to several characters are not used.
fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_and_whole_words() {
        let l: Vec<String> = ["Cat cat concat", "cat_1 (CAT) c\u{e4}t"].map(String::from).to_vec();
        let n = |q: &str, case, word| find_all(&l, q, case, word).len();
        assert_eq!((n("cat", false, false), n("cat", true, false)), (5, 3));
        assert_eq!((n("cat", false, true), n("cat", true, true), n("Cat", true, true)), (3, 1, 1));
        assert_eq!(n("(CAT)", true, true), 1);
        assert_eq!(n("", false, false), 0);
        assert_eq!(find_all(&l, "\u{c4}T", false, false), [(Pos::new(1, 13), Pos::new(1, 16))]);
    }
}
