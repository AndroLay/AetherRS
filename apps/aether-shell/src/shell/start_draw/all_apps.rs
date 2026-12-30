// ---------------------------------------------------------------------------
// Smooth unified scrolling (browser-grade responsive smoothing + momentum)
// ---------------------------------------------------------------------------
static ST_ALL_SCROLL_F: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static ST_ALL_TGT: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static ST_ALL_CLOCK: SyncCell<aether_core::anim::FrameClock> = SyncCell::new(aether_core::anim::FrameClock::new());
static ST_ALL_ANIM_ON: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static ST_WHEEL_LAST: SyncCell<Cell<Option<std::time::Instant>>> = SyncCell::new(Cell::new(None));
static ST_WHEEL_STREAK: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(0));
static ST_FILTER_CACHE: SyncCell<RefCell<(i32, i32, usize, Vec<i32>)>> =
    SyncCell::new(RefCell::new((-1, -1, 0, Vec::new())));

pub fn all_apps_anim_active() -> bool {
    ST_ALL_ANIM_ON.get()
}

fn unified_max_scroll() -> f32 {
    (ST_UNIFIED_TOTAL_H.get() - ST_UNIFIED_VIEW_H.get()).max(0.0)
}

fn all_anim_set(on: bool) {
    let was = ST_ALL_ANIM_ON.get();
    if on && !was {
        ST_ALL_ANIM_ON.set(true);
        ST_ALL_CLOCK.start();
        aether_core::anim::boost_begin();
        aether_core::anim::beat(MSG.get(), T_ALLSCROLL as usize);
    } else if !on && was {
        ST_ALL_ANIM_ON.set(false);
        aether_core::anim::beat_end(MSG.get(), T_ALLSCROLL as usize);
        aether_core::anim::boost_end();
    }
}

pub fn all_scroll_to(t: i32) {
    let max_s = unified_max_scroll();
    let tf = (t as f32).clamp(0.0, max_s);
    ST_ALL_TGT.set(tf);
    if !aether_core::anim::is_enabled() {
        ST_ALL_SCROLL_F.set(tf);
        ST_ALL_SCROLL.set(tf.round() as i32);
        if !PAN.get().0.is_null() {
            let _ = w12_invalidate(PAN.get(), None, false);
        }
        return;
    }
    if (tf - ST_ALL_SCROLL_F.get()).abs() > 0.25 {
        let was_active = ST_ALL_ANIM_ON.get();
        all_anim_set(true);
        if !was_active {
            all_apps_tick();
        }
    }
}

pub fn all_scroll_reset() {
    all_anim_set(false);
    ST_ALL_SCROLL.set(0);
    ST_ALL_SCROLL_F.set(0.0);
    ST_ALL_TGT.set(0.0);
}

pub fn all_apps_tick() {
    let open = PANEL_OPEN.get() == PN_START && ST_Q_LEN.get() == 0 && !PAN.get().0.is_null();
    if !open {
        all_anim_set(false);
        return;
    }
    let dt_s = (ST_ALL_CLOCK.step() / 1000.0).clamp(0.001, 0.05);
    let cur = ST_ALL_SCROLL_F.get();
    let tgt = ST_ALL_TGT.get().clamp(0.0, unified_max_scroll());
    let diff = tgt - cur;
    // Snappy browser-like smoothing (28.0 vs sluggish 16.0) so fast wheel flicks respond immediately.
    let next = if diff.abs() <= 0.5 || !aether_core::anim::is_enabled() {
        tgt
    } else {
        aether_core::anim::exp_smooth(cur, tgt, 28.0, dt_s)
    };
    ST_ALL_SCROLL_F.set(next);
    ST_ALL_SCROLL.set(next.round() as i32);
    if (next - tgt).abs() <= 0.5 {
        ST_ALL_SCROLL_F.set(tgt);
        ST_ALL_SCROLL.set(tgt.round() as i32);
        all_anim_set(false);
    }
    let _ = w12_invalidate(PAN.get(), None, false);
}

