//! Tests of File Explorer's plain logic, in memory (no registry, files or processes).

use aether_rs::fm_logic::*;

/// Fails when the expression is false, with its text and line.
macro_rules! check {
    ($e:expr) => {
        if !($e) {
            panic!("FAIL: {} (line {})", stringify!($e), line!());
        }
    };
}

/// A UTF-16 buffer to a String up to its first NUL.
fn units_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

#[test]
fn test_tabs() {
    let mut t = W12Tabs::default();
    check!(w12_tabs_add(&mut t, false) == 0 && w12_tabs_add(&mut t, false) == 1 && w12_tabs_add(&mut t, false) == 2 && t.active == 2);
    t.active = 0;
    check!(w12_tabs_add(&mut t, true) == 3 && t.id[1] == 3 && t.active == 1); // inserted right after the active tab
    check!(w12_tabs_close(&mut t, 1) == 1 && t.n == 3 && t.id[1] == 1); // the active one -> its right neighbour
    t.active = 2;
    check!(w12_tabs_close(&mut t, 2) == 1 && t.n == 2); // the active one is the rightmost -> left
    w12_tabs_cycle(&mut t, 1);
    check!(t.active == 0);
    w12_tabs_cycle(&mut t, -1);
    check!(t.active == 1);
    w12_tabs_move(&mut t, 1, 0);
    check!(t.id[0] == 1 && t.active == 0);
    let mut full = W12Tabs::default();
    for _ in 0..12 {
        w12_tabs_add(&mut full, false);
    }
    check!(w12_tabs_add(&mut full, false) == -1);
    let mut one = W12Tabs::default();
    w12_tabs_add(&mut one, false);
    check!(w12_tabs_close(&mut one, 0) == -1 && one.n == 0);
}

#[test]
fn test_accel() {
    let mut n = -1;
    check!(w12_fm_accel(W12FK_LEFT, false, false, true, false, Some(&mut n)) == W12FA_BACK);
    check!(w12_fm_accel(W12FK_BACK, false, false, false, true, Some(&mut n)) == W12FA_NONE
        && w12_fm_accel(W12FK_BACK, false, false, false, false, Some(&mut n)) == W12FA_BACK);
    check!(w12_fm_accel(b'N' as u32, true, true, false, false, Some(&mut n)) == W12FA_NEW_FOLDER
        && w12_fm_accel(b'N' as u32, true, false, false, false, Some(&mut n)) == W12FA_NEW_WINDOW);
    check!(w12_fm_accel(b'3' as u32, true, false, false, false, Some(&mut n)) == W12FA_TAB_N && n == 2);
    check!(w12_fm_accel(b'9' as u32, true, false, false, false, Some(&mut n)) == W12FA_TAB_N && n == -1);
    check!(w12_fm_accel(b'C' as u32, true, false, false, false, Some(&mut n)) == W12FA_NONE); // copy = DefView's own
}

#[test]
fn test_address_and_args() {
    let mut o = [0u16; 260];
    check!(w12_fm_normalize_address(Some("  \"C:/Users/u/\"  "), &mut o) != 0 && units_to_string(&o) == "C:\\Users\\u");
    check!(w12_fm_normalize_address(Some("C:\\"), &mut o) != 0 && units_to_string(&o) == "C:\\");
    check!(w12_fm_normalize_address(Some("shell:Downloads"), &mut o) != 0 && units_to_string(&o) == "shell:Downloads");
    check!(w12_fm_normalize_address(Some("   "), &mut o) == 0);
    let mut sel = false;
    check!(w12_fm_parse_args(Some("\"C:\\x\\aetherfiles.exe\" /select,\"C:\\a b\\c.txt\""), &mut o, Some(&mut sel)) != 0
        && sel && units_to_string(&o) == "C:\\a b\\c.txt");
    check!(w12_fm_parse_args(Some("aetherfiles.exe D:\\Data"), &mut o, Some(&mut sel)) != 0
        && !sel && units_to_string(&o) == "D:\\Data");
    check!(w12_fm_parse_args(Some("aetherfiles.exe"), &mut o, Some(&mut sel)) == 0 && o[0] == 0);
}

#[test]
fn test_history() {
    let mut h = W12Hist { n: 0, cur: -1 };
    check!(w12_hist_push(&mut h, 3) == 0 && h.n == 1 && h.cur == 0);
    check!(w12_hist_push(&mut h, 3) == 0 && h.n == 2 && h.cur == 1);
    check!(w12_hist_push(&mut h, 3) == 0 && h.n == 3 && h.cur == 2);
    check!(w12_hist_push(&mut h, 3) == 1 && h.n == 3 && h.cur == 2); // full: the oldest entry is dropped
    check!(w12_hist_can_back(&h) && !w12_hist_can_forward(&h));
    check!(w12_hist_back(&mut h) == 1 && w12_hist_can_forward(&h) && w12_hist_forward(&mut h) == 2);
    check!(w12_hist_forward(&mut h) == -1);
    w12_hist_back(&mut h); // cur = 1
    check!(w12_hist_push(&mut h, 3) == 0 && h.n == 3 && h.cur == 2); // the forward entries are dropped, then the new one is added
    let mut e = W12Hist::default();
    check!(!w12_hist_can_back(&e) && !w12_hist_can_forward(&e) && w12_hist_back(&mut e) == -1);
}

