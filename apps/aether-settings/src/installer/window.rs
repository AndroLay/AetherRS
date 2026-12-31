//! The window of the installer: time, mouse, keyboard, and the work in the background.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_SIZE_U};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::{ScreenToClient, ValidateRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::plan::{self, Plan};
use super::view::{Hit, Page, State, View, H, KNOBS, RESTORE, SHORTCUT, START, W, WIN_WIDGETS};
use super::Language;
use crate::sky::{self, Moment};
use crate::wide::{pcw, to_wide_z};
use aether_core::anim::exp_smooth;

const CLASS: &str = "AetherRSSetup";
const T_FRAME: usize = 11;
/// Ask for a folder, once nothing uses the state any more.
const PICK_FOLDER: u32 = WM_APP + 7;

/// How the program was started.
pub struct Start {
    pub src: PathBuf,
    pub dst: PathBuf,
    pub dry_run: bool,
    pub page: Page,
    pub again: bool,
    pub plan: Plan,
    pub languages: Vec<Language>,
    pub language: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Work {
    Install,
    Remove,
    Try,
}

/// What the background work has to say: how far it is, and how it ended.
#[derive(Default)]
struct News {
    part: f32,
    end: Option<Result<(), String>>,
}

struct App {
    hwnd: HWND,
    start: Start,
    st: State,
    /// The page the options, or the question before removing, were opened from.
    home: Page,
    /// The page "What's new" was opened from.
    news_from: Page,
    /// The language was chosen here, so it is stored even over an older choice.
    picked: bool,
    factory: ID2D1Factory,
    target: Option<(ID2D1HwndRenderTarget, View)>,
    /// Pixels per unit of the pages.
    scale: f32,
    last: Instant,
    /// Something moves: pictures follow one another as fast as the screen shows them.
    running: bool,
    speed: f32,
    /// Movement is switched off in Windows or AetherRS: everything still works, nothing floats.
    still: bool,
    work: Option<(Work, Arc<Mutex<News>>)>,
    part: f32,
    tracking: bool,
}

thread_local! {
    static APP: RefCell<Option<Box<App>>> = const { RefCell::new(None) };
}

fn no_motion() -> bool {
    let mut on = windows::core::BOOL(1);
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    !on.as_bool() || !aether_core::anim::is_enabled()
}

impl App {
    fn new(hwnd: HWND, start: Start, factory: ID2D1Factory, scale: f32) -> Self {
        let mut st = State {
            page: start.page,
            again: start.again,
            removing: false,
            plan: start.plan,
            folder: start.dst.to_string_lossy().into(),
            folder_note: None,
            sizes: super::sizes(&start.src),
            free: plan::free_space(&start.dst),
            progress: 0.0,
            error: String::new(),
            details: false,
            languages: start.languages.iter().map(|l| (l.code.clone(), l.name.clone())).collect(),
            language: start.language,
            list_open: false,
            hover: None,
            pressed: None,
            focus: None,
            entered: 0.0,
            knobs: [0.0; KNOBS],
            lit: 0.0,
            moment: Moment { time: 3.0, wind: 9.0, height: 0.0, dim: 0.0, glow: 0.0 },
        };
        st.knobs = st.aims();
        let home = if start.again { Page::Update } else { Page::Start };
        Self {
            hwnd, start, st, home, news_from: home, picked: false, factory, target: None, scale, last: Instant::now(), running: true, speed: 1.0,
            still: no_motion(), work: None, part: 0.0, tracking: false,
        }
    }

