// Sumber: aethershell.cpp:1330–2635 (owner C2: media, item dan pil, mica, gambar pil).
// Status: kode lengkap; cargo check lib+bins lolos 2026-11-14; belum diuji runtime. Stub lintas-owner sudah diganti fungsi pub (widgets.rs, notch.rs).

use super::prelude::*;

use std::cell::{Cell, RefCell};

use windows::core::Interface;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::log::log;
use crate::sync::SyncCell;

use super::core_c1::{decode_art_bytes, icon_free, kill_timer, s, set_timer, sf, wstr_eq, MEDIA};
use super::media_worker;
use super::notch::notch_invalidate;
use super::state::{
    ART_PX, BAR_H, BAR_H_SEG, BAR_H_SMALL, G_COUNT, MAXITEMS, MAXPILLS, MODE, MODE_DOCK, MSG, NITEMS, P_CAL, P_SYS,
    SLOT, SLOT_SMALL, SMALL, TRAY_SLOT, TRAY_SLOT_SMALL, T_MEDIA, WG_SCALE,
};
use super::core_c1::{measure_text, APPS, SEARCH, TRAY_CLOCK};
use super::state::{
    DATE, DATE_SHORT, DESK_LAYER, DESK_Z_DIRTY, FG_VALID, FLY_OPEN, GAP, G_CENTER, G_LEFT, G_NOTE,
    G_RIGHT, G_TRAY, HAS_BAT, IT_APP, IT_BAT, IT_BELL, IT_CHEV, IT_CLOCK, IT_MEDIA_MAIN,
    IT_MEDIA_NEXT, IT_MEDIA_PLAY, IT_MEDIA_PREV, IT_NET, IT_SEARCH, IT_START, IT_TASKVIEW,
    IT_TCLOCK, IT_USB, IT_VOL, MARGIN_B, MODE_CLASSIC, MODE_SEGMENTED, NBOTTOM, PANEL_OPEN,
    PEEK, PILL_PAD, POP_OPEN, P_CLOCK, P_MEDIA, P_TOP, QUIET, TF_B, TF_HUGE, TF_SS, TF_TRAY, TF_TZ,
    TF_XS, TIME, TIME_TZ, TZ, USB_COUNT,
};
use windows::core::{w, PCWSTR};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetClassNameW, GetSystemMetrics, GetWindow, GetWindowLongPtrW, SetWindowPos,
    GWL_EXSTYLE, GW_HWNDPREV, HWND_BOTTOM, HWND_TOP, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, WS_EX_TOPMOST,
};
use windows::core::BOOL;
use windows::Win32::Foundation::LPARAM;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, ShowWindow, HWND_TOPMOST, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE,
};
use super::core_c1::{
    add_running_app, is_task_window, match_app, w12_invalidate, window_identity, WC,
};
use super::state::{
    DRAG_CAND, DRAG_ITEM, DRAG_ON, FULLSCREEN, FULLSCREEN_START_PEEK, HOT, MAXW, QUITTING, T_ANIM,
};
use crate::ui_logic::w12_should_show_pill;

