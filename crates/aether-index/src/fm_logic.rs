//! File Explorer's plain logic (tabs, shortcuts, addresses, arguments, history, geometry, palette, sorting, scope).
//! No Win32 and no registry. Tests: tests/fm_logic.rs.

/// Most tabs per window. usize, because it is an array length.
pub const W12FM_MAXTABS: usize = 12;

// Key codes, the same as VK_* in Windows. u32, like the vk parameter.
pub const W12FK_BACK: u32 = 0x08;
pub const W12FK_TAB: u32 = 0x09;
pub const W12FK_F3: u32 = 0x72;
pub const W12FK_F4: u32 = 0x73;
pub const W12FK_F5: u32 = 0x74;
pub const W12FK_LEFT: u32 = 0x25;
pub const W12FK_UP: u32 = 0x26;
pub const W12FK_RIGHT: u32 = 0x27;

// What the shortcuts do.
pub const W12FA_NONE: i32 = 0;
pub const W12FA_BACK: i32 = 1;
pub const W12FA_FORWARD: i32 = 2;
pub const W12FA_UP: i32 = 3;
pub const W12FA_REFRESH: i32 = 4;
pub const W12FA_FOCUS_ADDRESS: i32 = 5;
pub const W12FA_FOCUS_SEARCH: i32 = 6;
pub const W12FA_NEW_TAB: i32 = 7;
pub const W12FA_CLOSE_TAB: i32 = 8;
pub const W12FA_NEXT_TAB: i32 = 9;
pub const W12FA_PREV_TAB: i32 = 10;
pub const W12FA_NEW_WINDOW: i32 = 11;
pub const W12FA_NEW_FOLDER: i32 = 12;
pub const W12FA_TAB_N: i32 = 13;

// Buttons of the command bar. W12FC_COUNT is usize, because it is an array length in files::state.
pub const W12FC_NEWFOLDER: i32 = 0;
pub const W12FC_CUT: i32 = 1;
pub const W12FC_COPY: i32 = 2;
pub const W12FC_PASTE: i32 = 3;
pub const W12FC_RENAME: i32 = 4;
pub const W12FC_DELETE: i32 = 5;
pub const W12FC_SORT: i32 = 6;
pub const W12FC_VIEW: i32 = 7;
pub const W12FC_COUNT: usize = 8;

// The UTF-16 unit used by the text and path functions.
const U_TAB: u16 = b'\t' as u16;
const U_SPACE: u16 = b' ' as u16;
const U_QUOTE: u16 = b'"' as u16;
const U_SLASH: u16 = b'/' as u16;
const U_BACKSLASH: u16 = b'\\' as u16;
const U_COLON: u16 = b':' as u16;

// Text to UTF-16 units, up to the first NUL.
fn to_units(s: &str) -> Vec<u16> {
    s.encode_utf16().take_while(|&c| c != 0).collect()
}

// The unit at index i, or 0 out of range (like the terminator).
fn unit_at(s: &[u16], i: usize) -> u16 {
    s.get(i).copied().unwrap_or(0)
}

// Space or tab: separators that the path functions skip.
fn is_blank(c: u16) -> bool {
    c == U_SPACE || c == U_TAB
}

// Folds ASCII A-Z to a-z. Other characters stay the same.
pub fn w12_fm_fold_ascii(c: u16) -> u16 {
    if ((b'A' as u16)..=(b'Z' as u16)).contains(&c) {
        c + (b'a' - b'A') as u16
    } else {
        c
    }
}

/// The tabs of one window. Invariant: 0 <= n <= 12; active < n when n > 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct W12Tabs {
    pub n: i32,
    pub active: i32,
    pub id: [i32; W12FM_MAXTABS],
    pub next_id: i32,
}

// Id of the tab at index i, or -1 out of range.
fn tab_id_at(t: &W12Tabs, i: i32) -> i32 {
    if i < 0 {
        return -1;
    }
    t.id.get(i as usize).copied().unwrap_or(-1)
}