pub fn start_wheel(delta: i32) {
    if ST_Q_LEN.get() != 0 || ST_OPEN_FOLDER.get() >= 0 {
        return;
    }
    // Browser-style adaptive wheel acceleration: rapid consecutive flicks accelerate smoothly
    // while single precision notches stay exact.
    let now = std::time::Instant::now();
    let fast = ST_WHEEL_LAST
        .get()
        .is_some_and(|t| now.duration_since(t).as_millis() < 95);
    let streak = if fast {
        ST_WHEEL_STREAK.get().saturating_add(1).min(8)
    } else {
        0
    };
    ST_WHEEL_LAST.set(Some(now));
    ST_WHEEL_STREAK.set(streak);
    let accel_num = match streak {
        0 => 10,
        1..=2 => 14,
        3..=5 => 19,
        _ => 24,
    };
    let base_step = s(56.0);
    let moved = unsafe { MulDiv(delta, base_step * 2 * accel_num / 10, WHEEL_DELTA as i32) };
    let base = if (ST_ALL_TGT.get() - ST_ALL_SCROLL_F.get()).abs() > 0.5 {
        ST_ALL_TGT.get().round() as i32
    } else {
        ST_ALL_SCROLL.get()
    };
    all_scroll_to(base - moved);
}

// ---------------------------------------------------------------------------
// Category & Filter Classification for All Apps
// ---------------------------------------------------------------------------

fn app_matches_filter(rf: StAllAppRef, filter: i32) -> bool {
    if filter == 0 {
        return true;
    }
    st_all_app_with_name(rf, |name| {
        let low = name.to_ascii_lowercase();
        let is_aether = low.contains("aether") || low.starts_with("aether");
        let is_tool = low.contains("manager")
            || low.contains("monitor")
            || low.contains("editor")
            || low.contains("terminal")
            || low.contains("powershell")
            || low.contains("command prompt")
            || low.contains("control panel")
            || low.contains("settings")
            || low.contains("cleanup")
            || low.contains("services")
            || low.contains("scheduler")
            || low.contains("diagnostic")
            || low.contains("firewall")
            || low.contains("registry")
            || low.contains("properties")
            || low.contains("configuration")
            || low.contains("disk")
            || low.contains("volume")
            || low.contains("calculator")
            || low.contains("clock")
            || low.contains("snipping")
            || low.contains("notepad");
        match filter {
            1 => is_aether,
            3 => is_tool,
            2 => !is_aether && !is_tool,
            _ => true,
        }
    })
}

fn app_category_name(name: &str) -> &'static str {
    let low = name.to_ascii_lowercase();
    if low.contains("aether") {
        "AetherRS Apps"
    } else if low.contains("code")
        || low.contains("studio")
        || low.contains("git")
        || low.contains("terminal")
        || low.contains("powershell")
        || low.contains("command prompt")
        || low.contains("python")
        || low.contains("node")
        || low.contains("docker")
        || low.contains("wsl")
    {
        "Development"
    } else if low.contains("chrome")
        || low.contains("edge")
        || low.contains("firefox")
        || low.contains("brave")
        || low.contains("zen")
        || low.contains("opera")
        || low.contains("discord")
        || low.contains("telegram")
        || low.contains("whatsapp")
        || low.contains("slack")
        || low.contains("teams")
        || low.contains("mail")
    {
        "Internet & Communication"
    } else if low.contains("photo")
        || low.contains("media")
        || low.contains("spotify")
        || low.contains("vlc")
        || low.contains("paint")
        || low.contains("camera")
        || low.contains("blender")
        || low.contains("obs")
        || low.contains("music")
        || low.contains("video")
        || low.contains("recorder")
    {
        "Media & Graphics"
    } else if low.contains("manager")
        || low.contains("monitor")
        || low.contains("control panel")
        || low.contains("settings")
        || low.contains("cleanup")
        || low.contains("registry")
        || low.contains("services")
        || low.contains("scheduler")
        || low.contains("firewall")
        || low.contains("diagnostic")
        || low.contains("system")
        || low.contains("security")
    {
        "System & Admin Tools"
    } else {
        "Apps & Utilities"
    }
}

fn filtered_all_indices() -> Vec<i32> {
    let filter = ST_FILTER_MODE.get();
    let gen = ST_IDX_GEN.get();
    let all = ST_ALL_APPS.borrow();
    let len = all.len();
    {
        let cache = ST_FILTER_CACHE.borrow();
        if cache.0 == gen && cache.1 == filter && cache.2 == len {
            return cache.3.clone();
        }
    }
    let mut out = Vec::with_capacity(len);
    for (i, &rf) in all.iter().enumerate() {
        if app_matches_filter(rf, filter) {
            out.push(i as i32);
        }
    }
    *ST_FILTER_CACHE.borrow_mut() = (gen, filter, len, out.clone());
    out
}

