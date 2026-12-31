//! Borderless indigo-Mica `AetherWindow` host with `GWLP_USERDATA` + Deferred `Effect` Queue.
//!
//! Eliminates `RefCell already borrowed` panics by design: Win32/COM/Dialog side effects are
//! always returned as [`Effect`] values and executed strictly after `&mut H` is released.
//! Preserves native Windows 11 Snap Layouts (`HTMAXBUTTON`), smooth resize borders, shadow,
//! `WM_DPICHANGED`, live `AetherRS.SettingsChanged` theme sync, and `SIZE_MINIMIZED` lazy teardown.

use std::time::Instant;

use aether_core::app_frame::{apply_frame, restore_window, save_window, settings_msg, show_first};
use aether_core::wide::{pcw, to_wide_z};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, InvalidateRect, ScreenToClient, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TME_NONCLIENT,
    TRACKMOUSEEVENT, VK_CONTROL, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW,
    GetWindowLongPtrW, IsIconic, IsZoomed, KillTimer, LoadCursorW,
    PostMessageW, PostQuitMessage, RegisterClassExW, SetCursor, SetTimer, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, TranslateMessage, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT,
    GWLP_USERDATA, HTCAPTION, HTCLIENT, HTMAXBUTTON, HTTOP, IDC_ARROW, IDC_HAND, IDC_IBEAM,
    IDC_SIZENS, IDC_SIZEWE, SC_KEYMENU, MINMAXINFO, MSG, NCCALCSIZE_PARAMS, SIZE_MINIMIZED, SM_CXPADDEDBORDER,
    SM_CXSIZEFRAME, SM_CYSIZEFRAME, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER, SW_MAXIMIZE,
    SW_MINIMIZE, SW_RESTORE, WM_APP, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND,
    WM_GETMINMAXINFO, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEHWHEEL,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCHITTEST, WM_NCLBUTTONDBLCLK,
    WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSEMOVE, WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR,
    WM_SETTINGCHANGE, WM_SIZE, WM_SYSCOLORCHANGE, WM_SYSCOMMAND, WM_TIMER, WNDCLASSEXW, WS_CAPTION, WS_CLIPCHILDREN,
    WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_THICKFRAME,
};

use crate::caption::{
    draw_caption_buttons, CaptionButton, CaptionRects, CAPTION_TITLE_H,
};
use crate::field::{self, Field, Heard};
use crate::layout::{Rect, Size};
use crate::render::{DrawCtx, UiSurface, D2DERR_RECREATE_TARGET};
use crate::theme::ThemeTokens;

const WM_NCMOUSELEAVE: u32 = 0x02A2;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_DWMCOLORIZATIONCOLORCHANGED: u32 = 0x0320;
const TIMER_ANIM: usize = 1;
const TIMER_ONCE: usize = 2;
const TITLE_H: f32 = CAPTION_TITLE_H;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseBtn {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorKind {
    Arrow,
    Hand,
    Beam,
    ResizeH,
    ResizeV,
}

/// Window creation parameters.
#[derive(Clone, Debug)]
pub struct WindowConfig {
    pub class_name: String,
    pub title: String,
    pub persist_key: Option<String>,
    pub width: i32,
    pub height: i32,
    pub min_width: i32,
    pub min_height: i32,
}

impl WindowConfig {
    pub fn new(class_name: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            class_name: class_name.into(),
            title: title.into(),
            persist_key: None,
            width: 1180,
            height: 760,
            min_width: 720,
            min_height: 480,
        }
    }
}

