// ============================================================================
// Widget gallery: sections on the left, the real widgets (drawn smaller) on the right.
// Hit ids: 0.. = card, 100.. = section, 200.. = footer button, 300 = close.
// ============================================================================

const WG_GALLERY_CLS: PCWSTR = w!("AetherRSWidgetGallery");
const GAL_W: f32 = 780.0;
const GAL_SIDE: f32 = 176.0;
const GAL_HEAD: f32 = 58.0;
const GAL_FOOT: f32 = 54.0;
const GAL_PAD: f32 = 18.0;
const GAL_GAP: f32 = 14.0;
const GAL_LABEL: f32 = 46.0;

/// Section shown: 0 = everything, 1 = on the desktop, then one per category.
static GAL_CAT: SyncCell<Cell<usize>> = SyncCell::new(Cell::new(0));
/// Scroll position now and where it is heading (px).
static GAL_POS: SyncCell<Cell<(f32, f32)>> = SyncCell::new(Cell::new((0.0, 0.0)));
/// What the last click did, shown in the footer.
static GAL_NOTE: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));

const GAL_SECTIONS: [(&str, u16, Option<Cat>); 8] = [
    ("All widgets", 0xF246, None),
    ("On your desktop", 0xE73E, None),
    ("Clocks", 0xE823, Some(Cat::Clock)),
    ("Calendar", 0xE787, Some(Cat::Calendar)),
    ("System", 0xE9D9, Some(Cat::System)),
    ("Work", 0xE73A, Some(Cat::Work)),
    ("Media & controls", 0xE8D6, Some(Cat::Media)),
    ("Weather & more", 0xE753, Some(Cat::World)),
];

const GAL_FOOTER: [(&str, i32); 4] = [
    ("Minimal", CMD_DESK_PRESET_MIN),
    ("Productivity", CMD_DESK_PRESET_PROD),
    ("Power user", CMD_DESK_PRESET_POWER),
    ("Auto-arrange", CMD_DESK_AUTOARRANGE),
];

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
                on: board.get(d.id).map_or(d.default_enabled, |p| p.enabled),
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

fn gallery_section(all: Vec<GalCard>, sec: usize) -> Vec<GalCard> {
    let mut v: Vec<GalCard> = all
        .into_iter()
        .filter(|c| match sec {
            0 => true,
            1 => c.on,
            _ => c.cat == GAL_SECTIONS[sec].2,
        })
        .collect();
    if sec >= 2 {
        v.sort_by_key(|c| c.wide); // small cards fill their row first
    }
    v
}

/// Card rectangles in content coordinates (before scrolling) and the height of the content.
fn gallery_grid(cards: &[bool], w: f32) -> (Vec<[f32; 4]>, f32) {
    const COLS: usize = 4;
    let gap = sf(GAL_GAP);
    let unit = (w - gap * (COLS as f32 - 1.0)) / COLS as f32;
    let row_h = unit + sf(GAL_LABEL);
    let mut open: Vec<[bool; COLS]> = Vec::new();
    let mut out = Vec::with_capacity(cards.len());
    for wide in cards {
        let span = if *wide { 2 } else { 1 };
        let mut row = 0;
        let (r, c) = loop {
            if row == open.len() {
                open.push([false; COLS]);
            }
            if let Some(c) = (0..=COLS - span).find(|&c| (c..c + span).all(|k| !open[row][k])) {
                break (row, c);
            }
            row += 1;
        };
        open[r][c..c + span].fill(true);
        let l = c as f32 * (unit + gap);
        let t = r as f32 * (row_h + gap);
        out.push([l, t, l + unit * span as f32 + gap * (span as f32 - 1.0), t + row_h]);
    }
    let rows = open.len() as f32;
    (out, (rows * row_h + (rows - 1.0).max(0.0) * gap).max(0.0))
}

/// The scrolling area.
fn gallery_view(fw: f32, fh: f32) -> D2D_RECT_F {
    rf(sf(GAL_SIDE + GAL_PAD), sf(GAL_HEAD), fw - sf(GAL_PAD), fh - sf(GAL_FOOT))
}

fn gallery_section_rect(i: usize) -> D2D_RECT_F {
    let t = sf(GAL_HEAD - 4.0) + i as f32 * sf(38.0);
    rf(sf(10.0), t, sf(GAL_SIDE - 6.0), t + sf(34.0))
}

fn gallery_footer_rects(fw: f32, fh: f32) -> [D2D_RECT_F; 4] {
    let w = sf(94.0);
    let gap = sf(8.0);
    std::array::from_fn(|i| {
        let r = fw - sf(GAL_PAD) - (3 - i) as f32 * (w + gap);
        rf(r - w, fh - sf(42.0), r, fh - sf(12.0))
    })
}

