//! Buffer teks: baris, kursor, seleksi, dan undo/redo berbasis operasi replace.
//! Kolom berupa offset byte UTF-8; `goal` menyimpan kolom karakter untuk gerak Up/Down.
#![allow(dead_code)]

/// Posisi: indeks baris dan offset byte di dalam baris.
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

/// Satu operasi replace: teks `old` di posisi `at` digantikan `new`.
#[derive(Clone, Debug)]
struct Entry {
    at: Pos,
    old: String,
    new: String,
}

/// Batas jumlah undo; saat terlampaui, entri terlama dibuang.
const UNDO_MAX: usize = 1000;

/// Kelas karakter untuk gerak kata: 0 spasi, 1 huruf/angka/garis bawah, 2 lainnya.
fn cls(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

/// Posisi setelah `s` disisipkan mulai dari `at`.
pub fn end_of(at: Pos, s: &str) -> Pos {
    match s.rfind('\n') {
        None => Pos::new(at.line, at.col + s.len()),
        Some(i) => Pos::new(at.line + s.matches('\n').count(), s.len() - i - 1),
    }
}

/// Batas karakter sebelum `col`.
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

/// Batas karakter setelah `col`.
fn next_b(s: &str, col: usize) -> usize {
    let mut c = col + 1;
    while c < s.len() && !s.is_char_boundary(c) {
        c += 1;
    }
    c.min(s.len())
}

/// Jumlah byte indentasi yang bisa dihapus: satu tab atau hingga empat spasi.
fn outdent_len(s: &str) -> usize {
    if s.starts_with('\t') {
        1
    } else {
        s.bytes().take(4).take_while(|&b| b == b' ').count()
    }
}

/// Buffer dokumen. Semua perubahan lewat `edit`, sehingga undo dan `ver` tetap konsisten.
pub struct Buffer {
    pub lines: Vec<String>,
    pub cur: Pos,
    pub anchor: Pos,
    /// Naik setiap perubahan isi; dipakai sebagai kunci cache.
    pub ver: u64,
    /// Kolom karakter yang diingat untuk gerak Up/Down.
    pub goal: usize,
    /// True bila perubahan terakhir berupa ketikan biasa (boleh digabung di undo).
    pub typing: bool,
    undo: Vec<Entry>,
    redo: Vec<Entry>,
}

impl Buffer {
    /// Buat buffer dari teks ber-LF.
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

    /// Teks lengkap dengan '\n' sebagai pemisah baris.
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    /// Satu baris kosong dan tanpa isi.
    pub fn is_empty(&self) -> bool {
        self.lines.len() == 1 && self.lines[0].is_empty()
    }

    /// Rentang seleksi terurut; None bila tidak ada seleksi.
    pub fn sel(&self) -> Option<(Pos, Pos)> {
        if self.anchor == self.cur {
            None
        } else {
            Some((self.anchor.min(self.cur), self.anchor.max(self.cur)))
        }
    }

    /// Teks yang diseleksi (kosong bila tidak ada).
    pub fn sel_text(&self) -> String {
        match self.sel() {
            Some((a, b)) => self.range_text(a, b),
            None => String::new(),
        }
    }

    /// Jumlah karakter sebelum `p` pada barisnya.
    pub fn char_col(&self, p: Pos) -> usize {
        self.lines[p.line][..p.col].chars().count()
    }

    /// Pastikan posisi valid: baris ada dan kolom berada di batas karakter.
    pub fn clamp(&self, p: Pos) -> Pos {
        let line = p.line.min(self.lines.len() - 1);
        let s = &self.lines[line];
        let mut col = p.col.min(s.len());
        while !s.is_char_boundary(col) {
            col -= 1;
        }
        Pos::new(line, col)
    }

    /// Teks antara dua posisi (a <= b).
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

    /// Ganti rentang [a, b) dengan `ins` tanpa mencatat undo.
    fn splice(&mut self, a: Pos, b: Pos, ins: &str) {
        let mut joined = String::with_capacity(self.lines[a.line].len() + ins.len());
        joined.push_str(&self.lines[a.line][..a.col]);
        joined.push_str(ins);
        joined.push_str(&self.lines[b.line][b.col..]);
        let parts: Vec<String> = joined.split('\n').map(str::to_string).collect();
        let _ = self.lines.splice(a.line..=b.line, parts);
    }

    /// Setelah perubahan: perbarui kolom goal, versi, dan status ketikan.
    fn after(&mut self, typed: bool) {
        self.goal = self.char_col(self.cur);
        self.ver += 1;
        self.typing = typed;
    }

    /// Operasi inti: ganti [a, b) dengan `ins`. `typed` menandai ketikan biasa.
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

    /// Batalkan satu operasi terakhir.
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

    /// Ulangi operasi yang dibatalkan.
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

    /// Pindahkan kursor; `extend` mempertahankan jangkar seleksi (Shift).
    pub fn move_to(&mut self, p: Pos, extend: bool) {
        let p = self.clamp(p);
        self.cur = p;
        if !extend {
            self.anchor = p;
        }
        self.goal = self.char_col(p);
        self.typing = false;
    }

    /// Atur jangkar dan kursor sekaligus (klik, seret, hasil pencarian).
    pub fn set_sel(&mut self, anchor: Pos, cur: Pos) {
        self.anchor = self.clamp(anchor);
        self.cur = self.clamp(cur);
        self.goal = self.char_col(self.cur);
        self.typing = false;
    }

    /// Posisi satu karakter ke kanan (pindah baris di akhir baris).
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

    /// Posisi satu karakter ke kiri (pindah baris di awal baris).
    fn prev_pos(&self, p: Pos) -> Pos {
        if p.col > 0 {
            Pos::new(p.line, prev_b(&self.lines[p.line], p.col))
        } else if p.line > 0 {
            Pos::new(p.line - 1, self.lines[p.line - 1].len())
        } else {
            p
        }
    }

    /// Awal kata ke kiri dari `p`.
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

    /// Akhir kata ke kanan dari `p`.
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

    /// Gerak kiri/kanan, satu karakter atau satu kata. Tanpa Shift, seleksi runtuh ke tepinya.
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

    /// Gerak `n` baris (negatif = ke atas) dengan mempertahankan kolom `goal`.
    pub fn move_lines(&mut self, n: isize, extend: bool) {
        let last = (self.lines.len() - 1) as isize;
        let line = (self.cur.line as isize + n).clamp(0, last) as usize;
        let col = Self::byte_of(&self.lines[line], self.goal);
        let goal = self.goal;
        self.move_to(Pos::new(line, col), extend);
        self.goal = goal;
    }

    /// Offset byte dari kolom karakter ke-`n`.
    fn byte_of(s: &str, n: usize) -> usize {
        s.char_indices().nth(n).map_or(s.len(), |(b, _)| b)
    }

    /// Awal atau akhir baris kursor.
    pub fn line_edge(&mut self, end: bool, extend: bool) {
        let l = self.cur.line;
        let col = if end { self.lines[l].len() } else { 0 };
        self.move_to(Pos::new(l, col), extend);
    }

    /// Awal atau akhir dokumen.
    pub fn doc_edge(&mut self, end: bool, extend: bool) {
        let p = if end {
            let l = self.lines.len() - 1;
            Pos::new(l, self.lines[l].len())
        } else {
            Pos::default()
        };
        self.move_to(p, extend);
    }

    /// Seleksi seluruh dokumen.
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

    /// Seleksi kata di posisi `p` (klik ganda).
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

    /// Sisipkan teks; mengganti seleksi bila ada.
    pub fn insert(&mut self, s: &str, typed: bool) {
        let (a, b) = self.sel().unwrap_or((self.cur, self.cur));
        self.edit(a, b, s, typed);
    }

    /// Enter: sisipkan baris baru (tanpa indentasi otomatis).
    pub fn newline(&mut self) {
        self.insert("\n", false);
    }

    /// Backspace: hapus seleksi, atau satu karakter sebelum kursor.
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

    /// Delete: hapus seleksi, atau satu karakter sesudah kursor.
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

    /// Hapus satu kata ke kiri (Ctrl+Backspace) atau ke kanan (Ctrl+Delete).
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

    /// Ganti rentang langsung (dipakai pencarian).
    pub fn replace_range(&mut self, a: Pos, b: Pos, s: &str) {
        self.edit(a, b, s, false);
    }

    /// Tab: sisipkan tab, atau geser baris seleksi ke kanan. Shift+Tab menggeser ke kiri.
    /// Blok seleksi berubah dalam satu operasi undo.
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

    /// Bungkus seleksi dengan penanda (B, I, `code`). Tanpa seleksi, sisipkan pasangan penanda.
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

    /// Tambah atau hapus prefiks "# " pada baris kursor (satu operasi undo).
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

    /// Ganti setiap baris di rentang seleksi (atau baris kursor) lewat `f(urutan, baris)`.
    /// Satu operasi undo. Seleksi tetap menutupi blok; tanpa seleksi kursor ikut bergeser.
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

    /// Daftar, checklist, atau kutipan. Bila baris pertama sudah memakai awalan ini, awalan dilepas;
    /// selain itu penanda daftar lain diganti dan awalan ini ditambahkan ke setiap baris.
    pub fn list(&mut self, m: Mark) {
        let first = self.sel().map_or(self.cur.line, |(a, _)| a.line);
        if m.strip(&self.lines[first]).is_some() {
            self.map_lines(|_, s| m.strip(s).unwrap_or(s).to_string());
        } else {
            self.map_lines(|n, s| format!("{}{}", m.prefix(n), strip_any(s)));
        }
    }

    /// Judul level `level` (1–3). Level yang sama pada baris pertama dilepas.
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

    /// Tautan `[teks](https://)` atau gambar `![alt](https://)`. Dengan seleksi satu baris, seleksi
    /// menjadi teks dan URL dipilih agar langsung bisa diketik. Tanpa seleksi, label dipilih.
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

    /// Sisipkan blok di baris sendiri (seleksi diganti). `caret` = (baris, kolom) relatif ke awal blok.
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

    /// Tabel 3 kolom dengan baris header dan satu baris isi.
    pub fn table(&mut self) {
        self.block("| Kolom 1 | Kolom 2 | Kolom 3 |\n| --- | --- | --- |\n|  |  |  |", (0, 2));
    }

    /// Garis pemisah horizontal.
    pub fn rule(&mut self) {
        self.block("---", (0, 3));
    }

    /// Blok kode pagar. Dengan seleksi, isinya dibungkus.
    pub fn code_block(&mut self) {
        if self.sel().is_some() {
            let text = self.sel_text().to_string();
            self.block(&format!("```\n{text}\n```"), (1, 0));
        } else {
            self.block("```\n\n```", (1, 0));
        }
    }

    /// Callout gaya GitHub, mis. `> [!NOTE]`.
    pub fn callout(&mut self, kind: &str) {
        self.block(&format!("> [!{kind}]\n> "), (1, 2));
    }
}

/// Jenis awalan baris untuk daftar dan kutipan.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    Bullet,
    Number,
    Task,
    Quote,
}

impl Mark {
    /// Awalan untuk baris ke-`n` (mulai 0).
    fn prefix(self, n: usize) -> String {
        match self {
            Mark::Bullet => "- ".to_string(),
            Mark::Number => format!("{}. ", n + 1),
            Mark::Task => "- [ ] ".to_string(),
            Mark::Quote => "> ".to_string(),
        }
    }

    /// Sisa baris bila diawali awalan jenis ini.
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

/// Lepas awalan penanda daftar apa pun (checklist, poin, bernomor, kutipan).
fn strip_any(s: &str) -> &str {
    [Mark::Task, Mark::Bullet, Mark::Number, Mark::Quote]
        .into_iter()
        .find_map(|m| m.strip(s))
        .unwrap_or(s)
}

/// Jumlah `#` di awal baris (1–6) yang diikuti spasi, beserta sisa teksnya. Tanpa judul: (0, baris).
fn split_heading(s: &str) -> (usize, &str) {
    let n = s.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&n) {
        if let Some(rest) = s[n..].strip_prefix(' ') {
            return (n, rest);
        }
    }
    (0, s)
}
