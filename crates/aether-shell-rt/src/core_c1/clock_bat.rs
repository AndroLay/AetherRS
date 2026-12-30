// ---------------------------------------------------------------- battery and clock

/// The last battery warning level that was used (100 at first). Set by `w12_battery_alert`.
pub static BAT_ARMED: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));


/// Compute laptop power-saving tier:
/// - `0`: AC power or desktop without battery (full user preset + normal polling)
/// - `1`: running on battery (softens `Quality` -> `Performance`, relaxes background polling)
/// - `2`: Windows Battery Saver (`SystemStatusFlag == 1`) or battery <= 20% (disables shell animations + relaxes polling)
pub fn compute_power_saver_tier(has_battery: bool, charging: bool, battery_pct: i32, win_battery_saver: bool) -> u8 {
    if !has_battery || charging {
        return 0;
    }
    if win_battery_saver || (0..=20).contains(&battery_pct) {
        2
    } else {
        1
    }
}

/// Apply effective animation preset and background polling cadence without mutating `settings.ini`.
pub fn apply_effective_power_policy() {
    let tier = if super::state::AUTO_POWER_SAVER.get() {
        super::state::POWER_SAVER_TIER.get()
    } else {
        0
    };
    let user_ap = super::state::USER_ANIM_PRESET.borrow().clone();
    let user_ap_str = if user_ap.is_empty() { "performance" } else { user_ap.as_str() };
    match tier {
        0 => {
            aether_core::anim::set_preset_str(user_ap_str);
            super::hooks::power_saver_set(false);
            if !MSG.get().0.is_null() {
                set_timer_loose(T_FGPOLL, 2000, 500);
            }
        }
        1 => {
            if user_ap_str.eq_ignore_ascii_case("off") || user_ap_str == "0" {
                aether_core::anim::set_preset(aether_core::anim::AnimPreset::Off);
            } else {
                aether_core::anim::set_preset(aether_core::anim::AnimPreset::Performance);
            }
            super::hooks::power_saver_set(true);
            if !MSG.get().0.is_null() {
                set_timer_loose(T_FGPOLL, 4000, 1000);
            }
        }
        _ => {
            aether_core::anim::set_preset(aether_core::anim::AnimPreset::Off);
            super::hooks::power_saver_set(true);
            if !MSG.get().0.is_null() {
                set_timer_loose(T_FGPOLL, 6000, 1500);
            }
        }
    }
}

/// Reads the power state. True when something changed.
pub fn battery_update() -> bool {
    let mut ps = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut ps) }.is_err() {
        return false;
    }
    let has = (ps.BatteryFlag & 128) == 0 && ps.BatteryFlag != 255;
    let lvl: i32 = if ps.BatteryLifePercent == 255 { -1 } else { ps.BatteryLifePercent as i32 };
    let ch = ps.ACLineStatus == 1;
    let win_saver = (ps.SystemStatusFlag & 1) != 0;
    let new_tier = compute_power_saver_tier(has, ch, lvl, win_saver);
    let prev_tier = super::state::POWER_SAVER_TIER.get();
    if has && lvl >= 0 {
        bat_hist_note(lvl, (ps.BatteryFlag & 8) != 0);
    }
    // The level only counts as used when the notch really appears; otherwise it is put back for later.
    let armed_before = BAT_ARMED.get();
    let mut armed = armed_before;
    let fired = w12_battery_alert(if has { lvl } else { -1 }, ch, Some(&mut armed)) != 0;
    if fired && !super::hooks::notch_battery_alert(lvl) {
        armed = armed_before;
    }
    BAT_ARMED.set(armed);
    let changed = has != HAS_BAT.get() || lvl != BAT.get() || ch != CHARGING.get() || new_tier != prev_tier;
    // the charger was plugged in or out (not on the first reading): the notch shows a short message
    let plug = has && HAS_BAT.get() && ch != CHARGING.get();
    HAS_BAT.set(has);
    BAT.set(lvl);
    CHARGING.set(ch);
    super::state::POWER_SAVER_TIER.set(new_tier);
    if new_tier != prev_tier {
        apply_effective_power_policy();
        log(&format!("power: laptop-aware tier {} -> {} (bat={lvl}%, ac={ch}, saver={win_saver})", prev_tier, new_tier));
    }
    if plug {
        super::hooks::notch_plug(ch, lvl);
    }
    changed
}

