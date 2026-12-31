//! AetherRS Store (`aetherstore.exe`): packs that change how the desktop looks. They are settings and never programs.
//!
//! `catalog` knows the packs, `ops` uses them, `views` and `side` draw, and `page` is the list of what can be used. Here
//! is what the window does with the mouse and the keyboard.

#![deny(clippy::undocumented_unsafe_blocks)]
#![windows_subsystem = "windows"]
#![deny(unsafe_op_in_unsafe_fn)]

mod catalog;
mod ops;
mod page;
mod preview;
mod side;
mod views;

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;

use aether_core::uia::Item;
use aether_core::walk;
use aether_ui::{
    field, run_window, AetherApp, CursorKind, DrawCtx, Effect, Field, GlassMenu, MouseBtn, Rect, ScrollArea, ScrollMode, UiEvent,
    WindowConfig, WindowCtx,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::catalog::{builtin_packs, fetch_github_catalog, load_cached_revoked, CatalogSyncResult, FilterTag, RevokedList, StoreNav, StorePack, SyncStatus};
use crate::page::{HitRect, Page, StoreHit};
use crate::preview::PreviewSlide;
use crate::side::{menu, SEARCH};
use crate::views::{draw_detail_page, draw_discover_page, Shelf};

const CATALOG_REPO_SUBMIT: &str = "https://github.com/AndroLay/AetherRS/issues/new/choose";
const CATALOG_REPO_DISCUSS: &str = "https://github.com/AndroLay/AetherRS/discussions";
const CATALOG_REPO_ISSUES: &str = "https://github.com/AndroLay/AetherRS/issues";

/// Something in the background is done: `UiEvent::WorkerWake`.
const NEWS: u32 = 1;
/// How long the line at the bottom stays. A look that is only tried ends by itself after 15 seconds.
const READ_MS: u32 = 8000;
const TRY_MS: u32 = 15_000;

type Effects = Vec<Effect>;

struct StoreApp {
    packs: Vec<StorePack>,
    /// The ids of the installed packs, read from the disk when something changes and not for every picture.
    installed: Vec<String>,
    nav: StoreNav,
    filter: FilterTag,
    /// The pack whose page is open.
    open: Option<usize>,
    slide: PreviewSlide,
    query: String,
    /// The keyboard is in the search.
    typing: bool,
    scroll: ScrollArea,
    menu: GlassMenu,
    saved: Vec<String>,
    mouse: (f32, f32),
    /// What the mouse is on. Only when this changes there is something new to draw.
    hot: Option<StoreHit>,
    hits: Vec<HitRect>,
    message: Option<String>,
    /// The pack whose look is only tried.
    trying: Option<usize>,
    started: bool,
    sync: SyncStatus,
    revoked: RevokedList,
    remote_sources: catalog::RemoteSourceMap,
    news: (Sender<CatalogSyncResult>, Receiver<CatalogSyncResult>),
}

impl StoreApp {
    fn new() -> Self {
        let mut app = Self {
            packs: builtin_packs(),
            installed: Vec::new(),
            // `--tab=dock` from Edit Desktop.
            nav: std::env::args().skip(1).find_map(|a| a.strip_prefix("--tab=").map(catalog::parse_nav_str)).unwrap_or(StoreNav::Discover),
            filter: FilterTag::All,
            open: None,
            slide: PreviewSlide::Desktop,
            query: String::new(),
            typing: false,
            scroll: ScrollArea::new(ScrollMode::OverlayAutoHide),
            menu: GlassMenu { width: 290.0, ..GlassMenu::default() },
            saved: Vec::new(),
            mouse: (-1.0, -1.0),
            hot: None,
            hits: Vec::new(),
            message: None,
            trying: None,
            started: false,
            sync: SyncStatus::Checking,
            revoked: load_cached_revoked(),
            remote_sources: Default::default(),
            news: channel(),
        };
        if let Some(file) = std::env::args().nth(1).map(PathBuf::from).filter(|p| p.is_file()) {
            app.message = Some(ops::install_local_aetherpack(&file, &app.revoked).unwrap_or_else(|e| e));
        }
        app.look_up();
        app
    }

    /// Which packs are installed now.
    fn look_up(&mut self) {
        self.installed = self.packs.iter().filter(|p| ops::is_installed(p)).map(|p| p.id.clone()).collect();
    }

    /// The window is there: what takes longer begins, and says so when it is done.
    fn start(&mut self, hwnd: HWND, fx: &mut Effects) {
        self.started = true;
        if self.message.is_some() {
            fx.push(Effect::Later(READ_MS));
        }
        let (tell, window) = (self.news.0.clone(), hwnd.0 as isize);
        let work = move || {
            if tell.send(fetch_github_catalog()).is_ok() {
                // SAFETY: plain numbers; a window that is gone gives an error.
                let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), WM_APP + NEWS, WPARAM(0), LPARAM(0)) };
            }
        };
        if thread::Builder::new().name("store-catalog-sync".into()).spawn(work).is_err() {
            self.sync = SyncStatus::OfflineLocal;
        }
    }

    fn hear_news(&mut self) {
        while let Ok(got) = self.news.1.try_recv() {
            self.sync = got.status;
            self.revoked = got.revoked;
            for p in got.online_packs {
                if !self.packs.iter().any(|o| o.id == p.id) {
                    self.packs.push(p);
                }
            }
            self.remote_sources.extend(got.remote_sources);
        }
        self.look_up();
    }

    /// The packs for this page: its kind, the chosen origin, and the words of the search.
    fn shown(&self) -> Vec<usize> {
        let q = self.query.trim().to_lowercase();
        let fits = |p: &StorePack| {
            let here = match self.nav {
                StoreNav::Discover => true,
                StoreNav::Installed => self.installed.contains(&p.id),
                other => p.nav == other,
            };
            let named = || format!("{} {} {} {}", p.name, p.creator, p.summary, p.tags.join(" ")).to_lowercase().contains(&q);
            here && self.filter.fits(p) && (q.is_empty() || named())
        };
        (0..self.packs.len()).filter(|&i| fits(&self.packs[i])).collect()
    }

    fn content_area(ctx: &WindowCtx) -> Rect {
        Rect::new(side::WIDTH, 38.0, (ctx.size.w - side::WIDTH).max(320.0), (ctx.size.h - 38.0).max(240.0))
    }

    fn say(&mut self, text: String, fx: &mut Effects) {
        self.message = Some(text);
        fx.push(Effect::Later(if self.trying.is_some() { TRY_MS } else { READ_MS }));
    }

    /// Uses a pack, for good or as a preview that ends by itself.
    fn use_pack(&mut self, i: usize, preview: bool, fx: &mut Effects) {
        let Some(p) = self.packs.get(i).cloned() else { return };
        let from = (!preview).then(|| self.remote_sources.get(&p.id).cloned()).flatten();
        self.trying = None;
        let said = if let Some((url, sha)) = from {
            match ops::download_and_install_remote_pack(&url, sha.as_deref(), &self.revoked) {
                Ok(_) if !p.apply_ini.is_empty() => ops::install_and_apply(&p, false, &self.revoked),
                Ok(said) | Err(said) => said,
            }
        } else if let Some(said) = ops::try_whole_look(&p, preview, &self.revoked) {
            // For a whole look the shell asks, so there is nothing to keep or to end here.
            said
        } else {
            self.trying = (preview && !self.revoked.is_revoked(&p.id, None)).then_some(i);
            ops::install_and_apply(&p, preview, &self.revoked)
        };
        self.look_up();
        self.say(said, fx);
    }

    fn go_back_to_look(&mut self, fx: &mut Effects) {
        self.trying = None;
        let said = ops::revert_previous_look().unwrap_or_else(|e| e);
        self.say(said, fx);
    }

    /// Another page, from its beginning.
    fn turn(&mut self, open: Option<usize>) {
        self.open = open;
        self.scroll.jump_y(0.0);
    }

    fn close_page(&mut self, hwnd: HWND) {
        if let Some(i) = self.open {
            self.turn(None);
            walk::go(hwnd, page::id(StoreHit::OpenPack(i)));
        }
    }

    fn close_menu(&mut self, hwnd: HWND) {
        self.menu.close();
        walk::go(hwnd, page::id(StoreHit::OverflowMenu));
    }

    fn hit(&mut self, ctx: &WindowCtx, hit: StoreHit, fx: &mut Effects) {
        match hit {
            StoreHit::Cover => {}
            StoreHit::Search => {
                self.typing = true;
                fx.push(Effect::Focus(Some(SEARCH)));
            }
            StoreHit::Nav(nav) => {
                self.nav = nav;
                self.turn(None);
            }
            StoreHit::Submit => ops::open_github_url(CATALOG_REPO_SUBMIT),
            StoreHit::Settings => ops::open_aether_settings(),
            StoreHit::Back => self.close_page(ctx.hwnd),
            StoreHit::Filter(tag) => {
                self.filter = tag;
                self.scroll.jump_y(0.0);
            }
            StoreHit::OpenPack(i) => {
                self.slide = PreviewSlide::Desktop;
                self.turn(Some(i));
                walk::go(ctx.hwnd, page::id(StoreHit::Back));
            }
            StoreHit::InstallApply(i) => self.use_pack(i, false, fx),
            StoreHit::LivePreview(i) => self.use_pack(i, true, fx),
            StoreHit::Bookmark(i) => {
                let id = &self.packs[i].id;
                match self.saved.iter().position(|b| b == id) {
                    Some(at) => _ = self.saved.remove(at),
                    None => self.saved.push(id.clone()),
                }
            }
            StoreHit::Slide(sl) => self.slide = sl,
            StoreHit::EditDesktop => ops::notify_shell_reload(true),
            StoreHit::OverflowMenu => {
                let below = self.hits.iter().find(|h| h.hit == hit).map(|h| h.rect);
                if let Some(r) = below {
                    self.menu.show(r.right() - self.menu.width, r.bottom() + 6.0, side::menu_entries());
                    walk::go(ctx.hwnd, page::id(StoreHit::Menu(menu::SCAN)));
                }
            }
            StoreHit::OpenGitHub(i) => {
                let page = self.packs.get(i).and_then(|p| p.discussion_id);
                ops::open_github_url(&page.map_or(CATALOG_REPO_DISCUSS.into(), |id| format!("{CATALOG_REPO_DISCUSS}/{id}")));
            }
            StoreHit::KeepPreview => {
                if let Some(p) = self.trying.take().and_then(|i| self.packs.get(i)) {
                    let said = ops::install_and_apply(p, false, &self.revoked);
                    self.look_up();
                    self.say(said, fx);
                }
            }
            StoreHit::RevertPreview => self.go_back_to_look(fx),
            StoreHit::Menu(id) => {
                self.close_menu(ctx.hwnd);
                self.choose(id, fx);
            }
        }
    }

    fn choose(&mut self, id: u32, fx: &mut Effects) {
        match id {
            menu::SCAN => {
                let said = ops::install_inbox(&self.revoked);
                self.look_up();
                self.say(said, fx);
            }
            menu::FOLDER => ops::open_store_folder(),
            menu::GO_BACK => self.go_back_to_look(fx),
            menu::BACK_UP => self.say(ops::export_setup_backup().unwrap_or_else(|e| e), fx),
            menu::RESTORE => {
                self.trying = None;
                self.say(ops::restore_setup_backup().unwrap_or_else(|e| e), fx);
            }
            menu::REPORT => ops::open_github_url(CATALOG_REPO_ISSUES),
            _ => {}
        }
    }

    /// What lies on top at this point.
    fn at(&self, x: f32, y: f32) -> Option<StoreHit> {
        self.hits.iter().rev().find(|h| h.rect.contains(x, y)).map(|h| h.hit)
    }

    fn mouse_to(&mut self, ctx: &WindowCtx, x: f32, y: f32, fx: &mut Effects) {
        self.mouse = (x, y);
        if self.menu.open {
            let on = self.menu.hit_test(x, y, ctx.size.w, ctx.size.h).map(|(i, _)| i);
            if on != self.menu.hovered_index {
                self.menu.hovered_index = on;
                fx.push(Effect::Redraw);
            }
            return;
        }
        if self.scroll.on_pointer_move(x, y) {
            fx.push(Effect::Animate(true));
        }
        let hot = self.at(x, y);
        if hot != self.hot {
            self.hot = hot;
            fx.push(Effect::Redraw);
        }
        fx.push(Effect::SetCursor(match hot {
            Some(StoreHit::Search) => CursorKind::Beam,
            None | Some(StoreHit::Cover) => CursorKind::Arrow,
            _ => CursorKind::Hand,
        }));
    }

    fn press(&mut self, ctx: &WindowCtx, x: f32, y: f32, fx: &mut Effects) {
        fx.push(Effect::Redraw);
        if self.menu.open {
            match self.menu.hit_test(x, y, ctx.size.w, ctx.size.h) {
                Some((_, id)) => self.hit(ctx, StoreHit::Menu(id), fx),
                None => self.close_menu(ctx.hwnd),
            }
            return;
        }
        if self.typing {
            self.typing = false;
            fx.push(Effect::Focus(None));
        }
        if self.scroll.on_pointer_down(x, y) {
            fx.extend([Effect::Capture(true), Effect::Animate(true)]);
        } else if let Some(hit) = self.at(x, y) {
            self.hit(ctx, hit, fx);
        }
    }

    /// Tab, Enter and the space bar are for the frame when there is one; then they don't come here.
    fn key(&mut self, ctx: &WindowCtx, vk: u16, ctrl: bool, fx: &mut Effects) {
        const BACKSPACE: u16 = 0x08;
        const TAB: u16 = 0x09;
        const ENTER: u16 = 0x0D;
        const ESCAPE: u16 = 0x1B;
        const SPACE: u16 = 0x20;
        fx.push(Effect::Redraw);
        if self.menu.open {
            match vk {
                0x26 | 0x28 => self.menu.step(vk == 0x28),
                ESCAPE => self.close_menu(ctx.hwnd),
                ENTER | SPACE => {
                    if let Some(id) = self.menu.chosen() {
                        self.hit(ctx, StoreHit::Menu(id), fx);
                    }
                }
                _ => {}
            }
            return;
        }
        if ctrl && vk == u16::from(b'F') {
            return self.hit(ctx, StoreHit::Search, fx);
        }
        if self.typing {
            match vk {
                ESCAPE if !self.query.is_empty() => {
                    self.query.clear();
                    self.turn(None);
                    fx.push(Effect::FillField(SEARCH));
                }
                TAB | ESCAPE | ENTER => {
                    self.typing = false;
                    fx.push(Effect::Focus(None));
                }
                _ => {}
            }
            if vk == ENTER && !self.query.trim().is_empty() {
                if let Some(&first) = self.shown().first() {
                    self.hit(ctx, StoreHit::OpenPack(first), fx);
                }
            }
            return;
        }
        let moved = match vk {
            ESCAPE | BACKSPACE => {
                self.close_page(ctx.hwnd);
                return;
            }
            0x21 => self.scroll.key_page(-1.0),
            0x22 | SPACE => self.scroll.key_page(1.0),
            0x23 => self.scroll.key_end(),
            0x24 => self.scroll.key_home(),
            0x26 => self.scroll.wheel_y(-60.0),
            0x28 => self.scroll.wheel_y(60.0),
            _ => false,
        };
        if moved {
            fx.push(Effect::Animate(true));
        }
    }

    /// The frame of the Tab key went to `r`: it has to be seen.
    fn show_place(&mut self, ctx: &WindowCtx, r: Rect, fx: &mut Effects) {
        let area = Self::content_area(ctx);
        // The list on the left and the line at the bottom stay where they are.
        let line = if self.message.is_some() { 64.0 } else { 16.0 };
        if r.x < area.x || matches!(self.at(r.center_x(), r.center_y()), Some(StoreHit::KeepPreview | StoreHit::RevertPreview)) {
            return;
        }
        let was = self.scroll.offset_y;
        if r.y < area.y + 8.0 || r.h > area.h {
            self.scroll.jump_y(was + r.y - area.y - 16.0);
        } else if r.bottom() > area.bottom() - line {
            self.scroll.jump_y(was + r.bottom() - area.bottom() + line);
        }
        if self.scroll.offset_y != was {
            fx.push(Effect::Redraw);
        }
    }
}

