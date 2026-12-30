//! Notifications as cards at the edge of the screen, and volume, brightness, and short messages outside the notch: for
//! those who like it the way of Windows, and for everybody without a notch. How both look belongs to a theme. The two
//! windows only exist while something is shown.

use super::base_prelude::*;
use super::notch::{nt_app_icon, nt_fs_policy, NtNotif, NT_BRI_GUID, NT_WND};
use std::collections::VecDeque;
use std::sync::atomic::Ordering::Relaxed;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

/// `[shell] notifstyle`: 1 = cards. `notifpos`: 0 bottom right, 1 top right, 2 bottom left, 3 top left.
static CARDS: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static PLACE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static STAY_MS: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(5_000));
/// `[shell] hudstyle`: 0 in the notch, 1 bar, 2 upright, 3 large. `poplook`: 0 glass, 1 solid, 2 accent color.
static HUD: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static LOOK: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

#[derive(Clone, PartialEq)]
enum What {
    Volume,
    Brightness(i32),
    Message(String, u16, bool),
}

struct Card {
    n: NtNotif,
    until: u64,
}

struct Shown {
    h: HWND,
    /// 0 = gone, 1 = there; where it goes, and when that began.
    from: f32,
    to: f32,
    since: u64,
}

const NONE: Shown = Shown { h: HWND(std::ptr::null_mut()), from: 0.0, to: 0.0, since: 0 };
static HUD_WND: SyncCell<RefCell<Shown>> = SyncCell::new(RefCell::new(NONE));
static CARD_WND: SyncCell<RefCell<Shown>> = SyncCell::new(RefCell::new(NONE));
static NOW: SyncCell<RefCell<Option<What>>> = SyncCell::new(RefCell::new(None));
static LIST: SyncCell<RefCell<Vec<Card>>> = SyncCell::new(RefCell::new(Vec::new()));
static WAITING: SyncCell<RefCell<VecDeque<NtNotif>>> = SyncCell::new(RefCell::new(VecDeque::new()));
/// Card under the mouse and whether it is over its cross; -1 = none.
static HOT: SyncCell<Cell<(i32, bool)>> = SyncCell::new(Cell::new((-1, false)));

const MOST: usize = 3;
/// Room around a card for its shadow, and between two cards.
const EDGE: f32 = 14.0;
const GAP: f32 = 10.0;
const WIDE: f32 = 360.0;
const T_MOVE: usize = 1;
const T_END: usize = 2;
const MOVE_MS: f32 = 170.0;

fn now() -> u64 {
    // SAFETY: no parameters.
    unsafe { GetTickCount64() }
}

fn no_notch() -> bool {
    !NOTCH_ON.get() || NT_WND.get().0.is_null()
}

/// Notifications come as cards whenever user chooses card style OR when Notch is disabled/hidden.
pub fn cards() -> bool {
    CARDS.get() || no_notch()
}

/// Volume and brightness HUD popup: active whenever user picks non-notch HUD style OR Notch is off.
pub fn hud() -> bool {
    HUD.get() != 0 || no_notch()
}

/// At the start of the shell and after a change of the settings.
pub fn reload() {
    CARDS.set(ini_int("shell", "notifstyle", 0) == 1);
    PLACE.set(ini_int("shell", "notifpos", 0).clamp(0, 3));
    STAY_MS.set(ini_int("shell", "notifsecs", 5).clamp(2, 60) as u64 * 1000);
    HUD.set(ini_int("shell", "hudstyle", 0).clamp(0, 3));
    LOOK.set(ini_int("shell", "poplook", 0).clamp(0, 2));
    watch_brightness();
    if !cards() {
        LIST.borrow_mut().clear();
        WAITING.borrow_mut().clear();
        leave(&CARD_WND);
    }
}

/// Without a notch nobody has asked Windows to tell about the brightness.
fn watch_brightness() {
    use windows::Win32::System::Power::{RegisterPowerSettingNotification, UnregisterPowerSettingNotification, HPOWERNOTIFY};
    static ASKED: SyncCell<Cell<isize>> = SyncCell::new(Cell::new(0));
    let want = no_notch() && SHELL_MODE.get();
    // SAFETY: our own message window; every registration is given back once.
    unsafe {
        if want && ASKED.get() == 0 {
            let r = RegisterPowerSettingNotification(HANDLE(MSG.get().0), &NT_BRI_GUID, DEVICE_NOTIFY_WINDOW_HANDLE);
            ASKED.set(r.map_or(0, |r| r.0));
        } else if !want && ASKED.get() != 0 {
            let _ = UnregisterPowerSettingNotification(HPOWERNOTIFY(ASKED.replace(0)));
        }
    }
}

