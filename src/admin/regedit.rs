//! The Registry Editor: a tree of keys at the left, their values at the right, menus and keys as in Windows' own one.
//! Every change goes through [`super::registry`], so it can be taken back.

use super::data::RegRoot;
use super::page_registry::typed_as;
use crate::form::{ask, colors, font, text_of, Row};
use super::registry::{self as rg, Found, History, Raw, Step, Want};
use crate::app_frame::{apply_frame, want_dark};
use crate::wide::{pcw, to_wide_z};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CAPTION_COLOR};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::*;

const ROOTS: [RegRoot; 5] = [RegRoot::Hkcr, RegRoot::Hkcu, RegRoot::Hklm, RegRoot::Hku, RegRoot::Hkcc];
const OURS: &str = "Software\\AetherRS";
/// More finds than anybody reads.
const MOST: usize = 5000;
const WM_FOUND: u32 = WM_APP + 1;
const TICK: usize = 1;
const MENUS: [&str; 4] = ["File", "Edit", "View", "Favorites"];

// What the menus can do.
const IMPORT: usize = 1;
const EXPORT: usize = 2;
const LOAD: usize = 3;
const UNLOAD: usize = 4;
const CHANGES: usize = 5;
const SAVED: usize = 6;
const ADMIN: usize = 7;
const WINDOWS: usize = 8;
const EXIT: usize = 9;
const MODIFY: usize = 20;
const MODIFY_BYTES: usize = 21;
const NEW_KEY: usize = 22;
/// The kind of the value is added.
const NEW: usize = 30;
const DELETE: usize = 50;
const RENAME: usize = 51;
const COPY: usize = 52;
const FIND: usize = 53;
const NEXT: usize = 54;
const UNDO: usize = 55;
const REDO: usize = 56;
const COPY_DATA: usize = 57;
const ADDRESS: usize = 60;
const REFRESH: usize = 61;
const EXPAND: usize = 62;
const TWIN: usize = 63;
const FAVORITE: usize = 70;
const FAVORITES: usize = 1000;

#[derive(Clone, Copy)]
struct Win {
    h: HWND,
    tree: HWND,
    list: HWND,
    addr: HWND,
    scale: f32,
    dark: bool,
    font: HFONT,
    fields: HBRUSH,
    images: HIMAGELIST,
}

struct Value {
    name: String,
    /// Nothing = the default value, which was never set.
    raw: Option<Raw>,
}

#[derive(Default)]
struct Data {
    at: Option<(RegRoot, String)>,
    values: Vec<Value>,
    sort: (i32, bool),
    /// The list shows what was found and not a key.
    found: Option<Vec<Found>>,
    want: Option<Want>,
    history: History,
    favorites: Vec<String>,
    said: String,
    looking: bool,
    all: bool,
    fresh: Arc<Mutex<Vec<Found>>>,
    place: Arc<Mutex<String>>,
}

thread_local! {
    static W: Cell<Option<Win>> = const { Cell::new(None) };
    static D: RefCell<Data> = RefCell::default();
    static TURN: Arc<AtomicU64> = Arc::default();
    /// How wide the tree is, and whether its edge is being moved.
    static SPLIT: Cell<f32> = const { Cell::new(320.0) };
    static DRAG: Cell<bool> = const { Cell::new(false) };
    static BAR: Cell<bool> = const { Cell::new(true) };
    static HOT: Cell<Option<usize>> = const { Cell::new(None) };
    /// The open menu, the one to open next, and whether the pointer is on an entry with more behind it.
    static OPEN: Cell<Option<usize>> = const { Cell::new(None) };
    static THEN: Cell<Option<usize>> = const { Cell::new(None) };
    static DEEP: Cell<(bool, bool)> = const { Cell::new((false, false)) };
    /// The tree or the list, whichever had the keyboard last.
    static LAST: Cell<isize> = const { Cell::new(0) };
    /// The tree is changed by the program; nobody chose a key.
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

fn tr(s: &str) -> String {
    crate::lang::tr(s).into_owned()
}

fn send(h: HWND, m: u32, w: usize, l: isize) -> isize {
    // SAFETY: our own windows; what `l` points to lives for the call.
    unsafe { SendMessageW(h, m, Some(WPARAM(w)), Some(LPARAM(l))) }.0
}

fn say(s: impl Into<String>) {
    D.with(|d| d.borrow_mut().said = s.into());
    status();
}

/// Paint the lowest line again.
fn status() {
    let Some(w) = W.get() else { return };
    // SAFETY: our own window.
    unsafe {
        let mut r = RECT::default();
        let _ = GetClientRect(w.h, &mut r);
        r.top = r.bottom - (28.0 * w.scale) as i32;
        let _ = InvalidateRect(Some(w.h), Some(&r), false);
    }
}

fn question(h: HWND, text: &str, icon: MESSAGEBOX_STYLE) -> bool {
    let (a, b) = (to_wide_z(text), to_wide_z(&tr("Registry Editor")));
    // SAFETY: both texts end with a zero and live for the call.
    unsafe { crate::lang::MessageBoxW(Some(h), pcw(&a), pcw(&b), icon) == IDYES }
}

/// Something did not work. When it is a matter of rights, the way to them is offered.
fn failed(w: Win, e: &str) {
    if e.contains("administrator") && !crate::taskmgr::actions::is_admin() {
        if question(w.h, &format!("{}.\n\n{}", tr(e), tr("Open the Registry Editor again as administrator?")), MB_YESNO | MB_ICONWARNING) {
            as_admin(w);
        }
    } else {
        question(w.h, &tr(e), MB_OK | MB_ICONWARNING);
    }
}

// ---- What values look like ----

pub fn kind_name(k: u32) -> String {
    match k {
        0 => "REG_NONE",
        1 => "REG_SZ",
        2 => "REG_EXPAND_SZ",
        3 => "REG_BINARY",
        4 => "REG_DWORD",
        5 => "REG_DWORD_BIG_ENDIAN",
        6 => "REG_LINK",
        7 => "REG_MULTI_SZ",
        8 => "REG_RESOURCE_LIST",
        9 => "REG_FULL_RESOURCE_DESCRIPTOR",
        10 => "REG_RESOURCE_REQUIREMENTS_LIST",
        11 => "REG_QWORD",
        _ => return format!("0x{k:x}"),
    }
    .into()
}

fn plain(b: &[u8]) -> String {
    let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&u).trim_end_matches('\0').to_string()
}

fn number(raw: &Raw) -> Option<u64> {
    match (raw.0, raw.1.len()) {
        (4, 4) => Some(u32::from_le_bytes(raw.1[..4].try_into().ok()?) as u64),
        (11, 8) => Some(u64::from_le_bytes(raw.1[..8].try_into().ok()?)),
        _ => None,
    }
}

/// The contents in one line, written as Windows writes them.
pub fn in_a_line(raw: &Raw) -> String {
    if let Some(n) = number(raw) {
        return if raw.0 == 4 { format!("0x{n:08x} ({n})") } else { format!("0x{n:016x} ({n})") };
    }
    match raw.0 {
        1 | 2 => plain(&raw.1).chars().take(1000).collect(),
        7 => plain(&raw.1).replace('\0', " ").chars().take(1000).collect(),
        4 | 11 => tr("(invalid number)"),
        _ if raw.1.is_empty() => tr("(zero-length binary value)"),
        _ => raw.1.iter().take(256).map(|b| format!("{b:02x} ")).collect::<String>().trim_end().to_string(),
    }
}

fn bytes_as_text(b: &[u8]) -> String {
    b.chunks(16).map(|l| l.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\r\n")
}

/// The lines of a value that holds several texts. An empty line would end it, so there are none.
pub fn several(s: &str) -> Raw {
    let mut u: Vec<u16> = s.lines().filter(|l| !l.is_empty()).flat_map(|l| l.encode_utf16().chain([0])).collect();
    u.push(0);
    (7, u.into_iter().flat_map(u16::to_le_bytes).collect())
}

/// What was typed as a place: "HKCU\Software", or as it stands in the address bar.
pub fn place_typed(s: &str) -> Option<(RegRoot, String)> {
    let s = s.trim().trim_matches(['[', ']', '"']).trim().trim_matches('\\');
    let s = match s.split_once('\\') {
        Some((first, rest)) if rg::root_named(first.trim_end_matches(':')).is_none() => rest,
        _ => s,
    };
    let (r, k) = s.split_once('\\').unwrap_or((s, ""));
    let key: Vec<&str> = k.split('\\').filter(|p| !p.is_empty()).collect();
    Some((rg::root_named(r.trim_end_matches(':'))?, key.join("\\")))
}

// ---- The tree ----

fn item_text(t: HWND, i: HTREEITEM) -> String {
    let mut b = [0u16; 300];
    let mut it = TVITEMW { mask: TVIF_TEXT, hItem: i, pszText: PWSTR(b.as_mut_ptr()), cchTextMax: b.len() as i32, ..Default::default() };
    send(t, TVM_GETITEMW, 0, &mut it as *mut _ as isize);
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)])
}

fn near(t: HWND, how: u32, i: HTREEITEM) -> Option<HTREEITEM> {
    let r = send(t, TVM_GETNEXTITEM, how as usize, i.0);
    (r != 0).then_some(HTREEITEM(r))
}

/// `None` = "Computer".
fn path_of(t: HWND, i: HTREEITEM) -> Option<(RegRoot, String)> {
    let mut parts = vec![item_text(t, i)];
    let mut at = i;
    while let Some(p) = near(t, TVGN_PARENT, at) {
        parts.push(item_text(t, p));
        at = p;
    }
    parts.pop(); // "Computer"
    let root = rg::root_named(&parts.pop()?)?;
    parts.reverse();
    Some((root, parts.join("\\")))
}

fn insert(t: HWND, parent: HTREEITEM, after: HTREEITEM, text: &str, image: i32) -> HTREEITEM {
    let mut s = to_wide_z(text);
    let mut it = TVINSERTSTRUCTW { hParent: parent, hInsertAfter: after, ..Default::default() };
    it.Anonymous.item = TVITEMW {
        mask: TVIF_TEXT | TVIF_IMAGE | TVIF_SELECTEDIMAGE | TVIF_CHILDREN,
        pszText: PWSTR(s.as_mut_ptr()),
        iImage: image,
        iSelectedImage: if image == 0 { 1 } else { image },
        // The tree asks only for the ones that can be seen.
        cChildren: I_CHILDRENCALLBACK,
        ..Default::default()
    };
    HTREEITEM(send(t, TVM_INSERTITEMW, 0, &it as *const _ as isize))
}

fn keys_of(root: RegRoot, key: &str) -> Vec<String> {
    let mut k = rg::names(root, key).map(|n| n.0).unwrap_or_default();
    if root == RegRoot::Hkcr {
        let mut wide: Vec<(Vec<u16>, String)> = k.into_iter().map(|s| (s.encode_utf16().collect(), s)).collect();
        rg::in_order(&mut wide, |x| &x.0);
        k = wide.into_iter().map(|x| x.1).collect();
    }
    k
}