/// Adds a tab. after_active: right after the active tab (at the start when empty). The new tab becomes active. Gives
/// its id, or -1 when full.
pub fn w12_tabs_add(t: &mut W12Tabs, after_active: bool) -> i32 {
    if t.n >= W12FM_MAXTABS as i32 {
        return -1;
    }
    let mut pos = t.n;
    if after_active && t.n > 0 {
        pos = t.active + 1;
    }
    // Guard: a position outside 0..=n only happens when the invariant is broken, so it is refused.
    if pos < 0 || pos > t.n {
        return -1;
    }
    let mut i = t.n;
    while i > pos {
        t.id[i as usize] = t.id[(i - 1) as usize];
        i -= 1;
    }
    t.id[pos as usize] = t.next_id;
    t.n += 1;
    t.active = pos;
    let id = t.next_id;
    // Wraps, so that it doesn't panic when the numbers run out.
    t.next_id = t.next_id.wrapping_add(1);
    id
}

/// Closes a tab. An active tab that closes is replaced by its right neighbour, or the left one when there is none.
/// Gives the id of the new active tab, or -1 without tabs (the window closes).
pub fn w12_tabs_close(t: &mut W12Tabs, index: i32) -> i32 {
    if index < 0 || index >= t.n {
        return if t.n > 0 { tab_id_at(t, t.active) } else { -1 };
    }
    let mut i = index;
    while i < t.n - 1 {
        t.id[i as usize] = t.id[(i + 1) as usize];
        i += 1;
    }
    t.n -= 1;
    if t.n == 0 {
        t.active = 0;
        return -1;
    }
    if t.active > index {
        t.active -= 1;
    } else if t.active == index && index >= t.n {
        t.active = t.n - 1;
    }
    tab_id_at(t, t.active)
}

/// Ctrl+Tab (dir = 1) and Ctrl+Shift+Tab (dir = -1). Wraps around at the ends.
pub fn w12_tabs_cycle(t: &mut W12Tabs, dir: i32) {
    if t.n <= 0 {
        return;
    }
    // rem_euclid is ((a % n) + n) % n for n > 0.
    t.active = (t.active + dir).rem_euclid(t.n);
}

/// Drags a tab from `from` to `to`. The active tab stays the same tab; its index moves along.
pub fn w12_tabs_move(t: &mut W12Tabs, from: i32, to: i32) {
    if t.n <= 0 || from < 0 || from >= t.n || to < 0 || to >= t.n || from == to {
        return;
    }
    let active_id = tab_id_at(t, t.active);
    let moved = tab_id_at(t, from);
    let (f, g) = (from as usize, to as usize);
    if from < to {
        for i in f..g {
            t.id[i] = t.id[i + 1];
        }
    } else {
        for i in ((g + 1)..=f).rev() {
            t.id[i] = t.id[i - 1];
        }
    }
    t.id[g] = moved;
    for i in 0..t.n {
        if t.id[i as usize] == active_id {
            t.active = i;
            break;
        }
    }
}

