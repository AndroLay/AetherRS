//! The app's state: tabs, settings, search, geometry and caches. The logic of each area is in its own module: tabs
//! (tabs and files), ops (edit commands), input (keyboard and mouse), paint (drawing), flow (dialogs), wnd (window
//! procedure).
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MESSAGEBOX_STYLE};

use crate::notepad::chrome::{self, Geo};
use crate::notepad::config::{self, Config};
use crate::notepad::doc::Doc;
use aether_text::find::Find;
use crate::notepad::gfx::{px, Fonts, Hit, R};
use crate::notepad::preview::{Layout, Widths};
use crate::notepad::recent;
use crate::notepad::store::Origin;
use crate::notepad::theme::Theme;
use crate::notepad::win::{self, wide};

/// Autosave timer: waits until typing pauses.
pub const TIMER_AUTOSAVE: usize = 1;
/// Timer of the blinking caret.
pub const TIMER_CARET: usize = 2;
/// Blink interval (ms).
pub const CARET_MS: u32 = 530;

/// Actions put off until `App` is no longer borrowed. Dialogs and menus pump messages themselves.
pub enum Next {
    None,
    /// Menu or button command (IDs 1001..1018).
    Cmd(u32),
    /// Popup menu below menu button `k`.
    Menu(u8),
    /// Close a tab (asks when needed).
    CloseTab(usize),
    /// Tear off a tab LIVE during WM_MOUSEMOVE into a new window following the cursor in Detached mode.
    DetachTab { idx: usize, grab_x: i32, grab_y: i32, sx: i32, sy: i32 },
    /// Re-attach a dragged tab LIVE during WM_MOUSEMOVE into another Notepad window's tab bar.
    AttachTab { idx: usize, target: HWND, grab_x: i32, grab_y: i32, sx: i32, sy: i32 },
    /// Open a file (recent list).
    Open(PathBuf),
    /// Open notepad.ini in its default program.
    OpenConfig,
    /// A system command through WM_SYSCOMMAND (minimize, maximize, restore, close).
    Sys(u32),
}

pub enum Tab {
    Doc(Doc),
}

/// How the document is shown. The mode button goes round: Edit → Preview → Split → Edit.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// Only the editor.
    Edit,
    /// Only the rendered text (reading).
    Preview,
    /// Editor and preview side by side; the preview follows while typing.
    Split,
}

/// Timer of the delayed preview for large documents.
pub const TIMER_PREVIEW: usize = 3;
/// Timer for smooth (~120 ms) neighbor tab slide animation (stopped automatically when settled).
pub const TIMER_TAB_ANIM: usize = 4;

/// 3-phase direct-manipulation tab drag state (Zen Browser / Chrome / Edge style).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TabDragPhase {
    /// Phase 1: dragging horizontally inside the tab bar (1:1 follow + smooth neighbor slide).
    Reorder,
    /// Phase 2 & 3: dragging a live 1-tab detached window 1:1 with cursor, probing other windows to re-attach.
    Detached,
}

