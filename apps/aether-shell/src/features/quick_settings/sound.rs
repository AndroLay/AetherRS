//! The sound page: which device plays, the volume of every program, and the microphone.

use std::rc::Rc;
use windows::Win32::Media::Audio::{
    IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume,
    MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::Interface;
use aether_core::few::SortFew;
use aether_shell_core::devices::audio_devices::{inputs, mic_level, mute_mic, outputs, set_default_audio_device, set_mic_level, Device};
use aether_shell_rt::drawing::{RT, TF_BS, TF_GLYPH, TF_GLYPH_SM, TF_S, TF_SUB, TF_XS, fill_rr, glyph, rf, rgba, text};
use aether_shell_rt::prelude::*;
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::{s, sf};
use crate::features::panel_area::{pan_down, pan_hit};
use crate::features::panel_area::ids::PAN_HOV;
use super::{repaint, with};
use super::pages::*;
use super::parts::*;

/// Of the ids of devices, the last ones are microphones; of the ids of programs, the last one is the microphone.
const MIC_DEV: usize = 6;
const MIC_DEVS: usize = 4;
const MIC_ROW: i32 = 15;

#[derive(Clone)]
struct AppSession {
    pids: Vec<u32>,
    exe_path: String,
    name: String,
    vol: f32,
    muted: bool,
    is_system: bool,
    active: bool,
    peak: f32,
}

/// What was read when the page was opened, or after a change. Drawing holds on to it instead of to the state.
#[derive(Clone, Default)]
pub struct Sound {
    devs: Vec<Device>,
    apps: Vec<AppSession>,
    mics: Vec<Device>,
    /// Its level and whether it is muted.
    mic: Option<(f32, bool)>,
}

fn lists() -> Rc<Sound> {
    with(|s| s.sound.get_or_insert_with(Rc::default).clone())
}

fn exe_friendly_name(exe_path: &str) -> Option<String> {
    ["FileDescription", "ProductName"]
        .iter()
        .filter_map(|field| aether_core::pe_info::version_field(exe_path, field))
        .find(|s| !s.eq_ignore_ascii_case("application") && !s.contains("Operating System"))
}

fn proc_info_for_pid(pid: u32, session_display: &str) -> (String, String) {
    if pid == 0 {
        return ("System Sounds".into(), String::new());
    }
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut buf = [0u16; 520];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                h,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = windows::Win32::Foundation::CloseHandle(h);
            if ok && len > 0 {
                let full = String::from_utf16_lossy(&buf[..len as usize]);
                if let Some(desc) = exe_friendly_name(&full) {
                    return (desc, full);
                }
                if let Some(stem) = std::path::Path::new(&full).file_stem().and_then(|s| s.to_str()) {
                    let clean = match stem.to_ascii_lowercase().as_str() {
                        "msedge" => "Microsoft Edge".into(),
                        "chrome" => "Google Chrome".into(),
                        "brave" => "Brave Browser".into(),
                        "firefox" => "Mozilla Firefox".into(),
                        "zen" => "Zen Browser".into(),
                        "spotify" => "Spotify".into(),
                        "discord" => "Discord".into(),
                        "vlc" => "VLC media player".into(),
                        "aethermedia" => "AetherRS Media Player".into(),
                        "powershell" | "pwsh" => "Windows PowerShell".into(),
                        _ => {
                            let mut chs = stem.chars();
                            if let Some(first) = chs.next() {
                                format!("{}{}", first.to_uppercase(), chs.as_str())
                            } else {
                                stem.to_string()
                            }
                        }
                    };
                    return (clean, full);
                }
            }
        }
    }
    let trimmed = session_display.trim();
    if !trimmed.is_empty() && !trimmed.starts_with('@') {
        (trimmed.to_string(), String::new())
    } else {
        (format!("Background App (PID {pid})"), String::new())
    }
}

