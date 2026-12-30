//! Windows' record of its own night light (aether-shell-rt/src/nightlight/state.rs): read and switched off without a registry.
use aether_rs::shell::nightlight::{win_night, win_night_off, WinNight};

const HEAD: [u8; 15] = [0x43, 0x42, 1, 0, 0x0A, 2, 1, 0, 0x2A, 6, 0xB8, 0xA6, 0xE0, 0xD7, 6];
const REST: [u8; 15] = [0xD0, 0x0A, 2, 0xC6, 0x14, 0x81, 0x88, 0x82, 0xA9, 0xD1, 0x81, 0xDD, 0xEE, 1, 0];

fn record(on: bool, len: u8) -> Vec<u8> {
    let mut v = HEAD.to_vec();
    v.extend([0x2A, 0x2B, 0x0E, len, 0x43, 0x42, 1, 0]);
    if on {
        v.extend([0x10, 0]);
    }
    v.extend(REST);
    v.extend([0, 0, 0]);
    v
}

#[test]
fn on_off_and_damaged_records_are_told_apart() {
    assert_eq!(win_night(&record(true, 21)), Some(WinNight::On));
    assert_eq!(win_night(&record(false, 19)), Some(WinNight::Off));
    // As an early AetherRS wrote it: only the length was changed.
    assert_eq!(win_night(&record(true, 19)), Some(WinNight::Broken));
    assert_eq!(win_night(&[]), None);
    assert_eq!(win_night(&[7; 60]), None);
}

#[test]
fn switching_off_leaves_a_record_that_fits() {
    let now = 1_798_100_000;
    for was in [record(true, 21), record(true, 19)] {
        let off = win_night_off(&was, now).unwrap();
        assert_eq!(win_night(&off), Some(WinNight::Off));
        let t = off[10..15].iter().enumerate().fold(0u64, |t, (i, b)| t | u64::from(b & 0x7F) << (7 * i));
        assert_eq!(t, u64::from(now));
        assert_eq!(off[19..], record(false, 19)[19..]);
        assert_eq!(win_night_off(&off, now), None, "nothing more to do");
    }
}