fn fill(t: HWND, i: HTREEITEM) {
    let Some((root, key)) = path_of(t, i) else { return };
    let keys = keys_of(root, &key);
    send(t, WM_SETREDRAW, 0, 0);
    let mut last = TVI_FIRST;
    for k in keys {
        last = insert(t, i, last, &k, 0);
    }
    send(t, WM_SETREDRAW, 1, 0);
}

/// The keys below an entry that is open are compared with the registry; what is still there stays as it is.
fn renew(t: HWND, i: HTREEITEM) {
    let Some(mut child) = near(t, TVGN_CHILD, i) else {
        // Perhaps there is something below it now, or nothing any more.
        let it = TVITEMW { mask: TVIF_CHILDREN, hItem: i, cChildren: I_CHILDRENCALLBACK, ..Default::default() };
        send(t, TVM_SETITEMW, 0, &it as *const _ as isize);
        return;
    };
    if let Some((root, key)) = path_of(t, i) {
        let now = keys_of(root, &key);
        let mut last = TVI_FIRST;
        let mut old = Some(child);
        for k in &now {
            // Entries before this one that are gone.
            while let Some(o) = old {
                let n = item_text(t, o);
                if n == *k || now.contains(&n) {
                    break;
                }
                old = near(t, TVGN_NEXT, o);
                send(t, TVM_DELETEITEM, 0, o.0);
            }
            match old {
                Some(o) if item_text(t, o) == *k => {
                    last = o;
                    old = near(t, TVGN_NEXT, o);
                }
                _ => last = insert(t, i, last, k, 0),
            }
        }
        while let Some(o) = old {
            old = near(t, TVGN_NEXT, o);
            send(t, TVM_DELETEITEM, 0, o.0);
        }
        match near(t, TVGN_CHILD, i) {
            Some(c) => child = c,
            None => return renew(t, i),
        }
    }
    let mut c = Some(child);
    while let Some(x) = c {
        renew(t, x);
        c = near(t, TVGN_NEXT, x);
    }
}

fn open_item(t: HWND, i: HTREEITEM) {
    send(t, TVM_EXPAND, TVE_EXPAND.0 as usize, i.0);
}

/// Opens the tree down to a key. The last entry that is there, and whether it is the one that was wanted.
fn find_item(t: HWND, root: RegRoot, key: &str) -> Option<(HTREEITEM, bool)> {
    let top = near(t, TVGN_ROOT, HTREEITEM(0))?;
    let full = rg::place(root, key);
    let mut at = top;
    for part in full.split('\\') {
        open_item(t, at);
        let want = part.to_lowercase();
        let mut c = near(t, TVGN_CHILD, at);
        while let Some(x) = c {
            if item_text(t, x).to_lowercase() == want {
                break;
            }
            c = near(t, TVGN_NEXT, x);
        }
        match c {
            Some(x) => at = x,
            None => return Some((at, false)),
        }
    }
    Some((at, true))
}

fn go(w: Win, root: RegRoot, key: &str, value: Option<&str>) -> bool {
    let Some((i, whole)) = find_item(w.tree, root, key) else { return false };
    // The same entry again would tell nobody, and the list may show something else.
    QUIET.set(true);
    send(w.tree, TVM_SELECTITEM, TVGN_CARET as usize, i.0);
    QUIET.set(false);
    send(w.tree, TVM_ENSUREVISIBLE, 0, i.0);
    chosen_key(w);
    if let (true, Some(v)) = (whole, value) {
        choose_value(w, v);
    }
    whole
}

fn current(w: Win) -> Option<HTREEITEM> {
    near(w.tree, TVGN_CARET, HTREEITEM(0))
}

// ---- The list ----

fn columns(w: Win, names: [&str; 3], wide: [f32; 3]) {
    for (i, (n, wd)) in names.iter().zip(wide).enumerate() {
        let mut t = to_wide_z(&tr(n));
        let c = LVCOLUMNW { mask: LVCF_TEXT | LVCF_WIDTH, cx: (wd * w.scale) as i32, pszText: PWSTR(t.as_mut_ptr()), ..Default::default() };
        if send(w.list, LVM_SETCOLUMNW, i, &c as *const _ as isize) == 0 {
            send(w.list, LVM_INSERTCOLUMNW, i, &c as *const _ as isize);
        }
    }
}

fn put_row(w: Win, i: usize, image: i32, text: [&str; 3]) {
    for (c, s) in text.iter().enumerate() {
        let mut t = to_wide_z(s);
        let it = LVITEMW {
            mask: if c == 0 { LVIF_TEXT | LVIF_IMAGE } else { LVIF_TEXT },
            iItem: i as i32,
            iSubItem: c as i32,
            pszText: PWSTR(t.as_mut_ptr()),
            iImage: image,
            ..Default::default()
        };
        send(w.list, if c == 0 { LVM_INSERTITEMW } else { LVM_SETITEMW }, 0, &it as *const _ as isize);
    }
}

fn shown(n: &str) -> String {
    if n.is_empty() { tr("(Default)") } else { n.to_string() }
}

/// Reads the values of the chosen key.
fn chosen_key(w: Win) {
    let at = current(w).and_then(|i| path_of(w.tree, i));
    let place = match &at {
        Some((r, k)) => format!("{}\\{}", tr("Computer"), rg::place(*r, k)),
        None => tr("Computer"),
    };
    let t = to_wide_z(&place);
    // SAFETY: our own window; the text lives for the call.
    let _ = unsafe { SetWindowTextW(w.addr, pcw(&t)) };
    let mut said = String::new();
    let mut values: Vec<Value> = Vec::new();
    if let Some((r, k)) = &at {
        match rg::names(*r, k) {
            Ok((_, names)) => {
                values = names.into_iter().filter_map(|n| rg::get(*r, k, &n).ok().flatten().map(|v| Value { name: n, raw: Some(v) })).collect();
                if !values.iter().any(|v| v.name.is_empty()) {
                    values.push(Value { name: String::new(), raw: None });
                }
            }
            Err(e) => said = tr(&e),
        }
    }
    D.with(|d| {
        let mut d = d.borrow_mut();
        let was_found = d.found.take().is_some();
        if was_found {
            d.sort = (0, false);
        }
        (d.at, d.values, d.said) = (at, values, said);
    });
    columns(w, ["Name", "Type", "Data"], widths());
    show_values(w);
}

fn widths() -> [f32; 3] {
    [230.0, 130.0, 420.0]
}

fn show_values(w: Win) {
    let rows = D.with(|d| {
        let mut d = d.borrow_mut();
        let (col, down) = d.sort;
        d.values.sort_by_cached_key(|v| {
            let first = match col {
                1 => v.raw.as_ref().map_or_else(String::new, |r| kind_name(r.0)),
                2 => v.raw.as_ref().map_or_else(String::new, in_a_line).to_lowercase(),
                _ => String::new(),
            };
            (first, v.name.to_lowercase())
        });
        if down {
            d.values.reverse();
        }
        d.values
            .iter()
            .map(|v| {
                let (k, s) = v.raw.as_ref().map_or_else(|| (1, tr("(value not set)")), |r| (r.0, in_a_line(r)));
                (if matches!(k, 1 | 2 | 6 | 7) { 3 } else { 4 }, shown(&v.name), kind_name(k), s)
            })
            .collect::<Vec<_>>()
    });
    send(w.list, WM_SETREDRAW, 0, 0);
    send(w.list, LVM_DELETEALLITEMS, 0, 0);
    for (i, r) in rows.iter().enumerate() {
        put_row(w, i, r.0, [&r.1, &r.2, &r.3]);
    }
    send(w.list, WM_SETREDRAW, 1, 0);
    arrow(w);
    status();
}

/// The arrow over the column that gives the order.
fn arrow(w: Win) {
    let head = HWND(send(w.list, LVM_GETHEADER, 0, 0) as *mut _);
    let (col, down) = D.with(|d| d.borrow().sort);
    for i in 0..3 {
        let f = if i != col { 0 } else if down { HDF_SORTDOWN.0 } else { HDF_SORTUP.0 };
        let it = HDITEMW { mask: HDI_FORMAT, fmt: HEADER_CONTROL_FORMAT_FLAGS(HDF_STRING.0 | f), ..Default::default() };
        send(head, HDM_SETITEMW, i as usize, &it as *const _ as isize);
    }
}

fn mark(w: Win, i: usize) {
    let all = LVITEMW { stateMask: LVIS_SELECTED, ..Default::default() };
    send(w.list, LVM_SETITEMSTATE, usize::MAX, &all as *const _ as isize);
    let both = LIST_VIEW_ITEM_STATE_FLAGS(LVIS_SELECTED.0 | LVIS_FOCUSED.0);
    let it = LVITEMW { state: both, stateMask: both, ..Default::default() };
    send(w.list, LVM_SETITEMSTATE, i, &it as *const _ as isize);
    send(w.list, LVM_ENSUREVISIBLE, i, 0);
}

fn choose_value(w: Win, name: &str) -> Option<usize> {
    let i = D.with(|d| d.borrow().values.iter().position(|v| v.name.eq_ignore_ascii_case(name)))?;
    mark(w, i);
    // SAFETY: our own window.
    let _ = unsafe { SetFocus(Some(w.list)) };
    Some(i)
}

/// The chosen rows of the list.
fn marked(w: Win) -> Vec<usize> {
    let mut v = Vec::new();
    let mut i = -1isize;
    loop {
        i = send(w.list, LVM_GETNEXTITEM, i as usize, LVNI_SELECTED as isize);
        if i < 0 {
            return v;
        }
        v.push(i as usize);
    }
}

fn one_value(w: Win) -> Option<(String, Option<Raw>)> {
    let i = *marked(w).first()?;
    D.with(|d| {
        let d = d.borrow();
        if d.found.is_some() {
            return None;
        }
        d.values.get(i).map(|v| (v.name.clone(), v.raw.clone()))
    })
}

// ---- Changing ----

fn at() -> Option<(RegRoot, String)> {
    D.with(|d| d.borrow().at.clone())
}

/// Does a step and shows what is there afterwards. `keys` = the tree is different, too.
fn take(w: Win, step: Result<Step, String>, keys: bool) -> bool {
    let r = step.and_then(|s| D.with(|d| d.borrow_mut().history.take(s, &rg::backup_dir())));
    after(w, r, keys)
}

fn after(w: Win, r: Result<(), String>, keys: bool) -> bool {
    if keys {
        renew_tree(w);
    }
    chosen_key(w);
    match r {
        Ok(()) => {
            say(tr("Done. Ctrl+Z takes it back."));
            true
        }
        Err(e) => {
            failed(w, &e);
            false
        }
    }
}

