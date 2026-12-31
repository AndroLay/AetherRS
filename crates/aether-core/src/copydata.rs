//! Text between our windows (WM_COPYDATA). Any program of the user can send this message, so what arrives is checked
//! here once: a missing block, a length that is too large, half a letter at the end, a block that isn't aligned.

use std::ffi::c_void;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_COPYDATA};

/// Longest message that is read, in bytes.
pub const MOST: usize = 4 << 20;

/// The bytes of a message with `tag`. `None` = another one, or not a whole one.
///
/// # Safety
/// `lp` is the LPARAM of a WM_COPYDATA that is being handled, and the bytes are not kept after it.
pub unsafe fn bytes<'a>(lp: LPARAM, tag: usize) -> Option<&'a [u8]> {
    // SAFETY: Windows gives a pointer to the structure, or 0 comes from a program that made the message up.
    let c = unsafe { (lp.0 as *const COPYDATASTRUCT).as_ref() }?;
    let len = c.cbData as usize;
    if c.dwData != tag || c.lpData.is_null() || len > MOST {
        return None;
    }
    // SAFETY: Windows keeps cbData bytes at lpData readable while the message is handled.
    Some(unsafe { std::slice::from_raw_parts(c.lpData.cast(), len) })
}

/// The UTF-16 text of a message with `tag`, up to its first NUL.
///
/// # Safety
/// As for `bytes`.
pub unsafe fn text(lp: LPARAM, tag: usize) -> Option<String> {
    // SAFETY: passed on to the caller.
    unsafe { bytes(lp, tag) }.map(from_units)
}

fn from_units(b: &[u8]) -> String {
    let units = b.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)).take_while(|&c| c != 0);
    char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
}

/// Send bytes and wait for the answer, at most `ms`. `None` = the window is gone or hangs.
pub fn send(to: HWND, from: HWND, tag: usize, data: &[u8], ms: u32) -> Option<usize> {
    let cds = COPYDATASTRUCT { dwData: tag, cbData: data.len() as u32, lpData: data.as_ptr() as *mut c_void };
    let mut answer = 0usize;
    // SAFETY: cds and data live for the call, and the receiver only reads them.
    let sent = unsafe {
        SendMessageTimeoutW(to, WM_COPYDATA, WPARAM(from.0 as usize), LPARAM(&raw const cds as isize), SMTO_ABORTIFHUNG, ms, Some(&mut answer))
    };
    (sent.0 != 0).then_some(answer)
}

/// Send UTF-16 text to a window of ours. True when it was taken.
pub fn send_units(to: HWND, tag: usize, units: &[u16]) -> bool {
    let data: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
    send(to, HWND::default(), tag, &data, 10_000).is_some_and(|answer| answer != 0)
}

pub fn send_text(to: HWND, tag: usize, text: &str) -> bool {
    send_units(to, tag, &text.encode_utf16().collect::<Vec<u16>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(tag: usize, data: &[u8], len: usize) -> Option<String> {
        let cds = COPYDATASTRUCT { dwData: tag, cbData: len as u32, lpData: data.as_ptr() as *mut c_void };
        // SAFETY: cds and data live through the call; `len` is only larger than the data when it is refused unread.
        unsafe { text(LPARAM(&raw const cds as isize), 7) }
    }

    #[test]
    fn only_whole_messages_of_the_right_kind_are_read() {
        let hello: Vec<u8> = "héllo\0rest".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(read(7, &hello, hello.len()).as_deref(), Some("héllo"));
        assert_eq!(read(8, &hello, hello.len()), None);
        assert_eq!(read(7, &hello, MOST + 1), None);
        // Half a letter at the end is left out, and an odd address is no problem.
        assert_eq!(read(7, &hello[..5], 5).as_deref(), Some("hé"));
        assert_eq!(read(7, &hello[1..4], 3).map(|s| s.chars().count()), Some(1));
        // SAFETY: nothing is read from 0.
        assert_eq!(unsafe { text(LPARAM(0), 7) }, None);
    }
}
