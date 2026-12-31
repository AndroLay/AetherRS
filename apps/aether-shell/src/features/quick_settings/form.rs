//! Text that is typed on a page: a new VPN, or the name and password of the hotspot.

use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN, VK_TAB};
use aether_shell_core::quick::secret::wipe;
use aether_shell_rt::drawing::{TF_S, text};
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::sf;
use super::{repaint, switches, vpn, with};
use super::pages::*;
use super::parts::*;
use super::state::State;

const FIELD: i32 = 870; // text fields, 870..=874
const SAVE: i32 = 882;
const CANCEL: i32 = 883;

/// The longest text of a field.
const MOST: usize = 120;
/// How the fields are called for undo and for the menu.
const NAMES: [&str; 5] = ["qs-form-0", "qs-form-1", "qs-form-2", "qs-form-3", "qs-form-4"];

/// VPN: name, server, user, password, key. Hotspot: name, password.
pub type Text = [String; 5];

pub struct Form {
    /// `None` = no form is open.
    pub text: Option<Text>,
    /// The field that is typed in.
    pub at: usize,
    /// Which kind of VPN, as an index of `vpn::TUNNELS`.
    pub tunnel: usize,
}

impl Form {
    pub const NEW: Form = Form { text: None, at: 0, tunnel: 0 };

    pub fn start(&mut self, text: Text) {
        self.end();
        *self = Form { text: Some(text), at: 0, tunnel: 0 };
    }

    /// Typed passwords don't stay in memory.
    pub fn end(&mut self) {
        if let Some(mut f) = self.text.take() {
            f.iter_mut().for_each(wipe);
        }
    }

    /// Tab: the field below, in the order they stand on the page.
    fn next(&mut self, order: &[usize]) {
        let n = order.iter().position(|i| *i == self.at).map_or(0, |n| (n + 1) % order.len());
        self.at = order[n];
    }
}

pub fn is_open() -> bool {
    with(|s| s.form.text.is_some())
}

/// Shows the form from its beginning.
pub fn open(text: Text) {
    with(|s| {
        s.form.start(text);
        s.page_scroll.top();
    });
}

pub fn field(a: &At, y: &mut f32, i: usize, hint: &str, secret: bool) {
    let pal = *PALETTE.borrow();
    // Drawing gets the dots of a password, never a copy of it.
    let dots = |t: &String| "\u{2022}".repeat(t.chars().count());
    let s = with(|s| s.form.text.as_ref().map(|f| if secret { dots(&f[i]) } else { f[i].clone() })).unwrap_or_default();
    let here = with(|s| s.form.at) == i;
    let b = *y + sf(30.0);
    draw_card(a.l, *y, a.r, b, sf(8.0), pal.track, if here { pal.accent } else { pal.line });
    hit(a, a.l, *y, a.r, b, FIELD + i as i32);
    let line = if s.is_empty() && !here { hint.to_string() } else if here { format!("{s}|") } else { s.clone() };
    let r = if s.is_empty() || !here { a.r } else { a.r - sf(90.0) };
    if here {
        aether_core::ime::here(a.l + sf(10.0) + aether_shell_rt::drawing::measure_text(&line, TF_S.borrow().as_ref()), *y, b);
    }
    let ink = if s.is_empty() && !here { pal.sub } else { pal.text };
    if s.is_empty() && !here {
        text(&line, TF_S.borrow().as_ref(), a.l + sf(10.0), *y, r - sf(10.0), b, ink, 1.0);
    } else {
        text(crate::lang::keep(&line), TF_S.borrow().as_ref(), a.l + sf(10.0), *y, r - sf(10.0), b, ink, 1.0);
    }
    *y = b + sf(7.0);
}

pub fn two(a: &At, y: &mut f32, yes: &str) {
    let mid = (a.l + a.r) * 0.5;
    button(a, a.l, mid - sf(4.0), *y, yes, true, SAVE);
    button(a, mid + sf(4.0), a.r, *y, "Cancel", false, CANCEL);
    *y += sf(42.0);
}

