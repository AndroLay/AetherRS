//! Encoding round trips: a file that is opened and saved again must keep its bytes.

use super::*;

/// Opens the bytes and saves them again without edits.
fn round_trip(raw: &[u8]) -> (Vec<u8>, Encoding) {
    let (text, enc, eol) = decode_bytes(raw);
    encode_text(&text, enc, eol)
}

fn same_bytes(raw: &[u8]) {
    let (out, _) = round_trip(raw);
    assert_eq!(out, raw, "bytes changed for {raw:02X?}");
}

#[test]
fn utf8_keeps_bytes_and_line_endings() {
    same_bytes("plain ascii\r\nsecond line\r\n".as_bytes());
    same_bytes("unix\nendings\n".as_bytes());
    same_bytes("caf\u{e9} \u{65e5}\u{672c}\u{8a9e} \u{1F600}\r\n".as_bytes());
    same_bytes(b"");
}

#[test]
fn utf8_bom_is_kept() {
    let mut raw = vec![0xEF, 0xBB, 0xBF];
    raw.extend_from_slice("bom text\r\n".as_bytes());
    let (out, enc) = round_trip(&raw);
    assert_eq!(enc, Encoding::Utf8Bom);
    assert_eq!(out, raw);
}

#[test]
fn utf16_le_and_be_are_kept() {
    let text = "h\u{e9}llo \u{65e5}\r\n\u{1F600}";
    let mut le = vec![0xFF, 0xFE];
    let mut be = vec![0xFE, 0xFF];
    for u in text.encode_utf16() {
        le.extend_from_slice(&u.to_le_bytes());
        be.extend_from_slice(&u.to_be_bytes());
    }
    let (out, enc) = round_trip(&le);
    assert_eq!((enc, out.clone()), (Encoding::Utf16Le, le.clone()));
    let (out, enc) = round_trip(&be);
    assert_eq!((enc, out.clone()), (Encoding::Utf16Be, be.clone()));
    // BE text must decode to the same characters, not to mojibake.
    let (decoded, _, _) = decode_bytes(&be);
    assert_eq!(decoded.replace("\r\n", "\n"), text.replace("\r\n", "\n"));
}

#[test]
fn ansi_bytes_are_not_replaced() {
    // 0xE9 is "e acute" in Windows-1252 and is not valid UTF-8 on its own.
    let raw = b"caf\xE9 au lait\r\n";
    let (text, enc, _) = decode_bytes(raw);
    assert_eq!(enc, Encoding::Ansi);
    assert!(text.starts_with("caf\u{e9}"), "got {text:?}");
    same_bytes(raw);
}

#[test]
fn invalid_utf8_after_bom_keeps_bytes() {
    same_bytes(&[0xEF, 0xBB, 0xBF, 0xFF, 0xFE, b'x']);
}

#[test]
fn odd_length_utf16_keeps_bytes() {
    same_bytes(&[0xFF, 0xFE, b'a', 0x00, b'b']);
}

#[test]
fn lone_surrogate_utf16_keeps_bytes() {
    same_bytes(&[0xFF, 0xFE, 0x00, 0xD8, b'a', 0x00]);
}

#[test]
fn lf_files_stay_lf_after_edit() {
    let (text, enc, eol) = decode_bytes(b"one\ntwo\n");
    assert_eq!(text, "one\r\ntwo\r\n");
    assert!(eol == Eol::Lf);
    let (out, _) = encode_text(&text, enc, eol);
    assert_eq!(out, b"one\ntwo\n");
}

#[test]
fn ansi_text_without_ansi_form_saves_as_utf8() {
    // CJK characters have no Windows-1252 form, so the file must not lose them.
    let (out, enc) = encode_text("\u{65e5}\u{672c}", Encoding::Ansi, Eol::Crlf);
    assert_eq!(enc, Encoding::Utf8);
    assert_eq!(out, "\u{65e5}\u{672c}".as_bytes());
}

#[test]
fn ansi_plain_text_stays_ansi() {
    let (out, enc) = encode_text("abc", Encoding::Ansi, Eol::Crlf);
    assert_eq!(enc, Encoding::Ansi);
    assert_eq!(out, b"abc");
}

/// A scratch folder that only these tests use.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aether-notepad-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn has_temp_files(dir: &Path) -> bool {
    std::fs::read_dir(dir).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains(".tmp-save"))
}

#[test]
fn eol_keeps_cr_only_and_lf_files() {
    let (text, _, eol) = decode_bytes(b"one\rtwo\rthree");
    assert_eq!(eol, Eol::Cr);
    assert_eq!(encode_text(&text, Encoding::Utf8, eol).0, b"one\rtwo\rthree");
    same_bytes(b"a\nb\nc");
}

#[test]
fn mixed_eol_uses_the_dominant_ending() {
    // Two CRLF against one LF: the file is saved with CRLF everywhere.
    let (text, _, eol) = decode_bytes(b"a\r\nb\r\nc\n");
    assert_eq!(eol, Eol::Crlf);
    assert_eq!(encode_text(&text, Encoding::Utf8, eol).0, b"a\r\nb\r\nc\r\n");
    // Three LF against one CRLF: the file is saved with LF everywhere.
    let (text, _, eol) = decode_bytes(b"a\nb\nc\r\nd\n");
    assert_eq!(eol, Eol::Lf);
    assert_eq!(encode_text(&text, Encoding::Utf8, eol).0, b"a\nb\nc\nd\n");
}