#[derive(Clone, Copy)]
pub struct TabDrag {
    pub phase: TabDragPhase,
    /// Horizontal offset from grabbed tab's left edge to pointer at drag start (client px).
    pub grab_x: i32,
    /// Vertical offset from window top edge to pointer at drag start (screen px).
    pub grab_y: i32,
    /// Horizontal offset from window left edge to pointer when moving a Detached 1-tab window.
    pub win_grab_x: i32,
    /// Current client X of the pointer during Reorder for 1:1 floating tab rendering.
    pub cursor_x: i32,
    /// Pointer position at mouse-down to filter tiny accidental jitter (< 4 DIP).
    pub start_x: i32,
    pub start_y: i32,
    pub moved: bool,
    /// Brief hysteresis deadline right after live detach/re-attach to prevent edge flicker.
    pub guard_until: std::time::Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Drag {
    None,
    Select,
    Divider,
    Pad,
    /// The active tab, to another place.
    Tab,
    /// Editor vertical scrollbar thumb.
    VScroll,
    /// Preview vertical scrollbar thumb.
    PScroll,
}

/// Cached preview layout. Key: buffer version, pane width, style generation.
pub struct PCache {
    pub key: (u64, i32, u64),
    pub layout: Layout,
}

pub struct App {
    pub hwnd: HWND,
    /// Data folder (session, backups of Untitled, notepad.ini).
    pub dir: PathBuf,
    pub cfg: Config,
    pub th: Theme,
    pub fonts: Fonts,
    pub widths: Widths,
    pub pcache: Option<PCache>,
    /// Pictures of the preview that are on the screen.
    pub pics: super::pics::Pics,
    /// Goes up when a font or style changes; part of the `pcache` key.
    pub gen: u64,
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub find: Find,
    /// The keyboard is in the search bar.
    pub pill_focus: bool,
    pub recent: Vec<PathBuf>,
    pub geo: Geo,
    /// Hits from the last paint.
    pub hits: Vec<(R, Hit)>,
    pub hover: Option<Hit>,
    pub drag: Drag,
    /// Active 3-phase live tab drag state (`Some` while holding LMB on a tab).
    pub tab_drag: Option<TabDrag>,
    /// Per-tab horizontal animation offsets (px) for smooth ~120 ms neighbor sliding.
    pub tab_slide: Vec<f32>,
    pub tab_slide_tick: std::time::Instant,
    pub tab_anim_on: bool,
    /// Last painted tab strip left edge (`tx0`) and slot width (`tw`) for exact 1:1 follow math.
    pub tab_strip_x0: i32,
    pub tab_strip_x1: i32,
    pub tab_strip_w: i32,
    /// Last painted editor scrollbar geometry (for thumb/track hit testing and dragging).
    pub scroll_ed: Option<crate::notepad::editor::ScrollBar>,
    /// Last painted preview scrollbar geometry.
    pub scroll_pv: Option<crate::notepad::editor::ScrollBar>,
    /// Pointer Y offset inside the thumb when a scrollbar drag starts.
    pub scroll_grab: i32,
    /// Sub-notch touchpad / wheel scroll accumulator for 1:1 smooth scrolling.
    pub wheel_accum: i32,
    /// After Up or Down: where the caret is, and the x it keeps to.
    pub goal_x: Option<(aether_text::buffer::Pos, i32)>,
    /// The chosen section of Settings.
    pub nav: u8,
    /// The Settings pop-up is open (it is not a tab).
    pub settings_open: bool,
    /// The search box of Settings. Empty = show the active category.
    pub settings_q: String,
    /// Scroll position of the Settings list in physical px.
    pub settings_scroll: i32,
    /// Index of the selected row (for the keyboard) in the list on screen.
    pub settings_sel: usize,
    pub dpi: u32,
    pub caret_on: bool,
    /// The next paint scrolls so that the caret is visible.
    pub follow: bool,
    pub tracking: bool,
    /// A dialog or popup is open: input is refused.
    pub modal: bool,
    /// A UTF-16 high surrogate waiting for its partner (WM_CHAR).
    pub pending: u16,
    /// The last window title that was set.
    pub last_title: String,
    pub view: View,
    /// Focus mode: the editor column is centered and limited in width (Edit mode only).
    pub focus: bool,
    /// Floating overlay (slash, palette, switcher, export). At most one.
    pub overlay: Option<crate::notepad::overlay::Overlay>,
    /// Comparison with the file on disk (Ctrl+D). None = closed.
    pub diff: Option<crate::notepad::diffview::Diff>,
    /// Time of the last preview layout (limits how often it runs for large documents).
    pub pv_last: std::time::Instant,
    /// Zoom of editor and preview in percent (100 = normal). Only for this session.
    pub zoom: u32,
}

/// Zoom limits and step (percent).
pub const ZOOM_MIN: u32 = 30;
pub const ZOOM_MAX: u32 = 500;
pub const ZOOM_STEP: u32 = 10;

impl App {
    pub fn new(cfg: Config, dir: PathBuf) -> App {
        let th = Theme::new(&cfg);
        let view = if cfg.preview_on { View::Split } else { View::Edit };
        App {
            view,
            pv_last: std::time::Instant::now(),
            focus: false,
            overlay: None,
            diff: None,
            zoom: 100,
            hwnd: HWND::default(),
            dir,
            th,
            cfg,
            fonts: Fonts::new(),
            widths: Widths::new(),
            pcache: None,
            pics: Default::default(),
            gen: 0,
            tabs: Vec::new(),
            active: 0,
            find: {
                let o = crate::reg::our_dword("NotepadFind");
                Find { case: o & 1 != 0, word: o & 2 != 0, ..Find::default() }
            },
            pill_focus: false,
            recent: recent::load(),
            geo: Geo::default(),
            hits: Vec::new(),
            hover: None,
            drag: Drag::None,
            tab_drag: None,
            tab_slide: Vec::new(),
            tab_slide_tick: std::time::Instant::now(),
            tab_anim_on: false,
            tab_strip_x0: 128,
            tab_strip_x1: 800,
            tab_strip_w: 160,
            scroll_ed: None,
            scroll_pv: None,
            scroll_grab: 0,
            wheel_accum: 0,
            goal_x: None,
            nav: 0,
            settings_open: false,
            settings_q: String::new(),
            settings_scroll: 0,
            settings_sel: 0,
            dpi: 96,
            caret_on: true,
            follow: true,
            tracking: false,
            modal: false,
            pending: 0,
            last_title: String::new(),
        }
    }

