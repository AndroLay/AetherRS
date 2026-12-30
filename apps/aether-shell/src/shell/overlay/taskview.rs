// ---------------------------------------------------------------- Task View

/// works out the layout of Task View's window and desktop cards again.
fn tv_relayout() {
    if OV_MODE.get() != OV_TV {
        return;
    }
    ov_unthumb();
    vd_scan();
    ov_collect();
    let rc = OV_RC.get();
    let wi = rc.right - rc.left;
    let hi = rc.bottom - rc.top;
    let cnt = VD_COUNT.get();
    let nd = if cnt < VD_MAX { cnt + 1 } else { cnt };
    let gap = s(16.0);
    let max_cw = ((wi - s(80.0) - (nd - 1).max(0) * gap) / nd.max(1)).clamp(s(132.0), s(212.0));
    let cw = max_cw;
    let ih = ((cw - s(12.0)) as f32 * hi as f32 / wi.max(1) as f32) as i32;
    let ch = ih + s(6.0) + s(30.0);
    let mut x = (wi - (nd * cw + (nd - 1) * gap)) / 2;
    let y = s(24.0);
    {
        let mut dk = OV_DK.borrow_mut();
        for r in dk.iter_mut() {
            *r = ov_rc(0, 0, 0, 0); // SetRectEmpty
        }
        for k in 0..nd.max(0) as usize {
            dk[k] = ov_rc(x, y, x + cw, y + ch);
            x += cw + gap;
        }
    }
    let top = (y + ch + s(34.0)) as f32;
    let side = sf(56.0);
    let bottom = sf(48.0);
    let (gw, gh) = ov_layout(wi as f32 - 2.0 * side, hi as f32 - top - bottom, sf(240.0));
    ov_offset(
        ((wi as f32 - gw) / 2.0) as i32,
        (top + (hi as f32 - top - bottom - gh) / 2.0) as i32,
    );
    let n = OV_ITEMS.borrow().len() as i32;
    if OV_SEL.get() >= n {
        OV_SEL.set(n - 1);
    }
    OV_HOT.set(-1);
    ov_thumbs();
    ov_render();
}

