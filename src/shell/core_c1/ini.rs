// Inti shell AetherRS (C1): INI, tema, palet, aksen, DPI, timer, pembaruan jendela berlapis, helper gambar D2D/DWrite, ikon, dan model aplikasi.
// Sumber: aethershell.cpp 1–1329. Status: kode lengkap; cargo check lib+bins lolos 2026-11-14; belum diuji runtime.

use super::prelude::*;

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::io::Write;

use windows::core::{IUnknown, Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, HANDLE, HWND, LPARAM, PROPERTYKEY, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1Brush, ID2D1DCRenderTarget, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_DRAW_TEXT_OPTIONS, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteTextFormat, DWRITE_MEASURING_MODE_NATURAL, DWRITE_TEXT_METRICS,
};
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, InvalidateRect, ReleaseDC, SelectObject,
    UpdateWindow, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
};
use windows::Win32::Graphics::Imaging::{
    IWICBitmapSource, IWICPalette, GUID_WICPixelFormat32bppPBGRA, WICBitmapInterpolationModeFant,
};
use windows::Win32::Storage::FileSystem::{
    GetFileAttributesW, GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    INVALID_FILE_ATTRIBUTES,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, IBindCtx, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ,
};
use windows::Win32::System::SystemInformation::GetWindowsDirectoryW;
use windows::Win32::UI::Shell::{
    IShellItem, IShellItem2, IShellItemImageFactory, IShellLinkW, SHCreateItemFromParsingName,
    ShellLink, SIGDN_NORMALDISPLAY, SIIGBF_ICONONLY,
};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, FindWindowExW, GetClassLongPtrW, GetClassNameW, GetPropW, GetWindow, GetWindowLongW,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, KillTimer,
    PostMessageW, PrivateExtractIconsW, SendMessageTimeoutW, SendMessageW, SetPropW, SetTimer,
    GCLP_HICON, GW_OWNER, GWL_EXSTYLE, HICON, ICON_BIG, ICON_SMALL2, SMTO_ABORTIFHUNG, WM_GETICON,
    WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

use super::flyout::bat_hist_note;
use super::state::{
    BR, DESK_LAYER, DPI, DW, FILES_OWN, GLASS, GLASS_OK, ICON_PX, ICON_PX_SM, INI, LIGHT,
    MEMDC, MICA_FULLSCREEN_SNAPSHOT, MODE, MODE_DOCK, MODE_SEGMENTED, MSG, NOTCH_HUD, NOTCH_ON,
    ORIG_AUTO_HIDE, RT, RT_GEN, SMALL, THEME_PREF, T_TRIM, WIC, WIDGETS, WIN_KEY, WM_W12_RENDER,
    APPS_TXT, MAXAPPS, MAXWC, NOTE_APP, PK_AUMID, PK_TARGET,
};
use crate::reg;
use windows::core::{implement, BOOL, HRESULT};
use windows::Win32::Media::Audio::{
    eConsole, eRender, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDIO_VOLUME_NOTIFICATION_DATA,
};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use super::state::{DEV_ENUM, EP_VOL, MUTE, VOL, WM_VOLCHG};
use super::state::{
    ETH_DESC, ETH_IP, ETH_NAME, ETH_SPEED, NET, NET_BOTH, NET_ETH, NET_ETH_OK, NET_NONE,
    NET_NOTIFY, NET_WIFI, SSID, WM_NETCHG,
};
use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, GET_ADAPTERS_ADDRESSES_FLAGS, GetAdaptersAddresses,
    IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, IP_ADAPTER_ADDRESSES_LH,
    MIB_IPINTERFACE_ROW, MIB_NOTIFICATION_TYPE, NotifyIpInterfaceChange,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, AF_UNSPEC, SOCKADDR_IN};