/// DYNAMIC_TIME_ZONE_INFORMATION, for the TimeZoneKeyName that is English in every Windows language.
#[repr(C)]
#[allow(dead_code)]
struct DynTzInfo {
    bias: i32,
    standard_name: [u16; 32],
    standard_date: SYSTEMTIME,
    standard_bias: i32,
    daylight_name: [u16; 32],
    daylight_date: SYSTEMTIME,
    daylight_bias: i32,
    time_zone_key_name: [u16; 128],
    dynamic_daylight_time_disabled: u8,
}

impl Default for DynTzInfo {
    fn default() -> Self {
        // SAFETY: all-zero is a valid bit pattern for POD Win32 struct.
        unsafe { std::mem::zeroed() }
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetDynamicTimeZoneInformation(lp_time_zone_information: *mut DynTzInfo) -> u32;
}

const TIME_ZONE_ID_DAYLIGHT: u32 = 2;
const TIME_ZONE_ID_INVALID: u32 = u32::MAX;

/// The date `st` as text (GetDateFormatEx). None on failure.
fn date_text(locale: PCWSTR, flags: ENUM_DATE_FORMATS_FLAGS, st: &SYSTEMTIME, fmt: PCWSTR, cch: usize) -> Option<String> {
    let mut buf = vec![0u16; cch];
    let n = unsafe {
        GetDateFormatEx(locale, flags, Some(st as *const SYSTEMTIME), fmt, Some(&mut buf[..]), PCWSTR::null())
    };
    if n <= 0 {
        return None;
    }
    let len = (n as usize).saturating_sub(1).min(cch);
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// The user's locale (e.g. `"id-ID"`, `"en-US"`, `"ja-JP"`).
fn user_locale_name() -> String {
    let mut buf = [0u16; 85];
    let n = unsafe { GetUserDefaultLocaleName(&mut buf) };
    if n > 1 {
        from_wide(&buf[..(n as usize - 1)])
    } else {
        String::new()
    }
}

/// The short time format chosen in Windows (`LOCALE_STIMEFORMAT`, e.g. `"HH.mm"` or `"h:mm tt"`).
fn win_time_fmt() -> (bool, &'static str) {
    let mut buf = [0u16; 64];
    let n = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_STIMEFORMAT, Some(&mut buf[..])) };
    if n > 1 {
        let s = from_wide(&buf[..(n as usize - 1)]);
        crate::ui_logic::w12_parse_win_time_fmt(&s)
    } else {
        (true, ":")
    }
}

