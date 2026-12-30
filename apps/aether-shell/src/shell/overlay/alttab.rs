// ---------------------------------------------------------------- Alt+Tab

/// makes the Alt+Tab window and shows it.
fn sw_show() {
    crate::features::desktop::menu::desk_menu_close();
    panel_close();
    if OV_MODE.get() != OV_SWITCH || OV_SHOWN.get() {
        return;
    }
    let first = {
        let items = OV_ITEMS.borrow();
        match items.first() {
            Some(it) => it.h,
            None => return,
        }
    };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(first, MONITOR_DEFAULTTOPRIMARY), &mut mi);
    }
    let m = mi.rcMonitor;
    SW_POS.set(OV_SEL.get().max(0) as f32);
    OV_RC.set(sw_panel_rect(m));
    // The background is blurred before the overlay window exists, while nothing covers the screen below the panel.
    sw_blur_capture(OV_RC.get());
    let ui = ov_make_wnd(WS_EX_LAYERED | WS_EX_NOACTIVATE);
    let th = ov_make_wnd(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE);
    OV_UI.set(ui);
    OV_TH.set(th);
    if ui.0.is_null() || th.0.is_null() {
        ov_close();
        at_reset_sticky();
        return;
    }
    OV_SHOWN.set(true);
    sw_load_icons(); // a large icon per item (cache SW_ICONS) for windows without a thumbnail
    // Fade-in: starts at alpha 0 and rises with `TKT_SWFADE`. Without the timer it appears at once.
    let anim = alt::anim_for(ALT_STYLE.get(), ALT_ANIM.get());
    let animate = aether_core::anim::is_enabled() && anim != alt::ANIM_NONE;
    SW_ALPHA.set(if animate { 0 } else { 255 });
    SW_ENTER.set(if animate { 0.0 } else { 1.0 });
    if ALT_STYLE.get() != alt::STYLE_PREVIEWS {
        ov_thumbs(); // first, so no placeholder icon is drawn under a dimmed preview
    }
    ov_render();
    ov_thumbs(); // DWM thumbnails above the panel (OV_TH); their opacity follows the panel's fade
    sw_thumb_alpha(SW_ALPHA.get());
    unsafe {
        let _ = ShowWindow(ui, SW_SHOWNA);
        let _ = ShowWindow(th, SW_SHOWNA);
        let _ = SetWindowPos(th, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    if !animate {
        return;
    }
    SW_FADE_T0.set(Some(Instant::now()));
    sw_boost_set(true);
    aether_core::anim::beat(TK_MSG.get(), TKT_SWFADE as usize);
}

/// One step of the Alt+Tab fade-in (`TKT_SWFADE`): the alpha follows the time (cubic ease-out), at the screen's
/// refresh rate.
fn sw_fade_tick() {
    if !OV_SHOWN.get() || OV_MODE.get() != OV_SWITCH {
        SW_FADE_T0.set(None);
        if SW_GLIDE.get().is_none() {
            sw_boost_set(false);
        }
        return;
    }
    let ui = OV_UI.get();
    if ui.0.is_null() {
        return;
    }
    let anim = alt::anim_for(ALT_STYLE.get(), ALT_ANIM.get());
    let base_ms = if anim == alt::ANIM_FADE { SW_FADE_MS } else { SW_MOVE_MS };
    let dur = aether_core::anim::scale_ms(base_ms as f32).max(1.0);
    let elapsed_ms = SW_FADE_T0.get().map_or(dur, |t0| t0.elapsed().as_secs_f32() * 1000.0);
    let p = (elapsed_ms / dur).clamp(0.0, 1.0);
    let e = aether_core::anim::ease_out_cubic(p);
    // Moving styles are opaque early, so the movement itself is what you see.
    let a = (255.0 * if anim == alt::ANIM_FADE { e } else { (e * 1.35).min(1.0) }).round() as u8;
    SW_ALPHA.set(a);
    SW_ENTER.set(e);
    if anim == alt::ANIM_ZOOM {
        ov_render();
        ov_thumbs();
    } else {
        layer_present(ui, &sw_present_rc(), a);
        if anim == alt::ANIM_SLIDE {
            sw_thumbs_follow();
        }
    }
    sw_thumb_alpha(a);
    if p < 1.0 {
        aether_core::anim::beat(TK_MSG.get(), TKT_SWFADE as usize);
    } else {
        SW_FADE_T0.set(None);
        if SW_GLIDE.get().is_none() && SW_ROLL.get().is_none() {
            sw_boost_set(false);
        }
    }
}

/// moves the Alt+Tab selection (`dir` = +1 / -1). `kb` = by keyboard (shown after 110 ms).
fn sw_step(dir: i32, kb: bool) {
    crate::features::desktop::menu::desk_menu_close();
    panel_close();
    let mode = OV_MODE.get();
    if mode == OV_TV {
        // Alt+Tab in Task View: move the selection.
        let n = OV_ITEMS.borrow().len() as i32;
        if n > 0 {
            let cur = OV_SEL.get().max(0);
            OV_SEL.set((cur + dir + n) % n);
            ov_render();
        }
        return;
    }
    if mode != OV_SWITCH {
        // Per window (like Windows): every task window has its own card, also windows without a program. The windows
        // of a snap group (Win+arrow) also share one card, like in Windows 11.
        ov_collect();
        SW_MEMBERS.borrow_mut().clear();
        // Windows arranged side by side are also one card together, in every style.
        sw_group_items();
        if ALT_STYLE.get() == alt::STYLE_ICONS {
            sw_one_per_app();
        }
        let n = OV_ITEMS.borrow().len() as i32;
        if n == 0 {
            at_reset_sticky(); // Ctrl+Alt+Tab without windows: there is no panel, so don't stay in sticky mode
            return;
        }
        OV_MODE.set(OV_SWITCH);
        OV_SHOWN.set(false);
        OV_SEL.set(if n > 1 {
            if dir > 0 { 1 } else { n - 1 }
        } else {
            0
        });
        // A quick Alt+Tab (released within 110 ms) switches without drawing anything; a gesture shows the panel at
        // once.
        if kb {
            unsafe { SetTimer(Some(TK_MSG.get()), TKT_SWSHOW as usize, 110, None) };
        } else {
            sw_show();
        }
        return;
    }
    let n = OV_ITEMS.borrow().len() as i32;
    if n > 0 {
        sw_select((OV_SEL.get() + dir + n) % n);
    }
    if OV_SHOWN.get() {
        ov_render();
    }
}

/// Moves the selection to `to`. When the panel is visible, the highlight glides from the old card (`SW_GLIDE`). The
/// caller draws.
fn sw_select(to: i32) {
    let from = OV_SEL.get();
    OV_SEL.set(to);
    ov_acc_sel_changed();
    if !OV_SHOWN.get() || from == to || from < 0 || to < 0 {
        SW_POS.set(to.max(0) as f32);
        return;
    }
    if alt::scrolls(ALT_STYLE.get()) {
        if aether_core::anim::is_enabled() {
            SW_ROLL.set(Some((SW_POS.get(), to as f32, Instant::now())));
            sw_boost_set(true);
            aether_core::anim::beat(TK_MSG.get(), TKT_SWGLIDE as usize);
        } else {
            SW_POS.set(to as f32);
            sw_place();
            ov_thumbs();
        }
        return;
    }
    let items = OV_ITEMS.borrow();
    if let (Some(a), Some(b)) = (items.get(from as usize), items.get(to as usize)) {
        if aether_core::anim::is_enabled() {
            SW_GLIDE.set(Some(SwGlide { from: a.card, to: b.card, t0: Instant::now() }));
            sw_boost_set(true);
            aether_core::anim::beat(TK_MSG.get(), TKT_SWGLIDE as usize);
        }
    }
}

/// Up/down: goes to the next row in that direction and picks the card whose center X is nearest. Without a row there
/// it wraps around to the other end. With only one row it moves by one card (down = next, up = previous), so that all
/// four arrows always do something. While the panel isn't visible yet (110 ms), the selection still changes and the
/// panel opens with it.
fn sw_vstep(down: bool) {
    if OV_MODE.get() != OV_SWITCH {
        return;
    }
    let cur = OV_SEL.get();
    if alt::scrolls(ALT_STYLE.get()) {
        // One line of cards: up and down step like left and right.
        let n = OV_ITEMS.borrow().len() as i32;
        if n > 0 && cur >= 0 {
            sw_select((cur + if down { 1 } else { n - 1 }) % n);
            if OV_SHOWN.get() {
                ov_render();
            }
        }
        return;
    }
    let pick = {
        let items = OV_ITEMS.borrow();
        let n = items.len();
        if cur < 0 || (cur as usize) >= n {
            return;
        }
        let c = items[cur as usize].card;
        // Vertical distance in the arrow's direction (positive = that way).
        let dy_of = |r: &RECT| if down { r.top - c.top } else { c.top - r.top };
        let mut row = i32::MAX;
        for it in items.iter() {
            let dy = dy_of(&it.card);
            if dy > SW_ROW_TOL && dy < row {
                row = dy;
            }
        }
        // `top` of the target row: the next one, or the last one at the other end (wrap).
        let target_top = if row != i32::MAX {
            Some(if down { c.top + row } else { c.top - row })
        } else {
            let edge = if down {
                items.iter().map(|it| it.card.top).min()
            } else {
                items.iter().map(|it| it.card.top).max()
            };
            edge.filter(|t| (t - c.top).abs() > SW_ROW_TOL)
        };
        match target_top {
            Some(t) => {
                let ccx = c.left + c.right;
                let mut best: Option<(i32, usize)> = None;
                for (i, it) in items.iter().enumerate() {
                    if (it.card.top - t).abs() > SW_ROW_TOL {
                        continue;
                    }
                    let dx = ((it.card.left + it.card.right) - ccx).abs();
                    if best.map_or(true, |(bd, _)| dx < bd) {
                        best = Some((dx, i));
                    }
                }
                best.map(|(_, i)| i)
            }
            // Only one row: up/down work like left/right.
            None => Some(if down { (cur as usize + 1) % n } else { (cur as usize + n - 1) % n }),
        }
    };
    if let Some(i) = pick {
        sw_select(i as i32);
        if OV_SHOWN.get() {
            ov_render();
        }
    }
}

/// One step of the highlight's move (`TKT_SWGLIDE`): draws the panel; the timer is set again until `SW_GLIDE_MS` have
/// passed.
fn sw_glide_tick() {
    if let Some((from, to, t0)) = SW_ROLL.get() {
        if !OV_SHOWN.get() || OV_MODE.get() != OV_SWITCH {
            SW_ROLL.set(None);
            return;
        }
        let ms = aether_core::anim::scale_ms(SW_MOVE_MS as f32).max(1.0);
        let t = t0.elapsed().as_secs_f32() * 1000.0 / ms;
        SW_POS.set(alt::roll(from, to, t));
        if t >= 1.0 {
            SW_ROLL.set(None);
            if SW_FADE_T0.get().is_none() {
                sw_boost_set(false);
            }
        } else {
            aether_core::anim::beat(TK_MSG.get(), TKT_SWGLIDE as usize);
        }
        sw_place();
        ov_thumbs();
        ov_render();
        return;
    }
    let Some(g) = SW_GLIDE.get() else { return };
    if !OV_SHOWN.get() || OV_MODE.get() != OV_SWITCH {
        SW_GLIDE.set(None);
        return;
    }
    let glide_ms = aether_core::anim::scale_ms(SW_GLIDE_MS as f32) as u128;
    if glide_ms == 0 || g.t0.elapsed().as_millis() >= glide_ms {
        SW_GLIDE.set(None);
        if SW_FADE_T0.get().is_none() {
            sw_boost_set(false);
        }
    } else {
        aether_core::anim::beat(TK_MSG.get(), TKT_SWGLIDE as usize);
    }
    ov_render();
}

/// Blurs the background of the Alt+Tab panel: captures the screen under `rc` (the panel's size), makes it 4× smaller,
/// box blur, larger again (bilinear), then multiplies with a rounded rectangle for the corners. The result is in
/// `SW_BLUR` (premultiplied BGRA). Empty on failure.
fn sw_blur_capture(rc: RECT) {
    const DS: usize = 4;
    const BLUR_R: usize = 3;
    sw_blur_drop();
    let w = (rc.right - rc.left).max(1) as usize;
    let h = (rc.bottom - rc.top).max(1) as usize;
    let sw = (w / DS).max(1);
    let sh = (h / DS).max(1);
    let mut small = vec![0u8; sw * sh * 4];
    let mut ok = false;
    // SAFETY: GDI as in `mica_grab`: DC and DIB are freed on every path.
    unsafe {
        let screen = GetDC(None);
        if screen.0.is_null() {
            return;
        }
        let sample = CreateCompatibleDC(Some(screen));
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = sw as i32;
        bi.bmiHeader.biHeight = -(sh as i32); // top-down
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        if let Ok(dib) = CreateDIBSection(Some(screen), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            if !sample.0.is_null() && !bits.is_null() {
                let old = SelectObject(sample, HGDIOBJ(dib.0));
                SetStretchBltMode(sample, HALFTONE);
                ok = StretchBlt(
                    sample,
                    0,
                    0,
                    sw as i32,
                    sh as i32,
                    Some(screen),
                    rc.left,
                    rc.top,
                    w as i32,
                    h as i32,
                    ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0),
                )
                .as_bool();
                if ok {
                    std::ptr::copy_nonoverlapping(bits as *const u8, small.as_mut_ptr(), small.len());
                }
                SelectObject(sample, old);
            }
            let _ = DeleteObject(HGDIOBJ(dib.0));
        }
        if !sample.0.is_null() {
            let _ = DeleteDC(sample);
        }
        ReleaseDC(None, screen);
    }
    if !ok {
        return;
    }
    let mut out = ov_box_blur(&small, sw, sh, BLUR_R);
    out.chunks_exact_mut(4).for_each(|p| p[3] = 255); // GDI leaves this byte empty
    SW_BLUR_SIZE.set((sw as u32, sh as u32));
    *SW_BLUR.borrow_mut() = out;
}

