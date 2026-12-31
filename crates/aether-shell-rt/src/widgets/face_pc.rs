//! The state of the PC: load, network, storage, battery.

use crate::widget_logic as wl;
use crate::battery::{BAT, CHARGING, HAS_BAT};
use crate::drawing::{TF_GLYPH, TF_GLYPH_LG, TF_GLYPH_SM, fill_rr, glyph, rf};
use crate::network::{NET, NET_BOTH, NET_ETH, NET_WIFI, SSID};
use crate::sys_metrics::{CPU, GPU, RAM};
use crate::win::sf;
use super::feeds::{Feed, extra, feed_want, tick_now};
use super::kit::{Al, BLUE, BOLD, Cx, GREEN, ORANGE, RED, REG, SEMI, TEAL, VIOLET, col, disc, fade, gauge, graph, hue};
use super::samples::{Track, hist};

/// Developer Information widget (OS build, live CPU/RAM, uptime, quick developer tools).
pub(super) fn x_devinfo(c: &mut Cx) {
    let wd = c.wd();
    let acc = c.accent();
    c.t("DEVELOPER", 11.0, BOLD, Al::L, [16.0, 12.0, wd - 90.0, 28.0], acc);
    c.t(crate::version::VERSION, 11.0, SEMI, Al::R, [wd - 90.0, 12.0, wd - 16.0, 28.0], c.pal.sub);
    let cpu = CPU.get().max(0.0);
    let ram = RAM.get().max(0.0);
    let mins = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } / 60_000;
    let up = format!("{}h {:02}m", mins / 60, mins % 60);
    let arch = std::env::consts::ARCH;
    c.t(&format!("CPU {:.0}%  \u{00B7}  RAM {:.0}%  \u{00B7}  {arch}", cpu, ram), 13.5, SEMI, Al::L, [16.0, 36.0, wd - 16.0, 58.0], c.pal.text);
    c.t(&format!("Uptime {up}  \u{00B7}  Build {}", crate::version::BUILD_NUM), 11.5, REG, Al::L, [16.0, 60.0, wd - 16.0, 80.0], c.pal.sub);
    let btns = [("Terminal", "app:terminal"), ("Task Mgr", "app:taskmgr"), ("Settings", "app:settings")];
    let bw = (wd - 32.0 - 12.0) / 3.0;
    for (i, (lbl, act)) in btns.iter().enumerate() {
        let x0 = 16.0 + i as f32 * (bw + 6.0);
        let r = rf(sf(x0), sf(94.0), sf(x0 + bw), sf(130.0));
        fill_rr(r.left, r.top, r.right, r.bottom, sf(9.0), fade(acc, 0.16), 1.0);
        c.t(lbl, 11.5, SEMI, Al::C, [x0, 94.0, x0 + bw, 130.0], c.pal.text);
        c.hit(r, *act);
    }
}

pub(super) fn x_system(c: &mut Cx) {
    c.t("System", 12.0, SEMI, Al::L, [18.0, 11.0, 200.0, 28.0], c.pal.text);
    let cw = (c.wd() - 24.0) / 3.0;
    for (i, (name, v, k)) in [("CPU", CPU.get(), BLUE), ("Memory", RAM.get(), GREEN), ("GPU", GPU.get(), VIOLET)].into_iter().enumerate() {
        let cx = 12.0 + cw * (i as f32 + 0.5);
        gauge(sf(cx), sf(68.0), sf(28.0), v.max(0.0) / 100.0, sf(6.0), c.tint(k));
        let shown = if v < 0.0 { "…".into() } else { format!("{v:.0}%") };
        c.t(&shown, 14.0, SEMI, Al::C, [cx - 28.0, 57.0, cx + 28.0, 79.0], c.pal.text);
        c.t(name, 11.0, REG, Al::C, [cx - 40.0, 104.0, cx + 40.0, 121.0], c.pal.sub);
    }
}