fn renew_tree(w: Win) {
    let place = at();
    QUIET.set(true);
    send(w.tree, WM_SETREDRAW, 0, 0);
    if let Some(top) = near(w.tree, TVGN_ROOT, HTREEITEM(0)) {
        let mut c = near(w.tree, TVGN_CHILD, top);
        while let Some(x) = c {
            renew(w.tree, x);
            c = near(w.tree, TVGN_NEXT, x);
        }
    }
    if let Some((r, k)) = place {
        if let Some((i, _)) = find_item(w.tree, r, &k) {
            send(w.tree, TVM_SELECTITEM, TVGN_CARET as usize, i.0);
        }
    }
    send(w.tree, WM_SETREDRAW, 1, 0);
    QUIET.set(false);
}

/// "New Value #1", or the next number that is free.
fn free(what: &str, taken: &dyn Fn(&str) -> bool) -> String {
    (1..).map(|i| format!("{what} #{i}")).find(|n| !taken(n)).unwrap_or_default()
}

fn new_key(w: Win) {
    let Some((root, key)) = at() else { return };
    let there: Vec<String> = keys_of(root, &key).iter().map(|k| k.to_lowercase()).collect();
    let name = free(&tr("New Key"), &|n| there.contains(&n.to_lowercase()));
    let full = rg::join(&key, &name);
    if take(w, Step::new_key(root, &full), true) && go(w, root, &full, None) {
        // SAFETY: our own window.
        let _ = unsafe { SetFocus(Some(w.tree)) };
        if let Some(i) = current(w) {
            send(w.tree, TVM_EDITLABELW, 0, i.0);
        }
    }
}

fn new_value(w: Win, kind: u32) {
    let Some((root, key)) = at() else { return };
    let name = D.with(|d| {
        let d = d.borrow();
        free(&tr("New Value"), &|n| d.values.iter().any(|v| v.name.eq_ignore_ascii_case(n)))
    });
    let empty = match kind {
        1 | 2 => vec![0, 0],
        4 => vec![0; 4],
        7 => vec![0, 0],
        11 => vec![0; 8],
        _ => Vec::new(),
    };
    if take(w, Step::value(root, &key, &name, Some((kind, empty))), false) {
        if let Some(i) = choose_value(w, &name) {
            send(w.list, LVM_EDITLABELW, i, 0);
        }
    }
}

fn modify(w: Win, bytes: bool) {
    let (Some((root, key)), Some((name, raw))) = (at(), one_value(w)) else { return };
    let raw = raw.unwrap_or((1, vec![0, 0]));
    let label = shown(&name);
    let field = Row::Field { label: "Value name:", text: &label, lines: 1, fixed: true, mono: false };
    let kind = if bytes { 3 } else { raw.0 };
    let typed = match kind {
        4 | 11 if number(&raw).is_some() => {
            let n = number(&raw).unwrap_or_default();
            let rows = [
                field,
                Row::Field { label: "Value data:", text: &format!("{n:x}"), lines: 1, fixed: false, mono: false },
                Row::Boxes { all: &[("Hexadecimal", true), ("Decimal", false)], one: true },
            ];
            let title = if kind == 4 { "Edit DWORD (32-bit) Value" } else { "Edit QWORD (64-bit) Value" };
            let Some(a) = ask(w.h, &tr(title), &rows, &["OK"]) else { return };
            let s = a.fields[1].trim().to_string();
            let hex = a.boxes[0];
            let s = if hex && !s.to_lowercase().starts_with("0x") { format!("0x{s}") } else { s };
            typed_as(kind, &s)
        }
        1 | 2 => {
            let now = plain(&raw.1);
            let lines = if now.contains('\n') { 6 } else { 1 };
            let rows = [field, Row::Field { label: "Value data:", text: &now, lines, fixed: false, mono: false }];
            let Some(a) = ask(w.h, &tr("Edit String"), &rows, &["OK"]) else { return };
            typed_as(kind, &a.fields[1])
        }
        7 => {
            let now = plain(&raw.1).replace('\0', "\r\n");
            let rows = [field, Row::Field { label: "Value data:", text: &now, lines: 12, fixed: false, mono: false }];
            let Some(a) = ask(w.h, &tr("Edit Multi-String"), &rows, &["OK"]) else { return };
            Ok(several(&a.fields[1]))
        }
        _ => {
            let rows = [field, Row::Field { label: "Value data:", text: &bytes_as_text(&raw.1), lines: 12, fixed: false, mono: true }];
            let Some(a) = ask(w.h, &tr("Edit Binary Value"), &rows, &["OK"]) else { return };
            // The bytes are new, the kind stays.
            typed_as(3, &a.fields[1]).map(|v| (raw.0, v.1))
        }
    };
    match typed {
        Ok(v) if v == raw => {}
        Ok(v) => {
            take(w, Step::value(root, &key, &name, Some(v)), false);
            choose_value(w, &name);
        }
        Err(e) => failed(w, &e),
    }
}

/// Whether the tree is meant and not the list.
fn in_tree(w: Win) -> bool {
    // SAFETY: only asks.
    let focus = unsafe { GetFocus() };
    focus == w.tree || marked(w).is_empty()
}

fn delete(w: Win) {
    let Some((root, key)) = at() else { return };
    let back = tr("Ctrl+Z brings it back as long as this window is open.");
    if in_tree(w) {
        if key.is_empty() {
            return;
        }
        let sure = format!("{}\n\n{}\n\n{back}", tr("Delete this key and everything in it?"), rg::place(root, &key));
        if question(w.h, &sure, MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) {
            let r = Step::delete_key(root, &key).and_then(|s| D.with(|d| d.borrow_mut().history.take(s, &rg::backup_dir())));
            if r.is_ok() {
                D.with(|d| d.borrow_mut().at = Some((root, key.rsplit_once('\\').map_or(String::new(), |k| k.0.to_string()))));
            }
            after(w, r, true);
        }
        return;
    }
    let names: Vec<String> = D.with(|d| {
        let d = d.borrow();
        if d.found.is_some() { Vec::new() } else { marked(w).iter().filter_map(|i| d.values.get(*i)).filter(|v| v.raw.is_some()).map(|v| v.name.clone()).collect() }
    });
    if names.is_empty() {
        return;
    }
    let sure = format!("{}\n\n{}\n\n{back}", tr("Programs may stop working when values are missing. Delete them?"), names.iter().take(8).map(|n| shown(n)).collect::<Vec<_>>().join("\n"));
    if question(w.h, &sure, MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) {
        let steps: Result<Vec<Step>, String> = names.iter().map(|n| Step::value(root, &key, n, None)).collect();
        take(w, steps.map(Step::Many), false);
    }
}

fn rename(w: Win) {
    if in_tree(w) {
        if let Some(i) = current(w) {
            send(w.tree, TVM_EDITLABELW, 0, i.0);
        }
    } else if let Some(i) = marked(w).first() {
        send(w.list, LVM_EDITLABELW, *i, 0);
    }
}

fn renamed_key(w: Win, name: &str) {
    let Some((root, key)) = at() else { return };
    let old = key.rsplit('\\').next().unwrap_or("");
    if name == old {
        return;
    }
    if name.trim().is_empty() || name.contains('\\') {
        return failed(w, "The name of a key can't be empty or contain a backslash");
    }
    let r = Step::rename_key(root, &key, name).and_then(|s| D.with(|d| d.borrow_mut().history.take(s, &rg::backup_dir())));
    if r.is_ok() {
        let to = key.rsplit_once('\\').map_or_else(|| name.to_string(), |k| rg::join(k.0, name));
        D.with(|d| d.borrow_mut().at = Some((root, to)));
    }
    after(w, r, true);
}

fn renamed_value(w: Win, i: usize, name: &str) {
    let Some((root, key)) = at() else { return };
    let (old, raw, taken) = D.with(|d| {
        let d = d.borrow();
        let v = d.values.get(i);
        let taken = d.values.iter().enumerate().any(|(n, v)| n != i && v.name.eq_ignore_ascii_case(name));
        (v.map(|v| v.name.clone()).unwrap_or_default(), v.and_then(|v| v.raw.clone()), taken)
    });
    let Some(raw) = raw else { return };
    if old == name || old.is_empty() || name.is_empty() {
        return;
    }
    if taken {
        return failed(w, "There is already a value with this name");
    }
    // Only other capitals: the old one goes first, because Windows sees the same name.
    let (gone, made) = (Step::value(root, &key, &old, None), Step::value(root, &key, name, Some(raw)));
    let both = if old.eq_ignore_ascii_case(name) {
        gone.and_then(|g| {
            made.map(|m| {
                let m = match m {
                    Step::Value { root, key, name, after, .. } => Step::Value { root, key, name, before: None, after },
                    m => m,
                };
                Step::Many(vec![g, m])
            })
        })
    } else {
        made.and_then(|m| gone.map(|g| Step::Many(vec![m, g])))
    };
    take(w, both, false);
    choose_value(w, name);
}

// ---- Searching ----

fn find(w: Win) {
    let last = D.with(|d| d.borrow().want.clone()).unwrap_or(Want { text: String::new(), keys: true, values: true, data: true, whole: false });
    let rows = [
        Row::Field { label: "Find what:", text: &last.text, lines: 1, fixed: false, mono: false },
        Row::Boxes { all: &[("Keys", last.keys), ("Values", last.values), ("Data", last.data)], one: false },
        Row::Boxes { all: &[("Match whole string only", last.whole)], one: false },
    ];
    let Some(a) = ask(w.h, &tr("Find"), &rows, &["Find Next", "Find All"]) else { return };
    let want = Want { text: a.fields[0].clone(), keys: a.boxes[0], values: a.boxes[1], data: a.boxes[2], whole: a.boxes[3] };
    if want.text.is_empty() || !(want.keys || want.values || want.data) {
        return;
    }
    D.with(|d| d.borrow_mut().want = Some(want));
    begin_search(w, a.button == 1);
}

