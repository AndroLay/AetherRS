// ============================================================================
// Edit mode: the shelf at the bottom of the screen. One window holds the tools (undo, layouts, cancel, done), the
// sections, and every widget as a small live picture. A widget is dragged from here onto the desktop, or clicked to
// be placed by itself. Folded, only the row of tools stays.
// Hit ids: 0.. = widget, 100.. = section, 200.. = tool, 300 = search box.
// ============================================================================

use aether_widget_sdk::edit::{align, free_id, kind_of, Guide, History, Step};

const WG_SHELF_CLS: PCWSTR = w!("AetherRSWidgetShelf");
const WG_GUIDE_CLS: PCWSTR = w!("AetherRSWidgetGuide");
const SH_W: f32 = 1180.0;
const SH_TOOLS: f32 = 52.0;
const SH_CHIPS: f32 = 38.0;
const SH_ART: f32 = 104.0;
const SH_CARDS: f32 = 158.0;
const SH_PAD: f32 = 18.0;
const SH_GAP: f32 = 14.0;
const SH_SEARCH: f32 = 190.0;
/// How near a widget has to be before it lines up with another one.
const PULL: f32 = 7.0;

/// Section shown: 0 = everything, 1 = on the desktop, then one per category.
static GAL_CAT: SyncCell<Cell<usize>> = SyncCell::new(Cell::new(0));
/// Scroll position now and where it is heading (px).
static GAL_POS: SyncCell<Cell<(f32, f32)>> = SyncCell::new(Cell::new((0.0, 0.0)));
static SH_CLOCK: SyncCell<aether_core::anim::FrameClock> = SyncCell::new(aether_core::anim::FrameClock::new());
/// What the last step did, shown next to the tools.
static GAL_NOTE: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
/// Typed in the search box.
static GAL_FIND: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
static HISTORY: SyncCell<RefCell<History<Desk>>> = SyncCell::new(RefCell::new(History::new()));
/// Card under the pressed mouse button and where it was pressed; the pill once it is being dragged.
static SH_DOWN: SyncCell<Cell<(i32, POINT)>> = SyncCell::new(Cell::new((-1, POINT { x: 0, y: 0 })));
static SH_DRAG: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
/// The two guide lines: vertical, horizontal.
static GUIDES: SyncCell<Cell<[HWND; 2]>> = SyncCell::new(Cell::new([HWND(std::ptr::null_mut()); 2]));

/// Everything edit mode can change: the widgets and the taskbar.
#[derive(Clone)]
struct Desk {
    board: WidgetBoard,
    bar: Setup,
}

impl Step for Desk {
    fn same(&self, o: &Self) -> bool {
        self.board.same(&o.board) && self.bar == o.bar
    }
}

fn desk_now() -> Desk {
    Desk { board: BOARD.borrow().clone(), bar: bar_setup() }
}

const GAL_SECTIONS: [(&str, u16, Option<Cat>); 9] = [
    ("All widgets", 0xF246, None),
    ("On your desktop", 0xE73E, None),
    ("Taskbar", 0xE7C4, None),
    ("Clocks", 0xE823, Some(Cat::Clock)),
    ("Calendar", 0xE787, Some(Cat::Calendar)),
    ("System", 0xE9D9, Some(Cat::System)),
    ("Work", 0xE73A, Some(Cat::Work)),
    ("Media & controls", 0xE8D6, Some(Cat::Media)),
    ("Weather & more", 0xE753, Some(Cat::World)),
];

/// Tools from left to right: glyph (0 = none) and text.
const SH_TOOLSET: [(u16, &str); 6] = [(0xE7A7, "Undo"), (0xE7A6, "Redo"), (0xF0E2, "Layouts"), (0xE70D, "Fold"), (0, "Cancel"), (0xE73E, "Done")];
const T_UNDO: i32 = 200;
const T_REDO: i32 = 201;
const T_LAYOUTS: i32 = 202;
const T_FOLD: i32 = 203;
const T_CANCEL: i32 = 204;
const T_DONE: i32 = 205;
const H_SEARCH: i32 = 300;
/// What is edited: the two large buttons at the left.
const T_WIDGETS: i32 = 190;
const T_TASKBAR: i32 = 191;
const SH_KINDS: [(u16, &str); 2] = [(0xF246, "Widgets"), (0xE7C4, "Taskbar")];

/// `clock-2` is one more clock.
fn wg_kind(id: &str) -> &str {
    kind_of(id, |s| BUILTIN_IDS.contains(&s))
}

/// Keep the board as it is now for Undo. Call it before every change; outside edit mode it does nothing.
/// Caller must NOT hold a borrow on `BOARD`.
fn wg_remember() {
    if wg_is_edit_mode() {
        HISTORY.borrow_mut().remember(&desk_now());
    }
}

/// Put another arrangement on the desktop and the taskbar (undo, redo, cancel).
fn wg_use_board(b: Desk) {
    if bar_here() {
        bar_use(&b.bar);
    }
    if b.board.same(&BOARD.borrow()) {
        return gallery_repaint(); // only the taskbar was different
    }
    *BOARD.borrow_mut() = b.board;
    widgets_save();
    super::hooks::relayout();
    widgets_visibility();
    super::hooks::invalidate_pills(false, true);
    gallery_repaint();
}

fn wg_undo(redo: bool) {
    let b = {
        let now = desk_now();
        let mut h = HISTORY.borrow_mut();
        if redo { h.redo(&now) } else { h.undo(&now) }
    };
    if let Some(b) = b {
        *GAL_NOTE.borrow_mut() = if redo { "Done again" } else { "Undone" }.into();
        wg_use_board(b);
    }
}

struct GalCard {
    id: String,
    title: String,
    desc: String,
    on: bool,
    /// Base size of the widget (px).
    size: (f32, f32),
    /// Two columns wide.
    wide: bool,
    cat: Option<Cat>,
}

