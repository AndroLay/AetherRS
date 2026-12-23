// ============================================================================
// Persistence (`widgets.ini`) & Slot Assignment
// ============================================================================

pub fn widgets_ini_path() -> String {
    let dir = DIR.borrow().clone();
    format!("{dir}\\widgets.ini")
}

fn notes_file_path() -> String {
    let dir = DIR.borrow().clone();
    format!("{dir}\\notes.txt")
}

fn read_notes_lines() -> Vec<String> {
    let path = notes_file_path();
    let Ok(meta) = std::fs::metadata(&path) else {
        return Vec::new();
    };
    let sz = meta.len();
    let mt = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    {
        let c = NOTES_CACHE.borrow();
        if c.0 == sz && c.1 == mt && (!c.2.is_empty() || sz == 0) {
            return c.2.clone();
        }
    }
    let lines: Vec<String> = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .take(5)
        .map(|l| l.chars().take(48).collect())
        .collect();
    *NOTES_CACHE.borrow_mut() = (sz, mt, lines.clone());
    lines
}

fn sync_scales_from_board() {
    ensure_slot_vecs();
    let mut sc = [1.0f32; MAX_WIDGET_SLOTS];
    let ids = SLOT_IDS.borrow();
    let board = BOARD.borrow();
    for slot in 0..MAX_WIDGET_SLOTS {
        if let Some(id) = ids[slot].as_deref() {
            if let Some(p) = board.get(id) {
                sc[slot] = WidgetBoard::clamp_scale(p.scale);
            }
        }
    }
    WG_SCALE.set(sc);
}

fn assign_slots() {
    ensure_slot_vecs();
    let wanted: Vec<String> = {
        let board = BOARD.borrow();
        let on = |id: &str, def: bool| board.get(id).map_or(def, |p| p.enabled);
        BUILTIN_WIDGETS
            .iter()
            .filter(|d| d.id != "system" && d.id != "calendar" && on(d.id, d.default_enabled))
            .map(|d| d.id.to_string())
            .chain(board.items.iter().filter(|p| p.enabled && wg_kind(&p.id) != p.id).map(|p| p.id.clone())) // copies
            .chain(EXTERNAL_SPECS.borrow().iter().filter(|e| on(&e.id, true)).map(|e| e.id.clone()))
            .collect()
    };
    {
        let mut ids = SLOT_IDS.borrow_mut();
        ids[0] = Some("system".to_string());
        ids[1] = Some("calendar".to_string());
        // A widget keeps its window: adding or removing one leaves the others alone.
        for s in ids.iter_mut().skip(2) {
            if s.as_ref().is_some_and(|id| !wanted.contains(id)) {
                *s = None;
            }
        }
        for id in &wanted {
            if ids.iter().any(|s| s.as_ref() == Some(id)) {
                continue;
            }
            match ids.iter_mut().skip(2).find(|s| s.is_none()) {
                Some(free) => *free = Some(id.clone()),
                None => break, // every slot is in use; `wg_add` says so before it gets here
            }
        }
    }
    sync_scales_from_board();
}

/// Load `widgets.ini` (migrating legacy `[sistem]`/`[kalender]` entries seamlessly) and sync board config.
pub fn widgets_load() {
    let path = widgets_ini_path();
    let mut board = match std::fs::read_to_string(&path) {
        Ok(text) => WidgetBoard::parse_ini(&text),
        Err(_) => WidgetBoard::new(),
    };
    for def in BUILTIN_WIDGETS {
        board.ensure(def.id, def.default_enabled);
    }
    // Honor [widgets] overrides in settings.ini if present (allows AetherRS Settings toggles to take effect live).
    let settings_path = format!("{}\\settings.ini", DIR.borrow());
    if let Ok(s_text) = std::fs::read_to_string(&settings_path) {
        let mut in_wg = false;
        for raw in s_text.lines() {
            let line = raw.trim();
            if line.starts_with('[') && line.ends_with(']') {
                in_wg = line[1..line.len() - 1].eq_ignore_ascii_case("widgets");
                continue;
            }
            if !in_wg {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let key = k.trim().to_ascii_lowercase();
                let val = v.trim();
                match key.as_str() {
                    "snap" => board.config.snap_to_grid = val != "0",
                    "grid" => {
                        if let Ok(g) = val.parse::<i32>() {
                            board.config.grid_size = g.clamp(8, 64);
                        }
                    }
                    "locked" => board.config.locked = val == "1",
                    _ => {}
                }
            }
        }
    }
    *BOARD.borrow_mut() = board;
    assign_slots();
}