    /// The DPI changed: fonts and caches are made again.
    pub fn set_dpi(&mut self, dpi: u32) {
        if dpi != self.dpi && dpi > 0 {
            self.dpi = dpi;
            self.clear_caches();
            self.relayout();
            self.inval();
        }
    }

    /// The DPI used for the document (editor and preview): screen DPI times zoom. Fonts are made at this size, so
    /// text is sharp at every zoom level.
    pub fn zdpi(&self) -> u32 {
        (self.dpi * self.zoom / 100).max(1)
    }

    /// Ctrl+Plus/Minus/0 and Ctrl+mouse wheel. `step` = +1, -1, or 0 (back to 100%).
    pub fn zoom_by(&mut self, step: i32) {
        let z = if step == 0 {
            100
        } else {
            // Round to a multiple of the step, so that 100% can always be reached again.
            let base = (self.zoom / ZOOM_STEP) as i32 + step;
            (base.max(0) as u32 * ZOOM_STEP).clamp(ZOOM_MIN, ZOOM_MAX)
        };
        if z != self.zoom {
            self.zoom = z;
            self.clear_caches();
            self.follow = true;
            self.inval();
        }
    }

    /// Drops the caches that depend on font, DPI or style.
    fn clear_caches(&mut self) {
        self.fonts.clear();
        self.widths.clear();
        self.pics.clear();
        self.pcache = None;
        self.gen += 1;
    }

    /// Uses new settings. Does nothing when they are the same.
    pub fn apply_cfg(&mut self, cfg: Config) {
        if cfg == self.cfg {
            return;
        }
        self.cfg = cfg;
        self.th = Theme::new(&self.cfg);
        self.clear_caches();
        if !self.hwnd.0.is_null() {
            unsafe { win::frame_style(self.hwnd, self.th.dark) };
        }
        self.relayout();
        self.inval();
    }

    /// Writes one value to notepad.ini and loads it again (used by Settings).
    pub fn set_cfg(&mut self, section: &str, key: &str, value: &str) {
        config::set(section, key, value);
        self.reload();
    }