fn gallery_cards() -> Vec<GalCard> {
    let board = BOARD.borrow();
    let mut out: Vec<GalCard> = BUILTIN_WIDGETS
        .iter()
        .map(|d| {
            let (w, h) = if d.id == "calendar" { (sf(300.0), sf(78.0) + cal_rows() as f32 * sf(26.0)) } else {
                let (w, h) = d.size.base_dips();
                (sf(w as f32), sf(h as f32))
            };
            GalCard {
                id: d.id.into(),
                title: d.label.into(),
                desc: d.desc.into(),
                on: board.get(d.id).map_or(d.default_enabled, |p| p.enabled) || board.items.iter().any(|p| p.enabled && wg_kind(&p.id) == d.id),
                size: (w, h),
                wide: w > sf(200.0),
                cat: Some(d.cat),
            }
        })
        .collect();
    for sp in EXTERNAL_SPECS.borrow().iter() {
        let (w, h) = sp.size.base_dips();
        out.push(GalCard {
            id: sp.id.clone(),
            title: sp.title.clone(),
            desc: "From another app".into(),
            on: board.get(&sp.id).is_none_or(|p| p.enabled),
            size: (sf(w as f32), sf(h as f32)),
            wide: w > 200,
            cat: None,
        });
    }
    out
}


/// The widgets of a section that match the search.
fn gallery_section(all: Vec<GalCard>, sec: usize, find: &str) -> Vec<GalCard> {
    let find = find.trim().to_lowercase();
    all.into_iter()
        .filter(|c| match sec {
            0 => true,
            1 => c.on,
            _ => c.cat == GAL_SECTIONS[sec].2,
        })
        .filter(|c| {
            // In the chosen language and in English.
            find.is_empty() || [c.title.to_lowercase(), crate::lang::tr(&c.title).to_lowercase()].iter().any(|t| t.contains(&find))
        })
        .collect()
}

/// Left edge and width of every card in one row, and the width of all of them. `sizes` are the widgets' own.
fn shelf_row(sizes: &[(f32, f32)], art: f32, narrowest: f32, gap: f32) -> (Vec<(f32, f32)>, f32) {
    let mut x = 0.0;
    let mut out = Vec::with_capacity(sizes.len());
    for (w, h) in sizes {
        let cw = (w / h.max(1.0) * art).clamp(narrowest, art * 2.2);
        out.push((x, cw));
        x += cw + gap;
    }
    (out, (x - gap).max(0.0))
}

fn shelf_open_height() -> f32 {
    sf(SH_TOOLS + SH_CHIPS + SH_CARDS)
}

/// The scrolling area.
fn gallery_view(fw: f32) -> D2D_RECT_F {
    rf(sf(SH_PAD), sf(SH_TOOLS + SH_CHIPS), fw - sf(SH_PAD), sf(SH_TOOLS + SH_CHIPS + SH_CARDS))
}

fn shelf_search_rect(fw: f32) -> D2D_RECT_F {
    rf(fw - sf(SH_PAD + SH_SEARCH), sf(SH_TOOLS + 2.0), fw - sf(SH_PAD), sf(SH_TOOLS + 32.0))
}

/// Text as it will be drawn, so a longer language gets a wider button.
fn shelf_text_w(s: &str, dip: f32, weight: i32) -> f32 {
    measure_text(s, wf(dip, weight, Al::L).as_ref())
}

/// Tools, right-aligned.
fn shelf_tool_rects(fw: f32) -> [D2D_RECT_F; 6] {
    let mut out = [rf(0.0, 0.0, 0.0, 0.0); 6];
    let mut right = fw - sf(SH_PAD);
    for i in (0..6).rev() {
        // Undo, redo, and fold are clear from their picture.
        let bare = matches!(i, 0 | 1 | 3);
        let icon = if SH_TOOLSET[i].0 == 0 { 0.0 } else { sf(20.0) };
        let w = if bare { sf(36.0) } else { shelf_text_w(SH_TOOLSET[i].1, 12.5, SEMI) + icon + sf(28.0) };
        out[i] = rf(right - w, sf(10.0), right, sf(42.0));
        right -= w + sf(if i == 4 { 14.0 } else { 6.0 });
    }
    out
}

/// Widgets or taskbar, at the left of the tools.
fn shelf_kind_rects() -> [D2D_RECT_F; 2] {
    let mut x = sf(SH_PAD);
    std::array::from_fn(|i| {
        let w = if i == 1 && !bar_here() { 0.0 } else { shelf_text_w(SH_KINDS[i].1, 13.0, SEMI) + sf(46.0) };
        let r = rf(x, sf(9.0), x + w, sf(43.0));
        x += w + sf(4.0);
        r
    })
}

/// Section buttons. Those that don't fit next to the search box are left out of the row, last ones first.
fn shelf_chip_rects(fw: f32) -> Vec<D2D_RECT_F> {
    let end = shelf_search_rect(fw).left - sf(12.0);
    let mut x = sf(SH_PAD);
    let mut out = Vec::new();
    for (i, (name, ..)) in GAL_SECTIONS.into_iter().enumerate() {
        if i == SEC_BAR || GAL_CAT.get() == SEC_BAR {
            out.push(rf(x, 0.0, x, 0.0)); // the taskbar has its own large button, and no sections
            continue;
        }
        let w = shelf_text_w(name, 12.0, SEMI) + sf(24.0);
        if x + w > end {
            break;
        }
        out.push(rf(x, sf(SH_TOOLS + 3.0), x + w, sf(SH_TOOLS + 31.0)));
        x += w + sf(6.0);
    }
    out
}

fn gallery_layout(fw: f32) -> (Vec<GalCard>, Vec<D2D_RECT_F>, f32) {
    let cards = gallery_section(gallery_cards(), GAL_CAT.get(), &GAL_FIND.borrow());
    let v = gallery_view(fw);
    let sizes: Vec<(f32, f32)> = cards.iter().map(|c| c.size).collect();
    let (row, all) = shelf_row(&sizes, sf(SH_ART), sf(96.0), sf(SH_GAP));
    let top = v.top + sf(8.0);
    let x = v.left - GAL_POS.get().0;
    let rects = row.into_iter().map(|(l, w)| rf(x + l, top, x + l + w, top + sf(SH_ART))).collect();
    (cards, rects, (all - (v.right - v.left)).max(0.0))
}

/// How far the row can be scrolled.
fn shelf_max(fw: f32) -> f32 {
    if GAL_CAT.get() == SEC_BAR { bar_shelf_layout(fw).2 } else { gallery_layout(fw).2 }
}

fn shelf_folded() -> bool {
    !WG_GALLERY_OPEN.get()
}