// impor batch gambar (C++ 1854-2003)
use super::core_c1::{
    d2d_bitmap_bgra, draw_icon_at, fill_rr, glyph, icon_bitmap, rf, rgba, set_color, src_px,
    tile_margin, Icon, PALETTE, WIFI_Q,
};
use super::state::{
    BAT, BR, CHARGING, D2D, LIGHT, MUTE, NET, NET_BOTH, NET_ETH, NET_WIFI, RT, RT_GEN, START_BRUSH,
    TF_GLYPH, TF_GLYPH_MD, VOL, WIC,
};
use windows::Win32::Graphics::Imaging::{
    GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory, IWICPalette,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
};
// PORT: `windows::Foundation::Numerics` butuh fitur Cargo `Foundation_Numerics` (kini aktif di Cargo.toml).
// `Vec2` dan `Mat32` di bawah ber-`#[repr(C)]` dengan field dan urutan sama dengan
// `windows_numerics::Vector2` dan `Matrix3x2` (windows-numerics 0.2.0, bindings.rs). Vektor dikonversi ke tipe
// API D2D lewat `nv2!` (transmute; ukuran diperiksa kompiler), matriks lewat pointer cast.
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1Brush, ID2D1Geometry, ID2D1StrokeStyle, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_ROUNDED_RECT,
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Vec2 {
    pub X: f32,
    pub Y: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Mat32 {
    pub M11: f32,
    pub M12: f32,
    pub M21: f32,
    pub M22: f32,
    pub M31: f32,
    pub M32: f32,
}

/// Ubah `Vec2` lokal ke tipe `windows_numerics::Vector2` yang diminta API D2D (layout sama, 8 byte).
/// Harus dipanggil di dalam blok `unsafe` (pemanggil sudah `unsafe`, jadi macro tidak membungkus lagi).
macro_rules! nv2 {
    ($v:expr) => {{
        let v: Vec2 = $v;
        windows_numerics::Vector2 { X: v.X, Y: v.Y }
    }};
}

// ---- tipe item dan pil (aethershell.cpp:1483–1484) ----

/// Sumber: `struct Item` (:1483). Field `type` (kata kunci Rust) menjadi `ty`.
#[derive(Clone, Copy, Default)]
pub struct Item {
    pub ty: i32,
    pub app: i32,
    pub group: i32,
    pub pill: i32,
    pub x: f32,
    pub w: f32,
    pub hov: f32,
    pub dx: f32,
    pub act: f32,
}

/// Sumber: `struct Pill` (:1484).
#[derive(Clone, Copy, Default)]
pub struct Pill {
    pub h: HWND,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub ht: i32,
    pub want: bool,
    pub shown: bool,
    pub topped: bool,
    pub applied: RECT,
}

/// Sumber: `g_items[MAXITEMS]` (:1485). Panjang Vec menjadi MAXITEMS setelah `items_ensure()`;
/// jumlah entri aktif ada di `NITEMS` (sama seperti `g_nitems`).
pub static ITEMS: SyncCell<RefCell<Vec<Item>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Sumber: `g_pills[MAXPILLS]` (:1487). Panjang Vec menjadi MAXPILLS setelah `pills_ensure()`.
pub static PILLS: SyncCell<RefCell<Vec<Pill>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Pastikan `ITEMS` berisi MAXITEMS entri, setara array tetap `g_items`. Idempoten.
/// Pemakai harus memanggilnya sebelum mengindeks `ITEMS`.
pub fn items_ensure() {
    let mut v = ITEMS.borrow_mut();
    if v.len() < MAXITEMS as usize {
        v.resize(MAXITEMS as usize, Item::default());
    }
}

/// Pastikan `PILLS` berisi MAXPILLS entri. Idempoten. Pemakai harus memanggilnya sebelum mengindeks `PILLS`.
pub fn pills_ensure() {
    let mut v = PILLS.borrow_mut();
    if v.len() < MAXPILLS as usize {
        v.resize(MAXPILLS as usize, Pill::default());
    }
}

// ---- media (aethershell.cpp:1330–1475) ----

/// Sumber: `static int s_lines` di MediaLog (:1456).
static S_LINES: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

/// Sumber: MediaClear (:1330). Dipanggil saat shell keluar: pekerja GSMTC dihentikan dan status dikosongkan.
pub fn media_clear() {
    media_worker::stop();
    let had = MEDIA.borrow().has;
    if had {
        {
            let mut m = MEDIA.borrow_mut();
            m.has = false;
            m.title[0] = 0;
            m.artist[0] = 0;
            m.src[0] = 0;
            m.status = 0;
            m.art_seq = 0;
            icon_free(&mut m.art);
        }
        media_changed();
    }
}

/// Sumber: MediaTick (:1343). 2026-11-15: GSMTC tidak lagi dipoll di thread UI. Fungsi ini hanya memastikan
/// pekerja GSMTC (media_worker.rs) berjalan, lalu menerapkan snapshot yang sudah ada.
/// T_MEDIA berhenti setelah pekerja berjalan; bila pembuatan thread gagal, T_MEDIA (3 dtk) mencoba lagi.
pub fn media_tick() {
    if media_worker::start(MSG.get()) {
        kill_timer(T_MEDIA);
    }
    media_apply();
}

fn wide_into(s: &str, out: &mut [u16]) {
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

/// Menerapkan snapshot pekerja GSMTC ke `MEDIA` (dipanggil dari WM_W12_MEDIAEV lewat `media_event`).
/// Perubahan judul, artis, status, atau sampul: relayout + notch. Perubahan garis waktu saja: notch digambar ulang.
pub fn media_apply() {
    let Some(sn) = media_worker::take() else {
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
            wide_into(&sn.title, &mut t);
            wide_into(&sn.artist, &mut a);
            wide_into(&sn.app, &mut src);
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
            if m.tl_start != sn.tl_start || m.tl_end != sn.tl_end || m.tl_pos != sn.tl_pos || m.tl_upd != sn.tl_upd {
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
            media_worker::take_art(sn.art_seq).and_then(|b| decode_art_bytes(&b, ART_PX.get()))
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
        media_changed();
    } else if tl {
        notch_invalidate();
    }
}

/// Sumber: MediaChanged (aethershell.cpp:1791) = Relayout(); NotchMedia(). `notch_media` ada di notch.rs.
pub fn media_changed() {
    relayout();
    notch_media();
}

/// Sumber: MediaLog (:1454). Catatan dibatasi 60 baris per sesi; cmd 1 tidak dicatat.
pub(crate) fn media_log(cmd: i32, src: &str) {
    if cmd == 1 || S_LINES.get() >= 60 {
        return;
    }
    S_LINES.set(S_LINES.get() + 1);
    // Win32 GetLocalTime bersifat unsafe; hanya membaca jam sistem.
    let t = unsafe { GetLocalTime() };
    let line = format!(
        "{:02}:{:02}:{:02}.{:03} media {} from {}{}",
        t.wHour,
        t.wMinute,
        t.wSecond,
        t.wMilliseconds,
        if cmd == 0 { "sebelumnya" } else { "berikutnya" },
        src,
        if S_LINES.get() == 60 {
            " (batas catatan tercapai)"
        } else {
            ""
        }
    );
    log(&line);
}

/// Sumber: MediaCmd (:1467). cmd: 0 sebelumnya, 1 putar/jeda, 2 berikutnya.
/// 2026-11-15: perintah diantre ke pekerja GSMTC (media_worker.rs). Putar/jeda langsung dibalik di UI
/// agar tombol terasa responsif; status asli menyusul lewat event PlaybackInfoChanged.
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
            media_changed();
        }
    }
}

/// Seek ke posisi `frac` (0..1) pada garis waktu sesi aktif (dijalankan pekerja GSMTC).
pub fn media_seek(frac: f32) {
    if !MEDIA.borrow().has {
        return;
    }
    media_worker::send(media_worker::Cmd::Seek(frac));
}

// ---- widget dan ukuran dok (aethershell.cpp:1507–1526) ----

/// Widget slot index (`0..MAX_WIDGET_SLOTS`) for pill `pi`, or `-1` if not a desktop widget.
pub fn wg_idx(pi: i32) -> i32 {
    super::widgets::wg_slot_idx(pi)
}

/// Scale factor for widget pill `pi` (`1.0` for non-widgets).
pub fn wg_scale(pi: i32) -> f32 {
    let k = wg_idx(pi);
    if k < 0 {
        1.0
    } else {
        WG_SCALE.get().get(k as usize).copied().unwrap_or(1.0)
    }
}

/// Sumber: BarH (:1524).
/// The dock look: one floating capsule with the apps (Dock, and the lower part of "Top bar and dock").
pub fn dock_look() -> bool {
    matches!(MODE.get(), MODE_DOCK | super::state::MODE_SPLIT)
}

/// Are Start and the tray at the top of the screen? Panels then open downward.
pub fn bar_on_top() -> bool {
    super::state::BAR_TOP.get() && MODE.get() != super::state::MODE_SPLIT || MODE.get() == super::state::MODE_SPLIT
}

/// Height of the slim upper bar of "Top bar and dock".
pub fn slim_h() -> i32 {
    s(if SMALL.get() { 32.0 } else { 38.0 })
}

