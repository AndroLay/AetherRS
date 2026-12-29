fn studio_hit_at(x_px: i32, y_px: i32) -> Option<StudioHit> {
    let k = sf(1.0).max(0.5);
    let (x, y) = (x_px as f32 / k, y_px as f32 / k);
    let st = STUDIO.borrow();
    st.hits.iter().rev().find(|(r, _)| studio_in_rect(*r, x, y)).map(|(_, h)| h.clone())
}

fn studio_point_in_panels(x_px: i32, y_px: i32) -> bool {
    let Some(mon) = STAGE.borrow().as_ref().map(|s| s.mon) else { return false };
    let k = sf(1.0).max(0.5);
    let lay = studio_layout_now((mon.right - mon.left) as f32 / k, (mon.bottom - mon.top) as f32 / k);
    let (x, y) = (x_px as f32 / k, y_px as f32 / k);
    studio_in_rect(lay.top, x, y) || studio_in_rect(lay.left, x, y) || studio_in_rect(lay.right, x, y) || studio_in_rect(lay.footer, x, y)
}

fn studio_scroll_at(x_px: i32, y_px: i32, delta_dip: f32) -> bool {
    let Some(mon) = STAGE.borrow().as_ref().map(|s| s.mon) else { return false };
    let k = sf(1.0).max(0.5);
    let lay = studio_layout_now((mon.right - mon.left) as f32 / k, (mon.bottom - mon.top) as f32 / k);
    let (x, y) = (x_px as f32 / k, y_px as f32 / k);
    let mut st = STUDIO.borrow_mut();
    if studio_in_rect(lay.left, x, y) {
        let next = (st.left_scroll + delta_dip).clamp(0.0, st.left_max);
        if (next - st.left_scroll).abs() > 0.1 {
            st.left_scroll = next;
            drop(st);
            studio_repaint();
        }
        return true;
    }
    if studio_in_rect(lay.right, x, y) {
        let next = (st.right_scroll + delta_dip).clamp(0.0, st.right_max);
        if (next - st.right_scroll).abs() > 0.1 {
            st.right_scroll = next;
            drop(st);
            studio_repaint();
        }
        return true;
    }
    false
}

/// Apply a property mutation to the currently selected desktop widget cleanly with Undo support.
fn studio_mutate_selected(f: impl FnOnce(&str, &mut aether_widget_sdk::WidgetPlacement) -> bool) {
    let Some(id) = studio_ensure_selected() else { return };
    wg_remember();
    let changed = {
        let mut b = BOARD.borrow_mut();
        let pl = b.ensure(&id, true);
        f(&id, pl)
    };
    if changed {
        widgets_save();
        super::hooks::relayout();
        invalidate_widget_by_id(&id);
        stage_changed();
        studio_repaint();
    }
}

fn studio_align_selected(pos: u8) {
    let Some(id) = studio_ensure_selected() else { return };
    let Some(slot) = SLOT_IDS.borrow().iter().position(|s| s.as_deref() == Some(id.as_str())) else { return };
    let pi = wg_slot_to_pill(slot);
    let Some(p) = PILLS.borrow().get(pi as usize).copied() else { return };
    let work = monitor_work_area_for(p.x, p.y, p.w, p.ht);
    let m = s(20.0);
    wg_remember();
    {
        let mut b = BOARD.borrow_mut();
        let pl = b.ensure(&id, true);
        match pos {
            0 => { pl.x = work.left + m; pl.y = work.top + m; }
            1 => { pl.x = work.left + (work.right - work.left - p.w) / 2; pl.y = work.top + m; }
            2 => { pl.x = work.right - p.w - m; pl.y = work.top + m; }
            3 => { pl.x = work.left + m; pl.y = work.bottom - p.ht - m; }
            4 => { pl.x = work.left + (work.right - work.left - p.w) / 2; pl.y = work.bottom - p.ht - m; }
            5 => { pl.x = work.right - p.w - m; pl.y = work.bottom - p.ht - m; }
            _ => { pl.x = NO_POS; pl.y = NO_POS; }
        }
    }
    widgets_save();
    super::hooks::relayout();
    invalidate_widget_by_id(&id);
    stage_changed();
    studio_repaint();
}

