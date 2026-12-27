//! AetherRS System Tools (`aetheradmin.exe`).
//! Unified Win11 Mica replacement for Windows MMC admin tools:
//! the Control Panel, Services, Event Viewer, and Registry Editor. Device Manager and Disk Management are Windows' own.

pub mod control;
pub mod data;
pub mod events;
pub mod page_devices;
pub mod page_env;
pub mod page_events;
pub mod page_registry;
pub mod page_system;
pub mod regedit;
pub mod page_services;
pub mod regdiff;
pub mod registry;
pub mod services;
pub mod ui;

use std::cell::RefCell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, HDC, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{*};
use windows::Win32::UI::Shell::ExtractIconExW;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::aether_settings::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, restore_window, save_window, settings_msg, want_dark};
use crate::wide::{pcw, to_wide_z};
use ui::{Ask, News, Tool, Ui};

const CLASS: &str = "AetherRSAdmin";
const NAV_W: f32 = 190.0;

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let (r, g, b) = crate::app_frame::adaptive_accent(want_dark());
    rgba(r, g, b, 1.0)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    Control,
    Services,
    Events,
    Registry,
    Environment,
    Devices,
    System,
}

impl Page {
    fn all() -> [Page; 7] {
        [Page::Control, Page::Services, Page::Events, Page::Registry, Page::Environment, Page::Devices, Page::System]
    }
    fn label(self) -> &'static str {
        match self {
            Page::Control => "Control Panel",
            Page::Services => "Services",
            Page::Events => "Event Viewer",
            Page::Registry => "Registry Editor",
            Page::Environment => "Environment",
            Page::Devices => "Devices & drivers",
            Page::System => "System & tools",
        }
    }
    /// Its place in `AppState::pages`.
    fn part(self) -> Option<usize> {
        match self {
            Page::Control => None,
            Page::Services => Some(0),
            Page::Events => Some(1),
            Page::Registry => Some(2),
            Page::Environment => Some(3),
            Page::Devices => Some(4),
            Page::System => Some(5),
        }
    }
    fn icon(self) -> &'static str {
        match self {
            Page::Control => "\u{E8A9}",
            Page::Services => "\u{E912}",
            Page::Events => "\u{E7BA}",
            Page::Registry => "\u{E74C}",
            Page::Environment => "\u{E943}",
            Page::Devices => "\u{E772}",
            Page::System => "\u{E950}",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    Nav(Page),
    Refresh,
    /// Something on one of the other pages, by its number.
    Part(u32),
    /// An entry of the Control Panel.
    Tool(usize),
    /// Filter Control Panel by category (None = All).
    ControlGroup(Option<u8>),
    /// Windows' own version of this page.
    Original,
    /// Open full System Tools from standalone Control Panel.
    OpenTools,
}

struct AppState {
    hwnd: HWND,
    dark: bool,
    accent: Color,
    scale: f32,
    w: f32,
    h: f32,
    standalone_control: bool,
    page: Page,
    /// Services, Event Viewer, Registry Editor, Environment, Devices & drivers, System & tools.
    pages: [Box<dyn Tool>; 6],
    opened: [bool; 6],
    /// How far the list and the part at the right are scrolled, and how much there is to scroll.
    ways: [f32; 2],
    tall: [f32; 2],
    /// Which list is shown: another one begins at its top.
    list: String,
    /// What was typed to look for a tool, and the entry chosen with the keyboard.
    typed: String,
    control_group: Option<u8>,
    chosen: Option<usize>,
    status: String,
    scroll: f32,
    hover: Option<usize>,
    hits: Vec<(Rect, Hit)>,
    tracking: bool,
    msg_settings: u32,
}

thread_local! {
    static STATE: RefCell<Option<Box<AppState>>> = const { RefCell::new(None) };
}

impl AppState {
    fn load_page(&mut self, p: Page) {
        self.page = p;
        self.scroll = 0.0;
        self.status.clear();
        self.typed.clear();
        self.chosen = None;
        self.ways = [0.0; 2];
        if let Some(i) = p.part() {
            self.pages[i].typed("");
            if !std::mem::replace(&mut self.opened[i], true) {
                self.pages[i].open(News(self.hwnd.0 as isize));
            }
        }
    }

    /// Read everything on the page again.
    fn refresh(&mut self) {
        match self.page.part() {
            Some(i) => self.pages[i].open(News(self.hwnd.0 as isize)),
            None => self.load_page(self.page),
        }
    }