    fn draw(&mut self) {
        if self.target.is_none() {
            self.target = self.make_target().ok();
        }
        let Some((rt, view)) = &self.target else { return };
        let ended = unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F { r: 0.02, g: 0.02, b: 0.05, a: 1.0 }));
            view.draw(&self.st);
            rt.EndDraw(None, None)
        };
        aether_core::uia::present(self.hwnd, false, 0.0, self.scale, || spoken(&self.st, &view.hits()));
        if cfg!(debug_assertions) {
            // For tests: how many pictures there were.
            unsafe { SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) + 1) };
        }
        // The graphics card was reset or changed: a new target with the next picture.
        if ended.is_err() {
            self.target = None;
        }
    }

    fn make_target(&self) -> windows::core::Result<(ID2D1HwndRenderTarget, View)> {
        let mut r = RECT::default();
        unsafe { GetClientRect(self.hwnd, &mut r)? };
        let size = D2D_SIZE_U { width: r.right.max(1) as u32, height: r.bottom.max(1) as u32 };
        let own = D2D1_HWND_RENDER_TARGET_PROPERTIES { hwnd: self.hwnd, pixelSize: size, presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY };
        let rt = unsafe { self.factory.CreateHwndRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES::default(), &own)? };
        unsafe { rt.SetDpi(96.0 * self.scale, 96.0 * self.scale) };
        let view = View::new(&rt.cast()?, &self.factory)?;
        Ok((rt, view))
    }

    fn go(&mut self, page: Page) {
        self.st.page = page;
        self.st.entered = if self.still { 1.0 } else { 0.0 };
        self.st.hover = None;
        self.st.pressed = None;
        self.st.focus = None;
        self.st.list_open = false;
        self.name();
        self.wake();
    }

    /// The name of the window follows the page, so a screen reader says where one is.
    fn name(&self) {
        let title = if self.st.page == self.home { "AetherRS Setup" } else { self.st.title() };
        crate::lang::title(self.hwnd, title);
    }

    fn wake(&mut self) {
        if !self.running {
            self.last = Instant::now();
            self.running = true;
        }
    }

    /// One step in time.
    fn tick(&mut self) {
        let now = Instant::now();
        let dt = now.saturating_duration_since(self.last).as_secs_f32().clamp(0.001, 0.05);
        self.last = now;
        self.listen();

        let busy = self.st.busy();
        if busy {
            // Copying can be over in a blink. The eye should be able to follow the kite, so the way up takes two seconds.
            let far = self.part - self.st.progress;
            self.st.progress += far.min(dt * 0.5).max(0.0);
        }
        // What the picture is heading for: (height, dim, glow, speed of the wind)
        let p = self.st.progress;
        let to = match self.st.page {
            Page::Installing => (p, 0.0, 0.0, 2.6),
            Page::Removing => (0.35 * (1.0 - p), 0.0, 0.0, 1.8),
            Page::Done => (1.0, 0.0, 1.0, 1.0),
            Page::Trying => (0.6, 0.0, 0.35, 1.0),
            Page::Confirm => (0.2, 0.0, 0.0, 0.8),
            Page::Removed => (0.0, 0.25, 0.0, 0.7),
            Page::Failed => (0.25, 1.0, 0.0, 0.5),
            _ => (0.0, 0.0, 0.0, 1.0),
        };
        let lit = f32::from(matches!(self.st.hover, Some(Hit::Main)));
        let knobs = self.st.aims();
        let near = |from: f32, to: f32, rate: f32| if self.still || (from - to).abs() < 0.002 { to } else { exp_smooth(from, to, rate, dt) };
        let m = &mut self.st.moment;
        let before = (m.height, m.dim, m.glow, self.st.entered, self.st.lit, self.st.knobs);
        m.height = near(m.height, to.0, 3.0);
        m.dim = near(m.dim, to.1, 2.5);
        m.glow = near(m.glow, to.2, 1.8);
        self.speed = near(self.speed, to.3, 2.0);
        if !self.still {
            m.time += dt;
            m.wind += dt * self.speed;
        }
        self.st.entered = near(self.st.entered, 1.0, 9.0);
        self.st.lit = near(self.st.lit, lit, 14.0);
        for (k, to) in self.st.knobs.iter_mut().zip(knobs) {
            *k = near(*k, to, 18.0);
        }
        let settled = before == (m.height, m.dim, m.glow, self.st.entered, self.st.lit, self.st.knobs);
        if self.still && settled && self.work.is_none() && !busy {
            self.running = false;
        }
        if !unsafe { IsIconic(self.hwnd) }.as_bool() {
            self.draw();
        }
    }

    /// Hear from the background work; turn the page when it is done and the progress has caught up.
    fn listen(&mut self) {
        let Some((work, news)) = &self.work else { return };
        let work = *work;
        let Ok(mut n) = news.lock() else { return };
        self.part = self.part.max(n.part);
        let done = matches!(n.end, Some(Ok(())));
        if done {
            self.part = 1.0;
        }
        if n.end.is_none() || (done && work != Work::Try && self.st.progress < 0.999) {
            return;
        }
        let end = n.end.take();
        drop(n);
        self.work = None;
        match end {
            Some(Err(e)) => {
                self.st.error = e;
                self.st.details = false;
                self.go(Page::Failed);
            }
            _ => self.go(match work {
                Work::Install => Page::Done,
                Work::Remove => Page::Removed,
                Work::Try => Page::Trying,
            }),
        }
    }

    fn begin(&mut self, work: Work) {
        if self.work.is_some() {
            return;
        }
        let news = Arc::new(Mutex::new(News::default()));
        self.work = Some((work, news.clone()));
        self.st.removing = work == Work::Remove;
        self.part = 0.0;
        let (src, dst, dry) = (self.start.src.clone(), self.start.dst.clone(), self.start.dry_run);
        let plan = self.st.plan;
        let code = self.start.languages.get(self.st.language).map(|l| l.code.clone());
        let picked = self.picked;
        let owner = self.hwnd.0 as isize;
        let say = news.clone();
        let part = move |p: f32, _: &str| {
            if let Ok(mut n) = say.lock() {
                n.part = p;
            }
        };
        std::thread::spawn(move || {
            let end = match work {
                Work::Install => {
                    let fresh = !dst.join("settings.ini").is_file();
                    let again = dst.join("aethershell.exe").is_file();
                    let task = !dry && super::first_steps(&dst, plan.with_windows && !plan.apps_only(), plan.restore_point, plan.disable_win_widgets, true, owner);
                    let done = super::perform_install_progress(&src, &dst, dry, plan.mods, part);
                    if done.is_err() && task && !again {
                        aether_shell_core::takeover::logon_task::remove();
                    }
                    done.map(|_| {
                        if !dry {
                            if fresh {
                                // The choices come once, not again after an update.
                                crate::reg::set_our_dword(crate::aether_settings::model::setup::PENDING, 1);
                            }
                            plan.apply(&dst);
                            if let Some(code) = code.filter(|_| fresh || picked) {
                                let _ = crate::ini::IniStore::from_path(dst.join("settings.ini")).set("shell", "language", &code);
                            }
                            super::switch_to_new_version(&dst, plan.apps_only());
                            crate::updates::news::tell(&dst, again, &plan.new_names());
                        }
                    })
                }
                Work::Remove => super::perform_uninstall_progress(&dst, dry, part).map(drop),
                Work::Try => super::perform_tryout(&src, dry).map(drop),
            };
            if let Ok(mut n) = news.lock() {
                n.end = Some(end);
            }
        });
        if work == Work::Try {
            self.wake(); // the page stays until AetherRS is there
        } else {
            self.st.progress = 0.0;
            self.go(if work == Work::Remove { Page::Removing } else { Page::Installing });
        }
    }

    /// Returns true when the window should close.
    fn act(&mut self, h: Hit) -> bool {
        if self.work.is_some() && h != Hit::Minimize {
            return false;
        }
        match h {
            Hit::Main => match self.st.page {
                Page::Confirm => {
                    if self.confirm_close_open_apps() {
                        self.begin(Work::Remove);
                    }
                }
                Page::Failed if self.st.removing => {
                    if self.confirm_close_open_apps() {
                        self.begin(Work::Remove);
                    }
                }
                Page::Done => {
                    self.open_hub();
                    return true;
                }
                Page::Removed => return true,
                Page::News => self.go(self.news_from),
                _ => self.begin(Work::Install),
            },
            Hit::Customize => self.go(Page::Options),
            Hit::News => {
                self.news_from = self.st.page;
                self.go(Page::News);
            }
            Hit::Back if self.st.page == Page::News => self.go(self.news_from),
            Hit::Remove => self.go(Page::Confirm),
            Hit::Back if matches!(self.st.page, Page::Advanced(_)) => self.go(Page::Options),
            Hit::Back => self.go(self.home),
            Hit::Advanced => self.go(Page::Advanced(0)),
            Hit::Tab(i) => {
                // Only the right side changes: nothing slides.
                self.st.page = Page::Advanced(i);
            }
            Hit::Program(i) => {
                let on = !self.st.plan.mods.has(i as usize);
                self.st.plan.mods.set(i as usize, on);
            }
            Hit::Programs(on) => (0..plan::PROGRAMS.len()).for_each(|i| self.st.plan.mods.set(i, on)),
            Hit::Setting(i) => self.st.plan.flip(i as usize),
            Hit::Option(i, k) => self.st.plan.pick(i as usize, k),
            Hit::Extra(i) => {
                let p = &mut self.st.plan;
                let which = match i {
                    START => &mut p.with_windows,
                    SHORTCUT => &mut p.shortcut,
                    RESTORE => &mut p.restore_point,
                    WIN_WIDGETS => &mut p.disable_win_widgets,
                    _ => return false,
                };
                *which = !*which;
            }
            Hit::Folder => {
                let _ = unsafe { PostMessageW(Some(self.hwnd), PICK_FOLDER, WPARAM(0), LPARAM(0)) };
            }
            Hit::Defaults => self.defaults(),
            Hit::TryIt => self.begin(Work::Try),
            Hit::Details => self.st.details = !self.st.details,
            Hit::Switch(i) => self.st.flip(i),
            Hit::Language => {
                self.st.list_open = !self.st.list_open;
                self.st.focus = (self.st.list_open && self.st.focus.is_some()).then_some(Hit::Pick(self.st.language as u8)).or(self.st.focus);
            }
            Hit::Pick(i) => {
                self.st.language = i as usize;
                self.picked = true;
                self.st.list_open = false;
                self.st.focus = self.st.focus.map(|_| Hit::Language);
                super::speak(&self.start.languages[i as usize]);
                self.name();
            }
            Hit::Minimize => {
                let _ = unsafe { ShowWindow(self.hwnd, SW_MINIMIZE) };
            }
            Hit::Close => return true,
        }
        self.wake();
        false
    }

    fn confirm_close_open_apps(&self) -> bool {
        if self.start.dry_run {
            return true;
        }
        let open = crate::aether_settings::model::running_user_apps(true);
        if open.is_empty() {
            return true;
        }
        let names: Vec<&str> = open.iter().map(|(_, n)| *n).collect();
        let text = crate::lang::tr(
            "These AetherRS apps are still open: {}.\n\nSave your work first. AetherRS will ask them to close before removing itself.",
        )
        .replace("{}", &names.join(", "));
        let (btn, _) = aether_shell_core::takeover::to_windows::dialog(
            &crate::lang::tr("Close open AetherRS apps?"),
            &text,
            &[(100, crate::lang::tr("Close apps and remove").into_owned())],
            None,
        );
        btn == 100
    }

    /// The values of a new installation. The folder and the start with Windows go back to how they were.
    fn defaults(&mut self) {
        let p = &mut self.st.plan;
        let start = self.start.plan;
        for i in 0..plan::PROGRAMS.len() {
            p.mods.set(i, true);
        }
        for (i, s) in plan::SETTINGS.iter().enumerate() {
            if p.picks[i] != s.def {
                p.pick(i, s.def);
            }
        }
        (p.with_windows, p.shortcut, p.restore_point) = (start.with_windows, true, start.restore_point);
        if !self.start.again {
            self.start.dst = super::default_install_dir();
            self.place(None);
        }
    }

    /// The folder changed, or was refused.
    fn place(&mut self, note: Option<&'static str>) {
        self.st.folder_note = note;
        self.st.folder = self.start.dst.to_string_lossy().into();
        self.st.free = plan::free_space(&self.start.dst);
        self.wake();
    }

    fn open_hub(&self) {
        let hub = self.start.dst.join("aethersettings.exe");
        if !self.start.dry_run && hub.is_file() {
            let page = if crate::reg::our_dword(crate::aether_settings::model::setup::PENDING) != 0 { "--page=setup" } else { "--page=home" };
            aether_core::save::noted("aethersettings.exe", aether_core::start::Command::new(&hub).arg(page).current_dir(&self.start.dst).spawn());
        }
    }

    fn hit(&self, x: i32, y: i32) -> Option<Hit> {
        self.target.as_ref()?.1.hit(x as f32 / self.scale, y as f32 / self.scale)
    }

    fn key(&mut self, k: VIRTUAL_KEY) -> bool {
        let mut stops: Vec<Hit> = Vec::new();
        for (_, h) in self.target.as_ref().map(|t| t.1.hits()).unwrap_or_default() {
            if !stops.contains(&h) && (!self.st.list_open || matches!(h, Hit::Pick(_))) {
                stops.push(h);
            }
        }
        let step = |by: isize, from: Option<Hit>| -> Option<Hit> {
            let n = stops.len() as isize;
            let at = from.and_then(|f| stops.iter().position(|s| *s == f)).map_or(if by > 0 { -1 } else { 0 }, |i| i as isize);
            (n > 0).then(|| stops[(at + by).rem_euclid(n) as usize])
        };
        match k {
            VK_TAB => self.st.focus = step(if unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0 { -1 } else { 1 }, self.st.focus),
            VK_DOWN | VK_RIGHT => self.st.focus = step(1, self.st.focus),
            VK_UP | VK_LEFT => self.st.focus = step(-1, self.st.focus),
            VK_RETURN | VK_SPACE => {
                // Enter alone means the big button, but never "Remove".
                let h = self.st.focus.or((k == VK_RETURN && self.st.page != Page::Confirm && !self.st.busy()).then_some(Hit::Main));
                if let Some(h) = h {
                    return self.act(h);
                }
            }
            VK_ESCAPE if self.st.list_open => self.act_quiet(Hit::Language),
            VK_ESCAPE if matches!(self.st.page, Page::Options | Page::Advanced(_) | Page::Confirm | Page::News) => return self.act(Hit::Back),
            VK_ESCAPE => return self.act(Hit::Close),
            _ => return false,
        }
        self.wake();
        false
    }

    fn act_quiet(&mut self, h: Hit) {
        self.st.list_open = false;
        self.st.focus = self.st.focus.map(|_| h);
    }
}

