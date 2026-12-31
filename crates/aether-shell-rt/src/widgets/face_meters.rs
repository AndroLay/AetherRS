//! How busy the PC is, in cards with a line for each part: alone, beside each other, or with a graph.

use crate::widget_logic as wl;
use crate::battery::CHARGING;
use crate::drawing::{TF_GLYPH, TF_GLYPH_SM, fill_rr, glyph, rf};
use crate::prelude::*;
use crate::sys_metrics::{GPU, TEMP, memory_bytes};
use crate::win::sf;
use super::face_cores::{bars, cores_now};
use super::face_lines::{battery_left, charge, has_battery, load_color, loads, part_of};
use super::face_pc::speeds;
use super::face_player::{Player, x_player};
use super::feeds::{Feed, extra, feed_want};
use super::kit::{Al, BOLD, Cx, INDIGO, REG, SEMI, fade, hairline, hue, soft_curve};
use super::samples::{Track, hist, net_received};
use super::state::WG;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum What {
    Cpu,
    Memory,
    Disk,
    Battery,
    Gpu,
}

/// One part of the PC in words.
struct Load {
    name: &'static str,
    sign: u16,
    /// 0..1; below 0 while nothing is known.
    part: f32,
    /// What is behind the percentage: a temperature, sizes, the time that is left.
    more: String,
    tint: D2D1_COLOR_F,
    act: String,
}

impl Load {
    fn percent(&self) -> String {
        if self.part < 0.0 { "…".into() } else { format!("{:.0}%", self.part * 100.0) }
    }

    /// "38% • 6.1 / 16.0 GB"
    fn line(&self) -> String {
        if self.more.is_empty() { self.percent() } else { format!("{} \u{2022} {}", self.percent(), self.more) }
    }
}

fn degrees(c: &Cx) -> String {
    let t = if c.preview { 46.0 } else { TEMP.get() };
    if t >= 0.0 { format!("{t:.0}°C") } else { String::new() }
}

fn load(c: &Cx, what: What) -> Load {
    let (cpu, ram) = loads(c);
    let task = "app:taskmgr".to_string();
    match what {
        What::Cpu => Load { name: "CPU", sign: 0xEEA1, part: cpu / 100.0, more: degrees(c), tint: load_color(c, cpu / 100.0), act: task },
        What::Memory => Load {
            name: "RAM",
            sign: 0xEEA0,
            part: ram / 100.0,
            more: memory_bytes().map_or_else(String::new, |(used, all)| part_of(used, all)),
            tint: load_color(c, ram / 100.0),
            act: task,
        },
        What::Gpu => Load { name: "GPU", sign: 0xE7F4, part: GPU.get() / 100.0, more: String::new(), tint: load_color(c, GPU.get() / 100.0), act: task },
        What::Disk => {
            if c.preview {
                return Load { name: "Disk", sign: 0xEDA2, part: 0.285, more: "142.6 / 500 GB".into(), tint: load_color(c, 0.285), act: String::new() };
            }
            feed_want(Feed::Drives);
            let own = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
            let e = extra();
            let (part, more) = match e.drives.iter().find(|d| d.name.eq_ignore_ascii_case(&own)).filter(|d| d.total > 0) {
                Some(d) => (1.0 - d.free as f32 / d.total as f32, part_of(d.total - d.free.min(d.total), d.total)),
                None => (-1.0, String::new()),
            };
            Load { name: "Disk", sign: 0xEDA2, part, more, tint: load_color(c, part), act: format!("wx:drive:{own}") }
        }
        What::Battery => {
            let (pct, tint) = charge(c);
            let plugged = CHARGING.get();
            let left = (!plugged).then(battery_left).flatten().unwrap_or_else(|| crate::lang::tr(if plugged { "Charging" } else { "On battery" }).into_owned());
            Load { name: "Battery", sign: 0xE83F, part: pct as f32 / 100.0, more: left, tint, act: "open:ms-settings:powersleep".into() }
        }
    }
}