/// Persist the current widget board layout and visual customization to `widgets.ini`.
pub fn widgets_save() {
    let text = BOARD.borrow().format_ini();
    let _ = write_atomic(&widgets_ini_path(), &text);
}

/// Write to a temp file, flush it to disk, then replace the target. A crash mid-write keeps the old layout.
fn write_atomic(path: &str, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = format!("{path}.tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    // std::fs::rename replaces an existing file on Windows (MoveFileExW with MOVEFILE_REPLACE_EXISTING).
    let res = std::fs::rename(&tmp, path);
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

/// Reload widget configuration when `AetherRS.SettingsChanged` fires.
pub fn widgets_on_settings_reload() {
    widgets_load();
    relayout();
    // The weather city or the photo folder may be another one now.
    for f in [Feed::Weather, Feed::Photo, Feed::News, Feed::Stocks, Feed::Sports] {
        if wg_visible(f.widget()) {
            feed_refresh(f);
        }
    }
    for id in ["weather", "worldclock", "news", "stocks", "sports"] {
        invalidate_widget_by_id(id);
    }
}

fn base_size_for_id(id: &str) -> (i32, i32) {
    let picked = BOARD.borrow().get(id).map_or(0, |p| p.size);
    let id = wg_kind(id);
    if let Some((w, h)) = card_size(id, picked) {
        return (s(w), s(h));
    }
    if id == "calendar" {
        return (s(300.0), s(78.0) + cal_rows() * s(26.0));
    }
    if let Some(def) = BUILTIN_WIDGETS.iter().find(|d| d.id == id) {
        let (w, h) = def.size.base_dips();
        return (s(w as f32), s(h as f32));
    }
    if let Some(spec) = EXTERNAL_SPECS.borrow().iter().find(|sp| sp.id == id) {
        let (w, h) = spec.size.base_dips();
        return (s(w as f32), s(h as f32));
    }
    (s(300.0), s(148.0))
}

/// Card sizes a widget can take besides its own: 1 = small, 2 = medium, 3 = large.
pub fn sizes_of(id: &str) -> &'static [u8] {
    match id {
        "cpu" | "memory" | "gpu" => &[1, 2],
        "weather" | "network" | "todo" | "agenda" | "recent" | "notifs" => &[1, 2, 3],
        "news" | "sports" => &[2, 3],
        "stocks" => &[1, 2, 3],
        "photo" | "mini" | "sticky" | "analog" => &[1, 2, 3],
        _ => &[],
    }
}

/// Width and height in DIP for a chosen size; None = the widget's own size.
fn card_size(id: &str, size: u8) -> Option<(f32, f32)> {
    if !sizes_of(id).contains(&size) {
        return None;
    }
    Some(match size {
        1 => (150.0, 150.0),
        2 => (316.0, 150.0),
        _ => (316.0, 316.0),
    })
}

/// Change the size of widget `id` in place; it moves only when it would cover another one.
fn wg_set_size(id: &str, size: u8) {
    if let Some(p) = BOARD.borrow_mut().get_mut(id) {
        p.size = size;
    }
    relayout();
    if wg_overlaps(id) {
        if let Some(p) = BOARD.borrow_mut().get_mut(id) {
            (p.x, p.y) = (NO_POS, NO_POS);
        }
        relayout();
    }
    widgets_save();
    invalidate_widget_by_id(id);
}

fn wg_base(pi: i32) -> (i32, i32) {
    match wg_id_for_pill(pi) {
        Some(id) => base_size_for_id(&id),
        None => (s(300.0), s(148.0)),
    }
}

fn monitor_work_area_for(x: i32, y: i32, w: i32, h: i32) -> SdkRect {
    let c = POINT { x: x + w / 2, y: y + h / 2 };
    let mon = unsafe { MonitorFromPoint(c, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(mon, &mut mi) }.as_bool() {
        SdkRect::new(mi.rcWork.left, mi.rcWork.top, mi.rcWork.right, mi.rcWork.bottom)
    } else {
        SdkRect::new(0, 0, 1920, 1080)
    }
}

fn wg_clamp(p: &mut Pill) {
    let wa = monitor_work_area_for(p.x, p.y, p.w, p.ht);
    let (nx, ny) = WidgetBoard::clamp_to_work_area(p.x, p.y, p.w, p.ht, wa);
    p.x = nx;
    p.y = ny;
}

/// Place all active desktop widgets and lazily create HWNDs only for enabled extra slots.
/// Caller must NOT hold a borrow on `PILLS`.
pub fn widgets_place(sw: i32, sh: i32) {
    pills_ensure();
    assign_slots();
    let master_on = WIDGETS.get();
    let media = PILLS.borrow()[P_MEDIA as usize];

    // Lazily create HWNDs for enabled widget slots (disabled slots keep null HWND -> 0 RAM/handles).
    let mut need_hwnd = Vec::new();
    {
        let ids = SLOT_IDS.borrow();
        let board = BOARD.borrow();
        let pills = PILLS.borrow();
        for slot in 0..MAX_WIDGET_SLOTS {
            let pi = wg_slot_to_pill(slot);
            let enabled = master_on
                && ids[slot]
                    .as_deref()
                    .map_or(false, |id| board.get(id).map_or(true, |pl| pl.enabled));
            if enabled && pills[pi as usize].h.0.is_null() {
                need_hwnd.push(pi);
            }
        }
    }
    if !need_hwnd.is_empty() {
        for pi in need_hwnd {
            let h = create_pill(pi);
            PILLS.borrow_mut()[pi as usize].h = h;
        }
        DESK_Z_DIRTY.set(true);
    }

    // Target monitor origin: the board may live on an extended monitor, so anchor all offsets to it.
    let mon = crate::shell::monitors::target_monitor().monitor;
    let (ox, oy) = (mon.left, mon.top);
    let primary_wa = monitor_work_area_for(ox + sw / 2, oy + sh / 2, 1, 1);
    let mut occupied: Vec<SdkRect> = Vec::new();
    if media.want {
        occupied.push(SdkRect::new(media.x, media.y, media.x + media.w, media.y + media.ht));
    }

    // First pass: register widgets with saved positions so auto-placed widgets never collide with them.
    let ids_snap: Vec<Option<String>> = SLOT_IDS.borrow().clone();
    let board_snap = BOARD.borrow().clone();

    let mut placements: Vec<(usize, bool, i32, i32, i32, i32)> = Vec::with_capacity(MAX_WIDGET_SLOTS);
    for (slot, maybe_id) in ids_snap.iter().enumerate() {
        let Some(id) = maybe_id.as_deref() else {
            placements.push((slot, false, 0, 0, 0, 0));
            continue;
        };
        let pl = board_snap.get(id);
        let enabled = master_on && pl.map_or(true, |p| p.enabled);
        let sc = pl.map_or(1.0, |p| WidgetBoard::clamp_scale(p.scale));
        let (bw, bh) = base_size_for_id(id);
        let w = (bw as f32 * sc).round() as i32;
        let h = (bh as f32 * sc).round() as i32;
        let (x, y) = match pl {
            Some(p) if p.x != NO_POS && p.y != NO_POS => (p.x, p.y),
            _ => (NO_POS, NO_POS),
        };
        if enabled && x != NO_POS {
            let wa = monitor_work_area_for(x, y, w, h);
            let (cx, cy) = WidgetBoard::clamp_to_work_area(x, y, w, h, wa);
            occupied.push(SdkRect::new(cx, cy, cx + w, cy + h));
            placements.push((slot, true, cx, cy, w, h));
        } else {
            placements.push((slot, enabled, x, y, w, h));
        }
    }

    // Second pass: compute clean default / auto-placed coordinates for widgets with NO_POS.
    for item in &mut placements {
        let (slot, enabled, x, y, w, h) = *item;
        if !enabled || x != NO_POS {
            continue;
        }
        let id = ids_snap[slot].as_deref().unwrap_or("");
        let (nx, ny) = if id == "system" {
            let tx = ox + sw - s(22.0) - w;
            let ty = if media.want { media.y + media.ht + s(12.0) } else { oy + s(22.0) };
            WidgetBoard::clamp_to_work_area(tx, ty, w, h, primary_wa)
        } else if id == "calendar" {
            let tx = ox + s(22.0);
            let ty = oy + (sh as f32 * 0.40) as i32;
            WidgetBoard::clamp_to_work_area(tx, ty, w, h, primary_wa)
        } else {
            board_snap.auto_place(w, h, primary_wa, &occupied, s(22.0), s(14.0))
        };
        occupied.push(SdkRect::new(nx, ny, nx + w, ny + h));
        item.2 = nx;
        item.3 = ny;
    }

    let mut v = PILLS.borrow_mut();
    for (slot, enabled, x, y, w, h) in placements {
        let pi = wg_slot_to_pill(slot) as usize;
        v[pi].want = enabled;
        if enabled {
            v[pi].x = x;
            v[pi].y = y;
            v[pi].w = w;
            v[pi].ht = h;
            wg_clamp(&mut v[pi]);
        }
    }
}


