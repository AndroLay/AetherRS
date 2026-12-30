// ---------------------------------------------------------------------------
// Sticky Collapsible Right Column: Phone (NectarLink Hub) | Notes | Files
// ---------------------------------------------------------------------------

struct PhoneInfo {
    has_android: bool,
    online: bool,
    name: Option<String>,
    link: String,
    has_battery: bool,
    battery: i32,
    charging: bool,
}

fn nl_phone_info() -> PhoneInfo {
    let g = NL_DEVICES.borrow();
    match g.as_ref() {
        Some(d) => PhoneInfo {
            has_android: d.has_android,
            online: d.primary.online,
            name: std::str::from_utf8(c_bytes(&d.primary.name)).ok().map(|x| x.to_string()),
            link: String::from_utf8_lossy(c_bytes(&d.primary.link)).into_owned(),
            has_battery: d.primary.has_battery,
            battery: d.primary.battery_level,
            charging: d.primary.charging,
        },
        None => PhoneInfo {
            has_android: false,
            online: false,
            name: None,
            link: String::new(),
            has_battery: false,
            battery: 0,
            charging: false,
        },
    }
}

fn start_right_hub(l: f32, t: f32, r: f32, b: f32) {
    let p = PALETTE.borrow();
    let inn = sf(14.0);
    let tab = active_side_tab();

    // Outer frosted hub surface with subtle border
    fill_rr(l, t, r, b, sf(16.0), p.chip, 1.0);
    stroke_rr(l, t, r, b, sf(16.0), p.sep, 1.0, sf(1.0));

    // Top Header: Icon + Title + Collapse button
    let hdr_y = t + sf(12.0);
    let (hdr_glyph, hdr_title) = match tab {
        0 => (0xE8EAu16, "NectarLink Hub"),
        1 => (0xE70Bu16, "Quick Notes"),
        _ => (0xE734u16, "Quick Access"),
    };
    if tab == 0 {
        let mut ic = ST_NL_ICON.borrow_mut();
        if ic.src.is_some() {
            draw_icon_at(&mut ic, l + inn, hdr_y + sf(2.0), sf(18.0), 1.0);
        } else {
            glyph(hdr_glyph, TF_GLYPH.borrow().as_ref(), l + inn + sf(9.0), hdr_y + sf(11.0), sf(9.0), p.accent, 1.0);
        }
    } else {
        glyph(hdr_glyph, TF_GLYPH.borrow().as_ref(), l + inn + sf(9.0), hdr_y + sf(11.0), sf(9.0), p.accent, 1.0);
    }
    text(hdr_title, TF_B.borrow().as_ref(), l + inn + sf(24.0), hdr_y, r - inn - sf(28.0), hdr_y + sf(22.0), p.text, 1.0);

    // Collapse button top-right
    let col_x0 = r - inn - sf(24.0);
    let col_y0 = hdr_y - sf(1.0);
    pan_hover(col_x0, col_y0, r - inn, col_y0 + sf(24.0), sf(7.0), PAN_ID_START_SIDE_COLLAPSE);
    glyph(0xE76C, TF_GLYPH_SM.borrow().as_ref(), col_x0 + sf(12.0), col_y0 + sf(12.0), sf(7.0), p.sub, 1.0);

    // 3 Segmented Pill Tabs: Phone | Notes | Files
    let tabs_y0 = hdr_y + sf(30.0);
    let tabs_h = sf(30.0);
    let tabs_x0 = l + inn;
    let tabs_x1 = r - inn;
    fill_rr(tabs_x0, tabs_y0, tabs_x1, tabs_y0 + tabs_h, sf(10.0), p.panel, 0.55);
    stroke_rr(tabs_x0, tabs_y0, tabs_x1, tabs_y0 + tabs_h, sf(10.0), p.sep, 0.8, sf(1.0));
    let tab_w = (tabs_x1 - tabs_x0 - sf(6.0)) / 3.0;
    for (ti, lbl) in ["Phone", "Notes", "Files"].iter().enumerate() {
        let tx0 = tabs_x0 + sf(3.0) + ti as f32 * tab_w;
        let tx1 = tx0 + tab_w;
        let ty0 = tabs_y0 + sf(3.0);
        let ty1 = tabs_y0 + tabs_h - sf(3.0);
        let active = tab == ti as i32;
        if active {
            fill_rr(tx0, ty0, tx1, ty1, sf(8.0), p.chip_hover, 1.0);
            stroke_rr(tx0, ty0, tx1, ty1, sf(8.0), p.accent, 0.55, sf(1.0));
        }
        pan_hover(tx0, ty0, tx1, ty1, sf(8.0), PAN_ID_START_SIDE_TAB + ti as i32);
        text(lbl, TF_XSC.borrow().as_ref(), tx0, ty0, tx1, ty1, if active { p.text } else { p.sub }, 1.0);
    }

    let body_t = tabs_y0 + tabs_h + sf(12.0);
    match tab {
        0 => start_hub_phone_body(l, body_t, r, b, inn),
        1 => start_hub_notes_body(l, body_t, r, b, inn),
        _ => start_hub_files_body(l, body_t, r, b, inn),
    }
}

fn start_hub_phone_body(l: f32, t: f32, r: f32, b: f32, inn: f32) {
    let p = PALETTE.borrow();
    let nd = nl_phone_info();
    let nl = ST_NL.get();
    let has_phone = NL_API_STATE.get() == NL_API_READY && nd.has_android;
    let phone_online = has_phone && nd.online;

    // Device Status Card
    let card_h = sf(84.0);
    let cx0 = l + inn;
    let cx1 = r - inn;
    fill_rr(cx0, t, cx1, t + card_h, sf(12.0), p.panel, 0.65);
    stroke_rr(cx0, t, cx1, t + card_h, sf(12.0), p.sep, 0.9, sf(1.0));

    // Phone silhouette graphic left
    let ph_x0 = cx0 + sf(12.0);
    let ph_y0 = t + sf(12.0);
    let ph_w = sf(34.0);
    let ph_h = sf(60.0);
    fill_rr(ph_x0, ph_y0, ph_x0 + ph_w, ph_y0 + ph_h, sf(8.0), p.chip_hover, 1.0);
    stroke_rr(ph_x0, ph_y0, ph_x0 + ph_w, ph_y0 + ph_h, sf(8.0), if phone_online { p.accent } else { p.sep }, 0.85, sf(1.5));
    fill_rr(ph_x0 + sf(11.0), ph_y0 + sf(5.0), ph_x0 + ph_w - sf(11.0), ph_y0 + sf(8.0), sf(1.5), p.sub2, 0.8);
    let face = if phone_online { 0xE8EA } else if nl == 0 { 0xE896 } else { 0xEA6A };
    glyph(face, TF_GLYPH.borrow().as_ref(), ph_x0 + ph_w * 0.5, ph_y0 + ph_h * 0.54, sf(9.0), if phone_online { p.accent } else { p.sub }, 1.0);

    let tx0 = ph_x0 + ph_w + sf(12.0);
    let dev_title = if has_phone {
        nd.name.clone().unwrap_or_else(|| "Android Phone".to_string())
    } else if nl == 2 {
        "NectarLink".to_string()
    } else if nl == 1 {
        "NectarLink idle".to_string()
    } else {
        "Phone Link".to_string()
    };
    text(crate::lang::keep(&dev_title), TF_B.borrow().as_ref(), tx0, t + sf(12.0), cx1 - sf(10.0), t + sf(32.0), p.text, 1.0);

    // Status pill with semantic green dot when connected
    let st_y = t + sf(36.0);
    let green = rgba(52, 211, 153, 1.0);
    let green_bg = rgba(52, 211, 153, 0.16);
    let (pill_bg, dot_col, st_txt) = if phone_online {
        let bat = if nd.has_battery {
            format!("Connected \u{00B7} {}%{}", nd.battery, if nd.charging { " \u{26A1}" } else { "" })
        } else {
            "Connected".to_string()
        };
        (green_bg, green, bat)
    } else if has_phone {
        (p.chip_hover, p.sub2, "Offline".to_string())
    } else if nl == 2 {
        (p.accent_soft, p.accent, "Ready to pair".to_string())
    } else if nl == 1 {
        (p.chip_hover, p.sub2, "Not running".to_string())
    } else {
        (p.chip_hover, p.sub2, "Not installed".to_string())
    };
    fill_rr(tx0, st_y, cx1 - sf(10.0), st_y + sf(22.0), sf(11.0), pill_bg, 1.0);
    fill_rr(tx0 + sf(8.0), st_y + sf(8.0), tx0 + sf(14.0), st_y + sf(14.0), sf(3.0), dot_col, 1.0);
    text(&st_txt, TF_XS.borrow().as_ref(), tx0 + sf(19.0), st_y, cx1 - sf(14.0), st_y + sf(22.0), if phone_online { green } else { p.sub }, 1.0);

    let route_txt = if phone_online {
        match nd.link.as_str() {
            "lan" => "Local Wi-Fi",
            "tailscale" => "Tailscale",
            "relay" => "Internet relay",
            _ => "Linked via NectarLink",
        }
    } else if nl == 0 {
        "Install NectarLink to sync"
    } else {
        "Open NectarLink to connect"
    };
    text(route_txt, TF_XS.borrow().as_ref(), tx0, t + sf(61.0), cx1 - sf(10.0), t + sf(77.0), p.sub2, 1.0);

    // Bottom buttons reserved space
    let b2b = b - sf(12.0);
    let b2t = b2b - sf(30.0);
    let b1b = b2t - sf(6.0);
    let b1t = b1b - sf(36.0);

    // 2x2 Frosted Quick-Action Cards (matching contoh start menu.jpeg)
    let grid_t = t + card_h + sf(12.0);
    let gap = sf(8.0);
    let cw = (cx1 - cx0 - gap) * 0.5;
    let ch = ((b1t - sf(14.0) - grid_t - gap) * 0.5).clamp(sf(66.0), sf(92.0));
    let cards: [(u16, &str); 4] = [
        (0xEA8F, "Phone\nnotifications"),
        (0xE8B7, "Send & receive\nfiles"),
        (0xE77F, "Shared\nclipboard"),
        (0xE7F4, "Screen\nmirroring"),
    ];
    for (k, (g, lbl)) in cards.iter().enumerate() {
        let col = (k % 2) as f32;
        let row = (k / 2) as f32;
        let x0 = cx0 + col * (cw + gap);
        let y0 = grid_t + row * (ch + gap);
        let x1 = x0 + cw;
        let y1 = y0 + ch;
        if y1 > b1t - sf(6.0) {
            break;
        }
        fill_rr(x0, y0, x1, y1, sf(12.0), p.panel, 0.55);
        stroke_rr(x0, y0, x1, y1, sf(12.0), p.sep, 0.85, sf(1.0));
        pan_hover(x0, y0, x1, y1, sf(12.0), PAN_ID_START_NL);
        fill_rr(x0 + sf(10.0), y0 + sf(10.0), x0 + sf(34.0), y0 + sf(34.0), sf(8.0), p.accent_soft, 1.0);
        glyph(*g, TF_GLYPH.borrow().as_ref(), x0 + sf(22.0), y0 + sf(22.0), sf(9.0), p.accent, 1.0);
        st_text_wrap(lbl, &TF_XS, x0 + sf(10.0), y0 + sf(40.0), x1 - sf(8.0), y1 - sf(6.0), p.text);
    }

    // Accent-outlined Open NectarLink pill button
    fill_rr(cx0, b1t, cx1, b1b, sf(18.0), p.accent_soft, 1.0);
    stroke_rr(cx0, b1t, cx1, b1b, sf(18.0), p.accent, 0.85, sf(1.4));
    pan_hover(cx0, b1t, cx1, b1b, sf(18.0), PAN_ID_START_NL);
    text(
        if nl != 0 { "Open NectarLink" } else { "Connect Phone" },
        TF_SSC.borrow().as_ref(),
        cx0,
        b1t,
        cx1,
        b1b,
        p.text,
        1.0,
    );

    // Mobile device settings link
    pan_hover(cx0, b2t, cx1, b2b, sf(14.0), PAN_ID_START_PHONE);
    text("Mobile device settings", TF_SC.borrow().as_ref(), cx0, b2t, cx1, b2b, p.sub, 1.0);
}

