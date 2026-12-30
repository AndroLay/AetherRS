//! What somebody meant who typed with another keyboard layout than they thought: "ghbdtn" is "привет".

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayoutList, HKL, MAPVK_VK_TO_VSC_EX, MAPVK_VSC_TO_VK_EX, MapVirtualKeyExW, ToUnicodeEx, VK_CONTROL, VK_MENU, VK_SHIFT,
    VkKeyScanExW,
};

/// The layouts of this PC. Most have only one.
fn installed() -> Vec<HKL> {
    // SAFETY: without room for an answer only the number is given; then the list is as long as that.
    unsafe {
        let mut out = vec![HKL::default(); GetKeyboardLayoutList(None).max(0) as usize];
        let n = GetKeyboardLayoutList(Some(&mut out));
        out.truncate(n.max(0) as usize);
        out
    }
}

/// What the same keys give in the other layouts of this PC.
pub(super) fn meant(text: &str) -> Vec<String> {
    let all = installed();
    let mut out = Vec::new();
    if all.len() < 2 || text.is_empty() {
        return out;
    }
    for &from in &all {
        let Some(keys) = text.encode_utf16().map(|unit| Key::of(unit, from)).collect::<Option<Vec<Key>>>() else { continue };
        for &to in all.iter().filter(|&&to| to != from) {
            if let Some(other) = keys.iter().map(|key| key.letter(to)).collect::<Option<String>>() {
                if other != text && !out.contains(&other) {
                    out.push(other);
                }
            }
        }
    }
    out
}

/// A place on the keyboard.
struct Key {
    scan: u32,
    /// One bit each for Shift, Ctrl and Alt.
    held: u8,
}

impl Key {
    fn of(unit: u16, layout: HKL) -> Option<Key> {
        // SAFETY: only looks into the layout.
        let (key, scan) = unsafe {
            let key = VkKeyScanExW(unit, layout);
            (key, MapVirtualKeyExW(u32::from(key as u8), MAPVK_VK_TO_VSC_EX, Some(layout)))
        };
        (key != -1 && scan != 0).then_some(Key { scan, held: (key >> 8) as u8 })
    }

    fn letter(&self, layout: HKL) -> Option<char> {
        let mut state = [0u8; 256];
        for (bit, key) in [(1, VK_SHIFT), (2, VK_CONTROL), (4, VK_MENU)] {
            if self.held & bit != 0 {
                state[usize::from(key.0)] = 0x80;
            }
        }
        let mut out = [0u16; 4];
        // SAFETY: the buffers live through the call. 4: an accent that waits for its letter stays where it is.
        let n = unsafe {
            let key = MapVirtualKeyExW(self.scan, MAPVK_VSC_TO_VK_EX, Some(layout));
            ToUnicodeEx(key, self.scan, &state, &mut out, 4, Some(layout))
        };
        if n == 1 { char::from_u32(out[0].into()) } else { None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only layouts of this PC can be used, so the ways there and back have to agree.
    #[test]
    fn a_key_gives_its_letter_again() {
        for layout in installed() {
            for c in 'a'..='z' {
                if let Some(key) = Key::of(c as u16, layout) {
                    assert_eq!(key.letter(layout), Some(c));
                }
            }
        }
        assert!(meant("").is_empty());
        for other in meant("ghbdtn") {
            assert!(other != "ghbdtn" && meant(&other).iter().any(|t| t == "ghbdtn"));
        }
    }
}