/// Screen space kept free for the taskbar: (at the top, at the bottom).
pub fn reserved() -> (i32, i32) {
    let floating = bar_h() + s(MARGIN_B as f32) + s(super::state::RESERVE_GAP as f32);
    let one = if MODE.get() == MODE_CLASSIC { bar_h() } else { floating };
    if MODE.get() == super::state::MODE_SPLIT {
        (slim_h(), floating)
    } else if bar_on_top() {
        (one, 0)
    } else {
        (0, one)
    }
}

pub fn bar_h() -> i32 {
    let v: i32 = if SMALL.get() {
        BAR_H_SMALL
    } else if dock_look() {
        60
    } else if MODE.get() == MODE_SEGMENTED {
        BAR_H_SEG
    } else {
        BAR_H
    };
    s(v as f32)
}

/// Sumber: SlotW (:1525).
pub fn slot_w() -> f32 {
    let v: i32 = if SMALL.get() {
        SLOT_SMALL
    } else if MODE.get() != MODE_CLASSIC {
        48
    } else {
        SLOT
    };
    sf(v as f32)
}

/// Sumber: TrayW (:1526).
pub fn tray_w() -> f32 {
    let v: i32 = if SMALL.get() {
        TRAY_SLOT_SMALL
    } else if dock_look() {
        36
    } else if MODE.get() == MODE_SEGMENTED {
        33
    } else {
        TRAY_SLOT
    };
    sf(v as f32)
}

// ---- tata letak dok dan pil (aethershell.cpp:1527–1722) ----

/// Sumber: `g_nsep` (:1488). Jumlah garis pemisah dok yang dipasang `place_bottom`.
pub static NSEP: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

/// Sumber: `g_sepX[G_COUNT]` (:1489). Posisi X garis pemisah dok, relatif ke pil dok.
pub static SEP_X: SyncCell<Cell<[f32; G_COUNT as usize]>> =
    SyncCell::new(Cell::new([0.0; G_COUNT as usize]));

