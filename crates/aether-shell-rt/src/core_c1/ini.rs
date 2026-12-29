// The core of the shell: ini, theme, palette, accent, DPI, timers, layered windows, Direct2D/DirectWrite helpers,
// icons and the list of programs.

use super::base_prelude::*;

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

use super::hooks::bat_hist_note;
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
// Battery, clock and media.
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

// ---------------------------------------------------------------- ini functions of kernel32

// The ini functions are declared here, with the same signatures as in windows 0.61.3.
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetPrivateProfileIntW(lp_app_name: *const u16, lp_key_name: *const u16, n_default: i32, lp_file_name: *const u16) -> u32;
    fn GetPrivateProfileStringW(lp_app_name: *const u16, lp_key_name: *const u16, lp_default: *const u16, lp_returned_string: *mut u16, n_size: u32, lp_file_name: *const u16) -> u32;
    fn WritePrivateProfileStringW(lp_app_name: *const u16, lp_key_name: *const u16, lp_string: *const u16, lp_file_name: *const u16) -> i32;
}

/// A number from settings.ini.
pub fn ini_int(section: &str, key: &str, default: i32) -> i32 {
    let file = to_wide_z(&INI.borrow());
    let sec = to_wide_z(section);
    let k = to_wide_z(key);
    unsafe { GetPrivateProfileIntW(sec.as_ptr(), k.as_ptr(), default, file.as_ptr()) as i32 }
}

/// The result is as long as the length given by the API.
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

/// Deletes a key.
pub fn ini_delete(section: &str, key: &str) -> bool {
    let file = to_wide_z(&INI.borrow());
    let sec = to_wide_z(section);
    let k = to_wide_z(key);
    unsafe { WritePrivateProfileStringW(sec.as_ptr(), k.as_ptr(), std::ptr::null(), file.as_ptr()) != 0 }
}

// ---------------------------------------------------------------- state of this module

/// `[shell] search`: the search button is on the bar.
pub static SEARCH: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
/// `[shell] trayclock`: the clock is on the bar.
pub static TRAY_CLOCK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
/// Surfaces take a little of the wallpaper's color.
pub static WALLPAPER_TINT: SyncCell<Cell<W12Rgb8>> =
    SyncCell::new(Cell::new(W12Rgb8 { r: 0, g: 120, b: 212 }));
/// The theme's base colors for veil and panel.
pub static THEME_VEIL_BASE: SyncCell<Cell<D2D1_COLOR_F>> = SyncCell::new(Cell::new(ZERO_COLOR));
pub static THEME_PANEL_BASE: SyncCell<Cell<D2D1_COLOR_F>> = SyncCell::new(Cell::new(ZERO_COLOR));

const ZERO_COLOR: D2D1_COLOR_F = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

/// The palette: 22 colors. Don't keep `PALETTE` borrowed while calling Win32 or anything else that touches it.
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

/// The palette in use.
pub static PALETTE: SyncCell<RefCell<Palette>> = SyncCell::new(RefCell::new(Palette::ZERO));

// ---------------------------------------------------------------- DPI and timers

/// A size at 96 DPI, scaled to the screen's DPI and rounded.
pub fn s(v: f32) -> i32 {
    (v * DPI.get() as f32 / 96.0).round() as i32
}

/// The same as a float, not rounded.
pub fn sf(v: f32) -> f32 {
    v * DPI.get() as f32 / 96.0
}

/// `SetTimer(g_msg, id, ms, nullptr)`.
pub fn set_timer(id: i32, ms: u32) {
    unsafe { SetTimer(Some(MSG.get()), id as usize, ms, None) };
}

/// The same for work that is not urgent: Windows may let it wait up to `late` ms, together with other timers, so that
/// the processor sleeps longer in one piece.
pub fn set_timer_loose(id: i32, ms: u32, late: u32) {
    // SAFETY: a timer of our own message window.
    unsafe { windows::Win32::UI::WindowsAndMessaging::SetCoalescableTimer(Some(MSG.get()), id as usize, ms, None, late) };
}

/// `KillTimer(g_msg, id)`.
pub fn kill_timer(id: i32) {
    let _ = unsafe { KillTimer(Some(MSG.get()), id as usize) };
}

/// Gives back unused memory once, 3 seconds after a panel or the notch closed.
pub fn trim_soon() {
    set_timer(T_TRIM, 3000);
}

// ---------------------------------------------------------------- layered windows

/// One of our own layered windows (prop "w12l").
pub fn is_layered_ours(h: HWND) -> bool {
    if h.0.is_null() {
        return false;
    }
    let v = unsafe { GetPropW(h, w!("w12l")) };
    !v.0.is_null()
}

/// Used instead of `InvalidateRect` in the whole shell.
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

/// Used instead of `UpdateWindow` in the whole shell.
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