/// Maps keys to File Explorer commands. Modifiers have to match exactly. Backspace only goes back when focus is not
/// in an edit box. tab_n: 0..8 for Ctrl+1..8, -1 for Ctrl+9 (last tab). Everything else: W12FA_NONE (passed on to
/// DefView).
pub fn w12_fm_accel(vk: u32, ctrl: bool, shift: bool, alt: bool, focus_in_edit: bool, tab_n: Option<&mut i32>) -> i32 {
    let none = !ctrl && !shift && !alt;
    let only_alt = alt && !ctrl && !shift;
    let only_ctrl = ctrl && !shift && !alt;
    let ctrl_shift = ctrl && shift && !alt;
    if only_alt {
        if vk == W12FK_LEFT {
            return W12FA_BACK;
        }
        if vk == W12FK_RIGHT {
            return W12FA_FORWARD;
        }
        if vk == W12FK_UP {
            return W12FA_UP;
        }
        if vk == 'D' as u32 {
            return W12FA_FOCUS_ADDRESS;
        }
        return W12FA_NONE;
    }
    if none {
        if vk == W12FK_BACK {
            // Explorer (Windows 7+): Backspace = previous folder (Back), not Up. Text boxes keep Backspace.
            return if focus_in_edit { W12FA_NONE } else { W12FA_BACK };
        }
        if vk == W12FK_F5 {
            return W12FA_REFRESH;
        }
        if vk == W12FK_F4 {
            return W12FA_FOCUS_ADDRESS;
        }
        if vk == W12FK_F3 {
            return W12FA_FOCUS_SEARCH;
        }
        return W12FA_NONE;
    }
    if ctrl_shift {
        if vk == W12FK_TAB {
            return W12FA_PREV_TAB;
        }
        if vk == 'N' as u32 {
            return W12FA_NEW_FOLDER;
        }
        return W12FA_NONE;
    }
    if only_ctrl {
        if vk == 'L' as u32 {
            return W12FA_FOCUS_ADDRESS;
        }
        if vk == 'F' as u32 || vk == 'E' as u32 {
            return W12FA_FOCUS_SEARCH;
        }
        if vk == 'T' as u32 {
            return W12FA_NEW_TAB;
        }
        if vk == 'W' as u32 || vk == W12FK_F4 {
            return W12FA_CLOSE_TAB;
        }
        if vk == W12FK_TAB {
            return W12FA_NEXT_TAB;
        }
        if vk == 'N' as u32 {
            return W12FA_NEW_WINDOW;
        }
        if (('1' as u32)..=('9' as u32)).contains(&vk) {
            if let Some(n) = tab_n {
                *n = if vk == '9' as u32 { -1 } else { (vk - '1' as u32) as i32 };
            }
            return W12FA_TAB_N;
        }
    }
    W12FA_NONE
}

/// Cleans up an address into `out` (its length is the capacity, NUL included): trims spaces and outer quotes, turns
/// '/' into '\', and drops a final '\' except for a drive root "C:\". Gives the length; 0 when empty or too long.
pub fn w12_fm_normalize_address(input: Option<&str>, out: &mut [u16]) -> i32 {
    if out.is_empty() {
        return 0;
    }
    out[0] = 0;
    let src = match input {
        Some(s) => to_units(s),
        None => return 0,
    };
    // Skip leading spaces/tabs, then drop trailing ones.
    let mut start = 0usize;
    while start < src.len() && is_blank(src[start]) {
        start += 1;
    }
    let body = &src[start..];
    let mut len = body.len();
    while len > 0 && is_blank(body[len - 1]) {
        len -= 1;
    }
    if len >= out.len() {
        return 0;
    }
    out[..len].copy_from_slice(&body[..len]);
    out[len] = 0;
    // Drop outer quotes when they are a pair.
    if len >= 2 && out[0] == U_QUOTE && out[len - 1] == U_QUOTE {
        for i in 0..len - 2 {
            out[i] = out[i + 1];
        }
        len -= 2;
    }
    // Drop spaces/tabs left just inside the quotes.
    let mut s = 0usize;
    while s < len && is_blank(out[s]) {
        s += 1;
    }
    while len > s && is_blank(out[len - 1]) {
        len -= 1;
    }
    for i in 0..len - s {
        out[i] = out[i + s];
    }
    len -= s;
    // '/' becomes '\'.
    for c in out[..len].iter_mut() {
        if *c == U_SLASH {
            *c = U_BACKSLASH;
        }
    }
    // Drop a final '\', except for a root "X:\" (length 3 with ':' at index 1).
    if len > 1 && out[len - 1] == U_BACKSLASH && !(len == 3 && out[1] == U_COLON) {
        len -= 1;
    }
    out[len] = 0;
    len as i32
}

/// Prefix "/select,", ASCII case ignored. A shorter p doesn't match.
pub fn w12_fm_select_prefix(p: &[u16]) -> bool {
    const K_SEL: &[u8; 8] = b"/select,";
    for (i, &k) in K_SEL.iter().enumerate() {
        if w12_fm_fold_ascii(unit_at(p, i)) != k as u16 {
            return false;
        }
    }
    true
}