/// opens Task View on the active window's screen.
fn tv_open() {
    crate::features::desktop::menu::desk_menu_close();
    panel_close();
    if OV_MODE.get() == OV_SWITCH {
        ov_close();
        at_reset_sticky(); // Win+Tab closes a sticky Alt+Tab panel: its state is reset too
    }
    if OV_MODE.get() == OV_TV {
        if TV_PHASE.get() == 2 {
            // Re-open smoothly mid-exit animation!
            TV_PHASE.set(1);
            TV_ANIM_FROM.set(TV_ANIM_P.get());
            TV_ANIM_T0.set(Some(Instant::now()));
            TV_CLOSE_ACTIVATE.set(None);
            tv_anim_kick();
        }
        return;
    }
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let fg = unsafe { GetForegroundWindow() };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY), &mut mi);
    }
    OV_RC.set(mi.rcMonitor);
    OV_MODE.set(OV_TV);
    OV_SEL.set(0);
    OV_HOT.set(-1);
    OV_DK_HOT.set(-1);
    let anim_on = aether_core::anim::is_enabled();
    TV_PHASE.set(if anim_on { 1 } else { 0 });
    TV_ANIM_FROM.set(0.0);
    TV_ANIM_P.set(if anim_on { 0.0 } else { 1.0 });
    TV_ANIM_T0.set(anim_on.then(Instant::now));
    TV_CLOSE_ACTIVATE.set(None);
    TV_SW_T0.set(None);
    TV_SW_DIR.set(0);

    let bg = ov_make_wnd(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE);
    let ui = ov_make_wnd(WS_EX_LAYERED);
    let th = ov_make_wnd(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE);
    OV_BG.set(bg);
    OV_UI.set(ui);
    OV_TH.set(th);
    if ui.0.is_null() || th.0.is_null() {
        ov_close();
        return;
    }
    let desk = tv_desktop_source();
    let mut bg_th: isize = 0;
    if !bg.0.is_null() && !desk.0.is_null() {
        if let Ok(v) = unsafe { DwmRegisterThumbnail(bg, desk) } {
            bg_th = v;
        }
    }
    OV_BG_TH.set(bg_th);
    if bg_th != 0 {
        let mut ds = RECT::default();
        let _ = unsafe { GetWindowRect(desk, &mut ds) };
        let rc = OV_RC.get();
        let src = ov_rc(rc.left - ds.left, rc.top - ds.top, rc.right - ds.left, rc.bottom - ds.top);
        let dst = ov_rc(0, 0, rc.right - rc.left, rc.bottom - rc.top);
        ov_thumb_props_alpha(bg_th, dst, Some(&src), false, true, if anim_on { 0 } else { 255 });
    }
    if !bg.0.is_null() {
        let _ = unsafe { ShowWindow(bg, SW_SHOWNA) };
    }
    tv_relayout();
    unsafe {
        let _ = ShowWindow(ui, SW_SHOW);
        let _ = ShowWindow(th, SW_SHOWNA);
        let _ = SetForegroundWindow(ui); // Esc, arrows, Enter
        let _ = SetWindowPos(th, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        if !bg.0.is_null() {
            let _ = SetWindowPos(bg, Some(ui), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
    if anim_on {
        tv_anim_kick();
    }
}

fn tv_finish_close(activate: Option<HWND>) {
    ov_close();
    match activate {
        Some(a) if !a.0.is_null() && unsafe { IsWindow(Some(a)) }.as_bool() => activate_window(a),
        _ => {
            let tk = TK_MSG.get();
            if !tk.0.is_null() {
                unsafe { SetTimer(Some(tk), TKT_FOCUS as usize, 30, None) };
            }
        }
    }
}

/// closes the overlay with a smooth transition; the focus goes to `activate`, if any.
fn tv_close(activate: Option<HWND>) {
    if OV_MODE.get() != OV_TV {
        return;
    }
    if !aether_core::anim::is_enabled() {
        tv_finish_close(activate);
        return;
    }
    if TV_PHASE.get() == 2 {
        if activate.is_some() {
            TV_CLOSE_ACTIVATE.set(activate);
        }
        return;
    }
    TV_PHASE.set(2);
    TV_ANIM_FROM.set(TV_ANIM_P.get());
    TV_ANIM_T0.set(Some(Instant::now()));
    TV_CLOSE_ACTIVATE.set(activate);
    tv_anim_kick();
}

/// opens or closes Task View (from core_c3 on Win+Tab, or a gesture).
pub fn tv_toggle() {
    if !SHELL_MODE.get() || TK_MSG.get().0.is_null() {
        return;
    }
    if OV_MODE.get() == OV_TV {
        tv_close(None);
    } else {
        tv_open();
    }
}

/// Is Task View open?
pub fn tv_is_open() -> bool {
    OV_MODE.get() == OV_TV
}

/// The overlay's mode (`OV_NONE` / `OV_SWITCH` / `OV_TV`); read by the diagnosis.
pub fn ov_mode() -> i32 {
    OV_MODE.get()
}

/// the window card at (x, y), and whether the point is on its X button.
fn ov_hit_item(x: i32, y: i32) -> (i32, bool) {
    let items = OV_ITEMS.borrow();
    for (i, it) in items.iter().enumerate() {
        if !ov_pt_in(&it.card, x, y) {
            continue;
        }
        if OV_MODE.get() == OV_SWITCH {
            let hit = sw_x_rects(it).into_iter().find(|(_, r)| ov_pt_in(r, x, y)).map(|(k, _)| k as i32);
            OV_HOT_M.set(hit.unwrap_or(-1));
            return (i as i32, hit.is_some());
        }
        let xr = ov_close_rect(&it.card);
        let on_x = OV_MODE.get() == OV_TV && ov_pt_in(&xr, x, y);
        return (i as i32, on_x);
    }
    OV_HOT_M.set(-1);
    (-1, false)
}

/// The group member under Alt+Tab's X button (-1 = none); `OV_HOT_M_DRAWN` = the value that was drawn last.
static OV_HOT_M: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
static OV_HOT_M_DRAWN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

/// Alt+Tab's X button at the right end of a card's title. In a group card every member has its own X.
fn sw_x_rects(it: &OvItem) -> Vec<(usize, RECT)> {
    let c = it.card;
    match ALT_STYLE.get() {
        alt::STYLE_PREVIEWS => {}
        alt::STYLE_ICONS => return Vec::new(), // an icon stands for the whole app
        // Which of its windows would it close? Each of them has a card of its own with an x.
        _ if it.gn > 0 => return Vec::new(),
        style => {
            let sz = s(24.0);
            let mid = if style == alt::STYLE_LIST { (c.top + c.bottom) / 2 } else { (c.top + it.thumb.top) / 2 };
            let right = c.right - s(8.0);
            return vec![(0, ov_rc(right - sz, mid - sz / 2, right, mid + sz / 2))];
        }
    }
    let top = c.top + s(5.0);
    let bot = (it.thumb.top - s(3.0)).max(top + s(16.0));
    let sz = (bot - top).min(s(26.0));
    let n = (it.gn as i32).max(1);
    let seg = (c.right - c.left) / n;
    (0..n)
        .map(|k| {
            let right = c.left + seg * (k + 1) - s(4.0);
            let mid = (top + bot) / 2;
            (k as usize, ov_rc(right - sz, mid - sz / 2, right, mid + sz / 2))
        })
        .collect()
}

/// Closes a window (member `k` of card `i`) from Alt+Tab without closing the panel; the other cards are arranged
/// again.
fn sw_close_member(i: i32, k: i32) {
    let Some(it) = OV_ITEMS.borrow().get(i.max(0) as usize).copied() else { return };
    let k = k.max(0) as usize;
    let h = if it.gn > 0 { it.gh[k.min(it.gn as usize - 1)] } else { it.h };
    if !super::other_windows::close(h) {
        return;
    }
    crate::features::snap::groups::snap_on_window_closed(h);
    // Release the thumbnails of the cards concerned, then remove `h` from its own card and from its snap group.
    {
        let mut items = OV_ITEMS.borrow_mut();
        let mut updated: Vec<OvItem> = Vec::with_capacity(items.len());
        for mut item in items.drain(..) {
            if item.gn > 0 {
                let members: Vec<(HWND, [f32; 4])> = (0..item.gn as usize)
                    .filter(|&m| item.gh[m] != h)
                    .map(|m| (item.gh[m], item.gf[m]))
                    .collect();
                if members.len() != item.gn as usize {
                    for t in std::iter::once(item.th).chain(item.gth.iter().copied()) {
                        if t != 0 {
                            let _ = unsafe { DwmUnregisterThumbnail(t) };
                        }
                    }
                    item.th = 0;
                    item.gth = [0; 4];
                    if members.len() >= 2 {
                        item.gh = [HWND(std::ptr::null_mut()); 4];
                        item.gf = [[0.0; 4]; 4];
                        for (idx_m, (mh, mf)) in members.iter().enumerate() {
                            item.gh[idx_m] = *mh;
                            item.gf[idx_m] = *mf;
                        }
                        item.gn = members.len() as u8;
                        item.h = item.gh[0];
                        if let Some(mm) = SW_MEMBERS.borrow().iter().find(|m| m.h == item.h) {
                            item.title = mm.title;
                            item.app = mm.app;
                        }
                        updated.push(item);
                    }
                    // If group dropped to <2 members, drop the redundant group card (individual window card remains).
                } else {
                    updated.push(item);
                }
            } else if item.h == h {
                if item.th != 0 {
                    let _ = unsafe { DwmUnregisterThumbnail(item.th) };
                }
            } else {
                updated.push(item);
            }
        }
        *items = updated;
    }
    let n = OV_ITEMS.borrow().len() as i32;
    if n == 0 {
        ov_close();
        at_reset_sticky();
        at_reset_active();
        return;
    }
    if OV_SEL.get() >= n {
        OV_SEL.set(n - 1);
    }
    OV_HOT.set(-1);
    OV_HOT_M.set(-1);
    sw_relayout();
}

/// Arranges the visible Alt+Tab panel again (after a card was closed).
fn sw_relayout() {
    let ui = OV_UI.get();
    let th = OV_TH.get();
    let Some(first) = OV_ITEMS.borrow().first().map(|it| it.h) else { return };
    // Release the old thumbnails; the cards move.
    {
        let mut items = OV_ITEMS.borrow_mut();
        for it in items.iter_mut() {
            for t in std::iter::once(&mut it.th).chain(it.gth.iter_mut()) {
                if *t != 0 {
                    let _ = unsafe { DwmUnregisterThumbnail(*t) };
                    *t = 0;
                }
            }
        }
    }
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(first, MONITOR_DEFAULTTOPRIMARY), &mut mi);
    }
    let m = mi.rcMonitor;
    SW_ROLL.set(None);
    SW_POS.set(OV_SEL.get().max(0) as f32);
    let old = OV_RC.get();
    let rc = sw_panel_rect(m);
    OV_RC.set(rc);
    if old.right - old.left != rc.right - rc.left || old.bottom - old.top != rc.bottom - rc.top {
        // The old blur has the wrong size now; the panel uses an opaque color instead.
        sw_blur_drop();
    }
    if !th.0.is_null() {
        unsafe {
            let _ = SetWindowPos(th, Some(HWND_TOPMOST), rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOACTIVATE);
        }
    }
    if ui.0.is_null() {
        return;
    }
    if ALT_STYLE.get() != alt::STYLE_PREVIEWS {
        ov_thumbs();
    }
    ov_render();
    ov_thumbs();
    sw_thumb_alpha(SW_ALPHA.get());
}

/// the desktop card (0..=VD_MAX) at (x, y), and whether the point is on its X button.
fn ov_hit_desk(x: i32, y: i32) -> (i32, bool) {
    if OV_MODE.get() != OV_TV {
        return (-1, false);
    }
    let dk = OV_DK.borrow();
    for k in 0..=(VD_MAX as usize) {
        if ov_rc_empty(&dk[k]) || !ov_pt_in(&dk[k], x, y) {
            continue;
        }
        let r = dk[k];
        let xr = ov_rc(r.right - s(28.0), r.bottom - s(28.0), r.right - s(2.0), r.bottom - s(2.0));
        let cnt = VD_COUNT.get();
        let on_x = (k as i32) < cnt && cnt > 1 && ov_pt_in(&xr, x, y);
        return (k as i32, on_x);
    }
    (-1, false)
}

/// The window of card `i` (null when there is none).
fn ov_item_h(i: i32) -> HWND {
    if i < 0 {
        return ov_null();
    }
    let items = OV_ITEMS.borrow();
    match items.get(i as usize) {
        Some(it) => it.h,
        None => ov_null(),
    }
}

/// Asks a card's window to close and plans a new layout of Task View (350 ms).
fn ov_post_close(h: HWND) {
    if !super::other_windows::close(h) {
        return;
    }
    unsafe {
        SetTimer(Some(TK_MSG.get()), TKT_TVREBUILD as usize, 350, None);
    }
}

/// a window card's right-click menu (move to another desktop, or close the window).
fn tv_menu(i: i32, pt: POINT) {
    let h = ov_item_h(i);
    let Ok(m) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    let Ok(sub) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    let cnt = VD_COUNT.get();
    let cur = VD_CUR.get();
    for k in 0..cnt {
        if k == cur {
            continue;
        }
        let t = to_wide_z(&format!("Desktop {}", k + 1));
        let _ = unsafe { crate::lang::AppendMenuW(sub, MF_STRING, (100 + k) as usize, pcw(&t)) };
    }
    if cnt < VD_MAX {
        let t = to_wide_z("New desktop");
        let _ = unsafe { crate::lang::AppendMenuW(sub, MF_STRING, (100 + cnt) as usize, pcw(&t)) };
    }
    let t_pindah = to_wide_z("Move to");
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_POPUP, sub.0 as usize, pcw(&t_pindah)) };
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
    let close_text = to_wide_z("Close window");
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_STRING, 1, pcw(&close_text)) };
    let c = track_menu(m, OV_UI.get(), pt, false);
    let _ = unsafe { DestroyMenu(m) };
    if OV_MODE.get() != OV_TV {
        return;
    }
    if c == 1 {
        ov_post_close(h);
    } else if c >= 100 {
        vd_move(h, c - 100);
        let _ = unsafe { KillTimer(Some(TK_MSG.get()), TKT_FOCUS as usize) };
        tv_relayout();
    }
}