/// Separable box blur (horizontal, then vertical) with a radius of `r` pixels; clamped at the edges. BGRA in and out.
fn ov_box_blur(src: &[u8], w: usize, h: usize, r: usize) -> Vec<u8> {
    let mut tmp = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let x0 = x.saturating_sub(r);
            let x1 = (x + r).min(w - 1);
            let n = (x1 - x0 + 1) as u32;
            for c in 0..4 {
                let s: u32 = (x0..=x1).map(|xx| src[(y * w + xx) * 4 + c] as u32).sum();
                tmp[(y * w + x) * 4 + c] = (s / n) as u8;
            }
        }
    }
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let y0 = y.saturating_sub(r);
        let y1 = (y + r).min(h - 1);
        let n = (y1 - y0 + 1) as u32;
        for x in 0..w {
            for c in 0..4 {
                let s: u32 = (y0..=y1).map(|yy| tmp[(yy * w + x) * 4 + c] as u32).sum();
                out[(y * w + x) * 4 + c] = (s / n) as u8;
            }
        }
    }
    out
}

/// A mouse click picks a window and closes the panel: Alt+Tab goes back to idle (state 1 = Alt still held, 3 = sticky
/// mode).
fn at_reset_active() {
    let mut st = AT_STATE.get();
    if st.state == 1 || st.state == 3 {
        st.state = 0;
        AT_STATE.set(st);
    }
}

