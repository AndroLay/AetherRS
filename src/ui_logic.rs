//! Port `w12ui_logic.h` (baris 1–101): helper logika UI murni (warna, kunci Win, pil, baterai, teks USB). Status: lengkap.
//! Tes di `tests/ui_logic.rs`. Fungsi C `W12*` menjadi `w12_*`; buffer `wchar_t` keluaran menjadi `&mut [u16]`.

/// Warna 8-bit per kanal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct W12Rgb8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

/// Warna aksen Windows dari registry (DWORD dalam urutan bayte AABBGGRR).
pub fn w12_decode_windows_accent(packed: u32) -> W12Rgb8 {
    W12Rgb8 {
        r: (packed & 0xFF) as u8,
        g: ((packed >> 8) & 0xFF) as u8,
        b: ((packed >> 16) & 0xFF) as u8,
    }
}

/// Campur `surface` dengan `wallpaper` sebesar `amount`/255 (pembulatan ke terdekat).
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

/// Rata-rata tiga kanal dari jumlah dan `count` sampel (dibulatkan), dijepit ke 255.
/// `count` = 0 menghasilkan hitam.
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

/// Tombol Win tunggal milik AetherRS baik di mode jendela maupun layar penuh (`fullscreen` tidak dipakai).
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

/// Aksi pintasan Start: `W12_STARTKEY_TOGGLE`, `W12_STARTKEY_SEARCH`, atau `W12_STARTKEY_NONE`.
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

/// Ambang peringatan baterai lemah, menaik: yang paling mendesak lebih dulu.
const BATTERY_LEVELS: [i32; 3] = [5, 10, 20];

/// Peringatan baterai lemah (Fase 7 Task 3). Mengembalikan ambang 5/10/20 yang baru terlewati saat tidak mengisi daya
/// dan belum diperingatkan, selain itu 0. `*armed` = ambang terendah yang sudah diperingatkan (awal 100). Mengisi daya
/// atau naik sampai `*armed + 5` mengatur ulang ke 100 lebih dulu. `pct` < 0 (baterai tidak terbaca) atau `armed` = `None`
/// tidak mengubah apa pun.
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

/// Teks gagal mengeluarkan perangkat USB (Fase 7 Task 2). `vetoed` = CR_REMOVE_VETOED; `name` = pengambil veto
/// (boleh `None` atau kosong). Menulis teks ber-NUL ke `out`; bila tidak muat, dipotong dan mengembalikan -1
/// (seperti `swprintf` di C). Bila berhasil mengembalikan jumlah unit UTF-16 tanpa NUL.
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

/// Konteks hasil pencarian Start: `kind` = `W12_CTX_*`, `index` = indeks di daftar (-1 bila tidak ada).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct W12StartContextRef {
    pub kind: i32,
    pub index: i32,
}

/// Memetakan indeks baris yang di-klik ke daftar aplikasi (disematkan lalu terbaru) atau hasil pencarian.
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
    if off_min == 0 {
        return "UTC".to_string();
    }
    let sign = if off_min >= 0 { '+' } else { '-' };
    let abs = off_min.unsigned_abs();
    let h = abs / 60;
    let m = abs % 60;
    if m == 0 {
        format!("UTC{}{}", sign, h)
    } else {
        format!("UTC{}{}:{:02}", sign, h, m)
    }
}

/// Parse Windows `LOCALE_STIMEFORMAT` (e.g. `"HH.mm"`, `"h:mm tt"`, `"HH:mm"`) into `(is_24h, sep)`.
pub fn w12_parse_win_time_fmt(fmt: &str) -> (bool, &'static str) {
    let is_24h = fmt.contains('H') || !fmt.contains('h');
    let sep = if fmt.contains('.') && !fmt.contains(':') { "." } else { ":" };
    (is_24h, sep)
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
    let use_24h = match fmt_mode {
        1 => true,
        2 => false,
        _ => win_24h,
    };
    let sep = if fmt_mode == 0 && !win_sep.is_empty() { win_sep } else { ":" };
    if use_24h {
        if show_sec {
            format!("{:02}{}{:02}{}{:02}", hour, sep, minute, sep, second)
        } else {
            format!("{:02}{}{:02}", hour, sep, minute)
        }
    } else {
        let pm = hour >= 12;
        let h12 = match hour % 12 {
            0 => 12,
            h => h,
        };
        let suffix = if pm { "PM" } else { "AM" };
        if show_sec {
            format!("{}{}{:02}{}{:02} {}", h12, sep, minute, sep, second, suffix)
        } else {
            format!("{}{}{:02} {}", h12, sep, minute, suffix)
        }
    }
}