/// A round line at `y`, `high` thick, filled up to `part` (DIP).
pub(super) fn level(c: &Cx, x: [f32; 2], y: f32, high: f32, part: f32, k: D2D1_COLOR_F) {
    let (l, r, h) = (sf(x[0]), sf(x[1]), sf(high).round().max(2.0));
    let t = (sf(y) - h / 2.0).round();
    fill_rr(l, t, r, t + h, h / 2.0, fade(c.pal.text, 0.20), 1.0);
    if part > 0.0 {
        fill_rr(l, t, l + ((r - l) * part.min(1.0)).max(h), t + h, h / 2.0, k, 1.0);
    }
}

/// What stands alone needs to say that it is a temperature.
fn spelled(what: What, l: &Load) -> String {
    if what == What::Cpu && !l.more.is_empty() { format!("{} {}", crate::lang::tr("TEMP"), l.more) } else { l.more.clone() }
}

/// White that is a little less than the numbers beside it, unless the part is nearly full or has a colour of its own.
fn quiet(c: &Cx, l: &Load) -> D2D1_COLOR_F {
    if c.custom_acc.is_none() && l.tint == c.pal.text { fade(l.tint, 0.72) } else { l.tint }
}

fn sign(g: u16, x: f32, y: f32, k: D2D1_COLOR_F) {
    glyph(g, TF_GLYPH.borrow().as_ref(), sf(x), sf(y), sf(11.0), k, 1.0);
}

/// One part of the PC in a card of its own.
pub(super) fn x_meter(c: &mut Cx, what: What) {
    let l = load(c, what);
    let r = c.wd() - 15.0;
    sign(l.sign, 25.0, 24.0, c.pal.text);
    c.mid(l.name, 14.0, SEMI, Al::L, [42.0, r], 24.0, c.pal.text);
    c.mid(&l.percent(), 30.0, BOLD, Al::L, [14.0, r], 57.0, c.pal.text);
    level(c, [15.0, r], 82.5, 5.0, l.part, quiet(c, &l));
    c.mid(crate::lang::keep(&spelled(what, &l)), 12.0, REG, Al::L, [15.0, r + 8.0], 98.5, c.pal.sub);
    c.bg = Some(l.act);
}

pub(super) const METER: (f32, f32) = (176.0, 119.0);

/// Processor, memory, and the battery or the disk.
fn three() -> [What; 3] {
    [What::Cpu, What::Memory, if has_battery() { What::Battery } else { What::Disk }]
}

/// Below each other, on the wallpaper itself.
pub(super) fn x_meter_rows(c: &mut Cx) {
    let r = c.wd() - 8.0;
    let soft = fade(c.pal.text, 0.80);
    for (i, what) in three().into_iter().enumerate() {
        let (l, y) = (load(c, what), 20.0 + 76.0 * i as f32);
        sign(l.sign, 16.0, y, soft);
        c.mid(&crate::lang::tr(l.name).to_uppercase(), 15.0, REG, Al::L, [35.0, r], y, soft);
        level(c, [7.0, r], y + 17.5, 4.5, l.part, quiet(c, &l));
        c.mid(&l.percent(), 14.5, SEMI, Al::L, [7.0, 120.0], y + 35.0, c.pal.text);
        c.mid(crate::lang::keep(&spelled(what, &l)), 13.0, REG, Al::R, [100.0, r], y + 35.0, soft);
        c.hit(rf(0.0, sf(y - 14.0), c.w, sf(y + 46.0)), l.act);
    }
}

pub(super) const ROWS: (f32, f32) = (339.0, 226.0);

/// Beside each other.
pub(super) fn x_meter_columns(c: &mut Cx) {
    let step = (c.wd() - 20.0 + 24.0) / 3.0;
    let soft = fade(c.pal.text, 0.80);
    for (i, what) in three().into_iter().enumerate() {
        let l = load(c, what);
        let x = 10.0 + step * i as f32;
        let r = x + step - 24.0;
        sign(l.sign, x + 8.0, 13.0, soft);
        c.mid(l.name, 14.0, SEMI, Al::L, [x + 22.0, r + 8.0], 13.0, c.pal.text);
        c.mid(&l.line(), 13.5, REG, Al::L, [x, r + 20.0], 36.0, soft);
        level(c, [x, r], 54.0, 4.5, l.part, quiet(c, &l));
        c.hit(rf(sf(x), 0.0, sf(r), c.h), l.act);
    }
}