fn gallery_hit(h: HWND, x: i32, y: i32) -> i32 {
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let fw = rc.right as f32;
    if let Some(i) = shelf_tool_rects(fw).iter().position(|r| in_rf(r, x, y)) {
        return 200 + i as i32;
    }
    if let Some(i) = shelf_kind_rects().iter().position(|r| in_rf(r, x, y)) {
        return T_WIDGETS + i as i32;
    }
    if shelf_folded() {
        return -1;
    }
    if in_rf(&shelf_search_rect(fw), x, y) {
        return H_SEARCH;
    }
    if let Some(i) = shelf_chip_rects(fw).iter().position(|r| in_rf(r, x, y)) {
        return 100 + i as i32;
    }
    if !in_rf(&gallery_view(fw), x, y) {
        return -1;
    }
    if GAL_CAT.get() == SEC_BAR {
        return bar_shelf_hit(fw, x, y);
    }
    let below = sf(40.0); // the name belongs to the card
    gallery_layout(fw).1.iter().position(|r| in_rf(&rf(r.left, r.top, r.right, r.bottom + below), x, y)).map_or(-1, |i| i as i32)
}

fn gallery_draw(rt: &ID2D1DCRenderTarget, fw: f32, fh: f32) {
    let pal = *PALETTE.borrow();
    let light = LIGHT.get();
    let hov = WG_GALLERY_HOVER.get();
    let t = |s: &str, dip: f32, wt: i32, al: Al, r: D2D_RECT_F, c: D2D1_COLOR_F| {
        text(s, wf(dip, wt, al).as_ref(), r.left, r.top, r.right, r.bottom, c, 1.0);
    };
    let bg = if light { rgba(247, 248, 251, 1.0) } else { rgba(27, 28, 34, 1.0) };
    fill_rr(0.0, 0.0, fw, fh, 0.0, bg, 1.0);
    // A thin line in the accent color ties the shelf to the frames around the widgets.
    fill_rr(0.0, 0.0, fw, sf(2.0), 0.0, pal.accent, 0.9);

    // Tools
    let tools = shelf_tool_rects(fw);
    let (can_undo, can_redo) = {
        let h = HISTORY.borrow();
        (h.can_undo(&desk_now()), h.can_redo())
    };
    let cy = sf(26.0);
    let kinds = shelf_kind_rects();
    fill_rr(kinds[0].left - sf(3.0), kinds[0].top - sf(3.0), kinds[1].right + sf(3.0), kinds[1].bottom + sf(3.0), sf(11.0), pal.chip, 1.0);
    for (i, r) in kinds.iter().enumerate().filter(|(_, r)| r.right > r.left) {
        let on = (i == 1) == (GAL_CAT.get() == SEC_BAR);
        if on || hov == T_WIDGETS + i as i32 {
            fill_rr(r.left, r.top, r.right, r.bottom, sf(8.0), if on { pal.accent } else { pal.chip_hover }, 1.0);
        }
        let ink = if on { on_accent(pal.accent) } else { pal.text };
        glyph(SH_KINDS[i].0, TF_GLYPH_SM.borrow().as_ref(), r.left + sf(18.0), cy, sf(9.0), ink, 1.0);
        t(SH_KINDS[i].1, 13.0, SEMI, Al::L, rf(r.left + sf(32.0), r.top, r.right, r.bottom), ink);
    }
    let dragging = SH_DRAG.get() >= 0;
    let note = GAL_NOTE.borrow().clone();
    // Live Desktop Edit Mode Properties Inspector (`71-23` / `Desktop.md §11`):
    // shows exact coordinates and dimensions while positioning/resizing a widget.
    let prop_inspector: String = {
        let wp = WG_PILL.get();
        if wp >= 0 {
            let pills = PILLS.borrow();
            pills.get(wp as usize).map(|p| {
                let id = SLOT_IDS
                    .borrow()
                    .get(wg_idx(wp).max(0) as usize)
                    .and_then(|s| s.clone())
                    .unwrap_or_else(|| "Widget".into());
                format!(
                    "{id}  \u{00B7}  Pos: {}, {}  \u{00B7}  Size: {}\u{00D7}{} px  \u{00B7}  Right-click for style",
                    p.x, p.y, p.w, p.ht
                )
            }).unwrap_or_default()
        } else {
            String::new()
        }
    };
    let msg = if let Some(m) = bar_drag_note() {
        m
    } else if !prop_inspector.is_empty() {
        &prop_inspector
    } else if dragging {
        "Drop it here to put it back"
    } else if !note.is_empty() {
        &note
    } else if GAL_CAT.get() == SEC_BAR {
        bar_help(hov).unwrap_or("Drag things on the taskbar to move them, or off it to remove them. Then choose Done")
    } else {
        "Drag widgets onto your desktop"
    };
    let (l, r) = (kinds[1].right + sf(18.0), tools[0].left - sf(12.0));
    t(msg, 12.0, REG, Al::L, rf(l, sf(8.0), r, sf(44.0)), pal.sub);
    for (i, r) in tools.iter().enumerate() {
        let (g, name) = SH_TOOLSET[i];
        let g = if i == 3 && shelf_folded() { 0xE70E } else { g };
        let hot = hov == 200 + i as i32;
        let off = i == 0 && !can_undo || i == 1 && !can_redo;
        let main = i == 5;
        let fill = if main { pal.accent } else if hot && !off { pal.chip_hover } else { pal.chip };
        fill_rr(r.left, r.top, r.right, r.bottom, sf(8.0), fill, if main && hot { 0.86 } else if off { 0.5 } else { 1.0 });
        let ink = if main { on_accent(pal.accent) } else { fade(pal.text, if off { 0.35 } else { 1.0 }) };
        if matches!(i, 0 | 1 | 3) {
            glyph(g, TF_GLYPH_SM.borrow().as_ref(), (r.left + r.right) / 2.0, cy, sf(9.0), ink, 1.0);
            continue;
        }
        let mut x = r.left + sf(14.0);
        if g != 0 {
            glyph(g, TF_GLYPH_SM.borrow().as_ref(), x + sf(6.0), cy, sf(9.0), ink, 1.0);
            x += sf(20.0);
        }
        t(name, 12.5, SEMI, Al::L, rf(x, r.top, r.right, r.bottom), ink);
    }
    if shelf_folded() {
        return;
    }

    // Sections and search
    let sec = GAL_CAT.get();
    if sec == SEC_BAR {
        t("Parts for the taskbar", 13.0, SEMI, Al::L, rf(sf(SH_PAD), sf(SH_TOOLS + 3.0), fw / 2.0, sf(SH_TOOLS + 31.0)), pal.text);
    }
    for (i, r) in shelf_chip_rects(fw).iter().enumerate().filter(|(_, r)| r.right > r.left) {
        let on = i == sec;
        if on || hov == 100 + i as i32 {
            fill_rr(r.left, r.top, r.right, r.bottom, sf(14.0), if on { pal.accent_soft } else { pal.chip_hover }, 1.0);
        }
        t(GAL_SECTIONS[i].0, 12.0, if on { SEMI } else { REG }, Al::C, *r, if on { pal.accent_ink } else { pal.text });
    }
    let s = shelf_search_rect(fw);
    let find = GAL_FIND.borrow().clone();
    fill_rr(s.left, s.top, s.right, s.bottom, sf(8.0), pal.chip, 1.0);
    if !find.is_empty() {
        fill_rr(s.left + sf(8.0), s.bottom - sf(2.0), s.right - sf(8.0), s.bottom, sf(1.0), pal.accent, 1.0);
    }
    glyph(0xE721, TF_GLYPH_SM.borrow().as_ref(), s.left + sf(16.0), (s.top + s.bottom) / 2.0, sf(8.0), pal.sub, 1.0);
    let sr = rf(s.left + sf(32.0), s.top, s.right - sf(8.0), s.bottom);
    if find.is_empty() {
        t("Type to search", 12.0, REG, Al::L, sr, pal.sub);
    } else {
        t(crate::lang::keep(&find), 12.0, REG, Al::L, sr, pal.text);
    }

    // Widgets, or the parts of the taskbar
    let bar = sec == SEC_BAR;
    let (cards, rects, _) = if bar { Default::default() } else { gallery_layout(fw) };
    let max = shelf_max(fw);
    let v = gallery_view(fw);
    unsafe { rt.PushAxisAlignedClip(&rf(v.left - sf(6.0), v.top, v.right + sf(6.0), v.bottom), windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED) };
    if bar {
        bar_shelf_draw(rt, fw, hov, &pal);
    } else if cards.is_empty() {
        let none = if find.is_empty() { "No widgets on your desktop yet." } else { "No widget found" };
        t(none, 13.0, REG, Al::C, rf(v.left, v.top, v.right, v.bottom - sf(20.0)), pal.sub);
    }
    for (i, (c, r)) in cards.iter().zip(&rects).enumerate() {
        if r.right < v.left - sf(8.0) || r.left > v.right + sf(8.0) {
            continue;
        }
        gallery_preview(rt, c, r, hov == i as i32 && !dragging, &pal);
        t(&c.title, 11.5, SEMI, Al::C, rf(r.left - sf(6.0), r.bottom + sf(5.0), r.right + sf(6.0), r.bottom + sf(22.0)), pal.text);
    }
    unsafe { rt.PopAxisAlignedClip() };
    if max > 0.0 {
        let track = v.right - v.left;
        let len = (track * track / (track + max)).max(sf(40.0));
        let x = v.left + (track - len) * (GAL_POS.get().0 / max).clamp(0.0, 1.0);
        fill_rr(x, fh - sf(9.0), x + len, fh - sf(5.0), sf(2.0), fade(pal.text, 0.26), 1.0);
    }
}

