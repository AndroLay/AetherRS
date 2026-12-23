//! Alur yang membuka dialog atau menu. Dijalankan di luar pinjaman `App` karena dialog
//! memompa pesan sendiri; `with` meminjam `App` sebentar untuk setiap langkah.
#![allow(dead_code)]

use std::cell::Cell;
use std::path::Path;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GetWindowLongPtrW, SendMessageW, SetWindowTextW, GWLP_USERDATA, WM_SYSCOMMAND,
};

use crate::notepad::app::{message, App, Next};
use crate::notepad::config;
use crate::notepad::store;
use crate::notepad::tabs::Peek;
use crate::notepad::win::{self, wide, Item};

thread_local! {
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

/// Pinjam `App` milik jendela. Panggilan bersarang (pesan yang dikirim saat `App` dipinjam)
/// mengembalikan None, jadi tidak pernah ada dua pinjaman `&mut` sekaligus.
pub fn with<T>(hwnd: HWND, f: impl FnOnce(&mut App) -> T) -> Option<T> {
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut App;
    if p.is_null() || BUSY.with(|b| b.replace(true)) {
        return None;
    }
    let out = f(unsafe { &mut *p });
    BUSY.with(|b| b.set(false));
    Some(out)
}

/// Jalankan aksi lanjutan sampai habis, lalu sinkronkan judul jendela.
pub fn run(hwnd: HWND, first: Next) {
    let mut next = first;
    loop {
        next = match next {
            Next::None => break,
            Next::Cmd(id) => command(hwnd, id),
            Next::Menu(k) => menu(hwnd, k),
            Next::CloseTab(i) => {
                close_tab(hwnd, i);
                Next::None
            }
            Next::Open(p) => {
                open_path(hwnd, &p);
                Next::None
            }
            Next::OpenConfig => {
                unsafe { win::shell_open(hwnd, &config::path().to_string_lossy()) };
                Next::None
            }
            Next::Sys(sc) => {
                unsafe { SendMessageW(hwnd, WM_SYSCOMMAND, sc as usize, 0) };
                Next::None
            }
        };
    }
    sync(hwnd);
}

/// Pasang judul jendela bila berubah.
pub fn sync(hwnd: HWND) {
    let t = with(hwnd, |a| {
        let t = a.title_text();
        if t == a.last_title {
            None
        } else {
            a.last_title = t.clone();
            Some(t)
        }
    });
    if let Some(Some(t)) = t {
        unsafe { SetWindowTextW(hwnd, wide(&t).as_ptr()) };
    }
}

fn set_modal(hwnd: HWND, on: bool) {
    with(hwnd, |a| {
        a.modal = on;
        a.drag = crate::notepad::app::Drag::None;
        a.hover = None;
        a.inval();
    });
}

/// Kotak pesan dengan input jendela utama ditahan.
fn ask(hwnd: HWND, text: &str, flags: u32) -> i32 {
    set_modal(hwnd, true);
    let r = message(hwnd, text, flags);
    set_modal(hwnd, false);
    r
}

fn command(hwnd: HWND, id: u32) -> Next {
    match id {
        1002 => {
            set_modal(hwnd, true);
            let p = unsafe { store::pick_open(hwnd) };
            set_modal(hwnd, false);
            if let Some(p) = p {
                open_path(hwnd, &p);
            }
        }
        1003 => {
            if let Some(i) = with(hwnd, |a| if a.is_editor() { Some(a.active) } else { None }).flatten() {
                save_tab(hwnd, i);
            }
        }
        1004 => {
            if let Some(i) = with(hwnd, |a| if a.is_editor() { Some(a.active) } else { None }).flatten() {
                save_as_dialog(hwnd, i);
            }
        }
        1005 => return with(hwnd, |a| Next::CloseTab(a.active)).unwrap_or(Next::None),
        1007 => close_window(hwnd),
        1023 => export_html(hwnd),
        1015 => {
            ask(
                hwnd,
                concat!("AetherRS Notepad ", env!("CARGO_PKG_VERSION"), "\nText and Markdown in tabs, grown out of Quillpad.\n\nNotes and unsaved changes are kept and come back at the next start."),
                0x40,
            );
        }
        _ => return with(hwnd, |a| a.cmd(id)).unwrap_or(Next::None),
    }
    Next::None
}

const FILE: [Item<'static>; 9] = [
    Item::Cmd(1001, "New tab\tCtrl+N"),
    Item::Cmd(1002, "Open…\tCtrl+O"),
    Item::Cmd(1003, "Save\tCtrl+S"),
    Item::Cmd(1004, "Save as…\tCtrl+Shift+S"),
    Item::Sep,
    Item::Cmd(1005, "Close tab\tCtrl+W"),
    Item::Cmd(1006, "Settings\tCtrl+,"),
    Item::Sep,
    Item::Cmd(1007, "Exit"),
];

const EDIT: [Item<'static>; 12] = [
    Item::Cmd(1008, "Undo\tCtrl+Z"),
    Item::Cmd(1018, "Redo\tCtrl+Y"),
    Item::Sep,
    Item::Cmd(1009, "Cut\tCtrl+X"),
    Item::Cmd(1010, "Copy\tCtrl+C"),
    Item::Cmd(1011, "Paste\tCtrl+V"),
    Item::Cmd(1012, "Select all\tCtrl+A"),
    Item::Sep,
    Item::Cmd(1016, "Find\tCtrl+F"),
    Item::Cmd(1017, "Replace\tCtrl+H"),
    Item::Cmd(1046, "Go to line…\tCtrl+G"),
    Item::Cmd(1047, "Time and date\tF5"),
];

const VIEW: [Item<'static>; 9] = [
    Item::Cmd(1013, "Toggle preview\tCtrl+Shift+M"),
    Item::Cmd(1045, "Choose theme…\tCtrl+T"),
    Item::Cmd(1026, "Toggle line numbers"),
    Item::Cmd(1027, "Toggle word wrap"),
    Item::Cmd(1019, "Focus mode\tCtrl+Shift+F"),
    Item::Cmd(1020, "Command palette\tCtrl+K"),
    Item::Cmd(1014, "Next tab\tCtrl+Tab"),
    Item::Sep,
    Item::Cmd(1015, "About Notepad"),
];

const INSERT: [Item<'static>; 18] = [
    Item::Cmd(1030, "Link\tCtrl+L"),
    Item::Cmd(1031, "Image"),
    Item::Cmd(1032, "Table"),
    Item::Cmd(1033, "Horizontal rule"),
    Item::Sep,
    Item::Cmd(1034, "Bulleted list"),
    Item::Cmd(1035, "Numbered list"),
    Item::Cmd(1036, "Checklist\tCtrl+Shift+L"),
    Item::Cmd(1037, "Quote"),
    Item::Cmd(1044, "Strikethrough\tCtrl+Shift+X"),
    Item::Sep,
    Item::Cmd(1038, "Heading 1"),
    Item::Cmd(1039, "Heading 2"),
    Item::Cmd(1040, "Heading 3"),
    Item::Sep,
    Item::Cmd(1041, "Code block"),
    Item::Cmd(1042, "Callout: Note"),
    Item::Cmd(1043, "Callout: Tip"),
];

fn menu(hwnd: HWND, k: u8) -> Next {
    let Some((x, y)) = with(hwnd, |a| a.menu_anchor(k)) else { return Next::None };
    let items: &[Item] = match k {
        0 => &FILE,
        1 => &EDIT,
        2 => &VIEW,
        _ => &INSERT,
    };
    set_modal(hwnd, true);
    let id = unsafe { win::popup(hwnd, x, y, items) };
    set_modal(hwnd, false);
    if id == 0 {
        Next::None
    } else {
        Next::Cmd(id)
    }
}

fn open_path(hwnd: HWND, p: &Path) {
    if let Some(Err(e)) = with(hwnd, |a| a.open_file(p)) {
        ask(hwnd, &e, 0x30);
    }
}

/// Simpan tab `i`. Untitled memakai dialog Save As. Mengembalikan true bila tersimpan.
fn save_tab(hwnd: HWND, i: usize) -> bool {
    let file = with(hwnd, |a| a.doc_at(i).map(|d| d.file().is_some())).flatten();
    match file {
        Some(true) => match with(hwnd, |a| a.save_file(i)) {
            Some(Err(e)) => {
                ask(hwnd, &e, 0x30);
                false
            }
            _ => true,
        },
        Some(false) => save_as_dialog(hwnd, i),
        None => true,
    }
}

fn save_as_dialog(hwnd: HWND, i: usize) -> bool {
    let Some(title) = with(hwnd, |a| a.doc_at(i).map(|d| d.title())).flatten() else { return false };
    set_modal(hwnd, true);
    let p = unsafe { store::pick_save(hwnd, &title) };
    set_modal(hwnd, false);
    let Some(p) = p else { return false };
    match with(hwnd, |a| a.save_as(i, p)) {
        Some(Err(e)) => {
            ask(hwnd, &e, 0x30);
            false
        }
        _ => true,
    }
}

/// Ekspor HTML bersih dari dokumen aktif: dialog simpan, lalu tulis berkas.
fn export_html(hwnd: HWND) {
    let Some((title, text)) = with(hwnd, |a| a.doc().map(|d| (d.title(), d.buf.text()))).flatten() else { return };
    set_modal(hwnd, true);
    let p = unsafe { store::pick_export_html(hwnd, &format!("{title}.html")) };
    set_modal(hwnd, false);
    let Some(mut p) = p else { return };
    if p.extension().is_none() {
        p.set_extension("html");
    }
    let doc = aether_text::html::document(&title, &aether_text::md::parse(&text));
    if let Err(e) = std::fs::write(&p, doc) {
        ask(hwnd, &format!("Could not export the note:\n\n{e}"), 0x30);
    }
}

/// Tutup tab dengan prompt Simpan / Jangan / Batal bila ada perubahan.
fn close_tab(hwnd: HWND, i: usize) {
    let Some(peek) = with(hwnd, |a| a.peek(i)) else { return };
    match peek {
        Peek::Gone => return,
        Peek::Doc { ask: true, title, untitled } => {
            let text = if untitled {
                "Save this note to a file before closing?\n\nIf you choose No, the note is deleted.".to_string()
            } else {
                format!("Save changes to {title}?")
            };
            match ask(hwnd, &text, 0x23) {
                6 => {
                    if !save_tab(hwnd, i) {
                        return;
                    }
                }
                7 => {}
                _ => return,
            }
        }
        _ => {}
    }
    with(hwnd, |a| a.remove_tab(i));
}

/// Tutup jendela: semua catatan disimpan dulu, seperti Notepad.
fn close_window(hwnd: HWND) {
    if let Some(Err(e)) = with(hwnd, |a| a.persist_all()) {
        let r = ask(hwnd, &format!("Some notes could not be saved:\n\n{e}\n\nClose anyway?"), 0x34);
        if r != 6 {
            return;
        }
    }
    crate::app_frame::save_window(windows::Win32::Foundation::HWND(hwnd as *mut _), super::WINDOW_KEY, None);
    unsafe { DestroyWindow(hwnd) };
}

/// WM_CLOSE.
pub fn on_close(hwnd: HWND) {
    close_window(hwnd);
}