/// Reads devices and programs again. Takes a moment, so nothing is borrowed meanwhile.
pub fn refresh() {
    use windows::Win32::Foundation::S_OK;
    use windows::Win32::Media::Audio::{AudioSessionStateActive, AudioSessionStateExpired};
    use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
    let (devs, mics, mic) = (outputs(), inputs(), mic_level());
    let mut apps: Vec<AppSession> = Vec::new();
    unsafe {
        let Ok(en): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return;
        };
        let def_dev = en.GetDefaultAudioEndpoint(eRender, eConsole).ok();
        if let Some(dd) = def_dev {
            if let Ok(mgr) = dd.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) {
                if let Ok(se) = mgr.GetSessionEnumerator() {
                    let count = se.GetCount().unwrap_or(0).min(32);
                    for i in 0..count {
                        let Ok(ctrl) = se.GetSession(i) else { continue };
                        let state = ctrl.GetState().ok();
                        if state == Some(AudioSessionStateExpired) {
                            continue;
                        }
                        let Ok(c2) = ctrl.cast::<IAudioSessionControl2>() else { continue };
                        let pid = c2.GetProcessId().unwrap_or(0);
                        // IMPORTANT: `IsSystemSoundsSession()` returns `S_OK` (0) for System Sounds and `S_FALSE` (1)
                        // for regular apps; `.is_ok()` is TRUE for BOTH! Always compare explicitly against `S_OK`.
                        let is_sys = c2.IsSystemSoundsSession() == S_OK || pid == 0;
                        let Ok(sav) = ctrl.cast::<ISimpleAudioVolume>() else { continue };
                        let vol = sav.GetMasterVolume().unwrap_or(1.0).clamp(0.0, 1.0);
                        let muted = sav.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                        let peak = ctrl
                            .cast::<IAudioMeterInformation>()
                            .ok()
                            .and_then(|m| m.GetPeakValue().ok())
                            .unwrap_or(0.0);
                        let active = state == Some(AudioSessionStateActive) || peak > 0.005;

                        let disp_raw = c2
                            .GetDisplayName()
                            .ok()
                            .map(|p| {
                                let s = p.to_string().unwrap_or_default();
                                windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
                                s
                            })
                            .unwrap_or_default();
                        let (name, exe_path) = if is_sys {
                            ("System Sounds".into(), String::new())
                        } else {
                            proc_info_for_pid(pid, &disp_raw)
                        };

                        // Merge multiple audio sessions belonging to the same executable (e.g. multi-tab browser/game)
                        if let Some(existing) = apps.iter_mut().find(|a| {
                            if is_sys {
                                a.is_system
                            } else if !exe_path.is_empty() && !a.exe_path.is_empty() {
                                a.exe_path.eq_ignore_ascii_case(&exe_path)
                            } else {
                                !a.is_system && a.pids.contains(&pid)
                            }
                        }) {
                            if !existing.pids.contains(&pid) {
                                existing.pids.push(pid);
                            }
                            existing.active |= active;
                            existing.peak = existing.peak.max(peak);
                            if active {
                                existing.vol = vol;
                                existing.muted = muted;
                            }
                        } else {
                            apps.push(AppSession {
                                pids: vec![pid],
                                exe_path,
                                name,
                                vol,
                                muted,
                                is_system: is_sys,
                                active,
                                peak,
                            });
                        }
                    }
                }
            }
        }
    }
    // Sort: active real apps first, then idle real apps alphabetically, with System Sounds clearly separated at bottom.
    apps.sort_few_by(|a, b| {
        a.is_system
            .cmp(&b.is_system)
            .then_with(|| b.active.cmp(&a.active))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    with(|s| s.sound = Some(Rc::new(Sound { devs, apps, mics, mic })));
}

fn set_app_session_volume(pids: &[u32], is_system: bool, vol: Option<f32>, toggle_mute: bool) {
    use windows::Win32::Foundation::S_OK;
    unsafe {
        let Ok(en): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return;
        };
        let Ok(dd) = en.GetDefaultAudioEndpoint(eRender, eConsole) else { return };
        let Ok(mgr) = dd.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { return };
        let Ok(se) = mgr.GetSessionEnumerator() else { return };
        let count = se.GetCount().unwrap_or(0).min(32);
        let mut target_mute: Option<bool> = None;
        for i in 0..count {
            if let Ok(ctrl) = se.GetSession(i) {
                if let Ok(c2) = ctrl.cast::<IAudioSessionControl2>() {
                    let pid = c2.GetProcessId().unwrap_or(u32::MAX);
                    let ses_sys = c2.IsSystemSoundsSession() == S_OK || pid == 0;
                    let matches = if is_system { ses_sys } else { !ses_sys && pids.contains(&pid) };
                    if matches {
                        if let Ok(sav) = ctrl.cast::<ISimpleAudioVolume>() {
                            if let Some(v) = vol {
                                let _ = sav.SetMasterVolume(v.clamp(0.0, 1.0), std::ptr::null());
                                if v > 0.0 {
                                    let _ = sav.SetMute(false, std::ptr::null());
                                }
                            }
                            if toggle_mute {
                                let next = *target_mute.get_or_insert_with(|| !sav.GetMute().map(|b| b.as_bool()).unwrap_or(false));
                                let _ = sav.SetMute(next, std::ptr::null());
                            }
                        }
                    }
                }
            }
        }
    }
}