/// Black or white, whichever reads better on the accent.
pub fn on_accent(a: D2D1_COLOR_F) -> D2D1_COLOR_F {
    if 0.299 * a.r + 0.587 * a.g + 0.114 * a.b > 0.62 { rgba(16, 18, 24, 1.0) } else { rgba(255, 255, 255, 1.0) }
}

/// One widget as it looks on the desktop, scaled to fit `area`, with its add or added badge.
fn gallery_preview(rt: &ID2D1DCRenderTarget, c: &GalCard, area: &D2D_RECT_F, hot: bool, pal: &Palette) {
    let (aw, ah) = (area.right - area.left, area.bottom - area.top);
    let k = (aw / c.size.0).min(ah / c.size.1);
    let (w, h) = (c.size.0 * k, c.size.1 * k);
    let (x, y) = (area.left + (aw - w) / 2.0, area.top + (ah - h) / 2.0);
    let rad = sf(18.0) * k;
    let card = if LIGHT.get() { rgba(255, 255, 255, 1.0) } else { rgba(48, 50, 58, 1.0) };
    fill_rr(x, y, x + w, y + h, rad, card, 1.0);
    ensure_slot_vecs();
    let id = windows_numerics::Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 };
    unsafe { rt.SetTransform(&windows_numerics::Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: x, M32: y }) };
    widget_draw_id(&c.id, PREVIEW_SLOT, WidgetStyle::default(), c.size.0, c.size.1);
    unsafe { rt.SetTransform(&id) };
    if let Some(br) = BR.borrow().as_ref() {
        let (line, th) = if c.on { (pal.accent, sf(2.0)) } else { (if hot { pal.accent_line } else { pal.line }, 1.0) };
        set_color(line, 1.0);
        let q = th / 2.0;
        unsafe { rt.DrawRoundedRectangle(&wg_rrect(x + q, y + q, x + w - q, y + h - q, (rad - q).max(0.0)), br, th, None::<&ID2D1StrokeStyle>) };
    }
    if c.on || hot {
        let (bx, by) = (x + w - sf(4.0), y + sf(4.0));
        let (g, fill) = match (c.on, hot) {
            (true, false) => (0xE73Eu16, pal.accent),
            _ => (0xE710, col(GREEN)),
        };
        disc(bx, by, sf(12.0), if LIGHT.get() { rgba(246, 247, 250, 1.0) } else { rgba(28, 29, 34, 1.0) });
        disc(bx, by, sf(10.0), fill);
        glyph(g, TF_GLYPH_SM.borrow().as_ref(), bx, by, sf(7.0), if c.on && !hot { on_accent(fill) } else { col(0xFFFFFF) }, 1.0);
    }
}


fn wg_gallery_paint(h: HWND) {
    use windows::Win32::Graphics::Gdi::{BeginPaint, BitBlt, EndPaint, PAINTSTRUCT};
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let (cw, ch) = (rc.right, rc.bottom);
    let mut ps = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(h, &mut ps) };
    if cw > 0 && ch > 0 && !MEMDC.get().0.is_null() {
        ensure_mem(cw, ch);
        let rt = RT.borrow().clone();
        if let Some(rt) = rt {
            let br = RECT { left: 0, top: 0, right: cw, bottom: ch };
            if unsafe { rt.BindDC(MEMDC.get(), &br) }.is_ok() {
                unsafe { rt.BeginDraw() };
                gallery_draw(&rt, cw as f32, ch as f32);
                unsafe {
                    let _ = rt.EndDraw(None, None);
                    let _ = BitBlt(hdc, 0, 0, cw, ch, Some(MEMDC.get()), 0, 0, SRCCOPY);
                }
            }
        }
    }
    let _ = unsafe { EndPaint(h, &ps) };
}