#[test]
fn test_tab_geometry() {
    check!(w12_fm_tab_width(1, 1000, 80, 200) == 200); // maximum
    check!(w12_fm_tab_width(4, 600, 80, 200) == 150); // divided evenly
    check!(w12_fm_tab_width(12, 600, 80, 200) == 80); // the minimum (may exceed the bar)
    check!(w12_fm_tab_slot_at(0, 3, 100, 36) == 0 && w12_fm_tab_slot_at(99, 3, 100, 36) == 0);
    check!(w12_fm_tab_slot_at(100, 3, 100, 36) == 1);
    check!(w12_fm_tab_slot_at(300, 3, 100, 36) == 3 && w12_fm_tab_slot_at(335, 3, 100, 36) == 3); // the + button
    check!(w12_fm_tab_slot_at(336, 3, 100, 36) == -1 && w12_fm_tab_slot_at(-1, 3, 100, 36) == -1);
    check!(w12_fm_tab_close_hit(180, 100, 100, 16, 8)); // the x box: [176, 192)
    check!(!w12_fm_tab_close_hit(175, 100, 100, 16, 8) && !w12_fm_tab_close_hit(192, 100, 100, 16, 8));
}

#[test]
fn test_commands() {
    check!(w12_fm_cmd_needs_selection(W12FC_CUT) && w12_fm_cmd_needs_selection(W12FC_COPY));
    check!(w12_fm_cmd_needs_selection(W12FC_RENAME) && w12_fm_cmd_needs_selection(W12FC_DELETE));
    check!(!w12_fm_cmd_needs_selection(W12FC_PASTE) && !w12_fm_cmd_needs_selection(W12FC_NEWFOLDER));
    check!(!w12_fm_cmd_enabled(W12FC_CUT, false) && w12_fm_cmd_enabled(W12FC_CUT, true));
    check!(w12_fm_cmd_enabled(W12FC_PASTE, false) && w12_fm_cmd_enabled(W12FC_SORT, false) && w12_fm_cmd_enabled(W12FC_VIEW, false));
}

#[test]
fn test_theme_and_palette() {
    check!(!w12_fm_theme_is_dark(Some("light"), false) && !w12_fm_theme_is_dark(Some("LIGHT"), false));
    check!(w12_fm_theme_is_dark(Some("dark"), true) && w12_fm_theme_is_dark(None, true)); // dark by default
    check!(w12_fm_theme_is_dark(Some("purple"), false)); // any other value = dark
    check!(w12_fm_theme_is_dark(Some("system"), false) && !w12_fm_theme_is_dark(Some("system"), true));
    let d = w12_fm_palette_for(true);
    let l = w12_fm_palette_for(false);
    check!(d.bg == 0x202020 && d.panel == 0x2B2B2B && d.text == 0xFFFFFF);
    check!(l.bg == 0xF3F3F3 && l.panel == 0xFFFFFF && l.text == 0x1A1A1A);
    check!(d.hover != d.bg && d.press != d.hover && d.dim != d.text);
    check!(l.hover != l.bg && l.press != l.hover && l.dim != l.text);
}

#[test]
fn test_sort() {
    let mut s = W12FmSort { col: 0, desc: false };
    s = w12_fm_sort_next(s, 0);
    check!(s.col == 0 && s.desc); // a second click: reverse
    s = w12_fm_sort_next(s, 0);
    check!(s.col == 0 && !s.desc);
    s = w12_fm_sort_next(s, 2);
    check!(s.col == 2 && !s.desc); // another column: ascending
}

#[test]
fn test_search_scope() {
    check!(w12_fm_under_folder("C:\\Users\\u\\Documents\\a.txt", Some("C:\\Users\\u\\Documents")));
    check!(w12_fm_under_folder("C:\\Users\\u\\Documents\\x\\y.txt", Some("C:\\Users\\u\\Documents"))); // below it
    check!(w12_fm_under_folder("c:\\USERS\\u\\documents\\a.txt", Some("C:\\Users\\u\\Documents"))); // case ignored
    check!(!w12_fm_under_folder("C:\\Users\\u\\Documents2\\a.txt", Some("C:\\Users\\u\\Documents"))); // boundary '\'
    check!(!w12_fm_under_folder("C:\\Users\\u\\Documents", Some("C:\\Users\\u\\Documents"))); // the folder itself
    check!(!w12_fm_under_folder("C:\\Windows\\a.txt", Some("C:\\Users\\u\\Documents")));
    check!(w12_fm_under_folder("C:\\Windows\\a.txt", Some("C:\\"))); // root
    check!(!w12_fm_under_folder("D:\\a.txt", Some("C:\\")));
    check!(w12_fm_under_folder("C:\\Users\\u\\Documents\\a.txt", Some("C:\\Users\\u\\Documents\\"))); // a folder that ends in '\'
    check!(!w12_fm_under_folder("C:\\Users\\u\\Documents", Some("C:\\Users\\u\\Documents\\")));
    check!(w12_fm_under_folder("C:\\a\\b.txt", Some(""))); // no filter
    check!(!w12_fm_under_folder("", Some("C:\\")));
}

#[test]
fn test_explorer_args() {
    let mut o = [0u16; 260];
    check!(w12_fm_explorer_args(Some("C:\\a b"), false, &mut o) && units_to_string(&o) == "\"C:\\a b\"");
    check!(w12_fm_explorer_args(Some("C:\\a b\\c.txt"), true, &mut o) && units_to_string(&o) == "/select,\"C:\\a b\\c.txt\"");
    check!(w12_fm_explorer_args(Some(""), false, &mut o) && o[0] == 0); // without a path: plain explorer
    check!(w12_fm_explorer_args(None, false, &mut o) && o[0] == 0);
    check!(!w12_fm_explorer_args(Some("C:\\x\"y"), false, &mut o)); // a quote in the path: refused
    check!(!w12_fm_explorer_args(Some("C:\\abc"), false, &mut o[..4])); // not enough room
}