pub(super) const COLUMNS: (f32, f32) = (528.0, 64.0);

/// With the last minutes of each at the right.
pub(super) fn x_meter_graphs(c: &mut Cx) {
    c.title("System Resources", 26.5);
    let r = c.wd() - 18.0;
    let k = c.accent();
    let from = r - 66.0;
    for (i, what) in [What::Cpu, What::Memory, What::Disk].into_iter().enumerate() {
        let (l, y) = (load(c, what), 58.0 + 43.0 * i as f32);
        let name = crate::lang::tr(l.name).to_uppercase();
        c.mid(&name, 12.0, REG, Al::L, [18.0, from], y, c.pal.sub);
        let x = 18.0 + c.width(&name, 12.0, REG) + 10.0;
        let shown = if what == What::Cpu { l.line() } else { l.more.clone() };
        c.mid(&shown, 12.0, REG, Al::L, [x, from - 4.0], y, c.pal.text);
        if what != What::Cpu {
            c.mid(&format!("({})", l.percent()), 12.0, REG, Al::L, [x + c.width(&shown, 12.0, REG) + 7.0, from], y, c.pal.sub);
        }
        level(c, [18.0, from - 17.0], y + 16.0, 6.5, l.part, if l.tint == c.pal.text { k } else { l.tint });
        let v = match what {
            What::Cpu => kept(c, 0),
            What::Memory => kept(c, 1),
            // Nothing is read for it: the disk fills up over weeks, not minutes.
            _ => Track::made(|_| l.part.max(0.0) * 100.0),
        };
        let line = if i == 1 { hue(0x5B78E6) } else { k };
        soft_curve([sf(from), sf(y - 6.0), sf(r), sf(y + 20.0)], &v, 100.0, line, true);
        c.hit(rf(0.0, sf(y - 12.0), c.w, sf(y + 26.0)), l.act);
    }
}

pub(super) const GRAPHS: (f32, f32) = (291.0, 181.0);

fn kept(c: &Cx, i: usize) -> Track {
    let v = hist(i);
    if !c.preview || v.len() >= 8 {
        return v;
    }
    let bump = |i: f32, at: f32, wide: f32| (-((i - at) / wide).powi(2)).exp();
    Track::made(move |x| if i == 0 { 10.0 + 24.0 * bump(x, 15.0, 1.5) + 30.0 * bump(x, 45.0, 2.0) + 3.0 * (x * 0.9).sin() } else { 38.0 + 2.0 * (x * 0.4).sin() })
}

/// A small heading and a large one, as on all cards of this kind.
fn heads(c: &Cx, small: &str, large: &str) {
    c.mid(&crate::lang::tr(small).to_uppercase(), 12.0, REG, Al::L, [15.0, c.wd() - 15.0], 22.0, c.pal.sub);
    c.mid(&crate::lang::tr(large).to_uppercase(), 15.0, SEMI, Al::L, [15.0, c.wd() * 0.6], 49.0, c.pal.text);
}

fn lines(c: &Cx, top: f32, foot: f32, n: usize) {
    for i in 0..n {
        let y = top + (foot - top) * i as f32 / (n - 1) as f32;
        hairline(sf(15.0), sf(y), c.w - sf(15.0), fade(c.pal.text, 0.16));
    }
}

/// The processor over the last minutes, and every core below.
pub(super) fn x_cpu_graph(c: &mut Cx) {
    let (l, k, r) = (load(c, What::Cpu), c.accent(), c.wd() - 15.0);
    heads(c, "CPU monitor", "CPU");
    c.mid(&l.line(), 14.0, SEMI, Al::R, [r - 150.0, r], 49.0, c.pal.text);
    let foot = c.h / sf(1.0) - 54.0;
    lines(c, 68.5, foot, 5);
    soft_curve([sf(15.0), sf(68.5), sf(r), sf(foot)], &kept(c, 0), 100.0, k, true);
    cores_now(c, |c, load| {
        // Two rows; the cores of a large processor share the lines.
        let shown: Vec<f32> = if load.len() > 16 { bars(load).collect() } else { load.to_vec() };
        let across = shown.len().div_ceil(2).max(4);
        let step = (r - 15.0 + 15.0) / across as f32;
        let numbers = across <= 4;
        for (i, part) in shown.iter().enumerate() {
            let (x, y) = (15.0 + step * (i % across) as f32, foot + 16.5 + 16.5 * (i / across) as f32);
            let from = if numbers {
                c.mid(&(i + 1).to_string(), 11.0, REG, Al::L, [x, x + 14.0], y, c.pal.sub);
                x + 13.0
            } else {
                x
            };
            level(c, [from, x + step - if numbers { 15.0 } else { 6.0 }], y, 6.0, *part, k);
        }
    });
    c.bg = Some(l.act);
}

