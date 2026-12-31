//! The right-click menu of the desktop, drawn natively in Direct2D + DirectWrite + Frosted Mica.
//! Features:
//! - Frosted translucent Mica glass + subtle wallpaper-accent tint + crisp 1px rim & top specular highlight
//! - A row of quick actions at the top (Paste, Refresh, New Folder, Edit Widgets) with live hover label
//! - Icons in several colors, drawn here (terminal, yellow Folder, blue View/Display, purple Personalize)
//! - Distinct Windows 11 radio bullets (View size, Sort by) vs checkmarks (Show desktop icons)
//! - Smooth 110ms fade-in entrance (timer auto-stops immediately after fade completes -> 0% idle CPU)
//! - Cascading flyout submenus with TME_LEAVE clean hover reset and full keyboard navigation

use std::ffi::c_void;
use windows::Win32::Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{BeginPaint, BitBlt, EndPaint, PAINTSTRUCT, SRCCOPY};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, IDC_ARROW, KillTimer, LWA_ALPHA, LoadCursorW, SW_SHOWNOACTIVATE, SetForegroundWindow,
    SetLayeredWindowAttributes, SetTimer, ShowWindow, WA_INACTIVE, WM_ACTIVATE, WM_CANCELMODE, WM_ERASEBKGND,
    WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_TIMER, WS_EX_LAYERED,
};
use aether_core::uia::{Item, Role};
use aether_shell_rt::drawing::{
    BR, MEMDC, RT, TF_GLYPH, TF_S, TF_XS, TF_XSC, ensure_mem, fill_rr, glyph, rf, rgba, set_color, text,
};
use aether_shell_rt::mica::mica_begin;
use aether_shell_rt::prelude::*;
use aether_shell_rt::theme::{LIGHT, PALETTE, Palette};
use aether_shell_rt::win::{HI, MSG, s, sf};

const MAIN_CLS: PCWSTR = w!("AetherRSDeskMenuMain");
const SUB_CLS: PCWSTR = w!("AetherRSDeskMenuSub");
const WM_MOUSELEAVE_ID: u32 = 0x02A3;
const T_FADE_MAIN: usize = 0xD101;
const T_FADE_SUB: usize = 0xD102;
/// Watchdog: closes the menu when another window takes the foreground (Alt+Tab, Win+Tab, a toast, ...).
const T_WATCH: usize = 0xD103;