/// Clock, time zone and date, from the Windows locale and AetherRS Settings. Written to TIME, TZ, TIME_TZ, DATE and
/// DATE_SHORT.
pub fn clock_update() {
    use crate::bar_fields::Look;
    let st = unsafe { GetLocalTime() };
    let fmt_mode = super::state::look(Look::ClockForm) as u8;
    let show_sec = super::state::look_on(Look::ClockSec);
    let tz_mode = super::state::look(Look::ClockZone) as u8;
    let date_mode = super::state::look(Look::ClockDate) as u8;

    let (win_24h, win_sep) = if fmt_mode == 0 { win_time_fmt() } else { (true, ":") };
    let time = crate::ui_logic::w12_format_time(
        st.wHour, st.wMinute, st.wSecond, fmt_mode, show_sec, win_24h, win_sep,
    );

    let mut dtzi = DynTzInfo::default();
    let r = unsafe { GetDynamicTimeZoneInformation(&mut dtzi) };
    let is_dst = r == TIME_ZONE_ID_DAYLIGHT;
    let bias = if r != TIME_ZONE_ID_INVALID {
        dtzi.bias + if is_dst { dtzi.daylight_bias } else { dtzi.standard_bias }
    } else {
        0
    };
    let off = -bias; // minutes ahead of UTC
    let key_name = from_wide(&dtzi.time_zone_key_name);
    let locale = user_locale_name();
    let geo = reg::get_string(r"Control Panel\International\Geo", "Name").unwrap_or_default();

    let tz = crate::ui_logic::w12_tz_label(&key_name, is_dst, off, &locale, &geo, tz_mode);
    let time_tz = if tz.is_empty() {
        time.clone()
    } else {
        format!("{} {}", time, tz)
    };

    // Long date (desktop widget & tooltip) follows user's Windows locale (or ISO if chosen).
    let long_d = if date_mode == 2 {
        Some(format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay))
    } else {
        date_text(crate::lang::locale(), DATE_LONGDATE, &st, PCWSTR::null(), 64)
            .or_else(|| date_text(crate::lang::locale(), ENUM_DATE_FORMATS_FLAGS(0), &st, w!("dddd, d MMMM yyyy"), 64))
    };
    if let Some(d) = long_d {
        *DATE.borrow_mut() = d;
    }

    // Short date (second line of the taskbar clock): system locale (e.g. "Tue, Dec 1"), short numeric, or ISO.
    let short_d = match date_mode {
        1 => date_text(PCWSTR::null(), DATE_SHORTDATE, &st, PCWSTR::null(), 48),
        2 => Some(format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay)),
        _ => date_text(crate::lang::locale(), ENUM_DATE_FORMATS_FLAGS(0), &st, w!("ddd, d MMM"), 48)
            .or_else(|| date_text(PCWSTR::null(), DATE_SHORTDATE, &st, PCWSTR::null(), 48)),
    };
    if let Some(d) = short_d {
        *DATE_SHORT.borrow_mut() = d;
    }

    *TIME.borrow_mut() = time;
    *TZ.borrow_mut() = tz;
    *TIME_TZ.borrow_mut() = time_tz;
}

// ---------------------------------------------------------------- Media

/// Kinds of media events, used as bits in `MEDIA_EV_MASK`.
pub const MEV_SESSION: i32 = 1;
pub const MEV_PLAY: i32 = 2;
pub const MEV_PROPS: i32 = 4;

/// The last media state read from GSMTC.
pub struct MediaState {
    pub has: bool,
    pub status: i32,
    pub title: [u16; 200],
    pub artist: [u16; 200],
    pub src: [u16; 256],
    pub art: Icon,
    /// Number of the cover from the GSMTC worker (media_worker.rs); 0 = no cover.
    pub art_seq: u32,
    /// GSMTC timeline (100 ns). `tl_upd` = LastUpdatedTime (FILETIME in UTC).
    pub tl_start: i64,
    pub tl_end: i64,
    pub tl_pos: i64,
    pub tl_upd: i64,
    pub can_prev: bool,
    pub can_next: bool,
    pub can_seek: bool,
}

impl MediaState {
    pub const fn new() -> Self {
        Self {
            has: false,
            status: 0,
            title: [0; 200],
            artist: [0; 200],
            src: [0; 256],
            art: Icon::new(),
            art_seq: 0,
            tl_start: 0,
            tl_end: 0,
            tl_pos: 0,
            tl_upd: 0,
            can_prev: true,
            can_next: true,
            can_seek: false,
        }
    }
}

/// The shared media state.
pub static MEDIA: SyncCell<RefCell<MediaState>> = SyncCell::new(RefCell::new(MediaState::new()));

/// Takes over a media snapshot on the UI thread (from WM_W12_MEDIAEV). The GSMTC events themselves are handled by the
/// worker (media_worker.rs).
pub fn media_event() {
    media_apply_shared();
}

/// Makes sure that the GSMTC worker (`media_worker.rs`) runs and applies any waiting snapshot.
pub fn media_tick_shared() {
    if super::media_worker::start(MSG.get()) {
        kill_timer(T_MEDIA);
    }
    media_apply_shared();
}