    /// The entries that fit what was typed, and where they are in the list.
    fn tools(&self) -> (Vec<control::Placed>, f32) {
        let mut shown = control::found(&self.typed);
        if let Some(g) = self.control_group {
            shown.retain(|&i| control::ITEMS[i].group == g);
        }
        let nav_w = if self.standalone_control {
            4.0
        } else if self.w < 720.0 {
            52.0
        } else {
            NAV_W
        };
        control::layout((self.w - nav_w - 14.0 - 18.0).max(240.0) - 28.0, &shown)
    }

    /// Bring the chosen entry into view.
    fn show_chosen(&mut self) {
        let Some(at) = self.chosen else { return };
        let (places, _) = self.tools();
        if let Some((_, r)) = places.iter().find(|(p, _)| matches!(p, control::Part::Entry(i) if *i == at)) {
            let room = (self.h - 120.0).max(60.0);
            self.scroll = self.scroll.clamp((r.1 + r.3 + 8.0 - room).max(0.0), (r.1 - 30.0).max(0.0).max(r.1 + r.3 + 8.0 - room));
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    fn max_scroll(&self) -> f32 {
        let vh = (self.h - 150.0).max(100.0);
        let ch = self.tools().1 + 8.0;
        (ch - vh).max(0.0)
    }

    fn paint(&mut self, hdc: HDC) {
        let pw = (self.w * self.scale).round().max(1.0) as i32;
        let ph = (self.h * self.scale).round().max(1.0) as i32;
        Canvas::with_cached(pw, ph, self.scale, |c| {
            self.paint_inner(c);
            c.blit_with(hdc, &self.hits);
        });
    }

    fn paint_inner(&mut self, c: &Canvas) {
        c.set_mica(true);
        c.backdrop(self.dark);
        let mut hits: Vec<(Rect, Hit)> = Vec::new();

        let dark = self.dark;
        let text = if dark { rgba(245, 245, 248, 1.0) } else { rgba(24, 24, 28, 1.0) };
        let sub = if dark { rgba(168, 172, 182, 1.0) } else { rgba(96, 100, 110, 1.0) };
        let card = if dark { rgba(255, 255, 255, 0.055) } else { rgba(255, 255, 255, 0.86) };
        let border = if dark { rgba(255, 255, 255, 0.08) } else { rgba(0, 0, 0, 0.08) };
        let btn_bg = if dark { rgba(255, 255, 255, 0.08) } else { rgba(255, 255, 255, 0.90) };
        let btn_hov = if dark { rgba(255, 255, 255, 0.15) } else { rgba(238, 238, 244, 0.98) };
        let sel_bg = if dark { rgba(255, 255, 255, 0.11) } else { rgba(0, 0, 0, 0.07) };

        let f_h1 = Font::new("Segoe UI Variable Display", 20.0, 600, false, self.scale);
        let f_sec = Font::new("Segoe UI Variable Text", 12.5, 600, false, self.scale);
        let f_body = Font::new("Segoe UI Variable Text", 12.0, 400, false, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.0, 400, false, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 12.0, 600, true, self.scale);
        let f_ico = Font::new("Segoe Fluent Icons", 14.0, 400, true, self.scale);

        let slim_nav = !self.standalone_control && self.w < 720.0;
        let nav_w = if self.standalone_control {
            4.0
        } else if slim_nav {
            52.0
        } else {
            NAV_W
        };
        if !self.standalone_control {
            for (i, p) in Page::all().into_iter().enumerate() {
                let r = if slim_nav {
                    Rect { left: 6.0, top: 16.0 + i as f32 * 40.0, right: nav_w - 6.0, bottom: 50.0 + i as f32 * 40.0 }
                } else {
                    Rect { left: 10.0, top: 16.0 + i as f32 * 40.0, right: nav_w - 10.0, bottom: 50.0 + i as f32 * 40.0 }
                };
                let idx = hits.len();
                let active = self.page == p;
                if active || self.hover == Some(idx) {
                    c.fill(r, 6.0, if active { btn_hov } else { btn_bg });
                }
                if active {
                    c.fill(Rect { left: r.left + 2.0, top: r.top + 8.0, right: r.left + 5.0, bottom: r.bottom - 8.0 }, 1.5, self.accent);
                }
                if slim_nav {
                    c.text(p.icon(), &f_ico, r, if active { self.accent } else { sub });
                } else {
                    c.text(p.icon(), &f_ico, Rect { left: r.left + 10.0, top: r.top + 8.0, right: r.left + 32.0, bottom: r.bottom - 6.0 }, if active { self.accent } else { sub });
                    c.text(p.label(), &f_sec, Rect { left: r.left + 38.0, top: r.top + 9.0, right: r.right - 8.0, bottom: r.bottom - 6.0 }, if active { text } else { sub });
                }
                hits.push((r, Hit::Nav(p)));
            }
        }

        let hover = self.hover;
        let accent = self.accent;
        let draw_btn = |hits: &mut Vec<(Rect, Hit)>, r: Rect, lbl: &str, active: bool, hit: Hit| {
            let idx = hits.len();
            let bg = if active { accent } else if hover == Some(idx) { btn_hov } else { btn_bg };
            c.fill(r, 5.0, bg);
            if !active {
                c.stroke(r, 5.0, border, 1.0);
            }
            c.text(lbl, &f_btn, r, if active { rgba(255, 255, 255, 1.0) } else { text });
            hits.push((r, hit));
        };

        let cx = nav_w + 14.0;
        let cw = (self.w - cx - 18.0).max(240.0);
        c.text(self.page.label(), &f_h1, Rect { left: cx, top: 14.0, right: cx + 320.0, bottom: 44.0 }, text);
        if self.page == Page::Control {
            let win_lbl = "Open Windows Control Panel";
            let ww = c.text_w(win_lbl, &f_btn) + 26.0;
            draw_btn(&mut hits, Rect { left: cx + cw - ww, top: 16.0, right: cx + cw, bottom: 42.0 }, win_lbl, false, Hit::Original);
            if self.standalone_control {
                let tools_lbl = "Open System Tools";
                let tw = c.text_w(tools_lbl, &f_btn) + 24.0;
                draw_btn(&mut hits, Rect { left: cx + cw - ww - 8.0 - tw, top: 16.0, right: cx + cw - ww - 8.0, bottom: 42.0 }, tools_lbl, false, Hit::OpenTools);
            }
        } else {
            // Everything this page can't do is in Windows' own version.
            let label = "Open the Windows version";
            let w = c.text_w(label, &f_btn) + 26.0;
            draw_btn(&mut hits, Rect { left: cx + cw - 92.0 - w, top: 16.0, right: cx + cw - 92.0, bottom: 42.0 }, label, false, Hit::Original);
            draw_btn(&mut hits, Rect { left: cx + cw - 82.0, top: 16.0, right: cx + cw, bottom: 42.0 }, "Refresh", false, Hit::Refresh);
        }

        if let Some(i) = self.page.part() {
            let over = hover.and_then(|h| self.hits.get(h)).and_then(|h| if let Hit::Part(id) = h.1 { Some(id) } else { None });
            let list = self.pages[i].list();
            if self.list != list {
                (self.list, self.ways[0]) = (list, 0.0);
            }
            let mut page = Ui::new(c, dark, accent, self.scale, over, self.ways, &self.typed);
            c.text(&self.pages[i].status(), &f_sub, Rect { left: cx, top: 44.0, right: cx + cw, bottom: 62.0 }, sub);
            self.pages[i].paint(&mut page, Rect { left: cx, top: 68.0, right: cx + cw, bottom: self.h - 14.0 });
            (self.ways, self.tall) = (page.scroll, page.tall);
            hits.extend(page.hits.into_iter().map(|(r, id)| (r, Hit::Part(id))));
            self.hits = hits;
            return;
        }

        {
            let r = Rect { left: cx, top: 50.0, right: cx + cw.min(420.0), bottom: 80.0 };
            c.fill(r, 6.0, btn_bg);
            c.stroke(r, 6.0, border, 1.0);
            c.text("\u{E721}", &f_ico, Rect { left: r.left + 6.0, top: r.top, right: r.left + 30.0, bottom: r.bottom }, sub);
            let inside = Rect { left: r.left + 34.0, top: r.top, right: r.right - 10.0, bottom: r.bottom };
            if self.typed.is_empty() {
                c.text("Type to find a tool", &f_body, inside, sub);
            } else {
                c.text(crate::lang::keep(&self.typed), &f_body, inside, text);
                let x = (inside.left + c.text_w(crate::lang::keep(&self.typed), &f_body) + 1.5).min(inside.right);
                c.fill(Rect { left: x, top: r.top + 7.0, right: x + 1.2, bottom: r.bottom - 7.0 }, 0.0, accent);
            }
            c.text(&self.status, &f_sub, Rect { left: r.right + 14.0, top: 57.0, right: cx + cw, bottom: 78.0 }, sub);
        }

        // Category filter pills for Control Panel
        let mut gx = cx;
        let gy = 86.0;
        let all_w = c.text_w("All", &f_btn) + 22.0;
        draw_btn(&mut hits, Rect { left: gx, top: gy, right: gx + all_w, bottom: gy + 26.0 }, "All", self.control_group.is_none(), Hit::ControlGroup(None));
        gx += all_w + 6.0;
        for (gi, gname) in control::GROUPS.iter().enumerate() {
            let gw = c.text_w(gname, &f_btn) + 22.0;
            if gx + gw > cx + cw {
                break;
            }
            draw_btn(&mut hits, Rect { left: gx, top: gy, right: gx + gw, bottom: gy + 26.0 }, gname, self.control_group == Some(gi as u8), Hit::ControlGroup(Some(gi as u8)));
            gx += gw + 6.0;
        }

        // Scrollable list card
        let list_r = Rect { left: cx, top: 120.0, right: cx + cw, bottom: self.h - 16.0 };
        c.fill(list_r, 8.0, card);
        c.stroke(list_r, 8.0, border, 1.0);
        c.set_clip(Some(list_r));

        let y = list_r.top + 8.0 - c.glide(1, self.scroll);
        match self.page {
            Page::Control => {
                let (places, _) = self.tools();
                if places.is_empty() {
                    c.text("No tool fits. Try another word.", &f_body, Rect { left: list_r.left + 16.0, top: y + 8.0, right: list_r.right - 16.0, bottom: y + 34.0 }, sub);
                }
                for (part, (l, t, w, h)) in &places {
                    let rr = Rect { left: list_r.left + 14.0 + l, top: y + t + 4.0, right: list_r.left + 14.0 + l + w, bottom: y + t + 4.0 + h };
                    if rr.bottom < list_r.top || rr.top > list_r.bottom {
                        continue;
                    }
                    match part {
                        control::Part::Group(name) => c.text(name, &f_sec, Rect { left: rr.left + 2.0, top: rr.top + 4.0, right: rr.right, bottom: rr.bottom }, sub),
                        control::Part::Entry(i) => {
                            let it = &control::ITEMS[*i];
                            let on = hover == Some(hits.len()) || self.chosen == Some(*i);
                            c.fill(rr, 7.0, if on { btn_hov } else { btn_bg });
                            c.stroke(rr, 7.0, if self.chosen == Some(*i) { accent } else { border }, if self.chosen == Some(*i) { 1.6 } else { 1.0 });
                            c.text(it.icon, &f_ico, Rect { left: rr.left + 8.0, top: rr.top, right: rr.left + 38.0, bottom: rr.bottom }, accent);
                            c.text(it.name, &f_body, Rect { left: rr.left + 44.0, top: rr.top, right: rr.right - 8.0, bottom: rr.bottom }, text);
                            // Only what can be seen can be clicked.
                            hits.push((Rect { left: rr.left, top: rr.top.max(list_r.top), right: rr.right, bottom: rr.bottom.min(list_r.bottom) }, Hit::Tool(*i)));
                        }
                    }
                }
            }
            _ => {}
        }
        c.set_clip(None);

        self.hits = hits;
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<usize> {
        for (i, &(r, _)) in self.hits.iter().enumerate().rev() {
            if x >= r.left && x <= r.right && y >= r.top && y <= r.bottom {
                return Some(i);
            }
        }
        None
    }
}

/// What a page asked for: questions and other windows, while nothing holds the state.
fn follow(h: HWND, first: Ask) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    let mut ask = first;
    loop {
        let (id, text) = match ask {
            Ask::Nothing => return,
            Ask::Sure(title, text, id) => {
                let t = crate::lang::tr;
                let (a, b) = (to_wide_z(&t(&text)), to_wide_z(&t(&title)));
                // SAFETY: both texts end with a zero and live for the call.
                let yes = unsafe { crate::lang::MessageBoxW(Some(h), pcw(&a), pcw(&b), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) } == IDYES;
                if !yes {
                    return;
                }
                (id, String::new())
            }
            Ask::Text(title, what, now, id) => match crate::app_frame::prompt_text(h, &title, &what, &now) {
                Some(t) => (id, t),
                None => return,
            },
            Ask::Show(p) => return show(&p),
            Ask::Copy(s) => {
                // SAFETY: our own window; the text lives for the call.
                unsafe { crate::notepad::win::clip_set(h.0, &s) };
                return;
            }
            Ask::Save(name, s) => {
                if let Some(p) = save_dialog(h, &name) {
                    let ok = std::fs::write(&p, s).is_ok();
                    say(h, if ok { "Saved" } else { "The file could not be written" });
                }
                return;
            }
            Ask::Open(id) => match open_dialog(h) {
                Some(p) => (id, p.to_string_lossy().into_owned()),
                None => return,
            },
            Ask::OpenInf(id) => match open_inf_dialog(h) {
                Some(p) => (id, p.to_string_lossy().into_owned()),
                None => return,
            },
            Ask::PickFolder(id) => match pick_folder_dialog(h) {
                Some(p) => (id, p.to_string_lossy().into_owned()),
                None => return,
            },
            Ask::Admin => {
                let page = STATE.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map(|s| s.page));
                let page = match page { Some(Page::Services) => "--page=services", Some(Page::Events) => "--page=events", Some(Page::Environment) => "--page=environment --pc", Some(Page::Devices) => "--page=devices", _ => "--page=regchanges" };
                let Ok(exe) = std::env::current_exe() else { return };
                let (f, a) = (to_wide_z(&exe.to_string_lossy()), to_wide_z(page));
                // SAFETY: the texts live for the call. Windows asks for permission itself.
                let r = unsafe { ShellExecuteW(Some(h), windows::core::w!("runas"), pcw(&f), pcw(&a), PCWSTR::null(), SW_SHOWNORMAL) };
                if r.0 as usize > 32 {
                    // SAFETY: our own window; the new one takes its place.
                    let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                } else {
                    say(h, "Permission was not given");
                }
                return;
            }
        };
        ask = STATE.with(|c| {
            let mut b = c.borrow_mut();
            let Some(st) = b.as_mut() else { return Ask::Nothing };
            let Some(i) = st.page.part() else { return Ask::Nothing };
            st.pages[i].answer(id, &text)
        });
        // SAFETY: our own window.
        let _ = unsafe { InvalidateRect(Some(h), None, false) };
    }
}

pub(crate) fn save_dialog(owner: HWND, name: &str) -> Option<std::path::PathBuf> {
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{FileSaveDialog, IFileSaveDialog, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, SIGDN_FILESYSPATH};
    let n = to_wide_z(name);
    // SAFETY: COM calls on the window's own thread; the text lives for the call and the path is freed once.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_FORCEFILESYSTEM | FOS_OVERWRITEPROMPT).ok()?;
        d.SetFileName(pcw(&n)).ok()?;
        d.Show(Some(owner)).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s.map(Into::into)
    }
}