thread_local! {
    /// Foreground window when the menu opened (a failed SetForegroundWindow must not close it at once).
    static OPEN_FG: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SubId {
    View,
    SortBy,
    NewItem,
    MoreOptions,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IconStyle {
    None,
    /// Standard themed monochrome glyph
    Mono(u16),
    /// Accent-tinted glyph
    Accent(u16),
    /// Custom RGB duotone glyph
    Color(u16, i32, i32, i32),
    /// A small terminal (`>_` inside a dark rounded tile)
    TerminalBadge,
    /// A yellow folder with a tab
    YellowFolder,
    /// Fluent circled `+` badge for "New"
    PlusCircle,
    /// Active radio bullet (`●`) for View size / Sort by
    RadioDot,
    /// Active checkmark (`✓`) for toggle options
    Checkmark,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DeskAct {
    None,
    Sub(SubId),
    ViewLarge,
    ViewMedium,
    ViewSmall,
    ViewAutoArrange,
    ViewToggleShow,
    SortName,
    SortSize,
    SortType,
    SortDate,
    Refresh,
    Paste,
    PasteShortcut,
    NewFolder,
    NewTextFile,
    NewShortcut,
    NewShellMore,
    EditWidgets,
    OpenTerminal,
    DisplaySettings,
    PersonalizeAether,
    NextWallpaper,
    ChooseWallpaper,
    EmptyRecycleBin,
    WindowsPersonalize,
    AetherTaskbarMenu,
}

#[derive(Clone)]
struct QuickBtn {
    glyph: u16,
    label: &'static str,
    enabled: bool,
    active: bool,
    act: DeskAct,
}

#[derive(Clone)]
struct MenuRow {
    sep: bool,
    icon: IconStyle,
    label: &'static str,
    shortcut: &'static str,
    enabled: bool,
    act: DeskAct,
}

impl MenuRow {
    fn sep() -> Self {
        Self {
            sep: true,
            icon: IconStyle::None,
            label: "",
            shortcut: "",
            enabled: false,
            act: DeskAct::None,
        }
    }
    fn item(icon: IconStyle, label: &'static str, shortcut: &'static str, act: DeskAct) -> Self {
        Self {
            sep: false,
            icon,
            label,
            shortcut,
            enabled: true,
            act,
        }
    }
    fn has_sub(&self) -> bool {
        matches!(self.act, DeskAct::Sub(_))
    }
}

struct DeskMenuState {
    main_hwnd: HWND,
    sub_hwnd: HWND,
    anchor_pt: POINT,
    quick_btns: Vec<QuickBtn>,
    main_items: Vec<MenuRow>,
    sub_items: Vec<MenuRow>,
    quick_hover: i32,
    main_hover: i32,
    sub_hover: i32,
    active_sub: Option<SubId>,
    main_alpha: u8,
    sub_alpha: u8,
    main_track: bool,
    sub_track: bool,
    closing: bool,
}

static DM_REG: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static DM_ST: SyncCell<RefCell<DeskMenuState>> = SyncCell::new(RefCell::new(DeskMenuState {
    main_hwnd: HWND(std::ptr::null_mut()),
    sub_hwnd: HWND(std::ptr::null_mut()),
    anchor_pt: POINT { x: 0, y: 0 },
    quick_btns: Vec::new(),
    main_items: Vec::new(),
    sub_items: Vec::new(),
    quick_hover: -1,
    main_hover: -1,
    sub_hover: -1,
    active_sub: None,
    main_alpha: 255,
    sub_alpha: 255,
    main_track: false,
    sub_track: false,
    closing: false,
}));

fn quick_bar_h() -> i32 {
    s(58.0)
}

fn row_h(r: &MenuRow) -> i32 {
    if r.sep {
        s(9.0)
    } else {
        s(34.0)
    }
}

fn measure_main(items: &[MenuRow]) -> (i32, i32) {
    let pad = s(6.0);
    let h: i32 = quick_bar_h() + items.iter().map(row_h).sum::<i32>() + pad;
    (s(268.0), h)
}

fn measure_sub(items: &[MenuRow]) -> (i32, i32) {
    let pad = s(6.0);
    let h: i32 = items.iter().map(row_h).sum::<i32>() + pad * 2;
    (s(232.0), h)
}

fn quick_btn_rect(cw: f32, idx: usize, count: usize) -> D2D_RECT_F {
    let pad_x = sf(7.0);
    let gap = sf(4.0);
    let n = count.max(1) as f32;
    let bw = (cw - pad_x * 2.0 - gap * (n - 1.0)) / n;
    let l = pad_x + idx as f32 * (bw + gap);
    rf(l, sf(6.0), l + bw, sf(48.0))
}

fn hit_quick(cw: f32, count: usize, x: i32, y: i32) -> i32 {
    let (xf, yf) = (x as f32, y as f32);
    for i in 0..count {
        let r = quick_btn_rect(cw, i, count);
        if xf >= r.left && xf < r.right && yf >= r.top && yf < r.bottom {
            return i as i32;
        }
    }
    -1
}

fn hit_row(items: &[MenuRow], y: i32, start_y: i32) -> i32 {
    let mut cur = start_y;
    for (i, r) in items.iter().enumerate() {
        let rh = row_h(r);
        if y >= cur && y < cur + rh {
            return if r.sep { -1 } else { i as i32 };
        }
        cur += rh;
    }
    -1
}

fn row_top(items: &[MenuRow], idx: usize, start_y: i32) -> i32 {
    let mut cur = start_y;
    for r in items.iter().take(idx) {
        cur += row_h(r);
    }
    cur
}

fn build_quick_btns() -> Vec<QuickBtn> {
    let can_paste = super::commands::can_paste();
    let editing = crate::shell::widgets::wg_is_edit_mode();
    vec![
        QuickBtn { glyph: 0xE77F, label: "Paste", enabled: can_paste, active: false, act: DeskAct::Paste },
        QuickBtn { glyph: 0xE72C, label: "Refresh", enabled: true, active: false, act: DeskAct::Refresh },
        QuickBtn { glyph: 0xE8F4, label: "Folder", enabled: true, active: false, act: DeskAct::NewFolder },
        QuickBtn {
            glyph: 0xE70F,
            label: if editing { "Done" } else { "Edit" },
            enabled: true,
            active: editing,
            act: DeskAct::EditWidgets,
        },
    ]
}

fn build_main_items() -> Vec<MenuRow> {
    let light = LIGHT.get();
    let blue = if light { (0, 103, 192) } else { (96, 205, 255) };
    let purple = if light { (124, 58, 237) } else { (197, 138, 249) };
    let can_paste = super::commands::can_paste();
    let editing = crate::shell::widgets::wg_is_edit_mode();

    let mut items = vec![
        MenuRow::item(IconStyle::Color(0xE80A, blue.0, blue.1, blue.2), "View", "", DeskAct::Sub(SubId::View)),
        MenuRow::item(IconStyle::Mono(0xE8CB), "Sort by", "", DeskAct::Sub(SubId::SortBy)),
        MenuRow::item(IconStyle::Mono(0xE72C), "Refresh", "F5", DeskAct::Refresh),
        MenuRow::sep(),
        MenuRow::item(IconStyle::PlusCircle, "New", "", DeskAct::Sub(SubId::NewItem)),
    ];
    if can_paste {
        items.push(MenuRow::item(IconStyle::Mono(0xE71B), "Paste shortcut", "", DeskAct::PasteShortcut));
    }
    items.push(MenuRow::sep());
    items.push(MenuRow::item(
        IconStyle::Accent(0xE70F),
        if editing { "Done editing" } else { "Edit desktop" },
        "",
        DeskAct::EditWidgets,
    ));
    items.push(MenuRow::item(IconStyle::TerminalBadge, "Open in Terminal", "", DeskAct::OpenTerminal));
    items.push(MenuRow::sep());
    items.push(MenuRow::item(
        IconStyle::Color(0xE7F4, blue.0, blue.1, blue.2),
        "Display settings",
        "",
        DeskAct::DisplaySettings,
    ));
    items.push(MenuRow::item(
        IconStyle::Color(0xE771, purple.0, purple.1, purple.2),
        "Personalize",
        "",
        DeskAct::PersonalizeAether,
    ));
    items.push(MenuRow::item(IconStyle::Accent(0xE91B), "Change background", "", DeskAct::ChooseWallpaper));
    items.push(MenuRow::sep());
    items.push(MenuRow::item(IconStyle::Mono(0xE712), "Show more options", "Shift+F10", DeskAct::Sub(SubId::MoreOptions)));
    items
}

fn build_sub_items(sub: SubId) -> Vec<MenuRow> {
    let light = LIGHT.get();
    let blue = if light { (0, 103, 192) } else { (96, 205, 255) };
    let teal = if light { (15, 118, 110) } else { (78, 212, 196) };
    match sub {
        SubId::View => {
            let sz = super::icons::desk_icon_size();
            let hidden = super::icons::desk_icons_hidden();
            vec![
                MenuRow::item(if sz == 96 { IconStyle::RadioDot } else { IconStyle::None }, "Large icons", "", DeskAct::ViewLarge),
                MenuRow::item(if sz == 48 { IconStyle::RadioDot } else { IconStyle::None }, "Medium icons", "", DeskAct::ViewMedium),
                MenuRow::item(if sz == 32 { IconStyle::RadioDot } else { IconStyle::None }, "Small icons", "", DeskAct::ViewSmall),
                MenuRow::sep(),
                MenuRow::item(IconStyle::Mono(0xE8B3), "Auto arrange icons", "", DeskAct::ViewAutoArrange),
                MenuRow::item(if !hidden { IconStyle::Checkmark } else { IconStyle::None }, "Show desktop icons", "", DeskAct::ViewToggleShow),
            ]
        }
        SubId::SortBy => {
            let cur = super::icons::desk_sorted_by();
            vec![
                MenuRow::item(if cur == 0 { IconStyle::RadioDot } else { IconStyle::None }, "Name", "", DeskAct::SortName),
                MenuRow::item(if cur == 1 { IconStyle::RadioDot } else { IconStyle::None }, "Size", "", DeskAct::SortSize),
                MenuRow::item(if cur == 2 { IconStyle::RadioDot } else { IconStyle::None }, "Item type", "", DeskAct::SortType),
                MenuRow::item(if cur == 3 { IconStyle::RadioDot } else { IconStyle::None }, "Date modified", "", DeskAct::SortDate),
            ]
        }
        SubId::NewItem => vec![
            MenuRow::item(IconStyle::YellowFolder, "Folder", "", DeskAct::NewFolder),
            MenuRow::item(IconStyle::Color(0xE8A5, blue.0, blue.1, blue.2), "Text Document", "", DeskAct::NewTextFile),
            MenuRow::item(IconStyle::Color(0xE71B, teal.0, teal.1, teal.2), "Shortcut", "", DeskAct::NewShortcut),
            MenuRow::sep(),
            MenuRow::item(IconStyle::Mono(0xE712), "More new items\u{2026}", "", DeskAct::NewShellMore),
        ],
        SubId::MoreOptions => vec![
            MenuRow::item(IconStyle::Accent(0xE893), "Next desktop background", "", DeskAct::NextWallpaper),
            MenuRow::item(IconStyle::Color(0xEB9F, blue.0, blue.1, blue.2), "Choose wallpaper\u{2026}", "", DeskAct::ChooseWallpaper),
            MenuRow::sep(),
            MenuRow::item(IconStyle::Mono(0xE74D), "Empty Recycle Bin", "", DeskAct::EmptyRecycleBin),
            MenuRow::item(IconStyle::Mono(0xE713), "Windows Personalization", "", DeskAct::WindowsPersonalize),
            MenuRow::sep(),
            MenuRow::item(IconStyle::Accent(0xE75B), "AetherRS taskbar menu", "", DeskAct::AetherTaskbarMenu),
        ],
    }
}

fn ensure_registered() {
    if DM_REG.get() {
        return;
    }
    let hi = HI.get();
    for (cls, proc_fn) in [(MAIN_CLS, dm_main_proc as _), (SUB_CLS, dm_sub_proc as _)] {
        let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.style = windows::Win32::UI::WindowsAndMessaging::CS_DROPSHADOW;
        wc.lpfnWndProc = Some(proc_fn);
        wc.hInstance = hi;
        if let Ok(cur) = unsafe { LoadCursorW(None, IDC_ARROW) } {
            wc.hCursor = cur;
        }
        wc.lpszClassName = cls;
        unsafe { RegisterClassExW(&wc) };
    }
    DM_REG.set(true);
}

fn apply_win11_chrome(h: HWND) {
    let corner = aether_core::corners::dwm();
    let dark: i32 = if LIGHT.get() { 0 } else { 1 };
    // Subtle DWM border matching our Fluent surface stroke (COLORREF 0x00BBGGRR)
    let border_col: u32 = if LIGHT.get() { 0x00D6_D2CE } else { 0x0046_423E };
    unsafe {
        let _ = DwmSetWindowAttribute(
            h,
            DWMWINDOWATTRIBUTE(33),
            &corner as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            h,
            DWMWINDOWATTRIBUTE(20),
            &dark as *const i32 as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            h,
            DWMWINDOWATTRIBUTE(34),
            &border_col as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
    }
}

fn arm_mouse_leave(h: HWND) {
    let mut tme = TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: h,
        dwHoverTime: 0,
    };
    let _ = unsafe { TrackMouseEvent(&mut tme) };
}

pub fn desk_menu_close() {
    let (h_sub, h_main) = {
        let mut st = DM_ST.borrow_mut();
        if st.closing {
            return;
        }
        st.closing = true;
        let hs = std::mem::replace(&mut st.sub_hwnd, HWND(std::ptr::null_mut()));
        let hm = std::mem::replace(&mut st.main_hwnd, HWND(std::ptr::null_mut()));
        st.active_sub = None;
        st.quick_hover = -1;
        st.main_hover = -1;
        st.sub_hover = -1;
        st.main_track = false;
        st.sub_track = false;
        st.quick_btns.clear();
        st.main_items.clear();
        st.sub_items.clear();
        (hs, hm)
    };
    unsafe {
        if !h_sub.0.is_null() {
            aether_core::anim::beat_end(h_sub, T_FADE_SUB);
            let _ = DestroyWindow(h_sub);
        }
        if !h_main.0.is_null() {
            aether_core::anim::beat_end(h_main, T_FADE_MAIN);
            let _ = KillTimer(Some(h_main), T_WATCH);
            let _ = DestroyWindow(h_main);
        }
    }
    DM_ST.borrow_mut().closing = false;
}

fn close_sub_only() {
    let h_sub = {
        let mut st = DM_ST.borrow_mut();
        st.active_sub = None;
        st.sub_hover = -1;
        st.sub_track = false;
        st.sub_items.clear();
        std::mem::replace(&mut st.sub_hwnd, HWND(std::ptr::null_mut()))
    };
    if !h_sub.0.is_null() {
        unsafe {
            aether_core::anim::beat_end(h_sub, T_FADE_SUB);
            let _ = DestroyWindow(h_sub);
        }
    }
}

fn open_sub(sub: SubId, main_row_idx: usize) {
    if DM_ST.borrow().active_sub == Some(sub) {
        return;
    }
    close_sub_only();

    let (main_hwnd, y_off) = {
        let st = DM_ST.borrow();
        (st.main_hwnd, row_top(&st.main_items, main_row_idx, quick_bar_h()))
    };
    if main_hwnd.0.is_null() {
        return;
    }
    let mut mrc = RECT::default();
    let _ = unsafe { GetWindowRect(main_hwnd, &mut mrc) };
    let items = build_sub_items(sub);
    let (sw, sh) = measure_sub(&items);

    let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    let hm = unsafe { MonitorFromPoint(POINT { x: mrc.left, y: mrc.top }, MONITOR_DEFAULTTOPRIMARY) };
    let wa = if unsafe { GetMonitorInfoW(hm, &mut mi) }.as_bool() {
        mi.rcWork
    } else {
        crate::shell::monitors::target_monitor().work
    };

    let mut sx = mrc.right - s(2.0);
    if sx + sw > wa.right - s(6.0) {
        sx = (mrc.left - sw + s(2.0)).max(wa.left + s(6.0));
    }
    let mut sy = mrc.top + y_off - s(6.0);
    if sy + sh > wa.bottom - s(6.0) {
        sy = (wa.bottom - s(6.0) - sh).max(wa.top + s(6.0));
    }

    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
            SUB_CLS,
            w!(""),
            WS_POPUP,
            sx,
            sy,
            sw,
            sh,
            Some(main_hwnd),
            None,
            Some(HI.get()),
            None,
        )
    }) else {
        return;
    };
    apply_win11_chrome(hwnd);
    {
        let mut st = DM_ST.borrow_mut();
        st.sub_hwnd = hwnd;
        st.sub_items = items;
        st.active_sub = Some(sub);
        st.sub_hover = -1;
        st.sub_alpha = fade_from(165);
        st.sub_track = false;
    }
    unsafe {
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), fade_from(165), LWA_ALPHA);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = InvalidateRect(Some(hwnd), None, false);
        if aether_core::anim::is_enabled() {
            aether_core::anim::beat(hwnd, T_FADE_SUB);
        }
    }
}