impl AetherApp for StoreApp {
    fn on_event(&mut self, ctx: &WindowCtx, ev: UiEvent, fx: &mut Effects) {
        if !self.started {
            self.start(ctx.hwnd, fx);
        }
        match ev {
            UiEvent::PointerMove { x, y, .. } => self.mouse_to(ctx, x, y, fx),
            UiEvent::PointerLeave => {
                self.mouse = (-1.0, -1.0);
                if self.hot.take().is_some() {
                    fx.push(Effect::Redraw);
                }
            }
            UiEvent::PointerDown { x, y, btn: MouseBtn::Left, .. } => self.press(ctx, x, y, fx),
            UiEvent::PointerUp { btn: MouseBtn::Left, .. } => {
                if self.scroll.on_pointer_up() {
                    fx.extend([Effect::Capture(false), Effect::Animate(true)]);
                }
            }
            UiEvent::Wheel { delta, .. } => {
                // The frame would pull the page back to where it is.
                walk::leave(ctx.hwnd);
                if !self.menu.open && self.scroll.wheel_y(-delta * 96.0) {
                    fx.push(Effect::Animate(true));
                }
            }
            UiEvent::KeyDown { vk, ctrl, .. } => self.key(ctx, vk, ctrl, fx),
            UiEvent::Walked(r) if !self.menu.open => self.show_place(ctx, r, fx),
            UiEvent::FieldChanged(SEARCH) => {
                self.query = field::text(SEARCH);
                self.turn(None);
                fx.push(Effect::Redraw);
            }
            UiEvent::FieldEntered(SEARCH) => {
                self.typing = true;
                fx.push(Effect::Redraw);
            }
            UiEvent::Tick(dt) => fx.extend([Effect::Animate(self.scroll.step(dt)), Effect::Redraw]),
            UiEvent::Later => {
                (self.message, self.trying) = (None, None);
                fx.push(Effect::Redraw);
            }
            UiEvent::WorkerWake(NEWS) => {
                self.hear_news();
                fx.push(Effect::Redraw);
            }
            UiEvent::Resize(_) | UiEvent::ThemeChanged => fx.push(Effect::Redraw),
            _ => {}
        }
    }