/// Sumber: `MixC` (:1528). Campuran linear dua warna dengan faktor `t`.
pub fn mix_c(a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

/// Status fokus satu app (`g_apps[i].fg`). Indeks di luar daftar dianggap tidak fokus.
fn app_fg(i: i32) -> bool {
    let apps = APPS.borrow();
    usize::try_from(i).ok().and_then(|k| apps.get(k)).map_or(false, |a| a.fg)
}

/// Pin (`-1` bebas, `0` kiri, `1` kanan) dan jumlah jendela (`nw`) satu app. Borrow `APPS` dilepas sebelum kembali.
/// Indeks di luar daftar menghasilkan `(-1, 0)`, sehingga app itu tidak ditampilkan.
fn app_pin_nw(i: i32) -> (i32, i32) {
    let apps = APPS.borrow();
    match usize::try_from(i).ok().and_then(|k| apps.get(k)) {
        Some(a) => (a.pin, a.wins.len() as i32),
        None => (-1, 0),
    }
}

/// Sumber: `AddItem` (:1534). Menambah satu item ke `ITEMS`; diabaikan bila sudah penuh (`MAXITEMS`).
pub fn add_item(ty: i32, app: i32, group: i32, w: f32) {
    items_ensure();
    let n = NITEMS.get();
    if n >= MAXITEMS {
        return;
    }
    // indikator langsung sesuai status fokus; tata letak ulang tidak memicu animasi dari nol
    let act = if ty == IT_APP && app >= 0 && app < apps_count() && app_fg(app) { 1.0 } else { 0.0 };
    ITEMS.borrow_mut()[n as usize] = Item { ty, app, group, pill: -1, x: 0.0, w, hov: 0.0, dx: 0.0, act };
    NITEMS.set(n + 1);
}

/// Sumber: `NetSlotW` (:1543). Satu ikon jaringan saja, juga saat kabel + Wi-Fi (lihat DrawNet).
pub fn net_slot_w() -> f32 {
    tray_w()
}

/// Longest name shown next to an icon.
const LABEL_MAX: f32 = 132.0;

/// Name to show next to the icon of app `i`: only when names are on and the app is running.
pub fn app_label(i: i32) -> Option<String> {
    if !super::state::APP_LABELS.get() {
        return None;
    }
    APPS.borrow().get(i as usize).filter(|a| !a.wins.is_empty() && !a.name.is_empty()).map(|a| a.name.clone())
}

/// Width of an app on the taskbar: the icon, and its name when that is shown.
fn app_w(i: i32, slot: f32) -> f32 {
    app_label(i).map_or(slot, |n| {
        let _own = crate::lang::raw(); // names of programs are not translated
        (slot + measure_text(&n, TF_TRAY.borrow().as_ref()).min(sf(LABEL_MAX)) + sf(8.0)).ceil()
    })
}

/// Sumber: `BuildBottom` (:1548). Mengisi item dok bawah sesuai mode dan daftar app.
pub fn build_bottom() {
    let seg = MODE.get() == MODE_SEGMENTED;
    // Start, Search, Task View: di kiri bawah pada Segmented (pulau kiri) dan kiri pada Dock/Classic.
    let gs = G_NOTE;
    let slot = slot_w();
    add_item(IT_START, -1, gs, slot);
    if SEARCH.get() {
        add_item(IT_SEARCH, -1, gs, slot);
    }
    if super::state::BAR_TASKVIEW.get() {
        add_item(IT_TASKVIEW, -1, gs, slot);
    }
    let napps = apps_count();
    if seg {
        // 3-Island Floating Segmented Taskbar:
        // - Pulau kiri (G_NOTE): Start · Search · Task View
        // - Pulau tengah (G_LEFT | G_RUN): Pinned Apps + separator halus + Running Apps
        // - Pulau kanan (G_TRAY): Tray · Quick Settings · Bell · Clock
        let seg_split = super::core_c1::ini_int("shell", "segrun", 1) != 0;
        for i in 0..napps {
            let (pin, nw) = app_pin_nw(i);
            if pin >= 0 || (nw > 0 && !seg_split) {
                add_item(IT_APP, i, G_LEFT, app_w(i, slot));
            }
        }
        if seg_split {
            for i in 0..napps {
                let (pin, nw) = app_pin_nw(i);
                if pin < 0 && nw > 0 {
                    add_item(IT_APP, i, super::state::G_RUN, app_w(i, slot));
                }
            }
        }
    } else {
        // satu deret aplikasi mengikuti urutan (bisa digeser).
        // 2026-11-15 Dock: aplikasi berjalan yang tidak disematkan dipisah garis (G_RUN), seperti dok macOS.
        let dock_split = dock_look() && super::core_c1::ini_int("shell", "dockrun", 1) != 0;
        for i in 0..napps {
            let (pin, nw) = app_pin_nw(i);
            if pin >= 0 || (nw > 0 && !dock_split) {
                add_item(IT_APP, i, G_LEFT, app_w(i, slot));
            }
        }
        if dock_split {
            for i in 0..napps {
                let (pin, nw) = app_pin_nw(i);
                if pin < 0 && nw > 0 {
                    add_item(IT_APP, i, super::state::G_RUN, app_w(i, slot));
                }
            }
        }
    }
    // Widgets on the taskbar. Fixed widths, so nothing moves when a number changes.
    if super::state::BAR_STAT.get() {
        let w = measure_text("100%", TF_XS.borrow().as_ref()) + measure_text("RAM", TF_XS.borrow().as_ref());
        add_item(super::state::IT_STAT, -1, G_TRAY, w + sf(24.0));
    }
    if super::state::BAR_WEATHER.get() {
        add_item(super::state::IT_WEATHER, -1, G_TRAY, tray_w() + measure_text("-38\u{B0}", TF_TRAY.borrow().as_ref()) + sf(8.0));
    }
    add_item(IT_CHEV, -1, G_TRAY, sf(if SMALL.get() { 24.0 } else { 28.0 }));
    add_item(IT_NET, -1, G_TRAY, net_slot_w());
    add_item(IT_VOL, -1, G_TRAY, tray_w());
    if HAS_BAT.get() {
        let w = tray_w() + measure_text("100%", TF_TRAY.borrow().as_ref()) + sf(6.0);
        add_item(IT_BAT, -1, G_TRAY, w);
    }
    if USB_COUNT.get() > 0 {
        add_item(IT_USB, -1, G_TRAY, tray_w());
    }
    add_item(IT_BELL, -1, G_TRAY, tray_w() + sf(2.0));
    if TRAY_CLOCK.get() {
        // urutan desain: lonceng lalu jam dua baris "21.41 WIB" / "Kam, 5 Nov"
        let tw = measure_text(TIME_TZ.borrow().as_str(), TF_SS.borrow().as_ref());
        let dw = measure_text(DATE_SHORT.borrow().as_str(), TF_XS.borrow().as_ref());
        add_item(IT_TCLOCK, -1, G_TRAY, tw.max(dw) + sf(20.0));
    }
}

/// Sumber: `BuildTop` (:1574). Item pil atas: jam, lalu kontrol media bila ada judul atau artis.
pub fn build_top() {
    add_item(IT_CLOCK, -1, -1, 0.0);
    let show = {
        let m = MEDIA.borrow();
        m.has && (m.title[0] != 0 || m.artist[0] != 0)
    };
    if show {
        add_item(IT_MEDIA_MAIN, -1, -1, 0.0);
        add_item(IT_MEDIA_PREV, -1, -1, sf(34.0));
        add_item(IT_MEDIA_PLAY, -1, -1, sf(42.0));
        add_item(IT_MEDIA_NEXT, -1, -1, sf(34.0));
    }
}

/// Garis pemisah dok dipasang sebelum grup Left dan Tray (`sepBefore` di C, :1636).
fn dock_sep_before(g: i32) -> bool {
    g == G_TRAY || g == G_LEFT || g == super::state::G_RUN
}

/// Menaruh item grup `g` berurutan mulai `start` di pil `pill` (loop `g_items` di C). Mengembalikan X akhir.
fn place_group(g: i32, pill: i32, start: f32) -> f32 {
    let n = NITEMS.get().max(0) as usize;
    let mut items = ITEMS.borrow_mut();
    let mut ix = start;
    for it in items.iter_mut().take(n) {
        if it.group == g {
            it.pill = pill;
            it.x = ix;
            ix += it.w;
        }
    }
    ix
}

/// Sumber: `PlaceBottom` (:1585). Menghitung pil dan posisi item dok bawah: Classic (satu bar penuh),
/// Segmented (satu pil per grup), atau Dock (satu kapsul dengan garis pemisah). Mengisi `NSEP` dan `SEP_X`.
pub fn place_bottom() {
    items_ensure();
    pills_ensure();
    {
        let mut pills = PILLS.borrow_mut();
        for p in pills.iter_mut().take(NBOTTOM as usize) {
            p.want = false;
        }
    }
    NSEP.set(0);
    let mon = super::monitors::target_monitor().monitor;
    let mx = mon.left;
    let sw = (mon.right - mon.left).max(640);
    let my_bot = mon.bottom;
    let mode = MODE.get();
    let h = bar_h();
    let split = mode == super::state::MODE_SPLIT;
    let margin = s(if dock_look() { 12.0 } else { MARGIN_B as f32 });
    let y = if bar_on_top() && !split { mon.top + margin } else { my_bot - margin - h };
    let pad = sf(if dock_look() { 10.0 } else { PILL_PAD as f32 });
    let gap = sf(GAP as f32);
    let gc = G_COUNT as usize;
    let mut gw = [0.0f32; G_COUNT as usize];
    let mut has = [false; G_COUNT as usize];
    {
        let nitems = NITEMS.get().max(0) as usize;
        let items = ITEMS.borrow();
        for it in items.iter().take(nitems) {
            if it.group >= 0 && (it.group as usize) < gc {
                gw[it.group as usize] += it.w;
                has[it.group as usize] = true;
            }
        }
    }
    let ng = has.iter().filter(|&&b| b).count();
    if ng == 0 {
        return;
    }
    if mode == MODE_CLASSIC {
        // bar penuh menempel di bawah: grup di tengah, tray di kanan
        {
            let mut pills = PILLS.borrow_mut();
            let p0 = &mut pills[0];
            p0.x = mx;
            p0.y = if bar_on_top() { mon.top } else { my_bot - h };
            p0.w = sw;
            p0.ht = h;
            p0.want = true;
        }
        let gapc = sf(8.0);
        let mut block = 0.0f32;
        let mut nb = 0usize;
        for g in 0..G_TRAY as usize {
            if has[g] {
                block += gw[g];
                nb += 1;
            }
        }
        if nb > 1 {
            block += gapc * (nb - 1) as f32;
        }
        let mut ix = if super::state::ICONS_LEFT.get() { pad } else { ((sw as f32 - block) / 2.0).floor() };
        let mut k = 0usize;
        for g in 0..G_TRAY as usize {
            if !has[g] {
                continue;
            }
            if k > 0 {
                ix += gapc;
            }
            k += 1;
            ix = place_group(g as i32, 0, ix);
        }
        let tx = sw as f32 - pad - gw[G_TRAY as usize];
        place_group(G_TRAY, 0, tx);
        return;
    }
    if mode == MODE_SEGMENTED {
        // Centered 3-Island Floating Segmented Dock:
        // Island 0 (Start · Search · Task View) + 8 DIP gap + Island 1 (Pinned | Running Apps) + 8 DIP gap + Island 2 (Tray & Clock),
        // grouped tightly and centered horizontally as a cohesive dock.
        let seg_pad = sf(10.0);
        let sepw = sf(15.0);
        let seg_gap = sf(8.0).round() as i32;

        let left_w = if has[G_NOTE as usize] { (gw[G_NOTE as usize] + 2.0 * seg_pad).ceil() as i32 } else { 0 };
        let tray_w = if has[G_TRAY as usize] { (gw[G_TRAY as usize] + 2.0 * seg_pad).ceil() as i32 } else { 0 };

        let has_pinned = has[G_LEFT as usize];
        let has_run = has[super::state::G_RUN as usize];
        let mut center_inner = 0.0f32;
        if has_pinned {
            center_inner += gw[G_LEFT as usize];
        }
        if has_pinned && has_run {
            center_inner += sepw;
        }
        if has_run {
            center_inner += gw[super::state::G_RUN as usize];
        }
        let center_w = if center_inner > 0.0 { (center_inner + 2.0 * seg_pad).ceil() as i32 } else { 0 };

        let count = (left_w > 0) as i32 + (center_w > 0) as i32 + (tray_w > 0) as i32;
        let total_w = left_w + center_w + tray_w + seg_gap * (count - 1).max(0);
        let mut cur_x = mx + ((sw - total_w) / 2).max(sf(8.0).round() as i32);

        if left_w > 0 {
            {
                let mut pills = PILLS.borrow_mut();
                let pl = &mut pills[0];
                pl.x = cur_x;
                pl.y = y;
                pl.w = left_w;
                pl.ht = h;
                pl.want = true;
            }
            place_group(G_NOTE, 0, seg_pad);
            cur_x += left_w + seg_gap;
        }

        let mut sep_x = SEP_X.get();
        let mut nsep = 0usize;
        if center_w > 0 {
            {
                let mut pills = PILLS.borrow_mut();
                let pl = &mut pills[1];
                pl.x = cur_x;
                pl.y = y;
                pl.w = center_w;
                pl.ht = h;
                pl.want = true;
            }
            let mut ix = seg_pad;
            if has_pinned {
                ix = place_group(G_LEFT, 1, ix);
            }
            if has_pinned && has_run {
                sep_x[0] = ix + sepw * 0.5;
                nsep = 1;
                ix += sepw;
            }
            if has_run {
                let _ = place_group(super::state::G_RUN, 1, ix);
            }
            cur_x += center_w + seg_gap;
        }
        SEP_X.set(sep_x);
        NSEP.set(nsep as i32);

        if tray_w > 0 {
            {
                let mut pills = PILLS.borrow_mut();
                let pl = &mut pills[2];
                pl.x = cur_x;
                pl.y = y;
                pl.w = tray_w;
                pl.ht = h;
                pl.want = true;
            }
            place_group(G_TRAY, 2, seg_pad);
        }
        return;
    }
    if split {
        // The slim bar: Start, search, and task view on the left, the tray and the clock on the right.
        {
            let mut pills = PILLS.borrow_mut();
            let p = &mut pills[2];
            (p.x, p.y, p.w, p.ht, p.want) = (mx, mon.top, sw, slim_h(), true);
        }
        place_group(G_NOTE, 2, sf(8.0));
        place_group(G_TRAY, 2, sw as f32 - sf(8.0) - gw[G_TRAY as usize]);
        // They are placed; the dock below only has the apps.
        for g in [G_NOTE, G_TRAY] {
            has[g as usize] = false;
        }
        if !has.contains(&true) {
            return;
        }
    }
    // Dock: satu kapsul; garis pemisah setelah tombol sistem dan sebelum tray (desain)
    let sepw = sf(17.0);
    let gapg = sf(2.0);
    let mut total = 2.0 * pad;
    let mut kk = 0usize;
    for g in 0..gc {
        if has[g] {
            total += gw[g];
            if kk > 0 {
                total += if dock_sep_before(g as i32) { sepw } else { gapg };
            }
            kk += 1;
        }
    }
    let pw = total.ceil() as i32;
    {
        let mut pills = PILLS.borrow_mut();
        let p0 = &mut pills[0];
        p0.w = pw;
        p0.ht = h;
        p0.x = mx + (sw - pw) / 2;
        p0.y = y;
        p0.want = true;
    }
    let mut ix = pad;
    let mut k = 0usize;
    let mut sep_x = SEP_X.get();
    let mut nsep = 0usize;
    for g in 0..gc {
        if !has[g] {
            continue;
        }
        if k > 0 {
            if dock_sep_before(g as i32) {
                if nsep < gc {
                    sep_x[nsep] = ix + sepw / 2.0;
                    nsep += 1;
                }
                ix += sepw;
            } else {
                ix += gapg;
            }
        }
        k += 1;
        ix = place_group(g as i32, 0, ix);
    }
    SEP_X.set(sep_x);
    NSEP.set(nsep as i32);
}

/// Sumber: `PlaceTop` (:1653). Jam kiri atas dan kontrol media kanan atas, lalu `widgets_place`.
/// Catatan: loop juga menyentuh `IT_USB` (16 > `IT_MEDIA_MAIN`) seperti di C; lihat laporan.
pub fn place_top() {
    items_ensure();
    pills_ensure();
    let mon = super::monitors::target_monitor().monitor;
    let mx = mon.left;
    let my = mon.top + reserved().0;
    let sw = (mon.right - mon.left).max(640);
    let sh = (mon.bottom - mon.top).max(480);
    let m = s(22.0);
    {
        let mut pills = PILLS.borrow_mut();
        pills[P_CLOCK as usize].want = false;
        pills[P_MEDIA as usize].want = false;
    }
    let mut x = 0.0f32;
    let n = NITEMS.get().max(0) as usize;
    {
        let mut items = ITEMS.borrow_mut();
        for it in items.iter_mut().take(n) {
            if it.ty == IT_CLOCK {
                let tz_s = TZ.borrow();
                let tz_w = if tz_s.is_empty() {
                    0.0
                } else {
                    sf(7.0) + measure_text(tz_s.as_str(), TF_TZ.borrow().as_ref())
                };
                let tw = measure_text(TIME.borrow().as_str(), TF_HUGE.borrow().as_ref()) + tz_w;
                let dw = measure_text(DATE.borrow().as_str(), TF_B.borrow().as_ref());
                let pw = (sf(22.0) + tw.max(dw) + sf(26.0)).ceil() as i32;
                let mut pills = PILLS.borrow_mut();
                let p = &mut pills[P_CLOCK as usize];
                p.w = pw;
                p.ht = s(86.0);
                p.x = mx + m;
                p.y = my + m;
                p.want = true;
                it.pill = P_CLOCK;
                it.x = 0.0;
                it.w = pw as f32;
            } else if it.ty == IT_MEDIA_MAIN {
                let mut pills = PILLS.borrow_mut();
                let p = &mut pills[P_MEDIA as usize];
                p.w = s(392.0);
                p.ht = s(84.0);
                p.x = sw - m - p.w;
                p.y = my + m;
                p.want = true;
                let ctl = sf(34.0) + sf(42.0) + sf(34.0) + sf(12.0);
                it.pill = P_MEDIA;
                it.x = 0.0;
                it.w = p.w as f32 - ctl;
                x = it.w;
            } else if it.ty > IT_MEDIA_MAIN && it.group < 0 {
                // Only the media buttons; items of the tray also have higher numbers.
                it.pill = P_MEDIA;
                it.x = x;
                x += it.w;
            }
        }
    }
    widgets_place(sw, sh);
}

/// Sumber: `TopBlocked` (:1680). Pil atas hanya tampil saat desktop aktif. `PEEK` (uji --peek) selalu menampilkan.
pub fn top_blocked() -> bool {
    if PEEK.get() {
        return false;
    }
    FG_VALID.get() || POP_OPEN.get() || FLY_OPEN.get() || QUIET.get() || PANEL_OPEN.get() >= 0
}

/// Sumber: `DeskLayer` (:1690). Pil atas (indeks >= `P_TOP`) ikut lapisan desktop bila `DESK_LAYER` aktif.
pub fn desk_layer(i: i32) -> bool {
    DESK_LAYER.get() && i >= P_TOP
}

/// Sumber: `IsTopPillWnd` (:1693). True bila `h` adalah jendela pil atas (`P_TOP..MAXPILLS`).
pub fn is_top_pill_wnd(h: HWND) -> bool {
    if h.0.is_null() {
        return false;
    }
    let pills = PILLS.borrow();
    (P_TOP..MAXPILLS).any(|i| pills.get(i as usize).map_or(false, |p| p.h.0 == h.0))
}

/// Return the visible desktop widget pill (`P_TOP..MAXPILLS`) deepest in Z-order (closest to desktop).
pub fn lowest_visible_widget_pill() -> Option<HWND> {
    let handles: Vec<HWND> = {
        let pills = PILLS.borrow();
        (P_TOP..MAXPILLS)
            .filter_map(|i| pills.get(i as usize).map(|p| p.h))
            .filter(|h| !h.0.is_null() && unsafe { IsWindowVisible(*h) }.as_bool())
            .collect()
    };
    if handles.is_empty() {
        return None;
    }
    let mut last: Option<HWND> = None;
    let mut cur = unsafe { GetTopWindow(None) }.unwrap_or_default();
    let mut guard = 0;
    while !cur.0.is_null() && guard < 512 {
        if handles.contains(&cur) {
            last = Some(cur);
        }
        cur = unsafe { GetWindow(cur, GW_HWNDNEXT) }.unwrap_or_default();
        guard += 1;
    }
    last.or_else(|| handles.last().copied())
}

/// Sumber: `PillsToDesk` (:1699). Menyisipkan pil atas tepat di bawah jendela aplikasi nyata terbawah
/// (atau paling atas di band normal bila sedang di desktop), dan selalu di ATAS desktop + live wallpaper.
pub fn pills_to_desk(desk: Option<HWND>) {
    if !DESK_LAYER.get() {
        return;
    }
    // Salin handle lalu lepas borrow PILLS: SetWindowPos bisa mengirim pesan sinkron ke wndproc yang juga memakai PILLS.
    let handles: Vec<HWND> = {
        let pills = PILLS.borrow();
        (P_TOP..MAXPILLS)
            .filter_map(|i| pills.get(i as usize).map(|p| p.h))
            .filter(|h| !h.0.is_null())
            .collect()
    };
    if handles.is_empty() {
        return; // pil belum dibuat: tanda tetap terpasang untuk pemanggilan berikutnya
    }
    DESK_Z_DIRTY.set(false);
    let desk_h: HWND = match desk {
        Some(d) if !d.0.is_null() => d,
        // Our own desktop first: while the UWP host runs, Explorer's "Progman" sits below it.
        _ if !DESK.get().0.is_null() => DESK.get(),
        _ => unsafe { FindWindowW(w!("Progman"), PCWSTR::null()) }.unwrap_or_default(),
    };
    let shell_h = unsafe { windows::Win32::UI::WindowsAndMessaging::GetShellWindow() };
    let me = std::process::id();

    // Top-down scan across non-topmost windows: find the lowest visible, non-minimized, non-cloaked real
    // application window. This is immune to hidden windows, WorkerW reordering, or Wallpaper Engine raising its layer.
    let mut lowest_app = HWND::default();
    let mut cur = unsafe { GetTopWindow(None) }.unwrap_or_default();
    let mut guard = 0;
    while !cur.0.is_null() && guard < 512 {
        guard += 1;
        let next = unsafe { GetWindow(cur, GW_HWNDNEXT) }.unwrap_or_default();
        let ex = unsafe { GetWindowLongPtrW(cur, GWL_EXSTYLE) } as u32;
        if (ex & WS_EX_TOPMOST.0) != 0 {
            cur = next;
            continue;
        }
        if cur == desk_h
            || cur == DESK.get()
            || cur == shell_h
            || is_top_pill_wnd(cur)
            || super::wallapps::is_wallapps_layer(cur)
        {
            cur = next;
            continue;
        }
        if !unsafe { IsWindowVisible(cur) }.as_bool() || unsafe { IsIconic(cur) }.as_bool() {
            cur = next;
            continue;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(cur, Some(&mut pid)) };
        if pid == me {
            cur = next;
            continue;
        }
        let mut rc = RECT::default();
        if unsafe { GetWindowRect(cur, &mut rc) }.is_err() || rc.right <= rc.left || rc.bottom <= rc.top {
            cur = next;
            continue;
        }
        let mut cloaked: u32 = 0;
        let _ = unsafe {
            windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
                cur,
                windows::Win32::Graphics::Dwm::DWMWA_CLOAKED,
                &mut cloaked as *mut u32 as *mut std::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            )
        };
        if cloaked != 0 {
            cur = next;
            continue;
        }
        if (ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0))
            == (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0)
        {
            cur = next;
            continue;
        }
        let mut cls = [0u16; 32];
        let n = unsafe { GetClassNameW(cur, &mut cls) }.clamp(0, cls.len() as i32) as usize;
        let cls_s = String::from_utf16_lossy(&cls[..n]);
        if matches!(cls_s.as_str(), "WorkerW" | "Progman" | "AetherRSDesktop") {
            cur = next;
            continue;
        }
        if super::wallapps::is_wallpaper_app_window(cur) {
            let st = unsafe { GetWindowLongPtrW(cur, GWL_STYLE) } as u32;
            if (st & WS_CAPTION.0) == 0 {
                cur = next;
                continue;
            }
        }
        lowest_app = cur;
        cur = next;
    }

    let after = if lowest_app.0.is_null() { HWND_TOP } else { lowest_app };
    let fl = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    let mut prev = after;
    for h in &handles {
        let _ = unsafe { SetWindowPos(*h, Some(prev), 0, 0, 0, 0, fl) };
        prev = *h;
    }
    if super::wallapps::wallapps_active() {
        // Keep `live` strictly below the lowest widget pill and Wallpaper Engine strictly below `live`.
        super::wallapps::wallapps_place_below(prev);
    }
}