fn is_all_row_pinned(all_idx: i32) -> bool {
    let Some(parsing) = st_all_app_parsing_name(all_idx) else {
        return false;
    };
    let ident = crate::features::dock::pins::ident_from_parsing(&parsing);
    let (in_start, _) = crate::features::dock::pins::ident_pin_state(&ident);
    in_start
}

fn toggle_pin_all_row(all_idx: i32) {
    let Some(parsing) = st_all_app_parsing_name(all_idx) else {
        return;
    };
    let ident = crate::features::dock::pins::ident_from_parsing(&parsing);
    crate::features::dock::pins::start_pin_toggle_ident(&ident);
    start_lists_invalidate();
    if !PAN.get().0.is_null() {
        let _ = w12_invalidate(PAN.get(), None, false);
    }
}

// ---------------------------------------------------------------------------
// Click Activation
// ---------------------------------------------------------------------------

pub fn start_activate(id: i32) {
    if ST_POWER.get() != 0 {
        if id == PAN_ID_START_SLEEP {
            start_power_do(1);
        } else if id == PAN_ID_START_RESTART {
            ST_POWER.set(2);
        } else if id == PAN_ID_START_OFF {
            ST_POWER.set(3);
        } else if id == PAN_ID_START_UPD_RESTART {
            ST_POWER.set(5);
        } else if id == PAN_ID_START_UPD_OFF {
            ST_POWER.set(6);
        } else if id == PAN_ID_START_WINDOWS {
            ST_POWER.set(0);
            panel_close();
            crate::to_windows::ask();
        } else if id == PAN_ID_START_YES {
            start_power_do(ST_POWER.get());
        } else if id != PAN_ID_START_PMENU {
            ST_POWER.set(0);
        }
        return;
    }

    // Inline Folder Popup modal intercepts clicks when open.
    if ST_OPEN_FOLDER.get() >= 0 {
        if id == PAN_ID_START_FOLDER_CLOSE || id == PAN_ID_START_DISMISS {
            ST_OPEN_FOLDER.set(-1);
            return;
        }
        if id == PAN_ID_START_FOLDER_RENAME {
            rename_open_folder_interactive();
            return;
        }
        if id == PAN_ID_START_FOLDER_ADD {
            add_item_to_open_folder_interactive();
            return;
        }
        if (PAN_ID_START_FDEL..PAN_ID_START_FDEL + 32).contains(&id) {
            remove_item_from_open_folder((id - PAN_ID_START_FDEL) as usize);
            return;
        }
        if (PAN_ID_START_FITEM..PAN_ID_START_FITEM + 32).contains(&id) {
            let fi = ST_OPEN_FOLDER.get() as usize;
            let ii = (id - PAN_ID_START_FITEM) as usize;
            let name = ST_FOLDERS.borrow().get(fi).and_then(|f| f.items.get(ii)).cloned();
            ST_OPEN_FOLDER.set(-1);
            if let Some(n) = name {
                open_folder_item(&n);
            }
            return;
        }
        if id != PAN_ID_START_FOLDER_BACK {
            ST_OPEN_FOLDER.set(-1);
        }
        return;
    }

    if id == PAN_ID_START_Q_CLEAR {
        start_reset();
        return;
    }
    if id == PAN_ID_START_LOCK {
        panel_close();
        let _ = unsafe { LockWorkStation() };
        return;
    }
    if id == PAN_ID_START_FOOT_EXP {
        panel_close();
        crate::shell::open::open_folder_window(&expand_env_str("%USERPROFILE%"));
        return;
    }
    if id == PAN_ID_START_FOOT_DOCS {
        panel_close();
        crate::shell::open::open_folder_window(&expand_env_str("%USERPROFILE%\\Documents"));
        return;
    }
    if id == PAN_ID_START_FOOT_DL {
        panel_close();
        crate::shell::open::open_folder_window(&expand_env_str("%USERPROFILE%\\Downloads"));
        return;
    }
    if id == PAN_ID_START_FOOT_PIC {
        panel_close();
        crate::shell::open::open_folder_window(&expand_env_str("%USERPROFILE%\\Pictures"));
        return;
    }
    if id == PAN_ID_START_SIDE_COLLAPSE {
        ST_SIDE_COLLAPSED.set(!ST_SIDE_COLLAPSED.get());
        return;
    }
    if (PAN_ID_START_SIDE_TAB..PAN_ID_START_SIDE_TAB + 3).contains(&id) {
        ST_SIDE_TAB.set(id - PAN_ID_START_SIDE_TAB);
        if id - PAN_ID_START_SIDE_TAB == 1 {
            load_notes_cache();
        }
        return;
    }
    if id == PAN_ID_START_PIN_ADD {
        create_folder_interactive();
        return;
    }
    if id == PAN_ID_START_PIN_EXPAND {
        ST_PIN_EXPANDED.set(!ST_PIN_EXPANDED.get());
        return;
    }
    if id == PAN_ID_START_ALL_VIEW {
        all_scroll_to(ST_UNIFIED_ALL_Y.get().round() as i32);
        return;
    }
    if id == PAN_ID_START_HOME {
        all_scroll_to(0);
        return;
    }
    if (PAN_ID_START_VIEW_MODE..PAN_ID_START_VIEW_MODE + 3).contains(&id) {
        ST_VIEW_MODE.set(id - PAN_ID_START_VIEW_MODE);
        return;
    }
    if (PAN_ID_START_FILTER..PAN_ID_START_FILTER + 4).contains(&id) {
        ST_FILTER_MODE.set(id - PAN_ID_START_FILTER);
        return;
    }
    if (PAN_ID_START_FOLDER..PAN_ID_START_FOLDER + 32).contains(&id) {
        ST_OPEN_FOLDER.set(id - PAN_ID_START_FOLDER);
        return;
    }
    if id == PAN_ID_START_NOTE_NEW {
        add_note_interactive();
        return;
    }
    if id == PAN_ID_START_NOTE_OPEN {
        panel_close();
        let path = notes_path();
        if !std::path::Path::new(&path).is_file() {
            let _ = std::fs::write(&path, "");
        }
        if !crate::apps::edit_text(&path) {
            crate::shell::open::shell_open(&path);
        }
        return;
    }
    if (PAN_ID_START_ALPHA..PAN_ID_START_ALPHA + 26).contains(&id) {
        let letter = id - PAN_ID_START_ALPHA;
        let target = char::from(b'A' + letter as u8);
        let filtered = filtered_all_indices();
        let meta = ST_ALL_META.borrow();
        let mut pos = 0usize;
        for (idx_f, &orig_i) in filtered.iter().enumerate() {
            if let Some(m) = meta.get(orig_i as usize) {
                if m.group_ch >= target {
                    pos = idx_f;
                    break;
                }
            }
        }
        drop(meta);
        let row_step = sf(40.0);
        let dst = ST_UNIFIED_ALL_Y.get() + pos as f32 * row_step;
        all_scroll_to(dst.round() as i32);
        return;
    }
    if id >= PAN_ID_START_ALL_MENU && id - PAN_ID_START_ALL_MENU < st_all_len() {
        let idx = id - PAN_ID_START_ALL_MENU;
        let _ = super::start::start_context_menu_for_all_idx(PAN.get(), idx);
        return;
    }
    if id >= PAN_ID_START_ALL_PIN && id - PAN_ID_START_ALL_PIN < st_all_len() {
        toggle_pin_all_row(id - PAN_ID_START_ALL_PIN);
        return;
    }
    if id >= PAN_ID_START_ALL_APP && id - PAN_ID_START_ALL_APP < st_all_len() {
        st_all_app_open(id - PAN_ID_START_ALL_APP);
        return;
    }
    if id == PAN_ID_START_POWER {
        ST_UPDATE_READY.set(aether_core::pe_info::update_reboot_ready());
        ST_POWER.set(1);
        return;
    }
    if id == PAN_ID_START_QL_ADD {
        add_quick_link_interactive();
        return;
    }
    if id == PAN_ID_START_QL_EDIT {
        open_quick_links_editor();
        return;
    }
    if (PAN_ID_START_QL_OPEN..PAN_ID_START_QL_OPEN + 16).contains(&id) {
        let idx = (id - PAN_ID_START_QL_OPEN) as usize;
        let target = ST_QL_ITEMS.borrow().get(idx).map(|it| it.target.clone());
        if let Some(t) = target {
            open_quick_link(&t);
        }
        return;
    }
    if (PAN_ID_START_QL_DEL..PAN_ID_START_QL_DEL + 16).contains(&id) {
        let idx = (id - PAN_ID_START_QL_DEL) as usize;
        remove_quick_link(idx);
        return;
    }
    if id == PAN_ID_START_NL {
        let exe = ST_NL_EXE.borrow().clone();
        if !exe.is_empty() {
            pan_uri(&exe);
        } else {
            pan_uri("ms-settings:mobile-devices");
        }
        return;
    }
    if id == PAN_ID_START_PHONE {
        pan_uri("ms-settings:mobile-devices");
        return;
    }
    if id == PAN_ID_START_GEAR {
        pan_uri("ms-settings:");
        return;
    }
    if id == PAN_ID_START_USER {
        pan_uri("ms-settings:yourinfo");
        return;
    }
    if id >= PAN_ID_START_PIN && id < PAN_ID_START_PIN + MAXAPPS {
        start_pick(id - PAN_ID_START_PIN);
    } else if id >= PAN_ID_START_REC && id < PAN_ID_START_REC + MAXAPPS {
        start_pick(id - PAN_ID_START_REC);
    } else if id == PAN_ID_START_FILES {
        st_open_hit(ST_N_HITS.get());
    } else if id == PAN_ID_START_OPEN {
        st_open_hit(ST_SEL.get());
    } else if id >= PAN_ID_START_RES && id < PAN_ID_START_RES + START_HITS {
        st_open_hit(id - PAN_ID_START_RES);
    }
}

