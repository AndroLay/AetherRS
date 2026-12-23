//! Status pencarian dan ganti (Ctrl+F / Ctrl+H): kueri, kolom ganti, daftar kecocokan, dan kecocokan aktif.
//! Pencocokan tidak peka huruf besar-kecil, per baris, dan tidak tumpang-tindih.
//! Posisi memakai `Pos` (kolom dalam offset byte).
#![allow(dead_code)]

use crate::buffer::Pos;

/// Status satu pill pencarian. `refresh` menghitung ulang kecocokan bila kueri atau teks berubah.
#[derive(Default)]
pub struct Find {
    /// Pill sedang tampil.
    pub open: bool,
    /// Baris ganti ikut tampil.
    pub replace: bool,
    /// Fokus di kolom ganti, bukan kolom kueri.
    pub focus_repl: bool,
    /// Match case, and whole words only.
    pub case: bool,
    pub word: bool,
    pub query: String,
    pub repl: String,
    /// Kecocokan terurut dari atas ke bawah sebagai (awal, akhir eksklusif).
    pub matches: Vec<(Pos, Pos)>,
    /// Indeks kecocokan aktif di `matches`.
    pub cur: usize,
    /// Versi buffer saat `matches` terakhir dihitung.
    pub ver: u64,
    /// Perlu dihitung ulang pada pemakaian berikutnya.
    pub stale: bool,
}

impl Find {
    pub fn new() -> Find {
        Find::default()
    }

    /// Ctrl+F: buka pill dengan fokus di kolom kueri.
    pub fn open_find(&mut self) {
        self.open = true;
        self.focus_repl = false;
        self.stale = true;
    }

    /// Ctrl+H: buka pill beserta baris ganti.
    pub fn open_replace(&mut self) {
        self.open_find();
        self.replace = true;
    }

    /// Tutup pill dan lepas hasil pencarian.
    pub fn close(&mut self) {
        self.open = false;
        self.replace = false;
        self.focus_repl = false;
        self.matches.clear();
        self.cur = 0;
        self.stale = true;
    }

    /// Tampilkan atau sembunyikan baris ganti.
    pub fn toggle_replace(&mut self) {
        self.replace = !self.replace;
        self.focus_repl = false;
    }

    /// Tab: pindah fokus antara kolom kueri dan ganti. Hanya berlaku saat baris ganti tampil.
    pub fn switch_field(&mut self) {
        if self.replace {
            self.focus_repl = !self.focus_repl;
        }
    }

    /// Tandai hasil lama. Dipanggil saat tab berganti.
    pub fn mark_stale(&mut self) {
        self.stale = true;
    }

    /// Hitung ulang kecocokan bila ditandai stale atau versi buffer berubah.
    pub fn refresh(&mut self, lines: &[String], ver: u64) {
        if !self.stale && self.ver == ver {
            return;
        }
        self.matches = find_all(lines, &self.query, self.case, self.word);
        if self.cur >= self.matches.len() {
            self.cur = 0;
        }
        self.ver = ver;
        self.stale = false;
    }

    /// Pilih kecocokan pertama di atau setelah `caret`; bila tidak ada, kembali ke yang pertama.
    pub fn first_from(&mut self, caret: Pos) {
        self.cur = self.matches.iter().position(|&(s, _)| s >= caret).unwrap_or(0);
    }

    /// Pindah ke kecocokan berikutnya (`fwd`) atau sebelumnya, berputar di ujung.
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

    /// Kecocokan aktif, bila ada.
    pub fn current(&self) -> Option<(Pos, Pos)> {
        self.matches.get(self.cur).copied()
    }

    /// Sisipkan teks (ketikan atau tempelan) ke kolom yang fokus. Karakter kontrol dibuang.
    /// Mengembalikan true bila kueri berubah.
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

    /// Backspace di kolom yang fokus. Mengembalikan true bila kueri berubah.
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

    /// Label hasil di pill: "2 of 5", "No results", atau kosong bila kueri kosong.
    pub fn count_label(&self) -> String {
        if self.query.is_empty() {
            String::new()
        } else if self.matches.is_empty() {
            "No results".to_string()
        } else {
            format!("{} of {}", self.cur + 1, self.matches.len())
        }
    }
}

/// Semua kecocokan `want` di `lines`. Tidak peka huruf besar-kecil, per baris, tidak tumpang-tindih.
pub fn find_all(lines: &[String], want: &str, case: bool, word: bool) -> Vec<(Pos, Pos)> {
    let fold = |c: char| if case { c } else { lower(c) };
    let needle: Vec<char> = want.chars().map(fold).collect();
    let in_word = |c: Option<&(usize, char)>| c.is_some_and(|c| c.1.is_alphanumeric() || c.1 == '_');
    let mut out = Vec::new();
    if needle.is_empty() {
        return out;
    }
    for (li, line) in lines.iter().enumerate() {
        // Offset byte dan huruf kecil untuk tiap karakter baris.
        let hay: Vec<(usize, char)> = line.char_indices().map(|(i, c)| (i, fold(c))).collect();
        let mut i = 0;
        while i + needle.len() <= hay.len() {
            let hit = hay[i..i + needle.len()]
                .iter()
                .zip(&needle)
                .all(|(h, &n)| h.1 == n);
            // A whole word has no letter, digit or _ touching it on either side.
            let last = i + needle.len();
            let joined = (i > 0 && in_word(hay.get(i - 1)) && in_word(hay.get(i))) || (in_word(hay.get(last - 1)) && in_word(hay.get(last)));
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

/// Huruf kecil satu karakter. Ekspansi multi-karakter tidak dipakai.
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