/// What a screen reader is told: every place that can be used, with its state. Using one is a click on it.
fn spoken(st: &State, hits: &[(windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F, Hit)]) -> Vec<aether_core::uia::Item> {
    use aether_core::uia::{id_of, Item, Role};
    let knob = |i: usize| Role::Switch(st.knobs.get(i).is_some_and(|k| *k > 0.5));
    let one = |(r, h): &(windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F, Hit)| {
        let role = match *h {
            Hit::Switch(i) => knob(i as usize),
            Hit::Program(i) => knob(State::PARTS + i as usize),
            Hit::Setting(i) => knob(State::SETTINGS + i as usize),
            Hit::Extra(i) => knob(State::EXTRAS + i as usize),
            Hit::Option(i, k) => Role::Choice(st.plan.picks.get(i as usize) == Some(&k)),
            Hit::Tab(i) => Role::Tab(matches!(st.page, Page::Advanced(t) if t as u32 == i as u32)),
            Hit::Pick(i) => Role::Choice(st.language == i as usize),
            _ => Role::Button,
        };
        let name = match h {
            Hit::Close => "Close",
            Hit::Minimize => "Minimize",
            Hit::Back => "Back",
            Hit::Language => "Language",
            _ => "",
        };
        Item { focused: st.focus == Some(*h), ..Item::new(id_of(h), role, [r.left, r.top, r.right, r.bottom]).named(name) }
    };
    hits.iter().map(one).collect()
}

fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|c| c.try_borrow_mut().ok()?.as_mut().map(|a| f(a)))
}

fn xy(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xffff) as i16 as i32, (lp.0 >> 16 & 0xffff) as i16 as i32)
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Windows can send a message while an earlier one is still using the state.
    if APP.with(|c| c.try_borrow().is_err()) {
        return crate::app_frame::busy_message(h, msg, wp, lp);
    }
    match msg {
        // The picture fills the whole window; Windows keeps the shadow and the round corners.
        WM_NCCALCSIZE if wp.0 != 0 => return LRESULT(0),
        WM_NCACTIVATE => return DefWindowProcW(h, msg, wp, LPARAM(-1)),
        WM_NCHITTEST => {
            let (x, y) = xy(lp);
            let mut p = POINT { x, y };
            let _ = ScreenToClient(h, &mut p);
            let free = with(|a| a.hit(p.x, p.y).is_none() && !a.st.list_open).unwrap_or(false);
            return LRESULT(if free { HTCAPTION } else { HTCLIENT } as isize);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let _ = ValidateRect(Some(h), None);
            with(App::draw);
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == T_FRAME => {
            if aether_core::anim::beat_taken(h, T_FRAME) {
                with(App::tick);
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (x, y) = xy(lp);
            with(|a| {
                let hit = a.hit(x, y);
                if hit != a.st.hover {
                    a.st.hover = hit;
                    a.wake();
                }
                if !a.tracking {
                    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                    a.tracking = TrackMouseEvent(&mut t).is_ok();
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE | WM_NCMOUSEMOVE => {
            with(|a| {
                a.tracking = false;
                if a.st.hover.take().is_some() {
                    a.wake();
                }
            });
        }
        WM_SETCURSOR if (lp.0 & 0xffff) as u32 == HTCLIENT => {
            let hand = with(|a| a.work.is_none() && a.st.hover.is_some()).unwrap_or(false);
            if let Ok(c) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) {
                SetCursor(Some(c));
                return LRESULT(1);
            }
        }
        WM_LBUTTONDOWN => {
            let (x, y) = xy(lp);
            with(|a| {
                a.st.pressed = a.hit(x, y);
                a.st.focus = None;
                if a.st.pressed.is_none() {
                    a.st.list_open = false;
                }
                a.wake();
            });
            SetCapture(h);
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            let (x, y) = xy(lp);
            let close = with(|a| {
                let hit = a.hit(x, y);
                let same = a.st.pressed.take() == hit;
                match hit {
                    // Beside the list: it only closes.
                    Some(k) if same && a.st.list_open && !matches!(k, Hit::Pick(_) | Hit::Language) => {
                        a.st.list_open = false;
                        a.wake();
                        false
                    }
                    Some(k) if same => a.act(k),
                    _ => {
                        a.wake();
                        false
                    }
                }
            });
            if close == Some(true) {
                let _ = DestroyWindow(h);
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            if with(|a| a.key(VIRTUAL_KEY(wp.0 as u16))) == Some(true) {
                let _ = DestroyWindow(h);
            }
            return LRESULT(0);
        }
        PICK_FOLDER => {
            let Some(from) = with(|a| a.start.dst.clone()) else { return LRESULT(0) };
            // The picker has its own messages: nothing may hold the state meanwhile.
            if let Some(chosen) = pick_folder(h, &from) {
                let found = plan::folder(&chosen);
                with(|a| {
                    let note = found.map(|d| a.start.dst = d).err();
                    a.place(note);
                });
            }
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let r = *(lp.0 as *const RECT);
            let (scale, w, hi) = measure((wp.0 & 0xffff) as f32 / 96.0);
            with(|a| {
                a.scale = scale;
                a.target = None;
            });
            let _ = SetWindowPos(h, None, r.left, r.top, w, hi, SWP_NOZORDER | SWP_NOACTIVATE);
            return LRESULT(0);
        }
        // While the window is moved, Windows takes the messages: a timer keeps the kite flying.
        WM_ENTERSIZEMOVE => {
            aether_core::anim::beat(h, T_FRAME);
        }
        WM_EXITSIZEMOVE => {
            aether_core::anim::beat_end(h, T_FRAME);
        }
        WM_SIZE => {
            with(|a| {
                a.target = None;
                a.wake();
            });
        }
        WM_SETTINGCHANGE => {
            with(|a| {
                a.still = no_motion();
                a.wake();
            });
        }
        // Not in the middle of the work.
        WM_CLOSE if with(|a| a.work.is_some()).unwrap_or(false) => return LRESULT(0),
        WM_QUERYENDSESSION => return LRESULT(isize::from(!with(|a| a.work.is_some()).unwrap_or(false))),
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

fn pick_folder(owner: HWND, from: &Path) -> Option<PathBuf> {
    use windows::core::HSTRING;
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    // SAFETY: COM on this thread only; the name is freed after it was copied.
    unsafe {
        let own = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let ask = || -> windows::core::Result<PathBuf> {
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            d.SetOptions(d.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
            if let Some(there) = from.ancestors().find(|p| p.is_dir()) {
                if let Ok(i) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(there.as_os_str()), None) {
                    let _ = d.SetFolder(&i);
                }
            }
            d.Show(Some(owner))?;
            let name = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = PathBuf::from(name.to_string().unwrap_or_default());
            CoTaskMemFree(Some(name.0 as _));
            Ok(path)
        };
        let r = ask().ok().filter(|p| p.is_absolute());
        if own {
            CoUninitialize();
        }
        r
    }
}

/// Pixels per unit, and the size of the window. Scales cleanly across modern high-DPI and smaller screens (O2).
fn measure(dpi: f32) -> (f32, i32, i32) {
    let mut work = RECT::default();
    let _ = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    let room = ((work.right - work.left) as f32 / W).min((work.bottom - work.top) as f32 / H) * 0.94;
    let scale = if room > 0.3 { dpi.min(room).clamp(0.55, 2.25) } else { dpi.clamp(0.75, 2.25) };
    (scale, (W * scale).round() as i32, (H * scale).round() as i32)
}

/// Messages, and pictures between them while something moves, each when the desktop has shown the one before.
fn messages() {
    let mut msg = MSG::default();
    loop {
        // SAFETY: messages of this thread; the rest only waits.
        unsafe {
            if with(|a| a.running) != Some(true) {
                if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    return;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
                continue;
            }
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let begun = Instant::now();
            let small = with(|a| {
                a.tick();
                IsIconic(a.hwnd).as_bool()
            });
            let waited = small == Some(false) && DwmFlush().is_ok();
            let least = if small == Some(true) { 100 } else if waited { 2 } else { 8 };
            let left = least - (begun.elapsed().as_millis() as i64).min(least);
            if left > 0 {
                MsgWaitForMultipleObjectsEx(None, left as u32, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
        }
    }
}

pub fn show(start: Start) -> i32 {
    let Ok(factory) = sky::factory() else { return 1 };
    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let class = to_wide_z(CLASS);
    let (big, small) = crate::app_frame::load_app_icons();
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(wnd_proc),
        hInstance: inst.into(),
        hIcon: big,
        hIconSm: small,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&class),
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };
    let (_, w, h) = measure(unsafe { GetDpiForSystem() }.max(96) as f32 / 96.0);
    let mut work = RECT::default();
    let _ = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    let (x, y) = (work.left + ((work.right - work.left) - w).max(0) / 2, work.top + ((work.bottom - work.top) - h).max(0) / 2);
    let name = to_wide_z("AetherRS Setup");
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let Ok(hwnd) = (unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), pcw(&class), pcw(&name), style, x, y, w, h, None, None, Some(inst.into()), None) }) else {
        return 1;
    };
    let (scale, w, h) = measure(unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0);
    let set = |what: DWMWINDOWATTRIBUTE, v: u32| unsafe {
        let _ = DwmSetWindowAttribute(hwnd, what, &v as *const u32 as _, 4);
    };
    set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0 as u32);
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
    set(DWMWA_BORDER_COLOR, 0x0045_2F2F);
    let app = Box::new(App::new(hwnd, start, factory, scale));
    app.name();
    APP.with(|c| *c.borrow_mut() = Some(app));
    unsafe {
        let _ = SetWindowPos(hwnd, None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE);
        // The first picture is there before the window is.
        with(App::draw);
        if cfg!(debug_assertions) && std::env::args().any(|a| a == "--aside") {
            // A test looks at it: beside the screen, and it never takes the keyboard.
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW).0 as isize);
            let _ = SetWindowPos(hwnd, None, -6000, 100, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    }
    with(App::wake);
    aether_core::anim::boost_begin();
    messages();
    aether_core::anim::boost_end();
    APP.with(|c| *c.borrow_mut() = None);
    0
}