fn gallery_close_rect(fw: f32) -> D2D_RECT_F {
    rf(fw - sf(46.0), sf(14.0), fw - sf(16.0), sf(44.0))
}

fn gallery_max_scroll(content: f32, fw: f32, fh: f32) -> f32 {
    let v = gallery_view(fw, fh);
    (content + sf(18.0) - (v.bottom - v.top)).max(0.0)
}

/// Everything on one layout pass: the cards of the section, their rectangles in the window, the furthest scroll.
fn gallery_layout(fw: f32, fh: f32) -> (Vec<GalCard>, Vec<D2D_RECT_F>, f32) {
    let cards = gallery_section(gallery_cards(), GAL_CAT.get());
    let v = gallery_view(fw, fh);
    let flags: Vec<bool> = cards.iter().map(|c| c.wide).collect();
    let (rects, h) = gallery_grid(&flags, v.right - v.left);
    let max = gallery_max_scroll(h, fw, fh);
    let y0 = v.top + sf(9.0) - GAL_POS.get().0.clamp(0.0, max);
    (cards, rects.into_iter().map(|r| rf(v.left + r[0], y0 + r[1], v.left + r[2], y0 + r[3])).collect(), max)
}

fn gallery_hit(h: HWND, x: i32, y: i32) -> i32 {
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let (fw, fh) = (rc.right as f32, rc.bottom as f32);
    if in_rf(&gallery_close_rect(fw), x, y) {
        return 300;
    }
    if let Some(i) = (0..GAL_SECTIONS.len()).find(|&i| in_rf(&gallery_section_rect(i), x, y)) {
        return 100 + i as i32;
    }
    if let Some(i) = gallery_footer_rects(fw, fh).iter().position(|r| in_rf(r, x, y)) {
        return 200 + i as i32;
    }
    if in_rf(&gallery_view(fw, fh), x, y) {
        return gallery_layout(fw, fh).1.iter().position(|r| in_rf(r, x, y)).map_or(-1, |i| i as i32);
    }
    -1
}