/// Sumber: `g_pressed` (aethershell.cpp:1490). Indeks item yang sedang ditekan; `-1` bila tidak ada.
pub static PRESSED: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

/// Sumber: `static bool g_layoutDirty` (aethershell.cpp:1794). Diset bila susunan app/item berubah dan perlu `relayout`.
pub static LAYOUT_DIRTY: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// Pengganti `g_napps`. Sumber kebenaran tunggal adalah `APPS.len()`; `NAPPS` (state.rs) tidak pernah diisi.
pub fn apps_count() -> i32 {
    APPS.borrow().len() as i32
}

/// Pengganti `EqualRect`.
pub fn rect_eq(a: &RECT, b: &RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}

// GlowUpdate (aethershell.cpp:2579) sekarang diport di bagian akhir file ini (`glow_update`).

/// Sumber: `ApplyPills` (aethershell.cpp:1724). Menampilkan/menyembunyikan pil dan memasang posisinya.
pub fn apply_pills(repaint: bool) {
    if QUITTING.get() {
        return;
    }
    pills_ensure();
    if DESK_Z_DIRTY.get() {
        pills_to_desk(None); // sebelum pil pertama kali tampil
    }
    super::personal::on_fullscreen(FULLSCREEN.get());
    let mut repaint = repaint;
    for i in 0..MAXPILLS {
        let iu = i as usize;
        // Salinan (Pill: Copy) agar tidak ada borrow `PILLS` yang aktif saat memanggil API Win32.
        let p = PILLS.borrow()[iu];
        if p.h.0.is_null() {
            continue;
        }
        let mut vis = w12_should_show_pill(
            p.want,
            FULLSCREEN.get(),
            FULLSCREEN_START_PEEK.get(),
            i < NBOTTOM,
        );
        if vis && i >= P_TOP && !DESK_LAYER.get() {
            vis = !top_blocked();
        }
        if vis {
            let r = RECT { left: p.x, top: p.y, right: p.x + p.w, bottom: p.y + p.ht };
            if !p.shown || !rect_eq(&r, &p.applied) {
                // Naik ke puncak band topmost hanya saat pertama kali tampil. Tampil ulang/ubah ukuran berikutnya
                // memakai SWP_NOZORDER agar pil tidak melompati Quick Settings atau flyout yang sudah terbuka.
                // Pil lapisan desktop tidak pernah diubah urutan Z-nya di sini (PillsToDesk yang mengatur).
                let mut fl = SWP_NOACTIVATE | SWP_SHOWWINDOW;
                if p.topped || desk_layer(i) {
                    fl = fl | SWP_NOZORDER;
                }
                let _ = unsafe { SetWindowPos(p.h, Some(HWND_TOPMOST), p.x, p.y, p.w, p.ht, fl) };
                {
                    let mut pills = PILLS.borrow_mut();
                    pills[iu].topped = true;
                    pills[iu].applied = r;
                }
                repaint = true;
            }
            if repaint {
                w12_invalidate(p.h, None, false);
            }
        } else if p.shown {
            let _ = unsafe { ShowWindow(p.h, SW_HIDE) };
        }
        PILLS.borrow_mut()[iu].shown = vis;
    }
    widgets_visibility();
    glow_update();
    notch_sync();
    super::mirror::arrange();
}