/// Command line "<exe> [/select,]<path>". The exe name may be quoted. The path is quoted or the rest of the line.
/// Gives the path's length; 0 without a path or when it doesn't fit. select: true when "/select," is there.
pub fn w12_fm_parse_args(cmd_line: Option<&str>, path: &mut [u16], mut select: Option<&mut bool>) -> i32 {
    if let Some(s) = select.as_deref_mut() {
        *s = false;
    }
    if path.is_empty() {
        return 0;
    }
    path[0] = 0;
    let cmd = match cmd_line {
        Some(s) => to_units(s),
        None => return 0,
    };
    // Skip the exe name: up to and including the closing quote, or up to a space/tab.
    let mut p = 0usize;
    if unit_at(&cmd, p) == U_QUOTE {
        p += 1;
        while unit_at(&cmd, p) != 0 && unit_at(&cmd, p) != U_QUOTE {
            p += 1;
        }
        if unit_at(&cmd, p) == U_QUOTE {
            p += 1;
        }
    } else {
        while unit_at(&cmd, p) != 0 && !is_blank(unit_at(&cmd, p)) {
            p += 1;
        }
    }
    while is_blank(unit_at(&cmd, p)) {
        p += 1;
    }
    // "/select,": note it, then skip the prefix and the spaces after it.
    if w12_fm_select_prefix(cmd.get(p..).unwrap_or(&[])) {
        if let Some(s) = select.as_deref_mut() {
            *s = true;
        }
        p += 8;
        while is_blank(unit_at(&cmd, p)) {
            p += 1;
        }
    }
    // Copy the path. Quoted: as it is, up to the closing quote. Unquoted: to the end, then drop trailing spaces/tabs.
    let cap = path.len();
    let mut n = 0usize;
    if unit_at(&cmd, p) == U_QUOTE {
        p += 1;
        while unit_at(&cmd, p) != 0 && unit_at(&cmd, p) != U_QUOTE {
            if n >= cap - 1 {
                path[0] = 0;
                return 0;
            }
            path[n] = unit_at(&cmd, p);
            n += 1;
            p += 1;
        }
    } else {
        while unit_at(&cmd, p) != 0 {
            if n >= cap - 1 {
                path[0] = 0;
                return 0;
            }
            path[n] = unit_at(&cmd, p);
            n += 1;
            p += 1;
        }
        while n > 0 && is_blank(path[n - 1]) {
            n -= 1;
        }
    }
    path[n] = 0;
    n as i32
}

/// A tab's history (back/forward). Entries 0..n-1; cur = the current entry, -1 when empty. The caller keeps the
/// entries themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct W12Hist {
    pub n: i32,
    pub cur: i32,
}

impl Default for W12Hist {
    /// Empty: n = 0, cur = -1.
    fn default() -> Self {
        W12Hist { n: 0, cur: -1 }
    }
}

/// A new entry goes after cur; entries ahead of it are dropped. When full (n == cap) the oldest one is dropped and
/// the result is 1, so that the caller moves its data one slot to the left. The new entry is at h.cur.
pub fn w12_hist_push(h: &mut W12Hist, cap: i32) -> i32 {
    let mut n = h.cur + 1;
    let mut dropped = 0;
    if n >= cap {
        dropped = 1;
        n -= 1;
    }
    h.cur = n;
    h.n = n + 1;
    dropped
}

/// Can go back when cur > 0.
pub fn w12_hist_can_back(h: &W12Hist) -> bool {
    h.cur > 0
}

/// Can go forward when there are entries after cur.
pub fn w12_hist_can_forward(h: &W12Hist) -> bool {
    h.cur + 1 < h.n
}

/// Goes back one entry. Gives the new index, or -1 when it can't move.
pub fn w12_hist_back(h: &mut W12Hist) -> i32 {
    if w12_hist_can_back(h) {
        h.cur -= 1;
        h.cur
    } else {
        -1
    }
}

/// Goes forward one entry. Gives the new index, or -1 when it can't move.
pub fn w12_hist_forward(h: &mut W12Hist) -> i32 {
    if w12_hist_can_forward(h) {
        h.cur += 1;
        h.cur
    } else {
        -1
    }
}