fn start_hub_notes_body(l: f32, t: f32, r: f32, b: f32, inn: f32) {
    let p = PALETTE.borrow();
    let cx0 = l + inn;
    let cx1 = r - inn;
    let b2b = b - sf(12.0);
    let b2t = b2b - sf(30.0);
    let b1b = b2t - sf(6.0);
    let b1t = b1b - sf(36.0);

    let notes = ST_NOTES_CACHE.borrow().clone();
    let mut y = t;
    if notes.is_empty() {
        fill_rr(cx0, y, cx1, y + sf(92.0), sf(12.0), p.panel, 0.5);
        stroke_rr(cx0, y, cx1, y + sf(92.0), sf(12.0), p.sep, 0.8, sf(1.0));
        st_text_wrap(
            "No quick notes yet.\nClick \"+ New Note\" below to jot down a reminder synced with Notch Notes.",
            &TF_S,
            cx0 + sf(12.0),
            y + sf(14.0),
            cx1 - sf(12.0),
            y + sf(82.0),
            p.sub,
        );
    } else {
        for note in notes.iter().take(8) {
            let nh = sf(44.0);
            if y + nh > b1t - sf(8.0) {
                break;
            }
            fill_rr(cx0, y, cx1, y + nh, sf(10.0), p.panel, 0.55);
            stroke_rr(cx0, y, cx1, y + nh, sf(10.0), p.sep, 0.8, sf(1.0));
            fill_rr(cx0 + sf(3.0), y + sf(10.0), cx0 + sf(6.0), y + nh - sf(10.0), sf(1.5), p.accent, 0.85);
            pan_hover(cx0, y, cx1, y + nh, sf(10.0), PAN_ID_START_NOTE_OPEN);
            text(crate::lang::keep(note), TF_S.borrow().as_ref(), cx0 + sf(14.0), y + sf(4.0), cx1 - sf(10.0), y + nh - sf(4.0), p.text, 1.0);
            y += nh + sf(6.0);
        }
    }

    fill_rr(cx0, b1t, cx1, b1b, sf(18.0), p.accent_soft, 1.0);
    stroke_rr(cx0, b1t, cx1, b1b, sf(18.0), p.accent, 0.85, sf(1.4));
    pan_hover(cx0, b1t, cx1, b1b, sf(18.0), PAN_ID_START_NOTE_NEW);
    text("+ New Note", TF_SSC.borrow().as_ref(), cx0, b1t, cx1, b1b, p.text, 1.0);

    pan_hover(cx0, b2t, cx1, b2b, sf(14.0), PAN_ID_START_NOTE_OPEN);
    text("Open in Notepad", TF_SC.borrow().as_ref(), cx0, b2t, cx1, b2b, p.sub, 1.0);
}

fn start_hub_files_body(l: f32, t: f32, r: f32, b: f32, inn: f32) {
    let p = PALETTE.borrow();
    let cx0 = l + inn;
    let cx1 = r - inn;
    let b2b = b - sf(12.0);
    let b2t = b2b - sf(30.0);
    let b1b = b2t - sf(6.0);
    let b1t = b1b - sf(36.0);

    let items = ST_QL_ITEMS.borrow().clone();
    let mut y = t;
    let mut shown = 0;
    let row_h = sf(38.0);
    let row_gap = sf(4.0);
    if items.is_empty() {
        st_text_wrap(
            "No shortcuts yet. Click \"+ Add shortcut\" below to add folders, apps, or URLs.",
            &TF_S,
            cx0,
            y + sf(8.0),
            cx1,
            b1t - sf(10.0),
            p.sub,
        );
    } else {
        // 16 have an id for clicking.
        for (i, it) in items.iter().take(16).enumerate() {
            if y + row_h > b1t - sf(8.0) {
                break;
            }
            let open_id = PAN_ID_START_QL_OPEN + i as i32;
            let del_id = PAN_ID_START_QL_DEL + i as i32;
            let del_x0 = cx1 - sf(26.0);
            let hovered = PAN_HOV.get() == open_id || PAN_HOV.get() == del_id;
            pan_hover(cx0 - sf(2.0), y, del_x0 - sf(2.0), y + row_h, sf(10.0), open_id);
            fill_rr(cx0 + sf(2.0), y + sf(6.0), cx0 + sf(28.0), y + sf(32.0), sf(8.0), p.accent_soft, 1.0);
            glyph(it.glyph, TF_GLYPH.borrow().as_ref(), cx0 + sf(15.0), y + sf(19.0), sf(9.0), p.accent, 1.0);
            text(&it.label, TF_S.borrow().as_ref(), cx0 + sf(36.0), y, del_x0 - sf(4.0), y + row_h, p.text, 1.0);
            pan_hover(del_x0, y + sf(6.0), cx1, y + row_h - sf(6.0), sf(8.0), del_id);
            if hovered {
                text("\u{00D7}", TF_SC.borrow().as_ref(), del_x0, y + sf(6.0), cx1, y + row_h - sf(6.0), p.sub, 1.0);
            }
            y += row_h + row_gap;
            shown = i + 1;
        }
    }

    fill_rr(cx0, b1t, cx1, b1b, sf(18.0), p.accent_soft, 1.0);
    stroke_rr(cx0, b1t, cx1, b1b, sf(18.0), p.accent, 0.85, sf(1.4));
    pan_hover(cx0, b1t, cx1, b1b, sf(18.0), PAN_ID_START_QL_ADD);
    text("+ Add shortcut", TF_SSC.borrow().as_ref(), cx0, b1t, cx1, b1b, p.text, 1.0);

    pan_hover(cx0, b2t, cx1, b2b, sf(14.0), PAN_ID_START_QL_EDIT);
    let more = items.len() - shown;
    let edit = if more > 0 { format!("Edit shortcuts file ({more} more)") } else { "Edit shortcuts file".to_string() };
    text(&edit, TF_SC.borrow().as_ref(), cx0, b2t, cx1, b2b, p.sub, 1.0);
}

// ---------------------------------------------------------------------------
// Bottom Footer Bar: User Profile + 4 Bordered Quick-Folder Pills + Settings/Lock/Power
// ---------------------------------------------------------------------------