    /// Reads notepad.ini again. Preview and pane width follow the session.
    pub fn reload(&mut self) {
        let mut cfg = config::load();
        cfg.preview_on = self.cfg.preview_on;
        cfg.split = self.cfg.split;
        self.apply_cfg(cfg);
    }

    /// AetherRS changed its theme or accent color.
    pub fn restyle_auto(&mut self) {
        if self.cfg.theme == config::ThemeKind::Auto {
            self.th = Theme::new(&self.cfg);
            self.gen += 1;
            self.pcache = None;
            self.pics.clear();
            unsafe { win::frame_style(self.hwnd, self.th.dark) };
            self.inval();
        }
    }

    /// Works out the geometry from the client size and what is shown.
    pub fn relayout(&mut self) {
        if self.hwnd.0.is_null() {
            return;
        }
        let (w, h) = unsafe { win::client_size(self.hwnd) };
        let doc = self.is_editor();
        let split = doc && self.view == View::Split;
        self.geo = chrome::layout(w, h, self.dpi, true, self.cfg.show_status, split, self.cfg.split, self.cfg.compact_chrome);
        if doc && self.view == View::Preview {
            self.geo.preview = self.geo.content;
            self.geo.editor = R::default();
        }
        // Focus mode: the editor column is limited in width and centered.
        if doc && self.focus && self.view == View::Edit {
            let ed = self.geo.editor;
            let fw = px(self.dpi, 680).min(ed.w());
            if fw > 0 && fw < ed.w() {
                let l = ed.l + (ed.w() - fw) / 2;
                self.geo.editor = R::new(l, ed.t, l + fw, ed.b);
            }
        }
    }

    /// Ctrl+Shift+F: focus mode on/off.
    pub fn toggle_focus(&mut self) {
        self.focus = !self.focus;
        self.relayout();
        self.inval();
    }

    /// The mode button and Ctrl+Shift+M: Edit → Preview → Split → Edit.
    pub fn toggle_preview(&mut self) {
        self.set_view(match self.view {
            View::Edit => View::Preview,
            View::Preview => View::Split,
            View::Split => View::Edit,
        });
    }

    /// The line number button and the View menu: line numbers on or off.
    pub fn toggle_numbers(&mut self) {
        let v = if self.cfg.line_numbers { "false" } else { "true" };
        self.set_cfg("editor", "line_numbers", v);
    }

    /// View menu: wrap lines, or scroll sideways up to the limit.
    pub fn toggle_wrap(&mut self) {
        let v = if self.cfg.wrap { "false" } else { "true" };
        self.set_cfg("editor", "wrap", v);
        // All visual lines change, so the first segment goes back to the start of its line.
        if let Some(d) = self.doc_mut() {
            d.top_seg = 0;
        }
    }

    pub fn set_view(&mut self, v: View) {
        self.view = v;
        self.cfg.preview_on = v == View::Split;
        if v == View::Preview {
            self.find.close();
            self.pill_focus = false;
        }
        self.follow = true;
        self.relayout();
        self.inval();
    }

    /// The editor is visible and takes typing (not the welcome screen, not Preview mode).
    pub fn editing(&self) -> bool {
        self.is_editor() && self.view != View::Preview
    }

    pub fn is_doc(&self) -> bool {
        matches!(self.tabs.get(self.active), Some(Tab::Doc(_)))
    }

    /// The active tab is an empty Untitled nobody typed in: the welcome screen is shown.
    pub fn is_welcome(&self) -> bool {
        matches!(self.tabs.get(self.active), Some(Tab::Doc(d)) if pristine(d))
    }

    /// The active tab is a document whose editor is visible.
    pub fn is_editor(&self) -> bool {
        self.is_doc() && !self.is_welcome()
    }

    pub fn doc(&self) -> Option<&Doc> {
        match self.tabs.get(self.active) {
            Some(Tab::Doc(d)) => Some(d),
            _ => None,
        }
    }