use crate::sync::SyncCell;
use crate::ui_logic::{w12_decode_windows_accent, w12_tint_surface, W12Rgb8};
use crate::wide::{from_pcwstr, from_wide, pcw, to_wide, to_wide_z};
// Baterai, jam, dan media (C 1066–1329).
use crate::ui_logic::w12_battery_alert;
use std::sync::atomic::{AtomicI32, Ordering};
use windows::core::{w, HSTRING};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, MediaPropertiesChangedEventArgs,
    PlaybackInfoChangedEventArgs,
};
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{
    GetDateFormatEx, GetLocaleInfoEx, GetUserDefaultLocaleName, DATE_LONGDATE, DATE_SHORTDATE,
    ENUM_DATE_FORMATS_FLAGS, LOCALE_STIMEFORMAT,
};
use windows::Win32::Graphics::Imaging::{
    IWICBitmap, IWICBitmapClipper, IWICBitmapDecoder, IWICBitmapFrameDecode, IWICBitmapScaler,
    IWICFormatConverter, WICBitmapCacheOnLoad, WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand, WICRect,
};
use windows::Win32::System::Com::IStream;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::WinRT::CreateStreamOverRandomAccessStream;
use super::state::{
    BAT, CHARGING, DATE, DATE_SHORT, HAS_BAT, MEDIA_EV, MEDIA_WANT, TIME, TIME_TZ, TZ, T_MEDIA,
    T_MEDIA_FAST, WM_W12_MEDIAEV,
};

// ---------------------------------------------------------------- FFI INI (deviasi, lihat files/bar.rs)

// Fitur `Win32_System_WindowsProgramming` sudah aktif di Cargo.toml; fungsi INI tetap dideklarasikan langsung (FFI).
// Signature sama dengan windows 0.61.3 (kernel32).
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetPrivateProfileIntW(lp_app_name: *const u16, lp_key_name: *const u16, n_default: i32, lp_file_name: *const u16) -> u32;
    fn GetPrivateProfileStringW(lp_app_name: *const u16, lp_key_name: *const u16, lp_default: *const u16, lp_returned_string: *mut u16, n_size: u32, lp_file_name: *const u16) -> u32;
    fn WritePrivateProfileStringW(lp_app_name: *const u16, lp_key_name: *const u16, lp_string: *const u16, lp_file_name: *const u16) -> i32;
}

/// `GetPrivateProfileIntW(section, key, def, g_ini)` (`aethershell.cpp:141`).
pub fn ini_int(section: &str, key: &str, default: i32) -> i32 {
    let file = to_wide_z(&INI.borrow());
    let sec = to_wide_z(section);
    let k = to_wide_z(key);
    unsafe { GetPrivateProfileIntW(sec.as_ptr(), k.as_ptr(), default, file.as_ptr()) as i32 }
}

/// `GetPrivateProfileStringW(section, key, def, buf, cap, g_ini)`; hasil dipotong sepanjang nilai yang dikembalikan API.
pub fn ini_string(section: &str, key: &str, default: &str, cap: usize) -> String {
    let file = to_wide_z(&INI.borrow());
    let sec = to_wide_z(section);
    let k = to_wide_z(key);
    let d = to_wide_z(default);
    let mut buf = vec![0u16; cap];
    let n = unsafe {
        GetPrivateProfileStringW(
            sec.as_ptr(),
            k.as_ptr(),
            d.as_ptr(),
            buf.as_mut_ptr(),
            cap as u32,
            file.as_ptr(),
        )
    };
    from_wide(&buf[..(n as usize).min(cap)])
}

/// `WritePrivateProfileStringW(section, key, value, g_ini)`.
pub fn ini_write(section: &str, key: &str, value: &str) -> bool {
    let file = to_wide_z(&INI.borrow());
    let sec = to_wide_z(section);
    let k = to_wide_z(key);
    let v = to_wide_z(value);
    unsafe { WritePrivateProfileStringW(sec.as_ptr(), k.as_ptr(), v.as_ptr(), file.as_ptr()) != 0 }
}

/// `WritePrivateProfileStringW(section, key, NULL, g_ini)`: menghapus kunci (`RestoreNativeTaskbar`, aethershell.cpp:2943).
pub fn ini_delete(section: &str, key: &str) -> bool {
    let file = to_wide_z(&INI.borrow());
    let sec = to_wide_z(section);
    let k = to_wide_z(key);
    unsafe { WritePrivateProfileStringW(sec.as_ptr(), k.as_ptr(), std::ptr::null(), file.as_ptr()) != 0 }
}

// ---------------------------------------------------------------- global milik C1 (tidak ada di state.rs)

/// `g_search` (`aethershell.cpp:119`).
pub static SEARCH: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
/// `g_trayClock` (`aethershell.cpp:119`).
pub static TRAY_CLOCK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
/// `g_wallpaperTint` (`aethershell.cpp:180`).
pub static WALLPAPER_TINT: SyncCell<Cell<W12Rgb8>> =
    SyncCell::new(Cell::new(W12Rgb8 { r: 0, g: 120, b: 212 }));
