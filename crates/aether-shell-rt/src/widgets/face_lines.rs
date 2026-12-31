//! Only text and thin lines: how busy the PC is and with what, and what comes from the network.

use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use crate::widget_logic as wl;
use crate::battery::{BAT, CHARGING, HAS_BAT};
use crate::drawing::{TF_GLYPH_SM, fill_rr, glyph, rf};
use crate::prelude::*;
use crate::sys_metrics::{CPU, RAM, TEMP, memory_bytes};
use crate::win::sf;
use super::busy::App;
use super::feeds::{Feed, extra, feed_want};
use super::face_pc::speeds;
use super::kit::{Al, BOLD, Cx, GREEN, ORANGE, RED, REG, SEMI, TEAL, fade, hairline, hue, soft_curve};
use super::samples::net_received;
use super::state::WG;

/// Height of one line with its bar, and the space above the first and below the last (DIP).
const ROW: f32 = 36.0;
const EDGE: f32 = 8.0;

pub(super) fn has_battery() -> bool {
    HAS_BAT.get() && BAT.get() >= 0
}

/// Processor, memory, disk, and the battery where there is one.
pub(super) fn system_lines_height() -> f32 {
    EDGE * 2.0 + ROW * if has_battery() { 4.0 } else { 3.0 }
}

/// "6.3 / 8.0 GB": the unit only once when both have the same.
pub(super) fn part_of(part: u64, all: u64) -> String {
    let (a, b) = (wl::size_text(part), wl::size_text(all));
    match (a.split_once(' '), b.split_once(' ')) {
        (Some((n, u)), Some((_, v))) if u == v => format!("{n} / {b}"),
        _ => format!("{a} / {b}"),
    }
}

/// How long the battery lasts, when Windows knows it.
pub(super) fn battery_left() -> Option<String> {
    let mut ps = SYSTEM_POWER_STATUS::default();
    // SAFETY: fills the structure owned here.
    unsafe { GetSystemPowerStatus(&mut ps) }.ok()?;
    let min = (ps.BatteryLifeTime != u32::MAX).then_some(ps.BatteryLifeTime / 60)?;
    Some(if min >= 60 { format!("{}h {}m", min / 60, min % 60) } else { format!("{min} min") })
}

/// A bar from `x[0]` to `x[1]` at `y` (DIP), filled up to `part` (0..1): one thin line, or a row of blocks.
fn bar(c: &Cx, x: [f32; 2], y: f32, part: f32, blocks: bool, k: D2D1_COLOR_F) {
    const BLOCKS: usize = 28;
    let (l, r, t) = (sf(x[0]), sf(x[1]), sf(y).round());
    let (part, rest) = (part.clamp(0.0, 1.0), fade(c.pal.text, 0.20));
    if !blocks {
        let b = t + sf(3.0).round().max(2.0);
        fill_rr(l, t, r, b, (b - t) / 2.0, rest, 1.0);
        if part > 0.0 {
            fill_rr(l, t, l + ((r - l) * part).max(b - t), b, (b - t) / 2.0, k, 1.0);
        }
        return;
    }
    let (b, gap) = (t + sf(7.0).round(), sf(2.0).round().max(1.0));
    let step = (r - l + gap) / BLOCKS as f32;
    let full = (part * BLOCKS as f32).ceil() as usize;
    for i in 0..BLOCKS {
        let x = (l + step * i as f32).round();
        fill_rr(x, t, (l + step * (i + 1) as f32).round() - gap, b, sf(1.5), if i < full { k } else { rest }, 1.0);
    }
}

/// Calm as long as all is well: the colour of the text, or the accent somebody chose for this widget.
fn calm(c: &Cx) -> D2D1_COLOR_F {
    c.custom_acc.unwrap_or(c.pal.text)
}

pub(super) fn load_color(c: &Cx, part: f32) -> D2D1_COLOR_F {
    if part > 0.92 { hue(RED) } else if part > 0.80 { hue(ORANGE) } else { calm(c) }
}

/// Charge in percent and its colour.
pub(super) fn charge(c: &Cx) -> (i32, D2D1_COLOR_F) {
    let pct = BAT.get().clamp(0, 100);
    (pct, if CHARGING.get() { hue(GREEN) } else if pct <= 10 { hue(RED) } else if pct <= 20 { hue(ORANGE) } else { calm(c) })
}