fn gallery_repaint() {
    if !wg_is_edit_mode() {
        return;
    }
    let h = WG_GALLERY_HWND.get();
    if !h.0.is_null() {
        let _ = unsafe { InvalidateRect(Some(h), None, false) };
    }
    studio_repaint();
}

fn gallery_scroll(h: HWND, by: f32) {
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let max = shelf_max(rc.right as f32);
    let (now, target) = GAL_POS.get();
    let to = (target + by).clamp(0.0, max);
    if aether_core::anim::is_enabled() {
        GAL_POS.set((now, to));
        aether_core::anim::beat(h, 1);
    } else {
        GAL_POS.set((to, to));
        gallery_repaint();
    }
}

/// Turn a widget on or off. Nothing else on the desktop moves; position and style are remembered.
/// Err = why it could not be added.
fn wg_set_enabled(id: &str, on: bool) -> Result<(), &'static str> {
    if on {
        let used = SLOT_IDS.borrow().iter().skip(2).filter(|s| s.is_some()).count();
        if id != "system" && id != "calendar" && used + 2 >= MAX_WIDGET_SLOTS {
            return Err("Your desktop is full. Remove a widget first.");
        }
    }
    if !on && wg_kind(id) != id {
        BOARD.borrow_mut().items.retain(|p| p.id != id); // a copy is gone for good, not switched off
    } else {
        BOARD.borrow_mut().ensure(id, on).enabled = on;
    }
    if on && !WIDGETS.get() {
        WIDGETS.set(true);
        save_settings();
    }
    widgets_save();
    super::hooks::relayout();
    widgets_visibility();
    if on {
        if let Some(f) = FEEDS.into_iter().find(|f| f.widget() == wg_kind(id)) {
            FEED_DUE[f as usize].store(0, Ordering::Relaxed);
        }
        invalidate_widget_by_id(id);
    }
    Ok(())
}

/// Does widget `id` lie over another widget? (No free space was left for it.)
fn wg_overlaps(id: &str) -> bool {
    let ids = SLOT_IDS.borrow();
    let pills = PILLS.borrow();
    let rect = |slot: usize| {
        let p = pills.get(wg_slot_to_pill(slot) as usize)?;
        p.want.then(|| SdkRect::new(p.x, p.y, p.x + p.w, p.y + p.ht))
    };
    let Some(me) = ids.iter().position(|s| s.as_deref() == Some(id)) else { return false };
    let Some(r) = rect(me) else { return false };
    (0..ids.len()).any(|i| i != me && ids[i].is_some() && rect(i).is_some_and(|o| o.intersects(r)))
}


/// Add one more widget of this kind. `at` = middle of the new widget; without it a free place is looked for.
/// Ok = its id.
fn wg_add(kind: &str, at: Option<POINT>) -> Result<String, &'static str> {
    let builtin = BUILTIN_IDS.contains(&kind);
    let on = |id: &str| {
        let default = BUILTIN_WIDGETS.iter().find(|d| d.id == id).is_some_and(|d| d.default_enabled);
        BOARD.borrow().get(id).map_or(default, |p| p.enabled)
    };
    let id = if builtin { free_id(kind, on) } else { (!on(kind)).then(|| kind.to_string()) };
    let id = id.ok_or(if builtin { "There are nine of these already" } else { "This widget is on your desktop already" })?;
    if let Some(c) = at {
        let (w, h) = base_size_for_id(&id);
        let mut b = BOARD.borrow_mut();
        let p = b.ensure(&id, true);
        let sc = WidgetBoard::clamp_scale(p.scale);
        (p.x, p.y) = (c.x - (w as f32 * sc) as i32 / 2, c.y - (h as f32 * sc) as i32 / 2);
    }
    wg_set_enabled(&id, true)?;
    Ok(id)
}

/// Take a widget off the desktop.
fn wg_remove(id: &str) {
    wg_remember();
    let _ = wg_set_enabled(id, false);
    *GAL_NOTE.borrow_mut() = "Removed. Undo brings it back".into();
    gallery_repaint();
}

/// One more of the same, with the same size and look, next to it.
fn wg_copy(id: &str) {
    wg_remember();
    let like = BOARD.borrow().get(id).cloned();
    let note = match wg_add(wg_kind(id), None) {
        Err(e) => e.to_string(),
        Ok(new) => {
            if let (Some(l), Some(p)) = (like, BOARD.borrow_mut().get_mut(&new)) {
                (p.scale, p.size, p.style) = (l.scale, l.size, l.style);
                (p.x, p.y) = (NO_POS, NO_POS);
            }
            widgets_save();
            super::hooks::relayout();
            "Copy added".into()
        }
    };
    *GAL_NOTE.borrow_mut() = note;
    gallery_repaint();
}

/// Buttons on a widget in edit mode, in window pixels: options, copy, remove.
pub fn wg_tool_rects(fw: f32) -> [D2D_RECT_F; 3] {
    // On the small picture of the desktop they still have to be large enough to hit.
    let b = sf(22.0) / stage_size().max(0.62);
    let (gap, edge) = (sf(4.0), sf(6.0));
    std::array::from_fn(|i| {
        let r = fw - edge - (2 - i) as f32 * (b + gap);
        rf(r - b, edge, r, edge + b)
    })
}

/// A click on a widget in edit mode. Only the buttons do something: arranging never starts an app.
fn wg_edit_click(pi: i32, id: &str, x: i32, y: i32) -> bool {
    let Some(p) = PILLS.borrow().get(pi as usize).copied() else { return false };
    match wg_tool_rects(p.w as f32).iter().position(|r| in_rf(r, x, y)) {
        Some(0) => {
            let mut pt = POINT::default();
            let _ = unsafe { GetCursorPos(&mut pt) };
            wg_menu(p.h, pi, pt);
        }
        Some(1) => wg_copy(id),
        Some(_) => wg_remove(id),
        None => return false,
    }
    true
}

