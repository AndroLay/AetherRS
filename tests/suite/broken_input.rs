//! Everything that comes from outside, damaged in thousands of ways. A reader may refuse it or read less of it, but it
//! may not panic: these files and messages reach the taskbar, and one of them must not close it.
//!
//! The numbers are always the same ones, so a failure can be repeated: it names the round.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use aether_ical::CalDate;
use aether_shell_core::links::menu_link::{self, Ask, Entry, Picture, What};

/// A small generator (xorshift): the tests need variety, not secrecy.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 as usize
    }
    fn below(&mut self, n: usize) -> usize {
        self.next() % n.max(1)
    }
}

/// What tends to be handled badly: borders of numbers, signs with a meaning, half letters.
const ODD: [&[u8]; 22] = [
    b"", b"\0", b"\xFF", b"\xFF\xFF\xFF\xFF", b"\x7F\xFF\xFF\xFF", b"\x80\0\0\0", b"-1", b"0", b"99999999999999999999", b"-9223372036854775808",
    b"1e999", b"\"", b"\\", b"\\ud800", b"\\udc00\\ud83d", b"[", b"]", b"=", b"\r\n", b"\xC3", b"\xE2\x82", b"%s%n",
];

fn damaged(good: &[u8], dice: &mut Dice) -> Vec<u8> {
    let mut b = good.to_vec();
    for _ in 0..=dice.below(4) {
        let at = dice.below(b.len() + 1);
        let to = (at + dice.below(24)).min(b.len());
        match dice.below(6) {
            0 if at < b.len() => b[at] ^= 1 << dice.below(8),
            1 if at < b.len() => b[at] = dice.next() as u8,
            2 => drop(b.drain(at..to)),
            3 => drop(b.splice(at..to, ODD[dice.below(ODD.len())].iter().copied())),
            // A part twice, or the end cut off.
            4 => {
                let part = b[at..to].to_vec();
                b.splice(at..at, part);
            }
            _ => b.truncate(at),
        }
    }
    b
}

fn rounds(seed: u64, times: u32, good: &[&[u8]], read: impl Fn(&[u8])) {
    let mut dice = Dice(seed);
    for g in good {
        read(g);
        for round in 0..times {
            let bad = damaged(g, &mut dice);
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(&bad)));
            assert!(done.is_ok(), "round {round}: {:?}", String::from_utf8_lossy(&bad[..bad.len().min(600)]));
        }
    }
}

fn texts(seed: u64, times: u32, good: &[&str], read: impl Fn(&str)) {
    let good: Vec<&[u8]> = good.iter().map(|g| g.as_bytes()).collect();
    rounds(seed, times, &good, |b| read(&String::from_utf8_lossy(b)));
}