/// First opacity of the fade-in; fully opaque right away when animations are off.
fn fade_from(a: u8) -> u8 {
    if aether_core::anim::is_enabled() { a } else { 255 }
}

/// Show the right-click menu of the desktop at screen coordinates `pt`.
pub fn desk_menu_open(pt: POINT) {
    desk_menu_close();
    // The glass shows what is behind the menu now: a window, or the picture a live wallpaper is at.
    crate::features::glass::live_glass_capture(true);
    ensure_registered();

    let quick_btns = build_quick_btns();
    let items = build_main_items();
    let (mw, mh) = measure_main(&items);

    let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    let hm = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY) };
    let wa = if unsafe { GetMonitorInfoW(hm, &mut mi) }.as_bool() {
        mi.rcWork
    } else {
        crate::shell::monitors::target_monitor().work
    };

    let mut x = pt.x;
    let mut y = pt.y;
    if x + mw > wa.right - s(6.0) {
        x = (pt.x - mw).max(wa.left + s(6.0));
    }
    if y + mh > wa.bottom - s(6.0) {
        y = (wa.bottom - s(6.0) - mh).max(wa.top + s(6.0));
    }

    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            MAIN_CLS,
            w!(""),
            WS_POPUP,
            x,
            y,
            mw,
            mh,
            None,
            None,
            Some(HI.get()),
            None,
        )
    }) else {
        return;
    };
    apply_win11_chrome(hwnd);
    {
        let mut st = DM_ST.borrow_mut();
        st.main_hwnd = hwnd;
        st.anchor_pt = pt;
        st.quick_btns = quick_btns;
        st.main_items = items;
        st.quick_hover = -1;
        st.main_hover = -1;
        st.sub_hover = -1;
        st.active_sub = None;
        st.main_alpha = fade_from(155);
        st.main_track = false;
    }
    unsafe {
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), fade_from(155), LWA_ALPHA);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        if GetForegroundWindow() != hwnd {
            let fg = GetForegroundWindow();
            let ft = if fg.0.is_null() { 0 } else { GetWindowThreadProcessId(fg, None) };
            let me = windows::Win32::System::Threading::GetCurrentThreadId();
            if ft != 0 && ft != me && windows::Win32::System::Threading::AttachThreadInput(me, ft, true).as_bool() {
                let _ = SetForegroundWindow(hwnd);
                let _ = windows::Win32::System::Threading::AttachThreadInput(me, ft, false);
            }
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
        if aether_core::anim::is_enabled() {
            aether_core::anim::beat(hwnd, T_FADE_MAIN);
        }
        OPEN_FG.with(|c| c.set(GetForegroundWindow().0 as isize));
        let _ = SetTimer(Some(hwnd), T_WATCH, 120, None);
    }
}