// ---------------------------------------------------------------------------
// Text & Icon Helpers
// ---------------------------------------------------------------------------

fn pt2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn st_layout(text_s: &str, f: Option<&IDWriteTextFormat>, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F, center: bool, clip: bool) {
    let Some(f) = f else { return };
    let Some(dw) = DW.borrow().as_ref().cloned() else { return };
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    let wide = to_wide(&crate::lang::tr(text_s));
    let Ok(lay) = (unsafe { dw.CreateTextLayout(&wide, f, (r - l).max(1.0), (b - t).max(1.0)) }) else { return };
    unsafe {
        let _ = lay.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
        let _ = lay.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
        let align = if center { DWRITE_TEXT_ALIGNMENT_CENTER } else { DWRITE_TEXT_ALIGNMENT_LEADING };
        let _ = lay.SetTextAlignment(align);
    }
    set_color(c, 1.0);
    let opts = if clip { D2D1_DRAW_TEXT_OPTIONS_CLIP } else { D2D1_DRAW_TEXT_OPTIONS_NONE };
    if let Some(br) = BR.borrow().as_ref() {
        unsafe { rt.DrawTextLayout(pt2(l, t), &lay, br, opts) };
    }
}

fn st_text_wrap(text_s: &str, f: &RefCell<Option<IDWriteTextFormat>>, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F) {
    st_layout(text_s, f.borrow().as_ref(), l, t, r, b, c, false, true);
}