// ---------------------------------------------------------------- what is shown

/// What may be shown over a program that fills the screen is one setting for the notch and for this.
fn hidden_now() -> bool {
    FULLSCREEN.get() && nt_fs_policy() == 0 || QUITTING.get()
}

static DND_DIGEST_COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// A notification of a program. It is in the list behind the clock already.
pub fn card(n: NtNotif) {
    if hidden_now() {
        return;
    }
    if super::hooks::dnd_is_on() {
        DND_DIGEST_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        return;
    }
    if LIST.borrow().len() >= MOST {
        let mut w = WAITING.borrow_mut();
        if w.len() < 6 {
            w.push_back(n);
        }
        return;
    }
    LIST.borrow_mut().push(Card { n, until: now() + STAY_MS.get() });
    place_cards();
}

/// Show a single concise digest summary when Do Not Disturb is turned off (`71-15` / `F1`).
pub fn flush_dnd_digest() {
    let count = DND_DIGEST_COUNT.swap(0, std::sync::atomic::Ordering::Relaxed);
    if count > 0 {
        let label = if count == 1 {
            "Do Not Disturb off \u{00B7} 1 notification arrived while muted".to_string()
        } else {
            format!("Do Not Disturb off \u{00B7} {count} notifications arrived while muted")
        };
        message(&label, 0xEA8F, false, 3600);
    }
}

pub fn volume() {
    show(What::Volume, 1500);
}

pub fn brightness(v: i32) {
    show(What::Brightness(v), 1500);
}

/// A short message of AetherRS itself, when there is no notch for it.
pub fn message(text: &str, g: u16, red: bool, ms: u32) {
    show(What::Message(text.chars().take(95).collect(), g, red), ms);
}

fn show(w: What, ms: u32) {
    if hidden_now() {
        return;
    }
    *NOW.borrow_mut() = Some(w);
    let r = hud_rect();
    come(&HUD_WND, r, true);
    let h = HUD_WND.borrow().h;
    if !h.0.is_null() {
        // SAFETY: a timer of our own window.
        unsafe { SetTimer(Some(h), T_END, ms, None) };
    }
}

// ---------------------------------------------------------------- windows

fn window(through: bool) -> HWND {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let mut wc = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(popup_proc), hInstance: HI.get(), lpszClassName: w!("AetherRSShellPopup"), ..Default::default() };
        // SAFETY: a cursor of Windows, a complete class.
        unsafe {
            wc.hCursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
            RegisterClassExW(&wc);
        }
    });
    let pass = if through { WS_EX_TRANSPARENT } else { WINDOW_EX_STYLE(0) };
    let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | pass;
    // SAFETY: our own class; the mark says that it is drawn through WM_W12_RENDER.
    unsafe {
        let Ok(h) = CreateWindowExW(ex, w!("AetherRSShellPopup"), w!(""), WS_POPUP, 0, 0, 10, 10, None, None, Some(HI.get()), None) else { return HWND::default() };
        let _ = SetPropW(h, w!("w12l"), Some(HANDLE(1usize as *mut std::ffi::c_void)));
        h
    }
}

/// Show the window at `r`, or move it there.
fn come(which: &SyncCell<RefCell<Shown>>, r: RECT, through: bool) {
    let old = which.borrow().h;
    // Made without the list being held: a new window sends messages.
    let h = if old.0.is_null() { window(through) } else { old };
    if h.0.is_null() {
        return;
    }
    {
        let mut w = which.borrow_mut();
        w.h = h;
        if w.to < 1.0 {
            (w.from, w.to, w.since) = (part(&w), 1.0, now());
        }
    }
    // SAFETY: our own window.
    unsafe {
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        SetTimer(Some(h), T_MOVE, 15, None);
    }
    draw(h);
}

fn leave(which: &SyncCell<RefCell<Shown>>) {
    let mut w = which.borrow_mut();
    if w.h.0.is_null() || w.to == 0.0 {
        return;
    }
    (w.from, w.to, w.since) = (part(&w), 0.0, now());
    // SAFETY: a timer of our own window.
    unsafe { SetTimer(Some(w.h), T_MOVE, 15, None) };
}