/// Sumber: `InvalidatePills` (aethershell.cpp:1757). Menggambar ulang pil yang sedang tampil.
pub fn invalidate_pills(bottom: bool, top: bool) {
    pills_ensure();
    for i in 0..MAXPILLS {
        let want = if i < NBOTTOM { bottom } else { i >= P_TOP && top };
        let p = PILLS.borrow()[i as usize];
        if want && !p.h.0.is_null() && p.shown {
            w12_invalidate(p.h, None, false);
        }
    }
}

/// Sumber: `Relayout` (aethershell.cpp:1765). Menyusun ulang item dan pil, lalu memasangnya.
pub fn relayout() {
    if QUITTING.get() {
        return;
    }
    items_ensure();
    // Simpan hover dan tipe/app item HOT lebih dulu (pengganti `saved[]`, `hotType`, `hotApp`), karena NITEMS direset.
    let hot = HOT.get();
    let n_old = NITEMS.get();
    let mut hot_type = -1;
    let mut hot_app = -1;
    let mut saved: Vec<(i32, i32, f32)> = Vec::new();
    {
        let items = ITEMS.borrow();
        if hot >= 0 && hot < n_old {
            hot_type = items[hot as usize].ty;
            hot_app = items[hot as usize].app;
        }
        for it in items.iter().take(n_old as usize) {
            if it.hov > 0.001 {
                saved.push((it.ty, it.app, it.hov));
            }
        }
    }
    NITEMS.set(0);
    build_bottom();
    build_top();
    place_bottom();
    place_top();
    let n = NITEMS.get() as usize;
    {
        let mut items = ITEMS.borrow_mut();
        for it in items.iter_mut().take(n) {
            it.dx = it.x;
        }
    }
    DRAG_ON.set(false);
    DRAG_CAND.set(false);
    DRAG_ITEM.set(-1);
    HOT.set(-1);
    PRESSED.set(-1);
    {
        let mut items = ITEMS.borrow_mut();
        for i in 0..n {
            let it = &mut items[i];
            for &(t, a, h) in &saved {
                if it.ty == t && it.app == a {
                    it.hov = h;
                }
            }
            if it.ty == hot_type && it.app == hot_app {
                HOT.set(i as i32);
            }
        }
    }
    apply_pills(true);
}