fn start_footer(w: f32, m: f32, foot_t: f32) {
    let p = PALETTE.borrow();
    let fy = foot_t + sf(29.0);
    fill_rr(m, foot_t, w - m, foot_t + sf(1.0), 0.0, p.sep, 1.0);

    // Left: User circular avatar + bold name + subtitle
    let user_w = sf(190.0);
    pan_hover(m - sf(6.0), fy - sf(22.0), m + user_w, fy + sf(22.0), sf(10.0), PAN_ID_START_USER);
    fill_rr(m, fy - sf(17.0), m + sf(34.0), fy + sf(17.0), sf(17.0), p.accent_soft, 1.0);
    stroke_rr(m, fy - sf(17.0), m + sf(34.0), fy + sf(17.0), sf(17.0), p.accent, 0.5, sf(1.0));
    let user_ok = ST_USER_OK.get();
    let user_buf: [u16; 128] = *ST_USER.borrow();
    let ini: String = if user_ok && user_buf[0] != 0 {
        let mut c0 = user_buf[0];
        if (b'a' as u16..=b'z' as u16).contains(&c0) {
            c0 -= 32;
        }
        String::from_utf16_lossy(&[c0])
    } else {
        "?".to_string()
    };
    text(&ini, TF_SSC.borrow().as_ref(), m, fy - sf(17.0), m + sf(34.0), fy + sf(17.0), p.accent, 1.0);
    let name = if user_ok { from_wide(&user_buf) } else { "Account".to_string() };
    text(&name, TF_B.borrow().as_ref(), m + sf(44.0), fy - sf(17.0), m + user_w, fy + sf(1.0), p.text, 1.0);
    text("Local account", TF_XS.borrow().as_ref(), m + sf(44.0), fy + sf(1.0), m + user_w, fy + sf(17.0), p.sub, 1.0);

    // Right: Settings, Lock, Power icon buttons
    let btn_sz = sf(34.0);
    let btn_gap = sf(4.0);
    let pwr_x1 = w - m;
    let pwr_x0 = pwr_x1 - btn_sz;
    let lock_x1 = pwr_x0 - btn_gap;
    let lock_x0 = lock_x1 - btn_sz;
    let gear_x1 = lock_x0 - btn_gap;
    let gear_x0 = gear_x1 - btn_sz;
    let by0 = fy - btn_sz * 0.5;
    let by1 = fy + btn_sz * 0.5;

    if ST_POWER.get() != 0 {
        fill_rr(pwr_x0, by0, pwr_x1, by1, sf(9.0), p.active, 1.0);
    }
    pan_hover(pwr_x0, by0, pwr_x1, by1, sf(9.0), PAN_ID_START_POWER);
    glyph(0xE7E8, TF_GLYPH_MD.borrow().as_ref(), (pwr_x0 + pwr_x1) * 0.5, fy, sf(9.0), p.glyph, 1.0);

    pan_hover(lock_x0, by0, lock_x1, by1, sf(9.0), PAN_ID_START_LOCK);
    glyph(0xE72E, TF_GLYPH_MD.borrow().as_ref(), (lock_x0 + lock_x1) * 0.5, fy, sf(9.0), p.glyph, 1.0);

    pan_hover(gear_x0, by0, gear_x1, by1, sf(9.0), PAN_ID_START_GEAR);
    glyph(0xE713, TF_GLYPH_MD.borrow().as_ref(), (gear_x0 + gear_x1) * 0.5, fy, sf(9.0), p.glyph, 1.0);

    // Vertical separator before Quick-Folder Pills
    let sep_x = gear_x0 - sf(10.0);
    fill_rr(sep_x, fy - sf(11.0), sep_x + sf(1.0), fy + sf(11.0), 0.0, p.sep, 1.0);

    // 4 Crisp Bordered Quick-Folder Pills (Explorer, Docs, Downloads, Pictures) when width allows
    let pills: [(i32, u16, &str, f32); 4] = [
        (PAN_ID_START_FOOT_PIC, 0xEB9F, "Pictures", 80.0),
        (PAN_ID_START_FOOT_DL, 0xE896, "Downloads", 92.0),
        (PAN_ID_START_FOOT_DOCS, 0xE8B7, "Docs", 66.0),
        (PAN_ID_START_FOOT_EXP, 0xEC50, "Explorer", 82.0),
    ];
    let mut rx = sep_x - sf(10.0);
    let ph = sf(28.0);
    let py0 = fy - ph * 0.5;
    let py1 = fy + ph * 0.5;
    for (pid, gl, lbl, pw_dip) in pills {
        let pw = sf(pw_dip);
        let px0 = rx - pw;
        if px0 < m + user_w + sf(8.0) {
            break;
        }
        fill_rr(px0, py0, rx, py1, sf(9.0), p.chip, 0.9);
        stroke_rr(px0, py0, rx, py1, sf(9.0), p.sep, 0.95, sf(1.0));
        pan_hover(px0, py0, rx, py1, sf(9.0), pid);
        glyph(gl, TF_GLYPH_SM.borrow().as_ref(), px0 + sf(14.0), fy, sf(7.5), p.sub, 1.0);
        text(lbl, TF_XS.borrow().as_ref(), px0 + sf(25.0), py0, rx - sf(6.0), py1, p.text, 1.0);
        rx = px0 - sf(6.0);
    }
}

// ---------------------------------------------------------------------------
// Power Menu Popup
// ---------------------------------------------------------------------------

static ST_UPDATE_READY: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

pub fn power_entries(update: bool) -> Vec<(i32, u16, &'static str)> {
    let mut v = vec![(PAN_ID_START_SLEEP, 0xE708, "Sleep")];
    if update {
        v.push((PAN_ID_START_UPD_RESTART, 0xE777, "Update and restart"));
        v.push((PAN_ID_START_UPD_OFF, 0xE7E8, "Update and shut down"));
    }
    v.push((PAN_ID_START_RESTART, 0xE72C, "Restart"));
    v.push((PAN_ID_START_OFF, 0xE7E8, "Shut down"));
    v
}

fn start_power_menu(w: f32, h: f32, m: f32, foot_t: f32) {
    pan_hit(0.0, 0.0, w, h, PAN_ID_START_DISMISS);
    let p = PALETTE.borrow();
    let power = ST_POWER.get();
    let ask = power >= 2;
    let rs = power == 2 || power == 5;
    let upd = power >= 5;
    let mut rows = power_entries(ST_UPDATE_READY.get());
    if crate::to_windows::possible() {
        rows.push((PAN_ID_START_WINDOWS, 0xE7F4, "Switch to Windows"));
    }
    let r = w - m;
    let l = r - sf(220.0);
    let b = foot_t - sf(6.0);
    let t = b - if ask { sf(112.0) } else { sf(14.0) + rows.len() as f32 * sf(42.0) };
    for i in 0..4 {
        let e = sf((i * 2) as f32);
        fill_rr(l - e, t - e + sf(3.0), r + e, b + e + sf(3.0), sf(14.0) + e, p.shadow, 0.08);
    }
    surface(l, t, r, b, sf(14.0), p.panel);
    stroke_rr(l, t, r, b, sf(14.0), p.sep, 1.0, sf(1.0));
    pan_hit(l, t, r, b, PAN_ID_START_PMENU);
    if !ask {
        for (i, &(id, gl, lb)) in rows.iter().enumerate() {
            let y0 = t + sf(8.0) + i as f32 * sf(42.0);
            let y1 = y0 + sf(40.0);
            pan_hover(l + sf(6.0), y0, r - sf(6.0), y1, sf(10.0), id);
            glyph(gl, TF_GLYPH_MD.borrow().as_ref(), l + sf(28.0), (y0 + y1) * 0.5, sf(10.0), p.glyph, 1.0);
            text(lb, TF_B.borrow().as_ref(), l + sf(48.0), y0, r - sf(12.0), y1, p.text, 1.0);
        }
        return;
    }
    let title = match (upd, rs) {
        (true, true) => "Update and restart?",
        (true, false) => "Update and shut down?",
        (false, true) => "Restart now?",
        (false, false) => "Shut down now?",
    };
    text(title, TF_B.borrow().as_ref(), l + sf(16.0), t + sf(12.0), r - sf(16.0), t + sf(36.0), p.text, 1.0);
    text("Save your work first.", TF_SUB.borrow().as_ref(), l + sf(16.0), t + sf(36.0), r - sf(16.0), t + sf(56.0), p.sub, 1.0);
    let by0 = b - sf(48.0);
    let by1 = b - sf(12.0);
    let mid = (l + r) * 0.5;
    fill_rr(l + sf(12.0), by0, mid - sf(4.0), by1, sf(18.0), p.chip, 1.0);
    pan_hover(l + sf(12.0), by0, mid - sf(4.0), by1, sf(18.0), PAN_ID_START_NO);
    text("Cancel", TF_SSC.borrow().as_ref(), l + sf(12.0), by0, mid - sf(4.0), by1, p.text, 1.0);
    fill_rr(mid + sf(4.0), by0, r - sf(12.0), by1, sf(18.0), p.chip_hover, 1.0);
    pan_hover(mid + sf(4.0), by0, r - sf(12.0), by1, sf(18.0), PAN_ID_START_YES);
    let aksi = if rs { "Restart" } else { "Shut down" };
    text(aksi, TF_SSC.borrow().as_ref(), mid + sf(4.0), by0, r - sf(12.0), by1, p.text, 1.0);
}

// ---------------------------------------------------------------------------
// Floating Inline Pin Folder Popup (matching contoh start menu.jpeg)
// ---------------------------------------------------------------------------

