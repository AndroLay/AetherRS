//! Facts behind the desktop widgets, the to-do file, free-space placement, and the watcher that brings a live
//! wallpaper back in side-by-side mode. Run with `cargo test --test widget_logic`.
use aether_rs::features::wallpaper::programs::SideRescue;
use aether_rs::shell::widgets::{BUILTIN_IDS, BUILTIN_WIDGETS};
use aether_rs::widget_logic::*;
use aether_widget_sdk::{Rect, WidgetBoard};

fn unix(y: i32, m: u32, d: u32, h: i64) -> i64 {
    days_from_civil(y, m, d) * 86_400 + h * 3600
}

#[test]
fn days_and_year_progress() {
    assert_eq!(days_from_civil(1970, 1, 1), 0);
    assert_eq!(days_from_civil(2000, 3, 1), 11_017);
    assert_eq!(year_progress(2026, 1, 1), (1, 365));
    assert_eq!(year_progress(2026, 12, 31), (365, 365));
    assert_eq!(year_progress(2028, 12, 31), (366, 366));
}

#[test]
fn moon_matches_known_dates() {
    // Total lunar eclipse (full moon) 2025-03-14 07:00 UTC; solar eclipse (new moon) 2024-04-08 18:20 UTC.
    let full = moon_phase(unix(2025, 3, 14, 7));
    assert!((full - 0.5).abs() < 0.03, "{full}");
    assert_eq!(moon_name(full), "Full Moon");
    assert!(moon_lit(full) > 0.98);
    let new = moon_phase(unix(2024, 4, 8, 18));
    assert!(new < 0.03 || new > 0.97, "{new}");
    assert_eq!(moon_name(new), "New Moon");
    assert_eq!(moon_name(0.25), "First Quarter");
    assert_eq!(days_to_full(0.5), 0);
    assert_eq!(days_to_full(0.0), 15);
}

#[test]
fn todo_ticks_only_its_own_line() {
    let file = "# list\r\n- [ ] milk\r\n- [x] bread\r\n\r\ncall Sam\r\n* [ ] tea";
    let items = todo_parse(file);
    let names: Vec<_> = items.iter().map(|t| (t.text.as_str(), t.done)).collect();
    assert_eq!(names, [("milk", false), ("bread", true), ("call Sam", false), ("tea", false)]);
    assert_eq!(todo_toggle(file, 1, "milk").unwrap(), file.replace("- [ ] milk", "- [x] milk"));
    assert_eq!(todo_toggle(file, 2, "bread").unwrap(), file.replace("[x] bread", "[ ] bread"));
    assert_eq!(todo_toggle(file, 4, "call Sam").unwrap(), file.replace("call Sam", "- [x] call Sam"));
    assert_eq!(todo_toggle(file, 5, "tea").unwrap(), file.replace("* [ ] tea", "* [x] tea"));
    // The file changed since it was drawn: nothing is written.
    assert_eq!(todo_toggle(file, 1, "bread"), None);
    assert_eq!(todo_toggle(file, 40, "milk"), None);
    // Text outside ASCII survives.
    let u = "- [ ] caf\u{e9} \u{2615}\n";
    assert_eq!(todo_toggle(u, 0, "caf\u{e9} \u{2615}").unwrap(), "- [x] caf\u{e9} \u{2615}\n");
}

#[test]
fn texts() {
    assert_eq!(size_text(0), "0 KB");
    assert_eq!(size_text(10), "1 KB");
    assert_eq!(size_text(1_610_612_736), "1.5 GB");
    assert_eq!(speed_text(2_621_440.0), "2.5 MB/s");
    assert_eq!(until_text(0), "now");
    assert_eq!(until_text(130), "in 2 h 10 min");
    assert_eq!(until_text(120), "in 2 h");
    assert_eq!(sky(61), Sky::Rain);
    assert_eq!(sky(95), Sky::Storm);
    assert_eq!(sky(2), Sky::PartlyCloudy);
    assert!(THOUGHTS.iter().all(|t| t.len() <= 60));
    assert_eq!(thought(-1), THOUGHTS[THOUGHTS.len() - 1]);
}

#[test]
fn picture_fills_the_frame() {
    // A wide picture in a square loses its sides, never its height.
    assert_eq!(cover(200.0, 100.0, 50.0, 50.0), [50.0, 0.0, 150.0, 100.0]);
    assert_eq!(cover(100.0, 200.0, 50.0, 50.0), [0.0, 50.0, 100.0, 150.0]);
    assert_eq!(cover(0.0, 10.0, 5.0, 5.0), [0.0; 4]);
}

#[test]
fn cities_are_usable() {
    for c in CITIES {
        assert!(c.lat.abs() <= 90.0 && c.lon.abs() <= 180.0 && !c.zone.is_empty(), "{}", c.id);
        assert_eq!(CITIES.iter().filter(|o| o.id == c.id).count(), 1, "{}", c.id);
    }
    assert!(WORLD_DEFAULT.iter().all(|id| city(id).is_some()));
    assert!(city("").is_none());
}