/// `g_themeVeilBase` dan `g_themePanelBase` (`aethershell.cpp:181`).
pub static THEME_VEIL_BASE: SyncCell<Cell<D2D1_COLOR_F>> = SyncCell::new(Cell::new(ZERO_COLOR));
pub static THEME_PANEL_BASE: SyncCell<Cell<D2D1_COLOR_F>> = SyncCell::new(Cell::new(ZERO_COLOR));

const ZERO_COLOR: D2D1_COLOR_F = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

/// Palet desain (`struct Palette`, `aethershell.cpp:175`; global `C` di baris 179): 22 warna.
/// Jangan memegang borrow `PALETTE` melewati pemanggilan Win32 atau fungsi lain yang juga menyentuhnya.
#[derive(Clone, Copy)]
pub struct Palette {
    pub text: D2D1_COLOR_F,
    pub sub: D2D1_COLOR_F,
    pub sub2: D2D1_COLOR_F,
    pub glyph: D2D1_COLOR_F,
    pub veil: D2D1_COLOR_F,
    pub panel: D2D1_COLOR_F,
    pub hover: D2D1_COLOR_F,
    pub press: D2D1_COLOR_F,
    pub active: D2D1_COLOR_F,
    pub sep: D2D1_COLOR_F,
    pub line: D2D1_COLOR_F,
    pub dot: D2D1_COLOR_F,
    pub accent: D2D1_COLOR_F,
    pub flash: D2D1_COLOR_F,
    pub chip: D2D1_COLOR_F,
    pub chip_hover: D2D1_COLOR_F,
    pub track: D2D1_COLOR_F,
    pub accent_ink: D2D1_COLOR_F,
    pub accent_soft: D2D1_COLOR_F,
    pub accent_line: D2D1_COLOR_F,
    pub glow: D2D1_COLOR_F,
    pub shadow: D2D1_COLOR_F,
}

impl Palette {
    pub const ZERO: Palette = Palette {
        text: ZERO_COLOR,
        sub: ZERO_COLOR,
        sub2: ZERO_COLOR,
        glyph: ZERO_COLOR,
        veil: ZERO_COLOR,
        panel: ZERO_COLOR,
        hover: ZERO_COLOR,
        press: ZERO_COLOR,
        active: ZERO_COLOR,
        sep: ZERO_COLOR,
        line: ZERO_COLOR,
        dot: ZERO_COLOR,
        accent: ZERO_COLOR,
        flash: ZERO_COLOR,
        chip: ZERO_COLOR,
        chip_hover: ZERO_COLOR,
        track: ZERO_COLOR,
        accent_ink: ZERO_COLOR,
        accent_soft: ZERO_COLOR,
        accent_line: ZERO_COLOR,
        glow: ZERO_COLOR,
        shadow: ZERO_COLOR,
    };
}

/// Global `C` (`aethershell.cpp:179`).
pub static PALETTE: SyncCell<RefCell<Palette>> = SyncCell::new(RefCell::new(Palette::ZERO));

// ---------------------------------------------------------------- ukuran DPI dan timer

/// `S(v)` (`aethershell.cpp:113`): ukuran 96 DPI diskalakan ke DPI layar lalu dibulatkan.
pub fn s(v: f32) -> i32 {
    (v * DPI.get() as f32 / 96.0).round() as i32
}

/// `SF(v)` (`aethershell.cpp:114`): versi float tanpa pembulatan.
pub fn sf(v: f32) -> f32 {
    v * DPI.get() as f32 / 96.0
}

/// `SetTimer(g_msg, id, ms, nullptr)`.
pub fn set_timer(id: i32, ms: u32) {
    unsafe { SetTimer(Some(MSG.get()), id as usize, ms, None) };
}

/// `KillTimer(g_msg, id)`.
pub fn kill_timer(id: i32) {
    let _ = unsafe { KillTimer(Some(MSG.get()), id as usize) };
}

/// `TrimSoon()` (`aethershell.cpp:110`): pangkas working set sekali, 3 detik setelah panel/notch ditutup.
pub fn trim_soon() {
    set_timer(T_TRIM, 3000);
}