/// How far it is there, 0 to 1.
fn part(w: &Shown) -> f32 {
    let ms = aether_core::anim::scale_ms(MOVE_MS);
    if ms <= 0.0 || w.since == 0 {
        return w.to;
    }
    let t = (now().saturating_sub(w.since) as f32 / ms).min(1.0);
    w.from + (w.to - w.from) * (1.0 - (1.0 - t).powi(3))
}

fn which(h: HWND) -> &'static SyncCell<RefCell<Shown>> {
    if HUD_WND.borrow().h == h { &HUD_WND } else { &CARD_WND }
}

fn step(h: HWND) {
    let w = which(h);
    let (p, to) = {
        let w = w.borrow();
        (part(&w), w.to)
    };
    draw(h);
    if (p - to).abs() > 0.001 {
        return;
    }
    // SAFETY: our own window and timer.
    unsafe {
        let _ = KillTimer(Some(h), T_MOVE);
        if to == 0.0 {
            // Gone: it costs nothing until the next time.
            *w.borrow_mut() = NONE;
            let _ = DestroyWindow(h);
        }
    }
}

// ---------------------------------------------------------------- places

/// The screen without the taskbars.
fn room() -> RECT {
    let m = super::monitors::target_monitor().monitor;
    let ((top, bottom), (left, right)) = (super::hooks::reserved(), super::hooks::reserved_sides());
    RECT { left: m.left + left, top: m.top + top, right: m.right - right, bottom: m.bottom - bottom }
}

fn hud_rect() -> RECT {
    let (r, e) = (room(), s(EDGE));
    let cx = (r.left + r.right) / 2;
    let boxed = |x: i32, y: i32, w: i32, h: i32| RECT { left: x - e, top: y - e, right: x + w + e, bottom: y + h + e };
    if let Some(What::Message(t, ..)) = &*NOW.borrow() {
        let w = ((measure_text(t, TF_S.borrow().as_ref()) + sf(70.0)) as i32).clamp(s(140.0), s(560.0));
        return boxed(cx - w / 2, r.bottom - s(24.0) - s(46.0), w, s(46.0));
    }
    match HUD.get() {
        2 => boxed(r.right - s(24.0) - s(54.0), (r.top + r.bottom) / 2 - s(104.0), s(54.0), s(208.0)),
        3 => boxed(cx - s(84.0), r.top + (r.bottom - r.top) * 72 / 100 - s(84.0), s(168.0), s(168.0)),
        _ => boxed(cx - s(120.0), r.bottom - s(24.0) - s(48.0), s(240.0), s(48.0)),
    }
}

fn body_high(n: &NtNotif) -> f32 {
    if n.body.is_empty() {
        return 0.0;
    }
    let line = measure_text_wrap_h("Ag", TF_XS.borrow().as_ref(), sf(200.0));
    measure_text_wrap_h(&n.body, TF_XS.borrow().as_ref(), sf(WIDE - 62.0 - 40.0)).min(line * 3.0 + 1.0)
}

fn card_high(n: &NtNotif) -> f32 {
    (sf(58.0) + body_high(n)).max(sf(66.0))
}

/// Top and height of every card inside the window; the newest is next to the edge of the screen.
fn rows() -> (Vec<(f32, f32)>, f32) {
    let list = LIST.borrow();
    let below = matches!(PLACE.get(), 0 | 2);
    let mut at = vec![(0.0, 0.0); list.len()];
    let mut y = sf(EDGE);
    let order: Vec<usize> = if below { (0..list.len()).collect() } else { (0..list.len()).rev().collect() };
    for i in order {
        let h = card_high(&list[i].n);
        at[i] = (y, h);
        y += h + sf(GAP);
    }
    (at, y - sf(GAP) + sf(EDGE))
}

fn place_cards() {
    // The next ones take the free places.
    while LIST.borrow().len() < MOST {
        let Some(n) = WAITING.borrow_mut().pop_front() else { break };
        LIST.borrow_mut().push(Card { n, until: now() + STAY_MS.get() });
    }
    if LIST.borrow().is_empty() {
        return leave(&CARD_WND);
    }
    let (r, e, high) = (room(), s(EDGE), rows().1.ceil() as i32);
    let (w, m) = (s(WIDE) + 2 * e, s(14.0) - e);
    let x = if PLACE.get() >= 2 { r.left + m } else { r.right - w - m };
    let y = if PLACE.get() % 2 == 1 { r.top + m } else { r.bottom - high - m };
    come(&CARD_WND, RECT { left: x, top: y, right: x + w, bottom: y + high }, false);
    wait();
}

