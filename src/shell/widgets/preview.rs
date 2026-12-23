// Offscreen pictures of every widget and the gallery (debug builds): `aetherwidgets.exe --preview <dir> [--light]`.
// Nothing is shown on screen and no user file is written.

pub fn widgets_preview(dir: &str, light: bool) {
    let dir = std::path::Path::new(dir);
    let _ = std::fs::create_dir_all(dir);
    let Some(rt) = RT.borrow().clone() else { return };
    WIDGETS.set(true);
    CPU.set(23.0);
    RAM.set(61.0);
    GPU.set(8.0);
    VOL.set(62);
    HAS_BAT.set(true);
    BAT.set(84);
    clock_update();
    ensure_slot_vecs();
    let tag = if light { "l" } else { "d" };
    let shoot = |name: &str, w: f32, h: f32, draw: &dyn Fn()| {
        let (wi, hi) = (w.ceil() as i32, h.ceil() as i32);
        ensure_mem(wi, hi);
        let br = RECT { left: 0, top: 0, right: wi, bottom: hi };
        if unsafe { rt.BindDC(MEMDC.get(), &br) }.is_err() {
            return;
        }
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        }
        draw();
        let _ = unsafe { rt.EndDraw(None, None) };
        super::notch::preview_save(&dir.join(format!("{tag}-{name}.bmp")), wi, hi);
    };
    for d in BUILTIN_WIDGETS {
        let c = gallery_cards().into_iter().find(|c| c.id == d.id);
        let Some(c) = c else { continue };
        shoot(&format!("w-{}", d.id), c.size.0, c.size.1, &|| {
            let pal = *PALETTE.borrow();
            let mut v = pal.veil;
            v.a = if light { 0.86 } else { 0.80 };
            fill_rr(0.0, 0.0, c.size.0, c.size.1, sf(18.0), v, 1.0);
            widget_draw_id(d.id, PREVIEW_SLOT, WidgetStyle::default(), c.size.0, c.size.1);
        });
    }
    for d in BUILTIN_WIDGETS {
        for &n in sizes_of(d.id) {
            let Some((w, h)) = card_size(d.id, n) else { continue };
            shoot(&format!("s{n}-{}", d.id), sf(w), sf(h), &|| {
                let mut v = PALETTE.borrow().veil;
                v.a = if light { 0.86 } else { 0.80 };
                fill_rr(0.0, 0.0, sf(w), sf(h), sf(18.0), v, 1.0);
                widget_draw_id(d.id, PREVIEW_SLOT, WidgetStyle::default(), sf(w), sf(h));
            });
        }
    }
    let (gw, gh) = (sf(GAL_W), sf(620.0));
    for sec in [0usize, 2, 4, 5, 6] {
        GAL_CAT.set(sec);
        WG_GALLERY_HOVER.set(if sec == 0 { 1 } else { -1 });
        shoot(&format!("gallery{sec}"), gw, gh, &|| gallery_draw(&rt, gw, gh));
    }
}

/// Runs the real add, remove, gallery and layout code with real windows (`aetherwidgets.exe --selftest`). Meant for
/// a separate Win32 desktop. Uses the ini files next to the debug build. Prints one line per check.
pub fn widgets_selftest(pump: &dyn Fn(u64)) -> bool {
    let mut ok = true;
    let mut check = |name: &str, good: bool, note: String| {
        println!("{} {name} {note}", if good { "ok  " } else { "FAIL" });
        ok &= good;
    };
    let shown = || {
        let ids = SLOT_IDS.borrow();
        let pills = PILLS.borrow();
        ids.iter()
            .enumerate()
            .filter_map(|(s, id)| {
                let p = pills[wg_slot_to_pill(s) as usize];
                let vis = !p.h.0.is_null() && unsafe { IsWindowVisible(p.h) }.as_bool();
                id.clone().filter(|_| vis && p.want).map(|id| (id, p.h.0 as isize))
            })
            .collect::<Vec<_>>()
    };
    for d in BUILTIN_WIDGETS {
        let _ = wg_set_enabled(d.id, false);
    }
    pump(100);
    check("all off", shown().is_empty(), format!("{:?}", shown().len()));
    let mut covered = Vec::new();
    for (i, d) in BUILTIN_WIDGETS.iter().enumerate() {
        let before = shown();
        let r = wg_set_enabled(d.id, true);
        pump(20);
        let now = shown();
        let kept = before.iter().all(|b| now.contains(b));
        if r.is_err() || now.len() != i + 1 || !kept {
            check(d.id, false, format!("{r:?} shown {} kept {kept}", now.len()));
        }
        if wg_overlaps(d.id) {
            covered.push(i);
        }
    }
    check("all added one by one", shown().len() == BUILTIN_WIDGETS.len(), format!("first without free space: {:?}", covered.first()));
    widgets_on_clock_tick();
    widgets_on_status_tick();
    widgets_on_sample();
    pump(2500);
    widgets_on_sample();
    widgets_on_second();
    pump(300);
    {
        let e = extra();
        check("data", !e.drives.is_empty() && e.bin.is_some(), format!("drives {} recents {} photo {}x{}", e.drives.len(), e.recents.len(), e.photo.w, e.photo.h));
    }
    // With sources chosen in settings.ini this is a check against the real services (it goes online).
    if !online_source(Feed::News).is_empty() {
        for _ in 0..60 {
            pump(200);
            let e = extra();
            if [e.news.of.is_empty(), e.stocks.of.is_empty(), e.sports.of.is_empty()] == [false; 3] {
                break;
            }
        }
        let e = extra();
        let first = e.news.list.first().map(|s| s.title.clone()).unwrap_or_default();
        check("news", !e.news.list.is_empty(), format!("{} stories, {first:?} at {:?}", e.news.list.len(), e.news.list.first().map(|s| s.at)));
        let q = e.stocks.list.iter().map(|q| format!("{} {} {:+.2}% ({})", q.sym, wl::price_text(q.price), q.pct, q.line.len())).collect::<Vec<_>>();
        check("markets", !q.is_empty(), q.join(", "));
        let g = e.sports.list.iter().take(3).map(|g| format!("{} {}-{} {} {} {}", g.side[0].0, g.side[0].1, g.side[1].1, g.side[1].0, g.state, g.note)).collect::<Vec<_>>();
        check("sports", !e.sports.failed, g.join(", "));
    }
    check("network history", !hist(3).is_empty(), String::new());
    wg_set_edit_mode(true);
    wg_gallery_show(true);
    let g = WG_GALLERY_HWND.get();
    pump(100);
    for hit in [101, 102, 103, 104, 105, 106, 107, 100, 0, 0, 3, 200, 201, 202, 203] {
        gallery_click(g, hit);
        gallery_scroll(g, sf(300.0));
        pump(60);
    }
    check("gallery", unsafe { IsWindowVisible(g) }.as_bool(), GAL_NOTE.borrow().clone());
    let n = shown().len();
    check("preset leaves its own widgets", n == 5, n.to_string());
    gallery_click(g, 300);
    wg_set_edit_mode(false);
    pump(100);
    check("gallery closed", !unsafe { IsWindowVisible(g) }.as_bool(), String::new());
    widgets_load();
    relayout();
    pump(100);
    check("layout survives a reload", shown().len() == n, String::new());
    ok
}
