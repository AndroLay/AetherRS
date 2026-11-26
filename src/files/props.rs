//! Rating dan tag berkas ala Dolphin (2026-11-26), memakai properti Windows `System.Rating` dan
//! `System.Keywords` (sama dengan panel detail Explorer), jadi tersimpan di dalam berkas dan terbaca aplikasi lain.
//! Hanya jenis berkas yang punya penangan properti tulis (JPEG, DOCX, MP3, MP4, ...) yang bisa diberi rating/tag;
//! sisanya dilaporkan "tidak didukung". Folder dilewati.
//!
//! - Ctrl+Shift+0..5: rating 0 (hapus) sampai 5 bintang.
//! - Ctrl+Shift+K: tag lewat kotak alamat (dipisah `;`), Enter terapkan, Esc batal.

use std::path::{Path, PathBuf};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::StructuredStorage::{
    InitPropVariantFromStringVector, PropVariantClear, PropVariantToStringAlloc, PropVariantToUInt32WithDefault, PROPVARIANT,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, PSGetPropertyKeyFromName, SHGetPropertyStoreFromParsingName, GPS_READWRITE, GPS_DEFAULT};

use crate::files::app::fm_status;
use crate::files::state::FmWin;

fn key(name: &str) -> Option<PROPERTYKEY> {
    let mut k = PROPERTYKEY::default();
    // SAFETY: nama properti NUL-terminated lokal.
    unsafe { PSGetPropertyKeyFromName(&HSTRING::from(name), &mut k) }.ok().map(|_| k)
}

fn store(p: &Path, write: bool) -> Option<IPropertyStore> {
    // SAFETY: jalur absolut; tanpa konteks bind.
    unsafe {
        SHGetPropertyStoreFromParsingName::<_, _, IPropertyStore>(
            &HSTRING::from(p.as_os_str()),
            None,
            if write { GPS_READWRITE } else { GPS_DEFAULT },
        )
    }
    .ok()
}

/// Bintang (1–5) dari nilai System.Rating (1, 25, 50, 75, 99), seperti Explorer.
fn stars_of(v: u32) -> u32 {
    match v {
        0 => 0,
        1..=12 => 1,
        13..=37 => 2,
        38..=62 => 3,
        63..=87 => 4,
        _ => 5,
    }
}

fn rating_value(stars: u32) -> u32 {
    [0, 1, 25, 50, 75, 99][stars.min(5) as usize]
}

/// Tulis satu properti ke tiap berkas; mengembalikan (berhasil, tidak didukung).
fn write_all(paths: &[PathBuf], k: &PROPERTYKEY, pv: &PROPVARIANT) -> (usize, usize) {
    let (mut ok, mut bad) = (0, 0);
    for p in paths.iter().filter(|p| !p.is_dir()) {
        // SAFETY: store milik loop ini; pv hidup selama pemanggilan.
        let done = store(p, true).is_some_and(|s| unsafe { s.SetValue(k, pv).is_ok() && s.Commit().is_ok() });
        if done {
            ok += 1;
        } else {
            bad += 1;
        }
    }
    (ok, bad)
}

fn report(w: &mut FmWin, what: &str, ok: usize, bad: usize) {
    let msg = match (ok, bad) {
        (0, 0) => "Pilih berkas (bukan folder) dulu".to_string(),
        (0, b) => format!("Jenis berkas ini tidak mendukung {what} ({b} berkas)"),
        (o, 0) => format!("{what} diterapkan ke {o} berkas"),
        (o, b) => format!("{what} diterapkan ke {o} berkas · {b} tidak mendukung"),
    };
    fm_status(w, &msg, ok == 0);
    crate::files::ops::meta_invalidate(w);
}