/// High-level DIP events delivered to [`AetherApp::on_event`].
#[derive(Clone, Copy, Debug)]
pub enum UiEvent {
    Resize(Size),
    PointerMove { x: f32, y: f32, shift: bool, ctrl: bool },
    PointerDown { x: f32, y: f32, btn: MouseBtn, shift: bool, ctrl: bool },
    PointerUp { x: f32, y: f32, btn: MouseBtn },
    DoubleClick { x: f32, y: f32 },
    PointerLeave,
    Wheel { x: f32, y: f32, delta: f32, horizontal: bool, shift: bool, ctrl: bool },
    KeyDown { vk: u16, shift: bool, ctrl: bool },
    Char(char),
    ThemeChanged,
    /// Animation tick (`dt_secs`). Only fires while `Effect::Animate(true)` is active.
    Tick(f32),
    /// The time of `Effect::Later` has come.
    Later,
    /// Somebody wrote in a field: `field::text` has what is in it now.
    FieldChanged(u16),
    /// The keyboard went into a field, with the mouse or with Tab.
    FieldEntered(u16),
    /// The window is small in the taskbar now, or shown again. Nothing is drawn in between.
    Hidden(bool),
    /// A message with a name (`RegisterWindowMessageW`) from another program, and its number.
    Told { message: u32, number: usize },
    /// The frame of the Tab key went to this place. A place outside the picture can be brought into it now.
    Walked(Rect),
    /// Custom `WM_APP + offset` wake-up posted by an `aether_core::worker::AsyncWorker`.
    WorkerWake(u32),
}

/// Deferred side-effects executed by `AetherWindow` after `&mut app` is released.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Redraw,
    Animate(bool),
    Capture(bool),
    SetCursor(CursorKind),
    /// `UiEvent::Later` comes once after so many milliseconds. 0 = not any more.
    Later(u32),
    /// The keyboard goes to this field; none: to the window itself.
    Focus(Option<u16>),
    /// Put the text from `AetherApp::fields` into this field again.
    FillField(u16),
    Minimize,
    ToggleMaximize,
    Close,
}

/// Read-only window metadata passed alongside [`UiEvent`].
#[derive(Clone, Copy, Debug)]
pub struct WindowCtx {
    pub hwnd: HWND,
    pub size: Size,
    pub scale: f32,
    pub maximized: bool,
    pub theme: ThemeTokens,
}

/// Trait implemented by every `aether-ui` application (`Store v2`, `Photos v2`, `aether-ui-demo`, etc.).
pub trait AetherApp: 'static {
    fn on_event(&mut self, ctx: &WindowCtx, ev: UiEvent, effects: &mut Vec<Effect>);
    fn on_paint(&mut self, dc: &DrawCtx, ctx: &WindowCtx);
    /// Return `true` if `(x, y)` in the top title strip (`y < 38`) is an interactive control
    /// (so clicking it does not drag the window).
    fn hit_title_control(&self, _ctx: &WindowCtx, _x: f32, _y: f32) -> bool {
        false
    }
    /// Return `false` during full-bleed auto-hide video playback when caption buttons should fade.
    fn caption_opacity(&self) -> f32 {
        1.0
    }
    /// The text fields that are there now. Asked after every event.
    fn fields(&self, _ctx: &WindowCtx) -> Vec<Field> {
        Vec::new()
    }
    /// What can be used in the picture, for screen readers. Only asked while one runs. Using it is a click in its middle.
    fn spoken(&self, _ctx: &WindowCtx) -> Vec<aether_core::uia::Item> {
        Vec::new()
    }
    /// `true`: Tab goes through the places of `spoken`, Enter and the space bar use them, and the window draws the
    /// frame. For apps that don't handle Tab themselves. What comes later in `spoken` lies above.
    fn walks(&self) -> bool {
        false
    }
}

struct WindowHost<H: AetherApp> {
    cfg: WindowConfig,
    app: H,
    surface: UiSurface,
    theme: ThemeTokens,
    scale: f32,
    size: Size,
    cursor: CursorKind,
    caption_hot: Option<CaptionButton>,
    animating: bool,
    last_tick: Instant,
    hidden: bool,
    settings_msg: u32,
    /// Where the frame of the Tab key was in the last picture.
    walked: Option<aether_core::uia::Area>,
}

impl<H: AetherApp> WindowHost<H> {
    fn tell(&mut self, hwnd: HWND, ev: UiEvent) {
        let ctx = self.ctx(hwnd);
        let mut effects = Vec::new();
        self.app.on_event(&ctx, ev, &mut effects);
        self.apply_effects(hwnd, &effects);
    }

    fn ctx(&self, hwnd: HWND) -> WindowCtx {
        // SAFETY: read-only window state query.
        let maximized = unsafe { IsZoomed(hwnd) }.as_bool();
        WindowCtx {
            hwnd,
            size: self.size,
            scale: self.scale,
            maximized,
            theme: self.theme,
        }
    }

    fn caption_rects(&self) -> CaptionRects {
        CaptionRects::top_right(self.size.w, 0.0, TITLE_H, 1.0)
    }

