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