// ---------------------------------------------------------------- settings

/// Reads settings.ini.
pub fn load_settings() {
    let mode = ini_int("shell", "mode", MODE_DOCK);
    MODE.set(if (0..=super::state::MODE_SPLIT).contains(&mode) { mode } else { MODE_SEGMENTED });
    crate::app_frame::publish_accent_choice(&ini_string("shell", "accent", "", 16));
    let edge = ini_int("shell", "barpos", 0);
    super::state::BAR_TOP.set(edge == 1);
    super::state::BAR_SIDE.set(if (2..=3).contains(&edge) { edge - 1 } else { 0 });
    super::hooks::bar_hide_set(ini_int("shell", "barhide", 0).clamp(0, 3));
    super::state::BAR_HIDE_TOP.set(ini_int("shell", "topbarhide", 0).clamp(0, 3));
    super::state::BAR_HIDE_DELAY.set(ini_int("shell", "barhidedelay", 500).clamp(100, 2000) as u64);
    super::state::TOP_BAR_HIDE_DELAY.set(ini_int("shell", "topbarhidedelay", 500).clamp(100, 2000) as u64);
    super::state::BAR_SHOW_DELAY.set(ini_int("shell", "barshowdelay", 0).clamp(0, 1000) as u64);
    super::state::TOP_BAR_SHOW_DELAY.set(ini_int("shell", "topbarshowdelay", 0).clamp(0, 1000) as u64);
    super::state::BAR_EDGE_ACT.set(ini_int("shell", "baredge", 1) != 0);
    super::state::TOP_BAR_EDGE_ACT.set(ini_int("shell", "topbaredge", 1) != 0);
    super::state::BAR_ICON_SIZE.set(ini_int("shell", "bariconsize", 100).clamp(70, 150));
    super::state::BAR_STAT.set(ini_int("shell", "barstat", 0) == 1);
    super::state::BAR_WEATHER.set(ini_int("shell", "barweather", 0) == 1);
    super::state::BAR_TASKVIEW.set(ini_int("shell", "taskview", 1) != 0);
    bar_load();
    super::state::ALL_SCREENS.set(ini_int("shell", "allscreens", 0) == 1);
    super::state::BAR_START.set(ini_int("shell", "barstart", 0));
    super::state::BAR_START_PIC.set(ini_int("shell", "barstartpic", 0));
    super::state::ICONS_LEFT.set(ini_int("shell", "iconsleft", 0) == 1);
    super::state::BAR_ZOOM.set(ini_int("shell", "barzoom", 1).clamp(0, 2));
    super::state::BAR_ZOOM_MAX.set(ini_int("shell", "barzoom_max", 160).clamp(110, 200));
    super::state::BAR_ZOOM_RADIUS.set(ini_int("shell", "barzoom_radius", 26).clamp(15, 40));
    super::state::BAR_ZOOM_CURVE.set(ini_int("shell", "barzoom_curve", 0).clamp(0, 2));
    super::state::BAR_ZOOM_SPEED.set(ini_int("shell", "barzoom_speed", 100).clamp(50, 200));
    super::state::BAR_ZOOM_LIFT.set(ini_int("shell", "barzoom_lift", 10).clamp(0, 24));
    super::state::BAR_ZOOM_NEIGHBOR.set(ini_int("shell", "barzoom_neighbor", 100).clamp(20, 100));
    super::state::BAR_ZOOM_LEN.set(ini_int("shell", "barzoom_len", 1).clamp(0, 1));
    super::state::BAR_ZOOM_SENS.set(ini_int("shell", "barzoom_sens", 100).clamp(50, 150));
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
    GAME_HOOK.set(ini_int("shell", "gamehook", 1) != 0); // only read, not written by save_settings
    FILES_OWN.set(ini_int("files", "own", 1) != 0);
    // Only read (save_settings doesn't write them): both are on without a key in settings.ini.
    GLASS.set(ini_int("shell", "glass", 1) != 0);
    // Background: slideshow/Spotlight pictures also become the Windows wallpaper; live wallpaper apps.
    super::hooks::wall_flags_set(ini_int("shell", "wallsync", 1) != 0, ini_int("shell", "wallpaperapps", 1) != 0);
    DESK_LAYER.set(ini_int("shell", "desklayer", 1) != 0);
    NOTCH_ON.set(ini_int("shell", "notch", 1) != 0);
    // Default 1: the notch's messages (media, volume, battery) also appear while Explorer runs. notchhud=0 turns them
    // off.
    NOTCH_HUD.set(ini_int("shell", "notchhud", 1) != 0);
    // Default 0: the notch hides by itself. Media only peeks for 3 s when the song changes or on play/pause, then
    // disappears; it comes back when the pointer goes to the top center edge. notchlive=1: media stays.
    super::state::ALT_STYLE.set(ini_int("shell", "alttab", 0).clamp(0, crate::switcher_logic::STYLE_LAST));
    super::state::ALT_ANIM.set(ini_int("shell", "alttabanim", 0).clamp(0, 4));
    super::state::NOTCH_HOLD.set(ini_int("shell", "notchhold", 500).clamp(0, 3000) as u32);
    NOTCH_LIVE.set(ini_int("shell", "notchlive", 0) != 0);
    // notchalways=1: the notch's line stays visible at the top center edge (it doesn't hide).
    NOTCH_ALWAYS.set(ini_int("shell", "notchalways", 0) != 0);
    // notchlyrics=1 (default): synchronized lyrics from LRCLIB; notchmedtemp=1: media only appears for a while.
    NOTCH_LYRICS.set(ini_int("shell", "notchlyrics", 1) != 0);
    crate::shell::downloads::ON.store(ini_int("shell", "notchdownloads", 1) != 0, std::sync::atomic::Ordering::Relaxed);
    NOTCH_MEDIA_TEMP.set(ini_int("shell", "notchmedtemp", 0) != 0);
    // Default 0: media shows title and controls. notchcompact=1 brings back the small version without a title.
    NOTCH_COMPACT.set(ini_int("shell", "notchcompact", 0) != 0);
    super::state::NOTCH_SIZE.set(ini_int("shell", "notchsize", 90).clamp(70, 120));
    super::state::NOTCH_NOTE_ROW.set(ini_int("shell", "notchnote", 1) != 0);
    super::hooks::notch_pages_load();
    super::state::NOTCH_SHAPE.set(ini_int("shell", "notchshape", 0).clamp(0, 2));
    super::state::NOTCH_CORNERS.set(ini_int("shell", "notchcorners", 8).clamp(0, 32));
    super::state::NOTCH_WIDTH.set(ini_int("shell", "notchwidth", 100).clamp(75, 125));
    super::state::NOTCH_HEIGHT.set(ini_int("shell", "notchheight", 100).clamp(80, 130));
    super::state::NOTCH_ALIGN.set(ini_int("shell", "notchalign", 0).clamp(0, 2));
    super::state::NOTCH_TOP_OFFSET.set(ini_int("shell", "notchtop", 8).clamp(0, 24));
    super::state::NOTCH_PAD.set(ini_int("shell", "notchpad", 12).clamp(8, 24));
    super::state::NOTCH_GAP.set(ini_int("shell", "notchgap", 10).clamp(6, 20));
    super::state::NOTCH_BORDER.set(ini_int("shell", "notchborder", 1).clamp(0, 2));
    super::state::NOTCH_SHADOW.set(ini_int("shell", "notchshadow", 100).clamp(0, 100));
    super::state::NOTCH_ANIM.set(ini_int("shell", "notchanim", 0).clamp(0, 3));
    super::state::NOTCH_FONT_SCALE.set(ini_int("shell", "notchfont", 100).clamp(85, 115));
    super::state::NOTCH_ICON_STYLE.set(ini_int("shell", "notchicons", 0).clamp(0, 2));
    {
        let raw_names = ini_string("shell", "notchpage_names", "", 512);
        *super::state::NOTCH_PAGE_NAMES.borrow_mut() =
            aether_schema::parse_notch_page_names(&raw_names).into_iter().collect();
    }
    *super::state::NOTCH_MAIN_PAGE.borrow_mut() = ini_string("shell", "notchmain", "home", 32).trim().to_string();
    super::state::ICON_FRAME.set(ini_int("shell", "iconframe", 0).clamp(0, 3));
    super::state::NOTCH_ACCENT.set(u32::from_str_radix(ini_string("shell", "notchaccent", "", 16).trim(), 16).map_or(u32::MAX, |v| v & 0x00FF_FFFF));
    super::state::NOTCH_STYLE.set(ini_int("shell", "notchstyle", 0).clamp(0, 4));
    super::state::NOTCH_OPACITY.set(ini_int("shell", "notchopacity", 84).clamp(20, 100));
    let nc_hex = ini_string("shell", "notchcolor", "141828", 16);
    if let Ok(v) = u32::from_str_radix(nc_hex.trim().trim_start_matches('#'), 16) {
        super::state::NOTCH_COLOR.set(v & 0x00FF_FFFF);
    }
    super::state::TB_STYLE.set(ini_int("shell", "tbstyle", 0).clamp(0, 3));
    super::state::BAT_STYLE.set(ini_int("shell", "batstyle", 0).clamp(0, 2));
    super::state::TB_OPACITY.set(ini_int("shell", "tbopacity", 70).clamp(0, 100));
    super::state::TB_COLOR_MODE.set(ini_int("shell", "tbcolormode", 0).clamp(0, 2));
    let tc_hex = ini_string("shell", "tbcolor", "12162E", 16);
    if let Ok(v) = u32::from_str_radix(tc_hex.trim().trim_start_matches('#'), 16) {
        super::state::TB_CUSTOM_COLOR.set(v & 0x00FF_FFFF);
    }
    let ap = ini_string("shell", "animpreset", "performance", 16);
    *super::state::USER_ANIM_PRESET.borrow_mut() = ap.clone();
    super::state::AUTO_POWER_SAVER.set(ini_int("shell", "autopowersaver", 1) != 0);
    aether_core::anim::set_preset_str(&ap);
    apply_effective_power_policy();
    aether_core::corners::set_str(&ini_string("shell", "corners", "", 8));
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
    // v3.1 Watchdog Safe Mode runtime override: force safe default Look in-memory only
    // (never writes back to settings.ini so the user's normal setup is preserved on next launch).
    if aether_shell_core::addons::is_runtime_safe_mode() {
        MODE.set(MODE_DOCK);
        GLASS.set(false);
        WIDGETS.set(false);
        NOTCH_ON.set(false);
    }
}