fn draw_row_icon(icon: IconStyle, cx: f32, cy: f32, enabled: bool, pal: &Palette) {
    if !enabled {
        if let IconStyle::Mono(g) | IconStyle::Accent(g) | IconStyle::Color(g, _, _, _) = icon {
            glyph(g, TF_GLYPH.borrow().as_ref(), cx, cy, sf(10.0), pal.sub2, 1.0);
        }
        return;
    }
    match icon {
        IconStyle::None => {}
        IconStyle::Mono(g) => {
            glyph(g, TF_GLYPH.borrow().as_ref(), cx, cy, sf(10.0), pal.text, 0.92);
        }
        IconStyle::Accent(g) => {
            glyph(g, TF_GLYPH.borrow().as_ref(), cx, cy, sf(10.0), pal.accent, 1.0);
        }
        IconStyle::Color(g, r, gr, b) => {
            glyph(g, TF_GLYPH.borrow().as_ref(), cx, cy, sf(10.0), rgba(r, gr, b, 1.0), 1.0);
        }
        IconStyle::RadioDot => {
            let rad = sf(3.2);
            fill_rr(cx - rad, cy - rad, cx + rad, cy + rad, rad, pal.accent, 1.0);
        }
        IconStyle::Checkmark => {
            glyph(0xE73E, TF_GLYPH.borrow().as_ref(), cx, cy, sf(9.5), pal.accent, 1.0);
        }
        IconStyle::TerminalBadge => {
            // A dark rounded tile + subtle rim + crisp `>_`
            let hw = sf(8.5);
            let hh = sf(7.0);
            fill_rr(cx - hw, cy - hh, cx + hw, cy + hh, sf(3.0), rgba(28, 30, 36, 1.0), 1.0);
            if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
                set_color(rgba(255, 255, 255, 0.22), 1.0);
                let rr = aether_shell_rt::drawing::shaped(D2D1_ROUNDED_RECT {
                    rect: rf(cx - hw + 0.5, cy - hh + 0.5, cx + hw - 0.5, cy + hh - 0.5),
                    radiusX: sf(2.5),
                    radiusY: sf(2.5),
                });
                unsafe { rt.DrawRoundedRectangle(&rr, br, 1.0, None) };
            }
            glyph(0xE756, TF_GLYPH.borrow().as_ref(), cx, cy + sf(0.5), sf(6.5), rgba(242, 246, 255, 1.0), 1.0);
        }
        IconStyle::YellowFolder => {
            // A yellow folder with a tab
            let hw = sf(8.0);
            let hh = sf(6.5);
            fill_rr(cx - hw, cy - hh, cx - sf(1.0), cy - hh + sf(3.5), sf(1.8), rgba(226, 165, 36, 1.0), 1.0);
            fill_rr(cx - hw, cy - hh + sf(2.0), cx + hw, cy + hh, sf(2.5), rgba(248, 200, 68, 1.0), 1.0);
            fill_rr(cx - hw + sf(1.0), cy - hh + sf(3.2), cx + hw - sf(1.0), cy - hh + sf(4.4), sf(0.6), rgba(255, 232, 148, 0.85), 1.0);
        }
        IconStyle::PlusCircle => {
            let rad = sf(7.5);
            fill_rr(cx - rad, cy - rad, cx + rad, cy + rad, rad, pal.accent_soft, 1.0);
            if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
                set_color(pal.accent, 0.72);
                let rr = aether_shell_rt::drawing::shaped(D2D1_ROUNDED_RECT {
                    rect: rf(cx - rad + 0.5, cy - rad + 0.5, cx + rad - 0.5, cy + rad - 0.5),
                    radiusX: rad - 0.5,
                    radiusY: rad - 0.5,
                });
                unsafe { rt.DrawRoundedRectangle(&rr, br, 1.0, None) };
            }
            glyph(0xE710, TF_GLYPH.borrow().as_ref(), cx, cy, sf(6.8), pal.accent, 1.0);
        }
    }
}

