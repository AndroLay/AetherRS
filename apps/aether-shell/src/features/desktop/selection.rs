//! Which icons are selected, and as what the shell knows them.

use aether_shell_core::links::menu_link::What;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{ILClone, ILFree, ILGetSize};
use super::state::{state, state_mut};
use super::draw::invalidate_icon;

pub(super) fn hit(x: i32, y: i32) -> Option<usize> {
    let st = state();
    let m = st.m?;
    st.icons
        .iter()
        .position(|ic| x >= ic.x + 2 && x < ic.x + m.cell_w - 2 && y >= ic.y + 2 && y < ic.y + m.cell_h)
}

/// Uses a new selection and only draws the icons that changed.
pub(super) fn apply_selection(f: impl Fn(usize, bool) -> bool) {
    let changed: Vec<i32> = {
        let mut st = state_mut();
        let mut ch = Vec::new();
        for (k, ic) in st.icons.iter_mut().enumerate() {
            let want = f(k, ic.selected);
            if ic.selected != want {
                ic.selected = want;
                ch.push(k as i32);
            }
        }
        ch
    };
    for k in changed {
        invalidate_icon(k);
    }
}

pub(super) fn set_focus_anchor(i: i32, anchor: bool) {
    let mut st = state_mut();
    st.focus = i;
    if anchor {
        st.anchor = i;
    }
}

pub(super) fn select_only(i: usize) {
    apply_selection(|k, _| k == i);
    set_focus_anchor(i as i32, true);
}

pub(super) fn clear_selection() {
    apply_selection(|_, _| false);
}

pub(super) fn selected_indices() -> Vec<usize> {
    state().icons.iter().enumerate().filter(|(_, i)| i.selected).map(|(k, _)| k).collect()
}

/// Copies of pidls (freed on drop): safe across message loops (menu, drag) that can reload the icons.
pub(super) struct Pidls(pub(super) Vec<*mut ITEMIDLIST>);

impl Pidls {
    pub(super) fn arr(&self) -> Vec<*const ITEMIDLIST> {
        self.0.iter().map(|p| *p as *const ITEMIDLIST).collect()
    }
}

impl Drop for Pidls {
    fn drop(&mut self) {
        for p in &self.0 {
            // SAFETY: copies from ILClone that belong to this struct.
            unsafe { ILFree(Some(*p)) };
        }
    }
}

pub(super) fn selected_pidls() -> Pidls {
    let st = state();
    Pidls(
        st.icons
            .iter()
            .filter(|i| i.selected && !i.pidl.is_null())
            // SAFETY: the icon's pidl is valid during the borrow; Pidls owns the copy.
            .map(|i| unsafe { ILClone(i.pidl) })
            .filter(|p| !p.is_null())
            .collect(),
    )
}

/// The selected icons for the menu helper.
pub(super) fn selected_items() -> Option<What> {
    let pidls = selected_pidls();
    (!pidls.0.is_empty()).then(|| What::Items(pidls.0.iter().map(|p| pidl_bytes(*p)).collect()))
}

pub(super) fn pidl_bytes(p: *const ITEMIDLIST) -> Vec<u8> {
    // SAFETY: a valid id list; ILGetSize counts its bytes with the two zeros at the end.
    unsafe { std::slice::from_raw_parts(p.cast::<u8>(), ILGetSize(Some(p)) as usize) }.to_vec()
}