pub(super) const CPU_GRAPH: (f32, f32) = (301.0, 197.0);

/// Memory and the disk of Windows in one card.
pub(super) fn x_memory_disk(c: &mut Cx) {
    heads(c, "Memory & disk", "RAM & storage");
    let (k, r) = (c.accent(), c.wd() - 15.0);
    for (i, what) in [What::Memory, What::Disk].into_iter().enumerate() {
        let (l, y) = (load(c, what), 81.0 + 46.0 * i as f32);
        c.mid(l.name, 13.0, REG, Al::L, [15.0, 120.0], y, c.pal.sub);
        let more = format!("({})", l.more);
        let long = c.width(&more, 13.0, REG);
        c.mid(&more, 13.0, REG, Al::L, [r - long, r + 6.0], y, c.pal.sub);
        c.mid(&l.percent(), 13.0, SEMI, Al::R, [90.0, r - long - 5.0], y, c.pal.text);
        level(c, [15.0, r], y + 17.0, 7.0, l.part, if l.tint == c.pal.text { k } else { l.tint });
        c.hit(rf(0.0, sf(y - 14.0), c.w, sf(y + 28.0)), l.act);
    }
    c.bg = Some("app:taskmgr".into());
}

pub(super) const MEMORY_DISK: (f32, f32) = (301.0, 179.0);

fn last(v: &[f32]) -> String {
    v.last().map_or("…".to_string(), |b| wl::speed_text(*b))
}

fn total(c: &Cx) -> String {
    wl::size_text(if c.preview { 46_347_059 } else { net_received() })
}

/// The top of the scale for both directions, never lower than what an idle connection needs.
fn most(rx: &[f32], tx: &[f32]) -> f32 {
    rx.iter().chain(tx).copied().fold(16.0 * 1024.0, f32::max) * 1.12
}

fn arrow(up: bool, x: f32, y: f32, k: D2D1_COLOR_F) {
    let s = if up { 4.5 } else { -4.5 };
    super::kit::path(&[(sf(x), sf(y - s)), (sf(x + 5.0), sf(y + s)), (sf(x - 5.0), sf(y + s))], 0.0, k, true);
}

/// What goes out above the line, what comes in below it.
pub(super) fn x_network_mirror(c: &mut Cx) {
    let (rx, tx) = speeds(c.preview);
    let (up, down, r) = (c.accent(), hue(INDIGO), c.wd() - 15.0);
    heads(c, "Network Activity", "Network");
    let foot = c.h / sf(1.0) - 41.0;
    let mid = (68.5 + foot) / 2.0;
    lines(c, 68.5, foot, 5);
    let most = most(&rx, &tx);
    soft_curve([sf(15.0), sf(68.5), sf(r), sf(mid - 1.0)], &tx, most, up, true);
    soft_curve([sf(15.0), sf(foot), sf(r), sf(mid + 1.0)], &rx, most, down, true);
    let y = foot + 19.0;
    let (sent, came) = (last(&tx), last(&rx));
    arrow(true, 21.0, y, up);
    c.mid(&sent, 13.0, SEMI, Al::L, [31.0, r], y, c.pal.text);
    let x = 31.0 + c.width(&sent, 13.0, SEMI) + 21.0;
    arrow(false, x, y, down);
    c.mid(&came, 13.0, SEMI, Al::L, [x + 10.0, r], y, c.pal.text);
    c.mid(&total(c), 13.0, SEMI, Al::R, [r - 80.0, r], y, c.pal.text);
    c.bg = Some("open:ms-settings:network".into());
}

pub(super) const MIRROR: (f32, f32) = (301.0, 184.0);

