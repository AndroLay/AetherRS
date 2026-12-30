//! The one form in which names and search words are compared: lower case, without accents. The index, Start, the places
//! list and the ranking all use it, so that the same word finds the same things everywhere.

use std::borrow::Cow;
use std::cell::RefCell;

/// Accents that are written as a character of their own, as macOS and many archives do.
fn is_mark(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36F}')
}

/// A lower-case letter without its accent. Letters that stand for two are in `push`.
fn plain(c: char) -> char {
    match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' | 'ǎ' | 'ạ'..='ặ' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' | 'đ' | 'ð' => 'd',
        'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' | 'ẹ'..='ệ' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' | 'ħ' => 'h',
        'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' | 'ǐ' | 'ỉ' | 'ị' => 'i',
        'ĵ' => 'j',
        'ķ' | 'ĸ' => 'k',
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' | 'ŋ' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' | 'ơ' | 'ǒ' | 'ọ'..='ợ' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' | 'ſ' => 's',
        'ţ' | 'ť' | 'ŧ' | 'ț' => 't',
        'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'ư' | 'ǔ' | 'ǖ' | 'ǘ' | 'ǚ' | 'ǜ' | 'ụ'..='ự' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' | 'ỳ'..='ỹ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        'ά' => 'α',
        'έ' => 'ε',
        'ή' => 'η',
        'ί' | 'ϊ' | 'ΐ' => 'ι',
        'ό' => 'ο',
        'ύ' | 'ϋ' | 'ΰ' => 'υ',
        'ώ' => 'ω',
        'ς' => 'σ',
        // й stays: it is a letter of its own and never written as и.
        'ё' => 'е',
        'ї' => 'і',
        'ў' => 'у',
        _ => c,
    }
}

/// Add a letter in the form for comparing.
pub(crate) fn push(c: char, out: &mut String) {
    if c.is_ascii() {
        return out.push(c.to_ascii_lowercase());
    }
    if c == '\u{306}' && out.ends_with('и') {
        out.pop();
        return out.push('й');
    }
    for l in c.to_lowercase().filter(|l| !is_mark(*l)) {
        match l {
            'ß' => out.push_str("ss"),
            'æ' => out.push_str("ae"),
            'œ' => out.push_str("oe"),
            'þ' => out.push_str("th"),
            'ĳ' => out.push_str("ij"),
            l => out.push(plain(l)),
        }
    }
}

/// `s` in the form for comparing. Text that is in it already is not copied.
pub fn fold(s: &str) -> Cow<'_, str> {
    if s.bytes().all(|b| b.is_ascii() && !b.is_ascii_uppercase()) {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    s.chars().for_each(|c| push(c, &mut out));
    Cow::Owned(out)
}

/// The same for Windows' own encoding.
pub fn fold_units(s: &[u16]) -> Cow<'_, [u16]> {
    if s.iter().all(|&u| u < 0x80 && !(0x41..=0x5A).contains(&u)) {
        return Cow::Borrowed(s);
    }
    with(&String::from_utf16_lossy(s), |f| Cow::Owned(f.encode_utf16().collect()))
}

/// `fold` for names that are looked at once, without an allocation for each.
pub(crate) fn with<R>(s: &str, f: impl FnOnce(&str) -> R) -> R {
    thread_local!(static ROOM: RefCell<String> = const { RefCell::new(String::new()) });
    // Taken out while `f` runs, so that a call inside a call gets its own.
    let mut room = ROOM.take();
    room.clear();
    s.chars().for_each(|c| push(c, &mut room));
    let r = f(&room);
    // A long text, such as one from the clipboard, doesn't stay in memory.
    if room.capacity() <= 1 << 16 {
        ROOM.set(room);
    }
    r
}

/// Order of names as people read them: "file 2" before "file 10", capitals and accents make no difference.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering::Equal;
    let number = |s: &str| -> usize { s.bytes().take_while(u8::is_ascii_digit).count() };
    let (mut x, mut y) = (a, b);
    loop {
        let (n, m) = (number(x), number(y));
        if n > 0 && m > 0 {
            let (p, q) = (x[..n].trim_start_matches('0'), y[..m].trim_start_matches('0'));
            let o = p.len().cmp(&q.len()).then_with(|| p.cmp(q));
            if o != Equal {
                return o;
            }
            (x, y) = (&x[n..], &y[m..]);
            continue;
        }
        let (mut i, mut j) = (x.chars(), y.chars());
        match (i.next(), j.next()) {
            (Some(c), Some(d)) => {
                let low = |c: char| if c.is_ascii() { c.to_ascii_lowercase() } else { plain(c.to_lowercase().next().unwrap_or(c)) };
                let o = low(c).cmp(&low(d));
                if o != Equal {
                    return o;
                }
                (x, y) = (i.as_str(), j.as_str());
            }
            // Equal but for capitals, accents or zeros: still always the same order.
            (None, None) => return a.cmp(b),
            (c, d) => return c.is_some().cmp(&d.is_some()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_way_of_writing_a_name_is_the_same() {
        for (a, b) in [
            ("ПРИВЕТ", "привет"),
            ("ΑΘΗΝΑ", "Αθήνα"),
            ("ΟΔΟΣ", "οδός"),
            ("caf\u{e9}", "CAFE\u{301}"),
            ("Łódź", "lodz"),
            ("Straße", "STRASSE"),
            ("STRA\u{1E9E}E", "strasse"),
            ("\u{419}ог", "и\u{306}ОГ"),
            ("Ёлка", "елка"),
            ("İstanbul", "istanbul"),
            ("Việt Nam", "viet nam"),
            ("Şiş ğ", "sis g"),
            ("Œuvre Ærø", "oeuvre aero"),
        ] {
            assert_eq!(fold(a), fold(b), "{a} {b}");
            let u: Vec<u16> = a.encode_utf16().collect();
            assert_eq!(String::from_utf16_lossy(&fold_units(&u)), fold(a));
        }
        assert_ne!(fold("мои"), fold("мой"));
        assert!(matches!(fold("report 2.txt"), Cow::Borrowed(_)));
        assert_eq!(fold("日本語 😀"), "日本語 😀");
    }

    #[test]
    fn numbers_are_read_as_numbers() {
        let mut v = ["file10", "File2", "file 1", "file02", "", "über", "zoo", "file2b"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["", "file 1", "File2", "file02", "file2b", "file10", "über", "zoo"]);
    }
}