/// Processor and memory in percent; below 0 while nothing is known.
pub(super) fn loads(c: &Cx) -> (f32, f32) {
    if c.preview { (34.0, 58.0) } else { (CPU.get(), RAM.get()) }
}

/// Width of the strip: a part each for the processor, the memory, and the battery where there is one.
pub(super) fn system_strip_width() -> f32 {
    28.0 + STRIP * if has_battery() { 3.0 } else { 2.0 }
}

/// One part of the strip with the space after it (DIP).
const STRIP: f32 = 116.0;

/// One thin row: processor, memory and battery beside each other.
pub(super) fn x_system_strip(c: &mut Cx) {
    let (cpu, ram) = loads(c);
    let mut x = 14.0 + 10.0;
    let mut part = |c: &mut Cx, name: &str, v: f32, k: D2D1_COLOR_F, act: &str| {
        let r = x + STRIP - 20.0;
        c.t(name, 11.5, SEMI, Al::L, [x, 7.0, r - 34.0, 24.0], c.pal.sub);
        let shown = if v < 0.0 { "…".to_string() } else { format!("{v:.0}%") };
        c.t(&shown, 12.5, SEMI, Al::R, [r - 40.0, 6.0, r, 24.0], c.pal.text);
        bar(c, [x, r], 28.0, v / 100.0, false, k);
        c.hit(rf(sf(x - 10.0), 0.0, sf(r + 10.0), c.h), act);
        x += STRIP;
    };
    let k = load_color(c, cpu / 100.0);
    part(c, "CPU", cpu, k, "app:taskmgr");
    let k = load_color(c, ram / 100.0);
    part(c, "Memory", ram, k, "app:taskmgr");
    if has_battery() {
        let (pct, k) = charge(c);
        part(c, "Battery", pct as f32, k, "open:ms-settings:powersleep");
    }
}

/// Processor, memory, disk and battery, each with its number and a bar.
pub(super) fn x_system_lines(c: &mut Cx, blocks: bool) {
    feed_want(Feed::Drives);
    let mut row = 0;
    let mut line = |c: &mut Cx, name: &str, shown: &str, part: f32, k: D2D1_COLOR_F, act: String| {
        let y = EDGE + ROW * row as f32;
        row += 1;
        c.t(name, 11.5, SEMI, Al::L, [14.0, y + 3.0, 120.0, y + 20.0], c.pal.sub);
        c.t(shown, 13.0, SEMI, Al::R, [90.0, y + 2.0, c.wd() - 14.0, y + 20.0], c.pal.text);
        bar(c, [14.0, c.wd() - 14.0], y + 23.0, part, blocks, k);
        c.hit(rf(0.0, sf(y), c.w, sf(y + ROW)), act);
    };
    let (cpu, ram) = loads(c);
    let mut shown = if cpu < 0.0 { "…".to_string() } else { format!("{cpu:.0}%") };
    if TEMP.get() >= 0.0 {
        shown += &format!(" \u{00B7} {:.0}°", TEMP.get());
    }
    let k = load_color(c, cpu / 100.0);
    line(c, "CPU", &shown, cpu / 100.0, k, "app:taskmgr".into());
    let shown = memory_bytes().map_or_else(|| format!("{ram:.0}%"), |(used, all)| part_of(used, all));
    let k = load_color(c, ram / 100.0);
    line(c, "Memory", &shown, ram / 100.0, k, "app:taskmgr".into());
    let own = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let disk = {
        let e = extra();
        e.drives.iter().find(|d| d.name.eq_ignore_ascii_case(&own)).map(|d| (d.free, d.total))
    };
    let (shown, part) = match disk {
        Some((free, all)) if all > 0 => (part_of(all - free.min(all), all), 1.0 - free as f32 / all as f32),
        _ => ("…".to_string(), 0.0),
    };
    let k = load_color(c, part);
    line(c, &format!("Disk {own}"), &shown, part, k, format!("wx:drive:{own}"));
    if has_battery() {
        let (pct, k) = charge(c);
        let mut shown = format!("{pct}%");
        if let Some(left) = (!CHARGING.get()).then(battery_left).flatten() {
            shown += &format!(" \u{00B7} {left}");
        }
        line(c, "Battery", &shown, pct as f32 / 100.0, k, "open:ms-settings:powersleep".into());
    }
}

