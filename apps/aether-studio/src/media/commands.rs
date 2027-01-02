//! What can be done in Media Player. Buttons, menus, keys, the taskbar and the media controls all end up here.

use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use super::steady;
use super::{dialogs, load_queue, Aspect, Hit, Player, SPEEDS};
use super::menus::menu;
use super::win::*;

pub(super) const C_OPEN_FILE: u32 = 1;
pub(super) const C_OPEN_FOLDER: u32 = 2;
pub(super) const C_PLAY_PAUSE: u32 = 3;
pub(super) const C_PREV: u32 = 4;
pub(super) const C_NEXT: u32 = 5;
pub(super) const C_STOP: u32 = 6;
pub(super) const C_SHUFFLE: u32 = 7;
pub(super) const C_REPEAT: u32 = 8;
pub(super) const C_MUTE: u32 = 9;
pub(super) const C_VOL_UP: u32 = 10;
pub(super) const C_VOL_DOWN: u32 = 11;
pub(super) const C_FULL: u32 = 12;
pub(super) const C_ESC: u32 = 13;
pub(super) const C_QUEUE: u32 = 14;
pub(super) const C_FWD: u32 = 15;
pub(super) const C_BACK: u32 = 16;
pub(super) const C_SHOW_FOLDER: u32 = 17;
pub(super) const C_PROPS: u32 = 18;
pub(super) const C_CLOSE: u32 = 19;
pub(super) const C_CLEAR: u32 = 20;
pub(super) const C_PLAY: u32 = 21;
pub(super) const C_PAUSE: u32 = 22;
pub(super) const C_LIBRARY: u32 = 23;
pub(super) const C_MINI: u32 = 24;
pub(super) const C_LOAD_SUB: u32 = 25;
pub(super) const C_TOGGLE_SUB: u32 = 26;
pub(super) const C_SAVE_M3U: u32 = 27;
pub(super) const C_ASPECT_CYCLE: u32 = 28;
pub(super) const C_SLOWER: u32 = 29;
pub(super) const C_FASTER: u32 = 30;
pub(super) const C_STEP: u32 = 31;
pub(super) const C_STEP_BACK: u32 = 32;
pub(super) const C_NEXT_AUDIO: u32 = 33;
pub(super) const C_NORMAL: u32 = 34;
pub(super) const C_RESUME: u32 = 35;
pub(super) const C_CLEAR_RECENT: u32 = 36;
pub(super) const C_ALWAYS_TOP: u32 = 37;
pub(super) const C_COPY_FRAME: u32 = 38;
pub(super) const C_SNAPSHOT: u32 = 39;
pub(super) const C_LOOP_A: u32 = 40;
pub(super) const C_LOOP_B: u32 = 41;
pub(super) const C_LOOP_CLEAR: u32 = 42;
pub(super) const C_SUB_EARLIER: u32 = 43;
pub(super) const C_SUB_LATER: u32 = 44;
pub(super) const C_SUB_SYNC_RESET: u32 = 45;
pub(super) const C_ASPECT_BASE: u32 = 120;

/// Files opened lately.
pub(super) const C_RECENT: u32 = 500;

/// Audio track menu: base + stream number.
pub(super) const C_AUDIO: u32 = 400;
pub(super) const C_LIB_PLAY: u32 = 220;
pub(super) const C_LIB_NEXT: u32 = 221;
pub(super) const C_LIB_ADD: u32 = 222;
pub(super) const C_LIB_FOLDER: u32 = 223;
pub(super) const THB_PREV: u32 = 901;
pub(super) const THB_PLAY: u32 = 902;
pub(super) const THB_NEXT: u32 = 903;
pub(super) const C_SPEED: u32 = 100;
pub(super) const C_ROW_PLAY: u32 = 200;
pub(super) const C_ROW_NEXT: u32 = 201;
pub(super) const C_ROW_REMOVE: u32 = 202;
pub(super) const C_ROW_FOLDER: u32 = 203;
pub(super) const C_ROW_PROPS: u32 = 204;
pub(super) const C_SEEK_PCT: u32 = 300;