// ---------------------------------------------------------------- jendela berlapis (C1: 64–84)

/// `IsLayeredOurs(h)` (`aethershell.cpp:69`): jendela berlapis milik kita (prop "w12l").
pub fn is_layered_ours(h: HWND) -> bool {
    if h.0.is_null() {
        return false;
    }
    let v = unsafe { GetPropW(h, w!("w12l")) };
    !v.0.is_null()
}

/// `W12Invalidate(h, r, erase)` (`aethershell.cpp:70`). Dipakai sebagai pengganti `InvalidateRect` di seluruh shell.
pub fn w12_invalidate(h: HWND, rect: Option<&RECT>, erase: bool) -> bool {
    if is_layered_ours(h) {
        let v = unsafe { GetPropW(h, w!("w12p")) };
        if v.0.is_null() {
            let _ = unsafe { SetPropW(h, w!("w12p"), Some(HANDLE(1 as *mut c_void))) };
            let _ = unsafe { PostMessageW(Some(h), WM_W12_RENDER, WPARAM(0), LPARAM(0)) };
        }
        return true;
    }
    unsafe { InvalidateRect(Some(h), rect.map(|r| r as *const RECT), erase) }.as_bool()
}

/// `W12Update(h)` (`aethershell.cpp:78`). Dipakai sebagai pengganti `UpdateWindow` di seluruh shell.
pub fn w12_update(h: HWND) -> bool {
    if is_layered_ours(h) {
        let v = unsafe { GetPropW(h, w!("w12p")) };
        if !v.0.is_null() {
            let _ = unsafe { SendMessageW(h, WM_W12_RENDER, None, None) };
        }
        return true;
    }
    unsafe { UpdateWindow(h) }.as_bool()
}

// ---------------------------------------------------------------- konfigurasi (C1: 116–170)