/// The programs that use most, in columns.
pub(super) fn x_busy(c: &mut Cx) {
    let r = c.wd() - 14.0;
    let (cpu, memory) = (r - 84.0, r);
    c.t("Busiest Apps", 12.0, SEMI, Al::L, [14.0, 9.0, cpu - 40.0, 27.0], c.pal.text);
    c.t("CPU", 10.5, SEMI, Al::R, [cpu - 60.0, 10.0, cpu, 27.0], c.pal.sub);
    c.t("Memory", 10.5, SEMI, Al::R, [cpu + 4.0, 10.0, memory, 27.0], c.pal.sub);
    hairline(sf(14.0), sf(31.0), sf(r), fade(c.pal.text, 0.16));
    const MB: u64 = 1 << 20;
    let made;
    let kept;
    let rows = if c.preview {
        made = [("Browser", 12.4, 1840), ("Editor", 4.1, 910), ("Music", 1.3, 260), ("Mail", 0.4, 210), ("Notes", 0.0, 64)].map(|(n, v, m)| App::new(n, v, m * MB));
        &made[..]
    } else {
        kept = WG.busy.borrow();
        kept.rows()
    };
    for (i, a) in rows.iter().enumerate() {
        let y = 36.0 + 28.0 * i as f32;
        c.t(crate::lang::keep(&a.title()), 12.5, REG, Al::L, [14.0, y, cpu - 48.0, y + 24.0], c.pal.text);
        let shown = if a.cpu < 0.0 { "…".to_string() } else { format!("{:.1}%", a.cpu) };
        c.t(&shown, 12.5, SEMI, Al::R, [cpu - 60.0, y, cpu, y + 24.0], if a.cpu >= 0.5 { c.pal.text } else { c.pal.sub });
        c.t(&wl::size_text(a.memory), 12.0, REG, Al::R, [cpu + 4.0, y, memory, y + 24.0], c.pal.sub);
    }
    if rows.is_empty() {
        c.t("…", 12.5, REG, Al::L, [14.0, 36.0, r, 60.0], c.pal.sub);
    }
    c.bg = Some("app:taskmgr".into());
}

/// Both speeds on one scale: a filled curve for what comes in, a thin line for what goes out.
pub(super) fn x_network_curve(c: &mut Cx) {
    let (rx, tx) = speeds(c.preview);
    let now = |v: &[f32]| v.last().map_or("…".to_string(), |b| wl::speed_text(*b));
    let (r, wide) = (c.wd() - 14.0, c.wd() > 200.0);
    let (down, up) = (c.tint(TEAL), fade(c.pal.text, 0.60));
    glyph(0xE74B, TF_GLYPH_SM.borrow().as_ref(), sf(20.0), sf(25.0), sf(10.0), down, 1.0);
    c.t(&now(&rx), if wide { 23.0 } else { 17.0 }, BOLD, Al::L, [32.0, 9.0, r + 6.0, 41.0], c.pal.text);
    let (x, y) = if wide { (r - 96.0, 9.0) } else { (14.0, 39.0) };
    glyph(0xE74A, TF_GLYPH_SM.borrow().as_ref(), sf(x + 6.0), sf(y + 9.5), sf(8.0), up, 1.0);
    c.t(&now(&tx), 13.0, SEMI, Al::L, [x + 18.0, y, r + 8.0, y + 18.0], c.pal.text);
    if wide {
        let all = if c.preview { 1_288_490_189 } else { net_received() };
        c.t(&format!("{} this session", wl::size_text(all)), 10.5, REG, Al::L, [x, y + 18.0, r + 10.0, y + 34.0], c.pal.sub);
    }
    let most = rx.iter().chain(tx.iter()).copied().fold(64.0 * 1024.0, f32::max) * 1.12;
    let area = [sf(14.0), sf(62.0), c.w - sf(14.0), c.h - sf(13.0)];
    hairline(area[0], area[3], area[2], fade(c.pal.text, 0.20));
    soft_curve(area, &rx, most, down, true);
    soft_curve(area, &tx, most, up, false);
    c.bg = Some("open:ms-settings:network".into());
}

#[cfg(test)]
mod tests {
    use super::part_of;

    #[test]
    fn the_unit_stands_once() {
        const GB: u64 = 1 << 30;
        assert_eq!(part_of(GB * 63 / 10, 8 * GB), "6.3 / 8.0 GB");
        assert_eq!(part_of(GB / 2, 8 * GB), "512 MB / 8.0 GB");
        assert_eq!(part_of(210 * GB, 476 * GB), "210 / 476 GB");
    }
}