pub fn draw(lx: f32, rx: f32, y: &mut f32, vt: f32, vb: f32) {
    let pal = *PALETTE.borrow();
    text("Output devices", TF_SUB.borrow().as_ref(), lx + sf(2.0), *y, rx, *y + sf(16.0), pal.sub, 1.0);
    *y += sf(20.0);

    let now = lists();
    device_rows(&now.devs[..now.devs.len().min(MIC_DEV)], 0, lx, rx, y, (vt, vb));

    *y += sf(6.0);
    fill_rr(lx, *y, rx, *y + 1.0, 0.0, pal.sep, 1.0);
    *y += sf(10.0);
    text("App volume mixer", TF_SUB.borrow().as_ref(), lx + sf(2.0), *y, rx, *y + sf(16.0), pal.sub, 1.0);
    *y += sf(20.0);

    app_rows(&now.apps, lx, rx, y, (vt, vb));

    *y += sf(6.0);
    fill_rr(lx, *y, rx, *y + 1.0, 0.0, pal.sep, 1.0);
    *y += sf(10.0);
    text("Microphone", TF_SUB.borrow().as_ref(), lx + sf(2.0), *y, rx, *y + sf(16.0), pal.sub, 1.0);
    *y += sf(20.0);
    let Some((level, muted)) = now.mic else {
        draw_card(lx, *y, rx, *y + sf(48.0), sf(11.0), pal.chip, pal.line);
        text("Microphone not found", TF_S.borrow().as_ref(), lx + sf(14.0), *y, rx - sf(14.0), *y + sf(48.0), pal.sub, 1.0);
        *y += sf(54.0);
        return;
    };
    device_rows(&now.mics[..now.mics.len().min(MIC_DEVS)], MIC_DEV, lx, rx, y, (vt, vb));
    let r1 = *y + sf(40.0);
    if r1 > vt && *y < vb {
        draw_card(lx, *y, rx, r1, sf(11.0), pal.chip, pal.line);
        level_line(lx, rx, (*y + r1) * 0.5, (*y, r1), (vt, vb), MIC_ROW, level, muted, if muted { 0xEC54 } else { 0xE720 });
    }
    *y += sf(46.0);
}

/// A row for each device; a click chooses it. `first` = the id of the first one, `clip` = top and bottom of what shows.
fn device_rows(devs: &[Device], first: usize, lx: f32, rx: f32, y: &mut f32, (vt, vb): (f32, f32)) {
    let pal = *PALETTE.borrow();
    let dev_h = sf(44.0);
    for (i, d) in devs.iter().enumerate() {
        let id = SUB_ID_AUD_DEV_BASE + (first + i) as i32;
        let r1 = *y + dev_h - sf(6.0);
        let cy = (*y + r1) * 0.5;
        if r1 > vt && *y < vb {
            if d.is_default {
                draw_card(lx, *y, rx, r1, sf(11.0), pal.chip, pal.line);
                fill_rr(lx + sf(3.0), *y + sf(8.0), lx + sf(6.0), r1 - sf(8.0), sf(2.0), pal.accent, 1.0);
            }
            let ct = (*y).max(vt);
            let cb = r1.min(vb);
            if cb > ct {
                pan_hit(lx, ct, rx, cb, id);
                if pan_down() == id {
                    fill_rr(lx, *y, rx, r1, sf(11.0), pal.press, 1.0);
                } else if PAN_HOV.get() == id {
                    fill_rr(lx, *y, rx, r1, sf(11.0), pal.hover, 1.0);
                }
            }
            glyph(d.glyph, TF_GLYPH.borrow().as_ref(), lx + sf(24.0), cy, sf(11.0), if d.is_default { pal.accent_ink } else { pal.glyph }, 1.0);
            let fmt = if d.is_default { TF_BS.borrow() } else { TF_S.borrow() };
            text(crate::lang::keep(&d.name), fmt.as_ref(), lx + sf(44.0), *y, rx - sf(28.0), r1, pal.text, 1.0);
            if d.is_default {
                glyph(0xE73E, TF_GLYPH_SM.borrow().as_ref(), rx - sf(16.0), cy, sf(9.0), pal.accent_ink, 1.0);
            }
        }
        *y += dev_h;
    }
}