fn paint_menu_window(h: HWND, is_sub: bool) {
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let (cw, ch) = (rc.right - rc.left, rc.bottom - rc.top);
    let mut ps = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(h, &mut ps) };
    if cw <= 0 || ch <= 0 {
        let _ = unsafe { EndPaint(h, &ps) };
        return;
    }

    let (quick_btns, items, q_hover, hover, active_sub) = {
        let st = DM_ST.borrow();
        if is_sub {
            (Vec::new(), st.sub_items.clone(), -1, st.sub_hover, None)
        } else {
            (st.quick_btns.clone(), st.main_items.clone(), st.quick_hover, st.main_hover, st.active_sub)
        }
    };

    if !MEMDC.get().0.is_null() {
        ensure_mem(cw, ch);
        let rt_opt = RT.borrow().clone();
        if let Some(rt) = rt_opt {
            let br = RECT { left: 0, top: 0, right: cw, bottom: ch };
            if unsafe { rt.BindDC(MEMDC.get(), &br) }.is_ok() {
                let mut wr = RECT::default();
                let _ = unsafe { GetWindowRect(h, &mut wr) };
                unsafe {
                    rt.BeginDraw();
                    rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
                }
                let pal = *PALETTE.borrow();
                let (fw, fh) = (cw as f32, ch as f32);
                let light = LIGHT.get();

                // Authentic Win11 Frosted Acrylic/Mica backdrop + ultra-subtle wallpaper accent tint
                mica_begin(h, &wr);
                crate::features::glass::live_glass_fill(0.0, 0.0, fw, fh, 0.0);
                let veil = if light {
                    rgba(250, 251, 254, 0.85)
                } else {
                    rgba(34, 35, 42, 0.82)
                };
                fill_rr(0.0, 0.0, fw, fh, 0.0, veil, 1.0);
                fill_rr(
                    0.0,
                    0.0,
                    fw,
                    fh,
                    0.0,
                    D2D1_COLOR_F { r: pal.accent.r, g: pal.accent.g, b: pal.accent.b, a: if light { 0.025 } else { 0.035 } },
                    1.0,
                );
                // Top specular glass highlight (1px subtle light sheen)
                fill_rr(
                    0.0,
                    0.0,
                    fw,
                    1.0,
                    0.0,
                    if light { rgba(255, 255, 255, 0.85) } else { rgba(255, 255, 255, 0.11) },
                    1.0,
                );

                // The row of quick actions (only on main menu)
                let mut y = if !is_sub {
                    let qn = quick_btns.len();
                    for (i, qb) in quick_btns.iter().enumerate() {
                        let r = quick_btn_rect(fw, i, qn);
                        let hot = q_hover == i as i32 && qb.enabled;
                        if qb.active {
                            fill_rr(r.left, r.top, r.right, r.bottom, sf(7.0), pal.accent_soft, 1.0);
                        } else if hot {
                            fill_rr(r.left, r.top, r.right, r.bottom, sf(7.0), pal.hover, 1.0);
                        }
                        let ic_col = if !qb.enabled {
                            pal.sub2
                        } else if qb.active {
                            pal.accent
                        } else {
                            pal.text
                        };
                        let cx = (r.left + r.right) * 0.5;
                        glyph(qb.glyph, TF_GLYPH.borrow().as_ref(), cx, r.top + sf(15.0), sf(10.0), ic_col, 1.0);
                        text(
                            qb.label,
                            TF_XSC.borrow().as_ref(),
                            r.left,
                            r.top + sf(25.0),
                            r.right,
                            r.bottom - sf(2.0),
                            if qb.enabled { if qb.active { pal.accent } else { pal.sub } } else { pal.sub2 },
                            1.0,
                        );
                    }
                    let sep_y = sf(53.0);
                    fill_rr(sf(10.0), sep_y, fw - sf(10.0), sep_y + 1.0, 0.0, pal.sep, 1.0);
                    quick_bar_h() as f32
                } else {
                    s(6.0) as f32
                };

                let mx = sf(5.0);
                let icon_cx = sf(24.0);
                let text_l = sf(44.0);
                for (i, r) in items.iter().enumerate() {
                    let rh = row_h(r) as f32;
                    if r.sep {
                        let sy = (y + rh * 0.5).floor();
                        fill_rr(sf(12.0), sy, fw - sf(12.0), sy + 1.0, 0.0, pal.sep, 1.0);
                        y += rh;
                        continue;
                    }
                    let is_active_sub = matches!(r.act, DeskAct::Sub(sid) if active_sub == Some(sid));
                    let is_hot = (hover == i as i32 || is_active_sub) && r.enabled;
                    if is_hot {
                        fill_rr(mx, y + sf(1.0), fw - mx, y + rh - sf(1.0), sf(6.0), pal.hover, 1.0);
                        // Fluent 2 left focus pill indicator (3px × 14px rounded accent bar)
                        let pill_h = sf(14.0);
                        let py = y + (rh - pill_h) * 0.5;
                        fill_rr(mx + sf(2.0), py, mx + sf(5.0), py + pill_h, sf(1.5), pal.accent, 0.92);
                    }

                    let fg = if !r.enabled { pal.sub2 } else { pal.text };
                    draw_row_icon(r.icon, icon_cx, y + rh * 0.5, r.enabled, &pal);

                    let right_pad = if r.has_sub() {
                        if !r.shortcut.is_empty() { sf(86.0) } else { sf(30.0) }
                    } else if !r.shortcut.is_empty() {
                        sf(66.0)
                    } else {
                        sf(14.0)
                    };
                    text(
                        r.label,
                        TF_S.borrow().as_ref(),
                        text_l,
                        y,
                        fw - right_pad,
                        y + rh,
                        fg,
                        1.0,
                    );

                    if !r.shortcut.is_empty() {
                        let sr = if r.has_sub() { fw - sf(28.0) } else { fw - sf(14.0) };
                        text(
                            r.shortcut,
                            TF_XS.borrow().as_ref(),
                            sr - sf(64.0),
                            y,
                            sr,
                            y + rh,
                            pal.sub,
                            0.85,
                        );
                    }
                    if r.has_sub() {
                        glyph(0xE76C, TF_GLYPH.borrow().as_ref(), fw - sf(18.0), y + rh * 0.5, sf(7.5), pal.sub, 0.9);
                    }

                    y += rh;
                }

                let _ = unsafe { rt.EndDraw(None, None) };
                unsafe {
                    let _ = BitBlt(hdc, 0, 0, cw, ch, Some(MEMDC.get()), 0, 0, SRCCOPY);
                }
            }
        }
    }
    let _ = unsafe { EndPaint(h, &ps) };
    aether_shell_rt::win::tell(h, || menu_places(is_sub, cw as f32));
}

