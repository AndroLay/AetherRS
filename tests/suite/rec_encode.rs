//! Screen recorder: sound alignment, and a real MP4 made from generated frames and a tone.
//! Nothing on the screen or from the sound devices is captured.

use aether_rs::features::capture::encode::{mix, Encoder, Lane, RATE};

#[test]
fn sound_lands_at_its_capture_time() {
    // 10 ms of sound captured at 100 ms, with nothing before or after it.
    let mut lanes = [Lane::default()];
    let (at, n) = (RATE / 10, RATE as usize / 100);
    lanes[0].push(Some(at), &vec![1000i16; n * 2]);
    let out = mix(&mut lanes, 0, RATE / 5);
    assert_eq!(out.len() as i64, RATE / 5 * 2);
    let first = out.iter().position(|&v| v != 0).unwrap() as i64 / 2;
    assert_eq!(first, at);
    assert_eq!(out.iter().filter(|&&v| v == 1000).count(), n * 2);

    // After a silent stretch was already written, new sound still lands in place.
    lanes[0].push(Some(RATE / 2), &vec![7i16; n * 2]);
    let out = mix(&mut lanes, RATE / 5, RATE);
    assert_eq!(out.iter().position(|&v| v == 7).unwrap() as i64 / 2, RATE / 2 - RATE / 5);
}

#[test]
fn packets_join_without_clicks_and_sources_mix() {
    let mut lanes = [Lane::default(), Lane::default()];
    // Timer jitter of a few samples between packets must not insert silence.
    lanes[0].push(Some(0), &[100i16; 960]);
    lanes[0].push(Some(490), &[100i16; 960]);
    lanes[1].push(Some(0), &[i16::MAX; 1920]);
    let out = mix(&mut lanes, 0, 960);
    assert!(out.iter().all(|&v| v == i16::MAX), "both sources add up and stay in range");
    assert!(mix(&mut lanes, 960, 960).is_empty());
}

#[test]
fn writes_a_playable_mp4_with_sound() {
    use windows::Win32::Media::MediaFoundation::{MFShutdown, MFStartup, MFSTARTUP_FULL, MF_VERSION};
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_FULL).expect("Media Foundation");
    }
    let path = std::env::temp_dir().join("aetherrs-rec-test.mp4");
    let _ = std::fs::remove_file(&path);
    let (w, h) = (640usize, 360usize);
    let mut e = Encoder::open(&path, w as i32, h as i32, true).expect("encoder");
    assert!(e.has_audio());
    let per_frame = RATE as usize / 30;
    for f in 0..60usize {
        let px: Vec<u8> = (0..w * h).flat_map(|i| [(i % w + f * 4) as u8, (i / w) as u8, 120, 255]).collect();
        assert!(e.video(&px, f as i64 * 10_000_000 / 30));
        let pcm: Vec<i16> = (f * per_frame..(f + 1) * per_frame)
            .flat_map(|i| [((i as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin() * 8000.0) as i16; 2])
            .collect();
        assert!(e.audio(&pcm));
    }
    assert!(e.finish());
    assert!(std::fs::metadata(&path).unwrap().len() > 10_000);
    unsafe {
        let _ = MFShutdown();
    }
}

/// Opens the system sound source but never starts it, so nothing is captured.
/// Needs a playback device: `cargo test --test rec_encode -- --ignored`.
#[test]
#[ignore]
fn windows_accepts_the_sound_format() {
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let m = aether_rs::features::capture::encode::Mixer::open(true, false);
    assert_eq!(m.missing, None);
    assert!(!m.is_empty());
}