/// The part of the gallery that can be drawn anywhere: into the window, or into the preview tool.
fn gallery_draw(rt: &ID2D1DCRenderTarget, fw: f32, fh: f32) {
    let pal = *PALETTE.borrow();
    let light = LIGHT.get();
    let hov = WG_GALLERY_HOVER.get();
    let sec = GAL_CAT.get();
    let t = |s: &str, dip: f32, wt: i32, al: Al, r: D2D_RECT_F, c: D2D1_COLOR_F| {
        text(s, wf(dip, wt, al).as_ref(), r.left, r.top, r.right, r.bottom, c, 1.0);
    };
    let bg = if light { rgba(246, 247, 250, 1.0) } else { rgba(28, 29, 34, 1.0) };
    let side = if light { rgba(232, 235, 241, 1.0) } else { rgba(36, 38, 45, 1.0) };
    fill_rr(0.0, 0.0, fw, fh, 0.0, bg, 1.0);
    fill_rr(0.0, 0.0, sf(GAL_SIDE), fh, 0.0, side, 1.0);
    t("Widgets", 18.0, SEMI, Al::L, rf(sf(20.0), sf(12.0), sf(GAL_SIDE), sf(44.0)), pal.text);

    let all = gallery_cards();
    let used = all.iter().filter(|c| c.on).count();
    for (i, (name, g, cat)) in GAL_SECTIONS.iter().enumerate() {
        let r = gallery_section_rect(i);
        if i == sec {
            fill_rr(r.left, r.top, r.right, r.bottom, sf(8.0), pal.accent, 1.0);
        } else if hov == 100 + i as i32 {
            fill_rr(r.left, r.top, r.right, r.bottom, sf(8.0), pal.chip_hover, 1.0);
        }
        let ink = if i == sec { on_accent(pal.accent) } else { pal.text };
        glyph(*g, TF_GLYPH_SM.borrow().as_ref(), r.left + sf(18.0), (r.top + r.bottom) / 2.0, sf(9.0), if i == sec { ink } else { pal.accent_ink }, 1.0);
        t(name, 12.5, if i == sec { SEMI } else { REG }, Al::L, rf(r.left + sf(34.0), r.top, r.right - sf(26.0), r.bottom), ink);
        let n = match i {
            0 => all.len(),
            1 => used,
            _ => all.iter().filter(|c| c.cat == *cat).count(),
        };
        t(&n.to_string(), 11.0, REG, Al::R, rf(r.right - sf(36.0), r.top, r.right - sf(10.0), r.bottom), fade(ink, 0.7));
    }

    let head = rf(sf(GAL_SIDE + GAL_PAD), sf(12.0), fw - sf(60.0), sf(46.0));
    t(GAL_SECTIONS[sec].0, 17.0, SEMI, Al::L, head, pal.text);
    let cl = gallery_close_rect(fw);
    if hov == 300 {
        fill_rr(cl.left, cl.top, cl.right, cl.bottom, sf(8.0), pal.chip_hover, 1.0);
    }
    glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), (cl.left + cl.right) / 2.0, (cl.top + cl.bottom) / 2.0, sf(9.0), pal.text, 1.0);

    let (cards, rects, max) = gallery_layout(fw, fh);
    let v = gallery_view(fw, fh);
    unsafe { rt.PushAxisAlignedClip(&v, windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED) };
    if cards.is_empty() {
        t("No widgets on your desktop yet.", 13.0, REG, Al::L, rf(v.left, v.top + sf(20.0), v.right, v.top + sf(44.0)), pal.sub);
    }
    for (i, (c, r)) in cards.iter().zip(&rects).enumerate() {
        if r.bottom < v.top || r.top > v.bottom {
            continue;
        }
        let hot = hov == i as i32;
        let art = rf(r.left, r.top, r.right, r.bottom - sf(GAL_LABEL));
        gallery_preview(rt, c, &art, hot, &pal);
        let ty = art.bottom + sf(6.0);
        t(&c.title, 12.0, SEMI, Al::L, rf(r.left + sf(2.0), ty, r.right, ty + sf(18.0)), pal.text);
        let sub = if hot { if c.on { "Click to remove" } else { "Click to add" } } else { c.desc.as_str() };
        t(sub, 10.5, REG, Al::L, rf(r.left + sf(2.0), ty + sf(17.0), r.right, ty + sf(33.0)), if hot { pal.accent_ink } else { pal.sub });
    }
    unsafe { rt.PopAxisAlignedClip() };
    if max > 0.0 {
        let track = v.bottom - v.top;
        let len = (track * track / (track + max)).max(sf(28.0));
        let y = v.top + (track - len) * (GAL_POS.get().0 / max).clamp(0.0, 1.0);
        fill_rr(fw - sf(9.0), y, fw - sf(5.0), y + len, sf(2.0), fade(pal.text, 0.28), 1.0);
    }

    fill_rr(sf(GAL_SIDE), fh - sf(GAL_FOOT), fw, fh - sf(GAL_FOOT) + 1.0, 0.0, pal.sep, 1.0);
    let note = GAL_NOTE.borrow().clone();
    let frects = gallery_footer_rects(fw, fh);
    let msg = if note.is_empty() { "Ready-made layouts" } else { note.as_str() };
    t(msg, 11.0, REG, Al::L, rf(sf(GAL_SIDE + GAL_PAD), fh - sf(42.0), frects[0].left - sf(8.0), fh - sf(12.0)), pal.sub);
    for (i, r) in frects.iter().enumerate() {
        fill_rr(r.left, r.top, r.right, r.bottom, sf(8.0), if hov == 200 + i as i32 { pal.chip_hover } else { pal.chip }, 1.0);
        t(GAL_FOOTER[i].0, 11.5, REG, Al::C, *r, pal.text);
    }
}

/// Black or white, whichever reads better on the accent.
fn on_accent(a: D2D1_COLOR_F) -> D2D1_COLOR_F {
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
            (true, true) => (0xE738u16, col(RED)),
            (true, false) => (0xE73E, pal.accent),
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
    let h = WG_GALLERY_HWND.get();
    if WG_GALLERY_OPEN.get() && !h.0.is_null() {
        let _ = unsafe { InvalidateRect(Some(h), None, false) };
    }
}

