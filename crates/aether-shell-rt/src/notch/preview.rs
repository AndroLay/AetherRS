//! A picture of the notch without a window, for checking a build (`--notch-preview`, debug builds).

use crate::battery::{BAT, HAS_BAT};
use crate::drawing::{MEMDC, WIC};
use crate::media::{ART_PX, MEDIA};
use crate::notch::state::{HUD_MSG, HUD_NOTIF, HUD_VOL, NTT_HOME, NTT_NOTES, NTT_TIMER, NT_HUD, NT_OPEN, NT_PEEK};
use crate::notifications::NtNotif;
use crate::prefs::NOTCH_LYRICS;
use crate::prelude::*;
use crate::sys_metrics::{CPU, GPU, RAM};
use crate::volume::VOL;
use crate::win::{HI, sf};
use super::focus::pm_sync;
use super::ids::{NI_TAB, NTT_CAL, NTT_DOWN, NTT_NOTIF, NTT_SHELF};
use super::messages::nt_set_msg;
use super::place::{nt_ear, nt_target};
use super::render::notch_render;
use super::state::{NOTCH, NT_SHADOW, NT_STATE, NT_WND};

/// Save the shared DIB (premultiplied BGRA) over a soft gradient as a 32-bit BMP.
#[cfg(debug_assertions)]
pub fn preview_save(path: &std::path::Path, w: i32, h: i32) {
    use windows::Win32::Graphics::Gdi::{GetCurrentObject, GetDIBits, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP, OBJ_BITMAP};
    let mut bi = BITMAPINFO::default();
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    let bmp = HBITMAP(unsafe { GetCurrentObject(MEMDC.get(), OBJ_BITMAP) }.0);
    let _ = unsafe { GetDIBits(MEMDC.get(), bmp, 0, 0, None, &mut bi, DIB_RGB_COLORS) };
    let (bw, bh) = (bi.bmiHeader.biWidth, bi.bmiHeader.biHeight.abs());
    bi.bmiHeader.biHeight = -bh;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = 0;
    let mut px = vec![0u8; (bw * bh * 4) as usize];
    let _ = unsafe { GetDIBits(MEMDC.get(), bmp, 0, bh as u32, Some(px.as_mut_ptr().cast()), &mut bi, DIB_RGB_COLORS) };
    let mut out = Vec::with_capacity((w * h * 4 + 54) as usize);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&((w * h * 4 + 54) as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&(-h).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]);
    for y in 0..h {
        for x in 0..w {
            let i = ((y * bw + x) * 4) as usize;
            let f = (x + y) as f32 / (w + h) as f32;
            let back = [150.0 + 60.0 * f, 120.0 - 20.0 * f, 70.0 + 90.0 * f];
            let a = px[i + 3] as f32 / 255.0;
            for k in 0..3 {
                out.push((px[i + k] as f32 + back[k] * (1.0 - a)).min(255.0) as u8);
            }
            out.push(255);
        }
    }
    let _ = std::fs::write(path, out);
}

/// Made-up 96x96 cover: warm sky over a dark sea.
#[cfg(debug_assertions)]
fn preview_cover() -> Option<windows::Win32::Graphics::Imaging::IWICBitmapSource> {
    use windows::core::Interface;
    let mut px = Vec::with_capacity(96 * 96 * 4);
    for y in 0..96 {
        for x in 0..96 {
            let f = y as f32 / 96.0;
            let sun = ((x - 62) * (x - 62) + (y - 40) * (y - 40)) < 260;
            let c = if sun { [150.0, 215.0, 255.0] } else if y > 62 { [70.0, 30.0, 40.0] } else { [90.0 + 40.0 * f, 60.0 + 90.0 * f, 235.0] };
            px.extend([c[0] as u8, c[1] as u8, c[2] as u8, 255]);
        }
    }
    let wic = WIC.borrow().as_ref()?.clone();
    let fmt = windows::Win32::Graphics::Imaging::GUID_WICPixelFormat32bppPBGRA;
    unsafe { wic.CreateBitmapFromMemory(96, 96, &fmt, 96 * 4, &px) }.ok()?.cast().ok()
}

