//! What rings when a time is over: a few tones that are calculated, so there are no sound files, or a WAV file of the user.

use std::sync::Mutex;
use windows::core::PCWSTR;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FLAGS, SND_LOOP, SND_MEMORY, SND_NODEFAULT, SND_SYNC};

/// Name in the registry and text in Clock.
pub const TONES: [(&str, &str); 6] = [("chime", "Chime"), ("bell", "Bell"), ("marimba", "Marimba"), ("digital", "Digital"), ("calm", "Calm"), ("none", "No sound")];
const RATE: u32 = 22_050;
/// A file longer than this is not a ringtone.
const LARGEST: u64 = 20 << 20;

/// The chosen tone: one of `TONES`, or the path of a WAV file.
pub fn chosen() -> String {
    crate::reg::get_string(crate::reg::OUR_KEY, "ClockTone").filter(|s| !s.is_empty()).unwrap_or_else(|| "chime".into())
}

pub fn choose(tone: &str) {
    let _ = crate::reg::set_string(crate::reg::OUR_KEY, "ClockTone", tone);
}

/// 0 to 100.
pub fn volume() -> u32 {
    crate::reg::get_dword(crate::reg::OUR_KEY, "ClockVolume").unwrap_or(70).min(100)
}

pub fn set_volume(v: u32) {
    let _ = crate::reg::set_dword(crate::reg::OUR_KEY, "ClockVolume", v.min(100));
}

/// One struck note: when (seconds), how high (Hz), how long it takes to fade, how softly it begins, and its overtones.
type Note = (f32, f32, f32, f32, &'static [(f32, f32)]);

fn notes(tone: &str) -> Option<(f32, Vec<Note>)> {
    const PURE: &[(f32, f32)] = &[(1.0, 1.0), (2.0, 0.22), (3.0, 0.08)];
    const BELL: &[(f32, f32)] = &[(1.0, 1.0), (2.76, 0.45), (5.4, 0.22), (0.5, 0.3)];
    const WOOD: &[(f32, f32)] = &[(1.0, 1.0), (3.93, 0.3), (9.2, 0.07)];
    const BEEP: &[(f32, f32)] = &[(1.0, 1.0), (3.0, 0.33), (5.0, 0.2)];
    let row = |at: &[f32], hz: &[f32], fade: f32, soft: f32, o: &'static [(f32, f32)]| at.iter().zip(hz).map(|(a, h)| (*a, *h, fade, soft, o)).collect::<Vec<Note>>();
    Some(match tone {
        "chime" => (2.4, row(&[0.0, 0.2, 0.4], &[880.0, 1108.7, 1318.5], 0.55, 0.004, PURE)),
        "bell" => (2.6, row(&[0.0, 0.95], &[659.3, 659.3], 0.7, 0.002, BELL)),
        "marimba" => (2.2, row(&[0.0, 0.13, 0.26, 0.39, 0.9, 1.03, 1.16, 1.29], &[523.3, 659.3, 784.0, 1046.5, 587.3, 740.0, 880.0, 1174.7], 0.16, 0.002, WOOD)),
        "digital" => (1.5, row(&[0.0, 0.14, 0.28, 0.42], &[1760.0; 4], 0.03, 0.002, BEEP)),
        "calm" => (4.2, row(&[0.0, 0.5, 1.0, 2.0], &[392.0, 493.9, 587.3, 784.0], 0.8, 0.22, PURE)),
        _ => {
            // The sounds of the desktop: a theme and what happened, "glass-in".
            let (theme, what) = tone.split_once('-')?;
            let (o, fade, soft): (&'static [(f32, f32)], f32, f32) = match theme {
                "glass" => (BELL, 0.28, 0.002),
                "wood" => (WOOD, 0.12, 0.002),
                "soft" => (PURE, 0.30, 0.03),
                _ => return None,
            };
            let hz: &[f32] = match what {
                "note" => &[784.0, 1174.7],
                "msg" => &[659.3, 987.8, 1318.5],
                "mail" => &[587.3, 880.0, 1174.7],
                "alert" => &[659.3, 784.0],
                "in" => &[523.3, 784.0],
                "out" => &[784.0, 523.3],
                "low" => &[523.3, 392.0],
                "snap" => &[1480.0, 987.8],
                "ok" => &[659.3, 987.8],
                "err" => &[330.0, 246.9],
                _ => return None,
            };
            let dur = if matches!(what, "snap" | "ok" | "err") {
                0.45
            } else if matches!(what, "alert" | "low" | "in" | "out") {
                0.65
            } else {
                1.1
            };
            (dur, row(&[0.0, 0.11, 0.24], hz, fade, soft, o))
        }
    })
}

/// Build a short, soft pitch-scaled volume tick WAV (macOS/Fluent pop style) for volume up/down feedback.
pub fn volume_tick_wav(vol_pct: i32, sound_vol: u32) -> Option<Vec<u8>> {
    if sound_vol == 0 || vol_pct <= 0 {
        return None;
    }
    let p = (vol_pct.clamp(1, 100) as f32) / 100.0;
    // Gentle ascending pitch from ~460 Hz (quiet) to ~740 Hz (loud), short 52 ms warm pop.
    let hz = 460.0 + 280.0 * p;
    let n = (RATE as f32 * 0.052) as usize;
    let mut s = vec![0f32; n];
    for (i, x) in s.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        let env = (t / 0.0025).min(1.0) * (-t / 0.011).exp();
        *x = env * ((std::f32::consts::TAU * hz * t).sin() + 0.22 * (std::f32::consts::TAU * hz * 2.0 * t).sin());
    }
    let tail = (RATE as usize / 200).min(n);
    for (i, x) in s[n - tail..].iter_mut().enumerate() {
        *x *= 1.0 - i as f32 / tail as f32;
    }
    let most = s.iter().fold(0.001f32, |m, x| m.max(x.abs()));
    let gain = gain(sound_vol.min(100)) * 0.42 * 32767.0 / most;
    let mut out = Vec::with_capacity(44 + n * 2);
    out.extend(b"RIFF");
    out.extend((36 + n as u32 * 2).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1, 0, 1, 0]);
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend([2, 0, 16, 0]);
    out.extend(b"data");
    out.extend((n as u32 * 2).to_le_bytes());
    out.extend(s.iter().flat_map(|x| ((x * gain) as i16).to_le_bytes()));
    Some(out)
}