fn folder(name: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!("aether-broken-{name}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn calendars() {
    let good = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VTIMEZONE\r\nTZID:Europe/Berlin\r\nBEGIN:STANDARD\r\nDTSTART:19701025T030000\r\n\
        RRULE:FREQ=YEARLY;BYDAY=-1SU;BYMONTH=10\r\nTZOFFSETFROM:+0200\r\nTZOFFSETTO:+0100\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\n\
        BEGIN:VEVENT\r\nUID:a@b\r\nSUMMARY:Caf\u{e9} \u{1F600}\r\nDTSTART;TZID=Europe/Berlin:20261230T101500\r\nDURATION:PT1H30M\r\n\
        RRULE:FREQ=MONTHLY;INTERVAL=2;BYDAY=2TU,-1FR;COUNT=40;UNTIL=20301231T235959Z\r\nEXDATE:20270112T101500\r\n\
        LOCATION:https://meet.google.com/abc-defg-hij\r\nBEGIN:VALARM\r\nTRIGGER:-PT15M\r\nACTION:DISPLAY\r\nEND:VALARM\r\nEND:VEVENT\r\n\
        BEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20270101\r\nDTEND;VALUE=DATE:20270103\r\nSUMMARY:Days\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE;WKST=SU\r\nEND:VEVENT\r\n\
        END:VCALENDAR\r\n";
    let (from, to) = (CalDate { year: 2026, month: 12, day: 1 }, CalDate { year: 2027, month: 2, day: 28 });
    texts(0xCA1, 4000, &[good], |t| {
        for entry in aether_ical::read(t) {
            let _ = aether_ical::events_of(&entry, &|_| 60, from, to);
        }
    });
}

#[test]
fn json_of_every_reader() {
    let good = [
        r#"{"v":1,"items":[{"id":"a","n":-1.5e3,"on":true,"none":null},[],{}],"text":"\u00e9 \ud83d\ude00 \"q\" \\ \n"}"#,
        r##"{"op":"publish","v":1,"id":"clock","title":"T","size":"medium","style":{"opacity":80,"accent":"#3b82f6"},"nodes":[{"type":"text","text":"\ud83d\ude00"},{"type":"progress","value":0.5}],"ttl":60}"##,
    ];
    texts(0x150, 6000, &good, |t| {
        if let Ok(j) = aether_json::Json::parse(t) {
            // What was read can be written and read again.
            assert!(aether_json::Json::parse(&j.to_string_compact()).is_ok());
        }
        let _ = aether_rs::agent::json::Json::parse(t).map(|j| j.to_string());
        let _ = aether_widget_sdk::WidgetEnvelope::parse_json_line(t);
    });
    for deep in ["[".repeat(200_000), "{\"a\":".repeat(200_000)] {
        assert!(aether_json::Json::parse(&deep).is_err());
        assert!(aether_rs::agent::json::Json::parse(&deep).is_err());
        assert!(aether_widget_sdk::WidgetEnvelope::parse_json_line(&deep).is_err());
    }
}

#[test]
fn letters_in_two_halves() {
    let read = |t: &str| aether_json::Json::parse(t).ok().and_then(|j| j.as_str().map(str::to_string));
    assert_eq!(read(r#""\ud83d\ude00!""#).as_deref(), Some("\u{1F600}!"));
    assert_eq!(read(r#""a\ud83db""#).as_deref(), Some("ab"));
    assert_eq!(read(r#""\ud83d\u0041""#).as_deref(), Some("A"));
}

#[test]
fn long_json_takes_no_longer_than_its_length() {
    // Two megabytes: read letter by letter with the rest checked each time, this took minutes.
    let long = format!("[\"{}\"]", "a\u{e9}".repeat(700_000));
    let start = std::time::Instant::now();
    assert!(aether_json::Json::parse(&long).is_ok());
    assert!(start.elapsed().as_secs() < 5);
}

#[test]
fn settings_and_layouts() {
    let dir = folder("ini");
    let f = dir.join("settings.ini");
    let good = b"\xEF\xBB\xBF; a note\r\n[shell]\r\ntheme=dark\r\nbarzoom = 1.25\r\n\r\n[widgets]\r\ngrid=16\r\nclock=caf\xE9\r\n[shell]\r\nmode=3\r\n";
    rounds(0x111, 300, &[good], |b| {
        std::fs::write(&f, b).unwrap();
        let ini = aether_core::ini::IniStore::from_path(&f);
        let _ = (ini.get("shell", "theme"), ini.profile_int("shell", "mode", 1), ini.entries("widgets"));
        ini.set("shell", "added", "1").unwrap();
        assert_eq!(ini.get("shell", "added").as_deref(), Some("1"));
    });
    std::fs::remove_dir_all(&dir).unwrap();
    let board = "[board]\r\ngrid=16\r\nlocked=1\r\n[clock]\r\nenabled=1\r\nx=1420\r\ny=-32\r\nscale=115\r\nopacity=80\r\naccent=#3B82F6\r\nanchor=right,bottom\r\n";
    texts(0x112, 4000, &[board], |t| {
        let b = aether_widget_sdk::WidgetBoard::parse_ini(t);
        let _ = aether_widget_sdk::WidgetBoard::parse_ini(&b.format_ini());
    });
}

#[test]
fn packs_and_archives() {
    let dir = folder("zip");
    let src = dir.join("src");
    std::fs::create_dir_all(src.join("previews")).unwrap();
    std::fs::write(src.join("manifest.toml"), "[pack]\nid = \"a.b\"\nname = \"N\"\nversion = \"1.0.0\"\nauthor = \"A\"\nlicense = \"MIT\"\ncategory = \"theme\"\n").unwrap();
    std::fs::write(src.join("theme.ini"), "[shell]\ntheme=dark\n".repeat(50)).unwrap();
    std::fs::write(src.join("previews").join("a.png"), b"\x89PNG\r\n\x1a\n\0\0\0\x0DIHDR\0\0\0\x10\0\0\0\x10\x08\x06\0\0\0").unwrap();
    let zip = dir.join("good.zip");
    let items = ["manifest.toml", "theme.ini", "previews"].map(|n| src.join(n));
    aether_zip::create(&zip, &src, &items, 6, 60, &aether_zip::Progress::default()).unwrap();
    let good = std::fs::read(&zip).unwrap();
    let (bad, out) = (dir.join("bad.zip"), dir.join("out"));
    rounds(0x217, 400, &[&good], |b| {
        std::fs::write(&bad, b).unwrap();
        let _ = std::fs::remove_dir_all(&out);
        let _ = aether_zip::list_entries(&bad);
        let _ = aether_zip::single_root_dir(&bad);
        let _ = aether_zip::extract(&bad, &out, &aether_zip::Progress::default());
        let _ = aether_zip::unzip_bytes(b, 64, 1 << 20);
        let _ = aether_pack::validate_pack(&bad, None, aether_pack::ValidationLimits::default());
        let _ = aether_rs::themepack::read(b);
    });
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn manifests_and_styles() {
    let manifest = "[pack]\nid = \"a.b\"\nname = \"N \u{e9}\"\nversion = \"1.0.0\"\nauthor = \"A\"\nlicense = \"MIT\"\ncategory = \"theme\"\n[requires]\naether = \">=0.8\"\n[previews]\ndesktop = \"previews/a.png\"\n";
    texts(0x31, 4000, &[manifest], |t| {
        let _ = aether_pack::PackManifest::parse(t).map(|m| m.to_toml());
    });
    let style = aether_schema::dock_style::write(&aether_schema::dock_style::built_in()[0]);
    texts(0x32, 4000, &[&style], |t| {
        let _ = aether_schema::dock_style::parse("x", t);
    });
}

#[test]
fn pictures_and_pointers() {
    let png: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0DIHDR\0\0\0\x20\0\0\0\x20\x08\x06\0\0\0";
    let jpg: &[u8] = b"\xFF\xD8\xFF\xE0\0\x10JFIF\0\x01\x01\0\0\x01\0\x01\0\0\xFF\xC0\0\x11\x08\0\x20\0\x20\x03\x01\x22\0\x02\x11\x01\x03\x11\x01";
    let webp: &[u8] = b"RIFF\x24\0\0\0WEBPVP8X\x0A\0\0\0\0\0\0\0\x1F\0\0\x1F\0\0";
    let ani: &[u8] = b"RIFF\x44\0\0\0ACONanih\x24\0\0\0\x24\0\0\0\x01\0\0\0\x01\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x0A\0\0\0\x01\0\0\0LIST\x04\0\0\0fram";
    let cur: &[u8] = b"\0\0\x02\0\x01\0\x20\x20\0\0\0\0\0\0\x28\0\0\0\x16\0\0\0\x28\0\0\0\x20\0\0\0\x40\0\0\0\x01\0\x20\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";
    rounds(0x41, 5000, &[png, jpg, webp, ani, cur], |b| {
        let _ = aether_pack::validate::probe_image_dimensions(b);
        let _ = (aether_rs::themepack::is_icon(b), aether_rs::themepack::is_cursor(b), aether_rs::themepack::is_animated(b));
    });
}

#[test]
fn messages_of_helpers() {
    let what = What::Things(vec![vec![20, 0, 31], vec![1, 2, 3]]);
    let asks = [
        Ask::Menu { what: what.clone(), flags: 4 },
        Ask::Run { id: 3, x: 10, y: -20, keys: 1 },
        Ask::Verb { what, verb: "open".into(), keys: 0 },
    ];
    let mut good: Vec<String> = asks.iter().map(|a| menu_link::ask_line(7, a)).collect();
    let pic = Some(Picture { w: 2, h: 2, bgra: vec![9; 16] });
    good.push(menu_link::answer_line(7, Some(&[Entry { id: 1, text: "Open".into(), pic, ..Entry::default() }, Entry { sub: 2, ..Entry::default() }])));
    let good: Vec<&str> = good.iter().map(String::as_str).collect();
    texts(0x51, 4000, &good, |t| {
        let _ = menu_link::read_ask(t);
        let _ = menu_link::read_answer(t);
    });
}