    fn on_paint(&mut self, dc: &DrawCtx, ctx: &WindowCtx) {
        let th = &ctx.theme;
        dc.draw_indigo_mica_bg(Rect::new(0.0, 0.0, ctx.size.w, ctx.size.h), th);
        let mouse = if self.menu.open { (-1.0, -1.0) } else { self.mouse };
        let mut p = Page::new(dc, th, mouse);
        side::draw_sidebar(&mut p, ctx.size, self.nav, self.typing, self.installed.len(), self.sync);

        let area = Self::content_area(ctx);
        let shelf = Shelf { packs: &self.packs, installed: &self.installed, saved: &self.saved };
        let from = self.scroll.offset_y;
        let mut high = area.h;
        dc.clipped(area, || {
            high = match self.open {
                Some(i) => draw_detail_page(&mut p, area, from, &shelf, i, self.revoked.is_revoked(&self.packs[i].id, None), self.slide),
                None => draw_discover_page(&mut p, area, from, &shelf, self.nav, self.filter, &self.shown()),
            };
        });
        if let Some(text) = &self.message {
            side::draw_message(&mut p, area, text, self.trying.is_some());
        }
        self.hits = p.hits;
        self.scroll.set_bounds(area, high);
        self.scroll.draw(dc, th, None);
        self.menu.draw(dc, th, ctx.size.w, ctx.size.h);
        self.hot = if self.menu.open { None } else { self.at(self.mouse.0, self.mouse.1) };
    }

    fn fields(&self, ctx: &WindowCtx) -> Vec<Field> {
        vec![side::search_field(&ctx.theme, &self.query)]
    }

    fn walks(&self) -> bool {
        true
    }

    fn spoken(&self, ctx: &WindowCtx) -> Vec<Item> {
        if self.menu.open {
            return page::menu_places(&self.menu, ctx.size);
        }
        page::spoken(&self.hits)
    }
}

fn main() {
    aether_core::crash::install_crash_hook("aetherstore");
    let mut cfg = WindowConfig::new("AetherRSStoreV2Class", "AetherRS Store");
    cfg.persist_key = Some("StoreWindow".into());
    cfg.width = 1160;
    cfg.height = 760;
    cfg.min_width = 760;
    cfg.min_height = 560;
    let _ = run_window(cfg, StoreApp::new());
}