/// The fields in the order they stand on the page.
fn order(sub: i32) -> &'static [usize] {
    match (sub, with(|s| s.form.tunnel)) {
        (SUB_HOTSPOT, _) => &[0, 1],
        (_, vpn::L2TP) => &[0, 1, 4, 2, 3],
        _ => &[0, 1, 2, 3],
    }
}

fn save(sub: i32) {
    let Some(mut f) = with(|s| s.form.text.take()) else { return };
    if if sub == SUB_HOTSPOT { switches::hotspot_save(&f) } else { vpn::save(&f) } {
        f.iter_mut().for_each(wipe);
        with(State::forget_typed);
    } else {
        with(|s| s.form.text = Some(f));
    }
}

/// A click on one of the ids of the form.
pub fn activate(sub: i32, id: i32) -> bool {
    match id {
        SAVE => save(sub),
        CANCEL => with(State::forget_typed),
        FIELD..=874 => with(|s| s.form.at = (id - FIELD) as usize),
        _ => return false,
    }
    true
}

/// Changes the field outside of the state: a paste asks the clipboard, and that can send messages.
fn edit(f: impl FnOnce(usize, &mut String) -> bool) -> bool {
    let Some((at, mut text)) = with(|s| {
        let at = s.form.at.min(4);
        Some((at, std::mem::take(&mut s.form.text.as_mut()?[at])))
    }) else {
        return false;
    };
    let used = f(at, &mut text);
    with(|s| match s.form.text.as_mut() {
        Some(all) => all[at] = text,
        None => wipe(&mut text),
    });
    used
}

/// A key while a form is open. `true` = it was for the form.
pub fn key(sub: i32, vk: u16) -> bool {
    if !is_open() {
        return false;
    }
    if vk == VK_ESCAPE.0 {
        with(State::forget_typed);
    } else if vk == VK_RETURN.0 {
        save(sub);
    } else if vk == VK_TAB.0 {
        let o = order(sub);
        with(|s| s.form.next(o));
    } else {
        // The cursor is always at the end, so keys that would move it are left out.
        if !text_key(vk) {
            return true;
        }
        let used = edit(|at, s| {
            if at >= 3 { crate::text_edit::key_secret(NAMES[at], s, vk, MOST) } else { crate::text_edit::key(NAMES[at], s, vk, MOST) }
        });
        if used {
            repaint();
        }
        return used;
    }
    repaint();
    true
}

/// A typed character. `true` = it was for the form.
pub fn typed(ch: u16) -> bool {
    if !is_open() {
        return false;
    }
    edit(|at, s| {
        if at >= 3 { crate::text_edit::typed_secret(NAMES[at], s, ch, MOST) } else { crate::text_edit::typed(NAMES[at], s, ch, MOST) };
        true
    });
    repaint();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_goes_through_the_fields_as_they_stand_and_starts_again() {
        let mut f = Form::NEW;
        f.start(Default::default());
        let seen: Vec<usize> = (0..5).map(|_| { f.next(&[0, 1, 4, 2, 3]); f.at }).collect();
        assert_eq!(seen, [1, 4, 2, 3, 0]);
        // A field that this form doesn't have, after another kind was chosen.
        f.at = 4;
        f.next(&[0, 1, 2, 3]);
        assert_eq!(f.at, 0);
    }

    #[test]
    fn a_form_that_ends_leaves_no_text() {
        let mut f = Form::NEW;
        f.start(["Work".into(), "vpn.example.com".into(), "me".into(), "secret".into(), String::new()]);
        f.at = 3;
        f.end();
        assert!(f.text.is_none());
        f.start(Default::default());
        assert!(f.at == 0 && f.text.as_ref().is_some_and(|t| t.iter().all(String::is_empty)));
    }
}