/// Sticky mode (state 3) without a visible panel (no windows, Win+Tab, the window couldn't be made): back to idle.
/// Otherwise the hook would swallow every key until Enter/Space/Esc. State 1 (Alt held) is left alone on purpose.
fn at_reset_sticky() {
    let mut st = AT_STATE.get();
    if st.state == 3 {
        st.state = 0;
        AT_STATE.set(st);
    }
}

/// Puts `others` right below `target`, one after the other, without activating them. Safe from any thread; closed or
/// minimized windows are skipped.
fn sw_restack(target: HWND, others: &[HWND]) {
    let mut after = target;
    for &g in others {
        unsafe {
            if !IsWindow(Some(g)).as_bool() || IsIconic(g).as_bool() {
                continue;
            }
            let _ = SetWindowPos(g, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS);
        }
        after = g;
    }
}

/// activates the selection. `alt_vk` != 0 = the Alt held back by the hook has to be released.
fn sw_commit(alt_vk: usize) {
    let mode = OV_MODE.get();
    let sel = OV_SEL.get();
    let (target, group) = {
        let items = OV_ITEMS.borrow();
        if mode == OV_SWITCH && sel >= 0 && (sel as usize) < items.len() {
            let it = items[sel as usize];
            (it.h, it.gh[..it.gn as usize].to_vec())
        } else {
            (ov_null(), Vec::new())
        }
    };
    // A snap group's card: all members come to the front together (like Windows 11); the frontmost one becomes
    // active.
    for &g in group.iter().skip(1).rev() {
        if unsafe { IsWindow(Some(g)) }.as_bool() {
            unsafe {
                // Async: a frozen member must not freeze the shell.
                let _ = SetWindowPos(g, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            }
        }
    }
    if mode == OV_SWITCH {
        ov_close();
    }
    // The unused key 0xE8 first: the program doesn't open its menu bar, and this process may move the focus. Also
    // sent without Alt (sticky mode, Enter/Space), because otherwise Windows refuses the change of focus.
    let pad = [ov_key_input(0xE8, KEYBD_EVENT_FLAGS(0)), ov_key_input(0xE8, KEYEVENTF_KEYUP)];
    unsafe { SendInput(&pad, std::mem::size_of::<INPUT>() as i32) };
    if !target.0.is_null() && unsafe { IsWindow(Some(target)) }.as_bool() {
        activate_window(target);
        // Activating a window of another process is asynchronous and can undo the order above, so that only one
        // member comes to the front. So put the members right below the target now, and again when the activation is
        // done.
        if group.len() > 1 {
            sw_restack(target, &group[1..]);
            let t = target.0 as isize;
            let rest: Vec<isize> = group[1..].iter().map(|g| g.0 as isize).collect();
            std::thread::spawn(move || {
                for ms in [60u64, 180, 400] {
                    std::thread::sleep(std::time::Duration::from_millis(ms));
                    let th = HWND(t as *mut std::ffi::c_void);
                    // Stop when the user has gone to another window.
                    if unsafe { GetForegroundWindow() } != th {
                        break;
                    }
                    let others: Vec<HWND> = rest.iter().map(|&g| HWND(g as *mut std::ffi::c_void)).collect();
                    sw_restack(th, &others);
                }
            });
        }
    }
    if alt_vk != 0 {
        let ext = if alt_vk == VK_RMENU.0 as usize {
            KEYEVENTF_EXTENDEDKEY
        } else {
            KEYBD_EVENT_FLAGS(0)
        };
        unsafe { SendInput(&[ov_key_input(alt_vk as u16, KEYEVENTF_KEYUP | ext)], std::mem::size_of::<INPUT>() as i32) };
    }
}

/// The panel's alpha during the fade-in (0–255). Set by `sw_show` / `sw_fade_tick`, used by `ov_render_switch`.
static SW_ALPHA: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(255));

