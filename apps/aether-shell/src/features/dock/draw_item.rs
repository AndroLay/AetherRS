//! Drawing one item of the taskbar.

use aether_shell_rt::bar::{ITEMS, IT_NOTE, Item, items_ensure};
use aether_shell_rt::battery::draw_battery;
use aether_shell_rt::drawing::{BR2, DW, TF_GLYPH_SM, TF_S, TF_SUB, TF_T2, TF_TITLE, mix_c, text, text_number, v2};
use aether_shell_rt::icons::icon_size;
use aether_shell_rt::media::{draw_art, media_has_art, media_source_name};
use aether_shell_rt::paths::copy_wide;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::NOTE_ICON;
use aether_shell_rt::volume::vol_glyph;
use crate::features::dock::state::{BOUNCE_KEY, BOUNCE_START, NOTE_T1, NOTE_T2, SETTLE_APP, SETTLE_K};

/// The widget being pressed or dragged; -1 = none.
use crate::bar_fields::{mark, Look};
use aether_shell_rt::prefs::{look, look_on};
use crate::bar_plan::Part;
use aether_shell_rt::win::sf;
use aether_shell_rt::media::MEDIA;
use aether_shell_rt::prefs::{MODE, SMALL};
use aether_shell_rt::bar::NITEMS;
use aether_shell_rt::drawing::measure_text;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::clock::{DATE, DATE_SHORT, TIME, TIME_TZ, TZ};
use aether_shell_rt::bar::{IT_APP, IT_BAT, IT_BELL, IT_CHEV, IT_CLOCK, IT_MEDIA_MAIN, IT_MEDIA_NEXT, IT_MEDIA_PLAY, IT_MEDIA_PREV, IT_NET, IT_SEARCH, IT_START, IT_TASKVIEW, IT_TCLOCK, IT_USB, IT_VOL, P_TOP};
use aether_shell_rt::drawing::{TF_B, TF_HUGE, TF_SS, TF_TRAY, TF_TZ, TF_XS};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use crate::features::dock::state::{DRAG_ITEM, DRAG_ON};
use aether_shell_rt::drawing::{fill_rr, glyph, rf, rgba, set_color};
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::battery::BAT;
use aether_shell_rt::drawing::{BR, RT, TF_GLYPH, TF_GLYPH_MD};
use aether_shell_rt::theme::LIGHT;
use aether_shell_rt::volume::{MUTE, VOL};

/// two texts of different sizes on one baseline ("21.41" large + "WIB" small).
#[allow(clippy::too_many_arguments)]
fn text_pair(
    a: &str,
    fa: Option<&IDWriteTextFormat>,
    b: &str,
    fb: Option<&IDWriteTextFormat>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    ca: D2D1_COLOR_F,
    cb: D2D1_COLOR_F,
) {
    let (Some(fa), Some(fb)) = (fa, fb) else { return };
    let Some(dw) = DW.borrow().as_ref().cloned() else { return };
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    let s = to_wide(&copy_wide(&format!("{} {}", a, b), 96));
    let n = s.len() as u32;
    let la = (to_wide(a).len() as u32).min(n);
    let Ok(l) = (unsafe { dw.CreateTextLayout(&s, fa, w, h) }) else { return };
    let rb = DWRITE_TEXT_RANGE { startPosition: la, length: n - la };
    unsafe {
        let _ = l.SetFontSize(fb.GetFontSize(), rb);
        let _ = l.SetFontWeight(fb.GetFontWeight(), rb);
        if let Some(b2) = BR2.borrow().as_ref() {
            b2.SetColor(&cb);
            let _ = l.SetDrawingEffect(b2, rb);
        }
    }
    set_color(ca, 1.0);
    aether_shell_rt::drawing::note_text(&format!("{a} {b}"), x, y, x + w, y + h);
    if let Some(br) = BR.borrow().as_ref() {
        unsafe { rt.DrawTextLayout(v2(x, y), &l, br, D2D1_DRAW_TEXT_OPTIONS_NONE) };
    }
}