/// Export the current Desktop Studio setup (`settings.ini` + `widgets.ini`) as a validated `.aetherpack`.
fn studio_export_aetherpack() {
    let data = std::path::PathBuf::from(DIR.borrow().as_str());
    let dir = data.join("exports");
    let _ = std::fs::create_dir_all(&dir);
    let src_dir = dir.join("studio_stage_pack");
    let _ = std::fs::remove_dir_all(&src_dir);
    let _ = std::fs::create_dir_all(&src_dir);

    let author = std::env::var("USERNAME").unwrap_or_else(|_| "Community".into());
    let manifest = format!(
        "[pack]\nid = \"my-desktop-setup\"\nname = \"My Desktop Setup\"\nversion = \"1.0.0\"\ncategory = \"community_setup\"\nlicense = \"Apache-2.0\"\nmin_aetherrs = \"{}\"\ndescription = \"Exported from AetherRS Desktop Studio\"\ntags = [\"desktop\", \"studio\"]\n\n[author]\nname = \"{}\"\ngithub = \"\"\nverified = false\n\n[components]\ntheme = \"settings.ini\"\nlayout = \"widgets.ini\"\n",
        env!("CARGO_PKG_VERSION"),
        author.replace('"', "")
    );
    let _ = std::fs::write(src_dir.join("manifest.toml"), manifest);
    if let Ok(bytes) = std::fs::read(data.join("settings.ini")) {
        let _ = std::fs::write(src_dir.join("settings.ini"), bytes);
    }
    if let Ok(bytes) = std::fs::read(data.join("widgets.ini")) {
        let _ = std::fs::write(src_dir.join("widgets.ini"), bytes);
    }
    let out_file = std::env::var_os("USERPROFILE")
        .map(|u| std::path::PathBuf::from(u).join("Desktop").join("MyAetherSetup.aetherpack"))
        .unwrap_or_else(|| dir.join("MyAetherSetup.aetherpack"));
    match aether_pack::export_pack(&src_dir, &out_file, aether_pack::ValidationLimits::default()) {
        Ok(rep) => {
            let _ = std::fs::remove_dir_all(&src_dir);
            *GAL_NOTE.borrow_mut() = format!(
                "Exported .aetherpack ({} files) to {}",
                rep.validated.entry_count,
                out_file.display()
            );
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&src_dir);
            *GAL_NOTE.borrow_mut() = format!("Export failed: {e}");
        }
    }
}

fn studio_layouts_menu(h: HWND) {
    let Ok(m) = (unsafe { CreatePopupMenu() }) else { return };
    sync_popup_menu_theme(!LIGHT.get());
    let snap = BOARD.borrow().config.snap_to_grid;
    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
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
        let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = crate::lang::AppendMenuW(m, MF_STRING, 9002, w!("Export setup as .aetherpack"));
        let c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_TOPALIGN | TPM_RIGHTALIGN, pt.x, pt.y + 8, None, h, None).0;
        let _ = DestroyMenu(m);
        c
    };
    if cmd == 9001 {
        bar_reset();
        studio_repaint();
        return;
    }
    if cmd == 9002 {
        studio_export_aetherpack();
        studio_repaint();
        return;
    }
    if cmd != 0 {
        wg_remember();
        let _ = wg_handle_desktop_cmd(cmd);
        *GAL_NOTE.borrow_mut() = if cmd == CMD_DESK_SNAP { String::new() } else { "Layout changed. Undo brings yours back".into() };
        let _ = studio_ensure_selected();
        stage_changed();
        studio_repaint();
    }
}