pub(super) fn x_power(c: &mut Cx) {
    let has = HAS_BAT.get() && BAT.get() >= 0;
    let pct = if has { BAT.get().clamp(0, 100) } else { 100 };
    let chg = CHARGING.get();
    let k = hue(if !has || chg || pct > 20 { GREEN } else if pct > 10 { ORANGE } else { RED });
    let mid = c.h / sf(1.0) / 2.0;
    gauge(sf(62.0), sf(mid), sf(38.0), pct as f32 / 100.0, sf(8.0), k);
    glyph(if has { 0xE83F } else { 0xE7E8 }, TF_GLYPH_LG.borrow().as_ref(), sf(62.0), sf(mid), sf(26.0), c.pal.text, 1.0);
    let r = c.wd() - 14.0;
    let main = if has { format!("{pct}%") } else { "AC power".into() };
    c.t(&main, if has { 32.0 } else { 22.0 }, SEMI, Al::L, [122.0, mid - 36.0, r, mid + 4.0], c.pal.text);
    let sub = if !has { "No battery" } else if chg { "Charging" } else { "On battery" };
    c.t(sub, 12.5, REG, Al::L, [122.0, mid + 6.0, r, mid + 26.0], c.pal.sub);
    c.bg = Some("open:ms-settings:powersleep".into());
}

pub(super) fn x_load(c: &mut Cx, which: usize, name: &str, now: f32, tint: u32) {
    let k = c.tint(tint);
    let r = c.wd() - 14.0;
    c.t(name, 12.0, SEMI, Al::L, [15.0, 12.0, r, 29.0], k);
    let shown = if now < 0.0 { "…".to_string() } else { format!("{now:.0}%") };
    c.t(&shown, 32.0, SEMI, Al::L, [14.0, 27.0, r, 67.0], c.pal.text);
    let mut v = hist(which);
    if c.preview && v.len() < 8 {
        v = Track::made(|i| 34.0 + 22.0 * (i * 0.42).sin() + 9.0 * (i * 1.3).cos());
    }
    graph([sf(15.0), sf(76.0), c.w - sf(15.0), c.h - sf(15.0)], &v, 100.0, k);
    c.bg = Some("app:taskmgr".into());
}

/// Small network card: both speeds, one above the other.
fn x_network_small(c: &mut Cx) {
    let last = |v: Track, demo: f32| v.last().copied().or(c.preview.then_some(demo)).map_or("…".to_string(), wl::speed_text);
    c.t("Network", 12.0, SEMI, Al::L, [15.0, 12.0, 136.0, 29.0], c.pal.text);
    for (i, (v, g, tint, lab)) in [(last(hist(3), 9.0e5), 0xE74Bu16, TEAL, "Download"), (last(hist(4), 2.0e5), 0xE74A, VIOLET, "Upload")].into_iter().enumerate() {
        let y = 40.0 + i as f32 * 48.0;
        disc(sf(28.0), sf(y + 18.0), sf(13.0), fade(col(tint), 0.22));
        glyph(g, TF_GLYPH_SM.borrow().as_ref(), sf(28.0), sf(y + 18.0), sf(8.0), col(tint), 1.0);
        c.t(&v, 14.0, SEMI, Al::L, [48.0, y + 1.0, 142.0, y + 20.0], c.pal.text);
        c.t(lab, 10.5, REG, Al::L, [48.0, y + 19.0, 142.0, y + 34.0], c.pal.sub);
    }
    c.bg = Some("open:ms-settings:network".into());
}

/// The last speeds, down and up; made-up ones for a picture when there are none yet.
pub(super) fn speeds(preview: bool) -> (Track, Track) {
    let (rx, tx) = (hist(3), hist(4));
    if preview && rx.len() < 8 {
        return {
            let bump = |i: f32, at: f32, wide: f32| (-((i - at) / wide).powi(2)).exp();
            let shape = move |i: f32| 0.12 + 0.05 * (i * 0.55).sin() + 0.42 * bump(i, 14.0, 1.8) + 0.8 * bump(i, 45.0, 2.0) + 0.25 * bump(i, 54.0, 2.2);
            (Track::made(move |i| 9.0e5 * shape(i)), Track::made(move |i| 6.0e5 * shape(i + 0.5)))
        };
    }
    (rx, tx)
}

