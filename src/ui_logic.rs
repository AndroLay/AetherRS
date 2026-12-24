//! Plain helpers for the UI (colors, Win key, pills, battery, USB texts). Tests are in `tests/ui_logic.rs`. Text
//! outputs are `&mut [u16]`.

/// A color with 8 bits per channel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct W12Rgb8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

/// Windows' accent color from the registry (a DWORD in the order AABBGGRR).
pub fn w12_decode_windows_accent(packed: u32) -> W12Rgb8 {
    W12Rgb8 {
        r: (packed & 0xFF) as u8,
        g: ((packed >> 8) & 0xFF) as u8,
        b: ((packed >> 16) & 0xFF) as u8,
    }
}

/// Mixes `surface` with `wallpaper` by `amount`/255 (rounded to the nearest).
pub fn w12_tint_surface(surface: W12Rgb8, wallpaper: W12Rgb8, amount: u8) -> W12Rgb8 {
    let amt = u32::from(amount);
    let remain = 255u32 - amt;
    let mix = |s: u8, w: u8| ((u32::from(s) * remain + u32::from(w) * amt + 127) / 255) as u8;
    W12Rgb8 {
        r: mix(surface.r, wallpaper.r),
        g: mix(surface.g, wallpaper.g),
        b: mix(surface.b, wallpaper.b),
    }
}

/// The average of three channels from sums and `count` samples (rounded), at most 255. `count` = 0 gives black.
pub fn w12_average_rgb(red_sum: u64, green_sum: u64, blue_sum: u64, count: u32) -> W12Rgb8 {
    if count == 0 {
        return W12Rgb8 { r: 0, g: 0, b: 0 };
    }
    let cnt = u64::from(count);
    let half = cnt / 2;
    let avg = |sum: u64| (sum.wrapping_add(half) / cnt).min(255) as u8;
    W12Rgb8 {
        r: avg(red_sum),
        g: avg(green_sum),
        b: avg(blue_sum),
    }
}

/// The Win key alone belongs to AetherRS, with windows and in full screen (`fullscreen` isn't used).
pub fn w12_can_capture_win_key(
    solo: bool,
    enabled: bool,
    fullscreen: bool,
    quitting: bool,
    main_window_ready: bool,
) -> bool {
    let _ = fullscreen;
    solo && enabled && !quitting && main_window_ready
}

pub const W12_STARTKEY_NONE: i32 = 0;
pub const W12_STARTKEY_TOGGLE: i32 = 1;
pub const W12_STARTKEY_SEARCH: i32 = 2;

/// What a Start shortcut does: `W12_STARTKEY_TOGGLE`, `W12_STARTKEY_SEARCH` or `W12_STARTKEY_NONE`.
pub fn w12_start_shortcut_action(
    solo_win: bool,
    win_search: bool,
    ctrl_escape: bool,
    enabled: bool,
    quitting: bool,
    main_window_ready: bool,
) -> i32 {
    if !enabled || quitting || !main_window_ready {
        return W12_STARTKEY_NONE;
    }
    if ctrl_escape {
        return W12_STARTKEY_TOGGLE;
    }
    if win_search {
        return W12_STARTKEY_SEARCH;
    }
    if solo_win {
        W12_STARTKEY_TOGGLE
    } else {
        W12_STARTKEY_NONE
    }
}

pub fn w12_can_trim_native_start_working_set(
    win_key_enabled: bool,
    hook_ready: bool,
    quitting: bool,
    host_found: bool,
) -> bool {
    win_key_enabled && hook_ready && !quitting && host_found
}

pub fn w12_should_show_pill(wants: bool, fullscreen: bool, fullscreen_peek: bool, taskbar_pill: bool) -> bool {
    wants && (!fullscreen || (fullscreen_peek && taskbar_pill))
}

/// Low battery levels, ascending: the most urgent first.
const BATTERY_LEVELS: [i32; 3] = [5, 10, 20];

/// Low battery warning. Gives the level 5/10/20 that was just passed while not charging and not warned about yet,
/// otherwise 0. `*armed` = the lowest level warned about (100 at first). Charging, or reaching `*armed + 5`, sets it
/// back to 100 first. `pct` < 0 (battery not readable) or `armed` = `None` changes nothing.
pub fn w12_battery_alert(pct: i32, charging: bool, armed: Option<&mut i32>) -> i32 {
    let armed = match armed {
        Some(a) if pct >= 0 => a,
        _ => return 0,
    };
    if charging || pct >= *armed + 5 {
        *armed = 100;
    }
    for t in BATTERY_LEVELS {
        if !charging && pct <= t && t < *armed {
            *armed = t;
            return t;
        }
    }
    0
}