fn start_folder_popup_draw(w: f32, h: f32, m: f32, lx1: f32) {
    let fi = ST_OPEN_FOLDER.get();
    if fi < 0 {
        return;
    }
    let Some(folder) = ST_FOLDERS.borrow().get(fi as usize).cloned() else {
        ST_OPEN_FOLDER.set(-1);
        return;
    };
    let p = PALETTE.borrow();
    // Dim backdrop
    fill_rr(0.0, 0.0, w, h, sf(16.0), rgba(0, 0, 0, 0.42), 1.0);
    pan_hit(0.0, 0.0, w, h, PAN_ID_START_DISMISS);

    let rows = ((folder.items.len().max(1) + 3) / 4).min(4) as f32;
    let pw = sf(372.0).min(lx1 - m);
    let ph = sf(56.0) + rows * sf(82.0) + sf(34.0);
    let cx = (m + lx1) * 0.5;
    let l = (cx - pw * 0.5).max(m);
    let t = (h * 0.44 - ph * 0.5).max(sf(68.0));
    let r = l + pw;
    let b = t + ph;

    for i in 0..5 {
        let e = sf((i * 2) as f32);
        fill_rr(l - e, t - e + sf(4.0), r + e, b + e + sf(4.0), sf(16.0) + e, p.shadow, 0.1);
    }
    surface(l, t, r, b, sf(16.0), p.panel);
    stroke_rr(l, t, r, b, sf(16.0), p.accent, 0.45, sf(1.2));
    pan_hit(l, t, r, b, PAN_ID_START_FOLDER_BACK);

    // Header: editable folder title + "+ Add" pill + "×" close
    let hdr_y0 = t + sf(12.0);
    let hdr_y1 = hdr_y0 + sf(30.0);
    let close_x0 = r - sf(12.0) - sf(28.0);
    let add_x0 = close_x0 - sf(6.0) - sf(64.0);
    pan_hover(l + sf(14.0), hdr_y0, add_x0 - sf(6.0), hdr_y1, sf(8.0), PAN_ID_START_FOLDER_RENAME);
    text(crate::lang::keep(&folder.name), TF_T2.borrow().as_ref(), l + sf(18.0), hdr_y0, add_x0 - sf(8.0), hdr_y1, p.text, 1.0);

    fill_rr(add_x0, hdr_y0 + sf(2.0), close_x0 - sf(6.0), hdr_y1 - sf(2.0), sf(10.0), p.accent_soft, 1.0);
    stroke_rr(add_x0, hdr_y0 + sf(2.0), close_x0 - sf(6.0), hdr_y1 - sf(2.0), sf(10.0), p.accent, 0.6, sf(1.0));
    pan_hover(add_x0, hdr_y0 + sf(2.0), close_x0 - sf(6.0), hdr_y1 - sf(2.0), sf(10.0), PAN_ID_START_FOLDER_ADD);
    text("+ Add", TF_XSC.borrow().as_ref(), add_x0, hdr_y0 + sf(2.0), close_x0 - sf(6.0), hdr_y1 - sf(2.0), p.text, 1.0);

    pan_hover(close_x0, hdr_y0 + sf(1.0), r - sf(12.0), hdr_y1 - sf(1.0), sf(14.0), PAN_ID_START_FOLDER_CLOSE);
    text("\u{00D7}", TF_SC.borrow().as_ref(), close_x0, hdr_y0 + sf(1.0), r - sf(12.0), hdr_y1 - sf(1.0), p.sub, 1.0);

    fill_rr(l + sf(14.0), hdr_y1 + sf(6.0), r - sf(14.0), hdr_y1 + sf(7.0), 0.0, p.sep, 1.0);

    // 4-column borderless app grid
    let gy0 = hdr_y1 + sf(12.0);
    let pad = sf(14.0);
    let gap = sf(6.0);
    let cw = (pw - pad * 2.0 - gap * 3.0) / 4.0;
    let ch = sf(76.0);
    for (k, item) in folder.items.iter().take(16).enumerate() {
        let col = (k % 4) as f32;
        let row = (k / 4) as f32;
        let x0 = l + pad + col * (cw + gap);
        let y0 = gy0 + row * (ch + gap);
        let x1 = x0 + cw;
        let y1 = y0 + ch;
        let fid = PAN_ID_START_FITEM + k as i32;
        let did = PAN_ID_START_FDEL + k as i32;
        let hovered = PAN_HOV.get() == fid || PAN_HOV.get() == did;
        pan_hover(x0, y0, x1, y1, sf(10.0), fid);
        draw_resolved_icon(item, (x0 + x1) * 0.5 - sf(16.0), y0 + sf(10.0), sf(32.0), 1.0);
        text(crate::lang::keep(item), TF_XSC.borrow().as_ref(), x0 + sf(2.0), y0 + sf(48.0), x1 - sf(2.0), y1 - sf(4.0), p.text, 1.0);
        // Hover remove pill top-right
        let dx0 = x1 - sf(18.0);
        let dy1 = y0 + sf(18.0);
        if hovered {
            fill_rr(dx0, y0 + sf(2.0), x1 - sf(2.0), dy1, sf(8.0), p.chip_hover, 1.0);
            pan_hover(dx0, y0 + sf(2.0), x1 - sf(2.0), dy1, sf(8.0), did);
            text("\u{00D7}", TF_XSC.borrow().as_ref(), dx0, y0 + sf(2.0), x1 - sf(2.0), dy1, p.sub, 1.0);
        }
    }

    // Footer hint
    text(
        "Click \u{00D7} on hover to remove  \u{00B7}  Click title to rename  \u{00B7}  Esc to close",
        TF_XSC.borrow().as_ref(),
        l + sf(12.0),
        b - sf(26.0),
        r - sf(12.0),
        b - sf(8.0),
        p.sub2,
        1.0,
    );
}

// ---------------------------------------------------------------------------
// Search Results View (kept crisp and responsive)
// ---------------------------------------------------------------------------

fn st_text_hl(s: &str, f: Option<&IDWriteTextFormat>, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F, mpos: i32, mlen: i32) {
    let wide = to_wide(s);
    let n = wide.len() as i32;
    if mpos < 0 || mlen <= 0 || mpos >= n {
        text(s, f, l, t, r, b, c, 1.0);
        return;
    }
    let Some(f) = f else { return };
    let Some(dw) = DW.borrow().as_ref().cloned() else { return };
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    let Ok(lay) = (unsafe { dw.CreateTextLayout(&wide, f, (r - l).max(1.0), (b - t).max(1.0)) }) else {
        text(s, Some(f), l, t, r, b, c, 1.0);
        return;
    };
    let rg = DWRITE_TEXT_RANGE { startPosition: mpos as u32, length: mlen as u32 };
    unsafe {
        let _ = lay.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, rg);
    }
    set_color(c, 1.0);
    if let Some(br) = BR.borrow().as_ref() {
        unsafe { rt.DrawTextLayout(pt2(l, t), &lay, br, D2D1_DRAW_TEXT_OPTIONS_CLIP) };
    }
}

fn st_hit_icon_draw(hh: &StHit, x: f32, y: f32, sz: f32) {
    st_hit_icon_draw_sized(hh, x, y, sz, 1.0, s(56.0));
}

fn st_hit_icon_draw_sized(hh: &StHit, x: f32, y: f32, sz: f32, a: f32, decode_px: i32) {
    let p = PALETTE.borrow();
    if hh.kind == ST_HIT_CALC || hh.kind == ST_HIT_CMD {
        let g: u16 = if hh.kind == ST_HIT_CALC { 0xE8EF } else { 0xE756 };
        glyph(g, TF_GLYPH_MD.borrow().as_ref(), x + sz * 0.5, y + sz * 0.5, sz * 0.56, p.glyph, a);
        return;
    }
    let not_loaded = ST_IDX
        .borrow()
        .get(hh.reference as usize)
        .is_some_and(|ix| !ix.icon_tried);
    if hh.kind == ST_HIT_APP_INDEX && not_loaded {
        super::start::start_icon_want(hh.reference, decode_px);
        fill_rr(x, y, x + sz, y + sz, sz * 0.25, p.chip, a);
        return;
    }
    let drawn = st_hit_icon_with(hh, decode_px, |ic| {
        if ic.src.is_some() {
            draw_icon_at(ic, x, y, sz, a);
            true
        } else {
            false
        }
    });
    if !drawn {
        let g = if hh.kind == ST_HIT_SETTING { 0xE713 } else { 0xE71D };
        let col = if hh.kind == ST_HIT_SETTING { p.glyph } else { p.sub };
        let scale = if hh.kind == ST_HIT_SETTING { 0.56 } else { 0.5 };
        glyph(g, TF_GLYPH_MD.borrow().as_ref(), x + sz * 0.5, y + sz * 0.5, sz * scale, col, a);
    }
}

fn st_append_parent(dst: &mut String, path: &str) {
    let Some(end) = path.rfind('\\') else { return };
    let start = path[..end].rfind('\\').map_or(0, |i| i + 1);
    if end <= start {
        return;
    }
    let seg: Vec<u16> = path[start..end].encode_utf16().take(259).collect();
    dst.push_str(" \u{00B7} ");
    dst.push_str(&String::from_utf16_lossy(&seg));
}

fn st_web_indexing() -> bool {
    let q = from_wide(&ST_QUERY.borrow()[..]);
    let mut rest: &str = "";
    let mode = w12_query_classify(&q, Some(&mut rest));
    if (mode != W12Q_NORMAL && mode != W12Q_FILES) || rest.is_empty() || !fs_indexing() {
        return false;
    }
    let n = ST_N_HITS.get().max(0) as usize;
    let hits = ST_HITS.borrow();
    !hits.iter().take(n).any(|h| h.kind == ST_HIT_FILE)
}

fn st_hit_kind(hh: &StHit) -> String {
    if hh.kind == ST_HIT_SETTING {
        return if st_setting_is_app(hh.reference.max(0) as usize) {
            "App".to_string()
        } else {
            "Windows Settings".to_string()
        };
    }
    if hh.kind == ST_HIT_CALC {
        return "Calculator \u{00B7} Enter to copy".to_string();
    }
    if hh.kind == ST_HIT_CMD {
        return "Command \u{00B7} Ctrl+Shift+Enter as admin".to_string();
    }
    if hh.kind == ST_HIT_FILE {
        if let Some(fs) = st_fs_result() {
            if hh.reference >= 0 && hh.reference < fs.n {
                let idx = hh.reference as usize;
                let f = fs.flags[idx];
                let mut out = String::from(if f & crate::files::model::W12FX_DIR != 0 {
                    "Folder"
                } else if f & crate::files::model::W12FX_RECENT != 0 {
                    "Recent"
                } else {
                    "File"
                });
                let p = &fs.path[idx];
                let end = p.iter().position(|&c| c == 0).unwrap_or(p.len());
                let path = String::from_utf16_lossy(&p[..end]);
                st_append_parent(&mut out, &path);
                return out;
            }
        }
    }
    if hh.kind == ST_HIT_APP_LIST {
        let apps = APPS.borrow();
        if let Some(a) = apps.get(hh.reference as usize) {
            if !a.wins.is_empty() {
                return "App \u{2022} Running".to_string();
            }
            if a.pin >= 0 || a.spin != 0 {
                return "App \u{2022} Pinned".to_string();
            }
        }
    }
    "App".to_string()
}