/// The title of an Alt+Tab card: the window's title (like Windows). An empty one uses the program's name from `APPS`,
/// or the name of its exe when the window isn't in `APPS` (`app` = -1), so that no card is without a name.
fn sw_name(it: &OvItem) -> String {
    let t = ov_title(&it.title);
    if !t.is_empty() {
        return t;
    }
    if let Some(n) = APPS.borrow().get(it.app as usize).map(|a| a.name.clone()) {
        if !n.is_empty() {
            return n;
        }
    }
    ov_exe_stem(it.h)
}

/// The exe name (without extension) of the process that owns window `h`; empty on failure.
fn ov_exe_stem(h: HWND) -> String {
    let mut pid: u32 = 0;
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(h, Some(&mut pid as *mut u32));
    }
    if pid == 0 {
        return String::new();
    }
    let Ok(hproc) = (unsafe {
        windows::Win32::System::Threading::OpenProcess(
            windows::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        )
    }) else {
        return String::new();
    };
    let mut buf = [0u16; 520];
    let mut n: u32 = buf.len() as u32;
    let ok = unsafe {
        windows::Win32::System::Threading::QueryFullProcessImageNameW(
            hproc,
            windows::Win32::System::Threading::PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut n,
        )
    };
    let _ = unsafe { CloseHandle(hproc) };
    if ok.is_err() {
        return String::new();
    }
    std::path::Path::new(&from_wide(&buf))
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The size `(bw, bh)` of the Alt+Tab panel on a screen of `mw` x `mh`. The cards are arranged like in Task View
/// (`ov_layout`) within a part of the screen; `ov_offset` moves cards and thumbnails inside the padding.
fn sw_layout(mw: f32, mh: f32) -> (f32, f32) {
    if ALT_STYLE.get() != alt::STYLE_PREVIEWS {
        let n = OV_ITEMS.borrow().len();
        let (w, h) = alt::panel(ALT_STYLE.get(), n, mw, mh, sf(1.0));
        SW_DIMS.set((mw, w.round(), h.round()));
        sw_place();
        return (w, h);
    }
    let pad = sf(SW_PAD0);
    let (gw, gh) = ov_layout(mw * SW_MAX_W_FRAC - 2.0 * pad, mh * SW_MAX_H_FRAC - 2.0 * pad, sf(SW_THUMB_H0));
    ov_offset(pad.round() as i32, pad.round() as i32);
    (gw + 2.0 * pad, gh + 2.0 * pad)
}

/// Opening move of the panel (0 = just opening, 1 = in place); fade uses `SW_ALPHA` only.
static SW_ENTER: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(1.0));
/// Reel styles: the (fractional) card in the middle, and the roll to a new selection: from, to, start.
static SW_POS: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static SW_ROLL: SyncCell<Cell<Option<(f32, f32, Instant)>>> = SyncCell::new(Cell::new(None));
/// Monitor width and panel size of the current layout (px).
static SW_DIMS: SyncCell<Cell<(f32, f32, f32)>> = SyncCell::new(Cell::new((0.0, 0.0, 0.0)));
/// Length of a slide, zoom or roll.
const SW_MOVE_MS: u32 = 190;

fn sw_panel_rad() -> f32 {
    sf(match ALT_STYLE.get() {
        alt::STYLE_PREVIEWS => SW_PANEL_RAD0,
        alt::STYLE_LIST => 16.0,
        _ => 26.0,
    })
}

/// Where the panel goes on monitor `m`: a reel sits at its edge, everything else in the middle.
fn sw_panel_rect(m: RECT) -> RECT {
    let (mw, mh) = ((m.right - m.left) as f32, (m.bottom - m.top) as f32);
    let (bw, bh) = sw_layout(mw, mh);
    let left = match ALT_STYLE.get() {
        alt::STYLE_SIDE => m.left + s(16.0),
        alt::STYLE_SIDE_RIGHT => m.right - s(16.0) - bw.round() as i32,
        _ => m.left + ((mw - bw) / 2.0) as i32,
    };
    let top = m.top + ((mh - bh) / 2.0) as i32;
    ov_rc(left, top, left + bw.round() as i32, top + bh.round() as i32)
}