#[test]
fn widget_list_is_consistent() {
    assert_eq!(BUILTIN_WIDGETS.len(), BUILTIN_IDS.len());
    for (d, id) in BUILTIN_WIDGETS.iter().zip(BUILTIN_IDS) {
        assert_eq!(d.id, *id);
        assert_eq!(BUILTIN_IDS.iter().filter(|x| *x == id).count(), 1, "{id}");
        assert!(!d.desc.is_empty() && !d.label.is_empty());
    }
    // All of them fit on the desktop at once, with room for widgets from other apps.
    assert!(BUILTIN_WIDGETS.len() + 8 <= aether_rs::shell::state::MAX_WIDGET_SLOTS);
}

#[test]
fn new_widgets_never_cover_others_while_there_is_room() {
    let mut b = WidgetBoard::new();
    b.config.snap_to_grid = true;
    b.config.grid_size = 16;
    let wa = Rect::new(0, 0, 1920, 1080);
    let mut placed: Vec<Rect> = Vec::new();
    for i in 0..20 {
        let (w, h) = if i % 3 == 0 { (474, 225) } else { (225, 225) };
        let (x, y) = b.auto_place(w, h, wa, &placed, 22, 14);
        let r = Rect::new(x, y, x + w, y + h);
        assert!(x >= 0 && y >= 0 && r.right <= 1920 && r.bottom <= 1080, "{i} leaves the screen");
        assert!(!placed.iter().any(|o| o.intersects(r)), "{i} covers another widget");
        placed.push(r);
    }
}

#[test]
fn wallpaper_app_is_asked_again_only_after_a_handover() {
    let mut s = SideRescue::new();
    let asked = |s: &mut SideRescue, t: u64, live: bool, running: bool| s.step(t, 7, live, || running);
    assert!(!asked(&mut s, 1_000, false, true));
    assert!(!asked(&mut s, 4_000, false, true), "too early");
    assert!(asked(&mut s, 5_000, false, true));
    assert!(!asked(&mut s, 6_000, false, true), "it needs time to load");
    assert!(asked(&mut s, 13_500, false, true));
    assert!(!asked(&mut s, 15_000, true, true), "it is back");
    assert!(!asked(&mut s, 40_000, false, true), "stopped later on purpose");
    // A new Explorer starts over, but never forever, and never for an app that isn't running.
    assert!(!s.step(100_000, 8, false, || true));
    assert!(!s.step(104_500, 8, false, || false));
    let n = (0..200).filter(|i| s.step(105_000 + i * 1_000, 8, false, || true)).count();
    assert_eq!(n as u32, SideRescue::MAX_TRIES);
}

#[test]
fn feeds_are_read() {
    let x = "<rss><channel><title>Site</title><item><title><![CDATA[Bread &amp; tea]]></title><link>https://a.example/1?x=1&amp;y=2</link>\
        <pubDate>Wed, 23 Dec 2026 07:10:00 +0700</pubDate></item><item><title>It&amp;#8217;s on</title><link>\n https://a.example/2 </link></item>\
        <item><title>Bad</title><link>file:///C:/Windows/System32/calc.exe</link></item></channel></rss>";
    let s = rss(x, 8);
    assert_eq!(s.len(), 2);
    assert_eq!((s[0].title.as_str(), s[0].link.as_str()), ("Bread & tea", "https://a.example/1?x=1&y=2"));
    assert_eq!(s[0].at, unix(2026, 12, 23, 0) + 600);
    assert_eq!((s[1].title.as_str(), s[1].at), ("It\u{2019}s on", 0));
    assert_eq!(rss(x, 1).len(), 1);
    assert!(rss("<item><title>cut", 8).is_empty());
    assert_eq!(http_date("23 Dec 2026 07:10:00 GMT"), Some(unix(2026, 12, 23, 7) + 600));
    assert_eq!(http_date("yesterday"), None);
    assert_eq!(iso_date("2026-12-23T12:30Z"), Some(unix(2026, 12, 23, 12) + 1800));
    assert_eq!(age_text(-5), "now");
    assert_eq!(age_text(7300), "2 h");
}

#[test]
fn markets() {
    assert!(stock_list("").is_empty());
    assert_eq!(stock_list("indonesia").len(), 6);
    let own: Vec<_> = stock_list("bbca.jk, AAPL,, bad/../sym , ^jkse").into_iter().map(|s| s.0).collect();
    assert_eq!(own, ["BBCA.JK", "AAPL", "^JKSE"]);
    assert_eq!(symbol_url("^JKSE"), "%5EJKSE");
    assert_eq!(price_text(7412.35), "7,412.35");
    assert_eq!(price_text(5975.0), "5,975");
    assert_eq!(price_text(98_123.7), "98,124");
    assert_eq!(price_text(0.08421), "0.0842");
    assert!(!web_link("javascript:alert(1)") && !web_link("https://a b") && web_link("https://a.example/x?y=1"));
}