/// Width of one tab (any unit): the bar is divided evenly, then clamped to [min_w, max_w].
pub fn w12_fm_tab_width(n: i32, avail: i32, min_w: i32, max_w: i32) -> i32 {
    let mut w = if n > 0 { avail / n } else { max_w };
    if w < min_w {
        w = min_w;
    }
    if w > max_w {
        w = max_w;
    }
    w
}

/// The slot at x: 0..n-1 = tab, n = the "+" button (right after the last tab), -1 = nothing.
pub fn w12_fm_tab_slot_at(x: i32, n: i32, tab_w: i32, plus_w: i32) -> i32 {
    if x < 0 || tab_w <= 0 {
        return -1;
    }
    let span = n.saturating_mul(tab_w);
    if x < span {
        return x / tab_w;
    }
    if x < span.saturating_add(plus_w) {
        return n;
    }
    -1
}

/// The close box (x) at the tab's right edge: [right - pad - size, right - pad).
pub fn w12_fm_tab_close_hit(x: i32, tab_left: i32, tab_w: i32, size: i32, pad: i32) -> bool {
    let right = tab_left + tab_w - pad;
    x >= right - size && x < right
}

/// Commands that need a selection (gray without one): Cut, Copy, Rename, Delete.
pub fn w12_fm_cmd_needs_selection(cmd: i32) -> bool {
    cmd == W12FC_CUT || cmd == W12FC_COPY || cmd == W12FC_RENAME || cmd == W12FC_DELETE
}

/// A command is available with a selection, or when it doesn't need one.
pub fn w12_fm_cmd_enabled(cmd: i32, has_selection: bool) -> bool {
    has_selection || !w12_fm_cmd_needs_selection(cmd)
}

/// Compares text without ASCII case. Equal when both end at the same place.
pub fn w12_fm_word_eq(a: &str, b: &str) -> bool {
    let ua = to_units(a);
    let ub = to_units(b);
    let mut i = 0usize;
    loop {
        let x = w12_fm_fold_ascii(unit_at(&ua, i));
        let y = w12_fm_fold_ascii(unit_at(&ub, i));
        if x != y {
            return false;
        }
        if x == 0 {
            return true;
        }
        i += 1;
    }
}

/// Theme from settings.ini: "light" = light; "system" = follow Windows (system_light); anything else (dark, default,
/// empty) = dark.
pub fn w12_fm_theme_is_dark(value: Option<&str>, system_light: bool) -> bool {
    match value {
        None => true,
        Some(v) => {
            if w12_fm_word_eq(v, "light") {
                false
            } else if w12_fm_word_eq(v, "system") {
                !system_light
            } else {
                true
            }
        }
    }
}

/// The frame's palette (0xRRGGBB).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct W12FmPalette {
    pub bg: u32,
    pub panel: u32,
    pub text: u32,
    pub hover: u32,
    pub press: u32,
    pub dim: u32,
}

/// Dark (#202020 / #2B2B2B / #FFFFFF) or light (#F3F3F3 / #FFFFFF / #1A1A1A) palette.
pub fn w12_fm_palette_for(dark: bool) -> W12FmPalette {
    if dark {
        W12FmPalette { bg: 0x202020, panel: 0x2B2B2B, text: 0xFFFFFF, hover: 0x3A3A3A, press: 0x454545, dim: 0x7A7A7A }
    } else {
        W12FmPalette { bg: 0xF3F3F3, panel: 0xFFFFFF, text: 0x1A1A1A, hover: 0xE5E5E5, press: 0xD6D6D6, dim: 0x9A9A9A }
    }
}

/// Column sorting: clicking the active column reverses it; another column starts ascending.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct W12FmSort {
    pub col: i32,
    pub desc: bool,
}

/// The next sort state after a click on column `clicked`.
pub fn w12_fm_sort_next(cur: W12FmSort, clicked: i32) -> W12FmSort {
    let mut s = W12FmSort { col: clicked, desc: false };
    if clicked == cur.col {
        s.desc = !cur.desc;
    }
    s
}

