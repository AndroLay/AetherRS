//! Looks for words in the text of a file, one piece after the other: a file of any size takes the same memory.

use std::io::{ErrorKind, Read};

use crate::fold;
use crate::search::Word;

/// So much is read at once.
const PIECE: usize = 256 << 10;
/// A file with a zero byte in this part holds no text.
const START: usize = 8192;

/// The words that were not found yet.
pub(crate) struct Looking<'a> {
    missing: Vec<&'a Word>,
    /// The longest one, in bytes. So much of a piece is looked at again with the next one.
    longest: usize,
}

impl<'a> Looking<'a> {
    pub(crate) fn new(words: &'a [Word]) -> Self {
        Looking { missing: words.iter().collect(), longest: words.iter().map(|w| w.as_str().len()).max().unwrap_or(0) }
    }

    pub(crate) fn found_all(&self) -> bool {
        self.missing.is_empty()
    }

    /// `text` went through `fold`.
    pub(crate) fn look(&mut self, text: &str) {
        self.missing.retain(|w| !w.is_in_folded(text));
    }

    /// So many bytes in a row have to be together in a piece of text.
    pub(crate) fn longest(&self) -> usize {
        self.longest
    }
}

/// Give the text of a file to `each`, in the form for comparing, until it doesn't want more. Every piece begins with the end of the one
/// before, so that `longest` bytes in a row are always together in one. False: a part couldn't be read. None: `stop` said so.
pub(crate) fn pieces(mut from: impl Read, longest: usize, stop: &dyn Fn() -> bool, each: &mut dyn FnMut(&str) -> bool) -> Option<bool> {
    let mut bytes = vec![0; PIECE];
    // Bytes left from the piece before, because a letter was not complete.
    let mut kept = 0;
    let mut text = String::new();
    let mut letters = None;
    let mut whole = true;
    loop {
        if stop() {
            return None;
        }
        let mut len = kept;
        while len < PIECE {
            match from.read(&mut bytes[len..]) {
                Ok(0) => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => {
                    whole = false;
                    break;
                }
                Ok(n) => len += n,
            }
        }
        let (piece, last) = (&bytes[..len], len < PIECE);
        let (letters, skip) = match letters {
            Some(letters) => (letters, 0),
            None => match Letters::of(piece) {
                None => return Some(whole),
                Some((of, mark)) => (*letters.insert(of), mark),
            },
        };
        let end = if last { len } else { letters.whole(piece) };
        letters.add(&piece[skip..end], &mut text);
        if !each(&text) || last {
            return Some(whole);
        }
        let mut from = (text.len() + 1).saturating_sub(longest.max(1));
        while !text.is_char_boundary(from) {
            from -= 1;
        }
        text.drain(..from);
        bytes.copy_within(end..len, 0);
        kept = len - end;
    }
}

/// How the letters are written.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Letters {
    /// Bytes that aren't UTF-8 are letters of an older Windows code page. Western ones are read right, which covers nearly all.
    Utf8,
    Wide,
    /// The high byte first.
    WideBig,
}

impl Letters {
    /// From the beginning of a file, with the length of its mark. None: it is no text.
    fn of(start: &[u8]) -> Option<(Letters, usize)> {
        match start {
            [0xFF, 0xFE, ..] => Some((Letters::Wide, 2)),
            [0xFE, 0xFF, ..] => Some((Letters::WideBig, 2)),
            _ if start[..start.len().min(START)].contains(&0) => None,
            _ => Some((Letters::Utf8, 0)),
        }
    }

    /// The length without a letter that goes on in the next piece.
    fn whole(self, piece: &[u8]) -> usize {
        let len = piece.len();
        if self != Letters::Utf8 {
            let even = len & !1;
            // The first half of a pair.
            let last = piece[..even].last_chunk::<2>().map_or(0, |&two| self.unit(two));
            return if (0xD800..0xDC00).contains(&last) { even - 2 } else { even };
        }
        for back in 1..=len.min(3) {
            let needs = match piece[len - back] {
                0x80..0xC0 => continue,
                0xC0..0xE0 => 2,
                0xE0..0xF0 => 3,
                0xF0.. => 4,
                _ => 1,
            };
            return if needs > back { len - back } else { len };
        }
        len
    }

    fn unit(self, two: [u8; 2]) -> u16 {
        if self == Letters::WideBig { u16::from_be_bytes(two) } else { u16::from_le_bytes(two) }
    }

    /// Add the text in the form for comparing.
    fn add(self, bytes: &[u8], to: &mut String) {
        if self != Letters::Utf8 {
            let units = bytes.as_chunks::<2>().0.iter().map(|&two| self.unit(two));
            return char::decode_utf16(units).for_each(|c| fold::push(c.unwrap_or(char::REPLACEMENT_CHARACTER), to));
        }
        for part in bytes.utf8_chunks() {
            part.valid().chars().for_each(|c| fold::push(c, to));
            part.invalid().iter().for_each(|&b| fold::push(b as char, to));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has(bytes: &[u8], words: &[&str]) -> bool {
        let words: Vec<Word> = words.iter().map(|w| Word::new(w)).collect();
        let mut looking = Looking::new(&words);
        let longest = looking.longest();
        pieces(bytes, longest, &|| false, &mut |text| {
            looking.look(text);
            !looking.found_all()
        });
        looking.found_all()
    }

    #[test]
    fn text_is_read_however_it_is_written() {
        assert!(has(b"\xFF\xFEZ\0e\0b\0", &["zeb"]));
        assert!(has(b"\xFE\xFF\0Z\0e\0b", &["zeb"]));
        assert!(!has(b"ze\0bra zebra", &["zebra"]), "not text");
        assert!(has("Crème BRÛLÉE".as_bytes(), &["brûlée"]));
        assert!(has("Crème BRÛLÉE".as_bytes(), &["creme", "brulee"]), "accents make no difference, as in names");
        assert!(has(b"Caf\xE9 au lait, na\xEFve", &["café", "naive"]), "a Windows code page");
        assert!(!has(b"one two", &["one", "three"]), "all words are needed");
        assert!(!has(b"", &["a"]));
    }

    /// Wherever a piece ends, a word that goes on in the next one is found.
    #[test]
    fn words_are_found_between_two_pieces() {
        for word in ["needle", "Größe", "写真日本", "🎉🎉", "и\u{306}од"] {
            let wide = |big: bool| -> Vec<u8> {
                word.encode_utf16().flat_map(|u| if big { u.to_be_bytes() } else { u.to_le_bytes() }).collect()
            };
            for (mark, bytes, letter) in [
                (&b""[..], word.as_bytes().to_vec(), &b"x"[..]),
                (b"\xFF\xFE", wide(false), b"x\0"),
                (b"\xFE\xFF", wide(true), b"\0x"),
            ] {
                for back in 0..=bytes.len() + 2 {
                    let mut file = mark.to_vec();
                    while file.len() + back < PIECE {
                        file.extend(letter);
                    }
                    file.extend(&bytes);
                    file.extend(letter.repeat(9));
                    assert!(has(&file, &[word]), "{word}, {back} bytes before the end");
                    assert!(!has(&file, &[&format!("{word}y")]));
                }
            }
        }
    }

    #[test]
    fn a_large_file_can_be_given_up() {
        assert_eq!(pieces(std::io::repeat(b'a'), 1, &|| true, &mut |_| true), None);
    }
}