/// Put every card where the current position says it goes.
fn sw_place() {
    let style = ALT_STYLE.get();
    let (mw, w, h) = SW_DIMS.get();
    let mut items = OV_ITEMS.borrow_mut();
    let slots = alt::place(style, items.len(), SW_POS.get(), mw, w, h, sf(1.0));
    let px = |r: [f32; 4]| ov_rc(r[0].round() as i32, r[1].round() as i32, r[2].round() as i32, r[3].round() as i32);
    for (it, sl) in items.iter_mut().zip(slots) {
        it.card = px(sl.card);
        it.thumb = px(sl.thumb);
        it.dim = sl.alpha;
    }
}

/// Icon style: one card per app, its most recent window.
fn sw_one_per_app() {
    let mut seen: Vec<String> = Vec::new();
    let mut items = OV_ITEMS.borrow_mut();
    items.retain(|it| {
        if it.gn > 0 {
            return true; // a group is no app
        }
        let key = if it.app >= 0 { format!("a{}", it.app) } else { sw_icon_key(it).0 };
        let new = !seen.contains(&key);
        if new {
            seen.push(key);
        }
        new
    });
}

/// Panel position while it slides in.
fn sw_present_rc() -> RECT {
    let mut rc = OV_RC.get();
    if alt::anim_for(ALT_STYLE.get(), ALT_ANIM.get()) == alt::ANIM_SLIDE {
        let left = 1.0 - SW_ENTER.get();
        match ALT_STYLE.get() {
            alt::STYLE_SIDE => ov_rc_off(&mut rc, -(left * sf(140.0)) as i32, 0),
            alt::STYLE_SIDE_RIGHT => ov_rc_off(&mut rc, (left * sf(140.0)) as i32, 0),
            _ => ov_rc_off(&mut rc, 0, (left * sf(56.0)) as i32),
        }
    }
    rc
}