fn st_res_row(k: i32, x0: f32, y0: f32, x1: f32, y1: f32, big: bool) {
    let p = PALETTE.borrow();
    let sel = k == ST_SEL.get();
    if sel {
        fill_rr(x0, y0, x1, y1, sf(10.0), p.chip_hover, 1.0);
        let cy = (y0 + y1) * 0.5;
        let half = sf(if big { 10.0 } else { 8.0 });
        fill_rr(x0, cy - half, x0 + sf(3.0), cy + half, sf(1.5), p.accent, 1.0);
    }
    let n_hits = ST_N_HITS.get();
    let id = if k == n_hits { PAN_ID_START_FILES } else { PAN_ID_START_RES + k };
    pan_hover(x0, y0, x1, y1, sf(10.0), id);
    if k == n_hits {
        let q = from_wide(&ST_QUERY.borrow()[..]);
        let mut rest: &str = "";
        w12_query_classify(&q, Some(&mut rest));
        let full_label = format!("Search the web: \u{201C}{}\u{201D}", rest);
        let wide: Vec<u16> = full_label.encode_utf16().take(START_MAXQ as usize + 39).collect();
        let label = String::from_utf16_lossy(&wide);
        glyph(0xE774, TF_GLYPH_MD.borrow().as_ref(), x0 + sf(26.0), (y0 + y1) * 0.5, sf(10.0), p.glyph, 1.0);
        if st_web_indexing() {
            text(&label, TF_S.borrow().as_ref(), x0 + sf(48.0), y0 + sf(3.0), x1 - sf(30.0), y0 + sf(21.0), p.text, 1.0);
            text("Indexing files\u{2026}", TF_SUB.borrow().as_ref(), x0 + sf(48.0), y0 + sf(21.0), x1 - sf(30.0), y1 - sf(1.0), p.sub, 1.0);
        } else {
            text(&label, TF_S.borrow().as_ref(), x0 + sf(48.0), y0, x1 - sf(10.0), y1, p.text, 1.0);
        }
        glyph(0xE76C, TF_GLYPH_SM.borrow().as_ref(), x1 - sf(18.0), (y0 + y1) * 0.5, sf(8.0), p.sub, 1.0);
        return;
    }
    let hh: StHit = {
        let hits = ST_HITS.borrow();
        match hits.get(k as usize) {
            Some(h) => *h,
            None => return,
        }
    };
    if big {
        st_hit_icon_draw(&hh, x0 + sf(14.0), y0 + (y1 - y0 - sf(36.0)) * 0.5, sf(36.0));
        let name = st_hit_name(&hh);
        st_text_hl(&name, TF_B.borrow().as_ref(), x0 + sf(62.0), y0 + sf(12.0), x1 - sf(12.0), y0 + sf(34.0), p.text, hh.match_pos, hh.match_len);
        let ket = st_hit_kind(&hh);
        text(&ket, TF_SUB.borrow().as_ref(), x0 + sf(62.0), y0 + sf(34.0), x1 - sf(12.0), y0 + sf(52.0), p.sub, 1.0);
    } else {
        st_hit_icon_draw(&hh, x0 + sf(14.0), y0 + (y1 - y0 - sf(24.0)) * 0.5, sf(24.0));
        let name = st_hit_name(&hh);
        st_text_hl(&name, TF_S.borrow().as_ref(), x0 + sf(48.0), y0, x1 - sf(10.0), y1, p.text, hh.match_pos, hh.match_len);
    }
}

fn st_query_quoted_label(rest: &str) -> String {
    let quoted = format!("\u{201C}{}\u{201D}", rest);
    let wide: Vec<u16> = quoted.encode_utf16().take(START_MAXQ as usize + 39).collect();
    String::from_utf16_lossy(&wide)
}

fn st_preview(l: f32, t: f32, r: f32, b: f32) {
    let p = PALETTE.borrow();
    fill_rr(l, t, r, b, sf(16.0), p.chip, 1.0);
    stroke_rr(l, t, r, b, sf(16.0), p.sep, 1.0, sf(1.0));
    let cx = (l + r) * 0.5;
    let inn = sf(18.0);
    let sel = ST_SEL.get();
    let files = sel >= ST_N_HITS.get();
    let hit: Option<StHit> = if files { None } else { ST_HITS.borrow().get(sel as usize).copied() };
    let mut y = t + sf(36.0);
    if files {
        glyph(0xE774, TF_GLYPH_LG.borrow().as_ref(), cx, y + sf(28.0), sf(28.0), p.glyph, 1.0);
    } else if let Some(hh) = hit.as_ref() {
        st_hit_icon_draw(hh, cx - sf(28.0), y, sf(56.0));
    }
    y += sf(72.0);
    let title = if files {
        let q = from_wide(&ST_QUERY.borrow()[..]);
        let mut rest: &str = "";
        w12_query_classify(&q, Some(&mut rest));
        st_query_quoted_label(rest)
    } else {
        hit.as_ref().map(st_hit_name).unwrap_or_default()
    };
    st_text_wrap_c(&title, &TF_MEDC, l + inn, y, r - inn, y + sf(44.0), p.text);
    y += sf(46.0);
    let ket = if files {
        "Open in browser".to_string()
    } else {
        hit.as_ref().map(st_hit_kind).unwrap_or_default()
    };
    text(&ket, TF_SC.borrow().as_ref(), l + inn, y, r - inn, y + sf(18.0), p.sub, 1.0);
    y += sf(34.0);
    fill_rr(l + inn, y, r - inn, y + 1.0, 0.0, p.sep, 1.0);
    y += sf(14.0);
    let bh = sf(40.0);
    fill_rr(l + inn, y, r - inn, y + bh, sf(20.0), p.accent_soft, 1.0);
    stroke_rr(l + inn, y, r - inn, y + bh, sf(20.0), p.accent, 0.85, sf(1.4));
    pan_hover(l + inn, y, r - inn, y + bh, sf(20.0), PAN_ID_START_OPEN);
    let icon: u16 = if files { 0xE721 } else { 0xE8A7 };
    glyph(icon, TF_GLYPH_SM.borrow().as_ref(), l + inn + sf(22.0), y + bh * 0.5, sf(8.0), p.accent, 1.0);
    let aksi = if files { "Search" } else { "Open" };
    text(aksi, TF_SSC.borrow().as_ref(), l + inn, y, r - inn, y + bh, p.text, 1.0);
    text("\u{2191} \u{2193} select  \u{2022}  Enter open", TF_XSC.borrow().as_ref(), l + inn, b - sf(34.0), r - inn, b - sf(14.0), p.sub2, 1.0);
}

fn start_query_draw(m: f32, top: f32, lx1: f32) {
    let p = PALETTE.borrow();
    let q_len = ST_Q_LEN.get();
    let h = sf(42.0);
    if q_len == 0 {
        text(
            "Search apps, files, settings, or =math...",
            TF_B.borrow().as_ref(),
            m + sf(42.0),
            top,
            lx1 - sf(16.0),
            top + h,
            p.sub,
            1.0,
        );
        return;
    }
    let x = m + sf(42.0);
    let right = lx1 - sf(38.0);
    let q = st_query_text();
    let (caret, sel) = crate::text_edit::view("start", &q);
    let x_of = |at: usize| (x + super::core_c1::measure_text(&q[..at], TF_B.borrow().as_ref())).min(right);
    if !sel.is_empty() {
        fill_rr(x_of(sel.start) - sf(1.0), top + sf(9.0), x_of(sel.end) + sf(1.0), top + sf(33.0), sf(4.0), p.accent, 0.45);
    }
    text(&q, TF_B.borrow().as_ref(), x, top, right, top + h, p.text, 1.0);
    if sel.is_empty() {
        let cx = x_of(caret) + sf(1.0);
        fill_rr(cx, top + sf(12.0), cx + sf(1.5), top + sf(30.0), 0.0, p.accent, 1.0);
    }
    // Clear button
    let clr_x0 = lx1 - sf(34.0);
    pan_hover(clr_x0, top + sf(7.0), lx1 - sf(6.0), top + h - sf(7.0), sf(14.0), PAN_ID_START_Q_CLEAR);
    text("\u{00D7}", TF_SC.borrow().as_ref(), clr_x0, top + sf(7.0), lx1 - sf(6.0), top + h - sf(7.0), p.sub, 1.0);
}

// ---------------------------------------------------------------------------
// Unified Scrollable Left Column (Pinned + Pin Folders -> Recommended -> All)
// ---------------------------------------------------------------------------

fn draw_all_app_icon(rf: StAllAppRef, x: f32, y: f32, sz: f32, decode_px: i32) {
    let p = PALETTE.borrow();
    if rf.kind == 0 {
        let hit = StHit {
            kind: ST_HIT_APP_INDEX,
            reference: rf.reference,
            score: 0,
            match_pos: -1,
            match_len: 0,
            order: 0,
        };
        st_hit_icon_draw_sized(&hit, x, y, sz, 1.0, decode_px);
    } else {
        let drawn = {
            let mut apps = APPS.borrow_mut();
            match apps.get_mut(rf.reference as usize) {
                Some(app) if app.icon.src.is_some() => {
                    draw_icon_at(&mut app.icon, x, y, sz, 1.0);
                    true
                }
                _ => false,
            }
        };
        if !drawn {
            glyph(0xE71D, TF_GLYPH_MD.borrow().as_ref(), x + sz * 0.5, y + sz * 0.5, sz * 0.5, p.sub, 1.0);
        }
    }
}