/// Is the path INSIDE the folder (below it; the folder itself doesn't count)? ASCII case ignored, boundary at '\'. No
/// folder or an empty one = no filter. A folder that ends in '\' (e.g. "C:\") is a direct parent.
pub fn w12_fm_under_folder(path: &str, folder: Option<&str>) -> bool {
    let f = match folder {
        Some(s) => to_units(s),
        None => return true,
    };
    if f.is_empty() {
        return true;
    }
    let p = to_units(path);
    let flen = f.len();
    if p.len() <= flen {
        return false;
    }
    for i in 0..flen {
        if w12_fm_fold_ascii(p[i]) != w12_fm_fold_ascii(f[i]) {
            return false;
        }
    }
    let ends_sep = f[flen - 1] == U_BACKSLASH;
    ends_sep || p[flen] == U_BACKSLASH
}

/// Arguments for explorer.exe: "<path>" or /select,"<path>". An empty path = no arguments. A path with a quote is
/// refused (false), and so is one that doesn't fit into `out` with its NUL.
pub fn w12_fm_explorer_args(path: Option<&str>, select: bool, out: &mut [u16]) -> bool {
    if out.is_empty() {
        return false;
    }
    out[0] = 0;
    let units = match path {
        Some(s) => to_units(s),
        None => return true,
    };
    if units.is_empty() {
        return true;
    }
    if units.contains(&U_QUOTE) {
        return false;
    }
    let mut buf: Vec<u16> = Vec::with_capacity(units.len() + 10);
    if select {
        buf.extend_from_slice(&to_units("/select,\""));
    } else {
        buf.push(U_QUOTE);
    }
    buf.extend_from_slice(&units);
    buf.push(U_QUOTE);
    // It fits when buf plus the NUL is no longer than out.
    if buf.len() + 1 > out.len() {
        return false;
    }
    out[..buf.len()].copy_from_slice(&buf);
    out[buf.len()] = 0;
    true
}

fn is_edit_space(u: u16) -> bool {
    u == b' ' as u16 || u == b'\t' as u16
}

fn is_edit_word(u: u16) -> bool {
    if u < 128 {
        (u as u8).is_ascii_alphanumeric()
    } else {
        char::from_u32(u as u32).map(|c| c.is_alphanumeric()).unwrap_or(true)
    }
}

/// Previous Windows Explorer path/word boundary left of `pos` (UTF-16 unit index).
/// Handles `Ctrl+Backspace` and `Ctrl+Left` across path segments (`\`, `/`, `:`, `-`, `.`, `_`, spaces).
pub fn w12_edit_prev_word(units: &[u16], pos: usize) -> usize {
    let mut i = pos.min(units.len());
    while i > 0 && is_edit_space(units[i - 1]) {
        i -= 1;
    }
    if i == 0 {
        return 0;
    }
    if !is_edit_word(units[i - 1]) {
        while i > 0 && !is_edit_word(units[i - 1]) && !is_edit_space(units[i - 1]) {
            i -= 1;
        }
        if i > 0 && is_edit_word(units[i - 1]) {
            while i > 0 && is_edit_word(units[i - 1]) {
                i -= 1;
            }
        }
    } else {
        while i > 0 && is_edit_word(units[i - 1]) {
            i -= 1;
        }
    }
    i
}

/// Next Windows Explorer path/word boundary right of `pos` (UTF-16 unit index).
/// Handles `Ctrl+Delete` and `Ctrl+Right` across path segments (`\`, `/`, `:`, `-`, `.`, `_`, spaces).
pub fn w12_edit_next_word(units: &[u16], pos: usize) -> usize {
    let n = units.len();
    let mut i = pos.min(n);
    if i >= n {
        return n;
    }
    if is_edit_word(units[i]) {
        while i < n && is_edit_word(units[i]) {
            i += 1;
        }
        while i < n && !is_edit_word(units[i]) {
            i += 1;
        }
    } else {
        while i < n && !is_edit_word(units[i]) {
            i += 1;
        }
    }
    i
}