pub(super) fn x_network(c: &mut Cx) {
    if c.wd() < 200.0 {
        return x_network_small(c);
    }
    let (rx, tx) = speeds(c.preview);
    let r = c.wd() - 16.0;
    let mid = c.wd() / 2.0;
    c.t("Network", 12.0, SEMI, Al::L, [16.0, 11.0, r, 28.0], c.pal.text);
    let last = |v: &[f32]| v.last().map_or("…".to_string(), |b| wl::speed_text(*b));
    let ssid = SSID.borrow().clone();
    let via = match NET.get() {
        NET_WIFI | NET_BOTH if !ssid.is_empty() => ssid,
        NET_WIFI => "Wi-Fi".into(),
        NET_ETH | NET_BOTH => "Ethernet".into(),
        _ => "Offline".into(),
    };
    c.t(&via, 11.0, REG, Al::R, [110.0, 11.0, r, 28.0], c.pal.sub);
    for (i, (v, g, tint, lab)) in [(&rx, 0xE74Bu16, TEAL, "Download"), (&tx, 0xE74A, VIOLET, "Upload")].into_iter().enumerate() {
        let l = if i == 0 { 16.0 } else { mid + 8.0 };
        let k = c.tint(tint);
        glyph(g, TF_GLYPH_SM.borrow().as_ref(), sf(l + 6.0), sf(47.0), sf(9.0), k, 1.0);
        c.t(&last(v), 15.0, SEMI, Al::L, [l + 17.0, 36.0, l + mid - 26.0, 58.0], c.pal.text);
        c.t(lab, 10.0, REG, Al::L, [l, 57.0, l + mid - 26.0, 71.0], c.pal.sub);
        let max = v.iter().copied().fold(64.0 * 1024.0, f32::max) * 1.15;
        graph([sf(l), sf(76.0), sf(l + mid - 24.0), c.h - sf(15.0)], v, max, k);
    }
    c.bg = Some("open:ms-settings:network".into());
}

/// Small storage card: how full the disk with Windows is.
fn x_storage_small(c: &mut Cx) {
    let own = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let disk = extra().drives.iter().find(|d| d.name.eq_ignore_ascii_case(&own)).map(|d| (d.free, d.total.max(1)));
    let r = c.wd() - 14.0;
    let used = disk.map_or(0.0, |(free, all)| 1.0 - free as f32 / all as f32);
    let k = c.tint(if used > 0.92 { RED } else if used > 0.80 { ORANGE } else { BLUE });
    c.t(&format!("Disk {own}"), 12.0, SEMI, Al::L, [15.0, 12.0, r, 29.0], k);
    let shown = if disk.is_some() { format!("{:.0}%", used * 100.0) } else { "…".into() };
    c.t(&shown, 32.0, SEMI, Al::L, [14.0, 27.0, r, 67.0], c.pal.text);
    if let Some((free, _)) = disk {
        c.t(&format!("{} free", wl::size_text(free)), 12.0, REG, Al::L, [15.0, 96.0, r, 114.0], c.pal.sub);
    }
    let (l, rr, t) = (sf(15.0), sf(r), sf(122.0));
    fill_rr(l, t, rr, t + sf(6.0), sf(3.0), fade(c.pal.text, 0.12), 1.0);
    if used > 0.0 {
        fill_rr(l, t, l + ((rr - l) * used).max(sf(6.0)), t + sf(6.0), sf(3.0), k, 1.0);
    }
    c.bg = Some(format!("wx:drive:{own}"));
}