/// The previews live in their own window, which moves together with the panel.
fn sw_thumbs_follow() {
    let rc = sw_present_rc();
    let th = OV_TH.get();
    if !th.0.is_null() {
        let _ = unsafe { SetWindowPos(th, None, rc.left, rc.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
    }
}

fn sw_zoom() -> f32 {
    if alt::anim_for(ALT_STYLE.get(), ALT_ANIM.get()) == alt::ANIM_ZOOM { 0.90 + 0.10 * SW_ENTER.get() } else { 1.0 }
}

/// A preview rectangle as shown while the panel zooms in.
fn sw_view_rect(r: RECT) -> RECT {
    let z = sw_zoom();
    if z >= 0.999 {
        return r;
    }
    let rc = OV_RC.get();
    tv_xform_rect(r, (rc.right - rc.left) as f32 / 2.0, (rc.bottom - rc.top) as f32 / 2.0, z, 0.0, 0.0)
}

/// Cards of the icon, reel, carousel and list styles (the panel behind them is already drawn).
fn sw_draw_styled(wf: f32, hf: f32, light: bool, c: &Palette) {
    let style = ALT_STYLE.get();
    let (sel, hot) = (OV_SEL.get(), OV_HOT.get());
    let n = OV_ITEMS.borrow().len();
    let sel_fill = if light { rgba(0, 0, 0, 0.09) } else { rgba(255, 255, 255, 0.15) };
    let hot_fill = if light { rgba(0, 0, 0, 0.045) } else { rgba(255, 255, 255, 0.07) };
    let crad = sf(if style == alt::STYLE_LIST { 10.0 } else { 18.0 });
    // The highlight: slides over the icons, follows the list, and stays put while a reel rolls under it.
    let hl: Option<[f32; 4]> = if style == alt::STYLE_ICONS {
        let of = |r: RECT| [r.left as f32, r.top as f32, r.right as f32, r.bottom as f32];
        SW_GLIDE
            .get()
            .map(|g| {
                let ms = aether_core::anim::scale_ms(SW_GLIDE_MS as f32).max(1.0);
                let t = g.t0.elapsed().as_secs_f32() * 1000.0 / ms;
                let (a, b) = (of(g.from), of(g.to));
                std::array::from_fn(|i| alt::roll(a[i], b[i], t))
            })
            .or_else(|| OV_ITEMS.borrow().get(sel.max(0) as usize).map(|it| of(it.card)))
    } else {
        Some(alt::highlight(style, n, SW_POS.get(), wf, hf, sf(1.0)))
    };
    if let Some(r) = hl {
        fill_rr(r[0], r[1], r[2], r[3], crad, sel_fill, 1.0);
        if style != alt::STYLE_LIST {
            set_color(if light { rgba(0, 0, 0, 0.10) } else { rgba(255, 255, 255, 0.16) }, 1.0);
            ov_outline(&ov_rr(r[0] + 0.5, r[1] + 0.5, r[2] - 0.5, r[3] - 0.5, crad - 0.5), 1.0);
        }
    }
    let thumb_bg = if light { rgba(0, 0, 0, 0.07) } else { rgba(0, 0, 0, 0.30) };
    for i in 0..n {
        let it = OV_ITEMS.borrow()[i];
        let (l, t, r, b) = (it.card.left as f32, it.card.top as f32, it.card.right as f32, it.card.bottom as f32);
        if b <= 0.0 || t >= hf || r <= 0.0 || l >= wf {
            continue;
        }
        let is_sel = i as i32 == sel;
        let is_hot = i as i32 == hot;
        if is_hot && !is_sel {
            fill_rr(l, t, r, b, crad, hot_fill, 1.0);
        }
        match style {
            alt::STYLE_ICONS if it.gn > 0 => {
                let (gw, gh) = (sf(84.0), sf(62.0));
                sw_draw_layout(&it, (l + r - gw) / 2.0, (t + b - gh) / 2.0, gw, gh, light);
            }
            alt::STYLE_ICONS => {
                let sz = sf(76.0);
                sw_draw_item_icon(&it, (l + r - sz) / 2.0, (t + b - sz) / 2.0, sz);
            }
            alt::STYLE_LIST if it.gn > 0 => {
                let (gw, gh) = (sf(38.0), sf(28.0));
                sw_draw_layout(&it, l + sf(7.0), (t + b - gh) / 2.0, gw, gh, light);
                let (x_right, kind_w) = (r - sf(14.0), sf(130.0));
                text(crate::lang::keep(&sw_label(&it)), TF_S.borrow().as_ref(), l + sf(52.0), t, x_right - kind_w - sf(8.0), b, c.text, 1.0);
                text("Side by side", TF_XS.borrow().as_ref(), x_right - kind_w, t, x_right, b, c.sub, 1.0);
            }
            alt::STYLE_LIST => {
                let sz = sf(28.0);
                sw_draw_item_icon(&it, l + sf(12.0), (t + b - sz) / 2.0, sz);
                let app = APPS.borrow().get(it.app.max(0) as usize).filter(|_| it.app >= 0).map(|a| a.name.clone()).unwrap_or_default();
                let title = sw_name(&it);
                let x_right = if is_sel || is_hot { r - sf(40.0) } else { r - sf(14.0) };
                let app_w = if app.is_empty() || app == title { 0.0 } else { sf(130.0) };
                text(crate::lang::keep(&title), TF_S.borrow().as_ref(), l + sf(52.0), t, x_right - app_w - sf(8.0), b, c.text, 1.0);
                if app_w > 0.0 {
                    text(&app, TF_XS.borrow().as_ref(), x_right - app_w, t, x_right, b, c.sub, 1.0);
                }
            }
            _ => {
                let (tl, tt, tx, tb) = (it.thumb.left as f32, it.thumb.top as f32, it.thumb.right as f32, it.thumb.bottom as f32);
                let isz = sf(20.0) * (0.75 + 0.25 * it.dim);
                // A group shows the icons of all its windows.
                let icons = (it.gn as usize).max(1);
                for k in 0..icons {
                    sw_draw_item_icon(&if it.gn > 0 { sw_member(&it, k) } else { it }, tl + sf(2.0) + k as f32 * (isz + sf(3.0)), (t + tt - isz) / 2.0, isz);
                }
                let right = if it.gn == 0 && (is_sel || is_hot) { r - sf(36.0) } else { tx };
                let from = tl + icons as f32 * (isz + sf(3.0)) + sf(7.0);
                text(crate::lang::keep(&sw_label(&it)), TF_S.borrow().as_ref(), from, t, right, tt, c.text, it.dim);
                if it.gn > 0 {
                    for k in 0..it.gn as usize {
                        let m = sw_member_rect(&it, k);
                        let (ml, mt, mr, mb) = (m.left as f32, m.top as f32, m.right as f32, m.bottom as f32);
                        fill_rr(ml, mt, mr, mb, sf(6.0), thumb_bg, it.dim);
                        if (if k == 0 { it.th } else { it.gth[k] }) == 0 {
                            let big = sf(40.0) * it.dim;
                            sw_draw_item_icon(&sw_member(&it, k), (ml + mr - big) / 2.0, (mt + mb - big) / 2.0, big);
                        }
                    }
                    continue;
                }
                fill_rr(tl, tt, tx, tb, sf(10.0), thumb_bg, it.dim);
                // Minimized windows often have an empty preview: show the icon there too.
                if it.th == 0 || unsafe { IsIconic(it.h) }.as_bool() {
                    let big = sf(56.0) * it.dim;
                    sw_draw_item_icon(&it, (tl + tx - big) / 2.0, (tt + tb - big) / 2.0, big);
                }
            }
        }
        if is_sel || is_hot {
            for (_, xr) in sw_x_rects(&it) {
                let hx = is_hot && OV_HOT_X.get();
                let (xl, xt, xx, xb) = (xr.left as f32, xr.top as f32, xr.right as f32, xr.bottom as f32);
                if hx {
                    fill_rr(xl, xt, xx, xb, (xx - xl) / 2.0, rgba(196, 43, 28, 1.0), 1.0);
                }
                let gc = if hx { rgba(255, 255, 255, 1.0) } else { c.text };
                glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), (xl + xx) / 2.0, (xt + xb) / 2.0, sf(9.0), gc, 1.0);
            }
        }
    }
    if style == alt::STYLE_ICONS {
        let shown = if hot >= 0 { hot } else { sel };
        let name = OV_ITEMS.borrow().get(shown.max(0) as usize).copied().map(|it| {
            if it.gn > 0 {
                return sw_label(&it);
            }
            APPS.borrow().get(it.app.max(0) as usize).filter(|_| it.app >= 0).map(|a| a.name.clone()).unwrap_or_else(|| sw_name(&it))
        });
        if let Some(name) = name {
            let (t, b) = alt::icon_name_band(hf, sf(1.0));
            text(crate::lang::keep(&name), TF_SSC.borrow().as_ref(), sf(16.0), t, wf - sf(16.0), b, c.text, 1.0);
        }
    }
}

/// The alpha of the Alt+Tab thumbnails (0–255), which follows the panel's fade. Only cards with a thumbnail.
fn sw_thumb_alpha(a: u8) {
    for it in OV_ITEMS.borrow().iter() {
        let p = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_OPACITY,
            opacity: (a as f32 * it.dim) as u8,
            ..Default::default()
        };
        for t in std::iter::once(it.th).chain(it.gth.iter().copied()) {
            if t != 0 {
                let _ = unsafe { DwmUpdateThumbnailProperties(t, &p) };
            }
        }
    }
}