/// Sumber: `EnumWin` (aethershell.cpp:1795). Callback `EnumWindows`: mengaitkan jendela tugas ke app.
/// `lp` berisi HWND jendela latar depan (pengganti parameter `fgp`).
unsafe extern "system" fn enum_win(h: HWND, lp: LPARAM) -> BOOL {
    if !is_task_window(h) {
        return BOOL(1);
    }
    let Some(w) = window_identity(h) else {
        return BOOL(1);
    };
    // Tidak ada borrow APPS yang ditahan saat memanggil match/add: keduanya membaca dan menulis APPS sendiri.
    let i = match match_app(&w) {
        Some(i) => i,
        None => match add_running_app(&w, h) {
            Some(i) => {
                LAYOUT_DIRTY.set(true);
                i
            }
            None => return BOOL(1),
        },
    };
    let mut apps = APPS.borrow_mut();
    if let Some(a) = apps.get_mut(i) {
        if (a.wins.len() as i32) < MAXW {
            a.wins.push(h);
        }
        if h.0 as isize == lp.0 {
            a.fg = true;
        }
    }
    BOOL(1)
}

/// Sumber: `AppsSignature` (aethershell.cpp:1812). Sidik jari keadaan app untuk mendeteksi perubahan.
pub fn apps_signature() -> u32 {
    let apps = APPS.borrow();
    let mut h: u32 = 2166136261u32 ^ (apps.len() as u32);
    for a in apps.iter() {
        let bits = ((a.wins.len() as u32) << 2) | (a.fg as u32) | ((a.flash as u32) << 1);
        h = (h ^ bits).wrapping_mul(16777619u32);
    }
    h
}