fn draw_all_list_row(
    orig_i: i32,
    rf: StAllAppRef,
    group_label: Option<&'static str>,
    m: f32,
    list_right: f32,
    y: f32,
    row_h: f32,
    clip_t: f32,
    clip_b: f32,
    decode_px: i32,
) {
    if y + row_h <= clip_t || y >= clip_b {
        return;
    }
    let p = PALETTE.borrow();
    let x0 = if group_label.is_some() || ST_VIEW_MODE.get() == 2 { m + sf(30.0) } else { m };
    let x1 = list_right;
    if let Some(gl) = group_label {
        fill_rr(m, y + sf(7.0), m + sf(24.0), y + sf(31.0), sf(8.0), p.accent_soft, 1.0);
        text(gl, TF_SSC.borrow().as_ref(), m, y + sf(7.0), m + sf(24.0), y + sf(31.0), p.accent, 1.0);
    }
    let row_id = PAN_ID_START_ALL_APP + orig_i;
    let pin_id = PAN_ID_START_ALL_PIN + orig_i;
    let menu_id = PAN_ID_START_ALL_MENU + orig_i;
    let hov = PAN_HOV.get();
    let row_hovered = hov == row_id || hov == pin_id || hov == menu_id;

    let menu_w = sf(28.0);
    let pin_w = sf(50.0);
    let text_right = if row_hovered { x1 - menu_w - pin_w - sf(10.0) } else { x1 - sf(10.0) };

    if row_hovered {
        fill_rr(x0, y, x1, y + row_h, sf(9.0), p.hover, 1.0);
    }
    pan_hit(x0, y.max(clip_t), if row_hovered { text_right } else { x1 }, (y + row_h).min(clip_b), row_id);

    draw_all_app_icon(rf, x0 + sf(8.0), y + (row_h - sf(22.0)) * 0.5, sf(22.0), decode_px);
    st_all_app_with_name(rf, |name| {
        text(crate::lang::keep(name), TF_S.borrow().as_ref(), x0 + sf(38.0), y, text_right, y + row_h, p.text, 1.0);
    });

    // Inline hover quick actions: Pin star pill + '...' context menu button
    if row_hovered {
        let pinned = is_all_row_pinned(orig_i);
        let px1 = x1 - menu_w - sf(6.0);
        let px0 = px1 - pin_w;
        let py0 = y + sf(6.0);
        let py1 = y + row_h - sf(6.0);
        fill_rr(px0, py0, px1, py1, sf(8.0), if pinned { p.accent_soft } else { p.chip }, 1.0);
        stroke_rr(px0, py0, px1, py1, sf(8.0), if pinned { p.accent } else { p.sep }, 0.85, sf(1.0));
        pan_hover(px0, py0.max(clip_t), px1, py1.min(clip_b), sf(8.0), pin_id);
        text(if pinned { "Pinned" } else { "Pin" }, TF_XSC.borrow().as_ref(), px0, py0, px1, py1, if pinned { p.accent } else { p.text }, 1.0);

        let mx0 = x1 - menu_w - sf(2.0);
        let mx1 = x1 - sf(2.0);
        fill_rr(mx0, py0, mx1, py1, sf(8.0), p.chip, 1.0);
        pan_hover(mx0, py0.max(clip_t), mx1, py1.min(clip_b), sf(8.0), menu_id);
        glyph(0xE712, TF_GLYPH_SM.borrow().as_ref(), (mx0 + mx1) * 0.5, (py0 + py1) * 0.5, sf(7.5), p.sub, 1.0);
    }
}