/// The `SW_ICONS` key and exe of item `it`. Key = the exe when the window has a program with one, otherwise
/// `#<hwnd>`.
fn sw_icon_key(it: &OvItem) -> (String, String) {
    let exe = if it.app < 0 {
        String::new()
    } else {
        APPS.borrow().get(it.app as usize).map(|a| a.exe.clone()).unwrap_or_default()
    };
    let key = if exe.is_empty() { format!("#{}", it.h.0 as usize) } else { exe.clone() };
    (key, exe)
}

/// Loads the large icons of `OV_ITEMS` that aren't in `SW_ICONS` and drops the ones no longer used. From the exe
/// (`sw_big_icon`), otherwise from the window (`window_icon_src`), so that windows without a program have an icon
/// too. UI thread only.
fn sw_load_icons() {
    let px = sf(if ALT_STYLE.get() == alt::STYLE_ICONS { 76.0 } else { SW_BIG_ICON0 }).round() as i32;
    let want: Vec<(String, String, HWND)> = OV_ITEMS
        .borrow()
        .iter()
        .chain(SW_MEMBERS.borrow().iter())
        .map(|it| {
            let (key, exe) = sw_icon_key(it);
            (key, exe, it.h)
        })
        .collect();
    let mut cache = SW_ICONS.borrow_mut();
    static LOADED_PX: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
    if LOADED_PX.replace(px) != px {
        for (_, mut ic) in cache.drain(..) {
            icon_free(&mut ic);
        }
    }
    let mut i = 0;
    while i < cache.len() {
        // `#<hwnd>` entries are always read again: a window handle can be used again for another window.
        if !cache[i].0.starts_with('#') && want.iter().any(|(k, _, _)| *k == cache[i].0) {
            i += 1;
        } else {
            let (_, mut ic) = cache.remove(i);
            icon_free(&mut ic);
        }
    }
    for (key, exe, h) in want {
        if cache.iter().any(|(k, _)| *k == key) {
            continue;
        }
        if !exe.is_empty() {
            // Read beside: until it is here the icon of the taskbar stands in for it.
            use super::icon_worker::{ask, Place, Whose};
            ask(Whose::Switch(key.clone()), vec![Place::Exe(exe.clone()), Place::Name(exe)], px);
            cache.push((key, Icon::default()));
            continue;
        }
        if let Some(src) = window_icon_src(h, px) {
            let mut ic = Icon::default();
            ic.src = Some(src);
            cache.push((key, ic));
        }
    }
}

/// A large icon has been read (icon_worker.rs).
pub fn sw_icon_done(key: &str, src: Option<IWICBitmapSource>) {
    let Some(src) = src else { return };
    if let Some((_, ic)) = SW_ICONS.borrow_mut().iter_mut().find(|(k, _)| k == key) {
        icon_free(ic);
        ic.src = Some(src);
    }
    if OV_MODE.get() == OV_SWITCH && OV_SHOWN.get() {
        ov_render();
    }
}

/// Draws the icon of `it` in (x, y, sz): the large one from `SW_ICONS`, or else its taskbar icon.
fn sw_draw_item_icon(it: &OvItem, x: f32, y: f32, sz: f32) {
    let (key, _) = sw_icon_key(it);
    let pos = SW_ICONS.borrow().iter().position(|(k, i)| *k == key && i.src.is_some());
    match pos {
        Some(p) => draw_icon_at(&mut SW_ICONS.borrow_mut()[p].1, x, y, sz, 1.0),
        None => {
            if it.app < 0 {
                return;
            }
            let mut apps = APPS.borrow_mut();
            let Some(a) = apps.get_mut(it.app as usize) else { return };
            draw_icon_at(&mut a.icon, x, y, sz, 1.0);
        }
    }
}