/// Two filled curves, the numbers below.
pub(super) fn x_network_two(c: &mut Cx) {
    let (rx, tx) = speeds(c.preview);
    let (down, up, r) = (c.accent(), hue(0x5B78E6), c.wd() - 18.0);
    c.title("Network Activity", 26.5);
    let foot = c.h / sf(1.0) - 68.0;
    let area = [sf(18.0), sf(52.0), sf(r), sf(foot)];
    let most = most(&rx, &tx);
    soft_curve(area, &rx, most, down, true);
    soft_curve(area, &tx, most, up, true);
    for (i, (is_up, v, k)) in [(false, &rx, down), (true, &tx, up)].into_iter().enumerate() {
        let y = foot + 23.0 + 19.0 * i as f32;
        arrow(is_up, 24.0, y, k);
        c.mid(&last(v), 12.5, REG, Al::L, [37.0, 160.0], y, c.pal.text);
    }
    c.mid(&format!("{}: {}", crate::lang::tr("Total"), total(c)), 12.5, REG, Al::R, [120.0, r], foot + 42.0, c.pal.sub);
    c.bg = Some("open:ms-settings:network".into());
}

pub(super) const TWO_CURVES: (f32, f32) = (291.0, 215.0);

/// The connection and what plays, in one card.
pub(super) fn x_network_player(c: &mut Cx) {
    c.title("Network & Media", 28.0);
    let (r, foot) = (c.wd() - 18.0, c.h / sf(1.0) - 18.0);
    c.within([18.5, 52.0, r, foot - 76.0], |c| {
        c.inlay();
        let (rx, _) = speeds(c.preview);
        let r = c.wd() - 11.0;
        c.mid("Network Activity", 13.0, SEMI, Al::L, [10.5, r], 19.5, c.pal.text);
        let line = format!("{} \u{2022} {}", last(&rx), crate::lang::tr("{} total").replace("{}", &total(c)));
        c.mid(crate::lang::keep(&line), 12.0, REG, Al::L, [10.5, r], 37.0, c.pal.sub);
        soft_curve([sf(10.5), sf(56.0), sf(r), c.h - sf(13.0)], &rx, most(&rx, &[]), c.accent(), true);
        c.bg = Some("open:ms-settings:network".into());
    });
    c.within([18.5, foot - 63.0, r, foot], |c| {
        c.inlay();
        x_player(c, Player::Bar);
    });
}

pub(super) const NETWORK_PLAYER: (f32, f32) = (349.0, 283.0);

/// The busiest programs, each on a line of its own.
pub(super) fn x_busy_lines(c: &mut Cx) {
    c.title("Top Processes", 26.5);
    let r = c.wd() - 18.0;
    const SHOWN: [(&str, f32); 4] = [("aethershell.exe", 0.8), ("aetherwidgets.exe", 0.2), ("Terminal", 0.4), ("Browser", 0.1)];
    let rows: Vec<(String, f32)> = if c.preview {
        SHOWN.map(|(n, v)| (n.to_string(), v)).to_vec()
    } else {
        WG.busy.borrow().rows().iter().map(|a| (a.title(), a.cpu)).collect()
    };
    let room = ((c.h / sf(1.0) - 42.0) / 31.7).floor().max(1.0) as usize;
    for (i, (name, cpu)) in rows.iter().take(room).enumerate() {
        let y = 58.0 + 31.7 * i as f32;
        c.mid(crate::lang::keep(name), 12.5, REG, Al::L, [18.0, r - 74.0], y, c.pal.text);
        let shown = if *cpu < 0.0 { "…".to_string() } else { format!("{cpu:.1}% CPU") };
        c.mid(&shown, 12.5, REG, Al::R, [r - 74.0, r], y, c.pal.sub);
        if i + 1 < rows.len().min(room) {
            hairline(sf(18.0), sf(y + 16.0), sf(r), fade(c.pal.text, 0.16));
        }
    }
    if rows.is_empty() {
        glyph(0xE9D9, TF_GLYPH_SM.borrow().as_ref(), sf(24.0), sf(58.0), sf(9.0), c.pal.sub, 1.0);
    }
    c.bg = Some("app:taskmgr".into());
}