/// The text for a USB device that can't be ejected. `vetoed` = CR_REMOVE_VETOED; `name` = what holds it (may be
/// `None` or empty). Writes text with a NUL to `out`; when it doesn't fit it is cut and the result is -1, otherwise
/// the number of UTF-16 units without NUL.
pub fn w12_usb_eject_fail_text(vetoed: bool, cr: u32, name: Option<&str>, out: &mut [u16]) -> i32 {
    let text = if vetoed {
        match name.filter(|n| !n.is_empty()) {
            Some(n) => format!("Device is in use by {n}"),
            None => "Device is in use".to_string(),
        }
    } else {
        format!("Failed to eject (CM {cr})")
    };
    let w: Vec<u16> = text.encode_utf16().collect();
    if out.is_empty() {
        return -1;
    }
    let fit = w.len().min(out.len() - 1);
    out[..fit].copy_from_slice(&w[..fit]);
    out[fit] = 0;
    if fit < w.len() {
        -1
    } else {
        w.len() as i32
    }
}

pub const W12_CTX_NONE: i32 = 0;
pub const W12_CTX_APP: i32 = 1;
pub const W12_CTX_SEARCH_RESULT: i32 = 2;

/// What a Start result refers to: `kind` = `W12_CTX_*`, `index` = its place in the list (-1 when there is none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct W12StartContextRef {
    pub kind: i32,
    pub index: i32,
}

/// Finds the program (pinned, then recent) or the result behind a clicked row.
pub fn w12_start_context_from_hit(
    hit: i32,
    pin_base: i32,
    recent_base: i32,
    result_base: i32,
    app_count: i32,
    result_count: i32,
) -> W12StartContextRef {
    if app_count > 0 && hit >= pin_base && hit - pin_base < app_count {
        return W12StartContextRef { kind: W12_CTX_APP, index: hit - pin_base };
    }
    if app_count > 0 && hit >= recent_base && hit - recent_base < app_count {
        return W12StartContextRef { kind: W12_CTX_APP, index: hit - recent_base };
    }
    if result_count > 0 && hit >= result_base && hit - result_base < result_count {
        return W12StartContextRef { kind: W12_CTX_SEARCH_RESULT, index: hit - result_base };
    }
    W12StartContextRef { kind: W12_CTX_NONE, index: -1 }
}

/// Format an offset in minutes ahead of UTC into a universal `UTC`, `UTC+H`, or `UTC+H:MM` label.
pub fn w12_format_utc_offset(off_min: i32) -> String {
    aether_tz::format_utc_offset(off_min)
}

/// Parse Windows `LOCALE_STIMEFORMAT` (e.g. `"HH.mm"`, `"h:mm tt"`, `"HH:mm"`) into `(is_24h, sep)`.
pub fn w12_parse_win_time_fmt(fmt: &str) -> (bool, &'static str) {
    aether_tz::parse_win_time_fmt(fmt)
}

/// Format local clock time with optional seconds and System / 24h / 12h modes.
/// `fmt_mode`: `0` = System (Windows), `1` = 24-hour, `2` = 12-hour.
pub fn w12_format_time(
    hour: u16,
    minute: u16,
    second: u16,
    fmt_mode: u8,
    show_sec: bool,
    win_24h: bool,
    win_sep: &str,
) -> String {
    aether_tz::format_time(
        hour,
        minute,
        second,
        aether_tz::ClockFormat::from_u8(fmt_mode),
        show_sec,
        win_24h,
        win_sep,
    )
}

/// Universal, collision-free timezone label delegating directly to `aether-tz`.
pub fn w12_tz_label(
    key_name: &str,
    is_dst: bool,
    off_min: i32,
    locale: &str,
    geo: &str,
    mode: u8,
) -> String {
    aether_tz::tz_label(
        key_name,
        is_dst,
        off_min,
        locale,
        geo,
        aether_tz::TzLabelMode::from_u8(mode),
    )
}

/// Compute `(top, bottom)` for the AetherRS bottom AppBar after `ABM_QUERYPOS` returns `query_bottom`.
/// Keeps the user's native Windows taskbar setting (default non-autohide OR autohide) completely
/// untouched without double-reserving bottom screen space.
pub fn w12_appbar_bottom_span(screen_h: i32, query_bottom: i32, reserve: i32) -> (i32, i32) {
    let shift = (screen_h - query_bottom).max(0);
    if shift >= reserve {
        // Hidden native taskbar already reserves at least `reserve` px; add 0 extra px.
        (query_bottom, query_bottom)
    } else {
        // Only reserve the remaining delta above `query_bottom` so work area ends at `screen_h - reserve`.
        (screen_h - reserve, screen_h - shift)
    }
}
