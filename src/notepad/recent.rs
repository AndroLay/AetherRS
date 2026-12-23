//! Daftar berkas terbaru di `recent.txt` (folder data). Satu path absolut per baris, terbaru di atas.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use crate::notepad::store;

/// Jumlah maksimal entri yang disimpan.
pub const MAX: usize = 10;

/// Kunci pembanding. Windows tidak peka huruf besar-kecil pada path.
fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

fn file() -> PathBuf {
    store::data_dir().join("recent.txt")
}

/// Muat daftar dari disk. Hanya berkas yang masih ada yang dikembalikan; duplikat dibuang.
pub fn load() -> Vec<PathBuf> {
    let text = store::read_text(&file()).unwrap_or_default();
    let mut out: Vec<PathBuf> = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let p = PathBuf::from(line);
        if !p.is_file() || out.iter().any(|q| key(q) == key(&p)) {
            continue;
        }
        out.push(p);
        if out.len() == MAX {
            break;
        }
    }
    out
}

/// Catat `p` sebagai yang terbaru lalu simpan daftar. Duplikat (tanpa memandang huruf) digeser ke atas.
pub fn remember(list: &mut Vec<PathBuf>, p: &Path) {
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let k = key(&abs);
    list.retain(|q| key(q) != k);
    list.insert(0, abs);
    list.truncate(MAX);
    save(list);
}

/// Tulis daftar ke `recent.txt`. Gagal tulis diabaikan karena daftar hanya kenyamanan.
fn save(list: &[PathBuf]) {
    let mut text = String::new();
    for p in list {
        text.push_str(&p.to_string_lossy());
        text.push('\n');
    }
    let _ = store::write_text(&file(), &text);
}