fn st_text_wrap_c(text_s: &str, f: &RefCell<Option<IDWriteTextFormat>>, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F) {
    st_layout(text_s, f.borrow().as_ref(), l, t, r, b, c, true, true);
}

/// Borderless pinned app tile at rest; subtle frosted hover fill only on pointer hover (Part D).
fn start_pin_cell(ai: i32, x0: f32, y0: f32, x1: f32, y1: f32, clip_t: f32, clip_b: f32) {
    if y1 <= clip_t || y0 >= clip_b {
        return;
    }
    let p = PALETTE.borrow();
    let dragging_this = ST_PIN_DRAG_ON.get() && ST_PIN_DRAG_AI.get() == ai;
    let drop_target = ST_PIN_DRAG_ON.get() && ST_PIN_DRAG_OVER.get() == ai;
    pan_hover(x0, y0.max(clip_t), x1, y1.min(clip_b), sf(12.0), PAN_ID_START_PIN + ai);
    if drop_target {
        fill_rr(x0, y0, x1, y1, sf(12.0), p.accent_soft, 1.0);
        fill_rr(x0 + sf(1.0), y0 + sf(8.0), x0 + sf(4.5), y1 - sf(8.0), sf(2.0), p.accent, 1.0);
    } else if dragging_this {
        stroke_rr(x0 + sf(1.0), y0 + sf(1.0), x1 - sf(1.0), y1 - sf(1.0), sf(12.0), p.accent, 0.45, sf(1.2));
    }
    let icon_sz = sf(34.0);
    let t = y0 + sf(10.0);
    let cx = (x0 + x1) * 0.5;
    let mut apps = APPS.borrow_mut();
    let app = &mut apps[ai as usize];
    draw_icon_at(&mut app.icon, cx - icon_sz * 0.5, t, icon_sz, if dragging_this { 0.35 } else { 1.0 });
    if !app.wins.is_empty() {
        fill_rr(cx - sf(3.0), t + icon_sz + sf(3.0), cx + sf(3.0), t + icon_sz + sf(6.0), sf(1.5), p.accent, 1.0);
    }
    text(
        &app.name,
        TF_XSC.borrow().as_ref(),
        x0 + sf(3.0),
        t + icon_sz + sf(8.0),
        x1 - sf(3.0),
        y1 - sf(4.0),
        p.text,
        if dragging_this { 0.4 } else { 1.0 },
    );
}

