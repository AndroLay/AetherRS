// ============================================================================
// Direct2D Drawing Primitives & Declarative `WidgetNode` Renderer
// ============================================================================

fn in_rf(r: &D2D_RECT_F, x: i32, y: i32) -> bool {
    let (xf, yf) = (x as f32, y as f32);
    xf >= r.left && xf < r.right && yf >= r.top && yf < r.bottom
}

fn wg_rrect(l: f32, t: f32, r: f32, b: f32, rad: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT { rect: rf(l, t, r, b), radiusX: rad, radiusY: rad }
}

fn rgb_to_d2d(rgb: u32, a: f32) -> D2D1_COLOR_F {
    rgba(((rgb >> 16) & 0xFF) as i32, ((rgb >> 8) & 0xFF) as i32, (rgb & 0xFF) as i32, a)
}

fn widget_accent_colors(style: WidgetStyle, pal: &Palette) -> (D2D1_COLOR_F, D2D1_COLOR_F) {
    if let Some(rgb) = style.accent_rgb {
        let c = rgb_to_d2d(rgb, 1.0);
        (c, c)
    } else {
        (pal.accent, pal.accent_ink)
    }
}

fn draw_ellipse_br(e: &D2D1_ELLIPSE, width: f32) {
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let brush: &ID2D1Brush = br;
        unsafe { rt.DrawEllipse(e, brush, width, None::<&ID2D1StrokeStyle>) };
    }
}

fn ring_colored(cx: f32, cy: f32, r: f32, v: f32, stroke_col: D2D1_COLOR_F) {
    let pal = *PALETTE.borrow();
    let e = D2D1_ELLIPSE {
        point: Vector2 { X: cx, Y: cy },
        radiusX: r,
        radiusY: r,
    };
    set_color(pal.track, 1.0);
    draw_ellipse_br(&e, sf(5.0));
    if v <= 0.5 {
        return;
    }
    if v >= 99.5 {
        set_color(stroke_col, 1.0);
        draw_ellipse_br(&e, sf(5.0));
        return;
    }

    let pg = {
        let d = D2D.borrow();
        let Some(f) = d.as_ref() else { return };
        match unsafe { f.CreatePathGeometry() } {
            Ok(p) => p,
            Err(_) => return,
        }
    };
    let Ok(sk) = (unsafe { pg.Open() }) else { return };
    let a = (v / 100.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
    let p0 = Vector2 { X: cx, Y: cy - r };
    let p1 = Vector2 { X: cx + r * a.cos(), Y: cy + r * a.sin() };
    let arc = D2D1_ARC_SEGMENT {
        point: p1,
        size: D2D_SIZE_F { width: r, height: r },
        rotationAngle: 0.0,
        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
        arcSize: if v > 50.0 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
    };
    unsafe {
        sk.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
        sk.AddArc(&arc);
        sk.EndFigure(D2D1_FIGURE_END_OPEN);
        let _ = sk.Close();
    }

    let props = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: D2D1_CAP_STYLE_ROUND,
        endCap: D2D1_CAP_STYLE_ROUND,
        dashCap: D2D1_CAP_STYLE_ROUND,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        miterLimit: 10.0,
        dashStyle: D2D1_DASH_STYLE_SOLID,
        dashOffset: 0.0,
    };
    let ss = {
        let d = D2D.borrow();
        let Some(f) = d.as_ref() else { return };
        match unsafe { f.CreateStrokeStyle(&props, None) } {
            Ok(s) => s,
            Err(_) => return,
        }
    };

    set_color(stroke_col, 1.0);
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let geo: &ID2D1Geometry = &pg;
        let brush: &ID2D1Brush = br;
        let _ = unsafe { rt.DrawGeometry(geo, brush, sf(5.0), &ss) };
    }
}

/// Draw the customizable card backdrop for widget pill `pi` (called from `render_pill` in `core_c2.rs`).
pub fn widget_draw_backdrop(pi: i32, fw: f32, fh: f32, rad: f32, hovered: bool) {
    let pal = *PALETTE.borrow();
    let st = wg_style(pi);
    let (acc, _) = widget_accent_colors(st, &pal);

    match st.surface {
        WidgetSurface::Transparent => {
            // Pure floating typography over wallpaper; show subtle hover guide only while hovered.
            if hovered {
                let hover_bg = if LIGHT.get() { rgba(255, 255, 255, 0.22) } else { rgba(255, 255, 255, 0.07) };
                fill_rr(0.0, 0.0, fw, fh, rad, hover_bg, 1.0);
                if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
                    set_color(pal.line, 1.0);
                    let rr = if rad > 0.5 { rad - 0.5 } else { 0.0 };
                    unsafe { rt.DrawRoundedRectangle(&wg_rrect(0.5, 0.5, fw - 0.5, fh - 0.5, rr), br, 1.0, None::<&ID2D1StrokeStyle>) };
                }
            }
        }
        WidgetSurface::Solid => {
            let fill = if LIGHT.get() { rgba(248, 249, 252, 0.96) } else { rgba(24, 26, 32, 0.96) };
            fill_rr(0.0, 0.0, fw, fh, rad, fill, 1.0);
            if st.border {
                if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
                    set_color(pal.line, 1.0);
                    let rr = if rad > 0.5 { rad - 0.5 } else { 0.0 };
                    unsafe { rt.DrawRoundedRectangle(&wg_rrect(0.5, 0.5, fw - 0.5, fh - 0.5, rr), br, 1.0, None::<&ID2D1StrokeStyle>) };
                }
            }
        }
        WidgetSurface::Tinted => {
            let live_wall = super::wallapps::wallapps_active();
            if !live_wall {
                mica_fill(0.0, 0.0, fw, fh, rad);
            }
            let mut fill = pal.veil;
            if live_wall {
                fill.a = if LIGHT.get() { 0.72 } else { 0.66 };
            }
            fill_rr(0.0, 0.0, fw, fh, rad, fill, 1.0);
            let tint_a = if LIGHT.get() { 0.14 } else { 0.16 };
            fill_rr(0.0, 0.0, fw, fh, rad, D2D1_COLOR_F { r: acc.r, g: acc.g, b: acc.b, a: tint_a }, 1.0);
            if st.border {
                if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
                    set_color(D2D1_COLOR_F { r: acc.r, g: acc.g, b: acc.b, a: 0.42 }, 1.0);
                    let rr = if rad > 0.5 { rad - 0.5 } else { 0.0 };
                    unsafe { rt.DrawRoundedRectangle(&wg_rrect(0.5, 0.5, fw - 0.5, fh - 0.5, rr), br, 1.0, None::<&ID2D1StrokeStyle>) };
                }
            }
        }
        WidgetSurface::Glass => {
            if super::wallapps::wallapps_active() {
                // Live wallpaper behind widget: use translucent frosted glass instead of stale static wallpaper Mica.
                let mut fill = pal.veil;
                fill.a = if LIGHT.get() { 0.72 } else { 0.66 };
                fill_rr(0.0, 0.0, fw, fh, rad, fill, 1.0);
                if st.border {
                    if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
                        let rim = if LIGHT.get() { rgba(0, 0, 0, 0.14) } else { rgba(255, 255, 255, 0.22) };
                        set_color(rim, 1.0);
                        let rr = if rad > 0.5 { rad - 0.5 } else { 0.0 };
                        unsafe { rt.DrawRoundedRectangle(&wg_rrect(0.5, 0.5, fw - 0.5, fh - 0.5, rr), br, 1.0, None::<&ID2D1StrokeStyle>) };
                    }
                }
            } else if st.border {
                surface(0.0, 0.0, fw, fh, rad, pal.veil);
            } else {
                mica_fill(0.0, 0.0, fw, fh, rad);
                fill_rr(0.0, 0.0, fw, fh, rad, pal.veil, 1.0);
            }
        }
    }
    if wg_is_edit_mode() {
        // Highlight every widget clearly with an adaptive accent outline while in Desktop Edit Mode.
        let edit_veil = D2D1_COLOR_F { r: acc.r, g: acc.g, b: acc.b, a: if hovered { 0.14 } else { 0.06 } };
        fill_rr(0.0, 0.0, fw, fh, rad, edit_veil, 1.0);
        if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
            let stroke_a = if hovered { 0.95 } else { 0.72 };
            set_color(D2D1_COLOR_F { r: acc.r, g: acc.g, b: acc.b, a: stroke_a }, 1.0);
            let rr = if rad > 1.0 { rad - 1.0 } else { 0.0 };
            unsafe {
                rt.DrawRoundedRectangle(
                    &wg_rrect(1.0, 1.0, fw - 1.0, fh - 1.0, rr),
                    br,
                    sf(2.0).max(1.5),
                    None::<&ID2D1StrokeStyle>,
                );
            }
        }
    }
}

// ============================================================================
// Desktop Widgets Edit Mode Banner & Interactive Widget Gallery Drawer
// ============================================================================

const WG_EDIT_BAR_CLS: PCWSTR = w!("AetherRSWidgetEditBar");
const WG_GALLERY_CLS: PCWSTR = w!("AetherRSWidgetGallery");
static WG_EDIT_BAR_DOWN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
static WG_EDIT_BAR_TRACK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

fn wg_edit_bar_btn_rects(w: f32, h: f32) -> [D2D_RECT_F; 4] {
    let pad = sf(10.0);
    let bh = sf(30.0);
    let bt = (h - bh) * 0.5;
    let bb = bt + bh;
    let done_w = sf(84.0);
    let snap_w = sf(84.0);
    let arr_w = sf(98.0);
    let add_w = sf(108.0);
    let gap = sf(7.0);
    let r3 = w - pad;
    let l3 = r3 - done_w;
    let r2 = l3 - gap;
    let l2 = r2 - snap_w;
    let r1 = l2 - gap;
    let l1 = r1 - arr_w;
    let r0 = l1 - gap;
    let l0 = r0 - add_w;
    [
        rf(l0, bt, r0, bb), // 0: + Add widget
        rf(l1, bt, r1, bb), // 1: Auto-arrange
        rf(l2, bt, r2, bb), // 2: Snap: On/Off
        rf(l3, bt, r3, bb), // 3: ✓ Done
    ]
}