/// One timer for the card that goes next. While the mouse is on them they all stay.
fn wait() {
    let h = CARD_WND.borrow().h;
    let next = LIST.borrow().iter().map(|c| c.until).min();
    let Some(next) = next.filter(|_| !h.0.is_null()) else { return };
    // SAFETY: a timer of our own window.
    unsafe {
        if HOT.get().0 >= 0 {
            let _ = KillTimer(Some(h), T_END);
        } else {
            SetTimer(Some(h), T_END, next.saturating_sub(now()).clamp(20, 60_000) as u32, None);
        }
    }
}

fn drop_old() {
    let t = now();
    LIST.borrow_mut().retain(|c| c.until > t);
    HOT.set((-1, false));
    place_cards();
}

// ---------------------------------------------------------------- drawing

/// Text, quieter text, sign, and what a bar is filled with, on the chosen background.
fn inks() -> (D2D1_COLOR_F, D2D1_COLOR_F, D2D1_COLOR_F, D2D1_COLOR_F) {
    let p = *PALETTE.borrow();
    if LOOK.get() != 2 {
        return (p.text, p.sub, p.accent_ink, p.accent);
    }
    let c = super::hooks::on_accent(p.accent);
    (c, D2D1_COLOR_F { a: 0.78, ..c }, c, c)
}

fn back(l: f32, t: f32, r: f32, b: f32, rad: f32) {
    let p = *PALETTE.borrow();
    for i in 0..5 {
        let e = sf((i * 2) as f32);
        fill_rr(l - e, t - e + sf(2.0), r + e, b + e + sf(2.0), rad + e, p.shadow, 0.07);
    }
    match LOOK.get() {
        1 => fill_rr(l, t, r, b, rad, D2D1_COLOR_F { a: 1.0, ..p.panel }, 1.0),
        2 => fill_rr(l, t, r, b, rad, D2D1_COLOR_F { a: 1.0, ..p.accent }, 1.0),
        _ => surface(l, t, r, b, rad, p.panel),
    }
}

fn draw(h: HWND) {
    let hud = HUD_WND.borrow().h == h;
    let p = part(&which(h).borrow());
    let mut wr = RECT::default();
    // SAFETY: our own window.
    let _ = unsafe { GetWindowRect(h, &mut wr) };
    let (w, ht) = (wr.right - wr.left, wr.bottom - wr.top);
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    if w <= 0 || ht <= 0 {
        return;
    }
    ensure_mem(w, ht);
    let br = RECT { left: 0, top: 0, right: w, bottom: ht };
    // SAFETY: the shared target of the shell; begin and end are paired.
    unsafe {
        if rt.BindDC(MEMDC.get(), &br).is_err() {
            return;
        }
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
    }
    mica_begin(h, &wr);
    if hud {
        draw_hud(w as f32, ht as f32);
    } else {
        draw_cards(w as f32);
    }
    // SAFETY: as above.
    if let Err(e) = unsafe { rt.EndDraw(None, None) } {
        if e.code() == windows::Win32::Foundation::D2DERR_RECREATE_TARGET {
            create_target();
            let _ = w12_invalidate(h, None, false);
        }
        return;
    }
    // It comes in from the edge it stands at.
    let far = ((1.0 - p) * sf(18.0)) as i32;
    let (dx, dy) = match (hud, HUD.get(), PLACE.get()) {
        (true, 2, _) | (false, _, 0 | 1) => (far, 0),
        (false, ..) => (-far, 0),
        _ => (0, far),
    };
    let to = RECT { left: wr.left + dx, top: wr.top + dy, right: wr.right + dx, bottom: wr.bottom + dy };
    layer_present(h, &to, (p.clamp(0.0, 1.0) * 255.0) as u8);
}