/// Custom 2x2 Pin Folder tile with mini frosted 2x2 icon preview container.
fn start_folder_cell(fi: usize, folder: &PinFolder, x0: f32, y0: f32, x1: f32, y1: f32, clip_t: f32, clip_b: f32) {
    if y1 <= clip_t || y0 >= clip_b {
        return;
    }
    let p = PALETTE.borrow();
    pan_hover(x0, y0.max(clip_t), x1, y1.min(clip_b), sf(12.0), PAN_ID_START_FOLDER + fi as i32);
    let box_sz = sf(44.0);
    let cx = (x0 + x1) * 0.5;
    let bx0 = cx - box_sz * 0.5;
    let by0 = y0 + sf(6.0);
    fill_rr(bx0, by0, bx0 + box_sz, by0 + box_sz, sf(11.0), p.chip, 1.0);
    stroke_rr(bx0, by0, bx0 + box_sz, by0 + box_sz, sf(11.0), p.sep, 1.0, sf(1.0));
    let mini = sf(15.0);
    let pad = sf(5.0);
    let gap = sf(4.0);
    for (k, item) in folder.items.iter().take(4).enumerate() {
        let col = (k % 2) as f32;
        let row = (k / 2) as f32;
        draw_resolved_icon(item, bx0 + pad + col * (mini + gap), by0 + pad + row * (mini + gap), mini, 1.0);
    }
    text(
        crate::lang::keep(&folder.name),
        TF_XSC.borrow().as_ref(),
        x0 + sf(3.0),
        by0 + box_sz + sf(4.0),
        x1 - sf(3.0),
        y1 - sf(3.0),
        p.text,
        1.0,
    );
}

/// A recommended program row with icon, name and status.
fn start_row(ai: i32, id: i32, x0: f32, y0: f32, x1: f32, y1: f32, clip_t: f32, clip_b: f32) {
    if y1 <= clip_t || y0 >= clip_b {
        return;
    }
    let p = PALETTE.borrow();
    pan_hover(x0, y0.max(clip_t), x1, y1.min(clip_b), sf(10.0), id);
    let mut apps = APPS.borrow_mut();
    let app = &mut apps[ai as usize];
    draw_icon_at(&mut app.icon, x0 + sf(10.0), y0 + (y1 - y0 - sf(28.0)) * 0.5, sf(28.0), 1.0);
    let nw = app.wins.len() as i32;
    let sub = if nw > 1 {
        format!("{nw} windows")
    } else if nw == 1 {
        "Running".to_string()
    } else if app.pin >= 0 || app.spin != 0 {
        "Pinned".to_string()
    } else {
        "Recently used".to_string()
    };
    text(&app.name, TF_S.borrow().as_ref(), x0 + sf(46.0), y0 + sf(7.0), x1 - sf(8.0), y0 + sf(25.0), p.text, 1.0);
    text(&sub, TF_SUB.borrow().as_ref(), x0 + sf(46.0), y0 + sf(25.0), x1 - sf(8.0), y1 - sf(5.0), p.sub, 1.0);
}