#[cfg(debug_assertions)]
unsafe extern "system" fn preview_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

#[cfg(debug_assertions)]
pub fn notch_preview(dir: &str, light: bool) {
    let dir = std::path::Path::new(dir);
    let _ = std::fs::create_dir_all(dir);
    let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
    wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    wc.lpfnWndProc = Some(preview_proc);
    wc.hInstance = HI.get();
    wc.lpszClassName = w!("AetherNotchPreview");
    let _ = unsafe { RegisterClassExW(&wc) };
    let Ok(h) = (unsafe {
        CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("AetherNotchPreview"), w!(""), WS_POPUP, 0, 0, 10, 10, None, None, Some(HI.get()), None)
    }) else {
        return;
    };
    NT_WND.set(h);
    NOTCH.shown.set(true);
    NOTCH_LYRICS.set(false);
    let set_media = |on: bool| {
        let mut m = MEDIA.borrow_mut();
        m.has = on;
        m.status = if on { 4 } else { 0 };
        m.title = [0; 200];
        m.artist = [0; 200];
        if on {
            for (d, c) in m.title.iter_mut().zip("Northern Lights (Live at the Harbour)".encode_utf16()) {
                *d = c;
            }
            for (d, c) in m.artist.iter_mut().zip("The Paper Boats".encode_utf16()) {
                *d = c;
            }
            m.art_seq = 1;
            m.art.src = preview_cover();
            ART_PX.set(96);
            m.tl_start = 0;
            m.tl_end = 254 * 10_000_000;
            m.tl_pos = 97 * 10_000_000;
            m.tl_upd = 0;
        }
    };
    VOL.set(62);
    CPU.set(23.0);
    RAM.set(61.0);
    GPU.set(8.0);
    NOTCH.hud.brightness.set(70);
    let tag = if light { "l" } else { "d" };
    let shoot = |name: &str, st: i32| {
        NT_STATE.set(st);
        NOTCH.prev.set(st);
        NOTCH.progress.set(1.0);
        NOTCH.target.set(nt_target(st));
        notch_render();
        // same frame size as notch_render: the shape plus room for the shadow
        let g = nt_target(st);
        let ear = nt_ear(g.h);
        let m = (sf(NT_SHADOW) * g.e).max(ear);
        let (w, hh) = ((g.w + 2.0 * m).ceil() as i32 + 1, (g.h + 2.0 * m).ceil() as i32 + 1);
        preview_save(&dir.join(format!("{tag}-{name}.bmp")), w, hh);
    };
    set_media(false);
    shoot("peek-clock", NT_PEEK);
    set_media(true);
    shoot("peek-media", NT_PEEK);
    NOTCH.drop.peek.set(true);
    shoot("peek-drop", NT_PEEK);
    NOTCH.drop.peek.set(false);
    NOTCH.hud.kind.set(HUD_VOL);
    shoot("hud-volume", NT_HUD);
    NOTCH.hud.kind.set(HUD_MSG);
    nt_set_msg("Caps Lock on");
    NOTCH.msg.glyph.set(0xE765);
    shoot("hud-message", NT_HUD);
    *NOTCH.msg.current.borrow_mut() = Some(NtNotif {
        app: "Mail".into(),
        title: "Design review moved to 14:00".into(),
        body: "The room changed too: it is now on the second floor, next to the library.".into(),
        time: "now".into(),
        ..Default::default()
    });
    NOTCH.hud.kind.set(HUD_NOTIF);
    shoot("hud-notification", NT_HUD);
    NOTCH.hover.set(NI_TAB + NTT_TIMER);
    *NOTCH.focus.shown.borrow_mut() = Some(aether_shell_core::focus::Focus::default());
    for (name, tab) in [("home", NTT_HOME), ("shelf", NTT_SHELF), ("timer", NTT_TIMER), ("notes", NTT_NOTES), ("notif", NTT_NOTIF), ("calendar", NTT_CAL)] {
        NOTCH.tab.set(tab);
        shoot(&format!("open-{name}"), NT_OPEN);
        NOTCH.hover.set(-1);
    }
    NOTCH.tab.set(NTT_HOME);
    set_media(false);
    shoot("open-home-quiet", NT_OPEN);
    crate::shell_downloads::sample();
    NOTCH.tab.set(NTT_DOWN);
    shoot("open-downloads", NT_OPEN);
    NOTCH.tab.set(NTT_HOME);
    for shape in [1, 3] {
        crate::prefs::NOTCH_SHAPE.set(shape);
        shoot(&format!("shape{shape}-home"), NT_OPEN);
        shoot(&format!("shape{shape}-peek"), NT_PEEK);
    }
    crate::prefs::NOTCH_SHAPE.set(0);
    use aether_island_sdk::{Activity, ActivityState};
    let n = crate::downloads::Now { count: 1, size: 412 << 20, speed: 11.4e6, ..Default::default() };
    let act = Activity::new("aether.downloads", "Downloads", "Annual report with all pictures 2026.pdf").subtitle(crate::downloads::line(&n, Some(0.43)));
    crate::island_host::publish(Some(act.clone().progress(0.43).action("show", "Show in folder")), None);
    shoot("dl-peek", NT_PEEK);
    shoot("dl-home", NT_OPEN);
    set_media(true);
    shoot("dl-peek-music", NT_PEEK);
    shoot("dl-home-music", NT_OPEN);
    set_media(false);
    let done = act.state(ActivityState::Completed).subtitle("Download finished").action("open", "Open").action("show", "Show in folder");
    crate::island_host::publish(Some(done), None);
    shoot("dl-home-done", NT_OPEN);
    crate::island_host::retract("aether.downloads");
    nt_set_msg("Downloaded: Annual report with all pictures 2026.pdf");
    NOTCH.msg.glyph.set(0xE896);
    NOTCH.hud.kind.set(HUD_MSG);
    shoot("dl-hud", NT_HUD);
    NOTCH.settings_open.set(true);
    for sec in 0..4 {
        NOTCH.settings.section.set(sec);
        shoot(&format!("open-settings{sec}"), NT_OPEN);
    }
    NOTCH.settings_open.set(false);
    HAS_BAT.set(true);
    BAT.set(84);
    let part = aether_shell_core::focus::Focus { run: aether_shell_core::focus::Run::Paused((17 * 60 + 42) * 1000), round: 2, ..Default::default() };
    *NOTCH.focus.shown.borrow_mut() = Some(part.clone());
    set_media(true);
    shoot("open-home-battery", NT_OPEN);
    NOTCH.tab.set(NTT_TIMER);
    shoot("open-timer-paused", NT_OPEN);
    let rest = aether_shell_core::focus::Focus { phase: aether_shell_core::focus::Phase::Rest, run: aether_shell_core::focus::Run::Until(aether_shell_core::focus::now_ms() + 192_000), ..part };
    *NOTCH.focus.shown.borrow_mut() = Some(rest.clone());
    NOTCH.focus.editing.set(1);
    *NOTCH.focus.typed.borrow_mut() = "7:30".into();
    shoot("open-timer-rest", NT_OPEN);
    NOTCH.focus.editing.set(-1);
    set_media(false);
    pm_sync();
    shoot("focus-peek", NT_PEEK);
    nt_set_msg(&aether_shell_core::focus::news(&rest));
    NOTCH.msg.glyph.set(0);
    NOTCH.hud.kind.set(HUD_MSG);
    shoot("focus-hud", NT_HUD);
    let _ = unsafe { DestroyWindow(h) };
}
