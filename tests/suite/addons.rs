//! Live info from other programs (src/addons.rs).

use aether_shell_core::addons::*;

fn p(path: &str, name: &str) -> Program {
    Program { path: path.into(), name: name.into() }
}

#[test]
fn a_program_is_told_about_once() {
    let f = std::env::temp_dir().join(format!("aether-live-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&f);
    let a = p(r"C:\Music\player.exe", "Player");
    assert!(remember(&f, &a));
    assert!(!remember(&f, &p(r"c:\MUSIC\Player.exe", "Player")), "the same file");
    assert!(remember(&f, &p(r"C:\Other\player.exe", "Two\tlines\nhere")));
    let all = programs(&f);
    assert_eq!((all.len(), all[0].clone()), (2, a));
    assert_eq!(all[1].name, "Two lines here");
    std::fs::remove_file(&f).unwrap();
}

#[test]
fn switches_decide() {
    assert_eq!(decide(true, false, true, true), Answer::Yes);
    assert_eq!(decide(true, false, true, false), Answer::New);
    for (all, paused, this) in [(false, false, true), (true, true, true), (true, false, false)] {
        assert_eq!(decide(all, paused, this, false), Answer::No);
    }
}

#[test]
fn two_programs_with_one_name_have_two_switches() {
    let (a, b) = (p(r"C:\A\x.exe", "X y"), p(r"C:\B\x.exe", "X y"));
    assert_ne!(a.key(), b.key());
    assert_eq!(a.key(), p(r"c:\a\X.EXE", "X y").key());
    assert!(a.key().starts_with("Xy-") && !a.key().contains(['=', ' ', '[', ';']));
}

#[test]
fn a_flood_is_stopped_and_forgotten() {
    let mut m = Meter::default();
    assert_eq!((0..100).filter(|_| m.count("a", 5)).count(), 60);
    assert!(m.count("b", 5), "others are not affected");
    assert!(m.count("A", 20_000), "ten seconds later it counts anew");
}

#[test]
fn our_own_programs_are_no_add_ons() {
    let d = std::path::Path::new(r"C:\AetherRS");
    assert!(own(&p(r"c:\aetherrs\aetherclock.exe", "Aetherclock"), d));
    assert!(!own(&p(r"C:\AetherRS\sub\x.exe", "X"), d));
    assert!(!own(&p(r"C:\AetherRS\aether-island-ctl.exe", "Command line"), d));
}