fn gallery_scroll(h: HWND, by: f32) {
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let max = gallery_layout(rc.right as f32, rc.bottom as f32).2;
    let (now, target) = GAL_POS.get();
    let to = (target + by).clamp(0.0, max);
    if aether_core::anim::is_enabled() {
        GAL_POS.set((now, to));
        unsafe { SetTimer(Some(h), 1, aether_core::anim::frame_ms(), None) };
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
    BOARD.borrow_mut().ensure(id, on).enabled = on;
    if on && !WIDGETS.get() {
        WIDGETS.set(true);
        save_settings();
    }
    widgets_save();
    relayout();
    widgets_visibility();
    if on {
        if let Some(f) = FEEDS.into_iter().find(|f| f.widget() == id) {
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

fn gallery_click(h: HWND, hit: i32) {
    match hit {
        300 => wg_gallery_show(false),
        200..=299 => {
            let _ = wg_handle_desktop_cmd(GAL_FOOTER[(hit - 200) as usize].1);
            *GAL_NOTE.borrow_mut() = format!("{} applied", GAL_FOOTER[(hit - 200) as usize].0);
        }
        100..=199 => {
            GAL_CAT.set(((hit - 100) as usize).min(GAL_SECTIONS.len() - 1));
            GAL_POS.set((0.0, 0.0));
        }
        0..=99 => {
            let card = gallery_section(gallery_cards(), GAL_CAT.get()).into_iter().nth(hit as usize);
            if let Some(c) = card {
                let note = match wg_set_enabled(&c.id, !c.on) {
                    Err(e) => e.to_string(),
                    Ok(()) if c.on => format!("{} removed", c.title),
                    Ok(()) if wg_overlaps(&c.id) => format!("{} added on top: no free space", c.title),
                    Ok(()) => format!("{} added", c.title),
                };
                *GAL_NOTE.borrow_mut() = note;
            }
        }
        _ => return,
    }
    let _ = unsafe { InvalidateRect(Some(h), None, false) };
    let bar = WG_EDIT_BAR.get();
    if !bar.0.is_null() {
        let _ = unsafe { InvalidateRect(Some(bar), None, false) };
    }
}

unsafe extern "system" fn wg_gallery_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let pt = || ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32);
    match msg {
        WM_PAINT => wg_gallery_paint(h),
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEMOVE => {
            let (x, y) = pt();
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: h,
                dwHoverTime: 0,
            };
            let _ = unsafe { TrackMouseEvent(&mut tme) };
            let hit = gallery_hit(h, x, y);
            if WG_GALLERY_HOVER.replace(hit) != hit {
                let _ = unsafe { InvalidateRect(Some(h), None, false) };
            }
        }
        windows::Win32::UI::Controls::WM_MOUSELEAVE => {
            if WG_GALLERY_HOVER.replace(-1) != -1 {
                let _ = unsafe { InvalidateRect(Some(h), None, false) };
            }
        }
        WM_LBUTTONUP => {
            let (x, y) = pt();
            gallery_click(h, gallery_hit(h, x, y));
        }
        WM_MOUSEWHEEL => gallery_scroll(h, -((wp.0 >> 16) as u16 as i16 as f32) / 120.0 * sf(120.0)),
        WM_TIMER => {
            let (now, to) = GAL_POS.get();
            let next = now + (to - now) * 0.32;
            let done = (to - next).abs() < 0.7;
            GAL_POS.set((if done { to } else { next }, to));
            if done {
                let _ = unsafe { KillTimer(Some(h), 1) };
            }
            let _ = unsafe { InvalidateRect(Some(h), None, false) };
        }
        WM_KEYDOWN => match wp.0 as u16 {
            0x1B => {
                wg_gallery_show(false);
                let bar = WG_EDIT_BAR.get();
                if !bar.0.is_null() {
                    let _ = unsafe { InvalidateRect(Some(bar), None, false) };
                }
            }
            0x26 => gallery_scroll(h, -sf(80.0)),
            0x28 => gallery_scroll(h, sf(80.0)),
            0x21 => gallery_scroll(h, -sf(360.0)),
            0x22 => gallery_scroll(h, sf(360.0)),
            _ => {}
        },
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    LRESULT(0)
}

fn wg_gallery_show(show: bool) {
    let cur = WG_GALLERY_HWND.get();
    WG_GALLERY_OPEN.set(show);
    if !show {
        if !cur.0.is_null() {
            let _ = unsafe { ShowWindow(cur, SW_HIDE) };
        }
        WG_GALLERY_HOVER.set(-1);
        return;
    }
    GAL_POS.set((0.0, 0.0));
    GAL_NOTE.borrow_mut().clear();
    let wa = super::monitors::target_monitor().work;
    let gw = s(GAL_W).min(wa.right - wa.left - s(24.0));
    let gh = s(620.0).min(wa.bottom - wa.top - s(124.0));
    let gx = wa.left + (wa.right - wa.left - gw) / 2;
    let gy = wa.top + s(108.0);
    let hwnd = if cur.0.is_null() {
        reg_class(WG_GALLERY_CLS, Some(wg_gallery_proc), WNDCLASS_STYLES(0), true);
        let h = unsafe {
            CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, WG_GALLERY_CLS, w!("AetherRS Widget Gallery"), WS_POPUP, gx, gy, gw, gh, None, None, Some(HI.get()), None)
        }
        .unwrap_or_default();
        if !h.0.is_null() {
            let corner: u32 = 2; // DWMWCP_ROUND
            let _ = unsafe {
                windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(
                    h,
                    windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(33),
                    &corner as *const u32 as *const c_void,
                    std::mem::size_of::<u32>() as u32,
                )
            };
            WG_GALLERY_HWND.set(h);
        }
        h
    } else {
        cur
    };
    if !hwnd.0.is_null() {
        let _ = unsafe { SetWindowPos(hwnd, Some(HWND_TOPMOST), gx, gy, gw, gh, SWP_SHOWWINDOW) };
        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
    }
}
