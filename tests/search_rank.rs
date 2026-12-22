//! File search matching (`fastsearch`) with realistic names. Pure: no index, no disk.
//! Run with `cargo test --test search_rank`.

use aether_rs::fastsearch::{filter_query_matches, filter_query_matches_with_size};

/// Matches `name` in folder `dir` for `query`, with the same lowercasing the window applies.
fn hit(name: &str, dir: &str, query: &str) -> bool {
    filter_query_matches(&name.to_lowercase(), &dir.to_lowercase(), &query.to_lowercase())
}

#[test]
fn prefix_and_substring_match() {
    assert!(hit("Visual Studio Code.lnk", r"C:\ProgramData", "visual"));
    assert!(hit("Visual Studio Code.lnk", r"C:\ProgramData", "code"));
    assert!(hit("Visual Studio Code.lnk", r"C:\ProgramData", "studio code"));
    assert!(!hit("Visual Studio Code.lnk", r"C:\ProgramData", "notepad"));
}

#[test]
fn every_token_must_match() {
    assert!(hit("Laporan Keuangan 2026.xlsx", r"D:\Kerja", "laporan 2026"));
    assert!(!hit("Laporan Keuangan 2026.xlsx", r"D:\Kerja", "laporan 2025"));
}

#[test]
fn folder_text_also_matches() {
    assert!(hit("main.rs", r"D:\Developer\Projects\AetherRS\src", "aetherrs"));
}

#[test]
fn accents_fold_both_ways() {
    assert!(hit("Résumé.pdf", r"C:\Users\Documents", "resume"));
    assert!(hit("resume.docx", r"C:\Users\Documents", "RÉSUMÉ"));
    assert!(hit("Ñandú notes.txt", r"C:\Users", "nandu"));
    assert!(hit("cafe.txt", r"C:\Users", "café"));
    assert!(!hit("Resume.pdf", r"C:\Users", "rezume"));
}

#[test]
fn indonesian_names_match_by_word() {
    assert!(hit("Dokumen Penting Kantor.docx", r"D:\Berkas", "penting"));
    assert!(hit("Tugas Akhir_v2 final.pdf", r"D:\Kuliah", "tugas akhir"));
    assert!(hit("Rekap Gaji Juni-2026.xlsx", r"D:\HRD", "gaji 2026"));
    assert!(!hit("Rekap Gaji Juni-2026.xlsx", r"D:\HRD", "gajih"));
}

#[test]
fn numbers_match_literally() {
    assert!(hit("Laporan 2026.pdf", r"D:\", "2026"));
    assert!(!hit("Laporan 2026.pdf", r"D:\", "2025"));
    assert!(hit("Win11 setup.iso", r"D:\", "11"));
}

#[test]
fn typos_are_not_matched() {
    // Substring matching only: a one-letter typo is a miss by design, prefixes still work.
    assert!(hit("Visual Studio Code.lnk", r"C:\", "cod"));
    assert!(!hit("Visual Studio Code.lnk", r"C:\", "coed"));
}

#[test]
fn empty_query_matches_everything() {
    assert!(filter_query_matches("anything", "dir", ""));
    assert!(filter_query_matches("anything", "dir", "   "));
}

#[test]
fn negative_and_extension_operators() {
    assert!(hit("code.txt", r"C:\", "code -exe"));
    assert!(!hit("code.exe", r"C:\", "code -exe"));
    assert!(hit("a.pdf", r"C:\", "*.pdf"));
    assert!(!hit("a.pdfx", r"C:\", "*.pdf"));
    assert!(hit("main.rs", r"C:\", "ext:rs,toml"));
    assert!(!hit("main.md", r"C:\", "ext:rs,toml"));
}

#[test]
fn quoted_phrase_keeps_word_order() {
    assert!(hit("laporan keuangan.pdf", r"C:\", "\"laporan keuangan\""));
    assert!(!hit("keuangan laporan.pdf", r"C:\", "\"laporan keuangan\""));
}

#[test]
fn size_operator_uses_stored_size() {
    assert!(filter_query_matches_with_size("disk.iso", r"C:\", 2 * 1024 * 1024 * 1024, "size:>1gb"));
    assert!(!filter_query_matches_with_size("note.txt", r"C:\", 512, "size:>1mb"));
}
