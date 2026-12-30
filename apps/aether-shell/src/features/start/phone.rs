//! The phone (NectarLink) in the right column.

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use aether_shell_rt::drawing::{TF_B, TF_GLYPH, TF_SC, TF_SSC, TF_XS, fill_rr, glyph, rgba, stroke_rr, text};
use aether_shell_rt::icons::{Icon, icon_from_parsing_name};
use aether_shell_rt::prelude::*;
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::{s, sf};
use crate::features::panel_area::pan_hover;
use crate::features::panel_area::ids::{PAN_ID_START_NL, PAN_ID_START_PHONE};
use super::draw::st_text_wrap;
use super::results::st_wide_to_string;
use super::state::{START, ST_NL_ICON_TRIED};

/// The phone (NectarLink).
pub(super) struct PhoneState {
    /// NectarLink: 0 not installed, 1 installed but not running, 2 running.
    pub(super) state: Cell<i32>,
    pub(super) exe: RefCell<String>,
    pub(super) icon: RefCell<Icon>,
}

impl PhoneState {
    pub(super) const fn new() -> Self {
        Self {
            state: Cell::new(0),
            exe: RefCell::new(String::new()),
            icon: RefCell::new(Icon::new()),
        }
    }
}

/// Looks for NectarLink when Start opens: START.phone.state 0 = not installed, 1 = installed, 2 = running.
pub(super) fn start_nl_check() {
    START.phone.state.set(0);
    let Some(path) = crate::nl_json::nectarlink_exe() else {
        START.phone.exe.borrow_mut().clear();
        let _ = crate::nl_json::probe_installed();
        return;
    };
    let exe = path.to_string_lossy().into_owned();
    *START.phone.exe.borrow_mut() = exe;
    let _ = crate::nl_json::probe_installed();
    START.phone.state.set(1);
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return;
    };
    let mut pe: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut ok = unsafe { Process32FirstW(snap, &mut pe) }.is_ok();
    while ok {
        if st_wide_to_string(&pe.szExeFile).to_lowercase() == "nectarlink-desktop.exe" {
            START.phone.state.set(2);
            break;
        }
        ok = unsafe { Process32NextW(snap, &mut pe) }.is_ok();
    }
    let _ = unsafe { CloseHandle(snap) };
}

/// Loads NectarLink's icon once when it is installed.
pub fn start_nl_icon_load() {
    if ST_NL_ICON_TRIED.get() || START.phone.state.get() == 0 {
        return;
    }
    ST_NL_ICON_TRIED.set(true);
    let exe = START.phone.exe.borrow().clone();
    START.phone.icon.borrow_mut().src = icon_from_parsing_name(&exe, s(28.0));
}

pub(super) fn start_hub_phone_body(l: f32, t: f32, r: f32, b: f32, inn: f32) {
    let p = PALETTE.borrow();
    let nd = crate::features::nectarlink::phone();
    let nl = START.phone.state.get();
    let has_phone = nd.has_android;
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