/// Play a debounced soft feedback pop when volume is raised or lowered (never blocks UI thread).
pub fn play_volume_tick(vol_pct: i32, muted: bool, theme: &str, sound_vol: u32) {
    use std::sync::atomic::{AtomicU64, Ordering};
    if muted || vol_pct <= 0 || theme == "none" || sound_vol == 0 {
        return;
    }
    static LAST_TICK: AtomicU64 = AtomicU64::new(0);
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    let prev = LAST_TICK.load(Ordering::Relaxed);
    if now.saturating_sub(prev) < 60 {
        return;
    }
    LAST_TICK.store(now, Ordering::Relaxed);
    static VOL_BUF: Mutex<Option<Vec<u8>>> = Mutex::new(None);
    if let Some(buf) = volume_tick_wav(vol_pct, sound_vol) {
        let mut g = VOL_BUF.lock().unwrap_or_else(|e| e.into_inner());
        *g = Some(buf);
        if let Some(b) = g.as_ref() {
            play(b, SND_ASYNC);
        }
    }
}

/// Play a subtle desktop event sound ("in", "out", "snap", "ok", "err", "low") respecting theme & volume.
/// When the user keeps the default `"windows"` sound scheme, let Windows handle system sounds natively
/// instead of playing a duplicate synthetic chime.
pub fn play_event(theme: &str, what: &str, volume: u32) {
    if theme == "none" || theme == "windows" || volume == 0 {
        return;
    }
    let _ = desktop(theme, what, volume);
}

