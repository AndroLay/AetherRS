//! Sound Recorder: names, texts, the picture of a sound, and a complete recording with a made-up tone.
//! No microphone is opened and nothing is heard.

use aether_rs::recorder::audio::{lengths, wave, Meter, Player, Recording, Source, Trouble, BARS_PER_S};
use aether_rs::recorder::files::{fit, free_name, list, name_problem, rename, time_text};
use aether_rs::recorder::{speed_text, trouble_text};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Empty folder of one test, removed at the end.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let p = std::env::temp_dir().join(format!("aetherrs-recorder-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Dir(p)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A folder that can't be written must not cost a recording: it goes to the other one, and the list shows both.
#[test]
fn a_protected_folder_is_not_the_end() {
    use aether_rs::recorder::files::{list_all, place};
    let d = Dir::new("place");
    let (good, spare) = (d.0.join("Docs"), d.0.join("Spare"));
    assert_eq!(place(&good, Some(&spare)), Some(good.clone()));
    assert!(!spare.exists(), "the other folder is only made when it is needed");
    assert_eq!(std::fs::read_dir(&good).unwrap().count(), 0, "nothing is left behind");
    // A file in its place: no folder can be made there.
    let bad = d.0.join("blocked");
    std::fs::write(&bad, b"x").unwrap();
    assert_eq!(place(&bad, Some(&spare)), Some(spare.clone()));
    assert_eq!(place(&bad, None), None);
    std::fs::write(good.join("One.m4a"), b"1").unwrap();
    std::fs::write(spare.join("Two.m4a"), b"2").unwrap();
    assert_eq!(list_all(&good, Some(&spare)).len(), 2);
}

/// The PC's sound comes in bursts and with gaps; the mix must always get exactly as much as the microphone gave.
#[test]
fn the_pcs_sound_keeps_step_with_the_microphone() {
    use aether_rs::recorder::audio::{mix, Reserve};
    let ms = |n: usize| n * 48; // frames
    let mut r = Reserve::default();
    let mut out = Vec::new();
    r.take(ms(20), &mut out);
    assert_eq!(out, vec![0; ms(20) * 2], "silence while nothing plays");
    r.put(&vec![7; ms(30) * 2]);
    out.clear();
    r.take(ms(20), &mut out);
    assert!(out.iter().all(|&v| v == 0), "a reserve first, or it would stutter");
    r.put(&vec![7; ms(30) * 2]);
    out.clear();
    r.take(ms(20), &mut out);
    assert!(out.len() == ms(20) * 2 && out.iter().all(|&v| v == 7));
    // The rest, then a gap: filled up, never shorter.
    out.clear();
    r.take(ms(50), &mut out);
    assert_eq!((out.len(), out.iter().filter(|&&v| v == 7).count()), (ms(50) * 2, ms(40) * 2));
    // Far too much does not pile up into a delay.
    r.put(&vec![9; ms(2000) * 2]);
    out.clear();
    r.take(ms(400), &mut out);
    assert!(out.iter().filter(|&&v| v == 9).count() <= ms(300) * 2);

    let mut m = Vec::new();
    mix(&[1000, 32000], &[0, 1000, 32000, 32000], &mut m);
    assert_eq!(m.len(), 4);
    assert!((m[0] - 1000).abs() < 3 && (m[1] - 1800).abs() < 3, "{m:?}");
    assert!(m[2] > 31000 && m[3] == m[2], "loud and loud stays in range: {m:?}");
}

/// Opens this PC's microphone and speakers in every way, without recording: `-- --ignored live_`.
#[test]
#[ignore = "needs a microphone"]
fn live_every_way_can_be_opened() {
    use aether_rs::recorder::audio::{can_open, How};
    for how in [How::Natural, How::WithPc, How::Voice] {
        println!("{how:?}: unprocessed = {}", can_open(how).expect("opens"));
    }
}

/// The PC's sound becomes a two-channel file of the right length, also while nothing plays. Only the length is looked
/// at, and the file is deleted at once.
#[test]
#[ignore = "needs speakers"]
fn live_pc_sound_has_the_right_length() {
    let p = std::env::temp_dir().join(format!("aether-pc-{}.m4a", std::process::id()));
    let mut r = Recording::start(&p, Source::Pc);
    std::thread::sleep(Duration::from_millis(3000));
    r.stop_now();
    let (said, read, t) = (r.seconds(), wave(&p, || true).map(|w| w.seconds), r.trouble());
    let _ = std::fs::remove_file(&p);
    assert_eq!(t, None);
    assert!((2.6..3.2).contains(&said), "{said}");
    assert!((read.expect("readable") - said).abs() < 0.15, "{read:?} {said}");
}

fn wait(what: &str, mut ok: impl FnMut() -> bool) {
    let t = Instant::now();
    while !ok() {
        assert!(t.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn tone(path: &Path, seconds: f64) -> Recording {
    let r = Recording::start(path, Source::Tone);
    wait("sound", || r.seconds() >= seconds);
    r
}

#[test]
fn times() {
    assert_eq!(time_text(0.0), "0:00");
    assert_eq!(time_text(7.9), "0:07");
    assert_eq!(time_text(750.0), "12:30");
    assert_eq!(time_text(3723.0), "1:02:03");
    assert_eq!(time_text(f64::NAN), "0:00");
    assert_eq!(time_text(-3.0), "0:00");
    assert_eq!((speed_text(1.0), speed_text(1.25)), ("1\u{D7}".into(), "1.25\u{D7}".into()));
}

#[test]
fn names_windows_does_not_allow() {
    for bad in ["", "  ", "a/b", "a\\b", "what?", "a:b", "tab\there", "end.", "CON", "nul.old", "com1", "LPT9"] {
        assert!(name_problem(bad).is_some(), "{bad:?}");
    }
    for good in ["Recording", "Rapat 12 Des", "com0", "COMPANY", "v1.2 final", "録音", "it's & me"] {
        assert_eq!(name_problem(good), None, "{good:?}");
    }
}

#[test]
fn new_recordings_never_replace_old_ones() {
    let d = Dir::new("names");
    assert_eq!(free_name(&d.0).file_name().unwrap(), "Recording.m4a");
    std::fs::write(d.0.join("Recording.m4a"), b"1").unwrap();
    std::fs::write(d.0.join("Recording (2).m4a"), b"2").unwrap();
    assert_eq!(free_name(&d.0).file_name().unwrap(), "Recording (3).m4a");
}

#[test]
fn renaming() {
    let d = Dir::new("rename");
    let (a, b) = (d.0.join("a.m4a"), d.0.join("b.m4a"));
    std::fs::write(&a, b"a").unwrap();
    std::fs::write(&b, b"b").unwrap();
    assert!(rename(&a, "b").is_err());
    assert!(rename(&a, "../x").is_err());
    assert_eq!((std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap()), (b"a".to_vec(), b"b".to_vec()));
    assert_eq!(rename(&a, "A").unwrap().file_name().unwrap(), "A.m4a"); // only the case changes
    let c = rename(&d.0.join("A.m4a"), " v1.2 ").unwrap();
    assert_eq!(c.file_name().unwrap(), "v1.2.m4a");
    assert_eq!(std::fs::read(&c).unwrap(), b"a");
}

#[test]
fn the_list_shows_sounds_only() {
    let d = Dir::new("list");
    for f in ["one.m4a", "two.WAV", "notes.txt", "cover.jpg"] {
        std::fs::write(d.0.join(f), b"x").unwrap();
    }
    std::fs::create_dir(d.0.join("folder.m4a")).unwrap();
    let mut names: Vec<_> = list(&d.0).into_iter().map(|i| i.name).collect();
    names.sort();
    assert_eq!(names, ["one", "two"]);
    assert!(list(&d.0.join("missing")).is_empty());
}

#[test]
fn bars() {
    let (mut m, mut out) = (Meter::default(), Vec::new());
    // Packets that end in the middle of a bar.
    m.feed(&[0, 100, -16384], 4, &mut out);
    assert!(out.is_empty());
    m.feed(&[5, i16::MIN, 0, 0, 0, 9], 4, &mut out);
    assert_eq!(out, [0.5, 1.0]);
    assert_eq!(fit(&[0.1, 0.9, 0.2, 0.3], 2), [0.9, 0.3]);
    assert_eq!(fit(&[0.5], 3), [0.5, 0.5, 0.5]);
    assert_eq!(fit(&[], 2), [0.0, 0.0]);
}

#[test]
fn troubles_are_explained() {
    assert!(trouble_text(Trouble::NotAllowed, false).1); // offers the settings
    assert_ne!(trouble_text(Trouble::Lost, true).0, trouble_text(Trouble::Lost, false).0);
}

#[test]
fn record_pause_and_read_back() {
    let d = Dir::new("whole");
    let p = d.0.join("t.m4a");
    let mut r = tone(&p, 1.0);
    r.pause(true);
    std::thread::sleep(Duration::from_millis(120)); // a packet already on its way still arrives
    let held = r.seconds();
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(r.seconds(), held, "nothing is recorded while paused");
    r.pause(false);
    wait("more sound", || r.seconds() >= held + 0.5);
    assert!(r.tail(20).iter().any(|b| *b > 0.05));
    r.stop_now();
    assert!(r.ended());
    assert_eq!(r.trouble(), None);
    let secs = r.seconds();

    let w = wave(&p, || true).expect("the file can be read");
    assert!((w.seconds - secs).abs() < 0.2, "{} for {secs}", w.seconds);
    assert!((w.bars.len() as f64 - secs * BARS_PER_S).abs() < 12.0, "{} bars", w.bars.len());
    assert!(w.bars.iter().any(|b| *b > 0.3));
    assert!(wave(&p, || false).is_none(), "can be given up");
    let got = std::cell::Cell::new(0.0);
    lengths(&[p], |_, s| {
        got.set(s);
        true
    });
    assert!((got.get() - secs).abs() < 0.2);
}

#[test]
fn stopping_at_once_and_unwritable_places() {
    let d = Dir::new("edge");
    let p = d.0.join("no folder").join("t.m4a");
    let mut r = Recording::start(&p, Source::Tone);
    r.stop_now();
    assert_eq!(r.trouble(), Some(Trouble::File));
    assert!(!p.exists());
    let q = d.0.join("short.m4a");
    let mut r = Recording::start(&q, Source::Tone);
    r.stop_now();
    // Either a very short recording or no file, but never an empty one.
    assert!(!q.exists() || std::fs::metadata(&q).unwrap().len() > 0);
    assert!(wave(&d.0.join("not there.m4a"), || true).is_none());
}

#[test]
fn playing_without_sound() {
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    #[link(name = "winmm")]
    unsafe extern "system" {
        fn waveOutGetNumDevs() -> u32;
    }
    // Without a sound device, as on a build server, Windows makes a player whose time never goes on.
    // SAFETY: only asks.
    if unsafe { waveOutGetNumDevs() } == 0 {
        return;
    }
    let d = Dir::new("play");
    let p = d.0.join("t.m4a");
    tone(&p, 1.5).stop_now();
    // SAFETY: COM for this test's thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let Ok(pl) = Player::new() else { return }; // a PC without any sound device
    pl.mute(true);
    assert!(pl.open(&p));
    pl.seek(0.5);
    pl.play();
    wait("playing", || pl.time() > 0.7 || pl.ended());
    pl.pause();
    assert!(!pl.playing());
    pl.close();
    // The file is free again.
    wait("free", || rename(&p, "moved").is_ok());
}