pub(crate) fn open_dialog(owner: HWND) -> Option<std::path::PathBuf> {
    open_file(owner, true)
}

fn open_inf_dialog(owner: HWND) -> Option<std::path::PathBuf> {
    use windows::core::w;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{Common::COMDLG_FILTERSPEC, FileOpenDialog, IFileOpenDialog, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, SIGDN_FILESYSPATH};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST).ok()?;
        d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Driver INF (*.inf)"), pszSpec: w!("*.inf") }]).ok()?;
        d.Show(Some(owner)).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s.map(Into::into)
    }
}

fn pick_folder_dialog(owner: HWND) -> Option<std::path::PathBuf> {
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_FORCEFILESYSTEM | FOS_PICKFOLDERS).ok()?;
        d.Show(Some(owner)).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s.map(Into::into)
    }
}

/// Any file, not only `.reg`.
pub(crate) fn open_any(owner: HWND) -> Option<std::path::PathBuf> {
    open_file(owner, false)
}

fn open_file(owner: HWND, reg: bool) -> Option<std::path::PathBuf> {
    use windows::core::w;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{Common::COMDLG_FILTERSPEC, FileOpenDialog, IFileOpenDialog, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, SIGDN_FILESYSPATH};
    // SAFETY: COM calls on the window's own thread; the texts are constants and the path is freed once.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST).ok()?;
        if reg {
            d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("*.reg"), pszSpec: w!("*.reg") }]).ok()?;
        }
        d.Show(Some(owner)).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s.map(Into::into)
    }
}

