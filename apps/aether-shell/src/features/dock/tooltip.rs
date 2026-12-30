//! The names that appear above the icons.

use windows::Win32::Globalization::{DATE_LONGDATE, GetDateFormatEx};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Controls::{
    TTM_GETBUBBLESIZE, TTM_TRACKACTIVATE, TTM_TRACKPOSITION, TTM_UPDATETIPTEXTW, TTTOOLINFOW,
};
use aether_shell_rt::bar::{
    HOT, ITEMS, IT_APP, IT_BAT, IT_BELL, IT_CHEV, IT_CLOCK, IT_MEDIA_MAIN, IT_MEDIA_NEXT, IT_MEDIA_PLAY, IT_MEDIA_PREV,
    IT_NET, IT_NOTE, IT_SEARCH, IT_START, IT_TASKVIEW, IT_TCLOCK, IT_USB, IT_VOL, Item, NITEMS, PILLS, P_CLOCK,
};
use aether_shell_rt::battery::{BAT, CHARGING};
use aether_shell_rt::ids::T_TIP;
use aether_shell_rt::media::MEDIA;
use aether_shell_rt::network::{ETH_DESC, ETH_NAME, NET, NET_BOTH, NET_ETH, NET_WIFI, SSID};
use aether_shell_rt::prefs::ini_int;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::theme::LIGHT;
use aether_shell_rt::volume::{MUTE, VOL};
use aether_shell_rt::win::{MSG, TIP, kill_timer, s, set_timer};
use crate::shell::points::make_lparam;
use crate::wide::to_wide_z;

/// The item whose tooltip is shown.
static TIP_ITEM: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

/// A wide string up to its first NUL.
fn nul_str(w: &[u16]) -> String {
    let n = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..n])
}

/// The window's title.
fn window_text(h: HWND) -> String {
    let mut buf = [0u16; 400];
    let n = unsafe { GetWindowTextW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

pub fn tip_hide() {
    kill_timer(T_TIP);
    crate::features::taskbar_preview::icon_left();
    let tip = TIP.get();
    if tip.0.is_null() {
        return;
    }
    let ti = TTTOOLINFOW {
        cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
        hwnd: MSG.get(),
        uId: 1,
        ..TTTOOLINFOW::default()
    };
    unsafe {
        SendMessageW(
            tip,
            TTM_TRACKACTIVATE,
            Some(WPARAM(0)),
            Some(LPARAM(&ti as *const TTTOOLINFOW as isize)),
        );
    }
}

/// `item < 0` only hides the tooltip.
pub fn tip_hover(item: i32) {
    tip_hide();
    TIP_ITEM.set(item);
    if item >= 0 {
        set_timer(T_TIP, 450);
    }
}

/// Refresh the pop-up text of a taskbar item of type `ty` while it is on screen (volume scrolled, battery changed).
/// `open` also shows it when the pointer rests on that item and the pop-up isn't up yet.
pub fn tip_refresh(ty: i32, open: bool) {
    let tip = TIP.get();
    let idx = TIP_ITEM.get();
    if tip.0.is_null() || idx < 0 || idx != HOT.get() {
        return;
    }
    if ITEMS.borrow().get(idx as usize).is_none_or(|it| it.ty != ty) {
        return;
    }
    if open || unsafe { IsWindowVisible(tip) }.as_bool() {
        tip_show();
    }
}

/// The pop-up follows the light or dark theme (it used to be white in both).
fn tip_theme(tip: HWND) {
    static APPLIED: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
    let want = LIGHT.get() as i32;
    if APPLIED.get() == want {
        return;
    }
    APPLIED.set(want);
    let name = if LIGHT.get() { w!("Explorer") } else { w!("DarkMode_Explorer") };
    let _ = unsafe { windows::Win32::UI::Controls::SetWindowTheme(tip, name, PCWSTR::null()) };
}

/// The long date in the user's locale (`DATE_LONGDATE`).
fn long_date_text() -> String {
    unsafe {
        let st = GetLocalTime();
        let mut buf = [0u16; 256];
        // winnls.h defines LOCALE_NAME_USER_DEFAULT as NULL.
        let n = GetDateFormatEx(
            crate::lang::locale(),
            DATE_LONGDATE,
            Some(&st),
            PCWSTR::null(),
            Some(&mut buf),
            PCWSTR::null(),
        );
        String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize])
    }
}