/// Sounds of the desktop: value of `[shell] sounds`, and text in Settings.
pub const THEMES: [(&str, &str); 5] = [("windows", "As in Windows"), ("glass", "Glass"), ("wood", "Wood"), ("soft", "Soft"), ("none", "No sound")];

/// Per-category notification sound options (`[shell] notifsound_<cat>`).
pub const NOTIF_SOUNDS: [(&str, &str); 9] = [
    ("default", "Follow theme"),
    ("windows", "Windows default"),
    ("glass-note", "Glass chime"),
    ("wood-note", "Wood tap"),
    ("soft-note", "Soft ping"),
    ("chime", "Bright chime"),
    ("bell", "Crystal bell"),
    ("marimba", "Marimba"),
    ("none", "Muted"),
];

/// Classify an incoming notification into one of the customizable sound categories.
pub fn classify_notif_category(app: &str, title: &str) -> &'static str {
    let hay = format!("{} {}", app.to_ascii_lowercase(), title.to_ascii_lowercase());
    if ["whatsapp", "telegram", "discord", "slack", "teams", "signal", "messenger", "chat", "message"]
        .iter()
        .any(|k| hay.contains(k))
    {
        "msg"
    } else if ["mail", "outlook", "thunderbird", "gmail", "calendar", "event", "reminder"]
        .iter()
        .any(|k| hay.contains(k))
    {
        "mail"
    } else if ["download", "update", "security", "defender", "battery", "alert", "warning"]
        .iter()
        .any(|k| hay.contains(k))
    {
        "alert"
    } else {
        "note"
    }
}

/// Resolve a notification sound into an in-memory volume-scaled WAV buffer without touching system volume.
pub fn build_notification_wav(choice: &str, custom_wav: &str, theme: &str, cat: &str, volume: u32, muted: bool) -> Option<Vec<u8>> {
    if muted || volume == 0 || choice == "none" || (choice == "default" && theme == "none") {
        return None;
    }
    if !custom_wav.trim().is_empty() && choice == "default" {
        let p = custom_wav.trim();
        let small = std::fs::metadata(p).is_ok_and(|m| m.len() <= LARGEST);
        if let Some(b) = small.then(|| std::fs::read(p).ok()).flatten().and_then(|b| quieter(b, volume)) {
            return Some(b);
        }
    }
    let resolved = if choice == "default" {
        if theme == "windows" {
            "windows".to_string()
        } else {
            format!("{theme}-{cat}")
        }
    } else {
        choice.to_string()
    };
    if resolved == "windows" {
        let win_wav = r"C:\Windows\Media\Windows Notify System Generic.wav";
        let small = std::fs::metadata(win_wav).is_ok_and(|m| m.len() <= LARGEST);
        if let Some(b) = small.then(|| std::fs::read(win_wav).ok()).flatten().and_then(|b| quieter(b, volume)) {
            return Some(b);
        }
        return wave("soft-note", volume);
    }
    wave(&resolved, volume).or_else(|| wave("glass-note", volume))
}

/// Preview or play a notification sound non-overlappingly via `RINGING` without modifying system volume.
pub fn play_notification(choice: &str, custom_wav: &str, theme: &str, cat: &str, volume: u32, muted: bool) -> bool {
    stop();
    let Some(buf) = build_notification_wav(choice, custom_wav, theme, cat, volume, muted) else {
        return false;
    };
    let mut r = RINGING.lock().unwrap_or_else(|e| e.into_inner());
    *r = Some(buf);
    if let Some(b) = &*r {
        play(b, SND_ASYNC);
        true
    } else {
        false
    }
}

/// The sound that Windows has for reminders. Nothing, if the person has taken it away.
pub fn windows_reminder() {
    use windows::Win32::Media::Audio::SND_ALIAS;
    // SAFETY: a fixed name of Windows.
    let _ = unsafe { PlaySoundW(windows::core::w!("Notification.Reminder"), None, SND_ALIAS | SND_NODEFAULT | SND_ASYNC) };
}

