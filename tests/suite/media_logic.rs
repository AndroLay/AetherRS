//! Media Player helpers: time text, SRT/WebVTT cues, and playlist entries.

use std::path::Path;

use aether_rs::media::extras::{active_subtitle, active_subtitles_joined, parse_m3u_str, parse_subtitles};
use aether_rs::media::meta::clock;

#[test]
fn clock_shows_minutes_and_hours() {
    assert_eq!(clock(0.0), "0:00");
    assert_eq!(clock(59.9), "0:59");
    assert_eq!(clock(61.0), "1:01");
    assert_eq!(clock(3599.0), "59:59");
    assert_eq!(clock(3723.0), "1:02:03");
}

#[test]
fn clock_survives_bad_durations() {
    assert_eq!(clock(f64::NAN), "0:00");
    assert_eq!(clock(f64::INFINITY), "0:00");
    assert_eq!(clock(-5.0), "0:00");
}

#[test]
fn srt_cues_are_parsed_sorted_and_cleaned() {
    let raw = "\u{FEFF}2\r\n00:01:00,000 --> 00:01:01,000\r\nSecond\r\nline\r\n\r\n\
               1\n00:00:01,000 --> 00:00:02,500\n<i>Hello</i> there\n\n\
               3\n00:00:05,000 --> 00:00:04,000\nBackwards, skipped\n";
    let cues = parse_subtitles(raw);
    assert_eq!(cues.len(), 2);
    assert_eq!(cues[0].start, 1.0);
    assert_eq!(cues[0].end, 2.5);
    assert_eq!(cues[0].text, "Hello there");
    assert_eq!(cues[1].start, 60.0);
    assert_eq!(cues[1].text, "Second\nline");
}

#[test]
fn webvtt_short_times_and_settings_are_read() {
    let raw = "WEBVTT\n\nNOTE made by a tool\n\nintro\n00:05.000 --> 00:06.500 align:start\nVTT line\n";
    let cues = parse_subtitles(raw);
    assert_eq!(cues.len(), 1);
    assert_eq!(cues[0].start, 5.0);
    assert_eq!(cues[0].end, 6.5);
    assert_eq!(cues[0].text, "VTT line");
}

#[test]
fn garbage_subtitle_text_gives_no_cues() {
    assert!(parse_subtitles("").is_empty());
    assert!(parse_subtitles("just some text\n\nmore text").is_empty());
    assert!(parse_subtitles("1\n00:00:01,000 --> 00:00:01,000\nzero length\n").is_empty());
}

#[test]
fn active_cue_follows_playback_time() {
    let cues = parse_subtitles("1\n00:00:01,000 --> 00:00:03,000\nA\n\n2\n00:00:02,000 --> 00:00:04,000\nB\n");
    assert_eq!(active_subtitle(&cues, 0.5), None);
    assert_eq!(active_subtitle(&cues, 1.5), Some("A"));
    assert_eq!(active_subtitles_joined(&cues, 2.5).as_deref(), Some("A\nB"));
    assert_eq!(active_subtitles_joined(&cues, 3.5).as_deref(), Some("B"));
    assert_eq!(active_subtitles_joined(&cues, 9.0), None);
}

#[test]
fn playlist_keeps_urls_and_resolves_relative_paths() {
    let raw = "\u{FEFF}#EXTM3U\n#EXTINF:123,Title\nC:\\Music\\a.mp3\n\nhttps://example.com/live.m3u8\n  clip.mp4  \n";
    let items = parse_m3u_str(raw, Path::new(r"D:\Videos"));
    assert_eq!(items.len(), 3);
    assert_eq!(items[0], r"C:\Music\a.mp3");
    assert_eq!(items[1], "https://example.com/live.m3u8");
    assert!(items[2].ends_with("clip.mp4"));
    assert!(items[2].starts_with(r"D:\Videos"));
}

#[test]
fn bar_fades_after_idle_while_playing_and_paused() {
    use aether_rs::media::{fade_due, FADE_AFTER_SECS, FADE_PAUSED_AFTER_SECS};
    assert_eq!(FADE_AFTER_SECS, 1.5);
    assert_eq!(FADE_PAUSED_AFTER_SECS, 3.0);
    assert!(!fade_due(1.4, true, false));
    assert!(fade_due(1.5, true, false));
    assert!(!fade_due(2.9, false, false), "paused video keeps its bar briefly");
    assert!(fade_due(3.0, false, false), "paused video fades its HUD after idle for clean screenshots");
    assert!(!fade_due(10.0, true, true), "open popup or pointer over bar holds it while playing");
    assert!(!fade_due(10.0, false, true), "open popup or pointer over bar holds it while paused");
}

#[test]
fn seek_bar_maps_pointer_to_fraction_and_clamps() {
    use aether_rs::media::Player;
    use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
    let track = D2D_RECT_F { left: 100.0, top: 0.0, right: 300.0, bottom: 16.0 };
    assert_eq!(Player::frac(&track, 200.0), 0.5);
    assert_eq!(Player::frac(&track, 50.0), 0.0);
    assert_eq!(Player::frac(&track, 400.0), 1.0);
}

#[test]
fn recent_list_moves_dedupes_and_caps() {
    use aether_rs::media::recent::{add, existing, parse, save_to, load_from, MAX_RECENT};
    let mut list = Vec::new();
    for i in 0..10 {
        add(&mut list, &format!(r"C:\Videos\clip{i}.mp4"));
    }
    assert_eq!(list.len(), MAX_RECENT);
    assert_eq!(list[0], r"C:\Videos\clip9.mp4");
    add(&mut list, r"c:\videos\CLIP5.mp4");
    assert_eq!(list[0], r"c:\videos\CLIP5.mp4");
    assert_eq!(list.iter().filter(|p| p.eq_ignore_ascii_case(r"C:\Videos\clip5.mp4")).count(), 1);
    assert_eq!(parse("a.mp4\r\n\r\n b.mp4 \n"), vec!["a.mp4".to_string(), "b.mp4".to_string()]);
    let kept = existing(&["x.mp4".to_string(), "gone.mp4".to_string()], |p| p == "x.mp4");
    assert_eq!(kept, vec!["x.mp4".to_string()]);

    let dir = std::env::temp_dir().join(format!("aether-recent-{}", std::process::id()));
    let file = dir.join("recent.txt");
    assert!(load_from(&file).is_empty(), "missing file reads as empty");
    save_to(&file, &list).expect("save recent list");
    assert_eq!(load_from(&file), list);
    let _ = std::fs::remove_dir_all(&dir);
}