    fn hit_caption(&self, x: f32, y: f32) -> Option<CaptionButton> {
        if y < 0.0 || y >= TITLE_H {
            return None;
        }
        self.caption_rects().hit(x, y)
    }

    fn apply_effects(&mut self, hwnd: HWND, effects: &[Effect]) {
        let mut need_redraw = false;
        let fields = self.app.fields(&self.ctx(hwnd));
        field::arrange(hwnd, self.scale, self.theme.dark, &fields);
        for &ef in effects {
            match ef {
                Effect::Redraw => need_redraw = true,
                Effect::Animate(on) => {
                    if on && !self.animating {
                        self.animating = true;
                        self.last_tick = Instant::now();
                        // SAFETY: window owned by UI thread.
                        unsafe { SetTimer(Some(hwnd), TIMER_ANIM, 15, None) };
                    } else if !on && self.animating {
                        self.animating = false;
                        // SAFETY: window owned by UI thread.
                        let _ = unsafe { KillTimer(Some(hwnd), TIMER_ANIM) };
                    }
                }
                // SAFETY: no pointers; a window that is gone gives an error.
                Effect::Capture(on) => unsafe {
                    if on {
                        SetCapture(hwnd);
                    } else {
                        let _ = ReleaseCapture();
                    }
                },
                Effect::SetCursor(c) => self.cursor = c,
                Effect::Later(0) => {
                    // SAFETY: a timer of our own window.
                    let _ = unsafe { KillTimer(Some(hwnd), TIMER_ONCE) };
                }
                Effect::Later(ms) => {
                    // SAFETY: a timer of our own window.
                    unsafe { SetTimer(Some(hwnd), TIMER_ONCE, ms, None) };
                }
                Effect::Focus(id) => field::focus(hwnd, id),
                Effect::FillField(id) => field::fill(id, &fields),
                Effect::Minimize => {
                    // SAFETY: window owned by UI thread.
                    let _ = unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
                }
                // SAFETY: no pointers; a window that is gone gives an error.
                Effect::ToggleMaximize => unsafe {
                    let cmd = if IsZoomed(hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE };
                    let _ = ShowWindow(hwnd, cmd);
                },
                Effect::Close => {
                    // SAFETY: window owned by UI thread.
                    let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                }
            }
        }
        if need_redraw {
            // SAFETY: invalidates client area for repaint.
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        }
    }
}