/// mouse messages of the overlay's UI window; (`x`, `y`) are window coordinates.
fn ov_mouse(m: u32, x: i32, y: i32) {
    let (hi, ix) = ov_hit_item(x, y);
    let (hd, dx) = ov_hit_desk(x, y);
    if m == WM_LBUTTONDBLCLK && OV_MODE.get() == OV_TV && hd >= 0 && hd < VD_COUNT.get() && !dx {
        tv_rename_start(hd);
        return;
    }
    if m == WM_LBUTTONDOWN {
        if OV_MODE.get() == OV_TV && TV_RENAME_IDX.get() >= 0 && hd != TV_RENAME_IDX.get() {
            tv_rename_commit();
        }
        if OV_MODE.get() == OV_TV && hi >= 0 && !ix {
            TV_DRAG_ITEM.set(hi);
            TV_DRAG_ON.set(false);
            TV_DRAG_PT0.set(POINT { x, y });
            TV_DRAG_CUR.set(POINT { x, y });
            unsafe { SetCapture(OV_UI.get()) };
        }
        return;
    }
    if m == WM_MOUSEMOVE {
        if !OV_TRACK.get() {
            let mut t = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: OV_UI.get(),
                dwHoverTime: 0,
            };
            OV_TRACK.set(unsafe { TrackMouseEvent(&mut t) }.is_ok());
        }
        if OV_MODE.get() == OV_TV && TV_DRAG_ITEM.get() >= 0 {
            let p0 = TV_DRAG_PT0.get();
            TV_DRAG_CUR.set(POINT { x, y });
            if !TV_DRAG_ON.get() && ((x - p0.x).abs() >= s(6.0) || (y - p0.y).abs() >= s(6.0)) {
                TV_DRAG_ON.set(true);
                tv_bring_drag_thumb_top(TV_DRAG_ITEM.get());
            }
            if TV_DRAG_ON.get() {
                OV_DK_HOT.set(hd);
                tv_sync_thumbs();
                ov_render();
                return;
            }
        }
        if hi != OV_HOT.get()
            || ix != OV_HOT_X.get()
            || hd != OV_DK_HOT.get()
            || dx != OV_DK_HOT_X.get()
            || OV_HOT_M.get() != OV_HOT_M_DRAWN.get()
        {
            OV_HOT_M_DRAWN.set(OV_HOT_M.get());
            OV_HOT.set(hi);
            OV_HOT_X.set(ix);
            OV_DK_HOT.set(hd);
            OV_DK_HOT_X.set(dx);
            // A reel would roll away under the pointer, so there hovering only marks the card.
            if OV_MODE.get() == OV_SWITCH && hi >= 0 && hi != OV_SEL.get() && !alt::scrolls(ALT_STYLE.get()) {
                OV_SEL.set(hi);
                SW_GLIDE.set(None); // hovering moves the highlight at once, without animation
                ov_acc_sel_changed();
            }
            ov_render();
        }
        return;
    }
    if m == WM_LBUTTONUP {
        if OV_MODE.get() == OV_TV && TV_DRAG_ITEM.get() >= 0 {
            let drag_idx = TV_DRAG_ITEM.get();
            let was_drag = TV_DRAG_ON.get();
            TV_DRAG_ITEM.set(-1);
            TV_DRAG_ON.set(false);
            let _ = unsafe { ReleaseCapture() };
            if was_drag {
                let target_h = ov_item_h(drag_idx);
                if hd >= 0 && !target_h.0.is_null() && hd != VD_CUR.get() {
                    // Move window to target desktop (or auto-create when dropped on + New desktop)
                    // while preserving its exact rect, monitor, DPI, and maximized/normal state.
                    vd_move(target_h, hd);
                    let _ = unsafe { KillTimer(Some(TK_MSG.get()), TKT_FOCUS as usize) };
                    tv_relayout();
                } else {
                    tv_sync_thumbs();
                    ov_render();
                }
                return;
            }
        }
        if OV_MODE.get() == OV_SWITCH {
            if hi >= 0 && ix {
                sw_close_member(hi, OV_HOT_M.get());
                return;
            }
            if hi >= 0 {
                OV_SEL.set(hi);
                at_reset_active();
                sw_commit(0);
            }
            return;
        }
        if hi >= 0 && ix {
            ov_post_close(ov_item_h(hi));
            return;
        }
        if hi >= 0 {
            tv_close(Some(ov_item_h(hi)));
            return;
        }
        if hd >= 0 && dx {
            vd_close(hd);
            tv_relayout();
            return;
        }
        if hd >= 0 && hd == VD_COUNT.get() {
            vd_new(false);
            tv_relayout();
            return;
        }
        if hd >= 0 {
            let old_d = VD_CUR.get();
            if hd != old_d {
                vd_go(hd, false);
                if aether_core::anim::is_enabled() {
                    TV_SW_DIR.set(if hd > old_d { 1 } else { -1 });
                    TV_SW_T0.set(Some(Instant::now()));
                }
                tv_relayout();
                if aether_core::anim::is_enabled() {
                    tv_anim_kick();
                }
            }
            return;
        }
        tv_close(None);
        return;
    }
    if m == WM_MBUTTONUP && OV_MODE.get() == OV_TV && hi >= 0 {
        ov_post_close(ov_item_h(hi));
        return;
    }
    if m == WM_RBUTTONUP && OV_MODE.get() == OV_TV {
        let rc = OV_RC.get();
        let pt = POINT { x: x + rc.left, y: y + rc.top };
        if hi >= 0 {
            tv_menu(hi, pt);
        } else if hd >= 0 && hd < VD_COUNT.get() {
            tv_desk_menu(hd, pt);
        }
    }
}