/// `LoadSettings()` (`aethershell.cpp:139`).
pub fn load_settings() {
    let mode = ini_int("shell", "mode", MODE_DOCK);
    MODE.set(if (0..=super::state::MODE_SPLIT).contains(&mode) { mode } else { MODE_SEGMENTED });
    crate::app_frame::publish_accent_choice(&ini_string("shell", "accent", "", 16));
    super::state::BAR_TOP.set(ini_int("shell", "barpos", 0) == 1);
    super::state::BAR_STAT.set(ini_int("shell", "barstat", 0) == 1);
    super::state::BAR_WEATHER.set(ini_int("shell", "barweather", 0) == 1);
    super::state::BAR_TASKVIEW.set(ini_int("shell", "taskview", 1) != 0);
    super::state::ALL_SCREENS.set(ini_int("shell", "allscreens", 0) == 1);
    super::state::ICONS_LEFT.set(ini_int("shell", "iconsleft", 0) == 1);
    super::state::APP_LABELS.set(ini_int("shell", "applabels", 0) == 1);
    SMALL.set(ini_int("shell", "small", 0) != 0);
    SEARCH.set(ini_int("shell", "search", 1) != 0);
    TRAY_CLOCK.set(ini_int("shell", "trayclock", 1) != 0);
    super::state::CLOCK_FMT.set(ini_int("shell", "clockfmt", 0).clamp(0, 2) as u8);
    super::state::CLOCK_SEC.set(ini_int("shell", "clocksec", 0) != 0);
    super::state::CLOCK_TZ.set(ini_int("shell", "clocktz", 0).clamp(0, 2) as u8);
    super::state::CLOCK_DATE.set(ini_int("shell", "clockdate", 0).clamp(0, 2) as u8);
    WIDGETS.set(ini_int("shell", "widgets", 1) != 0);
    WIN_KEY.set(ini_int("shell", "winkey", 1) != 0);
    GAME_HOOK.set(ini_int("shell", "gamehook", 1) != 0); // hanya dibaca, tidak ditulis save_settings
    FILES_OWN.set(ini_int("files", "own", 1) != 0);
    // Hanya dibaca (tidak ditulis SaveSettings): tanpa kunci di settings.ini keduanya aktif.
    GLASS.set(ini_int("shell", "glass", 1) != 0);
    // Background: slideshow/Spotlight pictures also become the Windows wallpaper; live wallpaper apps.
    let relaxed = std::sync::atomic::Ordering::Relaxed;
    super::slideshow::WALL_SYNC.store(ini_int("shell", "wallsync", 1) != 0, relaxed);
    super::wallapps::WALLPAPER_APPS.store(ini_int("shell", "wallpaperapps", 1) != 0, relaxed);
    DESK_LAYER.set(ini_int("shell", "desklayer", 1) != 0);
    NOTCH_ON.set(ini_int("shell", "notch", 1) != 0);
    // Default 1: HUD notch (media, volume, baterai, pesan) juga tampil saat Explorer masih berjalan.
    // Dulu 0 dan hanya aktif lewat `--shell` (core_c4b.rs:1391), sehingga tidak muncul di mode ini. notchhud=0 untuk mematikan.
    NOTCH_HUD.set(ini_int("shell", "notchhud", 1) != 0);
    // 2026-11-15: default 0 = notch auto-hide (permintaan pengguna). Media hanya mengintip 3 dtk saat lagu berganti
    // atau putar/jeda, lalu hilang; muncul lagi saat kursor ke tepi atas tengah. notchlive=1: pulau media menetap.
    super::state::ALT_STYLE.set(ini_int("shell", "alttab", 0).clamp(0, 4));
    super::state::ALT_ANIM.set(ini_int("shell", "alttabanim", 0).clamp(0, 4));
    super::state::NOTCH_HOLD.set(ini_int("shell", "notchhold", 500).clamp(0, 3000) as u32);
    NOTCH_LIVE.set(ini_int("shell", "notchlive", 0) != 0);
    // notchalways=1: garis notch tetap terlihat di tepi atas tengah (tidak auto-hide).
    NOTCH_ALWAYS.set(ini_int("shell", "notchalways", 0) != 0);
    // notchlyrics=1 (default): lirik tersinkron dari LRCLIB; notchmedtemp=1: pulau media hanya sementara.
    NOTCH_LYRICS.set(ini_int("shell", "notchlyrics", 1) != 0);
    crate::shell::downloads::ON.store(ini_int("shell", "notchdownloads", 1) != 0, std::sync::atomic::Ordering::Relaxed);
    NOTCH_MEDIA_TEMP.set(ini_int("shell", "notchmedtemp", 0) != 0);
    // Default 0: pulau media menampilkan judul dan kontrol. notchcompact=1 untuk kembali ke pulau ringkas tanpa judul.
    NOTCH_COMPACT.set(ini_int("shell", "notchcompact", 0) != 0);
    super::state::NOTCH_STYLE.set(ini_int("shell", "notchstyle", 0).clamp(0, 4));
    super::state::NOTCH_OPACITY.set(ini_int("shell", "notchopacity", 84).clamp(20, 100));
    let nc_hex = ini_string("shell", "notchcolor", "141828", 16);
    if let Ok(v) = u32::from_str_radix(nc_hex.trim().trim_start_matches('#'), 16) {
        super::state::NOTCH_COLOR.set(v & 0x00FF_FFFF);
    }
    super::state::TB_STYLE.set(ini_int("shell", "tbstyle", 0).clamp(0, 3));
    super::state::TB_OPACITY.set(ini_int("shell", "tbopacity", 70).clamp(0, 100));
    super::state::TB_COLOR_MODE.set(ini_int("shell", "tbcolormode", 0).clamp(0, 2));
    let tc_hex = ini_string("shell", "tbcolor", "12162E", 16);
    if let Ok(v) = u32::from_str_radix(tc_hex.trim().trim_start_matches('#'), 16) {
        super::state::TB_CUSTOM_COLOR.set(v & 0x00FF_FFFF);
    }
    let ap = ini_string("shell", "animpreset", "performance", 16);
    aether_core::anim::set_preset_str(&ap);
    crate::lang::follow(&ini_string("shell", "language", "en", 16));
    super::state::NOTCH_FS_VIDEO.set(ini_int("shell", "notchfsvideo", 1).clamp(0, 2) as u8);
    super::state::NOTCH_FS_GAME.set(ini_int("shell", "notchfsgame", 1).clamp(0, 2) as u8);
    let theme = ini_string("shell", "theme", "dark", 16);
    THEME_PREF.set(if theme.eq_ignore_ascii_case("system") {
        0
    } else if theme.eq_ignore_ascii_case("light") {
        2
    } else {
        1
    });
    ORIG_AUTO_HIDE.set(ini_int("state", "OrigAutoHide", -1));
}