fn begin_search(w: Win, all: bool) {
    let Some(want) = D.with(|d| d.borrow().want.clone()) else { return find(w) };
    // From behind what is chosen now.
    let from = if all {
        None
    } else {
        D.with(|d| {
            let d = d.borrow();
            match (&d.found, marked(w).last()) {
                (Some(f), Some(i)) => f.get(*i).cloned(),
                (None, i) => d.at.as_ref().map(|(root, key)| Found { root: *root, key: key.clone(), value: i.and_then(|i| d.values.get(*i)).map(|v| v.name.clone()) }),
                _ => None,
            }
        })
    };
    let now = TURN.with(Arc::clone);
    let turn = now.fetch_add(1, Ordering::SeqCst) + 1;
    let (out, place) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(String::new())));
    D.with(|d| {
        let mut d = d.borrow_mut();
        (d.looking, d.all, d.fresh, d.place) = (true, all, Arc::clone(&out), Arc::clone(&place));
        d.said.clear();
        if all {
            d.found = Some(Vec::new());
            d.sort = (-1, false);
        }
    });
    if all {
        columns(w, ["Name", "Data", "Key"], [230.0, 260.0, 480.0]);
        send(w.list, LVM_DELETEALLITEMS, 0, 0);
        arrow(w);
    }
    // SAFETY: our own window.
    unsafe { SetTimer(Some(w.h), TICK, 150, None) };
    status();
    let h = w.h.0 as isize;
    // Keys can lie deep in each other.
    let _ = std::thread::Builder::new().stack_size(16 << 20).spawn(move || {
        let n = Cell::new(0usize);
        let seen = Cell::new(0usize);
        rg::look(
            &ROOTS,
            from.as_ref(),
            &want,
            &mut |f| {
                n.set(n.get() + 1);
                out.lock().unwrap_or_else(|e| e.into_inner()).push(f);
                all && n.get() < MOST
            },
            &|key| {
                seen.set(seen.get() + 1);
                if seen.get() % 256 == 0 {
                    *place.lock().unwrap_or_else(|e| e.into_inner()) = key.chars().take(200).collect();
                }
                now.load(Ordering::SeqCst) == turn
            },
        );
        if now.load(Ordering::SeqCst) == turn {
            // SAFETY: only a message; a window that is gone does not get it.
            let _ = unsafe { PostMessageW(Some(HWND(h as *mut _)), WM_FOUND, WPARAM(0), LPARAM(0)) };
        }
    });
}

fn stop_search(w: Win) -> bool {
    let was = D.with(|d| std::mem::take(&mut d.borrow_mut().looking));
    if was {
        TURN.with(|t| t.fetch_add(1, Ordering::SeqCst));
        // SAFETY: our own timer.
        let _ = unsafe { KillTimer(Some(w.h), TICK) };
        found_more(w);
        status();
    }
    was
}

/// "Find All" fills the list while it goes on.
fn found_more(w: Win) {
    let (from, new) = D.with(|d| {
        let mut d = d.borrow_mut();
        if !d.all {
            return (0, Vec::new());
        }
        let new = std::mem::take(&mut *d.fresh.lock().unwrap_or_else(|e| e.into_inner()));
        let Some(f) = d.found.as_mut() else { return (0, Vec::new()) };
        let from = f.len();
        f.extend(new.iter().cloned());
        (from, new)
    });
    for (i, f) in new.iter().enumerate() {
        let raw = f.value.as_ref().and_then(|v| rg::get(f.root, &f.key, v).ok().flatten());
        let name = f.value.as_deref().map_or_else(|| f.key.rsplit('\\').next().unwrap_or("").to_string(), shown);
        let image = match &raw {
            _ if f.value.is_none() => 0,
            Some((1 | 2 | 6 | 7, _)) | None => 3,
            _ => 4,
        };
        put_row(w, from + i, image, [&name, &raw.as_ref().map_or_else(String::new, in_a_line), &rg::place(f.root, &f.key)]);
    }
}

fn search_ended(w: Win) {
    let all = D.with(|d| d.borrow().all);
    stop_search(w);
    if all {
        let n = D.with(|d| d.borrow().found.as_ref().map_or(0, Vec::len));
        say(if n >= MOST { tr("There are more; type more exactly what you are looking for") } else { tr("{} found").replace("{}", &n.to_string()) });
        return;
    }
    let hit = D.with(|d| d.borrow().fresh.lock().unwrap_or_else(|e| e.into_inner()).pop());
    match hit {
        Some(f) => {
            go(w, f.root, &f.key, f.value.as_deref());
            if f.value.is_none() {
                // SAFETY: our own window.
                let _ = unsafe { SetFocus(Some(w.tree)) };
            }
            say(tr("F3 finds the next one."));
        }
        None => {
            question(w.h, &tr("Finished searching through the registry."), MB_OK | MB_ICONINFORMATION);
        }
    }
}

// ---- Files, favorites, rights ----

fn favorites_file() -> PathBuf {
    crate::log::exe_dir().join("registry-favorites.txt")
}

fn favorite(w: Win) {
    let Some((root, key)) = at().filter(|a| !a.1.is_empty()) else { return };
    let line = format!("{}\\{key}", root.label());
    let ok = D.with(|d| {
        let mut d = d.borrow_mut();
        match d.favorites.iter().position(|f| f.eq_ignore_ascii_case(&line)) {
            Some(i) => drop(d.favorites.remove(i)),
            None => d.favorites.push(line),
        }
        std::fs::write(favorites_file(), d.favorites.iter().map(|f| format!("{f}\n")).collect::<String>()).is_ok()
    });
    if !ok {
        failed(w, "The favorites could not be saved");
    }
}

fn import(w: Win) {
    let Some(p) = super::open_dialog(w.h) else { return };
    let plan = std::fs::read(&p).map_err(|_| "The file could not be read".to_string()).and_then(|b| rg::text_of(&b)).and_then(|t| rg::read_file(&t)).and_then(|l| rg::plan(&l));
    match plan {
        Ok(s) => {
            let lines = rg::tell(&s);
            let mut list = lines.iter().take(12).cloned().collect::<Vec<_>>().join("\n");
            if lines.len() > 12 {
                list += &format!("\n\u{2026} +{}", lines.len() - 12);
            }
            let text = format!("{}\n\n{list}", tr("Changing or deleting values can stop programs from working. Only go on when you trust this file."));
            if question(w.h, &text, MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) {
                take(w, Ok(s), true);
            }
        }
        Err(e) => failed(w, &e),
    }
}

fn export(w: Win) {
    let Some((root, key)) = at() else { return };
    match rg::export(root, &key) {
        Ok(t) => {
            let name = key.rsplit('\\').next().filter(|n| !n.is_empty()).unwrap_or(root.label()).replace(['/', ':', '*', '?', '"', '<', '>', '|'], " ");
            if let Some(p) = super::save_dialog(w.h, &format!("{name}.reg")) {
                if std::fs::write(&p, t).is_ok() {
                    say(tr("Saved"));
                } else {
                    failed(w, "The file could not be written");
                }
            }
        }
        Err(e) => failed(w, &e),
    }
}

/// The two rights Windows wants for registry files of other users or systems.
fn hive_rights() -> bool {
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_SUCCESS, HANDLE};
    use windows::Win32::Security::{AdjustTokenPrivileges, LookupPrivilegeValueW, SE_BACKUP_NAME, SE_PRIVILEGE_ENABLED, SE_RESTORE_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    // SAFETY: our own token; it is closed once.
    unsafe {
        let mut t = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut t).is_err() {
            return false;
        }
        let ok = [SE_BACKUP_NAME, SE_RESTORE_NAME].into_iter().all(|n| {
            let mut p = TOKEN_PRIVILEGES { PrivilegeCount: 1, ..Default::default() };
            p.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
            LookupPrivilegeValueW(None, n, &mut p.Privileges[0].Luid).is_ok() && AdjustTokenPrivileges(t, false, Some(&p), 0, None, None).is_ok() && GetLastError() == ERROR_SUCCESS
        });
        let _ = CloseHandle(t);
        ok
    }
}

/// A registry file is shown as a key below HKEY_LOCAL_MACHINE or HKEY_USERS, or goes away from there again.
fn hive(w: Win, load: bool) {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{RegLoadKeyW, RegUnLoadKeyW};
    let Some((root, key)) = at() else { return };
    if !hive_rights() {
        return failed(w, "Windows needs administrator rights for this");
    }
    let r = if load {
        let Some(file) = super::open_any(w.h) else { return };
        let rows = [Row::Field { label: "Key name:", text: "", lines: 1, fixed: false, mono: false }];
        let Some(a) = ask(w.h, &tr("Load Hive"), &rows, &["OK"]) else { return };
        let name = a.fields[0].trim().to_string();
        if name.is_empty() || name.contains('\\') {
            return failed(w, "The name of a key can't be empty or contain a backslash");
        }
        let (n, f) = (to_wide_z(&name), to_wide_z(&file.to_string_lossy()));
        // SAFETY: both texts end with a zero and live for the call.
        unsafe { RegLoadKeyW(root.hkey(), pcw(&n), pcw(&f)) }
    } else {
        if key.is_empty() || key.contains('\\') {
            return;
        }
        let n = to_wide_z(&key);
        // SAFETY: as above.
        let r = unsafe { RegUnLoadKeyW(root.hkey(), pcw(&n)) };
        if r == ERROR_SUCCESS {
            D.with(|d| d.borrow_mut().at = Some((root, String::new())));
        }
        r
    };
    renew_tree(w);
    chosen_key(w);
    if r != ERROR_SUCCESS {
        failed(w, &windows::core::Error::from(r.to_hresult()).message());
    }
}

fn start(w: Win, verb: PCWSTR, args: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let (f, a) = (to_wide_z(&exe.to_string_lossy()), to_wide_z(args));
    // SAFETY: the texts live for the call. Windows asks for permission itself.
    unsafe { ShellExecuteW(Some(w.h), verb, pcw(&f), pcw(&a), PCWSTR::null(), SW_SHOWNORMAL) }.0 as usize > 32
}