/// What is on the taskbar, in which order, and how large it is.
fn bar_load() {
    use crate::bar_plan::{read_order, PARTS, SIZES};
    *super::state::BAR_ORDER.borrow_mut() = read_order(&ini_string("shell", "barorder", "", 600));
    let on = PARTS.iter().filter(|p| p.key.is_empty() || ini_int("shell", p.key, p.on as i32) != 0).fold(0, |a, p| a | p.part.bit());
    super::state::BAR_ON.set(on);
    super::state::BAR2.set(ini_int("shell", "bar2", 0).clamp(0, 4));
    super::state::BAR_SIZE.set(ini_int("shell", "barsize", 100).clamp(SIZES.0, SIZES.1));
    super::state::SEG_SPACE.set(ini_int("shell", "segspace", 8).clamp(0, crate::bar_plan::SPACES.0));
    super::state::BAR_SPACE.set(ini_int("shell", "barspace", 0).clamp(0, crate::bar_plan::SPACES.1));
    super::state::TOP_SIZE.set(ini_int("shell", "topsize", 100).clamp(SIZES.0, SIZES.1));
    super::state::BAR_ROUND.set(ini_int("shell", "barcorners", crate::bar_plan::ROUND).clamp(0, 100));
    super::state::BAR_LEN.set(ini_int("shell", "barlen", 0).clamp(0, 100));
    super::state::BAR_ALIGN.set(ini_int("shell", "baralign", 0).clamp(0, 2));
}