fn start_unified_left_draw(m: f32, lx1: f32, list_top: f32, list_bottom: f32) {
    st_all_apps_ensure();
    let p = PALETTE.borrow();
    let view_h = (list_bottom - list_top).max(sf(120.0));
    ST_UNIFIED_VIEW_H.set(view_h);
    let scroll_f = ST_ALL_SCROLL_F.get().clamp(0.0, unified_max_scroll());
    let view_mode = ST_VIEW_MODE.get();
    let filter_mode = ST_FILTER_MODE.get();
    let show_az_rail = view_mode == 2;
    let rail_w = if show_az_rail { sf(20.0) } else { sf(8.0) };
    let content_r = lx1 - rail_w - sf(4.0);
    let col_w = content_r - m;

    let clip = windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
        left: (m - sf(2.0)).floor(),
        top: list_top.floor(),
        right: (content_r + sf(2.0)).ceil(),
        bottom: list_bottom.ceil(),
    };
    if let Some(rt) = RT.borrow().as_ref() {
        unsafe {
            rt.PushAxisAlignedClip(&clip, windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED)
        };
    }

    let mut cy: f32 = 0.0; // content-space cursor

    // ------------------------------------------------------------------ 1. PINNED
    let hdr_h = sf(28.0);
    let py = list_top + cy - scroll_f;
    let pins: Vec<i32> = ST_PIN.borrow().clone();
    let folders: Vec<PinFolder> = ST_FOLDERS.borrow().clone();
    let total_pinned_tiles = folders.len() + pins.len();

    if py + hdr_h > list_top && py < list_bottom {
        text("Pinned", TF_B.borrow().as_ref(), m, py, m + sf(80.0), py + hdr_h, p.text, 1.0);
        if total_pinned_tiles > 0 {
            let cx0 = m + sf(64.0);
            fill_rr(cx0, py + sf(5.0), cx0 + sf(28.0), py + sf(23.0), sf(9.0), p.chip, 1.0);
            text(&total_pinned_tiles.to_string(), TF_XSC.borrow().as_ref(), cx0, py + sf(5.0), cx0 + sf(28.0), py + sf(23.0), p.sub, 1.0);
        }
        // Right buttons: "+ Folder" & "Show all >" / "Show less"
        let show_lbl = if ST_PIN_EXPANDED.get() { "Show less" } else { "Show all \u{203A}" };
        let show_w = sf(78.0);
        let add_w = sf(74.0);
        let sx0 = content_r - show_w;
        let ax0 = sx0 - sf(6.0) - add_w;
        fill_rr(ax0, py + sf(2.0), sx0 - sf(6.0), py + hdr_h - sf(2.0), sf(11.0), p.chip, 0.9);
        stroke_rr(ax0, py + sf(2.0), sx0 - sf(6.0), py + hdr_h - sf(2.0), sf(11.0), p.sep, 0.9, sf(1.0));
        pan_hover(ax0, (py + sf(2.0)).max(list_top), sx0 - sf(6.0), (py + hdr_h - sf(2.0)).min(list_bottom), sf(11.0), PAN_ID_START_PIN_ADD);
        text("+ Folder", TF_XSC.borrow().as_ref(), ax0, py + sf(2.0), sx0 - sf(6.0), py + hdr_h - sf(2.0), p.text, 1.0);

        fill_rr(sx0, py + sf(2.0), content_r, py + hdr_h - sf(2.0), sf(11.0), p.chip_hover, 0.9);
        pan_hover(sx0, (py + sf(2.0)).max(list_top), content_r, (py + hdr_h - sf(2.0)).min(list_bottom), sf(11.0), PAN_ID_START_PIN_EXPAND);
        text(show_lbl, TF_XSC.borrow().as_ref(), sx0, py + sf(2.0), content_r, py + hdr_h - sf(2.0), p.text, 1.0);
    }
    cy += hdr_h + sf(6.0);

    let pin_cols: usize = if col_w >= sf(500.0) { 6 } else { 5 };
    let pin_gap = sf(6.0);
    let cell_w = (col_w - (pin_cols as f32 - 1.0) * pin_gap) / pin_cols as f32;
    let cell_h = sf(76.0);
    let max_tiles = if ST_PIN_EXPANDED.get() { total_pinned_tiles } else { total_pinned_tiles.min(pin_cols * 2) };
    if total_pinned_tiles == 0 {
        let ey = list_top + cy - scroll_f;
        if ey + sf(24.0) > list_top && ey < list_bottom {
            text("No pinned apps yet — hover any app in All below to Pin.", TF_S.borrow().as_ref(), m, ey, content_r, ey + sf(24.0), p.sub, 1.0);
        }
        cy += sf(30.0);
    } else {
        for slot in 0..max_tiles {
            let col = slot % pin_cols;
            let row = slot / pin_cols;
            let x0 = m + col as f32 * (cell_w + pin_gap);
            let y0 = list_top + cy + row as f32 * (cell_h + pin_gap) - scroll_f;
            if slot < folders.len() {
                start_folder_cell(slot, &folders[slot], x0, y0, x0 + cell_w, y0 + cell_h, list_top, list_bottom);
            } else {
                let pi = slot - folders.len();
                let ai = pins[pi];
                start_pin_cell(ai, x0, y0, x0 + cell_w, y0 + cell_h, list_top, list_bottom);
                if ST_HOME_SEL.get() == pi as i32 && y0 + cell_h > list_top && y0 < list_bottom {
                    home_focus_ring(x0, y0, x0 + cell_w, y0 + cell_h, p.accent);
                }
            }
        }
        let pin_rows = (max_tiles + pin_cols - 1) / pin_cols;
        cy += pin_rows as f32 * (cell_h + pin_gap) + sf(8.0);
    }
    // Floating translucent ghost tile while dragging a Pinned app to reorder.
    if ST_PIN_DRAG_ON.get() {
        let drag_ai = ST_PIN_DRAG_AI.get();
        let cur = ST_PIN_DRAG_CUR.get();
        let pm = sf(PAN_MARGIN as f32);
        let gx = cur.x as f32 - pm - cell_w * 0.5;
        let gy = cur.y as f32 - pm - cell_h * 0.5;
        let gr = rf(gx, gy, gx + cell_w, gy + cell_h);
        fill_rr(gr.left, gr.top, gr.right, gr.bottom, sf(12.0), p.chip_hover, 0.92);
        stroke_rr(gr.left, gr.top, gr.right, gr.bottom, sf(12.0), p.accent, 0.95, sf(1.6));
        let mut apps = APPS.borrow_mut();
        if let Some(app) = apps.get_mut(drag_ai as usize) {
            let icon_sz = sf(34.0);
            let cx = (gr.left + gr.right) * 0.5;
            draw_icon_at(&mut app.icon, cx - icon_sz * 0.5, gr.top + sf(10.0), icon_sz, 1.0);
            text(&app.name, TF_XSC.borrow().as_ref(), gr.left + sf(3.0), gr.top + sf(52.0), gr.right - sf(3.0), gr.bottom - sf(4.0), p.text, 1.0);
        }
    }

    // ------------------------------------------------------------------ 2. RECOMMENDED
    let sep1_y = list_top + cy - scroll_f;
    if sep1_y > list_top && sep1_y < list_bottom {
        fill_rr(m, sep1_y, content_r, sep1_y + sf(1.0), 0.0, p.sep, 0.8);
    }
    cy += sf(10.0);
    let rec_hdr_y = list_top + cy - scroll_f;
    if rec_hdr_y + sf(24.0) > list_top && rec_hdr_y < list_bottom {
        text("Recommended", TF_B.borrow().as_ref(), m, rec_hdr_y, content_r, rec_hdr_y + sf(24.0), p.text, 1.0);
    }
    cy += sf(28.0);

    let recs: Vec<i32> = ST_REC.borrow().clone();
    if recs.is_empty() {
        let ey = list_top + cy - scroll_f;
        if ey + sf(24.0) > list_top && ey < list_bottom {
            text("Recent and running apps will appear here.", TF_S.borrow().as_ref(), m, ey, content_r, ey + sf(24.0), p.sub, 1.0);
        }
        cy += sf(32.0);
    } else {
        let rec_show = recs.len().min(HOME_REC_MAX as usize);
        let rw = (col_w - sf(8.0)) * 0.5;
        let rh = sf(48.0);
        let rgap = sf(4.0);
        for (i, &ai) in recs.iter().take(rec_show).enumerate() {
            let x0 = m + (i % 2) as f32 * (rw + sf(8.0));
            let y0 = list_top + cy + (i / 2) as f32 * (rh + rgap) - scroll_f;
            start_row(ai, PAN_ID_START_REC + ai, x0, y0, x0 + rw, y0 + rh, list_top, list_bottom);
            if ST_HOME_SEL.get() == (pins.len() + i) as i32 && y0 + rh > list_top && y0 < list_bottom {
                home_focus_ring(x0, y0, x0 + rw, y0 + rh, p.accent);
            }
        }
        let rec_rows = (rec_show + 1) / 2;
        cy += rec_rows as f32 * (rh + rgap) + sf(10.0);
    }

    // ------------------------------------------------------------------ 3. ALL APPS (UNIFIED)
    let sep2_y = list_top + cy - scroll_f;
    if sep2_y > list_top && sep2_y < list_bottom {
        fill_rr(m, sep2_y, content_r, sep2_y + sf(1.0), 0.0, p.sep, 0.8);
    }
    cy += sf(10.0);

    let filtered = filtered_all_indices();
    let all_hdr_y = list_top + cy - scroll_f;
    if all_hdr_y + sf(30.0) > list_top && all_hdr_y < list_bottom {
        text("All", TF_B.borrow().as_ref(), m, all_hdr_y, m + sf(40.0), all_hdr_y + sf(28.0), p.text, 1.0);
        let cx0 = m + sf(32.0);
        fill_rr(cx0, all_hdr_y + sf(5.0), cx0 + sf(34.0), all_hdr_y + sf(23.0), sf(9.0), p.chip, 1.0);
        text(&filtered.len().to_string(), TF_XSC.borrow().as_ref(), cx0, all_hdr_y + sf(5.0), cx0 + sf(34.0), all_hdr_y + sf(23.0), p.sub, 1.0);

        // Segmented pill switcher: Category | Grid | List A-Z
        let seg_w = sf(204.0);
        let seg_x0 = content_r - seg_w;
        let seg_y0 = all_hdr_y + sf(1.0);
        let seg_y1 = all_hdr_y + sf(27.0);
        fill_rr(seg_x0, seg_y0, content_r, seg_y1, sf(10.0), p.chip, 0.9);
        stroke_rr(seg_x0, seg_y0, content_r, seg_y1, sf(10.0), p.sep, 0.85, sf(1.0));
        let sw = (seg_w - sf(6.0)) / 3.0;
        for (mi, lbl) in ["Category", "Grid", "List A-Z"].iter().enumerate() {
            let bx0 = seg_x0 + sf(3.0) + mi as f32 * sw;
            let bx1 = bx0 + sw;
            let active = view_mode == mi as i32;
            if active {
                fill_rr(bx0, seg_y0 + sf(2.0), bx1, seg_y1 - sf(2.0), sf(8.0), p.chip_hover, 1.0);
                stroke_rr(bx0, seg_y0 + sf(2.0), bx1, seg_y1 - sf(2.0), sf(8.0), p.accent, 0.55, sf(1.0));
            }
            pan_hover(bx0, (seg_y0 + sf(2.0)).max(list_top), bx1, (seg_y1 - sf(2.0)).min(list_bottom), sf(8.0), PAN_ID_START_VIEW_MODE + mi as i32);
            text(lbl, TF_XSC.borrow().as_ref(), bx0, seg_y0 + sf(2.0), bx1, seg_y1 - sf(2.0), if active { p.text } else { p.sub }, 1.0);
        }
    }
    cy += sf(34.0);

    // Filter chips: All | AetherRS | Apps | Tools
    let chip_y = list_top + cy - scroll_f;
    if chip_y + sf(26.0) > list_top && chip_y < list_bottom {
        let mut fx = m;
        for (fi, (lbl, w_dip)) in [("All", 46.0), ("AetherRS", 76.0), ("Apps", 56.0), ("Tools", 58.0)].iter().enumerate() {
            let fw = sf(*w_dip);
            let active = filter_mode == fi as i32;
            if active {
                fill_rr(fx, chip_y, fx + fw, chip_y + sf(24.0), sf(12.0), p.accent, 0.92);
            } else {
                fill_rr(fx, chip_y, fx + fw, chip_y + sf(24.0), sf(12.0), p.chip, 0.85);
                stroke_rr(fx, chip_y, fx + fw, chip_y + sf(24.0), sf(12.0), p.sep, 0.85, sf(1.0));
            }
            pan_hover(fx, chip_y.max(list_top), fx + fw, (chip_y + sf(24.0)).min(list_bottom), sf(12.0), PAN_ID_START_FILTER + fi as i32);
            text(
                lbl,
                TF_XSC.borrow().as_ref(),
                fx,
                chip_y,
                fx + fw,
                chip_y + sf(24.0),
                if active { super::widgets::on_accent(p.accent) } else { p.sub },
                1.0,
            );
            fx += fw + sf(6.0);
        }
    }
    cy += sf(32.0);
    ST_UNIFIED_ALL_Y.set(cy);

    let decode_px = s(28.0);
    let all_refs = ST_ALL_APPS.borrow();
    let all_meta = ST_ALL_META.borrow();

    if filtered.is_empty() {
        let ey = list_top + cy - scroll_f;
        if ey + sf(24.0) > list_top && ey < list_bottom {
            let busy = ST_IDX_BUSY.load(std::sync::atomic::Ordering::SeqCst) && ST_IDX.borrow().is_empty();
            let note = if busy { "Loading app list\u{2026}" } else { "No apps match this filter." };
            text(note, TF_S.borrow().as_ref(), m, ey, content_r, ey + sf(24.0), p.sub, 1.0);
        }
        cy += sf(36.0);
    } else if view_mode == 1 {
        // GRID VIEW
        let gcols: usize = if col_w >= sf(500.0) { 5 } else { 4 };
        let ggap = sf(6.0);
        let gw = (col_w - (gcols as f32 - 1.0) * ggap) / gcols as f32;
        let gh = sf(74.0);
        let row_step = gh + ggap;
        let total_rows = (filtered.len() + gcols - 1) / gcols;
        let first_row = (((scroll_f - cy) / row_step).floor().max(0.0) as usize).min(total_rows);
        let last_row = ((((scroll_f + view_h - cy) / row_step).ceil().max(0.0) as usize) + 1).min(total_rows);
        for r_idx in first_row..last_row {
            for c_idx in 0..gcols {
                let idx_f = r_idx * gcols + c_idx;
                let Some(&orig_i) = filtered.get(idx_f) else { break };
                let Some(&rf) = all_refs.get(orig_i as usize) else { continue };
                let x0 = m + c_idx as f32 * (gw + ggap);
                let y0 = list_top + cy + r_idx as f32 * row_step - scroll_f;
                let x1 = x0 + gw;
                let y1 = y0 + gh;
                if y1 <= list_top || y0 >= list_bottom {
                    continue;
                }
                pan_hover(x0, y0.max(list_top), x1, y1.min(list_bottom), sf(11.0), PAN_ID_START_ALL_APP + orig_i);
                draw_all_app_icon(rf, (x0 + x1) * 0.5 - sf(16.0), y0 + sf(10.0), sf(32.0), s(36.0));
                st_all_app_with_name(rf, |name| {
                    text(crate::lang::keep(name), TF_XSC.borrow().as_ref(), x0 + sf(3.0), y0 + sf(48.0), x1 - sf(3.0), y1 - sf(4.0), p.text, 1.0);
                });
            }
        }
        cy += total_rows as f32 * row_step + sf(12.0);
    } else if view_mode == 0 {
        // CATEGORY VIEW
        let cats: [&str; 6] = [
            "AetherRS Apps",
            "System & Admin Tools",
            "Development",
            "Internet & Communication",
            "Media & Graphics",
            "Apps & Utilities",
        ];
        let mut buckets: [Vec<i32>; 6] = Default::default();
        for &orig_i in &filtered {
            if let Some(&rf) = all_refs.get(orig_i as usize) {
                let cname = st_all_app_with_name(rf, app_category_name);
                let bi = cats.iter().position(|&c| c == cname).unwrap_or(5);
                buckets[bi].push(orig_i);
            }
        }
        let row_h = sf(36.0);
        let row_step = sf(38.0);
        for (bi, list) in buckets.iter().enumerate() {
            if list.is_empty() {
                continue;
            }
            let hy = list_top + cy - scroll_f;
            if hy + sf(24.0) > list_top && hy < list_bottom {
                text(cats[bi], TF_SS.borrow().as_ref(), m, hy, content_r, hy + sf(22.0), p.accent, 1.0);
            }
            cy += sf(24.0);
            for &orig_i in list {
                let y = list_top + cy - scroll_f;
                if y + row_h > list_top && y < list_bottom {
                    if let Some(&rf) = all_refs.get(orig_i as usize) {
                        draw_all_list_row(orig_i, rf, None, m, content_r, y, row_h, list_top, list_bottom, decode_px);
                    }
                }
                cy += row_step;
            }
            cy += sf(8.0);
        }
    } else {
        // LIST A-Z VIEW (Virtualized for 60-240 FPS with hundreds of apps)
        let row_h = sf(38.0);
        let row_step = sf(40.0);
        let n = filtered.len();
        let first = (((scroll_f - cy) / row_step).floor().max(0.0) as usize).min(n);
        let last = ((((scroll_f + view_h - cy) / row_step).ceil().max(0.0) as usize) + 1).min(n);
        let mut prev_ch = if first > 0 {
            filtered
                .get(first - 1)
                .and_then(|&oi| all_meta.get(oi as usize))
                .map(|m| m.group_ch)
                .unwrap_or('\0')
        } else {
            '\0'
        };
        for idx_f in first..last {
            let orig_i = filtered[idx_f];
            let (Some(&rf), Some(&meta)) = (all_refs.get(orig_i as usize), all_meta.get(orig_i as usize)) else {
                continue;
            };
            let starts = meta.group_ch != prev_ch;
            prev_ch = meta.group_ch;
            let y = list_top + cy + idx_f as f32 * row_step - scroll_f;
            draw_all_list_row(
                orig_i,
                rf,
                if starts { Some(meta.group) } else { None },
                m,
                content_r,
                y,
                row_h,
                list_top,
                list_bottom,
                decode_px,
            );
        }
        // Prefetch 2 icons just below the viewport fold
        for idx_f in last..(last + 2).min(n) {
            let orig_i = filtered[idx_f];
            if let Some(&rf) = all_refs.get(orig_i as usize) {
                if rf.kind == 0 {
                    super::start::start_icon_want(rf.reference, decode_px);
                }
            }
        }
        cy += n as f32 * row_step + sf(14.0);
    }

    drop(all_meta);
    drop(all_refs);
    ST_UNIFIED_TOTAL_H.set(cy);

    if let Some(rt) = RT.borrow().as_ref() {
        unsafe { rt.PopAxisAlignedClip() };
    }

    // Sticky A-Z Vertical Jump Rail on right edge of left column (List A-Z mode)
    if show_az_rail {
        let letter_h = (list_bottom - list_top) / 26.0;
        let letter_x = lx1 - rail_w;
        let tf_xsc = TF_XSC.borrow();
        for (i, &letter) in super::start::ALPHA_LABELS.iter().enumerate() {
            let y = list_top + i as f32 * letter_h;
            pan_hover(letter_x, y, lx1, y + letter_h, sf(4.0), PAN_ID_START_ALPHA + i as i32);
            text(letter, tf_xsc.as_ref(), letter_x, y, lx1, y + letter_h, p.sub2, 1.0);
        }
    } else if cy > view_h {
        // Thin vertical scroll thumb in Grid/Category mode
        let track_h = list_bottom - list_top;
        let thumb_h = (track_h * (view_h / cy)).clamp(sf(28.0), track_h);
        let frac = (scroll_f / (cy - view_h).max(1.0)).clamp(0.0, 1.0);
        let ty = list_top + frac * (track_h - thumb_h);
        fill_rr(lx1 - sf(4.0), ty, lx1, ty + thumb_h, sf(2.0), p.sub2, 0.55);
    }
}