/// One item in a window that is `w` wide and `h` high. In a taskbar that stands, the item gets its own small area and
/// draws there as if it began at 0.
pub(crate) fn draw_item_in(idx: i32, w: f32, h: f32) {
    let Some(it) = ITEMS.borrow().get(idx as usize).copied() else { return };
    if crate::features::bar_place::side_of(it.pill) == 0 {
        return draw_item(idx, h);
    }
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    let mut old = Matrix3x2::default();
    // SAFETY: the render target of this drawing; the transform is put back.
    unsafe {
        rt.GetTransform(&mut old);
        rt.SetTransform(&Matrix3x2 { M32: old.M32 + it.dx.round(), ..old });
    }
    draw_item_at(idx, 0.0, w, it.w);
    unsafe { rt.SetTransform(&old) };
}

/// draws one item of the taskbar (program, Start, clock, media, tray icon).
pub fn draw_item(idx: i32, h: f32) {
    let Some((x, w)) = ITEMS.borrow().get(idx as usize).map(|i| (i.dx, i.w)) else { return };
    draw_item_at(idx, x, w, h);
}

/// Everything drawn while this lives is larger. Its side at the edge of the screen stays where it is.
struct Larger(pub(crate) ID2D1DCRenderTarget, Matrix3x2);

impl Larger {
    pub(crate) fn begin(k: f32, cx: f32, cy: f32, edge: i32) -> Option<Self> {
        let rt = RT.borrow().as_ref().cloned()?;
        let half = icon_size() as f32 * 0.5;
        let (px, py) = match edge {
            1 => (cx, cy - half),
            2 => (cx - half, cy),
            3 => (cx + half, cy),
            _ => (cx, cy + half),
        };
        let mut old = Matrix3x2::default();
        // SAFETY: the target of this drawing; `drop` puts the old transform back.
        unsafe {
            rt.GetTransform(&mut old);
            let own = Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: px * (1.0 - k), M32: py * (1.0 - k) };
            rt.SetTransform(&(own * old));
        }
        Some(Self(rt, old))
    }
}

impl Drop for Larger {
    fn drop(&mut self) {
        // SAFETY: the same target, still drawing.
        unsafe { self.0.SetTransform(&self.1) };
    }
}

/// One part by itself, for its picture in edit mode. It borrows a place behind the items that are in use.
pub fn draw_part_alone(p: Part, x: f32, w: f32, h: f32) {
    let Some((ty, _)) = super::parts::bar_part(p, false) else { return };
    items_ensure();
    let at = NITEMS.get().max(0);
    if at >= aether_shell_rt::bar::MAXITEMS {
        return;
    }
    // Shown as it is on the taskbar that lies at the bottom, wherever the real one is.
    let own = Item { ty, app: -1, group: -1, pill: aether_shell_rt::bar::P_SECOND, x, w, hov: 0.0, dx: x, act: 0.0 };
    let old = std::mem::replace(&mut ITEMS.borrow_mut()[at as usize], own);
    let edge = aether_shell_rt::prefs::BAR2.replace(0);
    draw_item_at_ex(at, x, w, 0.0, h, None);
    aether_shell_rt::prefs::BAR2.set(edge);
    ITEMS.borrow_mut()[at as usize] = old;
}

fn draw_item_at(idx: i32, x: f32, w: f32, h: f32) {
    draw_item_at_ex(idx, x, w, 0.0, h, None);
}