fn draw_hud(w: f32, h: f32) {
    let e = sf(EDGE);
    let (l, t, r, b) = (e, e, w - e, h - e);
    let (ink, sub, sign, fill) = inks();
    let Some(what) = NOW.borrow().clone() else { return };
    let track = D2D1_COLOR_F { a: 0.20, ..ink };
    if let What::Message(m, g, red) = &what {
        back(l, t, r, b, (b - t) * 0.5);
        let c = if *red { rgba(232, 72, 85, 1.0) } else { sign };
        glyph(if *g != 0 { *g } else { 0xE946 }, TF_GLYPH.borrow().as_ref(), l + sf(26.0), (t + b) * 0.5, sf(10.0), c, 1.0);
        return text(m, TF_S.borrow().as_ref(), l + sf(46.0), t, r - sf(16.0), b, ink, 1.0);
    }
    let (g, v, off) = match what {
        What::Brightness(v) => (0xE706u16, v, false),
        _ => (vol_glyph(), VOL.get(), MUTE.get()),
    };
    let v = v.clamp(0, 100);
    let level = if off { 0.0 } else { v as f32 / 100.0 };
    let fill = if off { sub } else { fill };
    let number = if off { "\u{2013}".to_string() } else { v.to_string() };
    match HUD.get() {
        2 => {
            back(l, t, r, b, (r - l) * 0.5);
            let (cx, top, end) = ((l + r) * 0.5, t + sf(42.0), b - sf(46.0));
            text_mid(&number, cx, t + sf(12.0), t + sf(34.0), if off { sub } else { ink });
            fill_rr(cx - sf(4.0), top, cx + sf(4.0), end, sf(4.0), track, 1.0);
            if level > 0.0 {
                fill_rr(cx - sf(4.0), (end - (end - top) * level).min(end - sf(8.0)), cx + sf(4.0), end, sf(4.0), fill, 1.0);
            }
            glyph(g, TF_GLYPH.borrow().as_ref(), cx, b - sf(25.0), sf(10.0), ink, 1.0);
        }
        3 => {
            back(l, t, r, b, sf(24.0));
            let cx = (l + r) * 0.5;
            glyph(g, TF_GLYPH_MD.borrow().as_ref(), cx, t + sf(62.0), sf(16.0), ink, 1.0);
            text_mid(&number, cx, t + sf(92.0), t + sf(116.0), if off { sub } else { ink });
            // Sixteen steps, as many as the keys make.
            let (n, gap) = (16, sf(2.0));
            let one = (r - l - sf(36.0) - gap * (n - 1) as f32) / n as f32;
            for i in 0..n {
                let x = l + sf(18.0) + i as f32 * (one + gap);
                let on = level * n as f32 > i as f32 + 0.001;
                fill_rr(x, b - sf(32.0), x + one, b - sf(24.0), sf(1.5), if on { fill } else { track }, 1.0);
            }
        }
        _ => {
            back(l, t, r, b, (b - t) * 0.5);
            let cy = (t + b) * 0.5;
            glyph(g, TF_GLYPH.borrow().as_ref(), l + sf(26.0), cy, sf(10.0), ink, 1.0);
            let (x0, x1) = (l + sf(48.0), r - sf(52.0));
            fill_rr(x0, cy - sf(2.5), x1, cy + sf(2.5), sf(2.5), track, 1.0);
            if level > 0.0 {
                fill_rr(x0, cy - sf(2.5), x0 + ((x1 - x0) * level).max(sf(5.0)), cy + sf(2.5), sf(2.5), fill, 1.0);
            }
            text_mid(&number, r - sf(27.0), t, b, if off { sub } else { ink });
        }
    }
}

fn text_mid(t: &str, cx: f32, top: f32, bottom: f32, c: D2D1_COLOR_F) {
    let w = measure_text(t, TF_BS.borrow().as_ref());
    text(t, TF_BS.borrow().as_ref(), cx - w * 0.5, top, cx + w * 0.5 + sf(2.0), bottom, c, 1.0);
}

fn cross(top: f32, w: f32) -> (f32, f32, f32) {
    let size = sf(24.0);
    (w - sf(EDGE) - sf(8.0) - size, top + sf(8.0), size)
}

