// ---------------------------------------------------------------- Baterai dan jam (C 1066–1110)

/// Ambang peringatan baterai terakhir (`g_batArmed`, awal 100). Diisi `w12_battery_alert`.
pub static BAT_ARMED: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));

// BatHistNote: sekarang di flyout.rs (diimpor di bawah); stub U3 dihapus.

/// Membaca status daya (C `BatteryUpdate`). Mengembalikan true bila ada perubahan.
pub fn battery_update() -> bool {
    let mut ps = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut ps) }.is_err() {
        return false;
    }
    let has = (ps.BatteryFlag & 128) == 0 && ps.BatteryFlag != 255;
    let lvl: i32 = if ps.BatteryLifePercent == 255 { -1 } else { ps.BatteryLifePercent as i32 };
    let ch = ps.ACLineStatus == 1;
    if has && lvl >= 0 {
        bat_hist_note(lvl, (ps.BatteryFlag & 8) != 0);
    }
    // Ambang hanya dianggap terpakai bila notch benar-benar tampil; bila tidak, kembalikan supaya tertunda.
    let armed_before = BAT_ARMED.get();
    let mut armed = armed_before;
    let fired = w12_battery_alert(if has { lvl } else { -1 }, ch, Some(&mut armed)) != 0;
    if fired && !super::notch::notch_battery_alert(lvl) {
        armed = armed_before;
    }
    BAT_ARMED.set(armed);
    let changed = has != HAS_BAT.get() || lvl != BAT.get() || ch != CHARGING.get();
    // adaptor dipasang/dicabut (bukan pembacaan pertama): pulau menampilkan pesan singkat
    let plug = has && HAS_BAT.get() && ch != CHARGING.get();
    HAS_BAT.set(has);
    BAT.set(lvl);
    CHARGING.set(ch);
    if plug {
        super::notch::notch_plug(ch, lvl);
    }
    changed
}

/// Struktur DYNAMIC_TIME_ZONE_INFORMATION untuk membaca TimeZoneKeyName kanonis (English) di semua bahasa Windows.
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

/// Teks tanggal dari GetDateFormatEx untuk waktu `st`. None bila gagal (C `!GetDateFormatEx`).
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

/// Baca locale aktif pengguna (mis. `"id-ID"`, `"en-US"`, `"ja-JP"`).
fn user_locale_name() -> String {
    let mut buf = [0u16; 85];
    let n = unsafe { GetUserDefaultLocaleName(&mut buf) };
    if n > 1 {
        from_wide(&buf[..(n as usize - 1)])
    } else {
        String::new()
    }
}

/// Baca preferensi format jam singkat Windows (`LOCALE_STIMEFORMAT`, mis. `"HH.mm"` atau `"h:mm tt"`).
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