/// `mac_boost` = how much the item has grown in the magnified dock; its place already has the right length then.
pub(crate) fn draw_item_at_ex(idx: i32, x: f32, w: f32, top_y: f32, bot_y: f32, mac_boost: Option<f32>) {
    let it = {
        let v = ITEMS.borrow();
        let Some(it) = v.get(idx as usize).copied() else { return };
        it
    };
    let h = bot_y - top_y;
    let pal = *PALETTE.borrow();
    let stands = crate::features::bar_place::side_of(it.pill) != 0;
    // Between whole pixels while it grows, or it would tremble.
    let grown = mac_boost.is_some_and(|b| b > 0.001);
    let mid = |v: f32| if grown { v } else { v.round() };
    let (cx, cy) = (mid(x + w / 2.0), mid(top_y + h / 2.0));
    let ic = if it.ty == IT_APP && super::parts::app_label(it.app).is_none() {
        (icon_size() as f32).min(it.w - sf(4.0)) // closer together when there are many
    } else {
        icon_size() as f32
    };
    let top = it.pill >= P_TOP;
    let pressed = super::pills::PRESSED.get() == idx;
    // In the slim bar of "Top bar and dock" things look like in the classic bar.
    let slim = MODE.get() == aether_shell_rt::bar::MODE_SPLIT && it.pill == 2;
    let dock = crate::features::bar_place::dock_look() && !top && !slim && it.pill != aether_shell_rt::bar::P_SECOND;
    let ins = if top { sf(3.0) } else { sf(1.0) };
    let vins = if dock { ((h - sf(42.0) * crate::features::bar_place::bar_scale()) / 2.0).round().max(sf(3.0)) } else { sf(4.0) };
    let bg = if stands {
        let v = if dock { ((w - sf(42.0) * crate::features::bar_place::bar_scale()) / 2.0).round().max(sf(3.0)) } else { sf(4.0) };
        rf(x + v, top_y + ins, x + w - v, bot_y - ins)
    } else {
        rf(x + ins, top_y + vins, x + w - ins, bot_y - vins)
    };
    let rad = if dock { sf(12.0) } else { sf(5.0) };
    if it.ty == IT_APP && APPS.borrow().get(it.app as usize).is_some_and(|a| a.flash) {
        fill_rr(bg.left, bg.top, bg.right, bg.bottom, rad, pal.flash, 1.0);
    }
    let hover_bg = !top && (it.ty != IT_APP || (dock && mac_boost.is_none())) && !matches!(it.ty, aether_shell_rt::bar::IT_GAP | aether_shell_rt::bar::IT_LINE);
    if it.hov > 0.01 && hover_bg && !grown {
        fill_rr(bg.left, bg.top, bg.right, bg.bottom, rad, if pressed { pal.press } else { pal.hover }, it.hov);
    }
    let small = SMALL.get();
    let _grown = if grown && it.ty != IT_APP { Larger::begin(1.0 + mac_boost.unwrap_or(0.0), cx, cy, crate::features::bar_place::edge_of(it.pill)) } else { None };
    match it.ty {
        IT_APP => {
            let Some((launch, nw)) = APPS.borrow().get(it.app as usize).map(|a| (a.launch.clone(), a.wins.len())) else {
                return;
            };
            let mut mag = mac_boost.unwrap_or_else(|| super::magnify::app_magnify_for(idx, it.pill));
            if DRAG_ON.get() && idx == DRAG_ITEM.get() {
                mag = mag.max(0.18);
            } else if SETTLE_K.get() > 0.0 && it.app == SETTLE_APP.get() {
                mag = mag.max(0.18 * SETTLE_K.get());
            }
            let whole = ic * (1.0 + mag);
            let mut s = if mac_boost.is_some() { whole } else { whole.min((h.min(w) - sf(4.0)).max(ic)) };
            if pressed && !DRAG_ON.get() {
                s -= sf(2.0);
            }
            // The side of the icon at the edge of the screen stays where it is; it grows toward the desktop.
            let grown = if mac_boost.is_some() {
                let peak = aether_shell_rt::icons::zoom_peak().max(0.1);
                (s - ic).max(0.0) * 0.5 + sf(aether_shell_rt::prefs::BAR_ZOOM_LIFT.get().clamp(0, 24) as f32) * (mag / peak).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let edge = crate::features::bar_place::edge_of(it.pill);
            let mut lift = match edge {
                1 => -grown,
                0 => grown,
                _ => 0.0,
            };
            // With a name the icon sits at the left and the marks below it follow.
            let label = super::parts::app_label(it.app);
            let cx = if label.is_some() {
                (x + crate::features::bar_place::slot_w() / 2.0).round()
            } else {
                match edge {
                    2 => cx + grown,
                    3 => cx - grown,
                    _ => cx,
                }
            };
            let bouncing = {
                let bk = BOUNCE_KEY.borrow();
                !bk.is_empty() && *bk == launch && nw == 0
            };
            if bouncing {
                let t = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }.saturating_sub(BOUNCE_START.get());
                if t < 1500 {
                    lift += sf(8.0) * ((t as f32) * std::f32::consts::PI / 300.0).sin().abs() * (1.0 - t as f32 / 1500.0);
                }
            }
            if let Some(a) = APPS.borrow_mut().get_mut(it.app as usize) {
                if mag > 0.001 {
                    crate::features::look::icon_tile::draw_icon_between(&mut a.icon, cx, cy - sf(1.0) - lift, s);
                } else {
                    crate::features::look::icon_tile::draw_icon_tile(&mut a.icon, cx, cy - sf(1.0) - lift, s.round() as i32);
                }
            }
            if let Some(n) = label {
                let _own = crate::lang::raw();
                let lx = x + crate::features::bar_place::slot_w() - sf(2.0);
                text(&n, TF_TRAY.borrow().as_ref(), lx, top_y, x + w - sf(6.0), bot_y, mix_c(pal.sub, pal.text, 0.35 + 0.65 * it.act), 1.0);
            }
            let wins = APPS.borrow().get(it.app as usize).map(|a| a.wins.clone()).unwrap_or_default();
            let by = bot_y - sf(if dock { 5.0 } else { 4.0 });
            let bar = nw > 0 && crate::features::windows_compat::taskbar_api::draw_button_extras(&wins, cx, cy - sf(1.0) - lift, s, by);
            if nw > 0 && !bar {
                // On the side of the desktop an icon that grows covers its mark, so the mark goes meanwhile.
                let other = look(Look::MarkSide) == 1;
                let seen = if other && edge != 1 { (1.0 - grown / sf(4.0)).clamp(0.0, 1.0) } else { 1.0 };
                if stands {
                    // At the edge of the screen, along the taskbar
                    let e = sf(if dock { 5.0 } else { 3.0 });
                    let left = (edge == 2) != other;
                    let at = if left { x + e } else { x + w - e };
                    draw_mark(cy, w, it.act, nw, |a, b, d, r, c, o| {
                        let (l, r_) = if left { (at, at + d) } else { (at - d, at) };
                        fill_rr(l, a, r_, b, r, c, o * seen);
                    });
                    return;
                }
                let up = top_y + bot_y - by;
                draw_mark(cx, w, it.act, nw, |a, b, d, r, c, o| {
                    let (t, u) = if other { (up, up + d) } else { (by - d, by) };
                    fill_rr(a, t, b, u, r, c, o * seen);
                });
            }
        }
        IT_NOTE => {
            let ix = x + sf(10.0);
            let tx = ix + ic + sf(10.0);
            crate::features::look::icon_tile::draw_icon_tile(&mut NOTE_ICON.borrow_mut(), ix + ic / 2.0, cy, ic.round() as i32);
            text(NOTE_T1, TF_TITLE.borrow().as_ref(), tx, cy - sf(17.0), x + w - sf(2.0), cy + sf(1.0), pal.text, 1.0);
            text(NOTE_T2, TF_SUB.borrow().as_ref(), tx, cy - sf(1.0), x + w - sf(2.0), cy + sf(15.0), pal.sub, 1.0);
        }
        IT_SEARCH if !stands && super::parts::search_field() => {
            let (l, r, half) = (x + sf(4.0), x + w - sf(4.0), sf(17.0).min(h * 0.5 - sf(4.0)));
            fill_rr(l, cy - half, r, cy + half, half, pal.text, if it.hov > 0.01 { 0.13 } else { 0.08 });
            glyph(0xE721, TF_GLYPH.borrow().as_ref(), l + sf(17.0), cy, sf(14.0), pal.glyph, 1.0);
            // A long field has room to say what it finds.
            let hint = if r - l >= sf(204.0) { "Search apps, files and settings" } else { "Search" };
            text(hint, TF_S.borrow().as_ref(), l + sf(33.0), cy - half, r - sf(8.0), cy + half, pal.sub, 1.0);
        }
        IT_SEARCH => glyph(0xE721, TF_GLYPH.borrow().as_ref(), cx, cy, sf(16.0), pal.glyph, 1.0),
        // These two grow with the app icons.
        IT_START => super::icons::draw_start_logo(cx, cy, if small || slim { sf(17.0) } else { sf(22.0) } * crate::features::bar_place::bar_scale()),
        IT_TASKVIEW => super::icons::draw_task_view(cx, cy, if small { sf(16.0) } else { sf(19.0) } * crate::features::bar_place::bar_scale()),
        IT_NET => super::icons::draw_net(cx, cy),
        IT_VOL if look_on(Look::VolPercent) => {
            let pct = format!("{}%", if MUTE.get() { 0 } else { VOL.get().max(0) });
            if stands {
                glyph(vol_glyph(), TF_GLYPH.borrow().as_ref(), cx, cy - sf(7.0), sf(16.0), pal.glyph, 1.0);
                under(&pct, x, w, cy, pal.text);
            } else {
                glyph(vol_glyph(), TF_GLYPH.borrow().as_ref(), (x + crate::features::bar_place::tray_w() / 2.0).round(), cy, sf(16.0), pal.glyph, 1.0);
                text_number(&pct, TF_TRAY.borrow().as_ref(), x + crate::features::bar_place::tray_w() - sf(4.0), top_y, x + w, bot_y, pal.text);
            }
        }
        IT_VOL => glyph(vol_glyph(), TF_GLYPH.borrow().as_ref(), cx, cy, sf(16.0), pal.glyph, 1.0),
        IT_BAT if stands => {
            let bg_c = if LIGHT.get() { rgba(251, 250, 254, 1.0) } else { rgba(18, 22, 50, 1.0) };
            let pct_v = if BAT.get() < 0 { 100 } else { BAT.get() };
            match look(Look::Battery) {
                1 => super::icons::draw_battery_number_inside(cx, cy, sf(26.0), pal.glyph, pct_v),
                2 => draw_battery(cx, cy, sf(19.0), pal.glyph, bg_c),
                3 => middle(&format!("{pct_v}%"), TF_XS.borrow().as_ref(), x, w, cy - sf(8.0), cy + sf(8.0), pal.text),
                _ => {
                    draw_battery(cx, cy - sf(7.0), sf(19.0), pal.glyph, bg_c);
                    under(&format!("{pct_v}%"), x, w, cy, pal.text);
                }
            }
        }
        IT_BAT => {
            let bg_c = if LIGHT.get() { rgba(251, 250, 254, 1.0) } else { rgba(18, 22, 50, 1.0) };
            let pct_v = if BAT.get() < 0 { 100 } else { BAT.get() };
            match look(Look::Battery) {
                1 => super::icons::draw_battery_number_inside(cx, cy, sf(26.0), pal.glyph, pct_v),
                2 => draw_battery(cx, cy, sf(19.0), pal.glyph, bg_c),
                3 => middle(&format!("{pct_v}%"), TF_TRAY.borrow().as_ref(), x, w, top_y, bot_y, pal.text),
                _ => {
                    draw_battery((x + crate::features::bar_place::tray_w() / 2.0).round(), cy, sf(19.0), pal.glyph, bg_c);
                    let pct = format!("{pct_v}%");
                    text_number(&pct, TF_TRAY.borrow().as_ref(), x + crate::features::bar_place::tray_w() - sf(4.0), top_y, x + w, bot_y, pal.text);
                }
            }
        }
        IT_TCLOCK if stands => {
            // "21.41" / "5 Nov": without the time zone and the day of the week there is room for both.
            let date = DATE_SHORT.borrow().clone();
            if !look_on(Look::ClockDay) {
                return middle(&TIME.borrow(), TF_SS.borrow().as_ref(), x, w, cy - sf(9.0), cy + sf(9.0), pal.text);
            }
            middle(&TIME.borrow(), TF_SS.borrow().as_ref(), x, w, cy - sf(17.0), cy + sf(1.0), pal.text);
            let day = date.split_once(", ").map_or(date.as_str(), |d| d.1);
            under(day, x, w, cy, pal.sub);
        }
        IT_TCLOCK => {
            if slim {
                let _own = crate::lang::raw();
                let t = super::parts::slim_clock();
                text_number(&t, TF_SS.borrow().as_ref(), x + sf(10.0), cy - sf(10.0), x + w, cy + sf(10.0), pal.text);
                return;
            }
            if !look_on(Look::ClockDay) {
                return text_number(&TIME_TZ.borrow(), TF_SS.borrow().as_ref(), x + sf(10.0), top_y, x + w, bot_y, pal.text);
            }
            // clock on two lines: "21.41 WIB" / "Thu, 5 Nov"
            text_number(&TIME_TZ.borrow(), TF_SS.borrow().as_ref(), x + sf(10.0), cy - sf(17.0), x + w, cy + sf(1.0), pal.text);
            text(&DATE_SHORT.borrow(), TF_XS.borrow().as_ref(), x + sf(10.0), cy, x + w, cy + sf(17.0), pal.sub, 1.0);
        }
        IT_BELL => glyph(0xEA8F, TF_GLYPH.borrow().as_ref(), cx, cy, sf(16.0), pal.glyph, 1.0),
        aether_shell_rt::bar::IT_LINE if stands => fill_rr((x + w * 0.26).round(), cy, (x + w * 0.74).round(), cy + 1.0, 0.0, pal.sep, 1.0),
        aether_shell_rt::bar::IT_LINE => fill_rr(cx, top_y + (h * 0.26).round(), cx + 1.0, top_y + (h * 0.74).round(), 0.0, pal.sep, 1.0),
        aether_shell_rt::bar::IT_STAT | aether_shell_rt::bar::IT_WEATHER | aether_shell_rt::bar::IT_SPEED..=aether_shell_rt::bar::IT_TITLE | aether_shell_rt::bar::IT_DESKS => {
            if stands {
                crate::shell::widgets::bar_widget_draw_standing(it.ty, x, w, h)
            } else if top_y.abs() > 0.5 {
                if let Some(rt) = RT.borrow().as_ref().cloned() {
                    let mut old = Matrix3x2::default();
                    unsafe {
                        rt.GetTransform(&mut old);
                        rt.SetTransform(&Matrix3x2 { M32: old.M32 + top_y, ..old });
                    }
                    crate::shell::widgets::bar_widget_draw(it.ty, x, w, h);
                    unsafe { rt.SetTransform(&old) };
                }
            } else {
                crate::shell::widgets::bar_widget_draw(it.ty, x, w, h)
            }
        }
        aether_shell_rt::bar::IT_KBD => {
            let t = crate::features::kbd::sign();
            let tw = measure_text(&t, TF_XS.borrow().as_ref());
            text(crate::lang::keep(&t), TF_XS.borrow().as_ref(), cx - tw * 0.5, cy - sf(9.0), cx + tw * 0.5 + sf(2.0), cy + sf(9.0), pal.text, 1.0);
        }
        IT_USB => glyph(0xE88E, TF_GLYPH.borrow().as_ref(), cx, cy, sf(16.0), pal.glyph, 1.0),
        aether_shell_rt::bar::IT_PRINTER => {
            let (jobs, prob) = crate::features::printers::state();
            let col = if prob { rgba(240, 140, 48, 1.0) } else { pal.glyph };
            glyph(0xE749, TF_GLYPH.borrow().as_ref(), cx, cy, sf(16.0), col, 1.0);
            if jobs > 0 || prob {
                let bx = cx + sf(4.0);
                let by = cy + sf(2.0);
                let badge = if prob { rgba(224, 68, 56, 1.0) } else { pal.accent };
                fill_rr(bx, by, bx + sf(13.0), by + sf(12.0), sf(6.0), badge, 1.0);
                let lbl = if prob && jobs == 0 {
                    "!".to_string()
                } else if jobs > 9 {
                    "9+".to_string()
                } else {
                    jobs.to_string()
                };
                text(&lbl, TF_XS.borrow().as_ref(), bx, by - sf(1.0), bx + sf(13.0), by + sf(12.0), rgba(255, 255, 255, 1.0), 1.0);
            }
        }
        IT_CHEV => glyph(
            if crate::features::tray::flyout_open() { 0xE70D } else { 0xE70E },
            TF_GLYPH_SM.borrow().as_ref(),
            cx,
            cy,
            sf(12.0),
            pal.glyph,
            1.0,
        ),
        IT_CLOCK => {
            // clock pill: "21.41" large + "WIB", the full date below
            let (time, tz) = (TIME.borrow().clone(), TZ.borrow().clone());
            text_pair(
                &time,
                TF_HUGE.borrow().as_ref(),
                &tz,
                TF_TZ.borrow().as_ref(),
                x + sf(22.0),
                sf(10.0),
                w - sf(30.0),
                sf(50.0),
                pal.text,
                pal.sub,
            );
            text(&DATE.borrow(), TF_B.borrow().as_ref(), x + sf(22.0), sf(56.0), x + w - sf(12.0), sf(76.0), pal.sub, 1.0);
        }
        IT_MEDIA_MAIN => {
            let art = sf(56.0);
            let ax = x + sf(14.0);
            let tx = if media_has_art() {
                draw_art(ax, cy - art / 2.0, art);
                ax + art + sf(14.0)
            } else {
                ax
            };
            let src = media_source_name(64);
            let (artist, title) = {
                let m = MEDIA.borrow();
                (from_wide(&m.artist), from_wide(&m.title))
            };
            let sub = if !artist.is_empty() && !src.is_empty() {
                copy_wide(&format!("{} \u{00B7} {}", artist, src), 300)
            } else {
                copy_wide(if !artist.is_empty() { &artist } else { &src }, 300)
            };
            text(crate::lang::keep(&title), TF_T2.borrow().as_ref(), tx, cy - sf(21.0), x + w - sf(4.0), cy, pal.text, 1.0);
            let sub_s: &str = if sub.is_empty() { " " } else { &sub };
            text(sub_s, TF_S.borrow().as_ref(), tx, cy + sf(1.0), x + w - sf(4.0), cy + sf(20.0), pal.sub, 1.0);
        }
        IT_MEDIA_PREV | IT_MEDIA_NEXT => {
            let r = sf(16.0);
            if it.hov > 0.01 {
                fill_rr(cx - r, cy - r, cx + r, cy + r, r, if pressed { pal.press } else { pal.hover }, it.hov);
            }
            let g = if it.ty == IT_MEDIA_PREV { 0xE892 } else { 0xE893 };
            glyph(g, TF_GLYPH_MD.borrow().as_ref(), cx, cy, sf(14.0), pal.glyph, 1.0);
        }
        IT_MEDIA_PLAY => {
            let r = sf(19.0);
            fill_rr(cx - r, cy - r, cx + r, cy + r, r, mix_c(pal.accent, rgba(255, 255, 255, 1.0), it.hov * 0.12), 1.0);
            let g = if MEDIA.borrow().status == 4 { 0xE769 } else { 0xE768 };
            glyph(g, TF_GLYPH_MD.borrow().as_ref(), cx, cy, sf(14.0), rgba(255, 255, 255, 1.0), 1.0);
        }
        _ => {}
    }
}