/// Right-click menu on a Virtual Desktop card in Task View (Rename / Close).
fn tv_desk_menu(desk_idx: i32, pt: POINT) {
    let Ok(m) = (unsafe { CreatePopupMenu() }) else { return };
    sync_popup_menu_theme(!LIGHT.get());
    let cnt = VD_COUNT.get();
    let cmd = unsafe {
        let _ = crate::lang::AppendMenuW(m, MF_STRING, 1, w!("Rename desktop..."));
        if cnt > 1 {
            let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = crate::lang::AppendMenuW(m, MF_STRING, 2, w!("Close desktop"));
        }
        let c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, None, OV_UI.get(), None).0;
        let _ = DestroyMenu(m);
        c
    };
    if cmd == 1 {
        tv_rename_start(desk_idx);
    } else if cmd == 2 && cnt > 1 {
        vd_close(desk_idx);
        tv_relayout();
    }
}

/// keys in Task View's UI window (Esc, arrows, Tab, Enter, Space, Delete, F2 inline rename).
fn tv_key(vk: u16) {
    if OV_MODE.get() != OV_TV {
        return;
    }
    if TV_RENAME_IDX.get() >= 0 {
        if vk == VK_RETURN.0 {
            tv_rename_commit();
        } else if vk == VK_ESCAPE.0 {
            tv_rename_cancel();
        } else {
            let mut buf = TV_RENAME_BUF.borrow_mut();
            if crate::text_edit::key("tv-rename", &mut buf, vk, 48) {
                drop(buf);
                ov_render();
            }
        }
        return;
    }
    if vk == VK_F2.0 {
        tv_rename_start(VD_CUR.get());
        return;
    }
    if vk == VK_ESCAPE.0 {
        if TV_DRAG_ON.get() || TV_DRAG_ITEM.get() >= 0 {
            TV_DRAG_ITEM.set(-1);
            TV_DRAG_ON.set(false);
            let _ = unsafe { ReleaseCapture() };
            tv_sync_thumbs();
            ov_render();
            return;
        }
        tv_close(None);
        return;
    }
    let n = OV_ITEMS.borrow().len() as i32;
    if n == 0 {
        return;
    }
    let sel = OV_SEL.get();
    if vk == VK_RIGHT.0 || vk == VK_DOWN.0 || vk == VK_TAB.0 {
        OV_SEL.set((sel + 1) % n);
        ov_render();
    } else if vk == VK_LEFT.0 || vk == VK_UP.0 {
        OV_SEL.set((sel - 1 + n) % n);
        ov_render();
    } else if (vk == VK_RETURN.0 || vk == VK_SPACE.0) && sel >= 0 {
        tv_close(Some(ov_item_h(sel)));
    } else if vk == VK_DELETE.0 && sel >= 0 {
        ov_post_close(ov_item_h(sel));
    }
}