fn execute_act(act: DeskAct) {
    let pt = DM_ST.borrow().anchor_pt;
    desk_menu_close();
    match act {
        DeskAct::None | DeskAct::Sub(_) => {}
        DeskAct::ViewLarge => super::icons::desk_set_icon_size(96),
        DeskAct::ViewMedium => super::icons::desk_set_icon_size(48),
        DeskAct::ViewSmall => super::icons::desk_set_icon_size(32),
        DeskAct::ViewAutoArrange => super::icons::desk_icons_auto_arrange(),
        DeskAct::ViewToggleShow => super::icons::desk_toggle_hidden(),
        DeskAct::SortName => super::icons::desk_sort(0),
        DeskAct::SortSize => super::icons::desk_sort(1),
        DeskAct::SortType => super::icons::desk_sort(2),
        DeskAct::SortDate => super::icons::desk_sort(3),
        DeskAct::Refresh => super::icons::desk_icons_reload(),
        DeskAct::Paste => super::commands::desk_paste(false),
        DeskAct::PasteShortcut => super::commands::desk_paste(true),
        DeskAct::NewFolder => super::commands::desk_create_new_item(true),
        DeskAct::NewTextFile => super::commands::desk_create_new_item(false),
        DeskAct::NewShortcut => super::commands::desk_create_shortcut_wizard(),
        DeskAct::NewShellMore => super::commands::desk_open_classic_new_menu(pt),
        DeskAct::EditWidgets => crate::shell::widgets::wg_toggle_edit_mode(),
        DeskAct::OpenTerminal => super::commands::open_desktop_terminal(),
        DeskAct::DisplaySettings => crate::shell::open::shell_open("ms-settings:display"),
        DeskAct::PersonalizeAether => crate::shell::open::open_aether_settings(Some("--page=appearance")),
        DeskAct::NextWallpaper => crate::features::wallpaper::slideshow::slideshow_next(),
        DeskAct::ChooseWallpaper => crate::shell::open::open_aether_settings(Some("--page=background")),
        DeskAct::EmptyRecycleBin => super::commands::desk_recycle_empty(),
        DeskAct::WindowsPersonalize => crate::shell::open::shell_open("ms-settings:personalization"),
        DeskAct::AetherTaskbarMenu => crate::shell::hooks::main_menu(MSG.get(), pt, false),
    }
}