fn studio_click(h: HWND, hit: StudioHit) {
    match hit {
        StudioHit::ModeWidgets => {
            let mut st = STUDIO.borrow_mut();
            let opened = !st.left_open;
            st.left_open = true;
            st.left_scroll = 0.0;
            st.right_scroll = 0.0;
            drop(st);
            if GAL_CAT.get() == SEC_BAR {
                GAL_CAT.set(0);
                let _ = studio_ensure_selected();
                stage_retitle();
            }
            if opened {
                stage_make_room(0);
            }
            studio_repaint();
        }
        StudioHit::ModeTaskbar => {
            let mut st = STUDIO.borrow_mut();
            let opened = !st.left_open;
            st.left_open = true;
            st.left_scroll = 0.0;
            st.right_scroll = 0.0;
            drop(st);
            if GAL_CAT.get() != SEC_BAR {
                GAL_CAT.set(SEC_BAR);
                stage_retitle();
            }
            if opened {
                stage_make_room(0);
            }
            studio_repaint();
        }
        StudioHit::Undo => {
            wg_undo(false);
            let _ = studio_ensure_selected();
            stage_changed();
            studio_repaint();
        }
        StudioHit::Redo => {
            wg_undo(true);
            let _ = studio_ensure_selected();
            stage_changed();
            studio_repaint();
        }
        StudioHit::Layouts => studio_layouts_menu(h),
        StudioHit::Cancel => {
            if let Some(b) = HISTORY.borrow().cancel() {
                wg_use_board(b);
            }
            wg_set_edit_mode(false);
        }
        StudioHit::Done => wg_set_edit_mode(false),
        StudioHit::Search => {
            let _ = unsafe { SetForegroundWindow(h) };
        }
        StudioHit::Cat(sec) => {
            GAL_CAT.set(sec);
            STUDIO.borrow_mut().left_scroll = 0.0;
            studio_repaint();
        }
        StudioHit::LeftCard(idx) => {
            let card = gallery_section(gallery_cards(), GAL_CAT.get(), &GAL_FIND.borrow()).into_iter().nth(idx);
            if let Some(c) = card {
                wg_remember();
                match wg_add(&c.id, None) {
                    Err(e) => *GAL_NOTE.borrow_mut() = e.to_string(),
                    Ok(id) => {
                        if wg_kind(&id) == "flipclock" {
                            let mut b = BOARD.borrow_mut();
                            let pl = b.ensure(&id, true);
                            pl.style.surface = WidgetSurface::Transparent;
                            pl.style.border = false;
                            pl.style.shadow = true;
                            drop(b);
                            widgets_save();
                            invalidate_widget_by_id(&id);
                        }
                        studio_select_widget(&id);
                        *GAL_NOTE.borrow_mut() = if wg_overlaps(&id) {
                            format!("{} added on top: drag to place", c.title)
                        } else {
                            format!("{} added", c.title)
                        };
                    }
                }
                stage_sync();
                let _ = unsafe { SetForegroundWindow(h) };
                studio_repaint();
            }
        }
        StudioHit::BarPart(idx) => {
            if let Some(&p) = bar_cards().get(idx) {
                bar_card_click(p);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::SelPrev | StudioHit::SelNext => {
            let active = studio_active_widget_ids();
            if active.len() > 1 {
                let cur = STUDIO.borrow().selected.clone();
                let idx = cur.as_ref().and_then(|c| active.iter().position(|a| a == c)).unwrap_or(0) as isize;
                let next = if matches!(hit, StudioHit::SelNext) {
                    (idx + 1).rem_euclid(active.len() as isize) as usize
                } else {
                    (idx - 1).rem_euclid(active.len() as isize) as usize
                };
                studio_select_widget(&active[next]);
            }
        }
        StudioHit::PropSurface(v) => studio_mutate_selected(|_, pl| {
            match v {
                1 => { pl.style.surface = WidgetSurface::Tinted; }
                2 => { pl.style.surface = WidgetSurface::Solid; }
                3 => { pl.style.surface = WidgetSurface::Transparent; pl.style.border = false; }
                4 => { pl.style.surface = WidgetSurface::Transparent; pl.style.border = true; }
                _ => { pl.style.surface = WidgetSurface::Glass; }
            }
            true
        }),
        StudioHit::PropCorner(v) => studio_mutate_selected(|_, pl| {
            pl.style.corners = match v {
                0 => WidgetCorners::Sharp,
                2 => WidgetCorners::Soft,
                _ => WidgetCorners::Rounded,
            };
            true
        }),
        StudioHit::PropCardSize(sz) => {
            if let Some(id) = studio_ensure_selected() {
                wg_remember();
                wg_set_size(&id, sz);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::PropScaleDelta(d) => studio_mutate_selected(|_, pl| {
            let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
            let step = if shift { 0.10 } else { 0.05 };
            pl.scale = WidgetBoard::clamp_scale(pl.scale + d as f32 * step);
            true
        }),
        StudioHit::PropScalePreset(pct) => studio_mutate_selected(|_, pl| {
            pl.scale = WidgetBoard::clamp_scale(pct as f32 / 100.0);
            true
        }),
        StudioHit::PropOpacity(op) => studio_mutate_selected(|_, pl| {
            pl.style.opacity = op;
            true
        }),
        StudioHit::PropOpacityDelta(d) => studio_mutate_selected(|_, pl| {
            let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
            let step = if shift { 10 } else { 5 };
            let cur = pl.style.clamped_opacity() as i32;
            pl.style.opacity = (cur + d * step).clamp(0, 100) as u8;
            true
        }),
        StudioHit::PropFontDelta(d) => studio_mutate_selected(|_, pl| {
            let cur = pl.style.font_scale.clamp(80, 135) as i32;
            pl.style.font_scale = (cur + d * 5).clamp(80, 135) as u8;
            true
        }),
        StudioHit::PropFlip24h => studio_mutate_selected(|_, pl| {
            pl.style.flip_24h = !pl.style.flip_24h;
            true
        }),
        StudioHit::PropFlipSeconds => studio_mutate_selected(|_, pl| {
            pl.style.flip_seconds = !pl.style.flip_seconds;
            true
        }),
        StudioHit::PropFlipDate => studio_mutate_selected(|_, pl| {
            pl.style.flip_date = !pl.style.flip_date;
            true
        }),
        StudioHit::ToggleLeftDrawer => {
            {
                let mut st = STUDIO.borrow_mut();
                st.left_open = !st.left_open;
            }
            stage_make_room(0);
            studio_repaint();
        }
        StudioHit::ToggleRightDrawer => {
            {
                let mut st = STUDIO.borrow_mut();
                st.right_open = !st.right_open;
            }
            stage_make_room(0);
            studio_repaint();
        }
        StudioHit::TogglePresetsPopover => {
            {
                let mut st = STUDIO.borrow_mut();
                st.presets_open = !st.presets_open;
            }
            stage_make_room(0);
            studio_repaint();
        }
        StudioHit::ToggleBottomDock => {
            let mut st = STUDIO.borrow_mut();
            st.bottom_collapsed = !st.bottom_collapsed;
            if st.bottom_collapsed { st.presets_open = false; }
            drop(st);
            stage_make_room(0);
            studio_repaint();
        }
        StudioHit::OpenWallpaper => {
            wg_set_edit_mode(false);
            super::hooks::open_aether_settings(Some("--page=background"));
        }
        StudioHit::PropAccent(-1) => studio_mutate_selected(|_, pl| {
            pl.style.accent_rgb = None;
            true
        }),
        StudioHit::PropAccent(99) => {
            let cur = studio_ensure_selected()
                .and_then(|id| BOARD.borrow().get(&id).and_then(|p| p.style.accent_rgb))
                .unwrap_or(0x3B82F6);
            if let Some(rgb) = aether_core::dialogs::pick_color(h, cur, None) {
                studio_mutate_selected(|_, pl| {
                    pl.style.accent_rgb = Some(rgb & 0x00FF_FFFF);
                    true
                });
            }
        }
        StudioHit::PropAccent(i) => {
            if let Some(&rgb) = STUDIO_SWATCHES.get(i as usize) {
                studio_mutate_selected(|_, pl| {
                    pl.style.accent_rgb = Some(rgb);
                    true
                });
            }
        }
        StudioHit::PropBorder => studio_mutate_selected(|_, pl| {
            pl.style.border = !pl.style.border;
            true
        }),
        StudioHit::PropShadow => studio_mutate_selected(|_, pl| {
            pl.style.shadow = !pl.style.shadow;
            true
        }),
        StudioHit::PropAlign(pos) => studio_align_selected(pos),
        StudioHit::PropDuplicate => {
            if let Some(id) = studio_ensure_selected() {
                wg_copy(&id);
                let _ = studio_ensure_selected();
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::PropReset => studio_mutate_selected(|_, pl| {
            pl.scale = 1.0;
            pl.size = 0;
            pl.style = WidgetStyle::default();
            pl.x = NO_POS;
            pl.y = NO_POS;
            true
        }),
        StudioHit::PropRemove => {
            if let Some(id) = studio_ensure_selected() {
                wg_remove(&id);
                let _ = studio_ensure_selected();
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarStep(step_id) => {
            bar_step(step_id);
            stage_changed();
            studio_repaint();
        }
        StudioHit::BarEdge(edge) => {
            let mut b = bar_setup();
            if b.edge != edge {
                wg_remember();
                b.edge = edge.clamp(0, 3);
                bar_use(&b);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarMode(mode) => {
            let mut b = bar_setup();
            if b.mode != mode {
                wg_remember();
                b.mode = mode.clamp(0, 3);
                bar_use(&b);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarAlign(align) => {
            let mut b = bar_setup();
            if b.align != align {
                wg_remember();
                b.align = align.clamp(0, 2);
                bar_use(&b);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarHide(hide) => {
            let mut b = bar_setup();
            let v = hide.clamp(0, 3);
            if b.hide != v {
                wg_remember();
                b.hide = v;
                bar_use(&b);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarHideDelayVal(ms) => {
            let mut b = bar_setup();
            let v = ms.clamp(100, 2000);
            if b.hide_delay != v {
                wg_remember();
                b.hide_delay = v;
                bar_use(&b);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarShowDelayVal(ms) => {
            let mut b = bar_setup();
            let v = ms.clamp(0, 1000);
            if b.show_delay != v {
                wg_remember();
                b.show_delay = v;
                bar_use(&b);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarEdgeActToggle => {
            let mut b = bar_setup();
            wg_remember();
            b.edge_act = !b.edge_act;
            bar_use(&b);
            stage_changed();
            studio_repaint();
        }
        StudioHit::BarTopHide(hide) => {
            let mut b = bar_setup();
            let v = hide.clamp(0, 3);
            if b.top_hide != v {
                wg_remember();
                b.top_hide = v;
                bar_use(&b);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarTopHideDelayVal(ms) => {
            let mut b = bar_setup();
            let v = ms.clamp(100, 2000);
            if b.top_hide_delay != v {
                wg_remember();
                b.top_hide_delay = v;
                bar_use(&b);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarTopEdgeActToggle => {
            let mut b = bar_setup();
            wg_remember();
            b.top_edge_act = !b.top_edge_act;
            bar_use(&b);
            stage_changed();
            studio_repaint();
        }
        StudioHit::BarIconSizeVal(pct) => {
            let mut b = bar_setup();
            let v = pct.clamp(70, 150);
            if b.icon_size != v {
                wg_remember();
                b.icon_size = v;
                bar_use(&b);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarZoom(zoom) => {
            let mut b = bar_setup();
            let v = zoom.clamp(0, 2);
            if b.zoom != v {
                wg_remember();
                b.zoom = v;
                bar_use(&b);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarZoomMaxVal(pct) => {
            let mut b = bar_setup();
            let v = pct.clamp(110, 200);
            if b.zoom_max != v {
                wg_remember();
                b.zoom_max = v;
                bar_use(&b);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarZoomLiftVal(px) => {
            let mut b = bar_setup();
            let v = px.clamp(0, 24);
            if b.zoom_lift != v {
                wg_remember();
                b.zoom_lift = v;
                bar_use(&b);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarZoomSpeedVal(pct) => {
            let mut b = bar_setup();
            let v = pct.clamp(50, 200);
            if b.zoom_speed != v {
                wg_remember();
                b.zoom_speed = v;
                bar_use(&b);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarZoomLen(len) => {
            let mut b = bar_setup();
            let v = len.clamp(0, 1);
            if b.zoom_len != v {
                wg_remember();
                b.zoom_len = v;
                bar_use(&b);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarZoomRadiusVal(rad) => {
            let mut b = bar_setup();
            let v = rad.clamp(15, 40);
            if b.zoom_radius != v {
                wg_remember();
                b.zoom_radius = v;
                bar_use(&b);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarZoomCurve(cv) => {
            let mut b = bar_setup();
            let v = cv.clamp(0, 2);
            if b.zoom_curve != v {
                wg_remember();
                b.zoom_curve = v;
                bar_use(&b);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarZoomNeighborVal(pct) => {
            let mut b = bar_setup();
            let v = pct.clamp(20, 100);
            if b.zoom_neighbor != v {
                wg_remember();
                b.zoom_neighbor = v;
                bar_use(&b);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarZoomSensVal(pct) => {
            let mut b = bar_setup();
            let v = pct.clamp(50, 150);
            if b.zoom_sens != v {
                wg_remember();
                b.zoom_sens = v;
                bar_use(&b);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarZoomReset => {
            let mut b = bar_setup();
            wg_remember();
            b.icon_size = 100;
            b.zoom = 1;
            b.zoom_max = 160;
            b.zoom_radius = 26;
            b.zoom_curve = 0;
            b.zoom_speed = 100;
            b.zoom_lift = 10;
            b.zoom_neighbor = 100;
            b.zoom_len = 1;
            b.zoom_sens = 100;
            bar_use(&b);
            *GAL_NOTE.borrow_mut() = "Dock magnification restored to defaults".into();
            stage_changed();
            studio_repaint();
        }
        StudioHit::BarBatStyle(bs) => {
            let v = bs.clamp(0, 2);
            super::state::BAT_STYLE.set(v);
            let _ = ini_write("shell", "batstyle", &v.to_string());
            super::hooks::relayout();
            super::hooks::invalidate_pills(true, false);
            stage_changed();
            studio_repaint();
        }
        StudioHit::BarSizeVal(sz) => {
            let mut b = bar_setup();
            let v = sz.clamp(bar_plan::SIZES.0, bar_plan::SIZES.1);
            if b.size != v {
                wg_remember();
                b.size = v;
                bar_use(&b);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarRoundVal(rd) => {
            let mut b = bar_setup();
            let v = rd.clamp(0, 100);
            if b.round != v {
                wg_remember();
                b.round = v;
                bar_use(&b);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarReset => {
            bar_reset();
            stage_changed();
            studio_repaint();
        }
        StudioHit::StageAddSpacer => {
            if let Some(&p) = bar_cards().iter().find(|p| p.spacer()) {
                bar_card_click(p);
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::QuickTheme(rgb) => {
            studio_mutate_selected(|_, pl| {
                pl.style.accent_rgb = Some(rgb);
                true
            });
        }
        StudioHit::QuickPreset(cmd) => {
            wg_remember();
            let _ = wg_handle_desktop_cmd(cmd);
            *GAL_NOTE.borrow_mut() = "Preset applied. Undo brings yours back".into();
            let _ = studio_ensure_selected();
            stage_changed();
            studio_repaint();
        }
        StudioHit::ToggleSnapGrid => {
            let _ = wg_handle_desktop_cmd(CMD_DESK_SNAP as i32);
            stage_changed();
            studio_repaint();
        }
        StudioHit::OpenGlobalTheme => {
            wg_set_edit_mode(false);
            super::hooks::open_aether_settings(Some("--page=themes"));
        }
        StudioHit::OpenNotchEdit => {
            wg_set_edit_mode(false);
            super::hooks::notch_enter_edit();
        }
        StudioHit::OpenStore => {
            wg_set_edit_mode(false);
            let exe = crate::log::exe_dir().join("aetherstore.exe");
            let arg = if GAL_CAT.get() == SEC_BAR { "--tab=themes" } else { "--tab=widgets" };
            let _ = std::process::Command::new(exe).arg(arg).spawn();
        }
    }
}

/// Begin dragging a widget card from the Left Panel directly onto the live Center Desktop!
fn studio_drag_begin(card_idx: usize) {
    if GAL_CAT.get() == SEC_BAR {
        if let Some(&p) = bar_cards().get(card_idx) {
            bar_drag_begin(p, None);
        }
        return;
    }
    let Some(c) = gallery_section(gallery_cards(), GAL_CAT.get(), &GAL_FIND.borrow()).into_iter().nth(card_idx) else { return };
    let at = edit_cursor();
    wg_remember();
    let id = match wg_add(&c.id, Some(at)) {
        Ok(id) => id,
        Err(e) => {
            *GAL_NOTE.borrow_mut() = e.into();
            studio_repaint();
            return;
        }
    };
    if wg_kind(&id) == "flipclock" {
        let mut b = BOARD.borrow_mut();
        let pl = b.ensure(&id, true);
        pl.style.surface = WidgetSurface::Transparent;
        pl.style.border = false;
        pl.style.shadow = true;
        drop(b);
        widgets_save();
        invalidate_widget_by_id(&id);
    }
    studio_select_widget(&id);
    let Some(slot) = SLOT_IDS.borrow().iter().position(|s| s.as_deref() == Some(id.as_str())) else { return };
    let pi = wg_slot_to_pill(slot);
    let Some(p) = PILLS.borrow().get(pi as usize).copied() else { return };
    WG_PILL.set(pi);
    WG_MODE.set(2);
    WG_DOWN.set(at);
    WG_START_RC.set(RECT { left: p.x, top: p.y, right: p.x + p.w, bottom: p.y + p.ht });
    WG_START_SCALE.set(wg_scale(pi));
    SH_DRAG.set(pi);
    stage_sync();
    let st_h = stage_wnd();
    if !st_h.0.is_null() {
        let _ = unsafe { SetForegroundWindow(st_h) };
    }
    studio_repaint();
}