/// Draws Alt+Tab like Windows does: a translucent rounded panel, one card per program (title above, DWM thumbnail
/// below), and the highlight. Called from `ov_render` in SWITCH mode.
fn ov_render_switch() {
    let ui = OV_UI.get();
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    if ui.0.is_null() {
        return;
    }
    let rc = OV_RC.get();
    let wi = rc.right - rc.left;
    let hi = rc.bottom - rc.top;
    let (wf, hf) = (wi as f32, hi as f32);
    ensure_mem(wi, hi);
    let brc = RECT { left: 0, top: 0, right: wi, bottom: hi };
    if unsafe { rt.BindDC(MEMDC.get(), &brc) }.is_err() {
        return;
    }
    // SAFETY: rt is a valid Direct2D target; BindDC succeeded above.
    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        let z = sw_zoom();
        rt.SetTransform(&windows_numerics::Matrix3x2 {
            M11: z,
            M12: 0.0,
            M21: 0.0,
            M22: z,
            M31: wf * (1.0 - z) / 2.0,
            M32: hf * (1.0 - z) / 2.0,
        });
    }
    let light = LIGHT.get();
    let c = *PALETTE.borrow();
    let sel = OV_SEL.get();
    let hot_i = OV_HOT.get();
    let rad = sw_panel_rad();
    let trad = sf(SW_ROW_RAD0);
    // The blurred background (`sw_blur_capture`) is drawn first; the panel's tint is then more transparent, so that
    // the blur can be seen.
    let blur_ok = sw_blur_draw(&rt, wf, hf, rad);
    let (pa_d, pa_l): (f32, f32) = if blur_ok { (0.55, 0.60) } else { (0.82, 0.88) };
    let panel = if light { rgba(245, 245, 245, pa_l) } else { rgba(30, 30, 30, pa_d) };
    let edge = if light { rgba(0, 0, 0, 0.12) } else { rgba(255, 255, 255, 0.10) };
    let sel_fill = if light { rgba(0, 0, 0, 0.06) } else { rgba(255, 255, 255, 0.10) };
    let hot_fill = if light { rgba(0, 0, 0, 0.03) } else { rgba(255, 255, 255, 0.06) };
    fill_rr(0.0, 0.0, wf, hf, rad, panel, 1.0);
    let rr = ov_rr(0.5, 0.5, wf - 0.5, hf - 0.5, rad);
    set_color(edge, 1.0);
    ov_outline(&rr, 1.0);

    if ALT_STYLE.get() != alt::STYLE_PREVIEWS {
        sw_draw_styled(wf, hf, light, &c);
        sw_end_draw(&rt, ui);
        return;
    }

    // One card per program: the title (small icon + name) at the top, then the thumbnail area. `ov_thumbs` draws the
    // DWM thumbnails above the panel; here only the highlight, the placeholder and the large icon of windows without
    // a thumbnail (minimized).
    let items_n = OV_ITEMS.borrow().len();
    let thumb_bg = if light { rgba(0, 0, 0, 0.06) } else { rgba(0, 0, 0, 0.25) };
    let head_isz = sf(SW_HEAD_ICON0);
    let big_isz = sf(SW_BIG_ICON0);
    // The highlight in motion (`sw_select`): glides from the old card to the new one with a cubic ease-out. Meanwhile
    // the selected card has no highlight of its own.
    let glide_rc: Option<RECT> = SW_GLIDE.get().map(|g| {
        let el = g.t0.elapsed().as_millis();
        let t = (el as f32 / SW_GLIDE_MS as f32).clamp(0.0, 1.0);
        let e = 1.0 - (1.0 - t).powi(3);
        let mix = |a: i32, b: i32| (a as f32 + (b - a) as f32 * e).round() as i32;
        RECT {
            left: mix(g.from.left, g.to.left),
            top: mix(g.from.top, g.to.top),
            right: mix(g.from.right, g.to.right),
            bottom: mix(g.from.bottom, g.to.bottom),
        }
    });
    if let Some(g) = glide_rc {
        fill_rr(g.left as f32, g.top as f32, g.right as f32, g.bottom as f32, trad, sel_fill, 1.0);
    }
    for i in 0..items_n {
        let it = OV_ITEMS.borrow()[i];
        let cr = it.card;
        let (l, t) = (cr.left as f32, cr.top as f32);
        let (r, b) = (cr.right as f32, cr.bottom as f32);
        if b <= 0.0 || t >= hf {
            continue; // cards outside the panel
        }
        if i as i32 == sel {
            if glide_rc.is_none() {
                fill_rr(l, t, r, b, trad, sel_fill, 1.0);
            }
        } else if i as i32 == hot_i {
            fill_rr(l, t, r, b, trad, hot_fill, 1.0);
        }
        let tr = it.thumb;
        let (tl, tt) = (tr.left as f32, tr.top as f32);
        let (tx, tb) = (tr.right as f32, tr.bottom as f32);
        // The title: small icon on the left, title beside it (vertically centered, see `text`), the X button at the
        // right when the card is hovered or selected. A snap group's card divides the title among its members (each
        // with icon, name and X).
        let iy = t + (tt - t - head_isz) / 2.0;
        let show_x = i as i32 == sel || i as i32 == hot_i;
        let xs = sw_x_rects(&it);
        let n_seg = (it.gn as usize).max(1);
        let seg_w = (r - l) / n_seg as f32;
        for k in 0..n_seg {
            let m = if it.gn > 0 { sw_member(&it, k) } else { it };
            let sx = if it.gn > 0 { l + seg_w * k as f32 + sf(6.0) } else { tl };
            let xr = xs[k.min(xs.len() - 1)].1;
            let right = if show_x { xr.left as f32 - sf(4.0) } else if it.gn > 0 { l + seg_w * (k + 1) as f32 - sf(4.0) } else { tx };
            sw_draw_item_icon(&m, sx, iy, head_isz);
            let name = sw_name(&m);
            text(crate::lang::keep(&name), TF_S.borrow().as_ref(), sx + head_isz + sf(SW_TEXT_GAP0), t, right, tt, c.text, 1.0);
            if show_x {
                let hx = i as i32 == hot_i && OV_HOT_X.get() && OV_HOT_M.get() == k as i32;
                if hx {
                    fill_rr(xr.left as f32, xr.top as f32, xr.right as f32, xr.bottom as f32, sf(5.0), rgba(196, 43, 28, 1.0), 1.0);
                }
                let gc = if hx { rgba(255, 255, 255, 1.0) } else { c.text };
                glyph(
                    0xE711,
                    TF_GLYPH_SM.borrow().as_ref(),
                    (xr.left + xr.right) as f32 / 2.0,
                    (xr.top + xr.bottom) as f32 / 2.0,
                    sf(10.0),
                    gc,
                    1.0,
                );
            }
        }
        // Thumbnail area: a placeholder, covered by the DWM thumbnail when there is one.
        fill_rr(tl, tt, tx, tb, trad, thumb_bg, 1.0);
        if it.gn > 0 {
            // Group card: one placeholder per member (each member's DWM thumbnail is drawn above it).
            for k in 0..it.gn as usize {
                let mr = sw_member_rect(&it, k);
                fill_rr(mr.left as f32, mr.top as f32, mr.right as f32, mr.bottom as f32, sf(4.0), thumb_bg, 1.0);
            }
        } else if it.th == 0 {
            // Without a thumbnail (minimized): a large icon in the middle.
            let cx = (tl + tx) / 2.0 - big_isz / 2.0;
            let cy = (tt + tb) / 2.0 - big_isz / 2.0;
            sw_draw_item_icon(&it, cx, cy, big_isz);
        }
    }
    sw_end_draw(&rt, ui);
}

fn sw_end_draw(rt: &ID2D1DCRenderTarget, ui: HWND) {
    // The target is shared with the rest of the shell: leave no scale behind.
    unsafe {
        rt.SetTransform(&windows_numerics::Matrix3x2::identity());
        let _ = rt.EndDraw(None, None);
    }
    layer_present(ui, &sw_present_rc(), SW_ALPHA.get());
}