/// The next row in the direction `by` that can be used, round and round. `from` -1: from the end it comes in at.
fn next_row(items: &[MenuRow], from: i32, by: i32) -> i32 {
    let n = items.len() as i32;
    let start = if from < 0 && by < 0 { n } else { from };
    (1..=n).map(|k| (start + by * k).rem_euclid(n)).find(|&i| !items[i as usize].sep && items[i as usize].enabled).unwrap_or(-1)
}

/// A key for the menu. The sub menu never has the focus; it has the keys while one of its rows is lit.
fn menu_key(h: HWND, key: VIRTUAL_KEY) {
    enum Then {
        Nothing,
        Draw,
        Close,
        CloseSub,
        Open(SubId, usize),
        Run(DeskAct),
    }
    let then = {
        let mut st = DM_ST.borrow_mut();
        let st = &mut *st;
        let in_sub = st.active_sub.is_some() && st.sub_hover >= 0;
        let in_quick = !in_sub && st.quick_hover >= 0;
        let row = if in_sub { st.sub_items.get(st.sub_hover as usize) } else { st.main_items.get(st.main_hover.max(0) as usize).filter(|_| st.main_hover >= 0) };
        let act = row.filter(|r| r.enabled).map_or(DeskAct::None, |r| r.act);
        match key {
            VK_ESCAPE | VK_LEFT if in_sub => Then::CloseSub,
            VK_ESCAPE => Then::Close,
            VK_DOWN | VK_UP | VK_HOME | VK_END => {
                let by = if matches!(key, VK_DOWN | VK_HOME) { 1 } else { -1 };
                let edge = matches!(key, VK_HOME | VK_END);
                if in_sub {
                    st.sub_hover = next_row(&st.sub_items, if edge { -1 } else { st.sub_hover }, by);
                } else {
                    let to = next_row(&st.main_items, if edge || in_quick { -1 } else { st.main_hover }, by);
                    // Above the first row are the quick actions.
                    let up = !edge && !in_quick && by < 0 && st.main_hover >= 0 && to > st.main_hover;
                    let quick = if up { st.quick_btns.iter().position(|b| b.enabled) } else { None };
                    (st.quick_hover, st.main_hover) = quick.map_or((-1, to), |q| (q as i32, -1));
                }
                Then::Draw
            }
            VK_LEFT | VK_RIGHT if in_quick => {
                let (n, by) = (st.quick_btns.len() as i32, if key == VK_RIGHT { 1 } else { -1 });
                let to = (1..=n).map(|k| (st.quick_hover + by * k).rem_euclid(n)).find(|&i| st.quick_btns[i as usize].enabled);
                st.quick_hover = to.unwrap_or(st.quick_hover);
                Then::Draw
            }
            VK_RETURN | VK_SPACE if in_quick => {
                Then::Run(st.quick_btns.get(st.quick_hover as usize).filter(|b| b.enabled).map_or(DeskAct::None, |b| b.act))
            }
            VK_RIGHT | VK_RETURN | VK_SPACE => match act {
                DeskAct::Sub(sub) => Then::Open(sub, st.main_hover as usize),
                DeskAct::None => Then::Nothing,
                act if key != VK_RIGHT => Then::Run(act),
                _ => Then::Nothing,
            },
            _ => Then::Nothing,
        }
    };
    let sub = match then {
        Then::Nothing | Then::Run(DeskAct::None) => return,
        Then::Close => return desk_menu_close(),
        Then::Run(act) => return execute_act(act),
        Then::CloseSub => {
            close_sub_only();
            HWND::default()
        }
        Then::Open(sub, row) => {
            open_sub(sub, row);
            let mut st = DM_ST.borrow_mut();
            st.sub_hover = next_row(&st.sub_items, -1, 1);
            st.sub_hwnd
        }
        Then::Draw => {
            // A sub menu that the mouse opened belongs to the row that was left.
            let (sub, keep) = {
                let st = DM_ST.borrow();
                (st.sub_hwnd, st.sub_hover >= 0)
            };
            if !keep && !sub.0.is_null() {
                close_sub_only();
                HWND::default()
            } else {
                sub
            }
        }
    };
    // SAFETY: our own windows; one that is gone gives an error.
    unsafe {
        let _ = InvalidateRect(Some(h), None, false);
        if !sub.0.is_null() {
            let _ = InvalidateRect(Some(sub), None, false);
        }
    }
}

