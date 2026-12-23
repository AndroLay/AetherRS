//! The usual text shortcuts, the same in every AetherRS text box.
//!
//! * `install` adds what Windows' own edit boxes lack: Ctrl+A in all of them, and Ctrl+Backspace / Ctrl+Delete
//!   for a whole word (Windows types a box character, or deletes to the end of the line).
//! * `key`, `typed` and `view` are for the boxes AetherRS draws itself. The cursor and the selection live here;
//!   the box only keeps its text. One box per thread has the keyboard at a time, so one state is enough: `id`
//!   names the box, and when another box or another text comes along, the cursor starts at its end.

use std::cell::RefCell;
use std::ops::Range;

use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState;
use windows::Win32::UI::WindowsAndMessaging::*;

const CF_UNICODETEXT: u32 = 13;
const BACK: u16 = 0x08;
const END: u16 = 0x23;
const HOME: u16 = 0x24;
const LEFT: u16 = 0x25;
const RIGHT: u16 = 0x27;
const INSERT: u16 = 0x2D;
const DELETE: u16 = 0x2E;
const UNDO_STEPS: usize = 60;

// ---------------------------------------------------------------- words

/// 0 = space, 1 = letters and digits, 2 = everything else.
fn kind(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

/// Start of the word before `at` (byte offsets), skipping spaces first.
pub fn word_left(s: &str, at: usize) -> usize {
    let mut it = s[..at].char_indices().rev().skip_while(|c| kind(c.1) == 0);
    let Some((mut to, first)) = it.next() else { return 0 };
    for (i, c) in it {
        if kind(c) != kind(first) {
            break;
        }
        to = i;
    }
    to
}

/// Start of the word after `at`.
pub fn word_right(s: &str, at: usize) -> usize {
    let mut it = s[at..].char_indices().peekable();
    let Some(&(_, first)) = it.peek() else { return at };
    while it.next_if(|c| kind(first) != 0 && kind(c.1) == kind(first)).is_some() {}
    while it.next_if(|c| kind(c.1) == 0).is_some() {}
    it.peek().map_or(s.len(), |c| at + c.0)
}

// ---------------------------------------------------------------- boxes AetherRS draws

#[derive(Clone, Default, Debug)]
pub struct LineEdit {
    text: String,
    caret: usize,
    anchor: usize,
    undo: Vec<(String, usize)>,
    redo: Vec<(String, usize)>,
}

impl LineEdit {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    pub fn selection(&self) -> Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    /// Take over a text that was changed elsewhere; the cursor goes to its end.
    pub fn sync(&mut self, s: &str) {
        if self.text != s {
            *self = LineEdit { text: s.to_string(), caret: s.len(), anchor: s.len(), ..Default::default() };
        }
    }

    fn forget(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    fn save(&mut self) {
        self.undo.push((self.text.clone(), self.caret));
        if self.undo.len() > UNDO_STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn cut(&mut self, r: Range<usize>) {
        if !r.is_empty() {
            self.save();
            self.caret = r.start;
            self.anchor = r.start;
            self.text.replace_range(r, "");
        }
    }

    /// Put `s` in place of the selection. Line breaks become spaces; what exceeds `max` characters is left out.
    pub fn insert(&mut self, s: &str, max: usize) {
        let r = self.selection();
        let keep = self.text.chars().count() - self.text[r.clone()].chars().count();
        let line = s.trim_end_matches(['\r', '\n']).replace("\r\n", " ");
        let new: String = line.chars().map(|c| if c.is_control() { ' ' } else { c }).take(max.saturating_sub(keep)).collect();
        if new.is_empty() && (r.is_empty() || !s.is_empty()) {
            return;
        }
        self.save();
        self.text.replace_range(r.clone(), &new);
        self.caret = r.start + new.len();
        self.anchor = self.caret;
    }

    fn back(from: &mut Vec<(String, usize)>, to: &mut Vec<(String, usize)>, now: (String, usize)) -> Option<(String, usize)> {
        let old = from.pop()?;
        to.push(now);
        Some(old)
    }

    /// Handle a key. False = this key means nothing to the text, so the window may use it.
    /// `clip` reads or writes the clipboard; `secret` text is never copied.
    pub fn key(&mut self, vk: u16, ctrl: bool, shift: bool, max: usize, secret: bool, clip: &mut dyn FnMut(Option<&str>) -> Option<String>) -> bool {
        let sel = self.selection();
        let letter = |c: char| ctrl && vk == c as u16;
        if letter('V') || (shift && vk == INSERT) {
            if let Some(s) = clip(None) {
                self.insert(&s, max);
            }
            return true;
        }
        if letter('Z') || letter('Y') {
            let now = (self.text.clone(), self.caret);
            let redo = letter('Y') || shift;
            let old = if redo { Self::back(&mut self.redo, &mut self.undo, now) } else { Self::back(&mut self.undo, &mut self.redo, now) };
            if let Some((t, c)) = old {
                self.text = t;
                self.caret = c;
                self.anchor = c;
            }
            return true;
        }
        if self.text.is_empty() {
            return false;
        }
        if letter('A') {
            (self.anchor, self.caret) = (0, self.text.len());
            return true;
        }
        if letter('C') || letter('X') || (ctrl && vk == INSERT) || (shift && vk == DELETE) {
            if !sel.is_empty() && !secret {
                clip(Some(&self.text[sel.clone()]));
                if letter('X') || vk == DELETE {
                    self.cut(sel);
                }
            }
            return true;
        }
        let prev = |s: &str, at: usize| s[..at].char_indices().next_back().map_or(0, |c| c.0);
        let next = |s: &str, at: usize| s[at..].chars().next().map_or(at, |c| at + c.len_utf8());
        match vk {
            BACK | DELETE => {
                let r = match (sel.is_empty(), vk == BACK) {
                    (false, _) => sel,
                    // Words in a password stay unknown: the whole side goes.
                    (_, true) if ctrl => (if secret { 0 } else { word_left(&self.text, self.caret) })..self.caret,
                    (_, true) => prev(&self.text, self.caret)..self.caret,
                    (_, false) if ctrl => self.caret..(if secret { self.text.len() } else { word_right(&self.text, self.caret) }),
                    (_, false) => self.caret..next(&self.text, self.caret),
                };
                self.cut(r);
                return true;
            }
            LEFT | RIGHT if !sel.is_empty() && !shift && !ctrl => self.caret = if vk == LEFT { sel.start } else { sel.end },
            LEFT => self.caret = if ctrl { word_left(&self.text, self.caret) } else { prev(&self.text, self.caret) },
            RIGHT => self.caret = if ctrl { word_right(&self.text, self.caret) } else { next(&self.text, self.caret) },
            HOME => self.caret = 0,
            END => self.caret = self.text.len(),
            _ => return false,
        }
        if !shift {
            self.anchor = self.caret;
        }
        true
    }
}

thread_local! {
    static ACTIVE: RefCell<(&'static str, LineEdit)> = RefCell::new(("", LineEdit::default()));
    /// First half of a character outside the basic plane, such as an emoji.
    static HALF: std::cell::Cell<u16> = const { std::cell::Cell::new(0) };
}

/// Run `f` on the state of box `id`, first brought in line with its text `s`.
fn with<R>(id: &'static str, s: &str, f: impl FnOnce(&mut LineEdit) -> R) -> R {
    ACTIVE.with(|a| {
        let mut a = a.borrow_mut();
        if a.0 != id {
            *a = (id, LineEdit::default());
        }
        a.1.sync(s);
        f(&mut a.1)
    })
}

/// Edit the text `s` of box `id`. Returns what `f` returned and whether the text is another one now.
fn edit(id: &'static str, s: &mut String, f: impl FnOnce(&mut LineEdit) -> bool) -> (bool, bool) {
    let (used, new) = with(id, s, |e| {
        let used = f(e);
        (used, (e.text() != s.as_str()).then(|| e.text().to_string()))
    });
    let changed = new.is_some();
    if let Some(t) = new {
        *s = t;
    }
    (used, changed)
}

fn down(vk: i32) -> bool {
    // SAFETY: reads this thread's keyboard state.
    unsafe { GetKeyState(vk) < 0 }
}

/// A key pressed in box `id` holding `s`. True = handled: the text, the cursor or the selection changed.
pub fn key(id: &'static str, s: &mut String, vk: u16, max: usize) -> bool {
    key_in(id, s, vk, max, false)
}

/// The same for passwords and PINs: nothing is copied out of them or kept for undo.
pub fn key_secret(id: &'static str, s: &mut String, vk: u16, max: usize) -> bool {
    key_in(id, s, vk, max, true)
}

fn key_in(id: &'static str, s: &mut String, vk: u16, max: usize, secret: bool) -> bool {
    if down(0x12) {
        return false; // Alt belongs to menus and window commands
    }
    edit(id, s, |e| {
        let used = e.key(vk, down(0x11), down(0x10), max, secret, &mut |put| match put {
            Some(t) => {
                clip_put(t);
                None
            }
            None => clip_get(),
        });
        if secret {
            e.forget();
        }
        used
    })
    .0
}

/// A `WM_CHAR` unit typed into box `id` holding `s`. True = the text changed. Control characters are ignored.
pub fn typed(id: &'static str, s: &mut String, unit: u16, max: usize) -> bool {
    let c = match unit {
        0xD800..=0xDBFF => {
            HALF.set(unit);
            return false;
        }
        0xDC00..=0xDFFF => char::decode_utf16([HALF.replace(0), unit]).next().and_then(|r| r.ok()),
        _ => char::from_u32(unit as u32),
    };
    let Some(c) = c.filter(|c| !c.is_control()) else { return false };
    edit(id, s, |e| {
        e.insert(c.encode_utf8(&mut [0; 4]), max);
        true
    })
    .1
}

/// The same for passwords and PINs.
pub fn typed_secret(id: &'static str, s: &mut String, unit: u16, max: usize) -> bool {
    let new = typed(id, s, unit, max);
    with(id, s, |e| e.forget());
    new
}

/// Cursor position and selection (byte offsets) for drawing box `id`, which holds `s`.
pub fn view(id: &'static str, s: &str) -> (usize, Range<usize>) {
    with(id, s, |e| (e.caret(), e.selection()))
}

fn clip_get() -> Option<String> {
    // SAFETY: the clipboard is closed again on every path; the data is copied while it is locked.
    unsafe {
        OpenClipboard(None).ok()?;
        let read = || {
            let g = HGLOBAL(GetClipboardData(CF_UNICODETEXT).ok()?.0);
            let p = GlobalLock(g) as *const u16;
            if p.is_null() {
                return None;
            }
            let u = std::slice::from_raw_parts(p, GlobalSize(g) / 2);
            let n = u.iter().position(|&c| c == 0).unwrap_or(u.len()).min(1 << 16);
            let s = String::from_utf16_lossy(&u[..n]);
            let _ = GlobalUnlock(g);
            Some(s)
        };
        let s = read();
        let _ = CloseClipboard();
        s
    }
}

fn clip_put(s: &str) {
    let u: Vec<u16> = s.encode_utf16().chain([0]).collect();
    // SAFETY: the block is large enough; Windows owns it after SetClipboardData.
    unsafe {
        if OpenClipboard(None).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, u.len() * 2) {
            let p = GlobalLock(g) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(u.as_ptr(), p, u.len());
                let _ = GlobalUnlock(g);
                let _ = SetClipboardData(CF_UNICODETEXT, Some(HANDLE(g.0)));
            }
        }
        let _ = CloseClipboard();
    }
}

// ---------------------------------------------------------------- Windows' edit boxes

const EM_GETSEL: u32 = 0x00B0;
const EM_SETSEL: u32 = 0x00B1;
const EM_LINEINDEX: u32 = 0x00BB;
const EM_LINELENGTH: u32 = 0x00C1;
const EM_REPLACESEL: u32 = 0x00C2;
const EM_GETLINE: u32 = 0x00C4;
const EM_LINEFROMCHAR: u32 = 0x00C9;

/// Add the shortcuts to every edit box of the calling thread, including those Windows creates itself, such as
/// the one for renaming a file. Call once at the start of a program with windows.
pub fn install() {
    // SAFETY: a hook for this thread only; Windows removes it when the thread ends.
    unsafe {
        let _ = SetWindowsHookExW(WH_GETMESSAGE, Some(on_message), None, GetCurrentThreadId());
    }
}

unsafe extern "system" fn on_message(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: for WH_GETMESSAGE, lp points to the message GetMessage is about to return.
    unsafe {
        if code == HC_ACTION as i32 && wp.0 as u32 == PM_REMOVE.0 {
            let m = &mut *(lp.0 as *mut MSG);
            let vk = m.wParam.0 as u16;
            if m.message == WM_KEYDOWN && matches!(vk, 0x41 | BACK | DELETE) && down(0x11) && !down(0x12) && !down(0x10) {
                let mut cls = [0u16; 8];
                let n = GetClassNameW(m.hwnd, &mut cls);
                if n == 4 && String::from_utf16_lossy(&cls[..4]).eq_ignore_ascii_case("edit") && edit_key(m.hwnd, vk) {
                    m.message = WM_NULL; // no character follows, so no beep and no box
                }
            }
        }
        CallNextHookEx(None, code, wp, lp)
    }
}

/// Select all, or delete the word before or after the cursor, in one of Windows' edit boxes.
/// False = leave the key to Windows.
pub fn edit_key(h: HWND, vk: u16) -> bool {
    let send = |m: u32, w: usize, l: isize| {
        // SAFETY: standard edit messages to a window of this thread; buffers outlive the calls.
        unsafe { SendMessageW(h, m, Some(WPARAM(w)), Some(LPARAM(l))).0 }
    };
    if vk == 0x41 {
        send(EM_SETSEL, 0, -1);
        return true;
    }
    // SAFETY: plain style query.
    let style = unsafe { GetWindowLongPtrW(h, GWL_STYLE) } as u32;
    if style & ES_READONLY as u32 != 0 {
        return true;
    }
    let (mut a, mut b) = (0u32, 0u32);
    send(EM_GETSEL, &mut a as *mut u32 as usize, &mut b as *mut u32 as isize);
    if a == b {
        let at = a as usize;
        let line_of = |i: usize| send(EM_LINEFROMCHAR, i, 0).max(0) as usize;
        let read = |line: usize| -> Option<(usize, Vec<u16>)> {
            let from = usize::try_from(send(EM_LINEINDEX, line, 0)).ok()?;
            let n = send(EM_LINELENGTH, from, 0).max(0) as usize;
            if n >= u16::MAX as usize {
                return None; // too long for EM_GETLINE
            }
            let mut t = vec![0u16; n + 1];
            t[0] = n as u16; // EM_GETLINE reads the size of the buffer from its first unit
            let got = if n == 0 { 0 } else { send(EM_GETLINE, line, t.as_mut_ptr() as isize).max(0) as usize };
            t.truncate(got.min(n));
            Some((from, t))
        };
        let line = line_of(at);
        let Some((from, text)) = read(line) else { return false };
        let col = at.saturating_sub(from).min(text.len());
        let secret = style & ES_PASSWORD as u32 != 0;
        // Offsets are UTF-16 units here; words are found on the text itself.
        let units = |s: &str| s.encode_utf16().count();
        if vk == BACK {
            let left = String::from_utf16_lossy(&text[..col]);
            let gone = if secret { col } else { units(&left[word_left(&left, left.len())..]) };
            a = if col > 0 {
                (at - gone.min(at)) as u32
            } else if line > 0 {
                // At the start of a line: join it with the one above. A line broken only by wrapping has no
                // line break to remove, so its last word goes.
                let Some((up, above)) = read(line - 1) else { return false };
                if up + above.len() < at {
                    (up + above.len()) as u32
                } else {
                    let s = String::from_utf16_lossy(&above);
                    (at - units(&s[word_left(&s, s.len())..]).min(at)) as u32
                }
            } else {
                return true;
            };
        } else {
            let right = String::from_utf16_lossy(&text[col..]);
            let gone = if secret { text.len() - col } else { units(&right[..word_right(&right, 0)]) };
            if gone == 0 {
                return false; // end of the line: Windows removes the line break
            }
            b = (at + gone) as u32;
        }
        send(EM_SETSEL, a as usize, b as isize);
    }
    let none = [0u16];
    send(EM_REPLACESEL, 1, none.as_ptr() as isize);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::{w, PCWSTR};

    fn press(e: &mut LineEdit, clip: &mut String, vk: u16, ctrl: bool, shift: bool) -> bool {
        e.key(vk, ctrl, shift, 40, false, &mut |put| match put {
            Some(t) => {
                *clip = t.to_string();
                None
            }
            None => Some(clip.clone()),
        })
    }

    #[test]
    fn words() {
        let s = "one  two, caf\u{e9} \u{1F600}x";
        assert_eq!(word_left(s, s.len()), s.len() - 1);
        assert_eq!(word_left(s, s.len() - 1), s.len() - 5);
        assert_eq!(&s[word_left(s, 9)..9], ",");
        assert_eq!(&s[word_left(s, 8)..8], "two");
        assert_eq!(&s[word_left(s, 5)..5], "one  ");
        assert_eq!((word_left(s, 0), word_left("   ", 3)), (0, 0));
        assert_eq!(&s[..word_right(s, 0)], "one  ");
        assert_eq!(&s[5..word_right(s, 5)], "two");
        assert_eq!((word_right(s, s.len()), word_right("  a", 0)), (s.len(), 2));
    }

    #[test]
    fn typing_selecting_and_undo() {
        let (mut e, mut clip) = (LineEdit::default(), String::new());
        assert!(!press(&mut e, &mut clip, LEFT, false, false), "an empty box leaves the arrows to the list");
        e.insert("hello big world", 40);
        press(&mut e, &mut clip, BACK, true, false);
        assert_eq!(e.text(), "hello big ");
        press(&mut e, &mut clip, LEFT, true, true);
        assert_eq!(&e.text()[e.selection()], "big ");
        press(&mut e, &mut clip, b'X' as u16, true, false);
        assert_eq!((e.text(), clip.as_str()), ("hello ", "big "));
        press(&mut e, &mut clip, HOME, false, false);
        press(&mut e, &mut clip, b'V' as u16, true, false);
        assert_eq!((e.text(), e.caret()), ("big hello ", 4));
        press(&mut e, &mut clip, b'A' as u16, true, false);
        assert_eq!(e.selection(), 0..10);
        e.insert("z", 40);
        assert_eq!(e.text(), "z");
        press(&mut e, &mut clip, b'Z' as u16, true, false);
        press(&mut e, &mut clip, b'Z' as u16, true, false);
        assert_eq!(e.text(), "hello ");
        press(&mut e, &mut clip, b'Y' as u16, true, false);
        assert_eq!(e.text(), "big hello ");
        press(&mut e, &mut clip, HOME, false, false);
        press(&mut e, &mut clip, DELETE, true, false);
        assert_eq!(e.text(), "hello ");
        // Changed elsewhere: the cursor goes to the end.
        e.sync("new");
        assert_eq!((e.caret(), e.selection().is_empty()), (3, true));
    }

    #[test]
    fn limits_and_secrets() {
        let mut e = LineEdit::default();
        e.insert("a\r\nb\tc\r\n", 40);
        assert_eq!(e.text(), "a b c");
        e.insert("0123456789", 8);
        assert_eq!(e.text(), "a b c012");
        e.insert("x", 8);
        assert_eq!(e.text(), "a b c012");
        let mut copied = false;
        let mut clip = |p: Option<&str>| {
            copied |= p.is_some();
            None
        };
        e.key(b'A' as u16, true, false, 8, true, &mut clip);
        assert!(e.key(b'C' as u16, true, false, 8, true, &mut clip));
        assert!(e.key(b'X' as u16, true, false, 8, true, &mut clip));
        assert_eq!((copied, e.text().len()), (false, 8));
    }

    #[test]
    fn boxes_do_not_share_undo_or_passwords() {
        let mut pin = String::new();
        for u in "1234".encode_utf16() {
            assert!(typed_secret("pin", &mut pin, u, 16));
        }
        with("pin", "1234", |e| assert!(e.undo.is_empty()));
        pin.clear();
        assert_eq!(view("other", ""), (0, 0..0));
        with("other", "", |e| assert!(e.undo.is_empty() && e.text().is_empty()));
        let mut note = String::new();
        for u in "a\u{1F600}b\r".encode_utf16() {
            typed("note", &mut note, u, 10);
        }
        assert_eq!((note.as_str(), view("note", &note).0), ("a\u{1F600}b", 6));
    }

    /// The real Windows edit box, single line and with several lines.
    #[test]
    fn windows_edit_boxes() {
        // SAFETY: hidden windows of this thread, destroyed at the end.
        unsafe {
            let run = |multi: bool, text: PCWSTR, at: usize, vk: u16| {
                let st = WS_POPUP.0 | if multi { (ES_MULTILINE | ES_AUTOVSCROLL) as u32 } else { ES_AUTOHSCROLL as u32 };
                let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), text, WINDOW_STYLE(st), 0, 0, 900, 200, None, None, None, None).unwrap();
                SendMessageW(h, EM_SETSEL, Some(WPARAM(at)), Some(LPARAM(at as isize)));
                let used = edit_key(h, vk);
                let mut b = [0u16; 100];
                let n = GetWindowTextW(h, &mut b) as usize;
                let _ = DestroyWindow(h);
                used.then(|| String::from_utf16_lossy(&b[..n]))
            };
            let t = |s: &str| Some(s.to_string());
            assert_eq!(run(false, w!("hello big world"), 15, BACK), t("hello big "));
            assert_eq!(run(false, w!("hello big world"), 6, DELETE), t("hello world"));
            assert_eq!(run(false, w!("hello"), 0, BACK), t("hello"));
            assert_eq!(run(false, w!("a \u{1F600}\u{1F600}"), 6, BACK), t("a "));
            assert_eq!(run(true, w!("one two\r\nthree four"), 17, BACK), t("one two\r\nthree ur"));
            assert_eq!(run(true, w!("one two\r\nthree"), 9, BACK), t("one twothree"));
            assert_eq!(run(true, w!("one\r\ntwo"), 3, DELETE), None, "Windows joins the lines");
        }
    }

    /// Real key messages through the hook: the shortcut is used up, other keys pass.
    #[test]
    fn hook_catches_the_shortcuts() {
        use windows::Win32::UI::Input::KeyboardAndMouse::SetKeyboardState;
        // SAFETY: a hidden window, the hook, and the keyboard state of this test's own thread.
        unsafe {
            install();
            let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), w!("one two three"), WS_POPUP, 0, 0, 300, 40, None, None, None, None).unwrap();
            SendMessageW(h, EM_SETSEL, Some(WPARAM(13)), Some(LPARAM(13)));
            let press = |ctrl: bool, vk: u16| {
                let mut keys = [0u8; 256];
                keys[0x11] = if ctrl { 0x80 } else { 0 };
                SetKeyboardState(&keys).unwrap();
                PostMessageW(Some(h), WM_KEYDOWN, WPARAM(vk as usize), LPARAM(1)).unwrap();
                let mut m = MSG::default();
                let mut left = false;
                while PeekMessageW(&mut m, Some(h), 0, 0, PM_REMOVE).as_bool() {
                    left |= m.message == WM_KEYDOWN;
                }
                left
            };
            let text = || {
                let mut b = [0u16; 40];
                let n = GetWindowTextW(h, &mut b) as usize;
                String::from_utf16_lossy(&b[..n])
            };
            assert!(!press(true, BACK));
            assert_eq!(text(), "one two ");
            assert!(press(false, BACK), "a plain Backspace stays with Windows");
            assert!(!press(true, 0x41));
            let (mut a, mut b) = (9u32, 9u32);
            SendMessageW(h, EM_GETSEL, Some(WPARAM(&mut a as *mut u32 as usize)), Some(LPARAM(&mut b as *mut u32 as isize)));
            assert_eq!((a, b), (0, 8));
            SetKeyboardState(&[0u8; 256]).unwrap();
            let _ = DestroyWindow(h);
        }
    }
}