fn wide_into_buf(s: &str, out: &mut [u16]) {
    if out.is_empty() {
        return;
    }
    let mut n = 0usize;
    for c in s.encode_utf16() {
        if n + 1 >= out.len() {
            break;
        }
        out[n] = c;
        n += 1;
    }
    out[n] = 0;
}

/// Shared GSMTC snapshot applier used by both `aethershell.exe` and standalone `aetherisland.exe`
/// without pulling `core_c2` (Taskbar) into Island.
pub fn media_apply_shared() {
    let Some(sn) = super::media_worker::take() else {
        return;
    };
    let mut meta = false;
    let mut tl = false;
    {
        let mut m = MEDIA.borrow_mut();
        if !sn.has {
            if m.has {
                m.has = false;
                m.title[0] = 0;
                m.artist[0] = 0;
                m.src[0] = 0;
                m.status = 0;
                m.art_seq = 0;
                icon_free(&mut m.art);
                meta = true;
            }
        } else {
            let mut t = [0u16; 200];
            let mut a = [0u16; 200];
            let mut src = [0u16; 256];
            wide_into_buf(&sn.title, &mut t);
            wide_into_buf(&sn.artist, &mut a);
            wide_into_buf(&sn.app, &mut src);
            if !wstr_eq(&t, &m.title) || !wstr_eq(&a, &m.artist) || !wstr_eq(&src, &m.src) {
                m.title = t;
                m.artist = a;
                m.src = src;
                meta = true;
            }
            if m.status != sn.status || !m.has {
                m.status = sn.status;
                m.has = true;
                meta = true;
            }
            if m.tl_start != sn.tl_start
                || m.tl_end != sn.tl_end
                || m.tl_pos != sn.tl_pos
                || m.tl_upd != sn.tl_upd
            {
                m.tl_start = sn.tl_start;
                m.tl_end = sn.tl_end;
                m.tl_pos = sn.tl_pos;
                m.tl_upd = sn.tl_upd;
                tl = true;
            }
            m.can_prev = sn.can_prev;
            m.can_next = sn.can_next;
            m.can_seek = sn.can_seek;
        }
    }
    if sn.has && sn.art_seq != MEDIA.borrow().art_seq {
        ART_PX.set(s(64.0));
        let src = if sn.art_seq == 0 {
            None
        } else {
            super::media_worker::take_art(sn.art_seq).and_then(|b| decode_art_bytes(&b, ART_PX.get()))
        };
        {
            let mut m = MEDIA.borrow_mut();
            icon_free(&mut m.art);
            m.art.src = src;
            m.art_seq = sn.art_seq;
        }
        meta = true;
    }
    if meta {
        super::hooks::relayout();
        super::hooks::notch_media();
        super::hooks::widgets_second_timer();
        super::hooks::widgets_on_second();
    } else if tl {
        super::hooks::notch_invalidate();
        super::hooks::widgets_on_second();
    }
}

// ---------------------------------------------------------------- async, HSTRING, thumbnails and pictures

/// The function in slot `idx` of the vtable of COM object `this` (slots 0–5 = IUnknown + IInspectable).
unsafe fn vtbl_slot(this: *mut c_void, idx: usize) -> *const c_void {
    let vtbl = *(this as *const *const *const c_void);
    *vtbl.add(idx)
}

/// State of an async operation: 0 running, 1 done, 2 cancelled, 3 failed (default 3). `IAsyncInfo` isn't exported by
/// `windows` 0.61, so this uses QueryInterface and slot 7, `get_Status` (IInspectable 0–5, Id 6, Status 7). Used by
/// `rad_wait` in `qs.rs`.
pub fn async_status<T: Interface>(op: &T) -> i32 {
    type QueryFn = unsafe extern "system" fn(*mut c_void, *const windows::core::GUID, *mut *mut c_void) -> HRESULT;
    type StatusFn = unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT;
    const IID_IASYNCINFO: windows::core::GUID = windows::core::GUID::from_u128(0x00000036_0000_0000_c000_000000000046);
    let mut info: *mut c_void = std::ptr::null_mut();
    unsafe {
        let query: QueryFn = std::mem::transmute(vtbl_slot(op.as_raw(), 0));
        if query(op.as_raw(), &IID_IASYNCINFO, &mut info).is_err() || info.is_null() {
            return 3;
        }
        let info = IUnknown::from_raw(info);
        let get_status: StatusFn = std::mem::transmute(vtbl_slot(info.as_raw(), 7));
        let mut status: i32 = 3;
        if get_status(info.as_raw(), &mut status).is_err() {
            return 3;
        }
        status
    }
}

