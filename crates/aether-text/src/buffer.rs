//! Text buffer: lines, caret, selection, and undo/redo built on replace operations. Columns are UTF-8 byte offsets;
//! `goal` keeps the character column for moving up and down.
#![allow(dead_code)]

/// A position: line index and byte offset within the line.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct Pos {
    pub line: usize,
    pub col: usize,
}

impl Pos {
    pub const fn new(line: usize, col: usize) -> Pos {
        Pos { line, col }
    }
}

/// One replace operation: the text `old` at `at` became `new`.
#[derive(Clone, Debug)]
struct Entry {
    at: Pos,
    old: String,
    new: String,
}

/// Most undo steps kept; beyond this the oldest is dropped.
const UNDO_MAX: usize = 1000;

/// Character class for moving by word: 0 space, 1 letter/digit/underscore, 2 anything else.
fn cls(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

/// The position after `s` has been inserted at `at`.
pub fn end_of(at: Pos, s: &str) -> Pos {
    match s.rfind('\n') {
        None => Pos::new(at.line, at.col + s.len()),
        Some(i) => Pos::new(at.line + s.matches('\n').count(), s.len() - i - 1),
    }
}

/// The character boundary before `col`.
fn prev_b(s: &str, col: usize) -> usize {
    let n = col.min(s.len());
    if n == 0 {
        return 0;
    }
    let mut c = n - 1;
    while !s.is_char_boundary(c) {
        c -= 1;
    }
    c
}

/// The character boundary after `col`.
fn next_b(s: &str, col: usize) -> usize {
    let mut c = col + 1;
    while c < s.len() && !s.is_char_boundary(c) {
        c += 1;
    }
    c.min(s.len())
}

/// How many bytes of indentation can be removed: one tab or up to four spaces.
fn outdent_len(s: &str) -> usize {
    if s.starts_with('\t') {
        1
    } else {
        s.bytes().take(4).take_while(|&b| b == b' ').count()
    }
}

/// The document's buffer. Every change goes through `edit`, so undo and `ver` stay consistent.
pub struct Buffer {
    pub lines: Vec<String>,
    pub cur: Pos,
    pub anchor: Pos,
    /// Goes up with every change; used as a cache key.
    pub ver: u64,
    /// The character column remembered for moving up and down.
    pub goal: usize,
    /// True when the last change was plain typing (it may be merged in undo).
    pub typing: bool,
    undo: Vec<Entry>,
    redo: Vec<Entry>,
}

impl Buffer {
    /// Makes a buffer from text with LF line ends.
    pub fn new(text: &str) -> Buffer {
        Buffer {
            lines: text.split('\n').map(str::to_string).collect(),
            cur: Pos::default(),
            anchor: Pos::default(),
            ver: 0,
            goal: 0,
            typing: false,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    /// The whole text, with '\n' between lines.
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    /// A single empty line.
    pub fn is_empty(&self) -> bool {
        self.lines.len() == 1 && self.lines[0].is_empty()
    }

    /// The selection in order; None without a selection.
    pub fn sel(&self) -> Option<(Pos, Pos)> {
        if self.anchor == self.cur {
            None
        } else {
            Some((self.anchor.min(self.cur), self.anchor.max(self.cur)))
        }
    }

    /// The selected text (empty without a selection).
    pub fn sel_text(&self) -> String {
        match self.sel() {
            Some((a, b)) => self.range_text(a, b),
            None => String::new(),
        }
    }

    /// How many characters come before `p` on its line.
    pub fn char_col(&self, p: Pos) -> usize {
        self.lines[p.line][..p.col].chars().count()
    }

    /// Makes a position valid: the line exists and the column is on a character boundary.
    pub fn clamp(&self, p: Pos) -> Pos {
        let line = p.line.min(self.lines.len() - 1);
        let s = &self.lines[line];
        let mut col = p.col.min(s.len());
        while !s.is_char_boundary(col) {
            col -= 1;
        }
        Pos::new(line, col)
    }

    /// The text between two positions (a <= b).
    fn range_text(&self, a: Pos, b: Pos) -> String {
        if a.line == b.line {
            return self.lines[a.line][a.col..b.col].to_string();
        }
        let mut s = self.lines[a.line][a.col..].to_string();
        for l in a.line + 1..b.line {
            s.push('\n');
            s.push_str(&self.lines[l]);
        }
        s.push('\n');
        s.push_str(&self.lines[b.line][..b.col]);
        s
    }

    /// Replaces [a, b) with `ins` without recording an undo step.
    fn splice(&mut self, a: Pos, b: Pos, ins: &str) {
        let mut joined = String::with_capacity(self.lines[a.line].len() + ins.len());
        joined.push_str(&self.lines[a.line][..a.col]);
        joined.push_str(ins);
        joined.push_str(&self.lines[b.line][b.col..]);
        let parts: Vec<String> = joined.split('\n').map(str::to_string).collect();
        let _ = self.lines.splice(a.line..=b.line, parts);
    }

    /// After a change: update the goal column, the version and the typing state.
    fn after(&mut self, typed: bool) {
        self.goal = self.char_col(self.cur);
        self.ver += 1;
        self.typing = typed;
    }

    /// The core operation: replace [a, b) with `ins`. `typed` marks plain typing.
    fn edit(&mut self, a: Pos, b: Pos, ins: &str, typed: bool) {
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        let old = self.range_text(a, b);
        if old.is_empty() && ins.is_empty() {
            return;
        }
        self.splice(a, b, ins);
        let end = end_of(a, ins);
        let mut merged = false;
        if typed && self.typing && old.is_empty() && !ins.contains('\n') {
            if let Some(e) = self.undo.last_mut() {
                let adjacent = end_of(e.at, &e.new) == a;
                let same = e.new.chars().last().map(cls) == ins.chars().next().map(cls);
                if e.old.is_empty() && !e.new.is_empty() && adjacent && same {
                    e.new.push_str(ins);
                    merged = true;
                }
            }
        }
        if !merged {
            self.undo.push(Entry { at: a, old, new: ins.to_string() });
            if self.undo.len() > UNDO_MAX {
                self.undo.drain(..UNDO_MAX / 5);
            }
        }
        self.redo.clear();
        self.cur = end;
        self.anchor = end;
        self.after(typed);
    }

    /// Undoes the last operation.
    pub fn undo(&mut self) -> bool {
        let Some(e) = self.undo.pop() else {
            return false;
        };
        self.splice(e.at, end_of(e.at, &e.new), &e.old);
        self.cur = end_of(e.at, &e.old);
        self.anchor = self.cur;
        self.after(false);
        self.redo.push(e);
        true
    }

    /// Repeats an undone operation.
    pub fn redo(&mut self) -> bool {
        let Some(e) = self.redo.pop() else {
            return false;
        };
        self.splice(e.at, end_of(e.at, &e.old), &e.new);
        self.cur = end_of(e.at, &e.new);
        self.anchor = self.cur;
        self.after(false);
        self.undo.push(e);
        true
    }

    /// Moves the caret; `extend` keeps the selection's anchor (Shift).
    pub fn move_to(&mut self, p: Pos, extend: bool) {
        let p = self.clamp(p);
        self.cur = p;
        if !extend {
            self.anchor = p;
        }
        self.goal = self.char_col(p);
        self.typing = false;
    }

    /// Sets anchor and caret together (click, drag, search result).
    pub fn set_sel(&mut self, anchor: Pos, cur: Pos) {
        self.anchor = self.clamp(anchor);
        self.cur = self.clamp(cur);
        self.goal = self.char_col(self.cur);
        self.typing = false;
    }

    /// One character to the right (to the next line at the end of a line).
    fn next_pos(&self, p: Pos) -> Pos {
        let s = &self.lines[p.line];
        if p.col < s.len() {
            Pos::new(p.line, next_b(s, p.col))
        } else if p.line + 1 < self.lines.len() {
            Pos::new(p.line + 1, 0)
        } else {
            p
        }
    }

    /// One character to the left (to the previous line at the start of a line).
    fn prev_pos(&self, p: Pos) -> Pos {
        if p.col > 0 {
            Pos::new(p.line, prev_b(&self.lines[p.line], p.col))
        } else if p.line > 0 {
            Pos::new(p.line - 1, self.lines[p.line - 1].len())
        } else {
            p
        }
    }

    /// The start of the word to the left of `p`.
    fn word_left(&self, p: Pos) -> Pos {
        if p.col == 0 {
            return self.prev_pos(p);
        }
        let s = &self.lines[p.line][..p.col];
        let cs: Vec<char> = s.chars().collect();
        let mut i = cs.len();
        while i > 0 && cs[i - 1].is_whitespace() {
            i -= 1;
        }
        if i > 0 {
            let k = cls(cs[i - 1]);
            while i > 0 && cls(cs[i - 1]) == k {
                i -= 1;
            }
        }
        Pos::new(p.line, s.char_indices().nth(i).map_or(s.len(), |(b, _)| b))
    }

    /// The end of the word to the right of `p`.
    fn word_right(&self, p: Pos) -> Pos {
        let s = &self.lines[p.line];
        if p.col >= s.len() {
            return self.next_pos(p);
        }
        let rest = &s[p.col..];
        let cs: Vec<char> = rest.chars().collect();
        let mut i = 0;
        while i < cs.len() && cs[i].is_whitespace() {
            i += 1;
        }
        if i < cs.len() {
            let k = cls(cs[i]);
            while i < cs.len() && cls(cs[i]) == k && !cs[i].is_whitespace() {
                i += 1;
            }
        }
        let off = rest.char_indices().nth(i).map_or(rest.len(), |(b, _)| b);
        Pos::new(p.line, p.col + off)
    }

    /// Moves left or right by a character or a word. Without Shift a selection collapses to its edge.
    pub fn move_h(&mut self, fwd: bool, word: bool, extend: bool) {
        if !extend && !word {
            if let Some((a, b)) = self.sel() {
                self.move_to(if fwd { b } else { a }, false);
                return;
            }
        }
        let p = match (fwd, word) {
            (true, true) => self.word_right(self.cur),
            (false, true) => self.word_left(self.cur),
            (true, false) => self.next_pos(self.cur),
            (false, false) => self.prev_pos(self.cur),
        };
        self.move_to(p, extend);
    }

    /// Moves `n` lines (negative = up) and keeps the `goal` column.
    pub fn move_lines(&mut self, n: isize, extend: bool) {
        let last = (self.lines.len() - 1) as isize;
        let line = (self.cur.line as isize + n).clamp(0, last) as usize;
        let col = Self::byte_of(&self.lines[line], self.goal);
        let goal = self.goal;
        self.move_to(Pos::new(line, col), extend);
        self.goal = goal;
    }

    /// The byte offset of the `n`th character column.
    fn byte_of(s: &str, n: usize) -> usize {
        s.char_indices().nth(n).map_or(s.len(), |(b, _)| b)
    }

    /// Start or end of the caret's line.
    pub fn line_edge(&mut self, end: bool, extend: bool) {
        let l = self.cur.line;
        let col = if end { self.lines[l].len() } else { 0 };
        self.move_to(Pos::new(l, col), extend);
    }

    /// Start or end of the document.
    pub fn doc_edge(&mut self, end: bool, extend: bool) {
        let p = if end {
            let l = self.lines.len() - 1;
            Pos::new(l, self.lines[l].len())
        } else {
            Pos::default()
        };
        self.move_to(p, extend);
    }

    /// Selects the whole document.
    pub fn select_all(&mut self) {
        self.doc_edge(false, false);
        let mut end = self.lines.len() - 1;
        if end == 0 && self.lines[0].is_empty() {
            return;
        }
        end = end.max(0);
        self.doc_edge(true, true);
        let _ = end;
    }

    /// Selects the word at `p` (double click).
    pub fn select_word(&mut self, p: Pos) {
        let p = self.clamp(p);
        let s = &self.lines[p.line];
        let cs: Vec<(usize, char)> = s.char_indices().collect();
        if cs.is_empty() {
            self.set_sel(p, p);
            return;
        }
        let i = cs.iter().position(|&(b, _)| b >= p.col).unwrap_or(cs.len()).min(cs.len() - 1);
        let k = cls(cs[i].1);
        let mut lo = i;
        while lo > 0 && cls(cs[lo - 1].1) == k {
            lo -= 1;
        }
        let mut hi = i + 1;
        while hi < cs.len() && cls(cs[hi].1) == k {
            hi += 1;
        }
        let end = if hi < cs.len() { cs[hi].0 } else { s.len() };
        let start = cs[lo].0;
        self.set_sel(Pos::new(p.line, start), Pos::new(p.line, end));
    }

    /// Inserts text; replaces the selection when there is one.
    pub fn insert(&mut self, s: &str, typed: bool) {
        let (a, b) = self.sel().unwrap_or((self.cur, self.cur));
        self.edit(a, b, s, typed);
    }

    /// Enter: a new line (no automatic indentation).
    pub fn newline(&mut self) {
        self.insert("\n", false);
    }

    /// Backspace: deletes the selection, or the character before the caret.
    pub fn backspace(&mut self) {
        if self.sel().is_some() {
            self.insert("", false);
            return;
        }
        let p = self.cur;
        let from = self.prev_pos(p);
        if from != p {
            self.edit(from, p, "", false);
        }
    }

    /// Delete: deletes the selection, or the character after the caret.
    pub fn delete(&mut self) {
        if self.sel().is_some() {
            self.insert("", false);
            return;
        }
        let p = self.cur;
        let to = self.next_pos(p);
        if to != p {
            self.edit(p, to, "", false);
        }
    }

    /// Deletes a word to the left (Ctrl+Backspace) or right (Ctrl+Delete).
    pub fn delete_word(&mut self, back: bool) {
        if self.sel().is_some() {
            self.insert("", false);
            return;
        }
        let p = self.cur;
        let (a, b) = if back {
            (self.word_left(p), p)
        } else {
            (p, self.word_right(p))
        };
        if a != b {
            self.edit(a, b, "", false);
        }
    }

    /// Replaces a range directly (used by find and replace).
    pub fn replace_range(&mut self, a: Pos, b: Pos, s: &str) {
        self.edit(a, b, s, false);
    }

    /// Tab: inserts a tab, or indents the selected lines. Shift+Tab moves them back. A selected block changes in one
    /// undo step.
    pub fn indent(&mut self, back: bool) {
        let Some((a, b)) = self.sel() else {
            let l = self.cur.line;
            if !back {
                self.insert("\t", false);
                return;
            }
            let n = outdent_len(&self.lines[l]);
            if n > 0 {
                let c = self.cur.col;
                self.edit(Pos::new(l, 0), Pos::new(l, n), "", false);
                self.move_to(Pos::new(l, c.saturating_sub(n)), false);
            }
            return;
        };
        let mut l1 = b.line;
        if b.col == 0 && b.line > a.line {
            l1 -= 1;
        }
        let mut out = String::new();
        for l in a.line..=l1 {
            if l > a.line {
                out.push('\n');
            }
            let s = &self.lines[l];
            if back {
                out.push_str(&s[outdent_len(s)..]);
            } else {
                out.push('\t');
                out.push_str(s);
            }
        }
        let last_len = out.rsplit('\n').next().map_or(0, |x| x.len());
        let end = Pos::new(l1, self.lines[l1].len());
        self.edit(Pos::new(a.line, 0), end, &out, false);
        self.set_sel(Pos::new(a.line, 0), Pos::new(l1, last_len));
    }

    /// Wraps the selection in a marker (B, I, `code`). Without a selection a pair of markers is inserted.
    pub fn wrap(&mut self, open: &str, close: &str) {
        match self.sel() {
            None => {
                let p = self.cur;
                let s = format!("{open}{close}");
                self.edit(p, p, &s, false);
                self.move_to(Pos::new(p.line, p.col + open.len()), false);
            }
            Some((a, b)) => {
                let text = self.range_text(a, b);
                let s = format!("{open}{text}{close}");
                self.edit(a, b, &s, false);
                if a.line == b.line {
                    let o = a.col + open.len();
                    self.set_sel(Pos::new(a.line, o), Pos::new(a.line, o + text.len()));
                }
            }
        }
    }

    /// Adds or removes "# " on the caret's line (one undo step).
    pub fn toggle_heading(&mut self) {
        let l = self.cur.line;
        let s = self.lines[l].clone();
        let (new, col) = match s.strip_prefix("# ") {
            Some(rest) => (rest.to_string(), self.cur.col.saturating_sub(2)),
            None => (format!("# {s}"), self.cur.col + 2),
        };
        self.edit(Pos::new(l, 0), Pos::new(l, s.len()), &new, false);
        self.move_to(Pos::new(l, col), false);
    }

    /// Replaces every selected line (or the caret's line) through `f(index, line)`, in one undo step. The selection
    /// keeps covering the block; without one the caret moves along.
    pub fn map_lines(&mut self, f: impl Fn(usize, &str) -> String) {
        let sel = self.sel();
        let (l0, l1) = match sel {
            Some((a, b)) => (a.line, if b.col == 0 && b.line > a.line { b.line - 1 } else { b.line }),
            None => (self.cur.line, self.cur.line),
        };
        let cur = self.cur;
        let old_len = self.lines[cur.line].len();
        let mut out = String::new();
        for (n, l) in (l0..=l1).enumerate() {
            if n > 0 {
                out.push('\n');
            }
            out.push_str(&f(n, &self.lines[l]));
        }
        let last_len = out.rsplit('\n').next().map_or(0, str::len);
        let new_col = (cur.col as isize + last_len as isize - old_len as isize).max(0) as usize;
        let end = Pos::new(l1, self.lines[l1].len());
        self.edit(Pos::new(l0, 0), end, &out, false);
        match sel {
            Some(_) => self.set_sel(Pos::new(l0, 0), Pos::new(l1, last_len)),
            None => self.move_to(Pos::new(l0, new_col), false),
        }
    }

    /// List, checklist or quote. When the first line already has this prefix it is removed; otherwise other list
    /// markers are replaced and this one is added to every line.
    pub fn list(&mut self, m: Mark) {
        let first = self.sel().map_or(self.cur.line, |(a, _)| a.line);
        if m.strip(&self.lines[first]).is_some() {
            self.map_lines(|_, s| m.strip(s).unwrap_or(s).to_string());
        } else {
            self.map_lines(|n, s| format!("{}{}", m.prefix(n), strip_any(s)));
        }
    }

    /// Heading of `level` (1–3). The same level on the first line is removed.
    pub fn heading(&mut self, level: usize) {
        let first = self.sel().map_or(self.cur.line, |(a, _)| a.line);
        let same = split_heading(&self.lines[first]).0 == level;
        self.map_lines(|_, s| {
            let (_, rest) = split_heading(s);
            if same {
                rest.to_string()
            } else {
                format!("{} {}", "#".repeat(level), rest)
            }
        });
    }

    /// Link `[text](https://)` or image `![alt](https://)`. A selection on one line becomes the text and the URL is
    /// selected, ready to type. Without a selection the label is selected.
    pub fn link(&mut self, image: bool) {
        let bang = if image { "!" } else { "" };
        let (a, b, text, url_next) = match self.sel() {
            Some((a, b)) if a.line == b.line => (a, b, self.range_text(a, b).to_string(), true),
            _ => {
                let p = self.cur;
                let label = if image { "alt" } else { "text" };
                (p, p, label.to_string(), false)
            }
        };
        let s = format!("{bang}[{text}](https://)");
        self.edit(a, b, &s, false);
        let start = a.col + bang.len() + 1;
        if url_next {
            let u = start + text.len() + 2;
            self.set_sel(Pos::new(a.line, u), Pos::new(a.line, u + 8));
        } else {
            self.set_sel(Pos::new(a.line, start), Pos::new(a.line, start + text.len()));
        }
    }

    /// Inserts a block on its own lines (replaces the selection). `caret` = (line, column) from the start of the
    /// block.
    fn block(&mut self, s: &str, caret: (usize, usize)) {
        if let Some((a, b)) = self.sel() {
            self.edit(a, b, "", false);
        }
        let p = self.cur;
        let pre = if p.col > 0 { "\n" } else { "" };
        let post = if p.col < self.lines[p.line].len() { "\n" } else { "" };
        let start = p.line + usize::from(!pre.is_empty());
        self.insert(&format!("{pre}{s}{post}"), false);
        self.move_to(Pos::new(start + caret.0, caret.1), false);
    }

    /// A table with 3 columns, a header and one row.
    pub fn table(&mut self) {
        self.block("| Column 1 | Column 2 | Column 3 |\n| --- | --- | --- |\n|  |  |  |", (0, 2));
    }

    /// Horizontal rule.
    pub fn rule(&mut self) {
        self.block("---", (0, 3));
    }

    /// Fenced code block. A selection is put inside it.
    pub fn code_block(&mut self) {
        if self.sel().is_some() {
            let text = self.sel_text().to_string();
            self.block(&format!("```\n{text}\n```"), (1, 0));
        } else {
            self.block("```\n\n```", (1, 0));
        }
    }

    /// GitHub callout, e.g. `> [!NOTE]`.
    pub fn callout(&mut self, kind: &str) {
        self.block(&format!("> [!{kind}]\n> "), (1, 2));
    }
}

/// Kinds of line prefix for lists and quotes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    Bullet,
    Number,
    Task,
    Quote,
}

impl Mark {
    /// The prefix of line `n` (from 0).
    fn prefix(self, n: usize) -> String {
        match self {
            Mark::Bullet => "- ".to_string(),
            Mark::Number => format!("{}. ", n + 1),
            Mark::Task => "- [ ] ".to_string(),
            Mark::Quote => "> ".to_string(),
        }
    }

    /// The rest of the line when it starts with this kind of prefix.
    fn strip(self, s: &str) -> Option<&str> {
        match self {
            Mark::Bullet => s
                .strip_prefix("- ")
                .filter(|r| !(r.starts_with("[ ] ") || r.starts_with("[x] ") || r.starts_with("[X] "))),
            Mark::Number => {
                let d = s.bytes().take_while(u8::is_ascii_digit).count();
                if d == 0 {
                    None
                } else {
                    s[d..].strip_prefix(". ")
                }
            }
            Mark::Task => s
                .strip_prefix("- [ ] ")
                .or_else(|| s.strip_prefix("- [x] "))
                .or_else(|| s.strip_prefix("- [X] ")),
            Mark::Quote => s.strip_prefix("> "),
        }
    }
}

/// Removes any list marker (checklist, bullet, number, quote).
fn strip_any(s: &str) -> &str {
    [Mark::Task, Mark::Bullet, Mark::Number, Mark::Quote]
        .into_iter()
        .find_map(|m| m.strip(s))
        .unwrap_or(s)
}

/// The number of `#` at the start of the line (1–6) followed by a space, and the text after them. Without a heading:
/// (0, line).
fn split_heading(s: &str) -> (usize, &str) {
    let n = s.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&n) {
        if let Some(rest) = s[n..].strip_prefix(' ') {
            return (n, rest);
        }
    }
    (0, s)
}