/// Create and run a borderless indigo-Mica `AetherWindow` message loop until closed.
pub fn run_window<H: AetherApp>(cfg: WindowConfig, app: H) -> Result<(), String> {
    // Text fields tell screen readers their names over COM.
    let _com = aether_core::com::ComGuard::sta();
    let surface = UiSurface::new_for_app(&cfg.class_name)
        .ok_or_else(|| "failed to initialize Direct2D".to_string())?;
    let theme = ThemeTokens::load_live();
    let cls_w = to_wide_z(&cfg.class_name);
    let title_w = to_wide_z(&cfg.title);

    // SAFETY: standard Win32 class registration and top-level window creation on UI thread.
    unsafe {
        let hinst = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc::<H>),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: pcw(&cls_w),
            ..Default::default()
        };
        RegisterClassExW(&wc);

        let style = WS_OVERLAPPED
            | WS_CAPTION
            | WS_SYSMENU
            | WS_THICKFRAME
            | WS_MINIMIZEBOX
            | WS_MAXIMIZEBOX
            | WS_CLIPCHILDREN;

        let hwnd = CreateWindowExW(
            Default::default(),
            pcw(&cls_w),
            pcw(&title_w),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            cfg.width,
            cfg.height,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

        let dpi = GetDpiForWindow(hwnd).max(96) as f32;
        let scale = dpi / 96.0;
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let size = Size::new(
            (rc.right - rc.left).max(1) as f32 / scale,
            (rc.bottom - rc.top).max(1) as f32 / scale,
        );

        let host = Box::new(WindowHost {
            cfg: cfg.clone(),
            app,
            surface,
            theme,
            scale,
            size,
            cursor: CursorKind::Arrow,
            caption_hot: None,
            animating: false,
            last_tick: Instant::now(),
            hidden: false,
            settings_msg: settings_msg(),
            walked: None,
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(host) as isize);

        apply_frame(hwnd, theme.dark, false);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOZORDER | windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE,
        );
        if let Some(key) = &cfg.persist_key {
            if !restore_window(hwnd, key) {
                show_first(hwnd);
            }
        } else {
            show_first(hwnd);
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

fn draw_caption_buttons_raw(
    dc: &DrawCtx,
    ctx: &WindowCtx,
    rects: CaptionRects,
    caption_hot: Option<CaptionButton>,
    op: f32,
) {
    draw_caption_buttons(dc, rects, &ctx.theme, ctx.maximized, caption_hot, true, op);
}

fn frame_xy(hwnd: HWND) -> (i32, i32) {
    // SAFETY: read-only DPI metric query.
    unsafe {
        let dpi = GetDpiForWindow(hwnd).max(96);
        let pad = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        (
            GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + pad,
            GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + pad,
        )
    }
}

fn modifiers() -> (bool, bool) {
    // SAFETY: Win32 key state query.
    unsafe {
        (
            GetKeyState(i32::from(VK_SHIFT.0)) < 0,
            GetKeyState(i32::from(VK_CONTROL.0)) < 0,
        )
    }
}

unsafe extern "system" fn wnd_proc<H: AetherApp>(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    let heard = field::hear(msg, wp, lp);
    match heard {
        Heard::Answer(r) => return r,
        // SAFETY: only passes the message on.
        Heard::Busy => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        _ => {}
    }
    // SAFETY: `GWLP_USERDATA` holds our `Box<WindowHost<H>>` from creation until `WM_DESTROY`.
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WindowHost<H>;
    if ptr.is_null() {
        // SAFETY: only passes the message on.
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    }
    // SAFETY: the pointer was put there by `run` and is only taken away in WM_DESTROY; one thread.
    let host = unsafe { &mut *ptr };
    if let Heard::Changed(id) | Heard::Entered(id) = heard {
        let ev = if matches!(heard, Heard::Changed(_)) { UiEvent::FieldChanged(id) } else { UiEvent::FieldEntered(id) };
        host.tell(hwnd, ev);
        return LRESULT(0);
    }

    if msg == host.settings_msg
        || msg == WM_SETTINGCHANGE
        || msg == WM_SYSCOLORCHANGE
        || msg == WM_DWMCOLORIZATIONCOLORCHANGED
    {
        host.theme = ThemeTokens::load_live();
        apply_frame(hwnd, host.theme.dark, false);
        let ctx = host.ctx(hwnd);
        let mut effects = vec![Effect::Redraw];
        host.app.on_event(&ctx, UiEvent::ThemeChanged, &mut effects);
        host.apply_effects(hwnd, &effects);
        return LRESULT(0);
    }

    if (0xC000..=0xFFFF).contains(&msg) {
        host.tell(hwnd, UiEvent::Told { message: msg, number: wp.0 });
        return LRESULT(0);
    }

    if (WM_APP..WM_APP + 0x1000).contains(&msg) {
        let ctx = host.ctx(hwnd);
        let mut effects = Vec::new();
        host.app.on_event(&ctx, UiEvent::WorkerWake(msg - WM_APP), &mut effects);
        host.apply_effects(hwnd, &effects);
        return LRESULT(0);
    }

    match msg {
        WM_ERASEBKGND => LRESULT(1),
        // Alt while something is dragged is for the app. It would open the menu of the window when it goes up.
        // SAFETY: only asks who has the mouse.
        WM_SYSCOMMAND if (wp.0 & 0xFFF0) as u32 == SC_KEYMENU && unsafe { GetCapture() } == hwnd => LRESULT(0),
        WM_GETMINMAXINFO => {
            // SAFETY: Win32 guarantees `lp` points to a valid `MINMAXINFO`.
            let mmi = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
            mmi.ptMinTrackSize.x = (host.cfg.min_width as f32 * host.scale).round() as i32;
            mmi.ptMinTrackSize.y = (host.cfg.min_height as f32 * host.scale).round() as i32;
            LRESULT(0)
        }
        WM_NCCALCSIZE if wp.0 != 0 => {
            // SAFETY: Win32 guarantees `lp` points to `NCCALCSIZE_PARAMS` when `wp != 0`.
            let p = unsafe { &mut *(lp.0 as *mut NCCALCSIZE_PARAMS) };
            let (fx, fy) = frame_xy(hwnd);
            p.rgrc[0].left += fx;
            p.rgrc[0].right -= fx;
            p.rgrc[0].bottom -= fy;
            // SAFETY: no pointers; a window that is gone gives an error.
            if unsafe { IsZoomed(hwnd) }.as_bool() {
                p.rgrc[0].top += fy;
            }
            LRESULT(0)
        }
        // SAFETY: only passes the message on.
        WM_NCACTIVATE => unsafe { DefWindowProcW(hwnd, msg, wp, LPARAM(-1)) },
        WM_NCHITTEST => {
            // SAFETY: only passes the message on.
            let def = unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
            if def.0 != HTCLIENT as isize {
                return def;
            }
            let mut pt = POINT {
                x: (lp.0 & 0xFFFF) as i16 as i32,
                y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
            };
            // SAFETY: the output is ours and lives for the call.
            let _ = unsafe { ScreenToClient(hwnd, &mut pt) };
            // SAFETY: no pointers; a window that is gone gives an error.
            if !unsafe { IsZoomed(hwnd) }.as_bool() && pt.y < frame_xy(hwnd).1 {
                return LRESULT(HTTOP as isize);
            }
            let (x, y) = (pt.x as f32 / host.scale, pt.y as f32 / host.scale);
            if y < TITLE_H {
                match host.hit_caption(x, y) {
                    Some(CaptionButton::Max) => return LRESULT(HTMAXBUTTON as isize),
                    Some(_) => return LRESULT(HTCLIENT as isize),
                    None => {
                        let ctx = host.ctx(hwnd);
                        if !host.app.hit_title_control(&ctx, x, y) {
                            return LRESULT(HTCAPTION as isize);
                        }
                    }
                }
            }
            LRESULT(HTCLIENT as isize)
        }
        WM_NCMOUSEMOVE => {
            let want = (wp.0 as u32 == HTMAXBUTTON).then_some(CaptionButton::Max);
            if host.caption_hot != want {
                host.caption_hot = want;
                // SAFETY: no pointers; a window that is gone gives an error.
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE | TME_NONCLIENT,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: the output is ours and lives for the call.
            let _ = unsafe { TrackMouseEvent(&mut tme) };
            // SAFETY: only passes the message on.
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_NCMOUSELEAVE => {
            if host.caption_hot == Some(CaptionButton::Max) {
                host.caption_hot = None;
                // SAFETY: no pointers; a window that is gone gives an error.
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if wp.0 as u32 == HTMAXBUTTON => LRESULT(0),
        WM_NCLBUTTONUP if wp.0 as u32 == HTMAXBUTTON => {
            host.apply_effects(hwnd, &[Effect::ToggleMaximize]);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = (wp.0 & 0xFFFF) as u32;
            host.scale = new_dpi.max(96) as f32 / 96.0;
            // SAFETY: Win32 passes suggested DPI rect in `lp`.
            let suggested = unsafe { &*(lp.0 as *const RECT) };
            // SAFETY: no pointers; a window that is gone gives an error.
            let _ = unsafe {
                SetWindowPos(
                    hwnd,
                    None,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )
            };
            LRESULT(0)
        }
        WM_SIZE => {
            if wp.0 as u32 == SIZE_MINIMIZED {
                // Safe lazy GPU teardown on minimize (never calls SetProcessWorkingSetSize).
                host.surface.drop_gpu_resources();
                if host.animating {
                    host.apply_effects(hwnd, &[Effect::Animate(false)]);
                }
                host.hidden = true;
                host.tell(hwnd, UiEvent::Hidden(true));
                return LRESULT(0);
            }
            if std::mem::take(&mut host.hidden) {
                host.tell(hwnd, UiEvent::Hidden(false));
            }
            let w_px = (lp.0 & 0xFFFF) as u32;
            let h_px = ((lp.0 >> 16) & 0xFFFF) as u32;
            if w_px > 0 && h_px > 0 {
                host.size = Size::new(w_px as f32 / host.scale, h_px as f32 / host.scale);
                let ctx = host.ctx(hwnd);
                let mut effects = vec![Effect::Redraw];
                host.app.on_event(&ctx, UiEvent::Resize(host.size), &mut effects);
                host.apply_effects(hwnd, &effects);
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            // SAFETY: inside WM_PAINT; ended below with the same structure.
            let _ = unsafe { BeginPaint(hwnd, &mut ps) };
            // SAFETY: no pointers; a window that is gone gives an error.
            if !unsafe { IsIconic(hwnd) }.as_bool() && !host.surface.is_occluded() {
                let mut rc = RECT::default();
                // SAFETY: the output is ours and lives for the call.
                let _ = unsafe { GetClientRect(hwnd, &mut rc) };
                let w_px = (rc.right - rc.left).max(1) as u32;
                let h_px = (rc.bottom - rc.top).max(1) as u32;
                host.size = Size::new(w_px as f32 / host.scale, h_px as f32 / host.scale);
                let ctx = host.ctx(hwnd);
                let cap_hot = host.caption_hot;
                let cap_op = host.app.caption_opacity();
                let cap_rects = host.caption_rects();
                let walks = host.app.walks();
                let was = host.walked;
                if let Some(dc) = host.surface.ensure_hwnd(hwnd, w_px, h_px, host.scale) {
                    aether_core::uia::begin();
                    dc.begin_frame();
                    host.app.on_paint(dc, &ctx);
                    draw_caption_buttons_raw(dc, &ctx, cap_rects, cap_hot, cap_op);
                    if walks {
                        host.walked = aether_core::uia::offer(hwnd, 0.0, host.scale, || host.app.spoken(&ctx));
                        if let Some(at) = host.walked {
                            dc.focus_ring(at);
                        }
                    }
                    match dc.end_frame() {
                        Ok(()) => host.surface.mark_first_paint_ok(),
                        Err(hr) if hr == D2DERR_RECREATE_TARGET => {
                            host.surface.drop_gpu_resources();
                            // SAFETY: no pointers; a window that is gone gives an error.
                            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                        }
                        Err(_) => {}
                    }
                }
                if let Some([l, t, r, b]) = host.walked.filter(|_| host.walked != was) {
                    host.tell(hwnd, UiEvent::Walked(Rect::new(l, t, r - l, b - t)));
                }
            }
            // SAFETY: inside WM_PAINT; ended below with the same structure.
            let _ = unsafe { EndPaint(hwnd, &ps) };
            if !host.app.walks() {
                let ctx = host.ctx(hwnd);
                aether_core::uia::present(hwnd, false, 0.0, host.scale, || host.app.spoken(&ctx));
            }
            LRESULT(0)
        }
        WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
            let idc: PCWSTR = match host.cursor {
                CursorKind::Arrow => IDC_ARROW,
                CursorKind::Hand => IDC_HAND,
                CursorKind::Beam => IDC_IBEAM,
                CursorKind::ResizeH => IDC_SIZEWE,
                CursorKind::ResizeV => IDC_SIZENS,
            };
            // SAFETY: only a question to Windows.
            let _ = unsafe { SetCursor(LoadCursorW(None, idc).ok()) };
            LRESULT(1)
        }
        WM_MOUSEMOVE => {
            let x = (lp.0 & 0xFFFF) as i16 as f32 / host.scale;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32 / host.scale;
            let cap = host.hit_caption(x, y);
            let mut effects = Vec::new();
            if cap != host.caption_hot {
                host.caption_hot = cap;
                effects.push(Effect::Redraw);
            }
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: the output is ours and lives for the call.
            let _ = unsafe { TrackMouseEvent(&mut tme) };
            let (shift, ctrl) = modifiers();
            let ctx = host.ctx(hwnd);
            host.app.on_event(&ctx, UiEvent::PointerMove { x, y, shift, ctrl }, &mut effects);
            host.apply_effects(hwnd, &effects);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let mut effects = Vec::new();
            if host.caption_hot.take().is_some() {
                effects.push(Effect::Redraw);
            }
            let ctx = host.ctx(hwnd);
            host.app.on_event(&ctx, UiEvent::PointerLeave, &mut effects);
            host.apply_effects(hwnd, &effects);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lp.0 & 0xFFFF) as i16 as f32 / host.scale;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32 / host.scale;
            if let Some(cap) = host.hit_caption(x, y) {
                match cap {
                    CaptionButton::Min => host.apply_effects(hwnd, &[Effect::Minimize]),
                    CaptionButton::Max => host.apply_effects(hwnd, &[Effect::ToggleMaximize]),
                    CaptionButton::Close => host.apply_effects(hwnd, &[Effect::Close]),
                }
                return LRESULT(0);
            }
            let (shift, ctrl) = modifiers();
            let ctx = host.ctx(hwnd);
            let mut effects = Vec::new();
            host.app.on_event(
                &ctx,
                UiEvent::PointerDown { x, y, btn: MouseBtn::Left, shift, ctrl },
                &mut effects,
            );
            host.apply_effects(hwnd, &effects);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lp.0 & 0xFFFF) as i16 as f32 / host.scale;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32 / host.scale;
            let ctx = host.ctx(hwnd);
            let mut effects = Vec::new();
            host.app.on_event(&ctx, UiEvent::PointerUp { x, y, btn: MouseBtn::Left }, &mut effects);
            host.apply_effects(hwnd, &effects);
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let x = (lp.0 & 0xFFFF) as i16 as f32 / host.scale;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32 / host.scale;
            let ctx = host.ctx(hwnd);
            let mut effects = Vec::new();
            host.app.on_event(&ctx, UiEvent::DoubleClick { x, y }, &mut effects);
            host.apply_effects(hwnd, &effects);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let x = (lp.0 & 0xFFFF) as i16 as f32 / host.scale;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32 / host.scale;
            let ctx = host.ctx(hwnd);
            let mut effects = Vec::new();
            host.app.on_event(&ctx, UiEvent::PointerUp { x, y, btn: MouseBtn::Right }, &mut effects);
            host.apply_effects(hwnd, &effects);
            LRESULT(0)
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32 / 120.0;
            let mut pt = POINT {
                x: (lp.0 & 0xFFFF) as i16 as i32,
                y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
            };
            // SAFETY: the output is ours and lives for the call.
            let _ = unsafe { ScreenToClient(hwnd, &mut pt) };
            let (shift, ctrl) = modifiers();
            let ctx = host.ctx(hwnd);
            let mut effects = Vec::new();
            host.app.on_event(
                &ctx,
                UiEvent::Wheel {
                    x: pt.x as f32 / host.scale,
                    y: pt.y as f32 / host.scale,
                    delta,
                    horizontal: msg == WM_MOUSEHWHEEL,
                    shift,
                    ctrl,
                },
                &mut effects,
            );
            host.apply_effects(hwnd, &effects);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let (shift, ctrl) = modifiers();
            let ctx = host.ctx(hwnd);
            let mut effects = Vec::new();
            host.app.on_event(
                &ctx,
                UiEvent::KeyDown { vk: (wp.0 & 0xFFFF) as u16, shift, ctrl },
                &mut effects,
            );
            host.apply_effects(hwnd, &effects);
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wp.0 as u32) {
                let ctx = host.ctx(hwnd);
                let mut effects = Vec::new();
                host.app.on_event(&ctx, UiEvent::Char(ch), &mut effects);
                host.apply_effects(hwnd, &effects);
            }
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TIMER_ANIM => {
            let now = Instant::now();
            let dt = now.duration_since(host.last_tick).as_secs_f32();
            host.last_tick = now;
            let ctx = host.ctx(hwnd);
            let mut effects = Vec::new();
            host.app.on_event(&ctx, UiEvent::Tick(dt), &mut effects);
            host.apply_effects(hwnd, &effects);
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TIMER_ONCE => {
            // SAFETY: no pointers; a window that is gone gives an error.
            let _ = unsafe { KillTimer(Some(hwnd), TIMER_ONCE) };
            host.tell(hwnd, UiEvent::Later);
            LRESULT(0)
        }
        WM_CLOSE => {
            if let Some(key) = &host.cfg.persist_key {
                save_window(hwnd, key, None);
            }
            // SAFETY: only passes the message on.
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_DESTROY => {
            if host.animating {
                // SAFETY: no pointers; a window that is gone gives an error.
                let _ = unsafe { KillTimer(Some(hwnd), TIMER_ANIM) };
            }
            // SAFETY: the Box made by `run`; the window forgets it before it is freed, and gets no message after
            // this one.
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(ptr));
                field::end_all();
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        // SAFETY: only passes the message on.
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