// ---------------------------------------------------------------------------
// Main Start Menu Entry Point
// ---------------------------------------------------------------------------

pub fn start_draw(w: f32, h: f32) {
    crate::log::timed("lists", start_build_lists);
    let m = sf(20.0);
    let top = sf(18.0);
    let col_gap = sf(18.0);
    let collapsed = ST_SIDE_COLLAPSED.get() || side_hub_hidden_by_ini();
    let show_side = !collapsed || ST_Q_LEN.get() != 0;
    let hub_w = if show_side { sf(254.0).min((w - m * 2.0) * 0.34) } else { 0.0 };
    let lx1 = if show_side { w - m - hub_w - col_gap } else { w - m };
    let px0 = w - m - hub_w;
    let px1 = w - m;
    let body_bot = h - sf(66.0);
    let foot_t = h - sf(58.0);
    let p = PALETTE.borrow();

    // Top search pill (plus expand Hub pill when collapsed)
    let search_r = if collapsed && ST_Q_LEN.get() == 0 && !side_hub_hidden_by_ini() {
        lx1 - sf(72.0)
    } else {
        lx1
    };
    let search_h = sf(42.0);
    fill_rr(m, top, search_r, top + search_h, sf(21.0), p.chip, 1.0);
    stroke_rr(
        m,
        top,
        search_r,
        top + search_h,
        sf(21.0),
        if ST_Q_LEN.get() > 0 { p.accent } else { p.sep },
        if ST_Q_LEN.get() > 0 { 0.75 } else { 0.95 },
        sf(1.1),
    );
    pan_hover(m, top, search_r, top + search_h, sf(21.0), PAN_ID_START_Q);
    glyph(0xE721, TF_GLYPH.borrow().as_ref(), m + sf(21.0), top + search_h * 0.5, sf(9.5), p.sub, 1.0);
    start_query_draw(m, top, search_r);

    if collapsed && ST_Q_LEN.get() == 0 && !side_hub_hidden_by_ini() {
        let ex0 = search_r + sf(8.0);
        fill_rr(ex0, top + sf(4.0), lx1, top + search_h - sf(4.0), sf(17.0), p.chip, 1.0);
        stroke_rr(ex0, top + sf(4.0), lx1, top + search_h - sf(4.0), sf(17.0), p.sep, 0.9, sf(1.0));
        pan_hover(ex0, top + sf(4.0), lx1, top + search_h - sf(4.0), sf(17.0), PAN_ID_START_SIDE_COLLAPSE);
        text("\u{00AB} Hub", TF_XSC.borrow().as_ref(), ex0, top + sf(4.0), lx1, top + search_h - sf(4.0), p.text, 1.0);
    }

    if ST_Q_LEN.get() != 0 {
        let sec_y = top + sf(56.0);
        let mut y = sec_y;
        let list_bot = body_bot;
        let n_hits = ST_N_HITS.get();
        if n_hits != 0 {
            text("Best match", TF_SS.borrow().as_ref(), m, y, lx1, y + sf(18.0), p.sub, 1.0);
            y += sf(24.0);
            st_res_row(0, m, y, lx1, y + sf(64.0), true);
            y += sf(64.0) + sf(12.0);
            if n_hits > 1 {
                text("Apps & Results", TF_SS.borrow().as_ref(), m, y, lx1, y + sf(18.0), p.sub, 1.0);
                y += sf(24.0);
            }
            let rh = sf(40.0);
            let fit = ((list_bot - sf(52.0) - y) / (rh + sf(2.0))) as i32;
            let sel = ST_SEL.get();
            let mut first = 1;
            if fit > 0 && sel < n_hits && sel >= first + fit {
                first = sel - fit + 1;
            }
            for k in first..n_hits.min(first + fit) {
                st_res_row(k, m, y, lx1, y + rh, false);
                y += rh + sf(2.0);
            }
        } else {
            let busy = ST_IDX_BUSY.load(std::sync::atomic::Ordering::SeqCst) && ST_IDX.borrow().is_empty();
            let note = if busy { "Loading app list\u{2026}" } else { "No matching apps" };
            text(note, TF_S.borrow().as_ref(), m, y, lx1, y + sf(20.0), p.sub, 1.0);
            y += sf(30.0);
        }
        y += sf(6.0);
        fill_rr(m + sf(10.0), y, lx1 - sf(10.0), y + 1.0, 0.0, p.sep, 1.0);
        y += sf(8.0);
        st_res_row(n_hits, m, y, lx1, y + sf(40.0), false);
        crate::log::timed("preview", || st_preview(px0, top, px1, body_bot));
        start_footer(w, m, foot_t);
        if ST_POWER.get() != 0 {
            start_power_menu(w, h, m, foot_t);
        }
        return;
    }

    // Unified Scrollable Left Column (Pinned + Pin Folders -> Recommended -> All)
    let list_top = top + search_h + sf(12.0);
    crate::log::timed("apps", || start_unified_left_draw(m, lx1, list_top, body_bot));

    // Sticky Collapsible Right Hub
    if show_side {
        crate::log::timed("hub", || start_right_hub(px0, top, px1, body_bot));
    }

    // Bottom Footer Bar
    start_footer(w, m, foot_t);

    // Floating Inline Pin Folder Popup (above everything except power menu)
    if ST_OPEN_FOLDER.get() >= 0 {
        start_folder_popup_draw(w, h, m, lx1);
    }

    // Power Menu Popup
    if ST_POWER.get() != 0 {
        start_power_menu(w, h, m, foot_t);
    }
}