fn wg_edit_bar_paint(h: HWND) {
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let (cw, ch) = (rc.right - rc.left, rc.bottom - rc.top);
    if cw <= 0 || ch <= 0 {
        return;
    }
    let mut ps = windows::Win32::Graphics::Gdi::PAINTSTRUCT::default();
    let hdc = unsafe { windows::Win32::Graphics::Gdi::BeginPaint(h, &mut ps) };
    let (fw, fh) = (cw as f32, ch as f32);
    if !MEMDC.get().0.is_null() {
        ensure_mem(cw, ch);
        let rt_opt = RT.borrow().clone();
        if let Some(rt) = rt_opt {
            let br = RECT { left: 0, top: 0, right: cw, bottom: ch };
            if unsafe { rt.BindDC(MEMDC.get(), &br) }.is_ok() {
                unsafe {
                    rt.BeginDraw();
                    rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
                }
                let pal = *PALETTE.borrow();
                let light = LIGHT.get();
                let rad = fh * 0.5;
                let bg = if light { rgba(250, 251, 254, 0.96) } else { rgba(24, 26, 34, 0.96) };
                fill_rr(0.0, 0.0, fw, fh, rad, bg, 1.0);
                // Subtle adaptive accent tint + crisp glass rim
                fill_rr(
                    0.0,
                    0.0,
                    fw,
                    fh,
                    rad,
                    D2D1_COLOR_F { r: pal.accent.r, g: pal.accent.g, b: pal.accent.b, a: if light { 0.04 } else { 0.06 } },
                    1.0,
                );
                if let Some(br_d2) = BR.borrow().as_ref() {
                    set_color(if light { rgba(15, 23, 42, 0.14) } else { rgba(255, 255, 255, 0.16) }, 1.0);
                    unsafe {
                        rt.DrawRoundedRectangle(
                            &wg_rrect(0.75, 0.75, fw - 0.75, fh - 0.75, (rad - 0.75).max(0.0)),
                            br_d2,
                            sf(1.2).max(1.0),
                            None::<&ID2D1StrokeStyle>,
                        );
                    }
                }
                let btns = wg_edit_bar_btn_rects(fw, fh);
                let hov = WG_EDIT_BAR_HOVER.get();
                let down = WG_EDIT_BAR_DOWN.get();
                let gal_open = WG_GALLERY_OPEN.get();
                let badge_cx = sf(24.0);
                let badge_cy = fh * 0.5;
                fill_rr(badge_cx - sf(12.0), badge_cy - sf(12.0), badge_cx + sf(12.0), badge_cy + sf(12.0), sf(12.0), pal.accent_soft, 1.0);
                glyph(0xE70F, TF_GLYPH_SM.borrow().as_ref(), badge_cx, badge_cy, sf(8.5), pal.accent, 1.0);
                text(
                    "Edit desktop  \u{00B7}  Drag to arrange",
                    TF_SS.borrow().as_ref(),
                    sf(43.0),
                    0.0,
                    btns[0].left - sf(8.0),
                    fh,
                    pal.text,
                    1.0,
                );
                let snap_on = BOARD.borrow().config.snap_to_grid;
                let labels = [
                    if gal_open { "Close list" } else { "+ Add widget" },
                    "Auto-arrange",
                    if snap_on { "Snap: On" } else { "Snap: Off" },
                    "Done",
                ];
                for (i, b) in btns.iter().enumerate() {
                    let is_done = i == 3;
                    let is_add = i == 0;
                    let is_hov = hov == i as i32;
                    let is_down = down == i as i32;
                    let dy = if is_down { sf(0.8) } else { 0.0 };
                    let br_r = rf(b.left, b.top + dy, b.right, b.bottom + dy);
                    let brad = sf(15.0);

                    if is_done {
                        // Harmonious high-contrast interactive Emerald/Teal "Done" pill (distinct, inviting, tactile!)
                        let base = if light { rgba(16, 148, 92, 1.0) } else { rgba(34, 197, 122, 1.0) };
                        let hot_c = if light { rgba(13, 168, 102, 1.0) } else { rgba(56, 218, 142, 1.0) };
                        let prs_c = if light { rgba(12, 124, 76, 1.0) } else { rgba(24, 168, 102, 1.0) };
                        let fill = if is_down { prs_c } else if is_hov { hot_c } else { base };
                        let ink = if light { rgba(255, 255, 255, 1.0) } else { rgba(10, 22, 16, 1.0) };
                        if is_hov && !is_down {
                            // Subtle outer halo glow on hover
                            fill_rr(br_r.left - sf(1.5), br_r.top - sf(1.5), br_r.right + sf(1.5), br_r.bottom + sf(1.5), brad + sf(1.5), base, 0.28);
                        }
                        fill_rr(br_r.left, br_r.top, br_r.right, br_r.bottom, brad, fill, 1.0);
                        if let Some(br_d2) = BR.borrow().as_ref() {
                            set_color(rgba(255, 255, 255, if is_hov { 0.45 } else { 0.22 }), 1.0);
                            unsafe {
                                rt.DrawRoundedRectangle(
                                    &wg_rrect(br_r.left + 0.5, br_r.top + 0.5, br_r.right - 0.5, br_r.bottom - 0.5, brad - 0.5),
                                    br_d2,
                                    1.0,
                                    None::<&ID2D1StrokeStyle>,
                                );
                            }
                        }
                        let gcx = br_r.left + sf(22.0);
                        let gcy = (br_r.top + br_r.bottom) * 0.5;
                        glyph(0xE73E, TF_GLYPH_SM.borrow().as_ref(), gcx, gcy, sf(8.0), ink, 1.0);
                        text(labels[i], TF_SS.borrow().as_ref(), br_r.left + sf(34.0), br_r.top, br_r.right - sf(10.0), br_r.bottom, ink, 1.0);
                    } else {
                        let fill = if is_add && (gal_open || is_hov) {
                            D2D1_COLOR_F { r: pal.accent.r, g: pal.accent.g, b: pal.accent.b, a: if is_down { 0.28 } else { 0.22 } }
                        } else if is_down {
                            pal.chip_hover
                        } else if is_hov {
                            pal.chip_hover
                        } else if is_add {
                            pal.accent_soft
                        } else {
                            pal.chip
                        };
                        let fg = if is_add { pal.accent } else { pal.text };
                        fill_rr(br_r.left, br_r.top, br_r.right, br_r.bottom, brad, fill, 1.0);
                        if let Some(br_d2) = BR.borrow().as_ref() {
                            let rim = if is_hov {
                                if is_add { pal.accent } else { pal.line }
                            } else {
                                pal.line
                            };
                            set_color(rim, if is_hov { 0.75 } else { 0.45 });
                            unsafe {
                                rt.DrawRoundedRectangle(
                                    &wg_rrect(br_r.left + 0.5, br_r.top + 0.5, br_r.right - 0.5, br_r.bottom - 0.5, brad - 0.5),
                                    br_d2,
                                    1.0,
                                    None::<&ID2D1StrokeStyle>,
                                );
                            }
                        }
                        text(labels[i], TF_SSC.borrow().as_ref(), br_r.left, br_r.top, br_r.right, br_r.bottom, fg, 1.0);
                    }
                }
                let _ = unsafe { rt.EndDraw(None, None) };
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::BitBlt(
                        hdc,
                        0,
                        0,
                        cw,
                        ch,
                        Some(MEMDC.get()),
                        0,
                        0,
                        windows::Win32::Graphics::Gdi::SRCCOPY,
                    );
                }
            }
        }
    }
    let _ = unsafe { windows::Win32::Graphics::Gdi::EndPaint(h, &ps) };
}