/// Plays a sound of the desktop: "note", "in" and "out" for the charger, "low" for the battery. false = the theme has
/// none, so the caller may use the one of Windows.
pub fn desktop(theme: &str, what: &str, volume: u32) -> bool {
    let name = format!("{theme}-{what}");
    if notes(&name).is_none() {
        return false;
    }
    aether_core::background::aside("tone", move || {
        if let Some(b) = wave(&name, volume) {
            play(&b, SND_SYNC);
        }
    });
    true
}

/// The tone as a WAV file in memory. None = silence.
pub fn wave(tone: &str, volume: u32) -> Option<Vec<u8>> {
    let (length, notes) = notes(tone)?;
    let n = (length * RATE as f32) as usize;
    let mut s = vec![0f32; n];
    for (at, hz, fade, soft, over) in notes {
        let from = (at * RATE as f32) as usize;
        let until = n.min(from + ((fade * 7.0 + soft) * RATE as f32) as usize);
        for (i, x) in s[from..until].iter_mut().enumerate() {
            let t = i as f32 / RATE as f32;
            let loud = (t / soft).min(1.0) * (-(t - soft).max(0.0) / fade).exp();
            *x += loud * over.iter().map(|(m, a)| a * (std::f32::consts::TAU * hz * m * t).sin()).sum::<f32>();
        }
    }
    // The end fades out, so that repeating it makes no click.
    let tail = (RATE as usize / 50).min(n);
    for (i, x) in s[n - tail..].iter_mut().enumerate() {
        *x *= 1.0 - i as f32 / tail as f32;
    }
    let most = s.iter().fold(0.001f32, |m, x| m.max(x.abs()));
    let gain = gain(volume) * 0.9 * 32767.0 / most;
    let mut out = Vec::with_capacity(44 + n * 2);
    out.extend(b"RIFF");
    out.extend((36 + n as u32 * 2).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1, 0, 1, 0]); // PCM, one channel
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend([2, 0, 16, 0]);
    out.extend(b"data");
    out.extend((n as u32 * 2).to_le_bytes());
    out.extend(s.iter().flat_map(|x| ((x * gain) as i16).to_le_bytes()));
    Some(out)
}

/// Ears hear in steps of ratio: half on the slider sounds about half as loud.
fn gain(volume: u32) -> f32 {
    (volume.min(100) as f32 / 100.0).powi(2)
}

/// Make a WAV file quieter. Kinds other than 16 bit stay as they are.
pub fn quieter(mut b: Vec<u8>, volume: u32) -> Option<Vec<u8>> {
    if b.len() < 44 || &b[..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return None;
    }
    let (mut at, mut plain) = (12usize, false);
    while at + 8 <= b.len() {
        let len = u32::from_le_bytes([b[at + 4], b[at + 5], b[at + 6], b[at + 7]]) as usize;
        let from = at + 8;
        let to = from.saturating_add(len).min(b.len());
        if &b[at..at + 4] == b"fmt " && to - from >= 16 {
            plain = b[from] == 1 && b[from + 1] == 0 && b[from + 14] == 16;
        } else if &b[at..at + 4] == b"data" {
            if plain {
                let g = gain(volume);
                for s in b[from..to].chunks_exact_mut(2) {
                    let x = (f32::from(i16::from_le_bytes([s[0], s[1]])) * g) as i16;
                    s.copy_from_slice(&x.to_le_bytes());
                }
            }
            return Some(b);
        }
        at = to + (len & 1);
    }
    None
}

fn sound(tone: &str, volume: u32) -> Option<Vec<u8>> {
    if volume == 0 {
        return None;
    }
    if !tone.contains('\\') {
        return wave(tone, volume);
    }
    let small = std::fs::metadata(tone).is_ok_and(|m| m.len() <= LARGEST);
    // A file that is gone or no WAV must not mean that nothing rings.
    small.then(|| std::fs::read(tone).ok()).flatten().and_then(|b| quieter(b, volume)).or_else(|| wave("chime", volume))
}

