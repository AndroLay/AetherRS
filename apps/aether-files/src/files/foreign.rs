//! The menu entries that Windows and other programs offer for files. They are loaded and run in the menu helper
//! (`aether_shell_core::links::foreign_menu`), so a faulty one can't end the File Explorer window (docs/decisions/0002).

use std::cell::Cell;
use std::ffi::c_void;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LRESULT, POINT, WPARAM};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{ILGetSize, IShellItem, IShellItemArray, SHGetIDListFromObject};
use windows::Win32::UI::WindowsAndMessaging::*;

use aether_shell_core::links::foreign_menu;
use aether_shell_core::links::foreign_menu::NoMenu;
use aether_shell_core::links::menu_link::{Entry, What};

use crate::files::win::{fm_status, fm_with_win};
use crate::wide::{pcw, to_wide_z};

/// The first menu of a while also starts the helper.
const MOST: Duration = Duration::from_secs(8);

thread_local! {
    /// Between opening and closing of our menu, its messages must not reach the folder view.
    static SHOWN: Cell<bool> = const { Cell::new(false) };
}

/// The bytes of a complete id list. The caller keeps the list.
fn bytes(p: *const ITEMIDLIST) -> Option<Vec<u8>> {
    // SAFETY: a valid id list; ILGetSize counts its bytes with the two zeros at the end.
    (!p.is_null()).then(|| unsafe { std::slice::from_raw_parts(p.cast::<u8>(), ILGetSize(Some(p)) as usize) }.to_vec())
}

fn id_of(it: &IShellItem) -> Option<Vec<u8>> {
    // SAFETY: the list was made for us and is freed after copying.
    unsafe {
        let p = SHGetIDListFromObject(it).ok()?;
        let b = bytes(p);
        CoTaskMemFree(Some(p as *const c_void));
        b
    }
}

pub(crate) fn one(it: &IShellItem) -> Option<What> {
    id_of(it).map(|b| What::Things(vec![b]))
}

/// The selected items; `None` when there are none.
pub(crate) fn all(arr: &IShellItemArray) -> Option<What> {
    // SAFETY: an array of the calling thread.
    let v: Vec<Vec<u8>> =
        unsafe { (0..arr.GetCount().ok()?).filter_map(|i| arr.GetItemAt(i).ok()).filter_map(|it| id_of(&it)).collect() };
    (!v.is_empty()).then_some(What::Things(v))
}

/// The empty space of a folder.
pub(crate) fn inside(folder: *const ITEMIDLIST) -> Option<What> {
    bytes(folder).map(What::Inside)
}

/// Shows the menu and waits for the choice. `open_with` is a submenu of the caller. `own` gets the id and the name of what was chosen, and says whether it took care of it.
/// Everything else runs in the helper.
pub(crate) fn show(
    owner: HWND,
    frame: HWND,
    what: What,
    flags: u32,
    pt: POINT,
    open_with: Option<HMENU>,
    own: impl FnOnce(u32, &str) -> bool,
) {
    let (_open, entries) = match foreign_menu::ask(what, flags).wait(MOST) {
        Ok(menu) => menu,
        Err(NoMenu::Replaced) => return,
        Err(NoMenu::Failed) => {
            fm_with_win(frame, |w| fm_status(w, "The menu could not be opened. Please try again", true));
            return;
        }
    };
    // SAFETY: a new menu, destroyed below; `open_with` is taken out before, because it belongs to the caller.
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        foreign_menu::fill(menu, &entries);
        let place = open_with.map(|sub| put_open_with(menu, &entries, sub));
        SHOWN.set(true);
        let id = TrackPopupMenuEx(menu, (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_TOPALIGN).0, pt.x, pt.y, owner, None).0;
        SHOWN.set(false);
        if let Some(i) = place {
            let _ = RemoveMenu(menu, i, MF_BYPOSITION);
        }
        let _ = DestroyMenu(menu);
        let Ok(id @ 1..) = u32::try_from(id) else { return };
        // The commands of a submenu came later; none of them is handled here.
        let verb = entries.iter().find(|e| e.id == id).map_or("", |e| e.verb.as_str());
        if !own(id, verb) {
            if !matches!(verb, "copy" | "cut" | "properties") {
                crate::files::ops::undo::mark_shell_op();
            }
            foreign_menu::run(id, pt);
        }
    }
}

/// Our "Open with" instead of Windows' own, which needs Explorer. Gives its place.
unsafe fn put_open_with(menu: HMENU, entries: &[Entry], sub: HMENU) -> u32 {
    let theirs = entries.iter().position(|e| {
        let text = e.text.replace('&', "").trim().trim_end_matches("...").to_lowercase();
        e.verb == "openas" || text == "open with" || text == "buka dengan"
    });
    let at = match theirs {
        Some(i) => {
            let _ = DeleteMenu(menu, i as u32, MF_BYPOSITION);
            i
        }
        None => entries.len().min(1),
    } as u32;
    let title = to_wide_z("Open wit&h");
    let _ = InsertMenuW(menu, at, MF_BYPOSITION | MF_POPUP, sub.0 as usize, pcw(&title));
    at
}

/// For the window that owns the menu: fills a submenu that is about to open, and keeps the rest from the folder view.
pub(crate) fn menu_msg(m: u32, wp: WPARAM) -> Option<LRESULT> {
    let ours = SHOWN.get() && matches!(m, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR);
    (ours || foreign_menu::on_message(m, wp)).then(|| {
        if ours {
            foreign_menu::on_message(m, wp);
        }
        LRESULT(0)
    })
}