/// Universal, collision-free timezone label from Windows `TimeZoneKeyName` (English canonical key),
/// DST state, UTC offset (minutes ahead of UTC), user locale (e.g. `"id-ID"`, `"en-US"`), and
/// Windows Geo ISO-2 country code (e.g. `"ID"`, `"SG"`, `"JP"`, `"US"`).
/// `mode`: `0` = Auto (Smart), `1` = UTC offset, `2` = Hidden.
pub fn w12_tz_label(
    key_name: &str,
    is_dst: bool,
    off_min: i32,
    locale: &str,
    geo: &str,
    mode: u8,
) -> String {
    if mode == 2 {
        return String::new();
    }
    if mode == 1 {
        return w12_format_utc_offset(off_min);
    }

    let loc = locale.to_ascii_lowercase();
    let geo_up = geo.trim().to_ascii_uppercase();
    let is_id = geo_up == "ID" || loc.starts_with("id") || loc.ends_with("-id");

    // Indonesian regional labels (WIB/WITA/WIT) apply when the user's region/locale is Indonesia
    // so users in Thailand/Vietnam (+7), Singapore/Malaysia/China (+8), or Japan/Korea (+9)
    // automatically see their own local abbreviations with zero collision.
    if is_id {
        match off_min {
            420 => return "WIB".to_string(),
            480 => return "WITA".to_string(),
            540 => return "WIT".to_string(),
            _ => {}
        }
    }

    let key = key_name.trim();
    let mapped: Option<&str> = match key {
        "UTC" | "Coordinated Universal Time" => Some("UTC"),
        "GMT Standard Time" => Some(if is_dst { "BST" } else { "GMT" }),
        "Greenwich Standard Time" => Some("GMT"),
        "W. Europe Standard Time"
        | "Central Europe Standard Time"
        | "Central European Standard Time"
        | "Romance Standard Time" => Some(if is_dst { "CEST" } else { "CET" }),
        "FLE Standard Time"
        | "GTB Standard Time"
        | "E. Europe Standard Time"
        | "Egypt Standard Time"
        | "Middle East Standard Time"
        | "Jordan Standard Time"
        | "Syria Standard Time"
        | "West Bank Standard Time" => Some(if is_dst { "EEST" } else { "EET" }),
        "Israel Standard Time" => Some(if is_dst { "IDT" } else { "IST" }),
        "Turkey Standard Time" => Some("TRT"),
        "Russian Standard Time" => Some("MSK"),
        "Atlantic Standard Time" => Some(if is_dst { "ADT" } else { "AST" }),
        "Newfoundland Standard Time" => Some(if is_dst { "NDT" } else { "NST" }),
        "Eastern Standard Time" | "US Eastern Standard Time" | "Eastern Standard Time (Mexico)" => {
            Some(if is_dst { "EDT" } else { "EST" })
        }
        "Central Standard Time" | "Central Standard Time (Mexico)" => {
            Some(if is_dst { "CDT" } else { "CST" })
        }
        "Mountain Standard Time" | "US Mountain Standard Time" | "Mountain Standard Time (Mexico)" => {
            Some(if is_dst { "MDT" } else { "MST" })
        }
        "Pacific Standard Time" | "Pacific Standard Time (Mexico)" => {
            Some(if is_dst { "PDT" } else { "PST" })
        }
        "Alaskan Standard Time" => Some(if is_dst { "AKDT" } else { "AKST" }),
        "Hawaiian Standard Time" => Some("HST"),
        "SE Asia Standard Time" => Some("ICT"),
        "Singapore Standard Time" => match geo_up.as_str() {
            "MY" => Some("MYT"),
            "PH" => Some("PHT"),
            "BN" => Some("BNT"),
            _ if loc.starts_with("ms") => Some("MYT"),
            _ if loc.starts_with("fil") || loc.ends_with("-ph") => Some("PHT"),
            _ => Some("SGT"),
        },
        "China Standard Time" => match geo_up.as_str() {
            "HK" => Some("HKT"),
            "MO" => Some("MST"),
            _ if loc.ends_with("-hk") => Some("HKT"),
            _ => Some("CST"),
        },
        "Taipei Standard Time" => Some("CST"),
        "Tokyo Standard Time" => Some("JST"),
        "Korea Standard Time" => Some("KST"),
        "India Standard Time" | "Sri Lanka Standard Time" => Some("IST"),
        "Pakistan Standard Time" => Some("PKT"),
        "Bangladesh Standard Time" => Some("BST"),
        "Nepal Standard Time" => Some("NPT"),
        "Myanmar Standard Time" => Some("MMT"),
        "Arabian Standard Time" => Some("GST"),
        "Arab Standard Time" | "Arabic Standard Time" => Some("AST"),
        "Iran Standard Time" => Some(if is_dst { "IRDT" } else { "IRST" }),
        "W. Australia Standard Time" => Some("AWST"),
        "Cen. Australia Standard Time" | "AUS Central Standard Time" => {
            Some(if is_dst { "ACDT" } else { "ACST" })
        }
        "AUS Eastern Standard Time" | "E. Australia Standard Time" | "Tasmania Standard Time" => {
            Some(if is_dst { "AEDT" } else { "AEST" })
        }
        "New Zealand Standard Time" => Some(if is_dst { "NZDT" } else { "NZST" }),
        "E. South America Standard Time" => Some("BRT"),
        "Argentina Standard Time" => Some("ART"),
        "SA Pacific Standard Time" => Some("COT"),
        "South Africa Standard Time" => Some("SAST"),
        "W. Central Africa Standard Time" => Some("WAT"),
        "E. Africa Standard Time" => Some("EAT"),
        _ => None,
    };

    if let Some(code) = mapped {
        return code.to_string();
    }
    w12_format_utc_offset(off_min)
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