    pub fn doc_at_mut(&mut self, i: usize) -> Option<&mut Doc> {
        self.tabs.get_mut(i).map(|t| {
            let Tab::Doc(d) = t;
            d
        })
    }

    pub fn doc_at(&self, i: usize) -> Option<&Doc> {
        match self.tabs.get(i) {
            Some(Tab::Doc(d)) => Some(d),
            _ => None,
        }
    }

    pub fn doc_mut(&mut self) -> Option<&mut Doc> {
        match self.tabs.get_mut(self.active) {
            Some(Tab::Doc(d)) => Some(d),
            _ => None,
        }
    }

    /// Index of the tab that has the file `path` open (case is ignored).
    pub fn tab_index(&self, path: &Path) -> Option<usize> {
        let want = fold(path);
        self.tabs.iter().position(|t| match t {
            Tab::Doc(d) => d.file().is_some_and(|f| fold(f) == want),
        })
    }

    /// The tab's label. An unsaved file gets a " •".
    pub fn labels(&self) -> Vec<String> {
        self.tabs
            .iter()
            .map(|t| match t {
                Tab::Doc(d) if d.file().is_some() && d.dirty() => format!("{} •", d.title()),
                Tab::Doc(d) => d.title(),
            })
            .collect()
    }

    /// The window title for the active tab.
    pub fn title_text(&self) -> String {
        match self.tabs.get(self.active) {
            Some(Tab::Doc(d)) => format!("{} - Notepad", d.title()),
            None => "Notepad".to_string(),
        }
    }

    /// Keeps the hit under the pointer. The content area is not highlighted, so that moving the mouse there doesn't
    /// repaint.
    pub fn set_hover(&mut self, h: Option<Hit>) {
        let h = match h {
            Some(Hit::Caption | Hit::Editor | Hit::Preview | Hit::Divider) => None,
            Some(Hit::Find(6 | 7)) => None,
            x => x,
        };
        if h != self.hover {
            self.hover = h;
            self.inval();
        }
    }

    /// Redraws the whole window.
    pub fn inval(&self) {
        if !self.hwnd.0.is_null() {
            let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
        }
    }

    /// Redraws one client rectangle.
    pub fn inval_rect(&self, r: R) {
        if !self.hwnd.0.is_null() {
            let rc = r.rc();
            let _ = unsafe { InvalidateRect(Some(self.hwnd), Some(&rc), false) };
        }
    }

    /// The client point below menu button `k`, for a popup.
    pub fn menu_anchor(&self, k: u8) -> (i32, i32) {
        let r = self
            .hits
            .iter()
            .find(|(_, h)| *h == Hit::Menu(k))
            .map(|(r, _)| *r)
            .unwrap_or_default();
        (r.l, r.b)
    }
}

/// Message box titled "Notepad". Gives the button (IDYES = 6, IDNO = 7).
pub fn message(owner: HWND, text: &str, flags: u32) -> i32 {
    let t = wide(&crate::lang::tr(text));
    let cap = wide("Notepad");
    let owner = (!owner.0.is_null()).then_some(owner);
    unsafe { MessageBoxW(owner, PCWSTR(t.as_ptr()), PCWSTR(cap.as_ptr()), MESSAGEBOX_STYLE(flags)).0 }
}

/// An empty Untitled nobody typed in: shown as the welcome screen and not saved.
pub fn pristine(d: &Doc) -> bool {
    matches!(d.origin, Origin::Untitled(_)) && d.buf.is_empty() && !d.typed
}

/// A document that belongs in the session: a file, or an Untitled with text.
pub fn kept(d: &Doc) -> bool {
    match d.origin {
        Origin::File(_) => true,
        Origin::Untitled(_) => !d.buf.is_empty(),
    }
}

/// Key for comparing paths. Windows ignores case.
pub fn fold(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

/// Absolute path, for the session and the recent list.
pub fn norm(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}