/// The mark of a running program around `mid`: `act` = how far it is in front, `nw` = its windows. `put` paints from
/// one place to another along the taskbar: (from, to, thickness, roundness, color, opacity).
fn draw_mark(mid: f32, w: f32, act: f32, nw: usize, put: impl Fn(f32, f32, f32, f32, D2D1_COLOR_F, f32)) {
    let pal = *PALETTE.borrow();
    let c = mix_c(pal.dot, pal.accent, act);
    let line = |len: f32, d: f32| put(mid - len / 2.0, mid + len / 2.0, d, d / 2.0, c, 1.0);
    match look(Look::Mark) {
        mark::NONE => {}
        mark::DOT => line(sf(4.5), sf(4.5)),
        mark::LINE => line(sf(10.0) + sf(8.0) * act, sf(3.0)),
        mark::WIDE => line((w - sf(12.0)).max(sf(10.0)), sf(2.5)),
        mark::PER_WINDOW => {
            let (n, d, step) = (nw.min(4), sf(4.0), sf(6.5));
            let from = mid - (n as f32 - 1.0) * step / 2.0;
            for i in 0..n {
                let at = from + i as f32 * step;
                put(at - d / 2.0, at + d / 2.0, d, d / 2.0, c, 1.0);
            }
        }
        mark::LIGHT => {
            // A few soft layers look like light and cost no brush.
            for (len, d, o) in [(26.0f32, 7.0f32, 0.12f32), (18.0, 5.0, 0.22), (10.0, 3.0, 0.85)] {
                let half = sf(len) * (0.75 + 0.25 * act) / 2.0;
                put(mid - half, mid + half, sf(d), sf(d) / 2.0, c, o * (0.6 + 0.4 * act));
            }
        }
        // a dot that widens into an accent line when its window has the focus
        _ => line(sf(5.0) + sf(9.0) * act, sf(5.0) - sf(1.5) * act),
    }
}

/// A line of text in the middle of a standing taskbar.
pub(crate) fn middle(t: &str, f: Option<&IDWriteTextFormat>, x: f32, w: f32, top: f32, bottom: f32, c: D2D1_COLOR_F) {
    let tw = measure_text(t, f);
    let l = (x + (w - tw) / 2.0).max(x);
    text(t, f, l, top, x + w, bottom, c, 1.0);
}

/// The small line below a picture there. `cy` = the middle of the item.
pub fn under(t: &str, x: f32, w: f32, cy: f32, c: D2D1_COLOR_F) {
    middle(t, TF_XS.borrow().as_ref(), x, w, cy + sf(2.0), cy + sf(17.0), c);
}