/// task messages (WM_W12_TASK), handled on the UI thread.
fn tk_task(k: i32, lp: isize) {
    match k {
        TK_SW_STEP if lp == SW_VSTEP_UP => sw_vstep(false),
        TK_SW_STEP if lp == SW_VSTEP_DOWN => sw_vstep(true),
        TK_SW_STEP => sw_step(if lp > 0 { 1 } else { -1 }, lp == 1 || lp == -1),
        TK_SW_COMMIT => sw_commit(lp as usize),
        TK_SW_CANCEL => {
            if OV_MODE.get() == OV_SWITCH {
                ov_close();
            }
        }
        TK_TASKVIEW => {
            if lp == 0 {
                tv_toggle();
            } else if lp == 1 {
                tv_open();
            } else if tv_is_open() {
                tv_close(None);
            }
        }
        TK_DESK_GO => {
            let old_d = VD_CUR.get();
            let n = w12_vd_step(old_d, VD_COUNT.get(), lp as i32);
            if tv_is_open() {
                if n != old_d {
                    vd_go(n, false);
                    if aether_core::anim::is_enabled() {
                        TV_SW_DIR.set(if n > old_d { 1 } else { -1 });
                        TV_SW_T0.set(Some(Instant::now()));
                    }
                    tv_relayout();
                    if aether_core::anim::is_enabled() {
                        tv_anim_kick();
                    }
                }
            } else if n != old_d {
                vd_go(n, true);
            } else {
                vd_hud();
            }
        }
        TK_DESK_NEW => {
            if tv_is_open() {
                vd_new(false);
                tv_relayout();
            } else {
                vd_new(true);
            }
        }
        TK_DESK_CLOSE => {
            if VD_COUNT.get() > 1 {
                vd_close(VD_CUR.get());
                if tv_is_open() {
                    tv_relayout();
                }
            }
        }
        TK_MOVE_WIN => {
            let fg = unsafe { GetForegroundWindow() };
            if fg.0.is_null() || !is_task_window(fg) {
                return;
            }
            let mut n = VD_CUR.get() + lp as i32;
            if n < 0 {
                return;
            }
            if n >= VD_COUNT.get() {
                if VD_COUNT.get() >= VD_MAX {
                    return;
                }
                n = VD_COUNT.get();
            }
            vd_move(fg, n);
            vd_go(n, true);
        }
        TK_GEST_UP => tv_open(),
        TK_GEST_DOWN => {
            if tv_is_open() {
                tv_close(None);
            } else {
                let _ = unsafe {
                    PostMessageW(Some(MSG.get()), WM_W12_SHELLKEY, WPARAM('D' as usize), LPARAM(0))
                };
            }
        }
        TK_VD_MOVE_TO => {
            for (h, d) in crate::features::windows_compat::virtual_desktops::drain_moves() {
                vd_move(h, d);
            }
        }
        _ => {}
    }
}

/// Sends a task message (WM_W12_TASK) to the hidden message window; safe from the hook's thread.
pub(crate) fn tk_post(k: i32, lp: isize) {
    let _ = unsafe { PostMessageW(Some(TK_MSG.get()), WM_W12_TASK, WPARAM(k as usize), LPARAM(lp)) };
}

