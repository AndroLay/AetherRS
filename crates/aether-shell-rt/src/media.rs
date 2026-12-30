//! What is playing: title, cover, position, and the buttons for it.

use std::ffi::c_void;
use windows::Win32::Graphics::Imaging::{
    GUID_WICPixelFormat32bppPBGRA, IWICBitmap, IWICBitmapClipper, IWICBitmapDecoder, IWICBitmapFrameDecode,
    IWICBitmapScaler, IWICBitmapSource, IWICFormatConverter, WICBitmapCacheOnLoad, WICBitmapDitherTypeNone,
    WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand, WICRect,
};
use windows::Win32::System::Com::IStream;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::WinRT::CreateStreamOverRandomAccessStream;
use windows_numerics::Matrix3x2;
use crate::{hooks, media_worker};
use crate::drawing::{RT, WIC, rf};
use crate::icons::{Icon, icon_bitmap, icon_free};
use crate::ids::T_MEDIA;
use crate::paths::{copy_wide, path_file_part};
use crate::prelude::*;
use crate::programs::APPS;
use crate::win::{MSG, kill_timer, s, sf};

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
    if crate::media_worker::start(MSG.get()) {
        kill_timer(T_MEDIA);
    }
    media_apply_shared();
}

pub(super) fn wide_into_buf(s: &str, out: &mut [u16]) {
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
/// without pulling the dock into Island.
pub fn media_apply_shared() {
    let Some(sn) = crate::media_worker::take() else {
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
            crate::media_worker::take_art(sn.art_seq).and_then(|b| decode_art_bytes(&b, ART_PX.get()))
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
        crate::hooks::relayout();
        crate::hooks::notch_media();
        crate::hooks::widgets_second_timer();
        crate::hooks::widgets_on_second();
    } else if tl {
        crate::hooks::notch_invalidate();
        crate::hooks::widgets_on_second();
    }
}

/// The function in slot `idx` of the vtable of COM object `this` (slots 0–5 = IUnknown + IInspectable).
pub(super) unsafe fn vtbl_slot(this: *mut c_void, idx: usize) -> *const c_void {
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
pub(super) fn copy_u16_nul(src: &[u16], out: &mut [u16]) {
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

pub(super) fn decode_art_stream(stream: &IStream, size: i32) -> Option<IWICBitmapSource> {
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

pub(super) static S_MEDIA_LOG_LINES: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

/// True when the active media session has a real decoded thumbnail (never a stale previous cover).
pub fn media_has_art() -> bool {
    ART_PX.get() != 0 && MEDIA.borrow().art.src.is_some()
}

/// Media cover art in a proportionally rounded box. Draws nothing (clean empty slot) when there is no thumbnail.
pub fn draw_art(x: f32, y: f32, s: f32) {
    let bmp = {
        let mut m = MEDIA.borrow_mut();
        icon_bitmap(&mut m.art)
    };
    let art_px = ART_PX.get();
    let Some(b) = bmp.filter(|_| art_px != 0) else {
        return;
    };
    let rt_g = RT.borrow();
    let Some(rt) = rt_g.as_ref() else { return };
    let Ok(bb) = (unsafe { rt.CreateBitmapBrush(&b, None, None) }) else { return };
    let k = s / art_px as f32;
    let mx = Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: x, M32: y };
    unsafe {
        bb.SetTransform(&mx);
        bb.SetInterpolationMode(D2D1_BITMAP_INTERPOLATION_MODE_LINEAR);
    }
    let rad = (s * 0.22).clamp(sf(4.0), sf(12.0));
    let rr = D2D1_ROUNDED_RECT { rect: rf(x, y, x + s, y + s), radiusX: rad, radiusY: rad };
    let brush: &ID2D1Brush = &bb;
    unsafe { rt.FillRoundedRectangle(&rr, brush) };
}

/// Name of the program that plays media ("Spotify"), cut to `cch - 1` chars.
pub fn media_source_name(cch: usize) -> String {
    let s = from_wide(&MEDIA.borrow().src);
    if s.is_empty() {
        return String::new();
    }
    let ls = s.to_lowercase();
    for a in APPS.borrow().iter() {
        if (!a.aumid.is_empty() && a.aumid.to_lowercase() == ls)
            || (!a.exe.is_empty() && path_file_part(&a.exe).to_lowercase() == ls)
        {
            return copy_wide(&a.name, cch);
        }
    }
    let known: &[(&str, &str)] = &[
        ("msedge", "Microsoft Edge"),
        ("chrome", "Google Chrome"),
        ("308046b0af4a39cb", "Firefox"),
        ("brave", "Brave"),
        ("opera", "Opera"),
        ("vlc", "VLC"),
        ("microsoft.zunevideo", "Film & TV"),
        ("microsoft.zunemusic", "Media Player"),
        ("microsoft.media.player", "Media Player"),
    ];
    for (k, name) in known {
        if ls == *k || ls.starts_with(&format!("{k}_")) || ls.starts_with(&format!("{k}.exe")) {
            return copy_wide(name, cch);
        }
    }
    if ls.contains("zen") && (ls.len() == 16 || ls.ends_with("zen.exe")) {
        return copy_wide("Zen", cch);
    }
    let base = match s.rfind('!') {
        Some(i) => &s[i + 1..],
        None => path_file_part(&s),
    };
    let mut out = copy_wide(base, cch);
    if let Some(d) = out.rfind('.') {
        if out[d..].eq_ignore_ascii_case(".exe") {
            out.truncate(d);
        }
    }
    if let Some(c) = out.chars().next() {
        let up: String = c.to_uppercase().collect();
        out.replace_range(..c.len_utf8(), &up);
    }
    out
}

pub fn media_log(cmd: i32, src: &str) {
    if cmd == 1 || S_MEDIA_LOG_LINES.get() >= 60 {
        return;
    }
    S_MEDIA_LOG_LINES.set(S_MEDIA_LOG_LINES.get() + 1);
    let t = unsafe { GetLocalTime() };
    let line = format!(
        "{:02}:{:02}:{:02}.{:03} media {} from {}{}",
        t.wHour,
        t.wMinute,
        t.wSecond,
        t.wMilliseconds,
        if cmd == 0 { "previous" } else { "next" },
        src,
        if S_MEDIA_LOG_LINES.get() == 60 { " (no more lines are logged)" } else { "" }
    );
    log(&line);
}

/// cmd: 0 previous, 1 play/pause, 2 next.
pub fn media_cmd(cmd: i32, src: &str) {
    media_log(cmd, src);
    if !MEDIA.borrow().has {
        return;
    }
    let c = match cmd {
        0 => media_worker::Cmd::Prev,
        1 => media_worker::Cmd::Toggle,
        _ => media_worker::Cmd::Next,
    };
    media_worker::send(c);
    if cmd == 1 {
        let flipped = {
            let mut m = MEDIA.borrow_mut();
            match m.status {
                4 => {
                    m.status = 5;
                    true
                }
                5 => {
                    m.status = 4;
                    true
                }
                _ => false,
            }
        };
        if flipped {
            hooks::relayout();
            hooks::notch_media();
        }
    }
}

/// Seeks to `frac` (0..1) of the active GSMTC session timeline.
pub fn media_seek(frac: f32) {
    if !MEDIA.borrow().has {
        return;
    }
    media_worker::send(media_worker::Cmd::Seek(frac));
}

/// Focuses the program playing media (by AUMID or exe name).
pub fn focus_media_source() {
    let src = from_wide(&MEDIA.borrow().src);
    let target = {
        let apps = APPS.borrow();
        apps.iter()
            .find(|a| {
                if a.wins.is_empty() || src.is_empty() {
                    return false;
                }
                let mut m = !a.aumid.is_empty() && a.aumid.eq_ignore_ascii_case(&src);
                if !m && !a.exe.is_empty() {
                    let file = a.exe.rsplit(|c: char| c == '\\' || c == '/' || c == ':').next().unwrap_or("");
                    m = file.eq_ignore_ascii_case(&src);
                }
                m
            })
            .map(|a| a.wins[0])
    };
    match target {
        Some(h) => hooks::activate_window(h),
        None if !src.is_empty() => hooks::shell_open(&format!("shell:AppsFolder\\{src}")),
        None => media_cmd(1, "dock"),
    }
}

// ---- Global C1: media (WinRT via crate windows::Media::Control) ----
pub static ART_PX: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static MEDIA_EV: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static MEDIA_WANT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