pub(super) fn x_storage(c: &mut Cx) {
    feed_want(Feed::Drives);
    if c.wd() < 200.0 {
        return x_storage_small(c);
    }
    let drives = extra().drives.clone();
    let r = c.wd() - 16.0;
    c.t("Storage", 12.0, SEMI, Al::L, [16.0, 11.0, r, 28.0], c.pal.text);
    let n = drives.len().clamp(1, 3);
    let gap = if n == 1 { 0.0 } else { 34.0 };
    for (i, d) in drives.iter().take(3).enumerate() {
        let y = if n == 1 { 58.0 } else { 34.0 + i as f32 * gap + if n == 2 { 12.0 } else { 0.0 } };
        let used = 1.0 - d.free as f32 / d.total as f32;
        let k = hue(if used > 0.92 { RED } else if used > 0.80 { ORANGE } else { BLUE });
        c.t(&format!("Disk {}", d.name), 11.5, SEMI, Al::L, [16.0, y, 130.0, y + 16.0], c.pal.text);
        c.t(&format!("{} free of {}", wl::size_text(d.free), wl::size_text(d.total)), 10.5, REG, Al::R, [100.0, y, r, y + 16.0], c.pal.sub);
        let (l, rr, t) = (sf(16.0), sf(r), sf(y + 19.0));
        fill_rr(l, t, rr, t + sf(6.0), sf(3.0), fade(c.pal.text, 0.12), 1.0);
        fill_rr(l, t, l + ((rr - l) * used).max(sf(6.0)), t + sf(6.0), sf(3.0), k, 1.0);
        c.hit(rf(l, sf(y - 2.0), rr, t + sf(10.0)), format!("wx:drive:{}", d.name));
    }
    c.bg = Some("app:cleanup".into());
}

pub(super) fn x_pc(c: &mut Cx) {
    let r = c.wd() - 14.0;
    let up = tick_now() / 60_000;
    let (d, h, m) = (up / 1440, up / 60 % 24, up % 60);
    let main = if d > 0 { format!("{d}d {h}h") } else if h > 0 { format!("{h}h {m}m") } else { format!("{m} min") };
    disc(sf(29.0), sf(29.0), sf(14.0), c.accent());
    glyph(0xE977, TF_GLYPH.borrow().as_ref(), sf(29.0), sf(29.0), sf(10.0), col(0xFFFFFF), 1.0);
    c.t(&main, 21.0, SEMI, Al::L, [15.0, 54.0, r, 82.0], c.pal.text);
    c.t("since last restart", 11.0, REG, Al::L, [15.0, 81.0, r, 97.0], c.pal.sub);
    let name = std::env::var("COMPUTERNAME").unwrap_or_default();
    c.t(&name, 11.5, SEMI, Al::L, [15.0, 114.0, r, 132.0], c.pal.sub);
    c.bg = Some("open:ms-settings:about".into());
}

pub(super) fn x_battery(c: &mut Cx) {
    let mid = c.wd() / 2.0;
    let has = HAS_BAT.get() && BAT.get() >= 0;
    let pct = if has { BAT.get().clamp(0, 100) } else { 100 };
    let chg = CHARGING.get();
    let k = hue(if !has || chg || pct > 20 { GREEN } else if pct > 10 { ORANGE } else { RED });
    gauge(c.w / 2.0, sf(62.0), sf(42.0), pct as f32 / 100.0, sf(8.0), k);
    glyph(if has { 0xE83F } else { 0xE7E8 }, TF_GLYPH_LG.borrow().as_ref(), c.w / 2.0, sf(62.0), sf(26.0), c.pal.text, 1.0);
    let main = if has { format!("{pct}%") } else { "AC power".into() };
    c.t(&main, 17.0, SEMI, Al::C, [mid - 60.0, 108.0, mid + 60.0, 128.0], c.pal.text);
    let sub = if !has { "No battery" } else if chg { "Charging" } else { "On battery" };
    c.t(sub, 10.5, REG, Al::C, [mid - 60.0, 126.0, mid + 60.0, 141.0], c.pal.sub);
    c.bg = Some("open:ms-settings:powersleep".into());
}