/// The tooltip of one item; empty when there is none.
fn item_tooltip(it: &Item) -> String {
    if let Some(t) = crate::shell::widgets::bar_edit_tip(it) {
        return t;
    }
    match it.ty {
        IT_APP => {
            let apps = APPS.borrow();
            let Some(a) = apps.get(it.app as usize) else {
                return String::new();
            };
            let nw = a.wins.len();
            if nw == 1 {
                let t = window_text(a.wins[0]);
                if t.is_empty() { a.name.clone() } else { t }
            } else if nw > 1 {
                format!("{} - {} windows", a.name, nw)
            } else {
                a.name.clone()
            }
        }
        IT_NOTE => "Create a new note in Notepad".to_string(),
        IT_SEARCH => "Search".to_string(),
        IT_START => "Start".to_string(),
        IT_TASKVIEW => "Task view".to_string(),
        IT_NET => {
            let net = NET.get();
            let eth = ETH_NAME.borrow().clone();
            let eth_desc = ETH_DESC.borrow().clone();
            let ssid = SSID.borrow().clone();
            let or_default = |s: &str, def: &str| {
                if s.is_empty() { def.to_string() } else { s.to_string() }
            };
            if net == NET_BOTH {
                format!(
                    "Ethernet: connected ({}), in use\nWi-Fi: connected ({}), standby",
                    or_default(&eth, "LAN"),
                    or_default(&ssid, "Wi-Fi")
                )
            } else if net == NET_ETH {
                let desc = if eth_desc.is_empty() { or_default(&eth, "LAN cable") } else { eth_desc };
                format!("Ethernet: connected\n{}", desc)
            } else if net == NET_WIFI {
                format!("Wi-Fi: connected\n{}", or_default(&ssid, "Wi-Fi"))
            } else {
                "No internet connection".to_string()
            }
        }
        IT_VOL => {
            let vol = VOL.get();
            if vol < 0 {
                "No audio device".to_string()
            } else if MUTE.get() {
                "Speakers: muted".to_string()
            } else {
                format!("Speakers: {}%", vol)
            }
        }
        IT_BAT => {
            let bat = BAT.get().max(0);
            if CHARGING.get() {
                format!("Battery: {}% (charging)", bat)
            } else {
                format!("Battery: {}% remaining", bat)
            }
        }
        IT_CHEV => "Show hidden icons".to_string(),
        IT_BELL => "Notifications".to_string(),
        aether_shell_rt::bar::IT_STAT | aether_shell_rt::bar::IT_WEATHER | aether_shell_rt::bar::IT_SPEED..=aether_shell_rt::bar::IT_TITLE | aether_shell_rt::bar::IT_DESKS => crate::shell::widgets::bar_widget_tip(it.ty),
        IT_USB => "Safely remove USB drive".to_string(),
        aether_shell_rt::bar::IT_PRINTER => crate::features::printers::tooltip(),
        aether_shell_rt::bar::IT_KBD => crate::features::kbd::tip(),
        IT_TCLOCK | IT_CLOCK => long_date_text(),
        IT_MEDIA_MAIN => {
            let m = MEDIA.borrow();
            format!("{}\n{}", nul_str(&m.title), nul_str(&m.artist))
        }
        IT_MEDIA_PREV => "Previous".to_string(),
        IT_MEDIA_PLAY => {
            if MEDIA.borrow().status == 4 { "Pause".to_string() } else { "Play".to_string() }
        }
        IT_MEDIA_NEXT => "Next".to_string(),
        _ => String::new(),
    }
}

/// Shows the tooltip above an item (or below it for the clock pill).
pub fn tip_show() {
    kill_timer(T_TIP);
    let tip = TIP.get();
    let idx = TIP_ITEM.get();
    if tip.0.is_null() || idx < 0 || idx >= NITEMS.get() || idx != HOT.get() {
        return;
    }
    let it = match ITEMS.borrow().get(idx as usize) {
        Some(it) => *it,
        None => return,
    };
    if it.pill < 0 {
        return;
    }
    // Live DWM window preview cards on taskbar hover for running apps (`71-19` / `Desktop.md §3.1`).
    if it.ty == IT_APP && ini_int("shell", "tb_previews", 1) != 0 {
        // On its own line: showing the preview sends messages to the taskbar, which may need `PILLS`.
        let pill = PILLS.borrow().get(it.pill as usize).copied();
        if let Some(p) = pill {
            let ax = p.x + (it.x + it.w / 2.0) as i32;
            let below = it.pill >= P_CLOCK || p.y < crate::shell::monitors::target_monitor().monitor.top + s(180.0);
            let ay = if below { p.y + p.ht } else { p.y };
            if crate::features::taskbar_preview::show_for_app(it.app, ax, ay, below) {
                return;
            }
        }
    }
    let text = item_tooltip(&it);
    if text.is_empty() {
        return;
    }
    tip_theme(tip);
    let mut wtext = to_wide_z(&text);
    let mut ti = TTTOOLINFOW::default();
    ti.cbSize = std::mem::size_of::<TTTOOLINFOW>() as u32;
    ti.hwnd = MSG.get();
    ti.uId = 1;
    ti.lpszText = PWSTR(wtext.as_mut_ptr());
    let ti_lp = LPARAM(&ti as *const TTTOOLINFOW as isize);

    // the size of the tooltip, asked from its control
    let (tw, th) = unsafe {
        SendMessageW(tip, TTM_UPDATETIPTEXTW, Some(WPARAM(0)), Some(ti_lp));
        let sz = SendMessageW(tip, TTM_GETBUBBLESIZE, Some(WPARAM(0)), Some(ti_lp)).0 as usize;
        ((sz & 0xFFFF) as i32, ((sz >> 16) & 0xFFFF) as i32)
    };

    let Some(p) = PILLS.borrow().get(it.pill as usize).copied() else {
        return;
    };
    let mut x = p.x + (it.x + it.w / 2.0) as i32 - tw / 2;
    // Above the bar, or below it when it is at the top of the screen.
    let below = it.pill >= P_CLOCK || p.y - th - s(8.0) < crate::shell::monitors::target_monitor().monitor.top;
    let mut y = if below { p.y + p.ht + s(8.0) } else { p.y - th - s(8.0) };
    let side = crate::features::bar_place::side_of(it.pill);
    if side != 0 {
        let r = crate::features::bar_place::item_rect(&it, &p);
        x = if side == 1 { r.right + s(8.0) } else { r.left - s(8.0) - tw };
        y = (r.top + r.bottom - th) / 2;
    }
    if x < s(4.0) {
        x = s(4.0);
    }
    unsafe {
        SendMessageW(tip, TTM_TRACKPOSITION, Some(WPARAM(0)), Some(make_lparam(x, y)));
        SendMessageW(tip, TTM_TRACKACTIVATE, Some(WPARAM(1)), Some(ti_lp));
    }
}