fn as_admin(w: Win) {
    remember(w);
    let place = at().map_or(String::new(), |(r, k)| rg::place(r, &k));
    if start(w, w!("runas"), &format!("--page=regedit --key=\"{place}\"")) {
        // SAFETY: our own window; the new one takes its place.
        let _ = unsafe { PostMessageW(Some(w.h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    } else {
        say(tr("Permission was not given"));
    }
}

/// The key, the edge between tree and list, and the address bar come back the next time.
fn remember(w: Win) {
    if let Some((r, k)) = at() {
        crate::reg::set_string(OURS, "RegistryKey", &rg::place(r, &k));
    }
    crate::reg::set_our_dword("RegistrySplit", SPLIT.get() as u32);
    crate::reg::set_our_dword("RegistryNoAddress", !BAR.get() as u32);
    crate::app_frame::save_window(w.h, "RegistryWindow", None);
}

// ---- Menus ----

struct Menu(HMENU);
impl Menu {
    fn new() -> Self {
        // SAFETY: destroyed with the menu it belongs to, or by whoever shows it.
        Self(unsafe { CreatePopupMenu() }.unwrap_or_default())
    }
    fn add(&self, id: usize, text: &str, keys: &str, on: bool) -> &Self {
        self.own(id, &tr(text), keys, on)
    }
    /// A text that is not translated.
    fn own(&self, id: usize, text: &str, keys: &str, on: bool) -> &Self {
        let t = to_wide_z(&if keys.is_empty() { text.to_string() } else { format!("{text}\t{keys}") });
        // SAFETY: the menu copies the text.
        let _ = unsafe { AppendMenuW(self.0, if on { MF_STRING } else { MF_STRING | MF_GRAYED }, id, pcw(&t)) };
        self
    }
    fn line(&self) -> &Self {
        // SAFETY: no text is needed.
        let _ = unsafe { AppendMenuW(self.0, MF_SEPARATOR, 0, None) };
        self
    }
    fn sub(&self, text: &str, m: Menu, on: bool) -> &Self {
        let t = to_wide_z(&tr(text));
        // SAFETY: the outer menu owns the inner one from now on.
        let _ = unsafe { AppendMenuW(self.0, if on { MF_POPUP } else { MF_POPUP | MF_GRAYED }, m.0 .0 as usize, pcw(&t)) };
        self
    }
    fn tick(&self, id: usize, on: bool) -> &Self {
        // SAFETY: an entry of our own menu.
        unsafe { CheckMenuItem(self.0, id as u32, if on { MF_CHECKED } else { MF_UNCHECKED }.0) };
        self
    }
    fn show(self, w: Win, x: i32, y: i32) -> usize {
        // SAFETY: shown over our own window and destroyed afterwards.
        unsafe {
            let id = TrackPopupMenu(self.0, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, None, w.h, None).0 as usize;
            let _ = DestroyMenu(self.0);
            id
        }
    }
}

fn new_menu() -> Menu {
    let m = Menu::new();
    m.add(NEW_KEY, "Key", "", true).line();
    for (k, t) in [(1, "String Value"), (3, "Binary Value"), (4, "DWORD (32-bit) Value"), (11, "QWORD (64-bit) Value"), (7, "Multi-String Value"), (2, "Expandable String Value")] {
        m.add(NEW + k, t, "", true);
    }
    m
}

fn menu(w: Win, which: usize) -> Menu {
    let m = Menu::new();
    let place = at();
    let key = place.as_ref().is_some_and(|p| !p.1.is_empty());
    let value = one_value(w);
    match which {
        0 => {
            let hive = place.as_ref().is_some_and(|p| matches!(p.0, RegRoot::Hklm | RegRoot::Hku));
            m.add(IMPORT, "Import...", "", true).add(EXPORT, "Export...", "", key).line();
            m.add(LOAD, "Load Hive...", "", hive && !key).add(UNLOAD, "Unload Hive...", "", hive && place.as_ref().is_some_and(|p| !p.1.is_empty() && !p.1.contains('\\'))).line();
            m.add(CHANGES, "Compare before and after...", "", true).add(SAVED, "Show the saved files", "", true).line();
            if !crate::taskmgr::actions::is_admin() {
                m.add(ADMIN, "Open as administrator", "", true);
            }
            m.add(WINDOWS, "Open the Windows version", "", true).line().add(EXIT, "Exit", "", true);
        }
        1 => {
            let (undo, redo) = D.with(|d| (d.borrow().history.can_undo(), d.borrow().history.can_redo()));
            m.add(UNDO, "Undo", "Ctrl+Z", undo).add(REDO, "Redo", "Ctrl+Y", redo).line();
            m.add(MODIFY, "Modify...", "Enter", value.is_some()).add(MODIFY_BYTES, "Modify Binary Data...", "", value.is_some()).line();
            m.sub("New", new_menu(), place.is_some()).line();
            m.add(DELETE, "Delete", "Del", value.is_some() || key).add(RENAME, "Rename", "F2", value.is_some() || key).line();
            m.add(COPY, "Copy Key Name", "", place.is_some()).add(COPY_DATA, "Copy Value Data", "Ctrl+C", value.is_some()).line();
            m.add(FIND, "Find...", "Ctrl+F", true).add(NEXT, "Find Next", "F3", true);
        }
        2 => {
            m.add(ADDRESS, "Address Bar", "", true).tick(ADDRESS, BAR.get()).line().add(REFRESH, "Refresh", "F5", true);
        }
        _ => {
            let (all, here) = D.with(|d| {
                let d = d.borrow();
                let here = d.at.as_ref().map(|(r, k)| format!("{}\\{k}", r.label()));
                (d.favorites.clone(), here.is_some_and(|h| d.favorites.iter().any(|f| f.eq_ignore_ascii_case(&h))))
            });
            m.add(FAVORITE, if here { "Remove from favorites" } else { "Add to favorites" }, "", key);
            if !all.is_empty() {
                m.line();
            }
            for (i, f) in all.iter().enumerate() {
                m.own(FAVORITES + i, &f.replace('&', "&&"), "", true);
            }
        }
    }
    m
}

/// The same place for all users and for this one.
fn twin() -> Option<(RegRoot, String)> {
    let (r, k) = at().filter(|a| !a.1.is_empty())?;
    let r = match r {
        RegRoot::Hkcu => RegRoot::Hklm,
        RegRoot::Hklm => RegRoot::Hkcu,
        _ => return None,
    };
    rg::names(r, &k).is_ok().then_some((r, k))
}

fn context_menu(w: Win, from: HWND, mut p: POINT) {
    let keyboard = p.x == -1 && p.y == -1;
    let m = Menu::new();
    if from == w.tree {
        // SAFETY: our own windows; what is pointed to lives for the calls.
        unsafe {
            if keyboard {
                let Some(i) = current(w) else { return };
                let mut r = RECT::default();
                (&mut r as *mut RECT).cast::<isize>().write_unaligned(i.0);
                send(w.tree, TVM_GETITEMRECT, 1, &mut r as *mut _ as isize);
                p = POINT { x: r.left + 8, y: r.bottom };
                let _ = ClientToScreen(w.tree, &mut p);
            } else {
                let mut c = p;
                let _ = ScreenToClient(w.tree, &mut c);
                let mut t = TVHITTESTINFO { pt: c, ..Default::default() };
                if send(w.tree, TVM_HITTEST, 0, &mut t as *mut _ as isize) == 0 {
                    return;
                }
                send(w.tree, TVM_SELECTITEM, TVGN_CARET as usize, t.hItem.0);
            }
            let _ = SetFocus(Some(w.tree));
        }
        let Some(i) = current(w) else { return };
        let place = at();
        let key = place.as_ref().is_some_and(|p| !p.1.is_empty());
        // SAFETY: only asks.
        let open = send(w.tree, TVM_GETITEMSTATE, i.0 as usize, TVIS_EXPANDED.0 as isize) as u32 & TVIS_EXPANDED.0 != 0;
        m.add(EXPAND, if open { "Collapse" } else { "Expand" }, "", place.as_ref().is_none_or(|(r, k)| rg::has_keys(*r, k)));
        m.sub("New", new_menu(), place.is_some()).add(FIND, "Find...", "Ctrl+F", true).line();
        m.add(DELETE, "Delete", "Del", key).add(RENAME, "Rename", "F2", key).line();
        m.add(EXPORT, "Export...", "", key).line().add(COPY, "Copy Key Name", "", place.is_some());
        if let Some((r, _)) = twin() {
            m.own(TWIN, &tr("Go to {}").replace("{}", &rg::place(r, "")), "", true);
        }
    } else {
        if keyboard {
            p = POINT { x: 20, y: 40 };
            // SAFETY: our own window.
            let _ = unsafe { ClientToScreen(w.list, &mut p) };
        }
        if D.with(|d| d.borrow().found.is_some()) {
            if marked(w).is_empty() {
                return;
            }
            m.add(MODIFY, "Go to this place", "Enter", true);
        } else if marked(w).is_empty() {
            m.sub("New", new_menu(), at().is_some());
        } else {
            m.add(MODIFY, "Modify...", "Enter", true).add(MODIFY_BYTES, "Modify Binary Data...", "", true).line();
            m.add(DELETE, "Delete", "Del", true).add(RENAME, "Rename", "F2", true).line().add(COPY_DATA, "Copy Value Data", "Ctrl+C", true);
        }
    }
    let id = m.show(w, p.x, p.y);
    act(w, id);
}

/// Where the names of the menus are.
fn strip(w: Win) -> [RECT; 4] {
    let s = w.scale;
    let mut x = (8.0 * s) as i32;
    // SAFETY: our own window's DC, given back at once.
    unsafe {
        let dc = GetDC(Some(w.h));
        let old = SelectObject(dc, w.font.into());
        let r = MENUS.map(|m| {
            let u: Vec<u16> = tr(m).encode_utf16().collect();
            let mut z = windows::Win32::Foundation::SIZE::default();
            let _ = GetTextExtentPoint32W(dc, &u, &mut z);
            let r = RECT { left: x, top: (3.0 * s) as i32, right: x + z.cx + (18.0 * s) as i32, bottom: (29.0 * s) as i32 };
            x = r.right + (2.0 * s) as i32;
            r
        });
        SelectObject(dc, old);
        ReleaseDC(Some(w.h), dc);
        r
    }
}

fn strip_at(w: Win, p: POINT) -> Option<usize> {
    strip(w).iter().position(|r| p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom)
}

fn paint_strip(w: Win) {
    let r = RECT { left: 0, top: 0, right: 4000, bottom: (32.0 * w.scale) as i32 };
    // SAFETY: our own window.
    unsafe {
        let _ = InvalidateRect(Some(w.h), Some(&r), false);
        let _ = UpdateWindow(w.h);
    }
}

/// While a menu is open: the pointer on another name, or the arrow keys, open the next one.
unsafe extern "system" fn menu_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == MSGF_MENU as i32 {
        if let (Some(w), Some(now)) = (W.get(), OPEN.get()) {
            let m = &*(lp.0 as *const MSG);
            let (more, inside) = DEEP.get();
            let next = match m.message {
                WM_MOUSEMOVE => {
                    let mut p = m.pt;
                    let _ = GetCursorPos(&mut p);
                    let _ = ScreenToClient(w.h, &mut p);
                    strip_at(w, p).filter(|i| *i != now)
                }
                WM_KEYDOWN if m.wParam.0 as u16 == VK_RIGHT.0 && !more => Some((now + 1) % MENUS.len()),
                WM_KEYDOWN if m.wParam.0 as u16 == VK_LEFT.0 && !inside => Some((now + MENUS.len() - 1) % MENUS.len()),
                _ => None,
            };
            if next.is_some() {
                THEN.set(next);
                let _ = EndMenu();
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(None, code, wp, lp)
}

fn open_menu(w: Win, first: usize) {
    if OPEN.get().is_some() {
        return;
    }
    // SAFETY: the hook belongs to this thread and goes away when the menus are closed.
    let hook = unsafe { SetWindowsHookExW(WH_MSGFILTER, Some(menu_hook), None, windows::Win32::System::Threading::GetCurrentThreadId()) };
    let mut next = Some(first);
    let mut id = 0;
    while let Some(i) = next {
        OPEN.set(Some(i));
        THEN.set(None);
        DEEP.set((false, false));
        paint_strip(w);
        let r = strip(w)[i];
        let mut p = POINT { x: r.left, y: r.bottom + 1 };
        // SAFETY: our own window.
        let _ = unsafe { ClientToScreen(w.h, &mut p) };
        id = menu(w, i).show(w, p.x, p.y);
        next = THEN.take();
    }
    OPEN.set(None);
    if let Ok(h) = hook {
        // SAFETY: set above.
        let _ = unsafe { UnhookWindowsHookEx(h) };
    }
    HOT.set(None);
    paint_strip(w);
    act(w, id);
}

fn act(w: Win, id: usize) {
    let copy = |s: &str| {
        // SAFETY: our own window; the text lives for the call.
        unsafe { crate::notepad::win::clip_set(w.h.0, s) };
    };
    match id {
        IMPORT => import(w),
        EXPORT => export(w),
        LOAD => hive(w, true),
        UNLOAD => hive(w, false),
        CHANGES => drop(start(w, PCWSTR::null(), "--page=regchanges")),
        SAVED => {
            let d = rg::backup_dir();
            let _ = std::fs::create_dir_all(&d);
            super::show(&d);
        }
        ADMIN => as_admin(w),
        WINDOWS => {
            if let Err(e) = super::control::open_registry() {
                failed(w, e);
            }
        }
        // SAFETY: our own window.
        EXIT => drop(unsafe { PostMessageW(Some(w.h), WM_CLOSE, WPARAM(0), LPARAM(0)) }),
        MODIFY => enter(w),
        MODIFY_BYTES => modify(w, true),
        NEW_KEY => new_key(w),
        31..=41 => new_value(w, (id - NEW) as u32),
        DELETE => delete(w),
        RENAME => rename(w),
        COPY => {
            if let Some((r, k)) = at() {
                copy(&rg::place(r, &k));
            }
        }
        COPY_DATA => {
            if let Some((_, Some(raw))) = one_value(w) {
                copy(&match raw.0 {
                    1 | 2 | 7 => plain(&raw.1).replace('\0', "\r\n"),
                    _ => in_a_line(&raw),
                });
            }
        }
        FIND => find(w),
        NEXT => begin_search(w, false),
        UNDO | REDO => {
            let r = D.with(|d| {
                let mut d = d.borrow_mut();
                if id == UNDO { d.history.undo() } else { d.history.redo() }
            });
            if after(w, r, true) {
                say(tr(if id == UNDO { "Taken back" } else { "Done again" }));
            }
        }
        ADDRESS => {
            BAR.set(!BAR.get());
            layout(w);
        }
        REFRESH => {
            renew_tree(w);
            chosen_key(w);
        }
        EXPAND => {
            if let Some(i) = current(w) {
                send(w.tree, TVM_EXPAND, TVE_TOGGLE.0 as usize, i.0);
            }
        }
        TWIN => {
            if let Some((r, k)) = twin() {
                go(w, r, &k, None);
            }
        }
        FAVORITE => favorite(w),
        FAVORITES.. => {
            let f = D.with(|d| d.borrow().favorites.get(id - FAVORITES).cloned());
            if let Some((r, k)) = f.as_deref().and_then(place_typed) {
                if !go(w, r, &k, None) {
                    failed(w, "This is not there any more");
                }
            }
        }
        _ => {}
    }
}

/// Enter or a double click in the list.
fn enter(w: Win) {
    let place = D.with(|d| d.borrow().found.as_ref().and_then(|f| f.get(*marked(w).first()?)).cloned());
    match place {
        Some(f) => {
            go(w, f.root, &f.key, f.value.as_deref());
        }
        None => modify(w, false),
    }
}

// ---- The window ----

/// The pictures of tree and list: folder, open folder, computer, text, number.
fn pictures(scale: f32) -> HIMAGELIST {
    use windows::Win32::UI::Shell::{SHGetStockIconInfo, SHGSI_ICON, SHGSI_SMALLICON, SHSTOCKICONID, SHSTOCKICONINFO, SIID_DESKTOPPC, SIID_FOLDER, SIID_FOLDEROPEN};
    let (n, high) = ((16.0 * scale).round() as i32, (24.0 * scale).round() as i32);
    let top = (high - n) / 2;
    // SAFETY: everything made here is given back, except the list, which lives as long as the window.
    unsafe {
        // A little room between the picture and the name.
        let wide = n + (4.0 * scale) as i32;
        let list = ImageList_Create(wide, high, ILC_COLOR32, 5, 0);
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: wide, biHeight: -high, biPlanes: 1, biBitCount: 32, ..Default::default() };
        for i in 0..5 {
            let dc = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            let Ok(b) = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) else { continue };
            let old = SelectObject(dc, b.into());
            if i < 3 {
                let id: SHSTOCKICONID = [SIID_FOLDER, SIID_FOLDEROPEN, SIID_DESKTOPPC][i];
                let mut s = SHSTOCKICONINFO { cbSize: std::mem::size_of::<SHSTOCKICONINFO>() as u32, ..Default::default() };
                if SHGetStockIconInfo(id, SHGSI_ICON | SHGSI_SMALLICON, &mut s).is_ok() {
                    let _ = DrawIconEx(dc, 0, top, s.hIcon, n, n, 0, None, DI_NORMAL);
                    let _ = DestroyIcon(s.hIcon);
                }
            } else {
                // White letters on black tell how much of a letter is in each point; the plate gets its round corners here.
                let f = CreateFontW(-((if i == 3 { 11.0 } else { 9.0 } * scale).round() as i32), 0, 0, 0, 700, 0, 0, 0, DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, w!("Segoe UI"));
                let old = SelectObject(dc, f.into());
                SetTextColor(dc, COLORREF(0xFFFFFF));
                SetBkMode(dc, TRANSPARENT);
                let mut t: Vec<u16> = if i == 3 { "ab" } else { "01" }.encode_utf16().collect();
                let mut r = RECT { left: 0, top: top - i32::from(i == 3), right: n, bottom: top + n };
                DrawTextW(dc, &mut t, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOCLIP);
                let _ = GdiFlush();
                SelectObject(dc, old);
                let _ = DeleteObject(f.into());
                let plate: [f32; 3] = if i == 3 { [198.0, 84.0, 74.0] } else { [58.0, 122.0, 200.0] };
                let px = std::slice::from_raw_parts_mut(bits as *mut [u8; 4], (wide * high) as usize);
                let (half, round) = (n as f32 / 2.0, 3.0 * scale);
                for y in 0..high {
                    for x in 0..n {
                        let p = &mut px[(y * wide + x) as usize];
                        let ink = p[1] as f32 / 255.0;
                        let dx = ((x as f32 + 0.5 - half).abs() - (half - round)).max(0.0);
                        let dy = ((y as f32 + 0.5 - high as f32 / 2.0).abs() - (half - round)).max(0.0);
                        let a = (round + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
                        let c = |k: usize| ((plate[k] + (255.0 - plate[k]) * ink) * a) as u8;
                        *p = [c(2), c(1), c(0), (a * 255.0) as u8];
                    }
                }
            }
            SelectObject(dc, old);
            ImageList_Add(list, b, None);
            let _ = DeleteObject(b.into());
            let _ = DeleteDC(dc);
        }
        list
    }
}

fn dress(w: Win) {
    let c = colors(w.dark);
    apply_frame(w.h, w.dark, false);
    crate::app_frame::menu_theme(w.dark);
    // SAFETY: our own windows; the texts are constants.
    unsafe {
        let _ = DwmSetWindowAttribute(w.h, DWMWA_CAPTION_COLOR, &c[0] as *const _ as _, 4);
        let theme = if w.dark { w!("DarkMode_Explorer") } else { w!("Explorer") };
        for h in [w.tree, w.list] {
            let _ = SetWindowTheme(h, theme, None);
        }
        let _ = SetWindowTheme(w.addr, if w.dark { w!("DarkMode_CFD") } else { w!("CFD") }, None);
        let head = HWND(send(w.list, LVM_GETHEADER, 0, 0) as *mut _);
        let _ = SetWindowTheme(head, if w.dark { w!("DarkMode_ItemsView") } else { w!("ItemsView") }, None);
        send(w.tree, TVM_SETBKCOLOR, 0, c[1].0 as isize);
        send(w.tree, TVM_SETTEXTCOLOR, 0, c[2].0 as isize);
        send(w.list, LVM_SETBKCOLOR, 0, c[1].0 as isize);
        send(w.list, LVM_SETTEXTBKCOLOR, 0, c[1].0 as isize);
        send(w.list, LVM_SETTEXTCOLOR, 0, c[2].0 as isize);
        for h in [w.tree, w.list, w.addr] {
            send(h, WM_SETFONT, w.font.0 as usize, 1);
        }
        send(w.tree, TVM_SETIMAGELIST, TVSIL_NORMAL as usize, w.images.0);
        send(w.list, LVM_SETIMAGELIST, LVSIL_SMALL as usize, w.images.0);
        send(w.tree, TVM_SETITEMHEIGHT, (25.0 * w.scale) as usize, 0);
        send(w.tree, TVM_SETINDENT, (18.0 * w.scale) as usize, 0);
        let _ = RedrawWindow(Some(w.h), None, None, RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN);
    }
}

/// Top of the tree, the edge of the tree, bottom.
fn lines(w: Win) -> (i32, i32, i32, i32) {
    let mut r = RECT::default();
    // SAFETY: our own window.
    let _ = unsafe { GetClientRect(w.h, &mut r) };
    let px = |v: f32| (v * w.scale).round() as i32;
    let top = if BAR.get() { px(70.0) } else { px(33.0) };
    let split = px(SPLIT.get()).clamp(px(140.0).min(r.right / 2), (r.right - px(200.0)).max(r.right / 2));
    (top, split, (r.bottom - px(28.0)).max(top), r.right)
}

fn layout(w: Win) {
    let (top, split, low, right) = lines(w);
    let px = |v: f32| (v * w.scale).round() as i32;
    // SAFETY: our own windows.
    unsafe {
        let _ = ShowWindow(w.addr, if BAR.get() { SW_SHOWNA } else { SW_HIDE });
        let _ = MoveWindow(w.addr, px(18.0), px(41.0), (right - px(36.0)).max(10), px(19.0), true);
        let _ = MoveWindow(w.tree, 0, top, split, low - top, true);
        let _ = MoveWindow(w.list, split + px(5.0), top, (right - split - px(5.0)).max(10), low - top, true);
        let _ = InvalidateRect(Some(w.h), None, false);
    }
}

fn paint(w: Win, dc: HDC) {
    let c = colors(w.dark);
    let (top, split, low, right) = lines(w);
    let px = |v: f32| (v * w.scale).round() as i32;
    let words = D.with(|d| {
        let d = d.borrow();
        if d.looking {
            format!("{}  {}", tr("Searching\u{2026} Esc stops it."), d.place.lock().unwrap_or_else(|e| e.into_inner()))
        } else if !d.said.is_empty() {
            d.said.clone()
        } else if d.at.is_some() {
            tr("Values: {}").replace("{}", &d.values.iter().filter(|v| v.raw.is_some()).count().to_string())
        } else {
            String::new()
        }
    });
    // SAFETY: drawn into a picture first; everything made here is given back.
    unsafe {
        let mut r = RECT::default();
        let _ = GetClientRect(w.h, &mut r);
        let mem = CreateCompatibleDC(Some(dc));
        let bmp = CreateCompatibleBitmap(dc, r.right.max(1), r.bottom.max(1));
        let old = SelectObject(mem, bmp.into());
        let fill = |r: RECT, c: COLORREF| {
            let b = CreateSolidBrush(c);
            FillRect(mem, &r, b);
            let _ = DeleteObject(b.into());
        };
        fill(r, c[0]);
        SelectObject(mem, w.font.into());
        SetBkMode(mem, TRANSPARENT);
        SetTextColor(mem, c[2]);
        for (i, (m, mut q)) in MENUS.iter().zip(strip(w)).enumerate() {
            if OPEN.get() == Some(i) || (OPEN.get().is_none() && HOT.get() == Some(i)) {
                let (b, p) = (CreateSolidBrush(c[4]), CreatePen(PS_SOLID, 1, c[4]));
                let (ob, op) = (SelectObject(mem, b.into()), SelectObject(mem, p.into()));
                let _ = RoundRect(mem, q.left, q.top, q.right, q.bottom, px(8.0), px(8.0));
                SelectObject(mem, ob);
                SelectObject(mem, op);
                let _ = DeleteObject(b.into());
                let _ = DeleteObject(p.into());
            }
            let mut t: Vec<u16> = tr(m).encode_utf16().collect();
            DrawTextW(mem, &mut t, &mut q, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        }
        if BAR.get() {
            let (b, p) = (CreateSolidBrush(c[1]), CreatePen(PS_SOLID, 1, c[4]));
            let (ob, op) = (SelectObject(mem, b.into()), SelectObject(mem, p.into()));
            let _ = RoundRect(mem, px(8.0), px(35.0), right - px(8.0), px(65.0), px(10.0), px(10.0));
            SelectObject(mem, ob);
            SelectObject(mem, op);
            let _ = DeleteObject(b.into());
            let _ = DeleteObject(p.into());
        }
        fill(RECT { left: 0, top: top - 1, right, bottom: top }, c[4]);
        fill(RECT { left: 0, top: low, right, bottom: low + 1 }, c[4]);
        fill(RECT { left: split + px(2.0), top, right: split + px(3.0), bottom: low }, c[4]);
        SetTextColor(mem, c[3]);
        let mut t: Vec<u16> = words.encode_utf16().collect();
        if !t.is_empty() {
            DrawTextW(mem, &mut t, &mut RECT { left: px(12.0), top: low, right: right - px(12.0), bottom: r.bottom }, DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
        }
        let _ = BitBlt(dc, 0, 0, r.right, r.bottom, Some(mem), 0, 0, SRCCOPY);
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
    }
}

/// The head of the list keeps black letters in the dark theme unless it is told otherwise.
unsafe extern "system" fn list_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
    if m == WM_NOTIFY {
        let n = &*(lp.0 as *const NMHDR);
        if n.code == NM_CUSTOMDRAW {
            let d = &*(lp.0 as *const NMCUSTOMDRAW);
            if d.dwDrawStage == CDDS_PREPAINT {
                return LRESULT(CDRF_NOTIFYITEMDRAW as isize);
            }
            if d.dwDrawStage == CDDS_ITEMPREPAINT {
                if let Some(w) = W.get() {
                    SetTextColor(d.hdc, colors(w.dark)[2]);
                }
                return LRESULT(0);
            }
        }
    }
    DefSubclassProc(h, m, wp, lp)
}

fn notify(w: Win, lp: LPARAM) -> LRESULT {
    // SAFETY: Windows passes the structure that belongs to the code.
    unsafe {
        let n = &*(lp.0 as *const NMHDR);
        if n.code == NM_SETFOCUS && (n.hwndFrom == w.tree || n.hwndFrom == w.list) {
            LAST.set(n.hwndFrom.0 as isize);
        }
        if n.hwndFrom == w.tree {
            match n.code {
                TVN_SELCHANGEDW if !QUIET.get() => chosen_key(w),
                TVN_GETDISPINFOW => {
                    let d = &mut *(lp.0 as *mut NMTVDISPINFOW);
                    if d.item.mask.contains(TVIF_CHILDREN) {
                        let more = path_of(w.tree, d.item.hItem).is_none_or(|(r, k)| rg::has_keys(r, &k));
                        d.item.cChildren = TVITEMEXW_CHILDREN(more as i32);
                    }
                }
                TVN_ITEMEXPANDINGW => {
                    let d = &*(lp.0 as *const NMTREEVIEWW);
                    if d.action.0 & TVE_EXPAND.0 != 0 && near(w.tree, TVGN_CHILD, d.itemNew.hItem).is_none() {
                        fill(w.tree, d.itemNew.hItem);
                    }
                }
                TVN_BEGINLABELEDITW => {
                    let d = &*(lp.0 as *const NMTVDISPINFOW);
                    return LRESULT(path_of(w.tree, d.item.hItem).is_none_or(|p| p.1.is_empty()) as isize);
                }
                TVN_ENDLABELEDITW => {
                    let d = &*(lp.0 as *const NMTVDISPINFOW);
                    if !d.item.pszText.is_null() {
                        rename_later(w, d.item.pszText.to_string().unwrap_or_default(), None);
                    }
                }
                _ => {}
            }
        } else if n.hwndFrom == w.list {
            match n.code {
                LVN_COLUMNCLICK => {
                    let c = (*(lp.0 as *const NMLISTVIEW)).iSubItem;
                    let key = D.with(|d| {
                        let mut d = d.borrow_mut();
                        let down = d.sort.0 == c && !d.sort.1;
                        if d.found.is_none() {
                            d.sort = (c, down);
                        }
                        d.found.is_none()
                    });
                    if key {
                        show_values(w);
                    }
                }
                NM_DBLCLK | NM_RETURN if !marked(w).is_empty() => enter(w),
                LVN_BEGINLABELEDITW => {
                    let i = (*(lp.0 as *const NMLVDISPINFOW)).item.iItem as usize;
                    let ok = D.with(|d| {
                        let d = d.borrow();
                        d.found.is_none() && d.values.get(i).is_some_and(|v| !v.name.is_empty())
                    });
                    return LRESULT(!ok as isize);
                }
                LVN_ENDLABELEDITW => {
                    let d = &*(lp.0 as *const NMLVDISPINFOW);
                    if !d.item.pszText.is_null() {
                        rename_later(w, d.item.pszText.to_string().unwrap_or_default(), Some(d.item.iItem as usize));
                    }
                }
                _ => {}
            }
        }
    }
    LRESULT(0)
}

thread_local! { static LATER: RefCell<Option<(String, Option<usize>)>> = const { RefCell::new(None) }; }
const WM_RENAME: u32 = WM_APP + 2;

/// The control is still busy with its field; the new name is used when it is done.
fn rename_later(w: Win, name: String, value: Option<usize>) {
    LATER.with(|l| *l.borrow_mut() = Some((name, value)));
    // SAFETY: our own window.
    let _ = unsafe { PostMessageW(Some(w.h), WM_RENAME, WPARAM(0), LPARAM(0)) };
}

fn point(lp: LPARAM) -> POINT {
    POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 }
}

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(w) = W.get().filter(|w| w.h == h) else { return DefWindowProcW(h, m, wp, lp) };
    if m == crate::app_frame::settings_msg() {
        let dark = want_dark();
        if dark != w.dark {
            let _ = DeleteObject(w.fields.into());
            let w = Win { dark, fields: CreateSolidBrush(colors(dark)[1]), ..w };
            W.set(Some(w));
            dress(w);
        } else {
            let _ = InvalidateRect(Some(h), None, false);
        }
        return LRESULT(0);
    }
    match m {
        WM_NOTIFY => return notify(w, lp),
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            paint(w, dc);
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_SIZE => {
            layout(w);
            return LRESULT(0);
        }
        WM_GETMINMAXINFO => {
            crate::app_frame::keep_min_size(h, lp, 560.0, 360.0);
            return LRESULT(0);
        }
        WM_CTLCOLOREDIT => {
            let dc = HDC(wp.0 as *mut _);
            let c = colors(w.dark);
            SetTextColor(dc, c[2]);
            SetBkColor(dc, c[1]);
            return LRESULT(w.fields.0 as isize);
        }
        WM_SETFOCUS => {
            // Back from a question: where it came from, so that Del does not mean the key instead of the value.
            let _ = SetFocus(Some(if LAST.get() == w.list.0 as isize { w.list } else { w.tree }));
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            let _ = ScreenToClient(h, &mut p);
            let (top, split, low, _) = lines(w);
            if HWND(wp.0 as *mut _) == h && (p.y > top && p.y < low && p.x >= split && p.x <= split + (5.0 * w.scale) as i32) {
                SetCursor(LoadCursorW(None, IDC_SIZEWE).ok());
                return LRESULT(1);
            }
        }
        WM_LBUTTONDOWN => {
            let p = point(lp);
            if let Some(i) = strip_at(w, p) {
                open_menu(w, i);
            } else {
                let (top, split, low, _) = lines(w);
                if p.y > top && p.y < low && p.x >= split && p.x <= split + (5.0 * w.scale) as i32 {
                    DRAG.set(true);
                    SetCapture(h);
                }
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let p = point(lp);
            if DRAG.get() {
                SPLIT.set((p.x as f32 / w.scale).max(100.0));
                layout(w);
                return LRESULT(0);
            }
            let hot = strip_at(w, p);
            if hot != HOT.replace(hot) {
                paint_strip(w);
                let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            if HOT.replace(None).is_some() {
                paint_strip(w);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            if DRAG.replace(false) && m == WM_LBUTTONUP {
                let _ = ReleaseCapture();
            }
            return LRESULT(0);
        }
        WM_MENUSELECT if OPEN.get().is_some() => {
            let flags = (wp.0 >> 16) as u32;
            let first = DEEP.get();
            if flags != 0xFFFF {
                // An entry of the outer menu has the names of the menus as its owner; "New" is the only one with more.
                let inner = (wp.0 & 0xFFFF) as usize;
                let popup = flags & MF_POPUP.0 != 0;
                let inside = !popup && (inner == NEW_KEY || (NEW + 1..=NEW + 11).contains(&inner));
                DEEP.set((popup, inside));
            } else {
                DEEP.set(first);
            }
            return LRESULT(0);
        }
        WM_CONTEXTMENU => {
            let from = HWND(wp.0 as *mut _);
            if from == w.tree || from == w.list {
                context_menu(w, from, point(lp));
                return LRESULT(0);
            }
        }
        WM_SYSCOMMAND if wp.0 & 0xFFF0 == SC_KEYMENU as usize && lp.0 != 32 => {
            let c = char::from_u32(lp.0 as u32).and_then(|c| c.to_lowercase().next());
            let i = match c {
                Some(c) if lp.0 != 0 => MENUS.iter().position(|m| tr(m).to_lowercase().starts_with(c)),
                _ => Some(0),
            };
            if let Some(i) = i {
                open_menu(w, i);
            }
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == TICK => {
            found_more(w);
            status();
            return LRESULT(0);
        }
        WM_FOUND => {
            if D.with(|d| d.borrow().looking) {
                search_ended(w);
            }
            return LRESULT(0);
        }
        WM_RENAME => {
            match LATER.with(|l| l.borrow_mut().take()) {
                Some((n, None)) => renamed_key(w, &n),
                Some((n, Some(i))) => renamed_value(w, i, &n),
                None => {}
            }
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let scale = (wp.0 & 0xFFFF) as f32 / 96.0;
            let r = &*(lp.0 as *const RECT);
            let new = Win { scale, font: font(scale, 12.5, false), images: pictures(scale), ..w };
            W.set(Some(new));
            dress(new);
            let _ = DeleteObject(w.font.into());
            let _ = ImageList_Destroy(Some(w.images));
            let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            return LRESULT(0);
        }
        WM_CLOSE => {
            stop_search(w);
            remember(w);
            let _ = DestroyWindow(h);
            return LRESULT(0);
        }
        WM_DESTROY => {
            W.set(None);
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

/// The keys that belong to the window and not to the control. True = done.
fn key(w: Win, m: &MSG) -> bool {
    // SAFETY: only asks.
    let (ctrl, alt, shift, focus) = unsafe { (GetKeyState(VK_CONTROL.0 as i32) < 0, GetKeyState(VK_MENU.0 as i32) < 0, GetKeyState(VK_SHIFT.0 as i32) < 0, GetFocus()) };
    let k = VIRTUAL_KEY(m.wParam.0 as u16);
    let focus_on = |h: HWND| {
        // SAFETY: our own window.
        let _ = unsafe { SetFocus(Some(h)) };
        true
    };
    let address = || {
        if !BAR.get() {
            act(w, ADDRESS);
        }
        focus_on(w.addr);
        send(w.addr, EM_SETSEL, 0, -1);
        true
    };
    if m.message == WM_SYSKEYDOWN {
        if alt && k == VK_D {
            return address();
        }
        // Alt and the first letter of a menu; F10 for the first one.
        let letter = char::from_u32(m.wParam.0 as u32).map(|c| c.to_ascii_lowercase());
        let i = if k == VK_F10 { Some(0) } else { MENUS.iter().position(|n| alt && !ctrl && tr(n).to_lowercase().chars().next() == letter) };
        i.into_iter().for_each(|i| open_menu(w, i));
        return i.is_some();
    }
    // A name is being typed in the tree or the list.
    if ![w.tree, w.list, w.addr, w.h].contains(&focus) {
        return false;
    }
    match k {
        VK_F3 => act(w, NEXT),
        VK_F5 => act(w, REFRESH),
        VK_F if ctrl => act(w, FIND),
        VK_L if ctrl => return address(),
        VK_ESCAPE if stop_search(w) => {}
        VK_TAB => {
            let all: Vec<HWND> = [Some(w.tree), Some(w.list), BAR.get().then_some(w.addr)].into_iter().flatten().collect();
            let at = all.iter().position(|h| *h == focus).unwrap_or(0);
            let to = all[(at + if shift { all.len() - 1 } else { 1 }) % all.len()];
            return focus_on(to);
        }
        _ if focus == w.addr => match k {
            VK_RETURN => {
                let s = text_of(w.addr);
                match place_typed(&s) {
                    Some((r, p)) => {
                        let whole = go(w, r, &p, None);
                        focus_on(w.tree);
                        if !whole {
                            say(tr("This key is not there; this is the nearest one."));
                        }
                    }
                    None => failed(w, "Type a place, for example HKCU\\Software"),
                }
            }
            VK_ESCAPE => {
                let place = at().map_or(tr("Computer"), |(r, k)| format!("{}\\{}", tr("Computer"), rg::place(r, &k)));
                let t = to_wide_z(&place);
                // SAFETY: our own window; the text lives for the call.
                let _ = unsafe { SetWindowTextW(w.addr, pcw(&t)) };
                focus_on(w.tree);
            }
            _ => return false,
        },
        VK_DELETE => act(w, DELETE),
        VK_F2 => act(w, RENAME),
        VK_Z if ctrl => act(w, UNDO),
        VK_Y if ctrl => act(w, REDO),
        VK_C if ctrl => act(w, if focus == w.list { COPY_DATA } else { COPY }),
        VK_A if ctrl && focus == w.list => {
            let it = LVITEMW { state: LVIS_SELECTED, stateMask: LVIS_SELECTED, ..Default::default() };
            send(w.list, LVM_SETITEMSTATE, usize::MAX, &it as *const _ as isize);
        }
        VK_RETURN if focus == w.list => enter(w),
        VK_RETURN if focus == w.tree => act(w, EXPAND),
        _ => return false,
    }
    true
}

pub fn run() -> i32 {
    // SAFETY: windows of this thread; the texts are constants or live for the call.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        let ic = INITCOMMONCONTROLSEX { dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_TREEVIEW_CLASSES | ICC_LISTVIEW_CLASSES };
        let _ = InitCommonControlsEx(&ic);
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let (big, small) = crate::app_frame::load_app_icons();
        let class = w!("AetherRSRegistry");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: inst.into(),
            hIcon: big,
            hIconSm: small,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let s = windows::Win32::UI::HiDpi::GetDpiForSystem().max(96) as f32 / 96.0;
        let title = to_wide_z(&tr("Registry Editor"));
        let Ok(h) = CreateWindowExW(WINDOW_EX_STYLE(0), class, pcw(&title), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, CW_USEDEFAULT, CW_USEDEFAULT, (1080.0 * s) as i32, (680.0 * s) as i32, None, None, Some(inst.into()), None) else {
            return 1;
        };
        let make = |class: PCWSTR, style: u32| CreateWindowExW(WINDOW_EX_STYLE(0), class, None, WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(style), 0, 0, 10, 10, Some(h), None, Some(inst.into()), None).unwrap_or_default();
        let tree = make(WC_TREEVIEWW, TVS_HASBUTTONS | TVS_SHOWSELALWAYS | TVS_EDITLABELS | TVS_LINESATROOT | TVS_FULLROWSELECT);
        let list = make(WC_LISTVIEWW, LVS_REPORT | LVS_SHOWSELALWAYS | LVS_EDITLABELS | LVS_SHAREIMAGELISTS);
        let addr = make(WC_EDITW, ES_AUTOHSCROLL as u32);
        let scale = GetDpiForWindow(h).max(96) as f32 / 96.0;
        let dark = want_dark();
        send(tree, TVM_SETEXTENDEDSTYLE, TVS_EX_DOUBLEBUFFER as usize, TVS_EX_DOUBLEBUFFER as isize);
        let ex = LVS_EX_DOUBLEBUFFER | LVS_EX_FULLROWSELECT | LVS_EX_LABELTIP;
        send(list, LVM_SETEXTENDEDLISTVIEWSTYLE, ex as usize, ex as isize);
        let _ = SetWindowSubclass(list, Some(list_proc), 1, 0);
        let w = Win { h, tree, list, addr, scale, dark, font: font(scale, 12.5, false), fields: CreateSolidBrush(colors(dark)[1]), images: pictures(scale) };
        W.set(Some(w));
        let split = crate::reg::our_dword("RegistrySplit");
        if (140..2000).contains(&split) {
            SPLIT.set(split as f32);
        }
        BAR.set(crate::reg::our_dword("RegistryNoAddress") == 0);
        D.with(|d| d.borrow_mut().favorites = std::fs::read_to_string(favorites_file()).unwrap_or_default().lines().filter(|l| place_typed(l).is_some()).map(str::to_string).collect());
        columns(w, ["Name", "Type", "Data"], widths());
        dress(w);
        layout(w);
        QUIET.set(true);
        let top = insert(tree, TVI_ROOT, TVI_LAST, &tr("Computer"), 2);
        for r in ROOTS {
            insert(tree, top, TVI_LAST, &rg::place(r, ""), 0);
        }
        open_item(tree, top);
        send(tree, TVM_SELECTITEM, TVGN_CARET as usize, top.0);
        QUIET.set(false);
        let want = std::env::args().skip(1).find_map(|a| a.strip_prefix("--key=").map(str::to_string)).or_else(|| crate::reg::get_string(OURS, "RegistryKey"));
        match want.as_deref().and_then(place_typed) {
            Some((r, k)) => drop(go(w, r, &k, None)),
            None => chosen_key(w),
        }
        crate::app_frame::follow_title(h, "Registry Editor");
        crate::guide::on(h, "registry");
        if !crate::app_frame::restore_window(h, "RegistryWindow") {
            crate::app_frame::show_first(h);
        }
        // Only now the tree has its real height.
        if let Some(i) = current(w) {
            send(tree, TVM_ENSUREVISIBLE, 0, i.0);
        }
        let _ = SetForegroundWindow(h);
        let _ = SetFocus(Some(tree));
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            if matches!(m.message, WM_KEYDOWN | WM_SYSKEYDOWN) && W.get().is_some_and(|w| key(w, &m)) {
                continue;
            }
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_understood_the_way_people_write_them() {
        let sw = Some((RegRoot::Hkcu, "Software\\X".to_string()));
        for s in ["HKCU\\Software\\X", "hkey_current_user\\Software\\X\\", "Computer\\HKEY_CURRENT_USER\\Software\\\\X", "[HKCU\\Software\\X]", "HKCU:\\Software\\X"] {
            assert_eq!(place_typed(s), sw, "{s}");
        }
        assert_eq!(place_typed("Computer\\HKCC"), Some((RegRoot::Hkcc, String::new())));
        assert_eq!(place_typed("C:\\Windows"), None);
    }

    #[test]
    fn values_read_as_in_windows() {
        assert_eq!(in_a_line(&(4, vec![0x1f, 0, 0, 0])), "0x0000001f (31)");
        assert_eq!(in_a_line(&(3, vec![1, 0xa0])), "01 a0");
        assert_eq!(in_a_line(&several("one\r\n\r\ntwo")), "one two");
        assert_eq!(several("").1, [0, 0]);
        assert_eq!(kind_name(7), "REG_MULTI_SZ");
    }
}