/// Sumber: `RefreshWindows` (aethershell.cpp:1820). Memindai jendela tugas, menyusun ulang app, lalu memperbarui tampilan.
pub fn refresh_windows() {
    let sig0 = apps_signature();
    {
        let mut wc = WC.borrow_mut();
        for e in wc.iter_mut() {
            e.seen = false;
        }
    }
    // Catat status "berjalan" lalu kosongkan daftar jendela; `enum_win` mengisinya lagi.
    let was_running: Vec<bool> = {
        let mut apps = APPS.borrow_mut();
        let v: Vec<bool> = apps.iter().map(|a| !a.wins.is_empty()).collect();
        for a in apps.iter_mut() {
            a.wins.clear();
            a.fg = false;
        }
        v
    };
    let before = was_running.len();
    let fg = unsafe { GetForegroundWindow() };
    let _ = unsafe { EnumWindows(Some(enum_win), LPARAM(fg.0 as isize)) };
    {
        let apps = APPS.borrow();
        for i in 0..before.min(apps.len()) {
            if apps[i].pin < 0 && was_running[i] != !apps[i].wins.is_empty() {
                LAYOUT_DIRTY.set(true);
            }
        }
    }
    // Buang app yang tidak berjalan, kecuali pin Start (pin >= 0 atau spin != 0). Indeks tidak dinaikkan saat hapus.
    let mut i = 0usize;
    loop {
        if i >= APPS.borrow().len() {
            break;
        }
        let remove = {
            let mut apps = APPS.borrow_mut();
            let a = &mut apps[i];
            if a.fg || a.wins.is_empty() {
                a.flash = false;
            }
            a.pin < 0 && a.spin == 0 && a.wins.is_empty()
        };
        if remove {
            let mut gone = APPS.borrow_mut().remove(i);
            icon_free(&mut gone.icon);
            LAYOUT_DIRTY.set(true);
        } else {
            i += 1;
        }
    }
    WC.borrow_mut().retain(|e| e.seen);
    super::compat::buttons_sync();
    let sig_changed = apps_signature() != sig0;
    if LAYOUT_DIRTY.get() {
        LAYOUT_DIRTY.set(false);
        relayout();
    } else if sig_changed {
        invalidate_pills(true, false); // gambar ulang hanya bila ada perubahan
    }
    if sig_changed {
        start_lists_invalidate();
        set_timer(T_ANIM, 15); // indikator aktif ikut dianimasikan
    }
}