/// Ctrl+Shift+0..5.
pub(crate) fn set_rating(w: &mut FmWin, stars: u32) {
    let paths = crate::files::ops::selected(w);
    let Some(k) = key("System.Rating") else { return };
    let mut pv = PROPVARIANT::default();
    if stars > 0 {
        // SAFETY: mengisi union PROPVARIANT sebagai VT_UI4.
        unsafe {
            let inner = &mut *pv.Anonymous.Anonymous;
            inner.vt = windows::Win32::System::Variant::VT_UI4;
            inner.Anonymous.ulVal = rating_value(stars);
        }
    }
    let (ok, bad) = write_all(&paths, &k, &pv);
    let what = if stars == 0 { "Hapus rating".to_string() } else { format!("Rating {}", "★".repeat(stars as usize)) };
    report(w, &what, ok, bad);
}

/// Baca (rating bintang, teks tag "a; b") satu berkas.
pub(crate) fn read_meta(p: &Path) -> (u32, String) {
    let Some(s) = store(p, false) else { return (0, String::new()) };
    let mut stars = 0;
    let mut tags = String::new();
    // SAFETY: nilai PROPVARIANT dibersihkan setelah dibaca; string dibebaskan CoTaskMemFree.
    unsafe {
        if let Some(k) = key("System.Rating") {
            if let Ok(mut v) = s.GetValue(&k) {
                stars = stars_of(PropVariantToUInt32WithDefault(&v, 0));
                let _ = PropVariantClear(&mut v);
            }
        }
        if let Some(k) = key("System.Keywords") {
            if let Ok(mut v) = s.GetValue(&k) {
                if let Ok(p) = PropVariantToStringAlloc(&v) {
                    tags = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as *const _));
                }
                let _ = PropVariantClear(&mut v);
            }
        }
    }
    (stars, tags)
}

/// Ctrl+Shift+K: buka isian tag di kotak alamat, berisi tag berkas pertama.
pub(crate) fn tags_begin(w: &mut FmWin) {
    let paths: Vec<PathBuf> = crate::files::ops::selected(w).into_iter().filter(|p| !p.is_dir()).collect();
    if paths.is_empty() {
        fm_status(w, "Pilih berkas (bukan folder) untuk diberi tag", true);
        return;
    }
    let current = read_meta(&paths[0]).1;
    let n = paths.len();
    crate::files::ops::prompt_begin(w, crate::files::ops::Prompt::Tags(paths), &current);
    fm_status(w, &format!("Tag untuk {n} berkas · pisahkan dengan ; · kosong = hapus · Enter terapkan · Esc batal"), false);
}

/// Enter pada isian tag.
pub(crate) fn tags_apply(w: &mut FmWin, paths: Vec<PathBuf>, text: &str) {
    let Some(k) = key("System.Keywords") else { return };
    let tags: Vec<HSTRING> =
        text.split([';', ',']).map(str::trim).filter(|s| !s.is_empty()).map(HSTRING::from).collect();
    let ptrs: Vec<PCWSTR> = tags.iter().map(|h| PCWSTR(h.as_ptr())).collect();
    // SAFETY: ptrs menunjuk HSTRING yang hidup sampai PropVariantClear.
    let mut pv = if ptrs.is_empty() {
        PROPVARIANT::default()
    } else {
        match unsafe { InitPropVariantFromStringVector(Some(&ptrs)) } {
            Ok(v) => v,
            Err(_) => return,
        }
    };
    let (ok, bad) = write_all(&paths, &k, &pv);
    // SAFETY: pv dibuat di sini.
    unsafe {
        let _ = PropVariantClear(&mut pv);
    }
    let what = if tags.is_empty() { "Hapus tag".to_string() } else { format!("Tag \"{}\"", text.trim()) };
    report(w, &what, ok, bad);
}

/// Teks rating/tag untuk bilah status (satu berkas terpilih).
pub(crate) fn meta_label(p: &Path) -> Option<String> {
    if p.is_dir() {
        return None;
    }
    let (stars, tags) = read_meta(p);
    let mut parts = Vec::new();
    if stars > 0 {
        parts.push(format!("{}{}", "★".repeat(stars as usize), "☆".repeat(5 - stars as usize)));
    }
    if !tags.is_empty() {
        parts.push(format!("tag: {tags}"));
    }
    (!parts.is_empty()).then(|| parts.join("  ·  "))
}