fn bit_str(on: bool) -> &'static str {
    if on { "1" } else { "0" }
}

/// Writes what the shell itself changes to settings.ini.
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

/// Mica glass (unless a full-screen picture is used), palette, then accent.
pub fn load_theme() {
    if !MICA_FULLSCREEN_SNAPSHOT.get() {
        GLASS_OK.set(super::hooks::mica_load());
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

// ---------------------------------------------------------------- colors and theme

/// Components 0–255 divided by 255.
pub fn rgba(r: i32, g: i32, b: i32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

/// 1 when the registry can't be read.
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

/// AccentColorMenu, then DWM\AccentColor, then 0xFFD47800.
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

/// Linear interpolation, alpha 1.0.
pub fn accent_tint(base: D2D1_COLOR_F, target: D2D1_COLOR_F, amount: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: base.r + (target.r - base.r) * amount,
        g: base.g + (target.g - base.g) * amount,
        b: base.b + (target.b - base.b) * amount,
        a: 1.0,
    }
}

/// The accent color and the shades made from it.
pub fn load_accent_colors() {
    let light = LIGHT.get();
    let (ar, ag, ab) = crate::app_frame::adaptive_accent(!light);
    let accent = rgba(ar as i32, ag as i32, ab as i32, 1.0);
    accents_into(&mut PALETTE.borrow_mut(), accent, light);
}

/// One accent color and the shades made from it.
pub fn accents_into(p: &mut Palette, accent: D2D1_COLOR_F, light: bool) {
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
    p.accent = accent;
    p.accent_ink = accent_ink;
    p.accent_soft = D2D1_COLOR_F { a: if light { 0.10 } else { 0.20 }, ..accent };
    p.accent_line = D2D1_COLOR_F { a: if light { 0.45 } else { 0.55 }, ..accent_ink };
    p.glow = D2D1_COLOR_F { a: if light { 0.16 } else { 0.30 }, ..accent };
    p.flash = D2D1_COLOR_F { a: 0.55, ..accent };
    p.dot = accent_ink;
}

/// rounded and clamped to 0–255.
pub fn color_channel8(value: f32) -> u8 {
    (value * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Keeps the alpha of `base`.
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

/// Tints the surfaces with the wallpaper's color.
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