/// Copies `src` to `out` with a NUL (cut when too long).
fn copy_u16_nul(src: &[u16], out: &mut [u16]) {
    if out.is_empty() {
        return;
    }
    let n = src.len().min(out.len() - 1);
    out[..n].copy_from_slice(&src[..n]);
    out[n] = 0;
}

/// Copies an HSTRING to a UTF-16 buffer with a NUL.
pub fn h_str(h: &HSTRING, out: &mut [u16]) {
    let src: Vec<u16> = h.to_string().encode_utf16().collect();
    copy_u16_nul(&src, out);
}

/// Compares two UTF-16 strings up to the first NUL.
pub fn wstr_eq(a: &[u16], b: &[u16]) -> bool {
    let la = a.iter().position(|&c| c == 0).unwrap_or(a.len());
    let lb = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    a[..la] == b[..lb]
}

/// Decodes a thumbnail from the stream `ras` into a bitmap of `size` x `size`. None on failure or when a side is 0.
pub fn decode_art(ras: &IUnknown, size: i32) -> Option<IWICBitmapSource> {
    // SAFETY: ras is a valid IRandomAccessStream; the IStream made from it is ours.
    let stream: IStream = unsafe { CreateStreamOverRandomAccessStream(ras).ok()? };
    decode_art_stream(&stream, size)
}

/// Decodes a cover from PNG/JPEG bytes (read by the GSMTC worker, media_worker.rs).
pub fn decode_art_bytes(bytes: &[u8], size: i32) -> Option<IWICBitmapSource> {
    // SAFETY: SHCreateMemStream copies `bytes` into a new stream.
    let stream: IStream = unsafe { windows::Win32::UI::Shell::SHCreateMemStream(Some(bytes))? };
    decode_art_stream(&stream, size)
}

fn decode_art_stream(stream: &IStream, size: i32) -> Option<IWICBitmapSource> {
    let wic_ref = WIC.borrow();
    let factory = wic_ref.as_ref()?;
    unsafe {
        let decoder: IWICBitmapDecoder = factory
            .CreateDecoderFromStream(stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame: IWICBitmapFrameDecode = decoder.GetFrame(0).ok()?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h).ok()?;
        let side = w.min(h);
        if side == 0 {
            return None;
        }
        let src: IWICBitmapSource = frame.cast().ok()?;
        let rect = WICRect {
            X: ((w - side) / 2) as i32,
            Y: ((h - side) / 2) as i32,
            Width: side as i32,
            Height: side as i32,
        };
        let clipper: IWICBitmapClipper = factory.CreateBitmapClipper().ok()?;
        clipper.Initialize(&src, &rect).ok()?;
        let clip_src: IWICBitmapSource = clipper.cast().ok()?;
        let scaler: IWICBitmapScaler = factory.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&clip_src, size as u32, size as u32, WICBitmapInterpolationModeFant)
            .ok()?;
        let scaled: IWICBitmapSource = scaler.cast().ok()?;
        let conv: IWICFormatConverter = factory.CreateFormatConverter().ok()?;
        conv.Initialize(
            &scaled,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .ok()?;
        let conv_src: IWICBitmapSource = conv.cast().ok()?;
        let bmp: IWICBitmap = factory.CreateBitmapFromSource(&conv_src, WICBitmapCacheOnLoad).ok()?;
        bmp.cast().ok()
    }
}