pub(super) fn command(h: HWND, id: u32) {
    with(|p| {
        if p.why == steady::NOBODY {
            p.stops_by(id, "button or menu");
        }
    });
    match id {
        C_OPEN_FILE => {
            let files = dialogs::open_files(h);
            if !files.is_empty() {
                open_paths(files, false);
            }
        }
        C_OPEN_FOLDER => {
            if let Some(dir) = dialogs::open_folder(h) {
                open_paths(vec![dir], false);
            }
        }
        C_FULL => {
            let full = with(|p| p.full).unwrap_or(false);
            set_full(h, !full);
        }
        C_MINI => {
            let mini = with(|p| p.mini).unwrap_or(false);
            set_mini(h, !mini);
        }
        C_ALWAYS_TOP => {
            let is_top = (unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0) != 0;
            let after = if is_top { HWND_NOTOPMOST } else { HWND_TOPMOST };
            let _ = unsafe { SetWindowPos(h, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
            with(|p| p.say(if is_top { "Always on top: Off" } else { "Always on top: On" }));
        }
        C_COPY_FRAME => {
            let frame = with(|p| p.gpu.read_current_frame_bgra()).flatten();
            if let Some((bgra, w, hh)) = frame {
                if copy_bgra_to_clipboard(h, &bgra, w, hh) {
                    with(|p| p.say("Frame copied to clipboard"));
                } else {
                    with(|p| p.say("Could not copy frame"));
                }
            } else {
                with(|p| p.say("No video frame available"));
            }
        }
        C_SNAPSHOT => {
            let frame = with(|p| p.gpu.read_current_frame_bgra()).flatten();
            if let Some((bgra, w, hh)) = frame {
                let copied = copy_bgra_to_clipboard(h, &bgra, w, hh);
                match save_snapshot_png(&bgra, w, hh) {
                    Ok(path) => {
                        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "snapshot.png".into());
                        let msg = if copied {
                            format!("Saved {name} + copied")
                        } else {
                            format!("Saved {name}")
                        };
                        with(|p| p.say(msg));
                    }
                    Err(e) => {
                        with(|p| p.say(if copied { "Copied frame (file save failed)".to_string() } else { e }));
                    }
                }
            } else {
                with(|p| p.say("No video frame available"));
            }
        }
        C_LOAD_SUB => {
            if let Some(sub_path) = dialogs::open_subtitle(h) {
                if let Ok(raw) = std::fs::read_to_string(&sub_path) {
                    let cues = super::extras::parse_subtitles(&raw);
                    let n = cues.len();
                    with(|p| {
                        p.subs = cues;
                        p.subs_on = true;
                        p.sub_offset = 0.0;
                        p.say(if n > 0 { format!("Loaded {n} subtitle cues") } else { "No subtitles found in file".into() });
                        p.redraw();
                    });
                }
            }
        }
        C_SAVE_M3U => {
            let items = with(|p| p.queue.clone()).unwrap_or_default();
            if !items.is_empty() {
                if let Some(dst) = dialogs::save_playlist(h) {
                    let ok = super::extras::save_m3u(std::path::Path::new(&dst), &items).is_ok();
                    with(|p| p.say(if ok { "Playlist saved" } else { "Could not save playlist" }));
                }
            }
        }
        C_ESC => {
            if with(|p| p.full).unwrap_or(false) {
                set_full(h, false);
            } else if with(|p| p.mini).unwrap_or(false) {
                set_mini(h, false);
            } else {
                with(|p| {
                    if p.queue_open || p.lib_open {
                        p.queue_open = false;
                        p.lib_open = false;
                        p.redraw();
                    }
                });
            }
        }
        C_SHOW_FOLDER => {
            if let Some(c) = with(|p| p.current().map(str::to_string)).flatten() {
                dialogs::show_in_folder(&c);
            }
        }
        C_PROPS => {
            if let Some(c) = with(|p| p.current().map(str::to_string)).flatten() {
                dialogs::properties(h, &c);
            }
        }
        C_CLOSE => {
            // SAFETY: posts to our own window.
            unsafe {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        _ => {
            with(|p| player_command(p, id));
        }
    }
}

/// Commands that need no modal UI.
pub(super) fn player_command(p: &mut Player, id: u32) {
    match id {
        C_PLAY_PAUSE => p.toggle_play(),
        C_PLAY => p.play(),
        C_PAUSE => p.pause(),
        C_STOP => p.stop(),
        C_PREV => p.prev(),
        C_NEXT => p.next(true),
        C_SHUFFLE => p.toggle_shuffle(),
        C_REPEAT => p.cycle_repeat(),
        C_MUTE => p.toggle_mute(),
        C_VOL_UP => {
            let v = if p.muted { p.volume } else { p.volume + 0.05 };
            p.set_volume(v, true);
        }
        C_VOL_DOWN => {
            let v = p.volume - 0.05;
            p.set_volume(v, true);
        }
        C_QUEUE => {
            p.queue_open = !p.queue_open;
            if p.queue_open {
                p.lib_open = false;
                p.reveal_current();
            }
            p.poke();
            p.redraw();
        }
        C_LIBRARY => {
            p.lib_open = !p.lib_open;
            if p.lib_open {
                p.queue_open = false;
                if p.lib_items.is_empty() {
                    p.lib_items = super::extras::scan_library();
                }
            }
            p.poke();
            p.redraw();
        }
        C_TOGGLE_SUB => {
            p.subs_on = !p.subs_on;
            p.say(if p.subs_on { "Subtitles: on" } else { "Subtitles: off" });
            p.redraw();
        }
        C_SUB_EARLIER | C_SUB_LATER => {
            let delta = if id == C_SUB_EARLIER { -0.5 } else { 0.5 };
            p.sub_offset = ((p.sub_offset + delta) * 10.0).round() / 10.0;
            p.say(format!("Subtitle sync: {:+.1}s", p.sub_offset));
            p.redraw();
        }
        C_SUB_SYNC_RESET => {
            p.sub_offset = 0.0;
            p.say("Subtitle sync: 0.0s");
            p.redraw();
        }
        C_LOOP_A => {
            let t = p.time();
            p.loop_a = Some(t);
            if p.loop_b.is_some_and(|b| b <= t + 0.25) {
                p.loop_b = None;
            }
            p.say(format!("Loop A set at {}", super::meta::clock(t)));
            p.redraw();
        }
        C_LOOP_B => {
            let t = p.time();
            if p.loop_a.is_none() {
                p.loop_a = Some(0.0);
            }
            p.loop_b = Some(t);
            let a = p.loop_a.unwrap_or(0.0);
            p.say(format!("A-B Loop: {} – {}", super::meta::clock(a.min(t)), super::meta::clock(a.max(t))));
            p.redraw();
        }
        C_LOOP_CLEAR => {
            p.loop_a = None;
            p.loop_b = None;
            p.say("A-B Loop cleared");
            p.redraw();
        }
        C_SLOWER | C_FASTER => {
            let r = (p.rate + if id == C_FASTER { 0.1 } else { -0.1 }).clamp(0.25, 2.0);
            p.set_rate((r * 100.0).round() / 100.0);
        }
        C_NORMAL => p.set_rate(1.0),
        C_STEP | C_STEP_BACK if p.video_mode() => {
            if p.playing {
                p.toggle_play();
            }
            if p.eng.as_ref().is_some_and(|e| e.step(id == C_STEP)) {
                p.want_frame();
            }
        }
        C_NEXT_AUDIO => {
            let t = p.audio_tracks();
            let at = t.iter().position(|t| t.2).unwrap_or(0);
            if t.len() > 1 {
                let (i, name, _) = t[(at + 1) % t.len()].clone();
                let ok = p.select_audio(i);
                p.say(if ok { format!("Audio: {name}") } else { "This audio track can't be played".to_string() });
            }
        }
        C_RESUME => {
            if let Some((list, idx, t)) = load_queue() {
                p.pending_seek = Some(t);
                p.set_queue(list, idx, true);
            }
        }
        C_ASPECT_CYCLE => {
            p.aspect = p.aspect.next();
            p.say(format!("Aspect: {}", p.aspect.label()));
            p.redraw();
        }
        x if (C_AUDIO..C_AUDIO + 64).contains(&x) => {
            let name = p.audio_tracks().into_iter().find(|t| t.0 == x - C_AUDIO).map(|t| t.1).unwrap_or_default();
            let ok = p.select_audio(x - C_AUDIO);
            p.say(if ok { format!("Audio: {name}") } else { "This audio track can't be played".to_string() });
            p.redraw();
        }
        x if (C_ASPECT_BASE..C_ASPECT_BASE + 4).contains(&x) => {
            p.aspect = match x - C_ASPECT_BASE {
                0 => Aspect::Fit,
                1 => Aspect::Fill,
                2 => Aspect::Wide16x9,
                _ => Aspect::Std4x3,
            };
            p.say(format!("Aspect: {}", p.aspect.label()));
            p.redraw();
        }
        C_FWD => p.seek_by(10.0),
        C_BACK => p.seek_by(-10.0),
        C_CLEAR => p.clear(),
        x if (C_SPEED..C_SPEED + SPEEDS.len() as u32).contains(&x) => p.set_rate(SPEEDS[(x - C_SPEED) as usize]),
        x if (C_SEEK_PCT..C_SEEK_PCT + 10).contains(&x) => {
            let d = p.duration();
            p.seek_to(d * (x - C_SEEK_PCT) as f64 / 10.0);
        }
        _ => {}
    }
}

pub(super) fn activate(h: HWND, hit: Hit) {
    match hit {
        Hit::Shuffle => command(h, C_SHUFFLE),
        Hit::Prev => command(h, C_PREV),
        Hit::Play => command(h, C_PLAY_PAUSE),
        Hit::Next => command(h, C_NEXT),
        Hit::Repeat => command(h, C_REPEAT),
        Hit::Mute => command(h, C_MUTE),
        Hit::Queue => command(h, C_QUEUE),
        Hit::Full => command(h, C_FULL),
        Hit::OpenFile => command(h, C_OPEN_FILE),
        Hit::OpenFolder => command(h, C_OPEN_FOLDER),
        Hit::Recent(i) => {
            if let Some(path) = with(|p| p.recent.get(i).cloned()).flatten() {
                open_paths(vec![path], false);
            }
        }
        Hit::ClearRecent => {
            super::recent::clear();
            with(|p| {
                p.recent.clear();
                p.redraw();
            });
        }
        Hit::QueueClear => command(h, C_CLEAR),
        Hit::CapMin => {
            let _ = unsafe { ShowWindow(h, SW_MINIMIZE) };
        }
        Hit::CapMax => {
            let zoomed = unsafe { IsZoomed(h) }.as_bool();
            let _ = unsafe { ShowWindow(h, if zoomed { SW_RESTORE } else { SW_MAXIMIZE }) };
        }
        Hit::CapClose => {
            let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        Hit::Row(i) => {
            with(|p| {
                if i < p.queue.len() {
                    p.pos = i;
                    p.load(true);
                }
            });
        }
        Hit::QueueDel(i) => {
            with(|p| p.remove(i));
        }
        Hit::LibRow(i) => {
            let picked = with(|p| p.lib_items.get(i).cloned()).flatten();
            if let Some(path) = picked {
                open_paths(vec![path], false);
            }
        }
        Hit::LibAdd(i) => {
            let picked = with(|p| p.lib_items.get(i).cloned()).flatten();
            if let Some(path) = picked {
                open_paths(vec![path], true);
            }
        }
        Hit::LibFilter(f) => {
            with(|p| {
                p.lib_filter = f;
                p.lib_scroll = 0.0;
                p.redraw();
            });
        }
        Hit::LibTab(tab) => {
            with(|p| {
                p.lib_tab = tab;
                p.lib_scroll = 0.0;
                p.redraw();
            });
        }
        Hit::LibAddFolder => {
            if let Some(dir) = dialogs::open_folder(h) {
                with(|p| p.add_library_folder(dir));
            }
        }
        Hit::LibRefresh => {
            with(|p| p.refresh_library());
        }
        Hit::BackToLibrary => {
            with(|p| p.back_to_library());
        }
        Hit::ResumeLast => command(h, C_RESUME),
        Hit::More => {
            let r = with(|p| p.hits.iter().rev().find(|(_, x)| *x == Hit::More).map(|(r, _)| *r)).flatten();
            if let Some(r) = r {
                let mut pt = POINT { x: r.left as i32, y: r.top as i32 };
                // SAFETY: local point, our window.
                unsafe {
                    let _ = ClientToScreen(h, &mut pt);
                }
                menu(h, pt, None, true);
            }
        }
        Hit::Seek | Hit::Volume | Hit::Content => {}
    }
}

pub(super) fn key_cmd(vk: u16, ctrl: bool, shift: bool, alt: bool) -> Option<u32> {
    let k = VIRTUAL_KEY(vk);
    Some(match k {
        VK_RETURN if alt => C_FULL,
        VK_LEFT if alt => C_SUB_EARLIER,
        VK_RIGHT if alt => C_SUB_LATER,
        VIRTUAL_KEY(0x30) if alt => C_SUB_SYNC_RESET,
        VK_SPACE => C_PLAY_PAUSE,
        VK_P if ctrl && shift => C_MINI,
        VK_P if ctrl => C_PLAY_PAUSE,
        VK_K if !ctrl => C_PLAY_PAUSE,
        VK_S if ctrl => C_STOP,
        VK_S if !ctrl && !alt => C_SNAPSHOT,
        VK_B if ctrl => C_PREV,
        VK_F if ctrl => C_NEXT,
        VK_LEFT if ctrl => C_PREV,
        VK_RIGHT if ctrl => C_NEXT,
        VK_L if ctrl => C_LIBRARY,
        VK_LEFT | VK_J => C_BACK,
        VK_RIGHT | VK_L => C_FWD,
        VK_UP => C_VOL_UP,
        VK_DOWN => C_VOL_DOWN,
        VK_M if ctrl => C_MINI,
        VK_M if !ctrl => C_MUTE,
        VK_U if ctrl => C_TOGGLE_SUB,
        VK_H if ctrl => C_SHUFFLE,
        VK_T if ctrl => C_REPEAT,
        VK_Q if ctrl => C_QUEUE,
        VK_O if ctrl && shift => C_OPEN_FOLDER,
        VK_O if ctrl => C_OPEN_FILE,
        VK_W if ctrl => C_CLOSE,
        VK_F11 => C_FULL,
        VK_F if !ctrl => C_FULL,
        // The keys of mpv, for those who know them.
        VK_A if !ctrl => C_NEXT_AUDIO,
        VK_C if ctrl && shift => C_COPY_FRAME,
        VK_C if !ctrl => C_ASPECT_CYCLE,
        VK_V if !ctrl => C_TOGGLE_SUB,
        VK_Q => C_CLOSE,
        VK_OEM_4 if shift => C_LOOP_A,
        VK_OEM_6 if shift => C_LOOP_B,
        VK_OEM_5 => C_LOOP_CLEAR,
        VK_OEM_4 => C_SLOWER,
        VK_OEM_6 => C_FASTER,
        VK_BACK => C_NORMAL,
        VK_OEM_COMMA if shift => C_PREV,
        VK_OEM_PERIOD if shift => C_NEXT,
        VK_OEM_COMMA => C_STEP_BACK,
        VK_OEM_PERIOD => C_STEP,
        VK_ESCAPE => C_ESC,
        VK_HOME => C_SEEK_PCT,
        VK_MEDIA_PLAY_PAUSE => C_PLAY_PAUSE,
        VK_MEDIA_NEXT_TRACK => C_NEXT,
        VK_MEDIA_PREV_TRACK => C_PREV,
        VK_MEDIA_STOP => C_STOP,
        _ if !ctrl && (0x30..=0x39).contains(&vk) => C_SEEK_PCT + (vk - 0x30) as u32,
        _ if !ctrl && (VK_NUMPAD0.0..=VK_NUMPAD9.0).contains(&vk) => C_SEEK_PCT + (vk - VK_NUMPAD0.0) as u32,
        _ => return None,
    })
}

/// Transport command from a media key or the media controls of Windows. One press can arrive through three ways
/// (`src`); it counts once.
pub(super) fn transport(h: HWND, id: u32, src: u32) {
    let again = with(|p| {
        p.stops_by(id, if src != steady::CONTROLS { "media key" } else { "Windows media controls" });
        p.last_press.again(id, src, std::time::Instant::now())
    });
    if again == Some(true) {
        return;
    }
    command(h, id);
}