fn play(b: &[u8], how: SND_FLAGS) {
    // SAFETY: with SND_MEMORY the pointer is a whole WAV file; the callers keep it as long as it plays.
    let _ = unsafe { PlaySoundW(PCWSTR(b.as_ptr().cast()), None, SND_MEMORY | SND_NODEFAULT | how) };
}

/// The chosen tone once, without waiting for it.
pub fn once() {
    let (tone, v) = (chosen(), volume());
    aether_core::background::aside("tone", move || {
        if let Some(b) = sound(&tone, v) {
            play(&b, SND_SYNC);
        }
    });
}

/// What is ringing. Windows reads it from here until `stop`.
static RINGING: Mutex<Option<Vec<u8>>> = Mutex::new(None);

/// Ring until `stop`, or play once to try it.
pub fn ring(again_and_again: bool) {
    stop();
    let mut r = RINGING.lock().unwrap_or_else(|e| e.into_inner());
    *r = sound(&chosen(), volume());
    if let Some(b) = &*r {
        play(b, if again_and_again { SND_ASYNC | SND_LOOP } else { SND_ASYNC });
    }
}

pub fn stop() {
    let mut r = RINGING.lock().unwrap_or_else(|e| e.into_inner());
    if r.is_some() {
        // SAFETY: no sound = stop; after that nobody reads the memory any more.
        let _ = unsafe { PlaySoundW(PCWSTR::null(), None, SND_FLAGS(0)) };
        *r = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loudest(b: &[u8]) -> i32 {
        b[44..].chunks_exact(2).map(|s| i32::from(i16::from_le_bytes([s[0], s[1]])).abs()).max().unwrap_or(0)
    }

    #[test]
    fn tones_are_whole_files_and_follow_the_volume() {
        for (t, _) in TONES {
            let Some(b) = wave(t, 100) else {
                assert_eq!(t, "none");
                continue;
            };
            assert_eq!(b.len(), 8 + u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize, "{t}");
            assert!(loudest(&b) > 28_000, "{t}: {}", loudest(&b));
            assert!((loudest(&wave(t, 50).unwrap()) - loudest(&b) / 4).abs() < 20);
            // Quiet at both ends: no click when it repeats.
            assert!(loudest(&b[..48]) < 900 && loudest(&[&b[..44], &b[b.len() - 4..]].concat()) < 400, "{t}");
        }
    }

    #[test]
    fn own_files_are_made_quieter_and_others_refused() {
        let b = wave("bell", 100).unwrap();
        assert!(loudest(&quieter(b.clone(), 50).unwrap()) < loudest(&b) / 3);
        assert!(quieter(b"ID3 this is an mp3 and long enough to have a header of its own".to_vec(), 50).is_none());
        let mut cut = b;
        cut.truncate(50);
        assert!(quieter(cut, 50).is_some());
    }

    #[test]
    fn notification_category_and_volume_preview_respect_mute_and_scale() {
        assert_eq!(classify_notif_category("Discord", "New DM"), "msg");
        assert_eq!(classify_notif_category("Outlook", "Meeting in 10m"), "mail");
        assert_eq!(classify_notif_category("Chrome", "Download complete"), "alert");
        assert_eq!(classify_notif_category("System", "Connected"), "note");
        assert!(build_notification_wav("default", "", "glass", "msg", 80, true).is_none());
        assert!(build_notification_wav("none", "", "glass", "msg", 80, false).is_none());
        assert!(build_notification_wav("default", "", "glass", "msg", 0, false).is_none());
        let loud = build_notification_wav("default", "", "glass", "msg", 100, false).unwrap();
        let half = build_notification_wav("default", "", "glass", "msg", 50, false).unwrap();
        assert!(loudest(&half) < loudest(&loud) / 3);
    }
}
