//! Text that must not stay in memory: passwords and PINs.

use std::ops::Deref;

/// Overwrites the text with zeros and empties it.
pub fn wipe(s: &mut String) {
    // SAFETY: zeros are valid text, and the length stays the same.
    unsafe { s.as_bytes_mut() }.fill(0);
    std::hint::black_box(&s);
    s.clear();
}

/// A password or a PIN. Wherever it is dropped, the text is overwritten first. It can't be cloned or printed by accident.
/// While it is being typed the text may have moved to a larger place; `with_room` avoids that.
#[derive(Default)]
pub struct Secret(String);

impl Secret {
    pub const NEW: Secret = Secret(String::new());

    pub fn with_room(bytes: usize) -> Secret {
        Secret(String::with_capacity(bytes))
    }

    /// For a text field.
    pub fn edit(&mut self) -> &mut String {
        &mut self.0
    }

    /// Dots for the screen, as many as there are characters.
    pub fn dots(&self) -> String {
        "\u{2022}".repeat(self.0.chars().count())
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

impl From<String> for Secret {
    fn from(s: String) -> Secret {
        Secret(s)
    }
}

impl Deref for Secret {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wiping_empties_the_text_and_keeps_its_place() {
        let mut s = String::from("p\u{e4}ssword");
        let room = s.capacity();
        wipe(&mut s);
        assert!(s.is_empty() && s.capacity() == room);
    }

    #[test]
    fn dots_count_characters_and_not_bytes() {
        assert_eq!(Secret::from(String::from("p\u{e4}\u{4e16}")).dots().chars().count(), 3);
    }
}