/// A button to mute, a slider and its percentage, around `cy` in a card from `card.0` to `card.1`. `n` = its number among
/// the ids.
#[allow(clippy::too_many_arguments)]
fn level_line(lx: f32, rx: f32, cy: f32, card: (f32, f32), (vt, vb): (f32, f32), n: i32, level: f32, muted: bool, sign: u16) {
    let pal = *PALETTE.borrow();
    let (mute_id, level_id) = (SUB_ID_AUD_MUTE_BASE + n, SUB_ID_AUD_VOL_BASE + n);
    let (l, r) = (lx + sf(44.0), rx - sf(44.0));
    with(|s| s.app_bar = (l, r));
    if card.1.min(vb) > card.0.max(vt) {
        let (t, b) = ((cy - sf(14.0)).max(vt), (cy + sf(14.0)).min(vb));
        pan_hit(lx + sf(6.0), t, lx + sf(34.0), b, mute_id);
        if PAN_HOV.get() == mute_id {
            fill_rr(lx + sf(6.0), cy - sf(14.0), lx + sf(34.0), cy + sf(14.0), sf(8.0), pal.hover, 1.0);
        }
        pan_hit(l - sf(8.0), t, r + sf(8.0), b, level_id);
    }
    glyph(sign, TF_GLYPH_SM.borrow().as_ref(), lx + sf(20.0), cy, sf(9.5), if muted { pal.sub } else { pal.glyph }, 1.0);
    draw_slider_track(l, r, cy, level, muted, level_id);
    let pct = format!("{}%", (level * 100.0).round() as i32);
    text(&pct, TF_SUB.borrow().as_ref(), rx - sf(38.0), cy - sf(10.0), rx - sf(8.0), cy + sf(10.0), pal.sub, 1.0);
}