fn say(h: HWND, s: &str) {
    let (a, b) = (to_wide_z(&crate::lang::tr(s)), to_wide_z("System Tools"));
    // SAFETY: both texts end with a zero and live for the call.
    let _ = unsafe { crate::lang::MessageBoxW(Some(h), pcw(&a), pcw(&b), MB_OK) };
}

/// A folder is opened, a file is shown in its folder.
fn show(p: &std::path::Path) {
    if p.is_dir() {
        let _ = crate::agent::actions::open_folder(&p.to_string_lossy(), crate::agent::actions::Place::Window, None);
    } else {
        let _ = crate::agent::actions::reveal(&[p.to_string_lossy().into_owned()]);
    }
}

/// Starts a tool. Nothing holds the state meanwhile: Windows may ask for permission first and send messages.
fn begin(h: HWND, hit: Hit) {
    let page = STATE.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map(|s| s.page));
    let done = match (hit, page) {
        (Hit::Tool(i), _) => control::open(i),
        (Hit::Original, Some(Page::Control)) => control::open_classic(),
        (Hit::Original, Some(Page::Services)) => control::open_console("services.msc"),
        (Hit::Original, Some(Page::Events)) => control::open_console("eventvwr.msc"),
        (Hit::Original, Some(Page::Registry)) => control::open_registry(),
        (Hit::Original, Some(Page::Environment)) => control::open_environment(),
        (Hit::Original, Some(Page::Devices)) => control::open_console("devmgmt.msc"),
        (Hit::Original, Some(Page::System)) => control::open_sys32("msinfo32.exe"),
        (Hit::OpenTools, _) => {
            let exe = crate::aether_settings::model::install_dir().join("aetheradmin.exe");
            std::process::Command::new(exe).arg("--page=system").spawn().map(|_| ()).map_err(|_| "Windows could not open this tool.")
        }
        _ => return,
    };
    STATE.with(|c| {
        if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
            match done {
                Err(e) => st.status = e.into(),
                Ok(()) if st.page == Page::Control => st.status.clear(),
                Ok(()) => {}
            }
        }
    });
    let _ = unsafe { InvalidateRect(Some(h), None, false) };
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Windows can send a message while an earlier one is still using the state (a resize that repaints a
    // child, for example). It gets the default handling instead of ending the app.
    if STATE.with(|c| c.try_borrow().is_err()) {
        return crate::app_frame::busy_message(h, msg, wp, lp);
    }
    let settings_m = STATE.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map_or(0, |s| s.msg_settings));
    if settings_m != 0 && msg == settings_m {
        let _ = crate::lang::start();
        STATE.with(|c| {
            if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                st.dark = want_dark();
                st.accent = accent_color();
                apply_frame(h, st.dark, true);
                crate::lang::title(h, if st.standalone_control { "Control Panel" } else { "System Tools" });
                let _ = InvalidateRect(Some(h), None, false);
            }
        });
        return LRESULT(0);
    }

    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => {
            if wp.0 == 1 {
                Canvas::release_cached_and_trim();
                return LRESULT(0);
            }
            let pw = (lp.0 & 0xFFFF) as u16 as f32;
            let ph = ((lp.0 >> 16) & 0xFFFF) as u16 as f32;
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.w = (pw / st.scale).max(1.0);
                    st.h = (ph / st.scale).max(1.0);
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let dpi = (wp.0 & 0xFFFF) as u32;
            let rc = *(lp.0 as *const RECT);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.scale = (dpi.max(96) as f32) / 96.0;
                }
            });
            let _ = SetWindowPos(h, None, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOZORDER | SWP_NOACTIVATE);
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.paint(hdc);
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if !st.tracking {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                        st.tracking = true;
                    }
                    let hit = st.hit_at(px / st.scale, py / st.scale);
                    if hit != st.hover {
                        st.hover = hit;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.tracking = false;
                    st.hover = None;
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) as i16) as f32 / 120.0;
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if st.page == Page::Control {
                        st.scroll = (st.scroll - delta * 64.0).clamp(0.0, st.max_scroll());
                    } else {
                        // The part under the mouse moves.
                        let mut at = windows::Win32::Foundation::POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 };
                        let _ = windows::Win32::Graphics::Gdi::ScreenToClient(h, &mut at);
                        let x = at.x as f32 / st.scale;
                        let right = !st.hits.iter().any(|(r, k)| matches!(k, Hit::Part(id) if *id >= 1000) && x <= r.right + 8.0);
                        let i = usize::from(right);
                        st.ways[i] = (st.ways[i] - delta * 80.0).clamp(0.0, st.tall[i].max(0.0));
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let mut ask = Ask::Nothing;
            let mut start: Option<Hit> = None;
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if let Some(idx) = st.hit_at(px / st.scale, py / st.scale) {
                        match st.hits[idx].1 {
                            Hit::Nav(Page::Registry) => page_registry::open_editor(""),
                            Hit::Nav(p) => st.load_page(p),
                            Hit::Refresh => st.refresh(),
                            Hit::ControlGroup(g) => {
                                st.control_group = g;
                                st.scroll = 0.0;
                                st.chosen = None;
                            }
                            Hit::Part(id) => {
                                if let Some(i) = st.page.part() {
                                    ask = st.pages[i].click(id);
                                    st.ways[1] = 0.0;
                                    // What was typed belonged to the old list.
                                    if st.pages[i].forgets(id) {
                                        st.typed.clear();
                                        st.pages[i].typed("");
                                    }
                                }
                            }
                            h @ (Hit::Tool(_) | Hit::Original | Hit::OpenTools) => start = Some(h),
                        }
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            if let Some(hit) = start {
                begin(h, hit);
            }
            follow(h, ask);
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            // The row is chosen first, as in Windows; then its menu.
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let items = STATE.with(|c| {
                let mut b = c.try_borrow_mut().ok()?;
                let st = b.as_mut()?;
                let Hit::Part(id @ 1000..) = st.hits[st.hit_at(px / st.scale, py / st.scale)?].1 else { return None };
                let i = st.page.part()?;
                st.pages[i].click(id);
                st.ways[1] = 0.0;
                Some(st.pages[i].menu())
            });
            let _ = InvalidateRect(Some(h), None, false);
            let Some(items) = items.filter(|i| !i.is_empty()) else { return LRESULT(0) };
            let mut at = windows::Win32::Foundation::POINT::default();
            let _ = GetCursorPos(&mut at);
            crate::app_frame::menu_theme(want_dark());
            let Ok(m) = CreatePopupMenu() else { return LRESULT(0) };
            for (text, id, on) in items {
                let t = to_wide_z(&crate::lang::tr(text));
                let _ = AppendMenuW(m, if on { MF_STRING } else { MF_STRING | MF_GRAYED }, id as usize, pcw(&t));
            }
            let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, None, h, None).0 as u32;
            let _ = DestroyMenu(m);
            if id != 0 {
                let ask = STATE.with(|c| {
                    let mut b = c.try_borrow_mut().ok()?;
                    let st = b.as_mut()?;
                    let i = st.page.part()?;
                    Some(st.pages[i].click(id))
                });
                let _ = InvalidateRect(Some(h), None, false);
                follow(h, ask.unwrap_or(Ask::Nothing));
            }
            return LRESULT(0);
        }
        ui::WM_NEWS => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.pages.iter_mut().for_each(|p| p.news());
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_CHAR => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    match char::from_u32(wp.0 as u32) {
                        Some('\u{8}') => drop(st.typed.pop()),
                        Some('\u{7f}') => st.typed.clear(), // Ctrl+Backspace
                        Some(k) if !k.is_control() && st.typed.chars().count() < 40 && !(k == ' ' && st.typed.is_empty()) => st.typed.push(k),
                        _ => return,
                    }
                    st.scroll = 0.0;
                    st.status.clear();
                    if let Some(i) = st.page.part() {
                        st.pages[i].typed(&st.typed);
                        st.ways[0] = 0.0;
                    } else {
                        st.chosen = if st.typed.is_empty() { None } else { control::found(&st.typed).first().copied() };
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let key = VIRTUAL_KEY(wp.0 as u16);
            let mut start = None;
            let used = STATE.with(|c| {
                let mut b = c.borrow_mut();
                let Some(st) = b.as_mut() else { return false };
                if let Some(i) = st.page.part() {
                    match key {
                        VK_UP => st.pages[i].step(-1),
                        VK_DOWN => st.pages[i].step(1),
                        VK_ESCAPE => {
                            st.typed.clear();
                            st.pages[i].typed("");
                        }
                        _ => return false,
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                    return true;
                }
                let (dx, dy) = match key {
                    VK_LEFT => (-1, 0),
                    VK_RIGHT => (1, 0),
                    VK_UP => (0, -1),
                    VK_DOWN => (0, 1),
                    VK_RETURN => {
                        start = st.chosen;
                        return start.is_some();
                    }
                    VK_ESCAPE => {
                        st.typed.clear();
                        st.chosen = None;
                        (0, 0)
                    }
                    _ => return false,
                };
                if (dx, dy) != (0, 0) {
                    let (places, _) = st.tools();
                    st.chosen = control::step(&places, st.chosen, dx, dy);
                    st.show_chosen();
                }
                let _ = InvalidateRect(Some(h), None, false);
                true
            });
            if let Some(i) = start {
                begin(h, Hit::Tool(i));
            }
            if used {
                return LRESULT(0);
            }
            if wp.0 as u16 == VK_F5.0 {
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.refresh();
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                });
                return LRESULT(0);
            }
        }
        WM_CLOSE => {
            let reg_key = STATE.with(|c| {
                if c.try_borrow().ok().and_then(|g| g.as_ref().map(|s| s.standalone_control)).unwrap_or(false) {
                    "ControlPanelWindow"
                } else {
                    "AdminWindow"
                }
            });
            save_window(h, reg_key, None);
            let _ = DestroyWindow(h);
            return LRESULT(0);
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

pub fn run() -> i32 {
    // Older versions of AetherRS ask for these two pages: Windows' own tools do that job.
    for (page, msc) in [("--page=devmgmt", "devmgmt.msc"), ("--page=diskmgmt", "diskmgmt.msc")] {
        if std::env::args().skip(1).any(|a| a.eq_ignore_ascii_case(page)) {
            return i32::from(control::open_console(msc).is_err());
        }
    }
    if std::env::args().skip(1).any(|a| a.eq_ignore_ascii_case("--page=regedit")) {
        return regedit::run();
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(CLASS);
    let (big, small) = crate::app_frame::load_app_icons();

    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: inst.into(),
        hIcon: big,
        hIconSm: small,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls_w),
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };

    let mut start_page = Page::Control;
    let mut standalone_control = false;
    for a in std::env::args().skip(1) {
        if a.eq_ignore_ascii_case("--page=events") { start_page = Page::Events; }
        else if a.eq_ignore_ascii_case("--page=regchanges") { start_page = Page::Registry; }
        else if a.eq_ignore_ascii_case("--page=services") { start_page = Page::Services; }
        else if a.eq_ignore_ascii_case("--page=environment") { start_page = Page::Environment; }
        else if a.eq_ignore_ascii_case("--page=devices") { start_page = Page::Devices; }
        else if a.eq_ignore_ascii_case("--page=system") { start_page = Page::System; }
        else if a.eq_ignore_ascii_case("--standalone") || a.eq_ignore_ascii_case("--control") { standalone_control = true; }
    }
    if standalone_control {
        start_page = Page::Control;
    }

    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() }.max(96);
    let scale = dpi as f32 / 96.0;
    let win_title = if standalone_control { "Control Panel" } else { "System Tools" };
    let title_w = to_wide_z(&crate::lang::tr(win_title));
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (1020.0 * scale).round() as i32,
            (660.0 * scale).round() as i32,
            None,
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        return 1;
    };

    let dark = want_dark();
    apply_frame(hwnd, dark, true);
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe { let _ = DwmExtendFrameIntoClientArea(hwnd, &margins); }

    let mut cr = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut cr); }
    let wdpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;

    let mut st = Box::new(AppState {
        hwnd,
        dark,
        accent: accent_color(),
        scale: wdpi,
        w: (cr.right as f32 / wdpi).max(1.0),
        h: (cr.bottom as f32 / wdpi).max(1.0),
        standalone_control,
        page: start_page,
        pages: [
            Box::<page_services::Page>::default(),
            Box::<page_events::Page>::default(),
            Box::<page_registry::Page>::default(),
            Box::<page_env::Page>::default(),
            Box::<page_devices::Page>::default(),
            Box::<page_system::Page>::default(),
        ],
        opened: [false; 6],
        ways: [0.0; 2],
        tall: [0.0; 2],
        list: String::new(),
        typed: String::new(),
        control_group: None,
        chosen: None,
        status: String::new(),
        scroll: 0.0,
        hover: None,
        hits: Vec::new(),
        tracking: false,
        msg_settings: settings_msg(),
    });
    st.load_page(start_page);
    STATE.with(|c| *c.borrow_mut() = Some(st));

    crate::app_frame::follow_title(hwnd, win_title);
    crate::guide::on(hwnd, if standalone_control { "control" } else { "admin" });
    let reg_key = if standalone_control { "ControlPanelWindow" } else { "AdminWindow" };
    if !restore_window(hwnd, reg_key) {
        crate::app_frame::show_first(hwnd);
    }
    let _ = unsafe { SetForegroundWindow(hwnd) };

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
    STATE.with(|c| *c.borrow_mut() = None);
    0
}