fn bit_str(on: bool) -> &'static str {
    if on { "1" } else { "0" }
}

/// `SaveSettings()` (`aethershell.cpp:159`).
pub fn save_settings() {
    ini_write("shell", "mode", &MODE.get().to_string());
    ini_write("shell", "small", bit_str(SMALL.get()));
    ini_write("shell", "search", bit_str(SEARCH.get()));
    ini_write("shell", "trayclock", bit_str(TRAY_CLOCK.get()));
    ini_write("shell", "widgets", bit_str(WIDGETS.get()));
    ini_write("shell", "winkey", bit_str(WIN_KEY.get()));
    let theme = match THEME_PREF.get() {
        0 => "system",
        2 => "light",
        _ => "dark",
    };
    ini_write("shell", "theme", theme);
}

// ---------------------------------------------------------------- LoadTheme (C1: 269–294)

/// `LoadTheme()` (`aethershell.cpp:269`): kaca Mica (bila belum tampilan layar penuh), palet, lalu aksen.
pub fn load_theme() {
    if !MICA_FULLSCREEN_SNAPSHOT.get() {
        // aethershell.cpp:271 `g_glassOk = MicaLoad();`
        GLASS_OK.set(super::core_c2::mica_load());
    }
    let light = THEME_PREF.get() == 2 || (THEME_PREF.get() == 0 && windows_uses_light());
    LIGHT.set(light);
    {
        let mut p = PALETTE.borrow_mut();
        if light {
            let text = rgba(23, 24, 42, 1.0);
            p.text = text;
            p.glyph = text;
            p.sub = rgba(23, 24, 42, 0.70);
            p.sub2 = rgba(23, 24, 42, 0.54);
            p.veil = rgba(251, 250, 254, 0.88);
            p.panel = rgba(252, 251, 255, 0.95);
            p.hover = rgba(40, 24, 96, 0.08);
            p.press = rgba(40, 24, 96, 0.05);
            p.active = rgba(40, 24, 96, 0.06);
            p.sep = rgba(40, 24, 96, 0.12);
            p.line = rgba(40, 24, 96, 0.10);
            p.chip = rgba(40, 24, 96, 0.05);
            p.chip_hover = rgba(40, 24, 96, 0.09);
            p.track = rgba(40, 24, 96, 0.13);
            p.shadow = rgba(72, 40, 140, 0.16);
        } else {
            let text = rgba(242, 243, 250, 1.0);
            p.text = text;
            p.glyph = text;
            p.sub = rgba(232, 235, 250, 0.72);
            p.sub2 = rgba(232, 235, 250, 0.54);
            p.veil = rgba(18, 22, 50, 0.86);
            p.panel = rgba(21, 26, 58, 0.95);
            p.hover = rgba(255, 255, 255, 0.11);
            p.press = rgba(255, 255, 255, 0.07);
            p.active = rgba(255, 255, 255, 0.08);
            p.sep = rgba(255, 255, 255, 0.12);
            p.line = rgba(255, 255, 255, 0.09);
            p.chip = rgba(255, 255, 255, 0.06);
            p.chip_hover = rgba(255, 255, 255, 0.11);
            p.track = rgba(255, 255, 255, 0.14);
            p.shadow = rgba(2, 4, 20, 0.46);
        }
        let veil = p.veil;
        let panel = p.panel;
        THEME_VEIL_BASE.set(veil);
        THEME_PANEL_BASE.set(panel);
    }
    apply_wallpaper_surface_tint();
    load_accent_colors();
}

// ---------------------------------------------------------------- warna dan tema (C1: aethershell.cpp 184–294)

/// `RGBA(r, g, b, a)` (`aethershell.cpp:184`): komponen 0–255 dibagi 255.
pub fn rgba(r: i32, g: i32, b: i32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

/// `WindowsUsesLight()` (`aethershell.cpp:186`). Default 1 bila registri tidak terbaca.
pub fn windows_uses_light() -> bool {
    reg::get_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "SystemUsesLightTheme",
    )
    .unwrap_or(1)
        != 0
}

/// Windows "Transparency effects" (Settings > Personalization > Colors). On when unreadable.
pub fn windows_transparency() -> bool {
    reg::get_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "EnableTransparency",
    )
    .unwrap_or(1)
        != 0
}

