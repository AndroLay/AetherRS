//! Settings > Themes: what a theme file may contain. Files of other people are read with the same function.

use aether_rs::aether_settings::model::{pages, themes::*};

#[test]
fn every_part_of_a_look_is_a_real_setting() {
    let all = pages();
    for (sec, key) in LOOK {
        assert!(all.iter().flat_map(|p| &p.items).any(|i| i.sec == *sec && i.key == *key), "{sec}.{key} has no row in Settings");
    }
}

#[test]
fn a_theme_survives_its_file() {
    let t = Theme {
        name: "Forest".into(),
        values: vec![("shell", "theme", "light".into()), ("shell", "tbcolor", "0A3D2B".into()), ("files", "opacity", "80".into())],
        picture: Some(("jpg", vec![0xFF, 0xD8, 0xFF, 1, 2, 3, 0, 255])),
        ..Default::default()
    };
    assert_eq!(read(&write(&t)), Some(t));
}

#[test]
fn a_theme_changes_the_look_and_nothing_else() {
    let t = read(
        "AetherRS theme 1\nname = Trap\nshell.shell_mode = 0\nfiles.terminal = cmd\nshell.theme = C:\\evil.exe\n\
         shell.tbopacity = 900\nshell.tbcolor = zzzzzz\napps.photos = 0\nshell.glass = 1\nshell.glass = 0\npicture = TVqQAAMAAAA=\n",
    )
    .unwrap();
    assert_eq!(t.values, [("shell", "glass", "1".to_string())], "only the first valid line of a look setting counts");
    assert_eq!(t.picture, None, "a program is not a picture");
    assert_eq!(read("[shell]\ntheme=dark"), None);
}

#[test]
fn a_theme_from_before_keeps_its_notch() {
    let of = |s: &str| {
        let t = read(&format!("AetherRS theme 1\n{s}\n")).unwrap();
        let v = |k: &str| t.values.iter().find(|x| x.1 == k).map(|x| x.2.clone());
        (v("notchshape"), v("notchcurve"), t.unknown)
    };
    assert_eq!(of("shell.notchshape = 1\nshell.mode = 3"), (Some("3".into()), None, 0));
    assert_eq!(of("shell.notchshape = 2\nshell.mode = 1"), (Some("1".into()), Some("0".into()), 0));
    assert_eq!(of("#shapes = 2\nshell.notchshape = 1\nshell.mode = 3"), (Some("1".into()), None, 0));
    // What it contains and does isn't a look any more, and that is nothing to warn about.
    assert_eq!(of("shell.npage_notes = 0\nshell.notchhud = 0\nshell.notchpages = home"), (None, None, 0));
    assert_eq!(of("shell.notchshape = 9"), (None, None, 1));
}

#[test]
fn a_preset_only_says_what_a_look_can_say() {
    let all = pages();
    for p in aether_schema::presets::PRESETS {
        for (sec, key, value) in p.values {
            assert!(fits(&all, sec, key, value), "{}: {sec}.{key} = {value}", p.name);
        }
        // Everything in it comes through the file it is shared as.
        let t = Theme {
            name: p.name.into(),
            values: p.values.iter().map(|v| (v.0, v.1, v.2.to_string())).collect(),
            widgets: Some(p.board(true)),
            ..Default::default()
        };
        let read = read(&write(&t)).unwrap();
        assert_eq!((read.values.len(), read.unknown), (p.values.len(), 0), "{}", p.name);
        assert!(read.widgets.is_some());
    }
}

#[test]
fn pictures_are_known_by_their_content() {
    assert_eq!(picture_kind(b"\x89PNG\r\n\x1a\n...."), Some("png"));
    assert_eq!(picture_kind(b"MZ\x90"), None);
    assert_eq!(picture_kind(b"GIF89a"), None);
}

#[test]
fn names_become_safe_file_names() {
    assert_eq!(file_name("Sea / Sun: 1"), "Sea - Sun- 1");
    assert_eq!(file_name("..\\..\\x"), "Theme ..-..-x", "never a way out of the folder");
    assert_eq!(file_name("NUL"), "Theme NUL");
    assert_eq!(file_name("con.txt"), "Theme con.txt");
    assert_eq!(file_name("  "), "Theme");
}
