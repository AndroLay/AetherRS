//! Everything that opens a dialog or menu. It runs without borrowing `App`, because dialogs pump messages themselves;
//! `with` borrows `App` briefly for each step.

use std::cell::Cell;
use std::path::Path;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GetWindowLongPtrW, SendMessageW, SetForegroundWindow, SetWindowTextW,
    GWLP_USERDATA, WM_SYSCOMMAND,
};

use crate::notepad::app::{message, App, Next};
use crate::notepad::config;
use crate::notepad::store;
use crate::notepad::tabs::Peek;
use crate::notepad::win::{self, wide, Item};

thread_local! {
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

/// Borrows the window's `App`. A nested call (a message sent while `App` is borrowed) gives None, so there are never
/// two `&mut` borrows at once.
pub fn with<T>(hwnd: HWND, f: impl FnOnce(&mut App) -> T) -> Option<T> {
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut App;
    if p.is_null() || BUSY.with(|b| b.replace(true)) {
        return None;
    }
    // SAFETY: the window's own App; the guard above keeps a second reference from being made.
    let out = f(unsafe { &mut *p });
    BUSY.with(|b| b.set(false));
    Some(out)
}

/// Runs the follow-up actions until none are left, then updates the window title.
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
            Next::DetachTab { idx, grab_x, grab_y, sx, sy } => {
                detach_tab(hwnd, idx, grab_x, grab_y, sx, sy);
                Next::None
            }
            Next::AttachTab { idx, target, grab_x, grab_y, sx, sy } => {
                attach_tab(hwnd, idx, target, grab_x, grab_y, sx, sy);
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
                unsafe { SendMessageW(hwnd, WM_SYSCOMMAND, Some(WPARAM(sc as usize)), Some(LPARAM(0))) };
                Next::None
            }
        };
    }
    sync(hwnd);
}

/// Sets the window title when it changed.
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
        let w = wide(&t);
        let _ = unsafe { SetWindowTextW(hwnd, PCWSTR(w.as_ptr())) };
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

/// Message box that blocks input to the main window.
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
        1060 => print_note(hwnd, false),
        1061 => print_note(hwnd, true),
        1062 => contents(hwnd),
        1099 => aether_shell_core::guide::show(hwnd, "notepad"),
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