fn draw_cards(w: f32) {
    let (ink, sub, sign, _) = inks();
    let e = sf(EDGE);
    let (at, _) = rows();
    let hot = HOT.get();
    let list = LIST.borrow();
    for (i, (c, (t, h))) in list.iter().zip(at).enumerate() {
        let (l, r) = (e, w - e);
        back(l, t, r, t + h, sf(14.0));
        let here = hot.0 == i as i32;
        if here && !hot.1 {
            fill_rr(l, t, r, t + h, sf(14.0), PALETTE.borrow().hover, 0.6);
        }
        if !nt_app_icon(&c.n.aumid, l + sf(14.0), t + sf(16.0), sf(32.0)) {
            fill_rr(l + sf(14.0), t + sf(16.0), l + sf(46.0), t + sf(48.0), sf(10.0), D2D1_COLOR_F { a: 0.16, ..sign }, 1.0);
            glyph(0xEA8F, TF_GLYPH.borrow().as_ref(), l + sf(30.0), t + sf(32.0), sf(10.0), sign, 1.0);
        }
        let (x, end) = (l + sf(60.0), r - sf(40.0));
        let from = super::notifications::clean_source_label(&c.n.app, &c.n.aumid, &c.n.source);
        let app = if c.n.app.is_empty() { from } else { c.n.app.clone() };
        // What programs write is not translated.
        text(crate::lang::keep(&app), TF_XS.borrow().as_ref(), x, t + sf(9.0), end, t + sf(26.0), sub, 1.0);
        let title = if c.n.title.is_empty() { &app } else { &c.n.title };
        text(crate::lang::keep(title), TF_BS.borrow().as_ref(), x, t + sf(26.0), end, t + sf(46.0), ink, 1.0);
        if !c.n.body.is_empty() {
            let high = body_high(&c.n);
            text_wrap(crate::lang::keep(&c.n.body), TF_XS.borrow().as_ref(), x, t + sf(47.0), end, t + sf(47.0) + high, sub, 1.0);
        }
        if here {
            let (cx, cy, size) = cross(t, w);
            if hot.1 {
                fill_rr(cx, cy, cx + size, cy + size, sf(7.0), D2D1_COLOR_F { a: 0.14, ..ink }, 1.0);
            }
            glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), cx + size * 0.5, cy + size * 0.5, sf(7.0), ink, 1.0);
        }
    }
}

// ---------------------------------------------------------------- mouse

fn under(lp: LPARAM, w: f32) -> (i32, bool) {
    let (x, y) = ((lp.0 & 0xFFFF) as u16 as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as f32);
    for (i, (t, h)) in rows().0.into_iter().enumerate() {
        if x >= sf(EDGE) && x < w - sf(EDGE) && y >= t && y < t + h {
            let (cx, cy, size) = cross(t, w);
            return (i as i32, x >= cx && x < cx + size && y >= cy && y < cy + size);
        }
    }
    (-1, false)
}

unsafe extern "system" fn popup_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(h, &mut ps);
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        m if m == WM_W12_RENDER => {
            let _ = RemovePropW(h, w!("w12p"));
            draw(h);
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == T_MOVE => {
            step(h);
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == T_END => {
            let _ = KillTimer(Some(h), T_END);
            if HUD_WND.borrow().h == h {
                leave(&HUD_WND);
            } else {
                drop_old();
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE | WM_MOUSELEAVE | WM_LBUTTONUP => {
            let mut rc = RECT::default();
            let _ = GetClientRect(h, &mut rc);
            let hit = if m == WM_MOUSELEAVE { (-1, false) } else { under(lp, rc.right as f32) };
            if m == WM_LBUTTONUP && hit.0 >= 0 {
                let gone = (hit.0 as usize) < LIST.borrow().len();
                let c = if gone { Some(LIST.borrow_mut().remove(hit.0 as usize)) } else { None };
                HOT.set((-1, false));
                place_cards();
                if let Some(c) = c.filter(|_| !hit.1) {
                    let _ = super::notifications::open_notification_source(&c.n.app, &c.n.aumid, &c.n.source);
                }
                return LRESULT(0);
            }
            if hit != HOT.replace(hit) {
                if hit.0 < 0 {
                    // Read once more after the mouse has left.
                    let least = now() + 2_000;
                    LIST.borrow_mut().iter_mut().for_each(|c| c.until = c.until.max(least));
                }
                wait();
                draw(h);
            }
            if m == WM_MOUSEMOVE {
                let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

/// At the end of the shell.
pub fn end() {
    for w in [&HUD_WND, &CARD_WND] {
        let h = std::mem::replace(&mut *w.borrow_mut(), NONE).h;
        if !h.0.is_null() {
            // SAFETY: our own window.
            let _ = unsafe { DestroyWindow(h) };
        }
    }
}