#[test]
fn save_keeps_hidden_attribute_and_leaves_no_temp() {
    let dir = scratch("attr");
    let file = dir.join("note.txt");
    std::fs::write(&file, b"old").unwrap();
    let status = std::process::Command::new("attrib").arg("+h").arg(&file).status().unwrap();
    assert!(status.success());
    write_atomic(&file, b"new text").unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"new text");
    let attrs = std::fs::metadata(&file).unwrap();
    use std::os::windows::fs::MetadataExt;
    assert!(attrs.file_attributes() & 0x2 != 0, "hidden attribute was lost");
    assert!(!has_temp_files(&dir));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn save_with_hard_link_updates_both_names() {
    let dir = scratch("hardlink");
    let file = dir.join("note.txt");
    let other = dir.join("other.txt");
    std::fs::write(&file, b"old").unwrap();
    std::fs::hard_link(&file, &other).unwrap();
    write_atomic(&file, b"new text").unwrap();
    assert_eq!(std::fs::read(&other).unwrap(), b"new text");
    assert!(!has_temp_files(&dir));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn failed_save_keeps_original_and_leaves_no_temp() {
    let dir = scratch("failed");
    let file = dir.join("note.txt");
    std::fs::write(&file, b"keep me").unwrap();
    let mut perm = std::fs::metadata(&file).unwrap().permissions();
    perm.set_readonly(true);
    std::fs::set_permissions(&file, perm.clone()).unwrap();
    assert!(write_atomic(&file, b"replacement").is_err());
    #[allow(clippy::permissions_set_readonly_false)] // a file of this test, on Windows
    perm.set_readonly(false);
    std::fs::set_permissions(&file, perm).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"keep me");
    assert!(!has_temp_files(&dir));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn save_into_missing_folder_is_an_error() {
    let dir = scratch("missing");
    let file = dir.join("no-such-folder").join("note.txt");
    assert!(write_atomic(&file, b"text").is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

#[test]
fn find_ignores_case_and_keeps_overlaps() {
    assert_eq!(find_all(&units("Hello hello HELLO"), &units("hello"), ANY), vec![0, 6, 12]);
    assert_eq!(find_all(&units("aaaa"), &units("aa"), ANY), vec![0, 1, 2]);
    assert!(find_all(&units("abc"), &units("abcd"), ANY).is_empty());
    assert!(find_all(&units("abc"), &[], ANY).is_empty());
}

#[test]
fn surrogate_pairs_do_not_match_each_other() {
    // Two different emoji share the high surrogate; they must not count as the same text.
    let grin = units("\u{1F600}");
    let smile = units("\u{1F601}");
    assert!(find_all(&smile, &grin, ANY).is_empty());
    assert_eq!(find_all(&grin, &grin, ANY), vec![0]);
}

#[test]
fn replace_all_does_not_rematch_its_own_output() {
    let (out, n) = replace_all_units(&units("ab AB"), &units("ab"), &units("abab"), ANY);
    assert_eq!(String::from_utf16_lossy(&out), "abab abab");
    assert_eq!(n, 2);
}

#[test]
fn replace_all_skips_overlaps_without_panicking() {
    let (out, n) = replace_all_units(&units("aaa"), &units("aa"), &units("X"), ANY);
    assert_eq!(String::from_utf16_lossy(&out), "Xa");
    assert_eq!(n, 1);
}

#[test]
fn replace_all_with_no_match_is_unchanged() {
    let (out, n) = replace_all_units(&units("text"), &units("zzz"), &units("y"), ANY);
    assert_eq!(String::from_utf16_lossy(&out), "text");
    assert_eq!(n, 0);
}

#[test]
fn goto_line_clamps_to_last_line() {
    assert_eq!(goto_line_index(1, 10), 0);
    assert_eq!(goto_line_index(10, 10), 9);
    assert_eq!(goto_line_index(999, 10), 9);
    assert_eq!(goto_line_index(0, 10), 0);
    assert_eq!(goto_line_index(5, 1), 0);
}

#[test]
fn column_counts_characters() {
    assert_eq!(count_chars(&units("ab")), 2);
    assert_eq!(count_chars(&units("a\u{1F600}b")), 3);
    assert_eq!(count_chars(&[]), 0);
}

const ANY: FindOpts = FindOpts { case: false, word: false, around: true };

#[test]
fn match_case_and_whole_word() {
    let text = units("Cat cat catalog, bobcat; cat_1 cat");
    let case = FindOpts { case: true, ..ANY };
    let word = FindOpts { word: true, ..ANY };
    assert_eq!(find_all(&text, &units("cat"), ANY).len(), 6);
    assert_eq!(find_all(&text, &units("Cat"), case), vec![0]);
    // Not in catalog, bobcat or cat_1.
    assert_eq!(find_all(&text, &units("cat"), word), vec![0, 4, 31]);
    assert_eq!(find_all(&text, &units("cat"), FindOpts { case: true, word: true, around: true }), vec![4, 31]);
    // Punctuation is its own word: "C++" is found next to letters only when they don't join it.
    assert_eq!(find_all(&units("C++ and C++"), &units("C++"), word), vec![0, 8]);
    let (out, n) = replace_all_units(&text, &units("cat"), &units("dog"), FindOpts { case: true, word: true, around: true });
    assert_eq!((String::from_utf16_lossy(&out).as_str(), n), ("Cat dog catalog, bobcat; cat_1 dog", 2));
}

#[test]
fn find_switches_are_remembered() {
    assert_eq!(FindOpts::from_bits(0), ANY);
    for b in 0..8 {
        assert_eq!(FindOpts::from_bits(b).bits(), b);
    }
}