const FILE: [Item<'static>; 12] = [
    Item::Cmd(1001, "New tab\tCtrl+N"),
    Item::Cmd(1002, "Open…\tCtrl+O"),
    Item::Cmd(1003, "Save\tCtrl+S"),
    Item::Cmd(1004, "Save as…\tCtrl+Shift+S"),
    Item::Sep,
    Item::Cmd(1060, "Print…\tCtrl+Shift+P"),
    Item::Cmd(1061, "Save as PDF…"),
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

const VIEW: [Item<'static>; 12] = [
    Item::Cmd(1013, "Toggle preview\tCtrl+Shift+M"),
    Item::Cmd(1062, "Table of contents…"),
    Item::Cmd(1045, "Choose theme…\tCtrl+T"),
    Item::Cmd(1029, "Toggle reading width (Centered / Full)"),
    Item::Cmd(1026, "Toggle line numbers"),
    Item::Cmd(1027, "Toggle word wrap"),
    Item::Cmd(1019, "Focus mode\tCtrl+Shift+F"),
    Item::Cmd(1020, "Command palette\tCtrl+K"),
    Item::Cmd(1014, "Next tab\tCtrl+Tab"),
    Item::Sep,
    Item::Cmd(1099, "Help\tF1"),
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

/// Before saving: has somebody else changed the file? True = write ours.
fn may_replace(hwnd: HWND, i: usize) -> bool {
    let Some(title) = with(hwnd, |a| a.doc_at_mut(i).and_then(|d| d.changed_on_disk().then(|| d.title()))).flatten() else { return true };
    let text = format!(
        "{title} was changed by another program or on another PC since you opened it.\n\nYes: save your version over it.\nNo: load the other version. Undo brings yours back.\nCancel: look at both first."
    );
    match ask(hwnd, &text, 0x33) {
        6 => true,
        7 => {
            if let Some(Err(e)) = with(hwnd, |a| a.doc_at_mut(i).map(|d| d.load_again())).flatten() {
                ask(hwnd, &format!("The file could not be read:\n{e}"), 0x30);
            }
            with(hwnd, |a| {
                a.pcache = None;
                a.relayout();
                a.inval();
            });
            false
        }
        _ => {
            with(hwnd, |a| {
                a.activate(i);
                if a.diff.is_none() {
                    a.toggle_diff();
                }
            });
            false
        }
    }
}

/// Saves tab `i`. An Untitled opens Save As. True when it was saved.
fn save_tab(hwnd: HWND, i: usize) -> bool {
    let file = with(hwnd, |a| a.doc_at(i).map(|d| d.file().is_some())).flatten();
    match file {
        Some(true) if !may_replace(hwnd, i) => false,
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
    let Some(title) = with(hwnd, |a| a.doc_at(i).map(|d| d.file_name())).flatten() else { return false };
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

/// Prints the note, or saves it as a PDF.
fn print_note(hwnd: HWND, pdf: bool) {
    let got = with(hwnd, |a| {
        let (face, code, pt) = (a.cfg.ui_font.clone(), a.cfg.font.clone(), a.cfg.font_size);
        let th = a.th.clone();
        a.doc().map(|d| (d.title(), d.buf.text(), d.is_markdown(), d.file().and_then(|f| f.parent()).map(|p| p.to_path_buf()), face, code, pt, th))
    });
    let Some((title, text, markdown, dir, face, code, pt, th)) = got.flatten() else { return };
    let job = super::print::Job { title: title.clone(), text, markdown, dir: dir.as_deref(), face, code, pt };
    set_modal(hwnd, true);
    let r = if pdf {
        let stem = Path::new(&title).file_stem().map_or(title.clone(), |s| s.to_string_lossy().into_owned());
        // SAFETY: our own window.
        unsafe { store::pick_pdf(hwnd, &format!("{stem}.pdf")) }.map(|p| super::print::save_pdf(&p, &job, &th))
    } else {
        super::print::ask_and_print(hwnd, &job, &th)
    };
    set_modal(hwnd, false);
    if let Some(Err(e)) = r {
        ask(hwnd, &e, 0x30);
    }
}

/// The headings of the note as a menu; a click goes there.
fn contents(hwnd: HWND) {
    const FIRST: u32 = 5000;
    const MOST: usize = 60;
    let Some(all) = with(hwnd, |a| a.doc().filter(|d| d.is_markdown()).map(|d| aether_text::md::contents(&d.buf.text()))).flatten() else { return };
    if all.is_empty() {
        ask(hwnd, "This note has no headings yet. A line that begins with # is one.", 0x40);
        return;
    }
    let low = all.iter().map(|h| h.1).min().unwrap_or(1);
    let names: Vec<String> = all.iter().take(MOST).map(|(_, l, t)| format!("{}{}", "      ".repeat(usize::from(l - low)), t.chars().take(70).collect::<String>().replace('&', "&&"))).collect();
    let items: Vec<Item> = names.iter().enumerate().map(|(i, n)| Item::Cmd(FIRST + i as u32, n)).collect();
    set_modal(hwnd, true);
    // SAFETY: our own window.
    let id = {
        let _own = crate::lang::raw(); // the user's own words
        unsafe { win::popup(hwnd, 60, 60, &items) }
    };
    set_modal(hwnd, false);
    let Some(n) = id.checked_sub(FIRST).map(|i| i as usize) else { return };
    if let Some((line, ..)) = all.get(n) {
        with(hwnd, |a| {
            a.goto_line(line + 1);
            // The preview alone doesn't follow the cursor.
            if let Some(y) = a.pcache.as_ref().and_then(|c| c.layout.heads.get(n)).copied() {
                if let Some(d) = a.doc_mut() {
                    d.pscroll = y;
                }
            }
        });
    }
}

/// Exports the active document as clean HTML: save dialog, then the file.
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
    if let Err(e) = aether_core::save::write(&p, doc.as_bytes()) {
        ask(hwnd, &format!("Could not export the note:\n\n{e}"), 0x30);
    }
}

/// Closes a tab; asks Save / Don't save / Cancel when there are changes.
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

/// Closes the window: every note is stored first, like Notepad does.
fn close_window(hwnd: HWND) {
    if let Some(Err(e)) = with(hwnd, |a| a.persist_all()) {
        let r = ask(hwnd, &format!("Some notes could not be saved:\n\n{e}\n\nClose anyway?"), 0x34);
        if r != 6 {
            return;
        }
    }
    crate::app_frame::save_window(hwnd, super::WINDOW_KEY, None);
    let _ = unsafe { DestroyWindow(hwnd) };
}

/// Detaches tab `idx` from `hwnd` into a brand-new Notepad window in the same process.
fn detach_tab(hwnd: HWND, idx: usize, grab_x: i32, grab_y: i32, sx: i32, sy: i32) {
    let taken = with(hwnd, |a| {
        if a.tabs.len() <= 1 || idx >= a.tabs.len() {
            return None;
        }
        a.drag = crate::notepad::app::Drag::None;
        a.tab_drag = None;
        let tab = a.tabs.remove(idx);
        if idx < a.tab_slide.len() {
            a.tab_slide.remove(idx);
        }
        if a.active >= a.tabs.len() {
            a.active = a.tabs.len().saturating_sub(1);
        }
        a.pcache = None;
        a.relayout();
        a.inval();
        Some((tab, a.cfg.clone(), a.dir.clone()))
    })
    .flatten();
    if let Some((tab, cfg, dir)) = taken {
        let _ = super::spawn_window_with_tab(tab, cfg, dir, grab_x, grab_y, sx, sy);
        sync(hwnd);
    }
}

/// Live Phase 3: moves tab `idx` from `src` directly into `target` Notepad window's tab bar in memory,
/// opens a smooth animated gap for neighbors, transfers `SetCapture` to `target`, continues Phase 1 Reorder,
/// and closes the temporary 1-tab source window while LMB is still held.
fn attach_tab(src: HWND, idx: usize, target: HWND, grab_x: i32, grab_y: i32, sx: i32, sy: i32) {
    if src == target || target.0.is_null() {
        return;
    }
    let taken = with(src, |a| {
        if idx >= a.tabs.len() {
            return None;
        }
        a.drag = crate::notepad::app::Drag::None;
        a.tab_drag = None;
        let tab = a.tabs.remove(idx);
        let empty = a.tabs.is_empty();
        if !empty {
            if a.active >= a.tabs.len() {
                a.active = a.tabs.len().saturating_sub(1);
            }
            a.pcache = None;
            a.relayout();
            a.inval();
        }
        Some((tab, empty))
    })
    .flatten();
    let Some((tab, src_empty)) = taken else { return };
    let (ins_idx, client_x) = super::tab_insert_index_at(target, sx, sy);
    let inserted = with(target, |a| {
        let at = ins_idx.min(a.tabs.len());
        let tw = a.tab_strip_w.max(64);
        a.tabs.insert(at, tab);
        a.tab_slide.resize(a.tabs.len(), 0.0);
        // Animate existing tabs to the right sliding smoothly open to make room.
        for s in a.tab_slide.iter_mut().skip(at + 1) {
            *s -= tw as f32;
        }
        a.active = at;
        a.drag = crate::notepad::app::Drag::Tab;
        a.tab_drag = Some(crate::notepad::app::TabDrag {
            phase: crate::notepad::app::TabDragPhase::Reorder,
            grab_x: grab_x.clamp(0, tw),
            grab_y,
            win_grab_x: client_x,
            cursor_x: client_x,
            start_x: client_x,
            start_y: grab_y,
            moved: true,
            guard_until: std::time::Instant::now() + std::time::Duration::from_millis(90),
        });
        a.start_tab_anim();
        a.pcache = None;
        a.relayout();
        a.inval();
        true
    })
    .unwrap_or(false);
    if inserted {
        let _ = unsafe { SetForegroundWindow(target) };
        let _ = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(target) };
        sync(target);
        if src_empty {
            let _ = unsafe { DestroyWindow(src) };
        } else {
            sync(src);
        }
    }
}

/// WM_CLOSE.
pub fn on_close(hwnd: HWND) {
    close_window(hwnd);
}