/// Glass on the dock and panels: `[shell] glass` and Windows' Transparency effects (off = solid, as in Windows).
pub fn glass_wanted() -> bool {
    GLASS.get() && windows_transparency()
}

/// `WindowsAccentColor()` (`aethershell.cpp:194`): AccentColorMenu, lalu DWM\AccentColor, lalu 0xFFD47800.
pub fn windows_accent_color() -> D2D1_COLOR_F {
    let packed = reg::get_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent",
        "AccentColorMenu",
    )
    .or_else(|| reg::get_dword(r"Software\Microsoft\Windows\DWM", "AccentColor"))
    .unwrap_or(0xFFD4_7800);
    let c = w12_decode_windows_accent(packed);
    rgba(c.r as i32, c.g as i32, c.b as i32, 1.0)
}

/// `AccentTint(base, target, amount)` (`aethershell.cpp:208`): interpolasi linear, alfa 1.0.
pub fn accent_tint(base: D2D1_COLOR_F, target: D2D1_COLOR_F, amount: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: base.r + (target.r - base.r) * amount,
        g: base.g + (target.g - base.g) * amount,
        b: base.b + (target.b - base.b) * amount,
        a: 1.0,
    }
}

/// `LoadAccentColors()` (`aethershell.cpp:216`).
pub fn load_accent_colors() {
    let light = LIGHT.get();
    let (ar, ag, ab) = crate::app_frame::adaptive_accent(!light);
    let accent = rgba(ar as i32, ag as i32, ab as i32, 1.0);
    let luminance = 0.2126 * accent.r + 0.7152 * accent.g + 0.0722 * accent.b;
    let shade = if light {
        if luminance > 0.52 { 0.38 } else { 0.12 }
    } else if luminance < 0.45 {
        0.36
    } else {
        0.12
    };
    let target = if light {
        rgba(0, 0, 0, 1.0)
    } else {
        rgba(255, 255, 255, 1.0)
    };
    let accent_ink = accent_tint(accent, target, shade);
    let mut p = PALETTE.borrow_mut();
    p.accent = accent;
    p.accent_ink = accent_ink;
    p.accent_soft = D2D1_COLOR_F { a: if light { 0.10 } else { 0.20 }, ..accent };
    p.accent_line = D2D1_COLOR_F { a: if light { 0.45 } else { 0.55 }, ..accent_ink };
    p.glow = D2D1_COLOR_F { a: if light { 0.16 } else { 0.30 }, ..accent };
    p.flash = D2D1_COLOR_F { a: 0.55, ..accent };
    p.dot = accent_ink;
}

/// `ColorChannel8(float)` (`aethershell.cpp:230`): dibulatkan lalu dijepit ke 0–255.
pub fn color_channel8(value: f32) -> u8 {
    (value * 255.0).round().clamp(0.0, 255.0) as u8
}

/// `WallpaperTintedSurface(base, amount)` (`aethershell.cpp:238`): alfa `base` dipertahankan.
pub fn wallpaper_tinted_surface(base: D2D1_COLOR_F, amount: u8) -> D2D1_COLOR_F {
    let surface = W12Rgb8 {
        r: color_channel8(base.r),
        g: color_channel8(base.g),
        b: color_channel8(base.b),
    };
    let rgb = w12_tint_surface(surface, WALLPAPER_TINT.get(), amount);
    D2D1_COLOR_F {
        r: rgb.r as f32 / 255.0,
        g: rgb.g as f32 / 255.0,
        b: rgb.b as f32 / 255.0,
        a: base.a,
    }
}

/// `ApplyWallpaperSurfaceTint()` (`aethershell.cpp:246`).
pub fn apply_wallpaper_surface_tint() {
    let light = LIGHT.get();
    let veil = wallpaper_tinted_surface(THEME_VEIL_BASE.get(), if light { 28 } else { 72 });
    let panel = wallpaper_tinted_surface(THEME_PANEL_BASE.get(), if light { 22 } else { 56 });
    let glass = GLASS_OK.get();
    let mut p = PALETTE.borrow_mut();
    p.veil = veil;
    p.panel = panel;
    if glass {
        p.veil.a = if light { 0.70 } else { 0.66 };
        p.panel.a = if light { 0.82 } else { 0.80 };
    }
}