unsafe extern "system" fn wg_guide_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    use windows::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, FillRect, HDC};
    if msg == WM_ERASEBKGND {
        let c = PALETTE.borrow().accent;
        let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u32;
        let mut rc = RECT::default();
        let _ = GetClientRect(h, &mut rc);
        let br = CreateSolidBrush(windows::Win32::Foundation::COLORREF(b(c.r) | b(c.g) << 8 | b(c.b) << 16));
        FillRect(HDC(wp.0 as *mut _), &rc, br);
        let _ = DeleteObject(br.into());
        return LRESULT(1);
    }
    stage_watch(msg, lp);
    DefWindowProcW(h, msg, wp, lp)
}

/// Show the lines a dragged widget has found. Each is a window as thin as the line, so nothing big is drawn.
fn wg_guides(lines: &[Guide]) {
    let mut w = GUIDES.get();
    for (i, vertical) in [true, false].into_iter().enumerate() {
        let line = lines.iter().find(|g| g.vertical == vertical);
        let Some(g) = line else {
            if !w[i].0.is_null() {
                let _ = unsafe { ShowWindow(w[i], SW_HIDE) };
            }
            continue;
        };
        if w[i].0.is_null() {
            reg_class(WG_GUIDE_CLS, Some(wg_guide_proc), WNDCLASS_STYLES(0), false);
            let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED;
            w[i] = unsafe { CreateWindowExW(style, WG_GUIDE_CLS, PCWSTR::null(), WS_POPUP, 0, 0, 1, 1, None, None, Some(HI.get()), None) }.unwrap_or_default();
            if w[i].0.is_null() {
                continue;
            }
            let _ = unsafe { SetLayeredWindowAttributes(w[i], windows::Win32::Foundation::COLORREF(0), 215, LWA_ALPHA) };
        }
        let th = s(1.5).max(1);
        let len = (g.to - g.from).max(1);
        let (x, y, cx, cy) = if vertical { (g.at - th / 2, g.from, th, len) } else { (g.from, g.at - th / 2, len, th) };
        let _ = unsafe { SetWindowPos(w[i], Some(HWND_TOPMOST), x, y, cx, cy, SWP_NOACTIVATE | SWP_SHOWWINDOW) };
    }
    GUIDES.set(w);
}

/// Edit mode is over: the small windows go away for good, so nothing stays in memory.
fn wg_guides_free() {
    for h in GUIDES.replace([HWND(std::ptr::null_mut()); 2]) {
        if !h.0.is_null() {
            let _ = unsafe { DestroyWindow(h) };
        }
    }
}

/// Where widget `pi` (size w x h) lands when it is dragged to x, y: next to what it lines up with, else on the grid.
/// Alt = exactly where the mouse is.
fn wg_drop_point(pi: i32, x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    if unsafe { GetKeyState(VK_MENU.0 as i32) } < 0 {
        wg_guides(&[]);
        return (x, y);
    }
    let others: Vec<SdkRect> = {
        let ids = SLOT_IDS.borrow();
        let pills = PILLS.borrow();
        (0..ids.len())
            .map(wg_slot_to_pill)
            .filter(|&o| o != pi)
            .filter_map(|o| pills.get(o as usize).filter(|p| p.want).map(|p| SdkRect::new(p.x, p.y, p.x + p.w, p.y + p.ht)))
            .collect()
    };
    let (ax, ay, lines) = align(SdkRect::new(x, y, x + w, y + h), &others, monitor_work_area_for(x, y, w, h), s(PULL));
    let (gx, gy) = BOARD.borrow().snap_point(x, y);
    wg_guides(&lines);
    let has = |v: bool| lines.iter().any(|g| g.vertical == v);
    (if has(true) { ax } else { gx }, if has(false) { ay } else { gy })
}

/// Is the mouse over the shelf?
fn over_shelf() -> bool {
    if stage_on() {
        let mut c = POINT::default();
        let h = stage_wnd();
        if !h.0.is_null() && unsafe { GetCursorPos(&mut c).is_ok() && ScreenToClient(h, &mut c).as_bool() } {
            return studio_point_in_panels(c.x, c.y);
        }
    }
    let (mut c, mut rc) = (POINT::default(), RECT::default());
    // SAFETY: local values; the window is our own.
    unsafe { GetCursorPos(&mut c).is_ok() && GetWindowRect(WG_GALLERY_HWND.get(), &mut rc).is_ok() && c.x >= rc.left && c.x < rc.right && c.y >= rc.top && c.y < rc.bottom }
}

/// The shelf steps back while something is carried over the desktop.
fn shelf_alpha(a: u8) {
    let a = if stage_on() { 255 } else { a }; // nothing lies under it there
    let _ = unsafe { SetLayeredWindowAttributes(WG_GALLERY_HWND.get(), windows::Win32::Foundation::COLORREF(0), a, LWA_ALPHA) };
}

/// The pressed card has moved far enough: the widget appears under the mouse and follows it.
fn shelf_drag_begin(card: i32) {
    if GAL_CAT.get() == SEC_BAR {
        if let Some(&p) = bar_cards().get(card as usize) {
            bar_drag_begin(p, None);
        }
        return;
    }
    let Some(c) = gallery_section(gallery_cards(), GAL_CAT.get(), &GAL_FIND.borrow()).into_iter().nth(card as usize) else { return };
    let at = edit_cursor();
    wg_remember();
    let id = match wg_add(&c.id, Some(at)) {
        Ok(id) => id,
        Err(e) => {
            *GAL_NOTE.borrow_mut() = e.into();
            gallery_repaint();
            return;
        }
    };
    let Some(slot) = SLOT_IDS.borrow().iter().position(|s| s.as_deref() == Some(id.as_str())) else { return };
    let pi = wg_slot_to_pill(slot);
    let Some(p) = PILLS.borrow().get(pi as usize).copied() else { return };
    // From here on it is an ordinary drag of a widget (`wg_drag`), only that the shelf holds the mouse.
    WG_PILL.set(pi);
    WG_MODE.set(2);
    WG_DOWN.set(at);
    WG_START_RC.set(RECT { left: p.x, top: p.y, right: p.x + p.w, bottom: p.y + p.ht });
    WG_START_SCALE.set(wg_scale(pi));
    SH_DRAG.set(pi);
    shelf_alpha(120);
    gallery_repaint();
}