/// Jam, zona waktu universal, dan tanggal sesuai locale Windows + kustomisasi AetherSettings.
/// Hasil ditulis ke TIME, TZ, TIME_TZ, DATE, dan DATE_SHORT.
pub fn clock_update() {
    let st = unsafe { GetLocalTime() };
    let fmt_mode = super::state::CLOCK_FMT.get();
    let show_sec = super::state::CLOCK_SEC.get();
    let tz_mode = super::state::CLOCK_TZ.get();
    let date_mode = super::state::CLOCK_DATE.get();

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
    let off = -bias; // menit di depan UTC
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

    // Short date (taskbar clock second line): System locale (e.g. "Sel, 1 Des" / "Tue, Dec 1"), Short numeric, or ISO.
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

// ---------------------------------------------------------------- Media (C 1218–1282)

/// Jenis kejadian media (C `MEV_*`), dipakai sebagai bit di `MEDIA_EV_MASK`.
pub const MEV_SESSION: i32 = 1;
pub const MEV_PLAY: i32 = 2;
pub const MEV_PROPS: i32 = 4;

/// Status media yang terakhir dibaca dari GSMTC (C `struct MediaState`).
pub struct MediaState {
    pub has: bool,
    pub status: i32,
    pub title: [u16; 200],
    pub artist: [u16; 200],
    pub src: [u16; 256],
    pub art: Icon,
    /// Nomor sampul dari pekerja GSMTC (media_worker.rs); 0 = tanpa sampul.
    pub art_seq: u32,
    /// Garis waktu GSMTC (100 ns). `tl_upd` = LastUpdatedTime (FILETIME UTC).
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

/// Status media bersama (C `g_media`), dibaca dan diisi oleh C2.
pub static MEDIA: SyncCell<RefCell<MediaState>> = SyncCell::new(RefCell::new(MediaState::new()));

/// Memproses snapshot media di thread UI (C `MediaEvent`, dipanggil dari WM_W12_MEDIAEV).
/// 2026-11-15: event GSMTC kini ditangani pekerja MTA (media_worker.rs); di sini hanya snapshot diterapkan.
pub fn media_event() {
    super::core_c2::media_apply();
}

// ---------------------------------------------------------------- Async, HSTRING, thumbnail, dan gambar (C 1284–1328)

/// Mengambil pointer fungsi slot ke-`idx` dari vtable objek COM `this` (slot 0–5 = IUnknown + IInspectable).
unsafe fn vtbl_slot(this: *mut c_void, idx: usize) -> *const c_void {
    let vtbl = *(this as *const *const *const c_void);
    *vtbl.add(idx)
}

/// Status operasi async (C `AsyncStatus`): 0 berjalan, 1 selesai, 2 batal, 3 gagal (default 3).
/// Tipe `IAsyncInfo` tidak diekspor crate `windows` 0.61 (ada di windows-future), jadi memakai QueryInterface mentah
/// (IID dari windows-future bindings.rs:1479) lalu slot 7 `get_Status` (urutan slot: IInspectable 0–5, Id 6, Status 7).
/// Dipakai oleh `qs.rs` (`rad_wait`). Helper lama `async_results` dan `thumb_begin` sudah digantikan `media_worker.rs`.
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

/// Menyalin `src` ke `out` dengan terminator NUL (C `HStr`: dipotong bila terlalu panjang).
fn copy_u16_nul(src: &[u16], out: &mut [u16]) {
    if out.is_empty() {
        return;
    }
    let n = src.len().min(out.len() - 1);
    out[..n].copy_from_slice(&src[..n]);
    out[n] = 0;
}

/// Menyalin HSTRING ke buffer UTF-16 ber-NUL (C `HStr`).
pub fn h_str(h: &HSTRING, out: &mut [u16]) {
    let src: Vec<u16> = h.to_string().encode_utf16().collect();
    copy_u16_nul(&src, out);
}

/// Membandingkan dua string UTF-16 sampai NUL pertama (C `wcscmp` == 0).
pub fn wstr_eq(a: &[u16], b: &[u16]) -> bool {
    let la = a.iter().position(|&c| c == 0).unwrap_or(a.len());
    let lb = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    a[..la] == b[..lb]
}

/// Mendekode thumbnail dari aliran `ras` menjadi bitmap persegi `size` x `size` (C `DecodeArt`). None bila gagal atau sisi nol.
pub fn decode_art(ras: &IUnknown, size: i32) -> Option<IWICBitmapSource> {
    // SAFETY: ras adalah IRandomAccessStream yang valid; hasilnya IStream milik kita.
    let stream: IStream = unsafe { CreateStreamOverRandomAccessStream(ras).ok()? };
    decode_art_stream(&stream, size)
}

/// Mendekode sampul dari byte PNG/JPEG (dibaca pekerja GSMTC, media_worker.rs).
pub fn decode_art_bytes(bytes: &[u8], size: i32) -> Option<IWICBitmapSource> {
    // SAFETY: SHCreateMemStream menyalin `bytes` ke aliran memori baru.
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