unsafe extern "system" fn wg_edit_bar_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            wg_edit_bar_paint(h);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_SETCURSOR => {
            if WG_EDIT_BAR_HOVER.get() >= 0 {
                if let Ok(cur) = LoadCursorW(None, IDC_HAND) {
                    let _ = SetCursor(Some(cur));
                    return LRESULT(1);
                }
            }
            DefWindowProcW(h, msg, wp, lp)
        }
        WM_MOUSEMOVE => {
            if !WG_EDIT_BAR_TRACK.get() {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                if TrackMouseEvent(&mut tme).is_ok() {
                    WG_EDIT_BAR_TRACK.set(true);
                }
            }
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetClientRect(h, &mut rc);
            let btns = wg_edit_bar_btn_rects((rc.right - rc.left) as f32, (rc.bottom - rc.top) as f32);
            let mut hit = -1;
            for (i, b) in btns.iter().enumerate() {
                if in_rf(b, x, y) {
                    hit = i as i32;
                    break;
                }
            }
            if WG_EDIT_BAR_HOVER.get() != hit {
                WG_EDIT_BAR_HOVER.set(hit);
                let _ = InvalidateRect(Some(h), None, false);
            }
            LRESULT(0)
        }
        windows::Win32::UI::Controls::WM_MOUSELEAVE => {
            WG_EDIT_BAR_TRACK.set(false);
            if WG_EDIT_BAR_HOVER.get() != -1 || WG_EDIT_BAR_DOWN.get() != -1 {
                WG_EDIT_BAR_HOVER.set(-1);
                WG_EDIT_BAR_DOWN.set(-1);
                let _ = InvalidateRect(Some(h), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetClientRect(h, &mut rc);
            let btns = wg_edit_bar_btn_rects((rc.right - rc.left) as f32, (rc.bottom - rc.top) as f32);
            let mut hit = -1;
            for (i, b) in btns.iter().enumerate() {
                if in_rf(b, x, y) {
                    hit = i as i32;
                    break;
                }
            }
            WG_EDIT_BAR_DOWN.set(hit);
            let _ = InvalidateRect(Some(h), None, false);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            WG_EDIT_BAR_DOWN.set(-1);
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetClientRect(h, &mut rc);
            let btns = wg_edit_bar_btn_rects((rc.right - rc.left) as f32, (rc.bottom - rc.top) as f32);
            if in_rf(&btns[0], x, y) {
                wg_gallery_show(!WG_GALLERY_OPEN.get());
                let _ = InvalidateRect(Some(h), None, false);
            } else if in_rf(&btns[1], x, y) {
                let _ = wg_handle_desktop_cmd(CMD_DESK_AUTOARRANGE);
                let _ = InvalidateRect(Some(h), None, false);
            } else if in_rf(&btns[2], x, y) {
                let _ = wg_handle_desktop_cmd(CMD_DESK_SNAP);
                let _ = InvalidateRect(Some(h), None, false);
            } else if in_rf(&btns[3], x, y) {
                wg_set_edit_mode(false);
            } else {
                let _ = InvalidateRect(Some(h), None, false);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wp.0 == VK_ESCAPE.0 as usize {
                if WG_GALLERY_OPEN.get() {
                    wg_gallery_show(false);
                    let _ = InvalidateRect(Some(h), None, false);
                } else {
                    wg_set_edit_mode(false);
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

struct GalleryCardInfo {
    id: String,
    title: String,
    desc: String,
    glyph: u16,
    enabled: bool,
}

fn gallery_cards() -> Vec<GalleryCardInfo> {
    let board = BOARD.borrow();
    let mut out = Vec::new();
    for def in BUILTIN_WIDGETS {
        let (desc, gl) = match def.id {
            "system" => ("CPU, RAM & GPU live rings", 0xE9D9u16),
            "calendar" => ("Monthly calendar grid", 0xE787u16),
            "media" => ("Music, video, lyrics & controls", 0xE8D6u16),
            "clock" => ("Digital clock, date & timezone", 0xE823u16),
            "agenda" => ("Synced iCal events & alerts", 0xE8FDu16),
            "battery" => ("Battery level & power status", 0xE83Fu16),
            "notes" => ("Quick editable desktop notes", 0xE70Bu16),
            "shortcuts" => ("One-click Files, Search & apps", 0xE71Du16),
            _ => ("Built-in desktop widget", 0xF246u16),
        };
        let enabled = board.get(def.id).map_or(def.default_enabled, |p| p.enabled);
        out.push(GalleryCardInfo {
            id: def.id.to_string(),
            title: def.label.to_string(),
            desc: desc.to_string(),
            glyph: gl,
            enabled,
        });
    }
    for sp in EXTERNAL_SPECS.borrow().iter() {
        let enabled = board.get(&sp.id).map_or(true, |p| p.enabled);
        out.push(GalleryCardInfo {
            id: sp.id.clone(),
            title: sp.title.clone(),
            desc: "External SDK widget".to_string(),
            glyph: 0xF246u16,
            enabled,
        });
    }
    out
}

fn gallery_layout(n_cards: usize, fw: f32) -> (Vec<D2D_RECT_F>, [D2D_RECT_F; 5], f32) {
    let pad = sf(16.0);
    let gap = sf(10.0);
    let head_h = sf(52.0);
    let card_h = sf(108.0);
    let cols = 2usize;
    let cw = (fw - pad * 2.0 - gap) / 2.0;
    let mut rects = Vec::with_capacity(n_cards);
    for i in 0..n_cards {
        let c = i % cols;
        let r = i / cols;
        let l = pad + c as f32 * (cw + gap);
        let t = head_h + r as f32 * (card_h + gap);
        rects.push(rf(l, t, l + cw, t + card_h));
    }
    let rows = n_cards.div_ceil(cols).max(1);
    let foot_top = head_h + rows as f32 * (card_h + gap) + sf(6.0);
    let bt = foot_top + sf(12.0);
    let bb = bt + sf(28.0);
    let widths = [sf(72.0), sf(94.0), sf(64.0), sf(68.0), sf(86.0)];
    let mut x = pad + sf(62.0);
    let mut fbtns = [rf(0.0, 0.0, 0.0, 0.0); 5];
    for (i, &w) in widths.iter().enumerate() {
        fbtns[i] = rf(x, bt, x + w, bb);
        x += w + sf(6.0);
    }
    let total_h = bb + pad;
    (rects, fbtns, total_h)
}

/// Draw a live miniature visual preview of each widget inside its Widget Gallery card.
fn draw_gallery_mini_preview(id: &str, r: &D2D_RECT_F, pal: &Palette) {
    let bg = if LIGHT.get() { rgba(255, 255, 255, 0.72) } else { rgba(16, 18, 24, 0.76) };
    fill_rr(r.left, r.top, r.right, r.bottom, sf(8.0), bg, 1.0);
    let pw = r.right - r.left;
    let ph = r.bottom - r.top;
    let cy = r.top + ph * 0.5;
    match id {
        "system" => {
            let vals = [CPU.get().max(18.0), RAM.get().max(42.0), GPU.get().max(12.0)];
            let labs = ["CPU", "RAM", "GPU"];
            for i in 0..3 {
                let cx = r.left + pw * (i as f32 + 0.5) / 3.0;
                let rad = sf(11.0);
                let e = D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy - sf(3.0) }, radiusX: rad, radiusY: rad };
                set_color(pal.track, 1.0);
                draw_ellipse_br(&e, sf(2.6));
                set_color(pal.accent, 0.9);
                draw_ellipse_br(&e, sf(2.6) * (vals[i] / 100.0).clamp(0.35, 1.0));
                text(labs[i], TF_XSC.borrow().as_ref(), cx - sf(18.0), cy + sf(9.0), cx + sf(18.0), r.bottom - sf(2.0), pal.sub, 1.0);
            }
        }
        "calendar" => {
            let now = unsafe { GetLocalTime() };
            let m_txt = format!("{:02}/{}", now.wMonth, now.wYear);
            text(&m_txt, TF_XS.borrow().as_ref(), r.left + sf(8.0), r.top + sf(4.0), r.right - sf(8.0), r.top + sf(18.0), pal.text, 1.0);
            let gx = r.left + sf(8.0);
            let cw = (pw - sf(16.0)) / 7.0;
            for row in 0..3 {
                for col in 0..7 {
                    let x = gx + col as f32 * cw + cw * 0.5;
                    let y = r.top + sf(22.0) + row as f32 * sf(10.0);
                    let is_hi = row == 1 && col == 3;
                    let dr = if is_hi { sf(3.8) } else { sf(1.8) };
                    fill_rr(x - dr, y - dr, x + dr, y + dr, dr, if is_hi { pal.accent } else { pal.sub2 }, 1.0);
                }
            }
        }
        "media" => {
            let art = sf(34.0);
            let al = r.left + sf(8.0);
            let at = cy - art * 0.5;
            if MEDIA.borrow().title[0] != 0 {
                draw_art(al, at, art);
            } else {
                fill_rr(al, at, al + art, at + art, sf(7.0), pal.accent_soft, 1.0);
                glyph(0xE8D6, TF_GLYPH.borrow().as_ref(), al + art * 0.5, cy, sf(10.0), pal.accent, 1.0);
            }
            let tx = al + art + sf(8.0);
            let title_raw = {
                let m = MEDIA.borrow();
                let n = m.title.iter().position(|&c| c == 0).unwrap_or(m.title.len());
                String::from_utf16_lossy(&m.title[..n])
            };
            let show_t = if title_raw.is_empty() { "Music & Video" } else { title_raw.as_str() };
            text(show_t, TF_XS.borrow().as_ref(), tx, r.top + sf(7.0), r.right - sf(8.0), r.top + sf(22.0), pal.text, 1.0);
            let py = r.top + sf(28.0);
            fill_rr(tx, py, r.right - sf(10.0), py + sf(3.0), sf(1.5), pal.track, 1.0);
            fill_rr(tx, py, tx + (r.right - sf(10.0) - tx) * 0.55, py + sf(3.0), sf(1.5), pal.accent, 1.0);
            for i in 0..3 {
                let gx = tx + sf(12.0) + i as f32 * sf(22.0);
                let g = [0xE892u16, 0xE768, 0xE893][i];
                glyph(g, TF_GLYPH_SM.borrow().as_ref(), gx, r.bottom - sf(10.0), sf(7.0), if i == 1 { pal.accent } else { pal.sub }, 1.0);
            }
        }
        "clock" => {
            let tm = TIME.borrow().clone();
            let dt = DATE_SHORT.borrow().clone();
            text(&tm, TF_B.borrow().as_ref(), r.left + sf(10.0), r.top + sf(6.0), r.right - sf(10.0), r.top + sf(32.0), pal.text, 1.0);
            text(&dt, TF_XS.borrow().as_ref(), r.left + sf(10.0), r.top + sf(32.0), r.right - sf(10.0), r.bottom - sf(4.0), pal.accent, 1.0);
        }
        "agenda" => {
            for i in 0..2 {
                let y = r.top + sf(9.0) + i as f32 * sf(18.0);
                fill_rr(r.left + sf(8.0), y, r.left + sf(11.0), y + sf(12.0), sf(1.5), pal.accent, 0.9);
                let wbar = if i == 0 { pw * 0.62 } else { pw * 0.45 };
                fill_rr(r.left + sf(17.0), y + sf(2.0), r.left + sf(17.0) + wbar, y + sf(10.0), sf(4.0), pal.chip_hover, 1.0);
            }
        }
        "battery" => {
            let pct = if HAS_BAT.get() { BAT.get().clamp(0, 100) } else { 85 };
            let txt = format!("{pct}%");
            text(&txt, TF_SS.borrow().as_ref(), r.left + sf(10.0), r.top + sf(8.0), r.left + sf(60.0), r.top + sf(26.0), pal.text, 1.0);
            let bl = r.left + sf(10.0);
            let br = r.right - sf(10.0);
            let by = r.top + sf(32.0);
            fill_rr(bl, by, br, by + sf(8.0), sf(4.0), pal.track, 1.0);
            fill_rr(bl, by, bl + (br - bl) * (pct as f32 / 100.0), by + sf(8.0), sf(4.0), pal.accent, 1.0);
        }
        "notes" => {
            for i in 0..3 {
                let y = r.top + sf(10.0) + i as f32 * sf(12.0);
                let wbar = pw * [0.72, 0.56, 0.42][i];
                fill_rr(r.left + sf(10.0), y, r.left + sf(10.0) + wbar, y + sf(5.0), sf(2.5), if i == 0 { pal.accent } else { pal.sub2 }, 0.75);
            }
        }
        "shortcuts" => {
            let gap = sf(5.0);
            let bw = (pw - sf(16.0) - gap * 3.0) / 4.0;
            let gls = [0xE8B7u16, 0xE721, 0xE9D9, 0xE713];
            for (i, &g) in gls.iter().enumerate() {
                let x = r.left + sf(8.0) + i as f32 * (bw + gap);
                fill_rr(x, r.top + sf(10.0), x + bw, r.bottom - sf(10.0), sf(6.0), pal.chip_hover, 1.0);
                glyph(g, TF_GLYPH_SM.borrow().as_ref(), x + bw * 0.5, cy, sf(8.0), pal.accent, 1.0);
            }
        }
        _ => {
            glyph(0xF246, TF_GLYPH.borrow().as_ref(), r.left + pw * 0.5, cy, sf(12.0), pal.accent, 1.0);
        }
    }
}

fn wg_gallery_paint(h: HWND) {
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let (cw, ch) = (rc.right - rc.left, rc.bottom - rc.top);
    let mut ps = windows::Win32::Graphics::Gdi::PAINTSTRUCT::default();
    let hdc = unsafe { windows::Win32::Graphics::Gdi::BeginPaint(h, &mut ps) };
    if cw <= 0 || ch <= 0 {
        let _ = unsafe { windows::Win32::Graphics::Gdi::EndPaint(h, &ps) };
        return;
    }
    let cards = gallery_cards();
    let (fw, fh) = (cw as f32, ch as f32);
    let (crects, fbtns, _) = gallery_layout(cards.len(), fw);
    let hov = WG_GALLERY_HOVER.get();

    if !MEMDC.get().0.is_null() {
        ensure_mem(cw, ch);
        let rt_opt = RT.borrow().clone();
        if let Some(rt) = rt_opt {
            let br = RECT { left: 0, top: 0, right: cw, bottom: ch };
            if unsafe { rt.BindDC(MEMDC.get(), &br) }.is_ok() {
                unsafe {
                    rt.BeginDraw();
                    rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
                }
                let pal = *PALETTE.borrow();
                let bg = if LIGHT.get() { rgba(247, 249, 253, 0.98) } else { rgba(26, 28, 36, 0.98) };
                fill_rr(0.0, 0.0, fw, fh, sf(14.0), bg, 1.0);
                if let Some(br_d2) = BR.borrow().as_ref() {
                    set_color(pal.line, 1.0);
                    unsafe {
                        rt.DrawRoundedRectangle(
                            &wg_rrect(0.5, 0.5, fw - 0.5, fh - 0.5, sf(13.5)),
                            br_d2,
                            1.0,
                            None::<&ID2D1StrokeStyle>,
                        );
                    }
                }
                let pad = sf(16.0);
                text("Add & manage desktop widgets", TF_B.borrow().as_ref(), pad, sf(10.0), fw - pad, sf(32.0), pal.text, 1.0);
                text(
                    "Click any widget below to add or remove it on your desktop",
                    TF_XS.borrow().as_ref(),
                    pad,
                    sf(30.0),
                    fw - pad,
                    sf(46.0),
                    pal.sub,
                    1.0,
                );

                for (i, (c, r)) in cards.iter().zip(crects.iter()).enumerate() {
                    let hot = hov == i as i32;
                    let card_bg = if hot {
                        pal.chip_hover
                    } else if c.enabled {
                        pal.accent_soft
                    } else {
                        pal.chip
                    };
                    fill_rr(r.left, r.top, r.right, r.bottom, sf(10.0), card_bg, 1.0);
                    if c.enabled {
                        if let Some(br_d2) = BR.borrow().as_ref() {
                            set_color(pal.accent, 0.55);
                            unsafe {
                                rt.DrawRoundedRectangle(
                                    &wg_rrect(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5, sf(9.5)),
                                    br_d2,
                                    1.0,
                                    None::<&ID2D1StrokeStyle>,
                                );
                            }
                        }
                    }
                    // Top row: widget title + "+ Add / ✓ Added" pill
                    let pill_w = sf(68.0);
                    let pill_l = r.right - pill_w - sf(10.0);
                    let pill_t = r.top + sf(8.0);
                    let pill_b = pill_t + sf(22.0);
                    text(
                        &c.title,
                        TF_SS.borrow().as_ref(),
                        r.left + sf(10.0),
                        r.top + sf(7.0),
                        pill_l - sf(6.0),
                        r.top + sf(27.0),
                        pal.text,
                        1.0,
                    );
                    let pill_bg = if c.enabled { pal.chip_hover } else { pal.accent };
                    let pill_fg = if c.enabled { pal.text } else { pal.accent_ink };
                    let pill_lbl = if c.enabled { "\u{2713} Added" } else { "+ Add" };
                    fill_rr(pill_l, pill_t, r.right - sf(10.0), pill_b, sf(11.0), pill_bg, 0.95);
                    text(pill_lbl, TF_XSC.borrow().as_ref(), pill_l, pill_t, r.right - sf(10.0), pill_b, pill_fg, 1.0);

                    // Live miniature visual preview of how the widget appears on the desktop
                    let prev_r = rf(r.left + sf(10.0), r.top + sf(36.0), r.right - sf(10.0), r.bottom - sf(10.0));
                    draw_gallery_mini_preview(&c.id, &prev_r, &pal);
                }

                // Footer separator + Presets row
                let sep_y = fbtns[0].top - sf(10.0);
                fill_rr(pad, sep_y, fw - pad, sep_y + 1.0, 0.0, pal.sep, 1.0);
                text("Presets:", TF_XS.borrow().as_ref(), pad, fbtns[0].top, pad + sf(58.0), fbtns[0].bottom, pal.sub, 1.0);
                let flabels = ["Minimal", "Productivity", "Power", "Reset", "widgets.ini"];
                for (i, b) in fbtns.iter().enumerate() {
                    let hot = hov == 100 + i as i32;
                    fill_rr(b.left, b.top, b.right, b.bottom, sf(14.0), if hot { pal.chip_hover } else { pal.chip }, 1.0);
                    text(flabels[i], TF_XSC.borrow().as_ref(), b.left, b.top, b.right, b.bottom, pal.text, 1.0);
                }

                let _ = unsafe { rt.EndDraw(None, None) };
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::BitBlt(
                        hdc,
                        0,
                        0,
                        cw,
                        ch,
                        Some(MEMDC.get()),
                        0,
                        0,
                        windows::Win32::Graphics::Gdi::SRCCOPY,
                    );
                }
            }
        }
    }
    let _ = unsafe { windows::Win32::Graphics::Gdi::EndPaint(h, &ps) };
}

unsafe extern "system" fn wg_gallery_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            wg_gallery_paint(h);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEMOVE => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetClientRect(h, &mut rc);
            let cards = gallery_cards();
            let (crects, fbtns, _) = gallery_layout(cards.len(), (rc.right - rc.left) as f32);
            let mut hit = -1;
            for (i, r) in crects.iter().enumerate() {
                if in_rf(r, x, y) {
                    hit = i as i32;
                    break;
                }
            }
            if hit < 0 {
                for (i, b) in fbtns.iter().enumerate() {
                    if in_rf(b, x, y) {
                        hit = 100 + i as i32;
                        break;
                    }
                }
            }
            if WG_GALLERY_HOVER.get() != hit {
                WG_GALLERY_HOVER.set(hit);
                let _ = InvalidateRect(Some(h), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetClientRect(h, &mut rc);
            let cards = gallery_cards();
            let (crects, fbtns, _) = gallery_layout(cards.len(), (rc.right - rc.left) as f32);
            for (i, r) in crects.iter().enumerate() {
                if in_rf(r, x, y) {
                    let _ = wg_handle_desktop_cmd(CMD_DESK_WIDGET_FIRST + i as i32);
                    let _ = InvalidateRect(Some(h), None, false);
                    return LRESULT(0);
                }
            }
            for (i, b) in fbtns.iter().enumerate() {
                if in_rf(b, x, y) {
                    let cmd = match i {
                        0 => CMD_DESK_PRESET_MIN,
                        1 => CMD_DESK_PRESET_PROD,
                        2 => CMD_DESK_PRESET_POWER,
                        3 => CMD_DESK_RESET_ALL,
                        _ => CMD_DESK_OPEN_INI,
                    };
                    let _ = wg_handle_desktop_cmd(cmd);
                    let _ = InvalidateRect(Some(h), None, false);
                    return LRESULT(0);
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wp.0 == VK_ESCAPE.0 as usize {
                wg_gallery_show(false);
                let bar = WG_EDIT_BAR.get();
                if !bar.0.is_null() {
                    let _ = InvalidateRect(Some(bar), None, false);
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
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
    let wa = super::monitors::target_monitor().work;
    let cards = gallery_cards();
    let gw = s(620.0).min((wa.right - wa.left - s(24.0)).max(s(460.0)));
    let (_, _, gh_f) = gallery_layout(cards.len(), gw as f32);
    let gh = (gh_f.ceil() as i32).min(wa.bottom - wa.top - s(130.0));
    let gx = wa.left + ((wa.right - wa.left) - gw) / 2;
    let gy = wa.top + s(108.0);

    let hwnd = if cur.0.is_null() {
        reg_class(WG_GALLERY_CLS, Some(wg_gallery_proc), WNDCLASS_STYLES(0), true);
        let h = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                WG_GALLERY_CLS,
                w!("AetherRS Widget Gallery"),
                WS_POPUP,
                gx,
                gy,
                gw,
                gh,
                None,
                None,
                Some(HI.get()),
                None,
            )
        }
        .unwrap_or(HWND(std::ptr::null_mut()));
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

fn wg_edit_bar_show(show: bool) {
    let cur = WG_EDIT_BAR.get();
    if !show {
        wg_gallery_show(false);
        if !cur.0.is_null() {
            let _ = unsafe { ShowWindow(cur, SW_HIDE) };
        }
        WG_EDIT_BAR_HOVER.set(-1);
        return;
    }
    let wa = super::monitors::target_monitor().work;
    let bw = s(720.0).min((wa.right - wa.left - s(24.0)).max(s(480.0)));
    let bh = s(44.0);
    let bx = wa.left + ((wa.right - wa.left) - bw) / 2;
    let by = wa.top + s(56.0);
    let hwnd = if cur.0.is_null() {
        reg_class(WG_EDIT_BAR_CLS, Some(wg_edit_bar_proc), WNDCLASS_STYLES(0), true);
        let h = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                WG_EDIT_BAR_CLS,
                w!("AetherRS Widget Edit Mode"),
                WS_POPUP,
                bx,
                by,
                bw,
                bh,
                None,
                None,
                Some(HI.get()),
                None,
            )
        }
        .unwrap_or(HWND(std::ptr::null_mut()));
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
            WG_EDIT_BAR.set(h);
        }
        h
    } else {
        cur
    };
    if !hwnd.0.is_null() {
        let _ = unsafe {
            SetWindowPos(hwnd, Some(HWND_TOPMOST), bx, by, bw, bh, SWP_SHOWWINDOW)
        };
        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
    }
}

/// Enter or exit Desktop Widget Edit Mode. Exiting saves positions and locks all widgets against drag/resize.
pub fn wg_set_edit_mode(on: bool) {
    if on {
        if !WIDGETS.get() {
            WIDGETS.set(true);
            save_settings();
            relayout();
        }
        WG_EDIT_MODE.set(true);
        wg_edit_bar_show(true);
    } else {
        WG_EDIT_MODE.set(false);
        wg_edit_bar_show(false);
        widgets_save();
    }
    invalidate_pills(false, true);
}

/// Toggle Desktop Widget Edit Mode on/off.
pub fn wg_toggle_edit_mode() {
    wg_set_edit_mode(!wg_is_edit_mode());
}

/// Render a declarative `WidgetNode` slice natively in Direct2D and record clickable action hit boxes.
fn draw_nodes(slot: usize, nodes: &[WidgetNode], style: WidgetStyle, w: f32, h: f32) {
    let pal = *PALETTE.borrow();
    let (acc, acc_ink) = widget_accent_colors(style, &pal);
    let pad = sf(16.0);
    let inner_w = (w - 2.0 * pad).max(sf(40.0));
    let mut y = sf(13.0);
    let max_y = h - sf(10.0);
    let mut hits: Vec<ActionHit> = Vec::new();

    for node in nodes {
        if y >= max_y {
            break;
        }
        match node {
            WidgetNode::Header { title, subtitle, badge } => {
                let mut right_edge = w - pad;
                if let Some(b) = badge {
                    let bw = ((b.chars().count() as f32) * sf(6.4) + sf(16.0)).clamp(sf(36.0), sf(88.0));
                    let bx = w - pad - bw;
                    let pill_bg = D2D1_COLOR_F { r: acc.r, g: acc.g, b: acc.b, a: 0.20 };
                    fill_rr(bx, y + sf(1.0), w - pad, y + sf(19.0), sf(9.0), pill_bg, 1.0);
                    text(b, TF_XSC.borrow().as_ref(), bx, y + sf(1.0), w - pad, y + sf(19.0), acc_ink, 1.0);
                    right_edge = bx - sf(6.0);
                }
                text(title, TF_H.borrow().as_ref(), pad, y, right_edge, y + sf(20.0), pal.text, 1.0);
                y += sf(21.0);
                if let Some(sub) = subtitle {
                    text(sub, TF_XS.borrow().as_ref(), pad, y, w - pad, y + sf(15.0), pal.sub, 1.0);
                    y += sf(16.0);
                }
                y += sf(4.0);
            }
            WidgetNode::BigStat { value, label, accent } => {
                let col = if *accent { acc_ink } else { pal.text };
                let stat_h = sf(44.0);
                text(value, TF_HUGE.borrow().as_ref(), pad, y, w - pad, y + stat_h, col, 1.0);
                y += stat_h + sf(2.0);
                if let Some(lbl) = label {
                    text(lbl, TF_S.borrow().as_ref(), pad, y, w - pad, y + sf(18.0), pal.sub, 1.0);
                    y += sf(20.0);
                }
            }
            WidgetNode::Text { text: txt, muted, bold } => {
                let col = if *muted { pal.sub } else { pal.text };
                let fmt = if *bold { TF_SS.borrow() } else { TF_S.borrow() };
                text(txt, fmt.as_ref(), pad, y, w - pad, y + sf(18.0), col, 1.0);
                y += sf(18.0);
            }
            WidgetNode::RingRow { items } => {
                let count = items.len().clamp(1, 4);
                let colw = inner_w / count as f32;
                let r = if count <= 2 { sf(26.0) } else if count == 3 { sf(24.0) } else { sf(20.0) };
                let cy = y + r + sf(4.0);
                for (i, it) in items.iter().take(4).enumerate() {
                    let cx = (pad + colw * (i as f32 + 0.5)).round();
                    let stroke = if it.accent { acc_ink } else { pal.sub };
                    ring_colored(cx, cy, r, it.percent, stroke);
                    text(
                        &it.value_text,
                        TF_MEDC.borrow().as_ref(),
                        cx - r - sf(4.0),
                        cy - sf(11.0),
                        cx + r + sf(4.0),
                        cy + sf(11.0),
                        pal.text,
                        1.0,
                    );
                    text(
                        &it.label,
                        TF_SC.borrow().as_ref(),
                        cx - colw * 0.5,
                        cy + r + sf(5.0),
                        cx + colw * 0.5,
                        cy + r + sf(22.0),
                        pal.sub,
                        1.0,
                    );
                }
                y = cy + r + sf(25.0);
            }
            WidgetNode::ProgressBar { label, value_text, percent, accent } => {
                text(label, TF_S.borrow().as_ref(), pad, y, w - pad - sf(58.0), y + sf(16.0), pal.text, 1.0);
                text(value_text, TF_SC.borrow().as_ref(), w - pad - sf(58.0), y, w - pad, y + sf(16.0), pal.sub, 1.0);
                y += sf(19.0);
                let bh = sf(7.0);
                fill_rr(pad, y, w - pad, y + bh, bh * 0.5, pal.track, 1.0);
                let frac = (percent / 100.0).clamp(0.0, 1.0);
                let fw_bar = (inner_w * frac).max(if frac > 0.01 { bh } else { 0.0 });
                if fw_bar > 0.0 {
                    let col = if *accent { acc_ink } else { pal.text };
                    fill_rr(pad, y, pad + fw_bar, y + bh, bh * 0.5, col, 1.0);
                }
                y += bh + sf(10.0);
            }
            WidgetNode::KeyValueList { rows } => {
                for (k, v) in rows.iter().take(6) {
                    if y + sf(16.0) > max_y {
                        break;
                    }
                    text(k, TF_S.borrow().as_ref(), pad, y, pad + inner_w * 0.52, y + sf(17.0), pal.sub, 1.0);
                    text(v, TF_SS.borrow().as_ref(), pad + inner_w * 0.52, y, w - pad, y + sf(17.0), pal.text, 1.0);
                    y += sf(18.0);
                }
                y += sf(2.0);
            }
            WidgetNode::ActionRow { items, vertical } => {
                if items.is_empty() {
                    continue;
                }
                if *vertical {
                    for it in items.iter().take(4) {
                        let rh = if it.subtitle.is_some() { sf(34.0) } else { sf(26.0) };
                        if y + rh > max_y {
                            break;
                        }
                        let r = rf(pad, y, w - pad, y + rh);
                        let bg = if it.accent {
                            D2D1_COLOR_F { r: acc.r, g: acc.g, b: acc.b, a: 0.16 }
                        } else if LIGHT.get() {
                            rgba(0, 0, 0, 0.05)
                        } else {
                            rgba(255, 255, 255, 0.06)
                        };
                        fill_rr(r.left, r.top, r.right, r.bottom, sf(8.0), bg, 1.0);
                        let lbl_col = if it.accent { acc_ink } else { pal.text };
                        if let Some(sub) = &it.subtitle {
                            text(&it.label, TF_SS.borrow().as_ref(), r.left + sf(9.0), r.top + sf(3.0), r.right - sf(8.0), r.top + sf(18.0), lbl_col, 1.0);
                            text(sub, TF_XS.borrow().as_ref(), r.left + sf(9.0), r.top + sf(17.0), r.right - sf(8.0), r.bottom - sf(2.0), pal.sub, 1.0);
                        } else {
                            text(&it.label, TF_SS.borrow().as_ref(), r.left + sf(9.0), r.top + sf(4.0), r.right - sf(8.0), r.bottom - sf(4.0), lbl_col, 1.0);
                        }
                        hits.push(ActionHit { rect: r, action_id: it.action_id.clone() });
                        y += rh + sf(5.0);
                    }
                } else {
                    // Up to 3 chips per row, wrapping cleanly into 2 rows if 4..6 items.
                    let per_row = if items.len() <= 3 { items.len() } else { 3 };
                    let gap = sf(6.0);
                    let chip_h = sf(28.0);
                    for chunk in items.chunks(per_row) {
                        if y + chip_h > max_y {
                            break;
                        }
                        let cw = (inner_w - gap * (chunk.len() as f32 - 1.0)) / chunk.len() as f32;
                        for (i, it) in chunk.iter().enumerate() {
                            let cx = pad + i as f32 * (cw + gap);
                            let r = rf(cx, y, cx + cw, y + chip_h);
                            let bg = if it.accent {
                                D2D1_COLOR_F { r: acc.r, g: acc.g, b: acc.b, a: 0.20 }
                            } else if LIGHT.get() {
                                rgba(0, 0, 0, 0.06)
                            } else {
                                rgba(255, 255, 255, 0.08)
                            };
                            fill_rr(r.left, r.top, r.right, r.bottom, sf(8.0), bg, 1.0);
                            let col = if it.accent { acc_ink } else { pal.text };
                            text(&it.label, TF_SSC.borrow().as_ref(), r.left + sf(4.0), r.top + sf(4.0), r.right - sf(4.0), r.bottom - sf(4.0), col, 1.0);
                            hits.push(ActionHit { rect: r, action_id: it.action_id.clone() });
                        }
                        y += chip_h + sf(6.0);
                    }
                }
            }
            WidgetNode::Divider => {
                fill_rr(pad, y + sf(3.0), w - pad, y + sf(4.0), 0.0, pal.sep, 1.0);
                y += sf(9.0);
            }
            WidgetNode::Spacer { height } => {
                y += sf(*height as f32);
            }
        }
    }

    ensure_slot_vecs();
    SLOT_HITS.borrow_mut()[slot] = hits;
}

// ============================================================================
// Built-in Widget Node Builders & Native Draw Entrypoint
// ============================================================================

fn build_clock_nodes() -> Vec<WidgetNode> {
    let time = TIME.borrow().clone();
    let date = DATE.borrow().clone();
    let tz = TZ.borrow().clone();
    let badge = if tz.is_empty() { None } else { Some(tz.as_str()) };
    vec![
        WidgetNode::header("Clock", None, badge),
        WidgetNode::big_stat(if time.is_empty() { "--:--".to_string() } else { time }, Some(&date), false),
    ]
}

fn build_agenda_nodes() -> Vec<WidgetNode> {
    let feeds = super::cal_sync::feed_count();
    let list = super::cal_sync::upcoming_list(4);
    let badge = if feeds > 0 { format!("{feeds} feed{}", if feeds == 1 { "" } else { "s" }) } else { "Local".into() };
    let mut nodes = vec![WidgetNode::header("Upcoming Agenda", None, Some(&badge))];
    if list.is_empty() {
        nodes.push(WidgetNode::text(
            if feeds == 0 { "No calendars connected yet." } else { "No upcoming events." },
            true,
            false,
        ));
        nodes.push(WidgetNode::Spacer { height: 6 });
        nodes.push(WidgetNode::ActionRow {
            vertical: false,
            items: vec![
                ActionItem {
                    action_id: "cmd:cal_feeds".into(),
                    label: if feeds == 0 { "+ Connect Calendar" } else { "Edit Feeds" }.into(),
                    subtitle: None,
                    accent: true,
                },
                ActionItem {
                    action_id: "cmd:cal_sync".into(),
                    label: "Sync".into(),
                    subtitle: None,
                    accent: false,
                },
            ],
        });
        return nodes;
    }

    let mut items = Vec::new();
    for (ev, is_today) in list.iter().take(4) {
        let day_tag = if *is_today { "Today" } else { "Tomorrow" };
        let sub = format!("{day_tag} Â· {}{}", ev.time_label(), if ev.meeting_url.is_some() { " Â· Join" } else { "" });
        let act = match &ev.meeting_url {
            Some(u) => format!("open:{u}"),
            None => "cmd:cal_feeds".into(),
        };
        items.push(ActionItem {
            action_id: act,
            label: ev.title.clone(),
            subtitle: Some(sub),
            accent: ev.meeting_url.is_some(),
        });
    }
    nodes.push(WidgetNode::ActionRow { vertical: true, items });
    nodes
}

fn build_battery_nodes() -> Vec<WidgetNode> {
    if !HAS_BAT.get() || BAT.get() < 0 {
        return vec![
            WidgetNode::header("Power", Some("Desktop AC power"), Some("AC")),
            WidgetNode::big_stat("AC Power", Some("No battery detected Â· Click for power settings"), true),
        ];
    }
    let pct = BAT.get().clamp(0, 100);
    let chg = CHARGING.get();
    let badge = if chg { "Charging" } else { "Battery" };
    let status = if chg { "Plugged in & charging" } else { "Running on battery" };
    vec![
        WidgetNode::header("Battery & Power", Some(status), Some(badge)),
        WidgetNode::progress("Charge level", format!("{pct}%"), pct as f32, true),
    ]
}

fn build_notes_nodes() -> Vec<WidgetNode> {
    let lines = read_notes_lines();
    let mut nodes = vec![WidgetNode::header("Quick Notes", None, Some("Edit"))];
    if lines.is_empty() {
        nodes.push(WidgetNode::text("Click to write desktop notes in notes.txt.", true, false));
        nodes.push(WidgetNode::Spacer { height: 8 });
        nodes.push(WidgetNode::ActionRow {
            vertical: false,
            items: vec![ActionItem {
                action_id: "cmd:edit_notes".into(),
                label: "Open Notes".into(),
                subtitle: None,
                accent: true,
            }],
        });
    } else {
        for l in lines {
            nodes.push(WidgetNode::text(format!("â€¢ {l}"), false, false));
        }
    }
    nodes
}

fn build_shortcuts_nodes() -> Vec<WidgetNode> {
    vec![
        WidgetNode::header("Quick Launch", Some("AetherRS tools"), None),
        WidgetNode::ActionRow {
            vertical: false,
            items: vec![
                ActionItem { action_id: "app:files".into(), label: "Files".into(), subtitle: None, accent: true },
                ActionItem { action_id: "app:search".into(), label: "Search".into(), subtitle: None, accent: false },
                ActionItem { action_id: "app:taskmgr".into(), label: "Tasks".into(), subtitle: None, accent: false },
                ActionItem { action_id: "app:settings".into(), label: "Settings".into(), subtitle: None, accent: false },
                ActionItem { action_id: "app:snip".into(), label: "Snip".into(), subtitle: None, accent: false },
                ActionItem { action_id: "app:terminal".into(), label: "Terminal".into(), subtitle: None, accent: false },
            ],
        },
    ]
}

fn draw_system_widget(style: WidgetStyle, w: f32) {
    let pal = *PALETTE.borrow();
    let (_, acc_ink) = widget_accent_colors(style, &pal);
    let pad = sf(16.0);
    text("System", TF_H.borrow().as_ref(), pad, sf(14.0), w - pad, sf(34.0), pal.text, 1.0);
    let lab = ["CPU", "RAM", "GPU"];
    let val = [CPU.get(), RAM.get(), GPU.get()];
    let colw = (w - 2.0 * pad) / 3.0;
    for i in 0..3usize {
        let cx = (pad + colw * (i as f32 + 0.5)).round();
        let cy = sf(44.0) + sf(30.0);
        ring_colored(cx, cy, sf(26.0), if val[i] < 0.0 { 0.0 } else { val[i] }, acc_ink);
        let t = if val[i] < 0.0 {
            "\u{2013}".to_string()
        } else {
            format!("{}%", val[i].round() as i32)
        };
        text(&t, TF_MEDC.borrow().as_ref(), cx - sf(30.0), cy - sf(12.0), cx + sf(30.0), cy + sf(12.0), pal.text, 1.0);
        text(lab[i], TF_SC.borrow().as_ref(), cx - sf(30.0), cy + sf(33.0), cx + sf(30.0), cy + sf(51.0), pal.sub, 1.0);
    }
}

fn draw_calendar_widget(style: WidgetStyle, w: f32) {
    let pal = *PALETTE.borrow();
    let (acc, acc_ink) = widget_accent_colors(style, &pal);
    let pad = sf(16.0);
    let (y, m) = cal_month();
    let st = SYSTEMTIME { wYear: y as u16, wMonth: m as u16, wDay: 1, ..Default::default() };
    let loc = to_wide_z("en-US");
    let fmt = to_wide_z("MMMM yyyy");
    let mut out = [0u16; 48];
    let n = unsafe {
        GetDateFormatEx(
            pcw(&loc),
            ENUM_DATE_FORMATS_FLAGS(0),
            Some(&st as *const SYSTEMTIME),
            pcw(&fmt),
            Some(&mut out[..]),
            PCWSTR::null(),
        )
    };
    let title = if n > 0 {
        let end = out.iter().position(|&c| c == 0).unwrap_or(out.len());
        String::from_utf16_lossy(&out[..end])
    } else {
        format!("{m}/{y}")
    };
    text(&title, TF_H.borrow().as_ref(), pad, sf(14.0), w - sf(80.0), sf(34.0), pal.text, 1.0);

    CAL_HEAD.set(rf(pad, sf(10.0), w - sf(80.0), sf(38.0)));
    let bx = w - pad - sf(56.0);
    CAL_PREV.set(rf(bx, sf(11.0), bx + sf(26.0), sf(37.0)));
    CAL_NEXT.set(rf(bx + sf(30.0), sf(11.0), bx + sf(56.0), sf(37.0)));
    let pr = CAL_PREV.get();
    let nx = CAL_NEXT.get();
    glyph(0xE76B, TF_GLYPH_SM.borrow().as_ref(), (pr.left + pr.right) / 2.0, (pr.top + pr.bottom) / 2.0, sf(12.0), pal.sub, 1.0);
    glyph(0xE76C, TF_GLYPH_SM.borrow().as_ref(), (nx.left + nx.right) / 2.0, (nx.top + nx.bottom) / 2.0, sf(12.0), pal.sub, 1.0);

    const WD: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let gx = pad - sf(4.0);
    let gw = w - 2.0 * gx;
    let cw = gw / 7.0;
    let top = sf(44.0);
    for (i, name) in WD.iter().enumerate() {
        let fi = i as f32;
        text(name, TF_XSC.borrow().as_ref(), gx + fi * cw, top, gx + (fi + 1.0) * cw, top + sf(20.0), pal.sub2, 1.0);
    }

    let now = unsafe { GetLocalTime() };
    let first = first_dow(y, m);
    let days = days_in(y, m);
    for d in 1..=days {
        let cell = first + d - 1;
        let r = cell / 7;
        let c = cell % 7;
        let cx = (gx + (c as f32 + 0.5) * cw).round();
        let cy = (top + sf(20.0) + r as f32 * sf(26.0) + sf(13.0)).round();
        let t = d.to_string();
        let today = now.wYear as i32 == y && now.wMonth as i32 == m && now.wDay as i32 == d;
        let has_ev = super::cal_sync::has_events_on(y, m as u8, d as u8);
        if today {
            let rr = sf(12.0);
            fill_rr(cx - rr, cy - rr, cx + rr, cy + rr, rr, acc, 1.0);
            text(&t, TF_SSC.borrow().as_ref(), cx - sf(16.0), cy - sf(12.0), cx + sf(16.0), cy + sf(12.0), rgba(255, 255, 255, 1.0), 1.0);
        } else {
            text(&t, TF_SC.borrow().as_ref(), cx - sf(16.0), cy - sf(12.0), cx + sf(16.0), cy + sf(12.0), pal.text, 1.0);
            if has_ev {
                let dr = sf(2.0);
                fill_rr(cx - dr, cy + sf(8.5), cx + dr, cy + sf(8.5) + dr * 2.0, dr, acc_ink, 1.0);
            }
        }
    }
}

/// Format seconds as `m:ss` or `h:mm:ss` for long videos/tracks.
fn wg_fmt_dur(sec: i32) -> String {
    let s = sec.max(0);
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Draw the desktop "Now Playing" media/video widget (cover, title, artist/source or live lyrics, timeline, controls).
fn draw_media_widget(slot: usize, style: WidgetStyle, w: f32, h: f32) {
    let pal = *PALETTE.borrow();
    let (acc, acc_ink) = widget_accent_colors(style, &pal);
    let pad = sf(14.0);
    let mut hits = Vec::new();

    let (title, artist, status, pos_ms_now, pos_s, dur_s) = {
        let m = MEDIA.borrow();
        let tn = m.title.iter().position(|&c| c == 0).unwrap_or(m.title.len());
        let an = m.artist.iter().position(|&c| c == 0).unwrap_or(m.artist.len());
        let title = String::from_utf16_lossy(&m.title[..tn]);
        let artist = String::from_utf16_lossy(&m.artist[..an]);
        let span = m.tl_end - m.tl_start;
        let dur_s = if m.has && span > 10_000_000 { (span / 10_000_000) as i32 } else { 0 };
        let mut ps = (m.tl_pos - m.tl_start) as f64 / 1e7;
        if m.status == 4 && m.tl_upd > 0 {
            let ft = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
            let now_ft = (((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64) as i64;
            let el = (now_ft - m.tl_upd) as f64 / 1e7;
            if el > 0.0 && el < 6.0 * 3600.0 {
                ps += el;
            }
        }
        let clamped_s = if dur_s > 0 { ps.clamp(0.0, dur_s as f64) } else { ps.max(0.0) };
        let pos_ms_now = (clamped_s * 1000.0) as i64;
        let pos_s = clamped_s as i32;
        (title, artist, m.status, pos_ms_now, pos_s, dur_s)
    };

    if title.is_empty() {
        SLOT_BG_ACT.borrow_mut()[slot] = Some("app:media".into());
        let cx = w * 0.5;
        let cy = h * 0.5;
        fill_rr(cx - sf(20.0), cy - sf(32.0), cx + sf(20.0), cy + sf(8.0), sf(12.0), pal.accent_soft, 1.0);
        glyph(0xE8D6, TF_GLYPH_MD.borrow().as_ref(), cx, cy - sf(12.0), sf(12.0), acc, 1.0);
        text("Nothing playing", TF_SSC.borrow().as_ref(), pad, cy + sf(12.0), w - pad, cy + sf(30.0), pal.text, 1.0);
        text("Music & video will appear here", TF_XSC.borrow().as_ref(), pad, cy + sf(29.0), w - pad, cy + sf(45.0), pal.sub, 1.0);
        SLOT_HITS.borrow_mut()[slot] = hits;
        return;
    }

    let art = sf(56.0);
    draw_art(pad, pad, art);
    let tx = pad + art + sf(12.0);
    let tr = w - pad;
    let src = media_source_name(40);
    let sub_base = if !artist.is_empty() && !src.is_empty() {
        format!("{artist} \u{00B7} {src}")
    } else if !artist.is_empty() {
        artist.clone()
    } else if !src.is_empty() {
        src
    } else {
        "Now Playing".to_string()
    };

    // Show synced lyric line if active, otherwise artist & source app
    let lyr_key = super::lyrics::key(&artist, &title);
    let lyr_line = if NOTCH_LYRICS.get() {
        super::lyrics::line(&lyr_key, pos_ms_now).filter(|l| !l.trim().is_empty())
    } else {
        None
    };

    text(&title, TF_SS.borrow().as_ref(), tx, pad + sf(2.0), tr, pad + sf(22.0), pal.text, 1.0);
    text(&sub_base, TF_XS.borrow().as_ref(), tx, pad + sf(22.0), tr, pad + sf(38.0), pal.sub, 1.0);
    if let Some(ll) = lyr_line {
        text(&ll, TF_XS.borrow().as_ref(), tx, pad + sf(39.0), tr, pad + sf(56.0), acc_ink, 1.0);
    }

    // Timeline bar + elapsed/total duration (supports long h:mm:ss videos)
    let py = pad + art + sf(16.0);
    if dur_s > 0 {
        let lw = sf(40.0);
        let a = wg_fmt_dur(pos_s);
        let z = wg_fmt_dur(dur_s);
        text(&a, TF_XS.borrow().as_ref(), pad, py - sf(8.0), pad + lw, py + sf(8.0), pal.sub, 1.0);
        text(&z, TF_XS.borrow().as_ref(), w - pad - lw, py - sf(8.0), w - pad, py + sf(8.0), pal.sub, 1.0);
        let bl = pad + lw + sf(4.0);
        let br = w - pad - lw - sf(4.0);
        let frac = (pos_s as f32 / dur_s as f32).clamp(0.0, 1.0);
        fill_rr(bl, py - sf(2.0), br, py + sf(2.0), sf(2.0), pal.track, 1.0);
        if frac > 0.005 {
            fill_rr(bl, py - sf(2.0), bl + (br - bl) * frac, py + sf(2.0), sf(2.0), acc, 1.0);
        }
        // 5 clickable seek segments along the timeline bar
        let segs = 10usize;
        let sw = (br - bl) / segs as f32;
        for i in 0..segs {
            let sl = bl + i as f32 * sw;
            let f = ((i as f32 + 0.5) / segs as f32).clamp(0.0, 1.0);
            hits.push(ActionHit {
                rect: rf(sl, py - sf(9.0), sl + sw, py + sf(9.0)),
                action_id: format!("cmd:media_seek:{f:.3}"),
            });
        }
    }

    // Transport controls: Prev, Play/Pause, Next
    let cy = h - pad - sf(18.0);
    let cx = w * 0.5;
    let acts = ["cmd:media_prev", "cmd:media_toggle", "cmd:media_next"];
    let gls = [0xE892u16, if status == 4 { 0xE769 } else { 0xE768 }, 0xE893];
    for i in 0..3usize {
        let bx = cx + (i as f32 - 1.0) * sf(48.0);
        let rad = if i == 1 { sf(17.0) } else { sf(14.0) };
        let fill = if i == 1 { acc } else { pal.chip_hover };
        let fg = if i == 1 { pal.accent_ink } else { pal.text };
        fill_rr(bx - rad, cy - rad, bx + rad, cy + rad, rad, fill, 0.96);
        glyph(gls[i], TF_GLYPH.borrow().as_ref(), bx, cy, sf(10.0), fg, 1.0);
        hits.push(ActionHit {
            rect: rf(bx - rad, cy - rad, bx + rad, cy + rad),
            action_id: acts[i].to_string(),
        });
    }

    SLOT_HITS.borrow_mut()[slot] = hits;
}

/// Draw widget contents inside base (unscaled) coordinates. Called from `render_pill` (`core_c2.rs`).
pub fn widget_draw(pi: i32, w: f32, h: f32) {
    let k = wg_slot_idx(pi);
    if k < 0 {
        return;
    }
    let slot = k as usize;
    ensure_slot_vecs();
    SLOT_HITS.borrow_mut()[slot].clear();
    SLOT_BG_ACT.borrow_mut()[slot] = None;

    let Some(id) = wg_id_for_pill(pi) else { return };
    let style = wg_style(pi);

    match id.as_str() {
        "system" => draw_system_widget(style, w),
        "calendar" => draw_calendar_widget(style, w),
        "media" => draw_media_widget(slot, style, w, h),
        "clock" => {
            SLOT_BG_ACT.borrow_mut()[slot] = Some("app:clock".into());
            let nodes = build_clock_nodes();
            draw_nodes(slot, &nodes, style, w, h);
        }
        "agenda" => {
            let nodes = build_agenda_nodes();
            draw_nodes(slot, &nodes, style, w, h);
        }
        "battery" => {
            SLOT_BG_ACT.borrow_mut()[slot] = Some("open:ms-settings:powersleep".into());
            let nodes = build_battery_nodes();
            draw_nodes(slot, &nodes, style, w, h);
        }
        "notes" => {
            SLOT_BG_ACT.borrow_mut()[slot] = Some("cmd:edit_notes".into());
            let nodes = build_notes_nodes();
            draw_nodes(slot, &nodes, style, w, h);
        }
        "shortcuts" => {
            let nodes = build_shortcuts_nodes();
            draw_nodes(slot, &nodes, style, w, h);
        }
        ext_id => {
            let spec_opt = EXTERNAL_SPECS.borrow().iter().find(|sp| sp.id == ext_id).cloned();
            if let Some(spec) = spec_opt {
                SLOT_BG_ACT.borrow_mut()[slot] = spec.click_action.clone();
                let nodes = if spec.nodes.is_empty() {
                    vec![WidgetNode::header(&spec.title, Some("External widget"), None)]
                } else {
                    spec.nodes
                };
                draw_nodes(slot, &nodes, style, w, h);
            }
        }
    }
}

// ============================================================================
// Click & Action Dispatch
// ============================================================================

fn open_notes_file() {
    let path = notes_file_path();
    if !std::path::Path::new(&path).is_file() {
        let _ = std::fs::write(
            &path,
            "# AetherRS Quick Notes (each line appears on your desktop Notes widget)\r\nShip AetherRS desktop widgets\r\n",
        );
    }
    let dir = DIR.borrow().clone();
    let np = format!("{dir}\\aethernotepad.exe");
    if std::path::Path::new(&np).is_file() {
        let _ = std::process::Command::new(np).arg(&path).spawn();
    } else {
        shell_open(&path);
    }
}

fn open_widgets_ini_file() {
    let path = widgets_ini_path();
    if !std::path::Path::new(&path).is_file() {
        widgets_save();
    }
    let dir = DIR.borrow().clone();
    let np = format!("{dir}\\aethernotepad.exe");
    if std::path::Path::new(&np).is_file() {
        let _ = std::process::Command::new(np).arg(&path).spawn();
    } else {
        shell_open(&path);
    }
}

fn dispatch_action(action: &str) -> bool {
    if let Some(uri) = action.strip_prefix("open:") {
        let t = uri.trim();
        if crate::shell_ipc::is_safe_action_uri(t) {
            shell_open(t);
            return true;
        }
        return false;
    }
    if let Some(app) = action.strip_prefix("app:") {
        let dir = DIR.borrow().clone();
        match app {
            "files" => {
                let exe = format!("{dir}\\aetherfiles.exe");
                if std::path::Path::new(&exe).is_file() {
                    let _ = std::process::Command::new(exe).spawn();
                } else {
                    shell_open("explorer.exe");
                }
            }
            "search" => {
                let exe = format!("{dir}\\aethersearch.exe");
                if std::path::Path::new(&exe).is_file() {
                    let _ = std::process::Command::new(exe).spawn();
                }
            }
            "taskmgr" => crate::apps::launch_taskmgr(None),
            "settings" => open_aether_settings(Some("--page=home")),
            "snip" => {
                let exe = format!("{dir}\\aethersnip.exe");
                if std::path::Path::new(&exe).is_file() {
                    let _ = std::process::Command::new(exe).spawn();
                }
            }
            "clock" => {
                let exe = format!("{dir}\\aetherclock.exe");
                if std::path::Path::new(&exe).is_file() {
                    let _ = std::process::Command::new(exe).spawn();
                }
            }
            "terminal" => {
                shell_open("wt.exe");
            }
            _ => return false,
        }
        return true;
    }
    match action {
        "cmd:cal_feeds" => {
            let p = super::cal_sync::ensure_calendars_file();
            shell_open(&p.to_string_lossy());
            true
        }
        "cmd:cal_sync" => {
            super::cal_sync::sync_async();
            true
        }
        "cmd:edit_notes" => {
            open_notes_file();
            true
        }
        "cmd:media_prev" => {
            media_cmd(0, "widget");
            true
        }
        "cmd:media_toggle" => {
            media_cmd(1, "widget");
            true
        }
        "cmd:media_next" => {
            media_cmd(2, "widget");
            true
        }
        "app:media" => {
            let dir = DIR.borrow().clone();
            let exe = format!("{dir}\\aethermedia.exe");
            if std::path::Path::new(&exe).is_file() {
                let _ = std::process::Command::new(exe).spawn();
            }
            true
        }
        a if a.starts_with("cmd:media_seek:") => {
            if let Ok(frac) = a["cmd:media_seek:".len()..].parse::<f32>() {
                media_seek(frac);
            }
            true
        }
        _ => false,
    }
}

/// Handle a left-click on widget pill `pi` in unscaled widget coordinates `(x, y)`.
pub fn widget_click(pi: i32, x: i32, y: i32) -> bool {
    let k = wg_slot_idx(pi);
    if k < 0 {
        return false;
    }
    let slot = k as usize;
    let Some(id) = wg_id_for_pill(pi) else { return false };

    // In Edit Mode, clicking the top-right "×" hides the widget and clicking the adjacent "⚙" opens its
    // style/size menu; normal widget actions are paused so arranging never accidentally launches apps.
    if wg_is_edit_mode() {
        let sc = wg_scale(pi).max(0.5);
        if let Some(p) = PILLS.borrow().get(pi as usize).copied() {
            let uw = (p.w as f32 / sc).round() as i32;
            let badge = s(28.0);
            if y <= badge && x >= uw - badge {
                if let Some(pl) = BOARD.borrow_mut().get_mut(&id) {
                    pl.enabled = false;
                }
                widgets_save();
                relayout();
                let gh = WG_GALLERY_HWND.get();
                if WG_GALLERY_OPEN.get() && !gh.0.is_null() {
                    let _ = unsafe { InvalidateRect(Some(gh), None, false) };
                }
                return true;
            }
            if y <= badge && x >= uw - badge * 2 && x < uw - badge {
                let mut pt = POINT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };
                wg_menu(p.h, pi, pt);
                return true;
            }
        }
        return false;
    }

    if id == "system" {
        crate::apps::launch_taskmgr(None);
        return true;
    }
    if id == "calendar" {
        let prev = CAL_PREV.get();
        let next = CAL_NEXT.get();
        let head = CAL_HEAD.get();
        if in_rf(&prev, x, y) {
            CAL_OFF.set(CAL_OFF.get() - 1);
        } else if in_rf(&next, x, y) {
            CAL_OFF.set(CAL_OFF.get() + 1);
        } else if in_rf(&head, x, y) {
            CAL_OFF.set(0);
        } else {
            return false;
        }
        relayout();
        if let Some(h) = PILLS.borrow().get(pi as usize).map(|p| p.h) {
            w12_invalidate(h, None, false);
        }
        return true;
    }

    // Check declarative action hit targets first.
    ensure_slot_vecs();
    let hit_act = SLOT_HITS
        .borrow()
        .get(slot)
        .and_then(|list| list.iter().find(|h| in_rf(&h.rect, x, y)).map(|h| h.action_id.clone()));
    if let Some(act) = hit_act {
        return dispatch_action(&act);
    }
    let bg_act = SLOT_BG_ACT.borrow().get(slot).cloned().flatten();
    if let Some(act) = bg_act {
        return dispatch_action(&act);
    }
    false
}

// ============================================================================
// Dragging, Grid Snapping, Resizing & Context Menus
// ============================================================================

pub fn wg_in_grip(h: HWND, x: i32, y: i32) -> bool {
    if wg_is_locked() {
        return false;
    }
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    x >= rc.right - s(22.0) && y >= rc.bottom - s(22.0)
}

fn wg_apply(pi: i32, x: i32, y: i32, sc: f32, resize: bool) {
    let k = wg_slot_idx(pi);
    if k < 0 {
        return;
    }
    let ku = k as usize;
    let Some(id) = wg_id_for_pill(pi) else { return };
    let mut p = match PILLS.borrow().get(pi as usize) {
        Some(p) => *p,
        None => return,
    };
    if p.h.0.is_null() {
        return;
    }
    if resize {
        let clamped = WidgetBoard::clamp_scale(sc);
        let mut scales = WG_SCALE.get();
        scales[ku] = clamped;
        WG_SCALE.set(scales);
        if let Some(pl) = BOARD.borrow_mut().get_mut(&id) {
            pl.scale = clamped;
        }
        let (bw, bh) = wg_base(pi);
        p.w = (bw as f32 * clamped).round() as i32;
        p.ht = (bh as f32 * clamped).round() as i32;
    }
    let (sx, sy) = if resize {
        (x, y)
    } else {
        BOARD.borrow().snap_point(x, y)
    };
    p.x = sx;
    p.y = sy;
    wg_clamp(&mut p);
    if let Some(pl) = BOARD.borrow_mut().get_mut(&id) {
        pl.x = p.x;
        pl.y = p.y;
    }
    if let Some(slot) = PILLS.borrow_mut().get_mut(pi as usize) {
        *slot = p;
    }
    let flags = if resize { SET_WINDOW_POS_FLAGS(0) } else { SWP_NOSIZE };
    let _ = unsafe {
        SetWindowPos(p.h, None, p.x, p.y, p.w, p.ht, SWP_NOZORDER | SWP_NOACTIVATE | flags)
    };
    if let Some(slot) = PILLS.borrow_mut().get_mut(pi as usize) {
        slot.applied = RECT { left: p.x, top: p.y, right: p.x + p.w, bottom: p.y + p.ht };
    }
    if resize {
        w12_invalidate(p.h, None, false);
    }
}

pub fn wg_down(h: HWND, pi: i32, x: i32, y: i32) {
    WG_PILL.set(pi);
    if wg_is_locked() {
        // Locked mode: allow clicks on release, block drag/resize.
        WG_MODE.set(1);
        let mut down = WG_DOWN.get();
        let _ = unsafe { GetCursorPos(&mut down) };
        WG_DOWN.set(down);
        let _ = unsafe { SetCapture(h) };
        return;
    }
    WG_MODE.set(if wg_in_grip(h, x, y) { 3 } else { 1 });
    let mut down = WG_DOWN.get();
    let _ = unsafe { GetCursorPos(&mut down) };
    WG_DOWN.set(down);
    let mut rc = WG_START_RC.get();
    let _ = unsafe { GetWindowRect(h, &mut rc) };
    WG_START_RC.set(rc);
    WG_START_SCALE.set(wg_scale(pi));
    let _ = unsafe { SetCapture(h) };
}

pub fn wg_drag(pi: i32) {
    if wg_is_locked() || WG_PILL.get() != pi || WG_MODE.get() == 0 {
        return;
    }
    let mut c = POINT::default();
    let _ = unsafe { GetCursorPos(&mut c) };
    let down = WG_DOWN.get();
    let dx = c.x - down.x;
    let dy = c.y - down.y;
    let mut mode = WG_MODE.get();
    if mode == 1 || mode == 3 {
        if dx.abs() <= s(4.0) && dy.abs() <= s(4.0) {
            return;
        }
        mode += 1;
        WG_MODE.set(mode);
    }
    let start = WG_START_RC.get();
    if mode == 2 {
        wg_apply(pi, start.left + dx, start.top + dy, 0.0, false);
        return;
    }
    let w0 = (start.right - start.left).max(1) as f32;
    let h0 = (start.bottom - start.top).max(1) as f32;
    let fx = (w0 + dx as f32) / w0;
    let fy = (h0 + dy as f32) / h0;
    let besar = fx.max(fy);
    wg_apply(pi, start.left, start.top, WG_START_SCALE.get() * besar, true);
}

pub fn wg_up() -> bool {
    let mode = WG_MODE.get();
    let moved = mode == 2 || mode == 4;
    WG_MODE.set(0);
    WG_PILL.set(-1);
    let cap = unsafe { GetCapture() };
    if !cap.0.is_null() {
        let _ = unsafe { ReleaseCapture() };
    }
    if moved {
        widgets_save();
    }
    moved
}

pub fn wg_step(pi: i32, d: f32) {
    if wg_is_locked() {
        return;
    }
    let k = wg_slot_idx(pi);
    if k < 0 {
        return;
    }
    let (x, y) = match PILLS.borrow().get(pi as usize) {
        Some(p) => (p.x, p.y),
        None => return,
    };
    let sc = WG_SCALE.get()[k as usize] + d;
    wg_apply(pi, x, y, sc, true);
    widgets_save();
}

/// List all available widgets `(id, display_name, enabled)` â€” built-in first, then external SDK widgets.
fn all_widget_entries() -> Vec<(String, String, bool)> {
    let board = BOARD.borrow();
    let mut out = Vec::new();
    for def in BUILTIN_WIDGETS {
        let on = board.get(def.id).map_or(def.default_enabled, |p| p.enabled);
        out.push((def.id.to_string(), def.label.to_string(), on));
    }
    for sp in EXTERNAL_SPECS.borrow().iter() {
        let on = board.get(&sp.id).map_or(true, |p| p.enabled);
        out.push((sp.id.clone(), format!("{} (SDK)", sp.title), on));
    }
    out
}

/// Append a "Desktop widgets >" popup submenu into `parent` (used by `desk_icons.rs` and `wg_menu`).
pub fn wg_append_desktop_menu(parent: HMENU) {
    let Ok(sub) = (unsafe { CreatePopupMenu() }) else { return };
    let chk = |on: bool| if on { MF_STRING | MF_CHECKED } else { MF_STRING };
    let cfg = BOARD.borrow().config;
    let entries = all_widget_entries();
    let editing = wg_is_edit_mode();
    unsafe {
        let edit_lbl = if editing { w!("Done editing widgets") } else { w!("Edit desktop widgets") };
        let _ = AppendMenuW(sub, chk(editing), CMD_DESK_LOCK as usize, edit_lbl);
        let _ = AppendMenuW(sub, chk(WIDGETS.get()), CMD_DESK_TOGGLE_MASTER as usize, w!("Show desktop widgets"));
        let _ = AppendMenuW(sub, MF_SEPARATOR, 0, PCWSTR::null());

        for (i, (_, label, on)) in entries.iter().take(28).enumerate() {
            let lbl_w = to_wide_z(label);
            let _ = AppendMenuW(sub, chk(*on), (CMD_DESK_WIDGET_FIRST + i as i32) as usize, pcw(&lbl_w));
        }

        let _ = AppendMenuW(sub, MF_SEPARATOR, 0, PCWSTR::null());
        if let Ok(pre) = CreatePopupMenu() {
            let _ = AppendMenuW(pre, MF_STRING, CMD_DESK_PRESET_MIN as usize, w!("Minimal (Clock + System)"));
            let _ = AppendMenuW(pre, MF_STRING, CMD_DESK_PRESET_PROD as usize, w!("Productivity (Clock + Calendar + Agenda + Notes)"));
            let _ = AppendMenuW(pre, MF_STRING, CMD_DESK_PRESET_POWER as usize, w!("Power (System + Clock + Agenda + Launch + Battery)"));
            let _ = AppendMenuW(sub, MF_POPUP, pre.0 as usize, w!("Layout presets"));
        }
        let _ = AppendMenuW(sub, chk(cfg.snap_to_grid), CMD_DESK_SNAP as usize, w!("Snap to grid (16 px)"));
        let _ = AppendMenuW(sub, MF_STRING, CMD_DESK_AUTOARRANGE as usize, w!("Auto-arrange active widgets"));
        let _ = AppendMenuW(sub, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(sub, MF_STRING, CMD_DESK_OPEN_INI as usize, w!("Edit widgets.ini..."));
        let _ = AppendMenuW(sub, MF_STRING, CMD_DESK_RESET_ALL as usize, w!("Reset all widget layouts"));
        let _ = AppendMenuW(parent, MF_POPUP, sub.0 as usize, w!("Desktop widgets"));
    }
}

/// Handle a command ID selected from the shared "Desktop widgets" submenu. Returns `true` if handled.
pub fn wg_handle_desktop_cmd(cmd: i32) -> bool {
    if !(WG_DESK_CMD_BASE..=WG_DESK_CMD_LAST).contains(&cmd) {
        return false;
    }
    match cmd {
        CMD_DESK_TOGGLE_MASTER => {
            WIDGETS.set(!WIDGETS.get());
            save_settings();
            relayout();
        }
        CMD_DESK_SNAP => {
            let mut b = BOARD.borrow_mut();
            b.config.snap_to_grid = !b.config.snap_to_grid;
            drop(b);
            widgets_save();
        }
        CMD_DESK_LOCK => {
            wg_toggle_edit_mode();
        }
        CMD_DESK_AUTOARRANGE => {
            {
                let mut b = BOARD.borrow_mut();
                for p in &mut b.items {
                    p.x = NO_POS;
                    p.y = NO_POS;
                }
            }
            widgets_save();
            relayout();
        }
        CMD_DESK_OPEN_INI => open_widgets_ini_file(),
        CMD_DESK_RESET_ALL => {
            let mut fresh = WidgetBoard::new();
            for def in BUILTIN_WIDGETS {
                fresh.ensure(def.id, def.default_enabled);
            }
            *BOARD.borrow_mut() = fresh;
            widgets_save();
            relayout();
        }
        CMD_DESK_PRESET_MIN => {
            WIDGETS.set(true);
            BOARD.borrow_mut().apply_preset(LayoutPreset::Minimal, BUILTIN_IDS);
            widgets_save();
            save_settings();
            relayout();
        }
        CMD_DESK_PRESET_PROD => {
            WIDGETS.set(true);
            BOARD.borrow_mut().apply_preset(LayoutPreset::Productivity, BUILTIN_IDS);
            widgets_save();
            save_settings();
            relayout();
        }
        CMD_DESK_PRESET_POWER => {
            WIDGETS.set(true);
            BOARD.borrow_mut().apply_preset(LayoutPreset::Power, BUILTIN_IDS);
            widgets_save();
            save_settings();
            relayout();
        }
        c if c >= CMD_DESK_WIDGET_FIRST => {
            let idx = (c - CMD_DESK_WIDGET_FIRST) as usize;
            let entries = all_widget_entries();
            if let Some((id, _, was_on)) = entries.get(idx) {
                let mut b = BOARD.borrow_mut();
                let pl = b.ensure(id, !*was_on);
                pl.enabled = !*was_on;
                if pl.enabled && !WIDGETS.get() {
                    WIDGETS.set(true);
                    drop(b);
                    save_settings();
                } else {
                    drop(b);
                }
                widgets_save();
                relayout();
            }
        }
        _ => return false,
    }
    true
}

/// Per-widget right-click customization menu (surface, opacity, corners, accent, border, size, position, board).
pub fn wg_menu(h: HWND, pi: i32, pt: POINT) {
    let k = wg_slot_idx(pi);
    if k < 0 {
        return;
    }
    let Some(id) = wg_id_for_pill(pi) else { return };
    let (sc, has_pos, st) = {
        let b = BOARD.borrow();
        let pl = b.get(&id);
        (
            pl.map_or(1.0, |p| p.scale),
            pl.map_or(false, |p| p.x != NO_POS),
            pl.map_or_else(WidgetStyle::default, |p| p.style),
        )
    };
    let locked = wg_is_locked();
    let gr = |gray: bool| if gray { MF_GRAYED } else { MF_ENABLED };
    let chk = |on: bool| if on { MF_STRING | MF_CHECKED } else { MF_STRING };

    let Ok(m) = (unsafe { CreatePopupMenu() }) else { return };
    sync_popup_menu_theme(!LIGHT.get());
    unsafe {
        let edit_lbl = if !locked { w!("Done editing widgets") } else { w!("Edit desktop widgets") };
        let _ = AppendMenuW(m, chk(!locked), CMD_DESK_LOCK as usize, edit_lbl);
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        // Visual Style submenu
        if let Ok(sf_m) = CreatePopupMenu() {
            let _ = AppendMenuW(sf_m, chk(st.surface == WidgetSurface::Glass), 10, w!("Glass (Mica)"));
            let _ = AppendMenuW(sf_m, chk(st.surface == WidgetSurface::Tinted), 11, w!("Accent Tinted"));
            let _ = AppendMenuW(sf_m, chk(st.surface == WidgetSurface::Solid), 12, w!("Solid Card"));
            let _ = AppendMenuW(sf_m, chk(st.surface == WidgetSurface::Transparent), 13, w!("Transparent"));
            let _ = AppendMenuW(m, MF_POPUP, sf_m.0 as usize, w!("Surface style"));
        }
        // Opacity submenu
        if let Ok(op_m) = CreatePopupMenu() {
            let op = st.clamped_opacity();
            let _ = AppendMenuW(op_m, chk(op >= 95), 20, w!("100% (Full)"));
            let _ = AppendMenuW(op_m, chk((80..95).contains(&op)), 21, w!("85% (Balanced)"));
            let _ = AppendMenuW(op_m, chk((65..80).contains(&op)), 22, w!("70% (Translucent)"));
            let _ = AppendMenuW(op_m, chk(op < 65), 23, w!("55% (Subtle)"));
            let _ = AppendMenuW(m, MF_POPUP, op_m.0 as usize, w!("Opacity"));
        }
        // Corners submenu
        if let Ok(co_m) = CreatePopupMenu() {
            let _ = AppendMenuW(co_m, chk(st.corners == WidgetCorners::Sharp), 30, w!("Sharp (8 px)"));
            let _ = AppendMenuW(co_m, chk(st.corners == WidgetCorners::Rounded), 31, w!("Rounded (18 px)"));
            let _ = AppendMenuW(co_m, chk(st.corners == WidgetCorners::Soft), 32, w!("Soft (26 px)"));
            let _ = AppendMenuW(m, MF_POPUP, co_m.0 as usize, w!("Corners"));
        }
        // Accent color submenu
        if let Ok(ac_m) = CreatePopupMenu() {
            for (i, (name, rgb)) in ACCENT_PRESETS.iter().enumerate() {
                let nw = to_wide_z(name);
                let _ = AppendMenuW(ac_m, chk(st.accent_rgb == *rgb), 40 + i, pcw(&nw));
            }
            let _ = AppendMenuW(m, MF_POPUP, ac_m.0 as usize, w!("Accent color"));
        }
        let _ = AppendMenuW(m, chk(st.border), 50, w!("Show border"));
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(m, MF_STRING | gr(locked || sc >= 1.8), 1, w!("Bigger\tCtrl+Wheel Up"));
        let _ = AppendMenuW(m, MF_STRING | gr(locked || sc <= 0.7), 2, w!("Smaller\tCtrl+Wheel Down"));
        let _ = AppendMenuW(m, MF_STRING | gr(locked || (sc - 1.0).abs() < 0.01), 3, w!("Normal size (100%)"));
        let _ = AppendMenuW(m, MF_STRING | gr(locked || !has_pos), 4, w!("Reset position"));
        let _ = AppendMenuW(m, MF_STRING, 6, w!("Hide this widget"));
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        wg_append_desktop_menu(m);
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(m, MF_STRING, 5, w!("AetherRS menu"));
    }

    let cmd = track_menu(m, h, pt, true);
    let _ = unsafe { DestroyMenu(m) };

    if wg_handle_desktop_cmd(cmd) {
        return;
    }

    let mut style_changed = false;
    match cmd {
        1 => wg_step(pi, 0.1),
        2 => wg_step(pi, -0.1),
        3 => wg_step(pi, 1.0 - sc),
        4 => {
            if let Some(pl) = BOARD.borrow_mut().get_mut(&id) {
                pl.x = NO_POS;
                pl.y = NO_POS;
            }
            widgets_save();
            relayout();
        }
        5 => main_menu(h, pt, true),
        6 => {
            if let Some(pl) = BOARD.borrow_mut().get_mut(&id) {
                pl.enabled = false;
            }
            widgets_save();
            relayout();
        }
        10..=13 => {
            let sf = match cmd {
                11 => WidgetSurface::Tinted,
                12 => WidgetSurface::Solid,
                13 => WidgetSurface::Transparent,
                _ => WidgetSurface::Glass,
            };
            BOARD.borrow_mut().ensure(&id, true).style.surface = sf;
            style_changed = true;
        }
        20..=23 => {
            let op = match cmd {
                21 => 85,
                22 => 70,
                23 => 55,
                _ => 100,
            };
            BOARD.borrow_mut().ensure(&id, true).style.opacity = op;
            style_changed = true;
        }
        30..=32 => {
            let co = match cmd {
                30 => WidgetCorners::Sharp,
                32 => WidgetCorners::Soft,
                _ => WidgetCorners::Rounded,
            };
            BOARD.borrow_mut().ensure(&id, true).style.corners = co;
            style_changed = true;
        }
        40..=49 => {
            if let Some((_, rgb)) = ACCENT_PRESETS.get((cmd - 40) as usize) {
                BOARD.borrow_mut().ensure(&id, true).style.accent_rgb = *rgb;
                style_changed = true;
            }
        }
        50 => {
            let mut b = BOARD.borrow_mut();
            let p = b.ensure(&id, true);
            p.style.border = !p.style.border;
            style_changed = true;
        }
        _ => {}
    }
    if style_changed {
        widgets_save();
        w12_invalidate(h, None, false);
    }
}