/// The mouse was released, or taken away (`dropped` = false).
fn shelf_drag_end(dropped: bool) {
    let pi = SH_DRAG.replace(-1);
    SH_DOWN.set((-1, POINT { x: 0, y: 0 }));
    if pi < 0 {
        return;
    }
    let back = !dropped || over_shelf();
    let id = wg_id_for_pill(pi);
    wg_up();
    shelf_alpha(255);
    if back {
        let b = HISTORY.borrow_mut().undo(&desk_now());
        if let Some(b) = b {
            wg_use_board(b);
        }
        GAL_NOTE.borrow_mut().clear();
    } else {
        *GAL_NOTE.borrow_mut() = "Added. Drag its corner to change the size".into();
        if let Some(id) = id {
            invalidate_widget_by_id(&id);
        }
    }
    gallery_repaint();
}

fn shelf_layouts_menu(h: HWND) {
    let Ok(m) = (unsafe { CreatePopupMenu() }) else { return };
    sync_popup_menu_theme(!LIGHT.get());
    let mut rc = RECT::default();
    let snap = BOARD.borrow().config.snap_to_grid;
    let cmd = unsafe {
        if GAL_CAT.get() == SEC_BAR {
            let _ = crate::lang::AppendMenuW(m, MF_STRING, 9001, w!("Put the taskbar back as it was at first"));
            let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        }
        for (name, cmd) in [("Minimal", CMD_DESK_PRESET_MIN), ("Productivity", CMD_DESK_PRESET_PROD), ("Power user", CMD_DESK_PRESET_POWER)] {
            let w = to_wide_z(name);
            let _ = crate::lang::AppendMenuW(m, MF_STRING, cmd as usize, pcw(&w));
        }
        let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = crate::lang::AppendMenuW(m, MF_STRING, CMD_DESK_AUTOARRANGE as usize, w!("Auto-arrange"));
        let _ = crate::lang::AppendMenuW(m, if snap { MF_STRING | MF_CHECKED } else { MF_STRING }, CMD_DESK_SNAP as usize, w!("Snap to grid"));
        let _ = GetClientRect(h, &mut rc);
        let r = shelf_tool_rects(rc.right as f32)[2];
        let mut pt = POINT { x: r.left as i32, y: r.top as i32 - s(6.0) };
        let _ = ClientToScreen(h, &mut pt);
        let c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_BOTTOMALIGN | TPM_LEFTALIGN, pt.x, pt.y, None, h, None).0;
        let _ = DestroyMenu(m);
        c
    };
    if cmd == 9001 {
        return bar_reset();
    }
    if cmd != 0 {
        wg_remember();
        let _ = wg_handle_desktop_cmd(cmd);
        *GAL_NOTE.borrow_mut() = if cmd == CMD_DESK_SNAP { String::new() } else { "Layout changed. Undo brings yours back".into() };
    }
}

/// Another section, with what it changes about the picture above.
fn shelf_section(sec: usize) {
    GAL_CAT.set(sec);
    GAL_POS.set((0.0, 0.0));
    GAL_NOTE.borrow_mut().clear();
    if shelf_folded() {
        wg_gallery_show(true);
    }
    gallery_repaint();
    stage_retitle();
}

fn gallery_click(h: HWND, hit: i32) {
    match hit {
        T_UNDO => wg_undo(false),
        T_REDO => wg_undo(true),
        T_LAYOUTS => shelf_layouts_menu(h),
        T_FOLD => return wg_gallery_show(shelf_folded()),
        T_CANCEL => {
            let b = HISTORY.borrow().cancel();
            if let Some(b) = b {
                wg_use_board(b);
            }
            return wg_set_edit_mode(false);
        }
        T_DONE => return wg_set_edit_mode(false),
        T_WIDGETS if GAL_CAT.get() != SEC_BAR => {}
        T_WIDGETS => return shelf_section(0),
        T_TASKBAR => return shelf_section(SEC_BAR),
        100..=199 => {
            return shelf_section(((hit - 100) as usize).min(GAL_SECTIONS.len() - 1));
        }
        T_BAR_STEP..T_BAR_END => return bar_step(hit),
        0..=99 if GAL_CAT.get() == SEC_BAR => {
            if let Some(&p) = bar_cards().get(hit as usize) {
                bar_card_click(p);
            }
            return;
        }
        0..=99 => {
            let card = gallery_section(gallery_cards(), GAL_CAT.get(), &GAL_FIND.borrow()).into_iter().nth(hit as usize);
            if let Some(c) = card {
                wg_remember();
                let note = match wg_add(&c.id, None) {
                    Err(e) => e.to_string(),
                    Ok(id) if wg_overlaps(&id) => format!("{} added on top: no free space", c.title),
                    Ok(_) => format!("{} added", c.title),
                };
                *GAL_NOTE.borrow_mut() = note;
            }
        }
        _ => return,
    }
    gallery_repaint();
}

fn shelf_find(f: impl FnOnce(&mut String)) {
    f(&mut GAL_FIND.borrow_mut());
    GAL_POS.set((0.0, 0.0));
    if shelf_folded() {
        wg_gallery_show(true);
    }
    gallery_repaint();
}