/// A card for each program that plays or has played.
fn app_rows(apps: &[AppSession], lx: f32, rx: f32, y: &mut f32, (vt, vb): (f32, f32)) {
    let pal = *PALETTE.borrow();
    if apps.is_empty() {
        draw_card(lx, *y, rx, *y + sf(48.0), sf(11.0), pal.chip, pal.line);
        text("No active audio apps", TF_S.borrow().as_ref(), lx + sf(14.0), *y, rx - sf(14.0), *y + sf(48.0), pal.sub, 1.0);
        *y += sf(54.0);
        return;
    }

    let app_h = sf(60.0);
    let bar_l = lx + sf(44.0);
    let mut drew_sys_sep = false;
    for (i, a) in apps.iter().take(12).enumerate() {
        if a.is_system && i > 0 && !drew_sys_sep {
            drew_sys_sep = true;
            *y += sf(2.0);
            fill_rr(lx + sf(6.0), *y, rx - sf(6.0), *y + 1.0, 0.0, pal.sep, 0.7);
            *y += sf(6.0);
        }
        let r1 = *y + app_h - sf(6.0);
        if r1 > vt && *y < vb {
            draw_card(lx, *y, rx, r1, sf(11.0), pal.chip, if a.active && !a.is_system { pal.accent } else { pal.line });
            // Draw real application executable icon on the top-left of the card (fallback to speaker glyph for System Sounds)
            let mut drew_ico = false;
            if !a.is_system && !a.exe_path.is_empty() {
                if let Some(src) = crate::features::start::fs_icon(&a.exe_path, crate::features::start::FileKind::File, s(20.0).max(16)) {
                    if let Some(rt) = RT.borrow().as_ref() {
                        if let Ok(bmp) = unsafe { rt.CreateBitmapFromWicBitmap(&src, None) } {
                            let dst = rf(lx + sf(11.0), *y + sf(6.0), lx + sf(29.0), *y + sf(24.0));
                            unsafe { rt.DrawBitmap(&bmp, Some(&dst), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None); }
                            drew_ico = true;
                        }
                    }
                }
            }
            if !drew_ico {
                glyph(if a.is_system { 0xE767 } else { 0xE71D }, TF_GLYPH_SM.borrow().as_ref(), lx + sf(20.0), *y + sf(15.0), sf(9.0), if a.active { pal.accent_ink } else { pal.sub }, 1.0);
            }
            // App name + live audio activity badge (Playing vs Idle)
            let badge = if a.is_system {
                "System"
            } else if a.peak > 0.005 || a.active {
                "Playing"
            } else {
                "Idle"
            };
            let badge_c = if a.is_system {
                pal.sub
            } else if a.peak > 0.005 || a.active {
                rgba(46, 204, 113, 1.0)
            } else {
                pal.sub
            };
            text(crate::lang::keep(&a.name), TF_S.borrow().as_ref(), bar_l, *y + sf(5.0), rx - sf(64.0), *y + sf(24.0), pal.text, 1.0);
            text(badge, TF_XS.borrow().as_ref(), rx - sf(58.0), *y + sf(6.0), rx - sf(10.0), *y + sf(22.0), badge_c, 1.0);

            let sign = if a.muted || a.vol <= 0.001 { 0xE74F } else { 0xE767 };
            level_line(lx, rx, *y + sf(38.0), (*y, r1), (vt, vb), i as i32, a.vol, a.muted, sign);
        }
        *y += app_h;
    }
}

/// A click: another device, or a program muted.
pub fn activate(id: i32) -> bool {
    if (SUB_ID_AUD_DEV_BASE..SUB_ID_AUD_DEV_BASE + 10).contains(&id) {
        let idx = (id - SUB_ID_AUD_DEV_BASE) as usize;
        let now = lists();
        let chosen = if idx < MIC_DEV { now.devs.get(idx) } else { now.mics.get(idx - MIC_DEV) };
        if chosen.is_some_and(|d| set_default_audio_device(&d.id)) {
            refresh();
        }
        return true;
    }
    if (SUB_ID_AUD_MUTE_BASE..SUB_ID_AUD_MUTE_BASE + 16).contains(&id) {
        if id == SUB_ID_AUD_MUTE_BASE + MIC_ROW {
            if let Some((_, muted)) = lists().mic {
                mute_mic(!muted);
                refresh();
            }
            return true;
        }
        let idx = (id - SUB_ID_AUD_MUTE_BASE) as usize;
        if let Some(a) = lists().apps.get(idx) {
            set_app_session_volume(&a.pids, a.is_system, None, true);
            refresh();
        }
        return true;
    }
    false
}

/// The slider of a program or of the microphone is dragged to `lx`.
pub fn drag(lx: f32, down: i32) -> bool {
    if !(SUB_ID_AUD_VOL_BASE..SUB_ID_AUD_VOL_BASE + 16).contains(&down) {
        return false;
    }
    let idx = (down - SUB_ID_AUD_VOL_BASE) as usize;
    let (l, r) = with(|s| s.app_bar);
    if r <= l {
        return true;
    }
    let f = ((lx - l) / (r - l)).clamp(0.0, 1.0);
    if down == SUB_ID_AUD_VOL_BASE + MIC_ROW {
        set_mic_level(f);
        with(|s| {
            if let Some(m) = s.sound.as_mut().and_then(|x| Rc::make_mut(x).mic.as_mut()) {
                m.0 = f;
            }
        });
        repaint();
        return true;
    }
    let target = with(|s| {
        let a = Rc::make_mut(s.sound.as_mut()?).apps.get_mut(idx)?;
        a.vol = f;
        if f > 0.0 {
            a.muted = false;
        }
        Some((a.pids.clone(), a.is_system))
    });
    if let Some((pids, is_sys)) = target {
        set_app_session_volume(&pids, is_sys, Some(f), false);
    }
    repaint();
    true
}