/// What a screen reader hears of the menu or its sub menu. The words are those that were drawn.
fn menu_places(is_sub: bool, cw: f32) -> Vec<Item> {
    let st = DM_ST.borrow();
    let (items, hover, top) = if is_sub { (&st.sub_items, st.sub_hover, s(6.0)) } else { (&st.main_items, st.main_hover, quick_bar_h()) };
    let mut out = Vec::new();
    if !is_sub {
        for (i, b) in st.quick_btns.iter().enumerate() {
            let r = quick_btn_rect(cw, i, st.quick_btns.len());
            let role = if b.active { Role::Choice(true) } else { Role::Button };
            let item = Item::new(100 + i as i32, role, [r.left, r.top, r.right, r.bottom]);
            out.push(Item { enabled: b.enabled, focused: st.quick_hover == i as i32, ..item });
        }
    }
    for (i, r) in items.iter().enumerate().filter(|(_, r)| !r.sep) {
        let y = row_top(items, i, top) as f32;
        let role = if matches!(r.icon, IconStyle::RadioDot | IconStyle::Checkmark) { Role::Choice(true) } else { Role::Button };
        let item = Item::new(1 + i as i32, role, [0.0, y, cw, y + row_h(r) as f32]);
        out.push(Item { enabled: r.enabled, focused: hover == i as i32, ..item });
    }
    out
}

unsafe extern "system" fn dm_main_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint_menu_window(h, false);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_TIMER if wp.0 == T_FADE_MAIN => {
            let next = {
                let mut st = DM_ST.borrow_mut();
                st.main_alpha = st.main_alpha.saturating_add(22);
                st.main_alpha
            };
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), next, LWA_ALPHA);
            if next == 255 {
                aether_core::anim::beat_end(h, T_FADE_MAIN);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetClientRect(h, &mut rc);
            let cw = (rc.right - rc.left) as f32;

            let (changed, sub_opt, idx_for_sub, need_track) = {
                let mut st = DM_ST.borrow_mut();
                let need_track = !st.main_track;
                st.main_track = true;
                let qh = hit_quick(cw, st.quick_btns.len(), x, y);
                let mh = if qh >= 0 { -1 } else { hit_row(&st.main_items, y, quick_bar_h()) };
                let changed = st.quick_hover != qh || st.main_hover != mh;
                st.quick_hover = qh;
                st.main_hover = mh;
                let sub_opt = if mh >= 0 {
                    match st.main_items[mh as usize].act {
                        DeskAct::Sub(sid) => Some(sid),
                        _ => None,
                    }
                } else {
                    None
                };
                (changed, sub_opt, mh, need_track)
            };
            if need_track {
                arm_mouse_leave(h);
            }
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
                if let Some(sid) = sub_opt {
                    open_sub(sid, idx_for_sub as usize);
                } else if idx_for_sub >= 0 || DM_ST.borrow().quick_hover >= 0 {
                    close_sub_only();
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE_ID => {
            let changed = {
                let mut st = DM_ST.borrow_mut();
                st.main_track = false;
                let c = st.quick_hover != -1 || st.main_hover != -1;
                st.quick_hover = -1;
                st.main_hover = -1;
                c
            };
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetClientRect(h, &mut rc);
            let cw = (rc.right - rc.left) as f32;
            let chosen = {
                let st = DM_ST.borrow();
                let qh = hit_quick(cw, st.quick_btns.len(), x, y);
                if qh >= 0 {
                    let qb = &st.quick_btns[qh as usize];
                    if qb.enabled { Some((0usize, qb.act)) } else { None }
                } else {
                    let idx = hit_row(&st.main_items, y, quick_bar_h());
                    if idx >= 0 {
                        let r = &st.main_items[idx as usize];
                        if r.enabled { Some((idx as usize, r.act)) } else { None }
                    } else {
                        None
                    }
                }
            };
            if let Some((idx, act)) = chosen {
                if let DeskAct::Sub(sid) = act {
                    open_sub(sid, idx);
                } else {
                    execute_act(act);
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            menu_key(h, VIRTUAL_KEY(wp.0 as u16));
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE {
                let other = HWND(lp.0 as *mut c_void);
                let sub_h = DM_ST.borrow().sub_hwnd;
                if other != sub_h {
                    desk_menu_close();
                }
            }
            LRESULT(0)
        }
        // Alt (Alt+Tab, Alt+F4, ...) and system cancel requests close the menu, like a native menu.
        WM_SYSKEYDOWN | WM_CANCELMODE => {
            desk_menu_close();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_WATCH => {
            let fg = GetForegroundWindow();
            let sub_h = DM_ST.borrow().sub_hwnd;
            let open_fg = OPEN_FG.with(|c| c.get());
            if !fg.0.is_null() && fg != h && fg != sub_h && fg.0 as isize != open_fg {
                desk_menu_close();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

unsafe extern "system" fn dm_sub_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint_menu_window(h, true);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_TIMER if wp.0 == T_FADE_SUB => {
            let next = {
                let mut st = DM_ST.borrow_mut();
                st.sub_alpha = st.sub_alpha.saturating_add(24);
                st.sub_alpha
            };
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), next, LWA_ALPHA);
            if next == 255 {
                aether_core::anim::beat_end(h, T_FADE_SUB);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let (changed, need_track) = {
                let mut st = DM_ST.borrow_mut();
                let nt = !st.sub_track;
                st.sub_track = true;
                let idx = hit_row(&st.sub_items, y, s(6.0));
                let c = st.sub_hover != idx;
                st.sub_hover = idx;
                (c, nt)
            };
            if need_track {
                arm_mouse_leave(h);
            }
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE_ID => {
            let changed = {
                let mut st = DM_ST.borrow_mut();
                st.sub_track = false;
                let c = st.sub_hover != -1;
                st.sub_hover = -1;
                c
            };
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let chosen = {
                let st = DM_ST.borrow();
                let idx = hit_row(&st.sub_items, y, s(6.0));
                if idx >= 0 && st.sub_items[idx as usize].enabled {
                    Some(st.sub_items[idx as usize].act)
                } else {
                    None
                }
            };
            if let Some(act) = chosen {
                execute_act(act);
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE {
                let other = HWND(lp.0 as *mut c_void);
                let main_h = DM_ST.borrow().main_hwnd;
                if other != main_h {
                    desk_menu_close();
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