unsafe extern "system" fn wg_gallery_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let pt = || POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
    let ctrl = || unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
    match msg {
        WM_PAINT => wg_gallery_paint(h),
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEMOVE => {
            if bar_edit_move() {
                return LRESULT(0);
            }
            if SH_DRAG.get() >= 0 {
                wg_drag(SH_DRAG.get());
                return LRESULT(0);
            }
            let p = pt();
            let (card, from) = SH_DOWN.get();
            if card >= 0 && ((p.x - from.x).abs() > s(6.0) || (p.y - from.y).abs() > s(6.0)) {
                SH_DOWN.set((-1, from));
                shelf_drag_begin(card);
                return LRESULT(0);
            }
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: h,
                dwHoverTime: 0,
            };
            let _ = unsafe { TrackMouseEvent(&mut tme) };
            let hit = gallery_hit(h, p.x, p.y);
            if WG_GALLERY_HOVER.replace(hit) != hit {
                if hit >= 0 && GAL_CAT.get() == SEC_BAR {
                    GAL_NOTE.borrow_mut().clear(); // the message was about the thing before
                }
                gallery_repaint();
            }
        }
        windows::Win32::UI::Controls::WM_MOUSELEAVE => {
            if WG_GALLERY_HOVER.replace(-1) != -1 {
                gallery_repaint();
            }
        }
        WM_LBUTTONDOWN => {
            let p = pt();
            let hit = gallery_hit(h, p.x, p.y);
            if (0..100).contains(&hit) {
                SH_DOWN.set((hit, p));
                unsafe { SetCapture(h) };
            }
        }
        WM_LBUTTONUP => {
            if bar_edit_up(true) {
                return LRESULT(0);
            }
            if SH_DRAG.get() >= 0 {
                shelf_drag_end(true);
                return LRESULT(0);
            }
            if SH_DOWN.replace((-1, POINT { x: 0, y: 0 })).0 >= 0 {
                let _ = unsafe { ReleaseCapture() };
            }
            let p = pt();
            gallery_click(h, gallery_hit(h, p.x, p.y));
        }
        WM_CAPTURECHANGED => {
            bar_edit_up(false);
            // `shelf_drag_end` takes the number first, so its own ReleaseCapture ends up here with nothing to do.
            if SH_DRAG.get() >= 0 {
                shelf_drag_end(false);
            }
            SH_DOWN.set((-1, POINT { x: 0, y: 0 }));
        }
        WM_MOUSEWHEEL => gallery_scroll(h, -((wp.0 >> 16) as u16 as i16 as f32) / 120.0 * sf(160.0)),
        WM_MOUSEHWHEEL => gallery_scroll(h, ((wp.0 >> 16) as u16 as i16 as f32) / 120.0 * sf(160.0)),
        WM_TIMER => {
            let (now, to) = GAL_POS.get();
            let next = now + (to - now) * aether_core::anim::part_in(0.5, SH_CLOCK.step());
            let done = (to - next).abs() < 0.7;
            GAL_POS.set((if done { to } else { next }, to));
            if done {
                aether_core::anim::beat_end(h, 1);
                SH_CLOCK.start();
            }
            gallery_repaint();
        }
        WM_CHAR => match char::from_u32(wp.0 as u32) {
            Some(c) if !c.is_control() && GAL_FIND.borrow().chars().count() < 40 => shelf_find(|f| f.push(c)),
            _ => {}
        },
        WM_KEYDOWN => match wp.0 as u16 {
            0x1B if SH_DRAG.get() >= 0 || BAR_DRAG.borrow().is_some() => {
                let _ = unsafe { ReleaseCapture() };
            }
            0x1B if !GAL_FIND.borrow().is_empty() => shelf_find(String::clear),
            0x1B => wg_set_edit_mode(false),
            0x08 => shelf_find(|f| {
                f.pop();
            }),
            0x5A if ctrl() => wg_undo(false),
            0x59 if ctrl() => wg_undo(true),
            0x25 => gallery_scroll(h, -sf(160.0)),
            0x27 => gallery_scroll(h, sf(160.0)),
            0x21 => gallery_scroll(h, -sf(700.0)),
            0x22 => gallery_scroll(h, sf(700.0)),
            _ => {}
        },
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    LRESULT(0)
}

/// Place of the shelf: in the middle, right above the taskbar.
fn shelf_rect(work: &RECT, open: bool) -> (i32, i32, i32, i32) {
    let w = s(SH_W).min(work.right - work.left - s(24.0));
    let h = if open { shelf_open_height().ceil() as i32 } else { s(SH_TOOLS) };
    (work.left + (work.right - work.left - w) / 2, work.bottom - s(12.0) - h, w, h)
}

/// The shelf with its widgets (`open`), or only the row of tools.
/// The keyboard goes to the shelf: Esc, undo, and typing to search.
fn shelf_keys() {
    let h = if stage_on() { stage_wnd() } else { WG_GALLERY_HWND.get() };
    if !h.0.is_null() {
        // SAFETY: our own window. Windows may refuse; then a click does it.
        let _ = unsafe { SetForegroundWindow(h) };
    }
}

fn wg_gallery_show(open: bool) {
    WG_GALLERY_OPEN.set(open);
    if !wg_is_edit_mode() {
        return;
    }
    if stage_on() {
        studio_repaint();
        return;
    }
    let m = super::monitors::target_monitor();
    // The taskbar is part of the picture then, and the shelf has the whole lower edge.
    let (x, y, w, h) = shelf_rect(if stage_on() { &m.monitor } else { &m.work }, open);
    stage_make_room(h);
    let mut hwnd = WG_GALLERY_HWND.get();
    if hwnd.0.is_null() {
        reg_class(WG_SHELF_CLS, Some(wg_gallery_proc), WNDCLASS_STYLES(0), true);
        hwnd = unsafe {
            CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED, WG_SHELF_CLS, w!("Edit desktop"), WS_POPUP, x, y, w, h, None, None, Some(HI.get()), None)
        }
        .unwrap_or_default();
        if hwnd.0.is_null() {
            return;
        }
        WG_GALLERY_HWND.set(hwnd);
        shelf_alpha(255);
        let corner = aether_core::corners::dwm();
        let _ = unsafe {
            windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(
                hwnd,
                windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(33),
                &corner as *const u32 as *const c_void,
                std::mem::size_of::<u32>() as u32,
            )
        };
    }
    let _ = unsafe { SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_SHOWWINDOW) };
    shelf_keys();
    gallery_repaint();
}

/// Edit mode begins or ends.
fn wg_shelf_show(show: bool) {
    if show {
        *HISTORY.borrow_mut() = History::begin(&desk_now());
        GAL_CAT.set(0);
        GAL_POS.set((0.0, 0.0));
        GAL_NOTE.borrow_mut().clear();
        GAL_FIND.borrow_mut().clear();
        WG_GALLERY_OPEN.set(true);
        stage_show(true);
        // Only fall back to the legacy bottom shelf if the fullscreen 3-panel Studio stage could not open.
        if !stage_on() {
            wg_gallery_show(true);
        }
        return;
    }
    stage_show(false);
    SH_DRAG.set(-1);
    bar_edit_up(false);
    wg_guides_free();
    WG_GALLERY_OPEN.set(false);
    WG_GALLERY_HOVER.set(-1);
    *HISTORY.borrow_mut() = History::new();
    // The window goes away for good: outside edit mode it costs nothing.
    let h = WG_GALLERY_HWND.replace(HWND(std::ptr::null_mut()));
    if !h.0.is_null() {
        let _ = unsafe { DestroyWindow(h) };
    }
}
