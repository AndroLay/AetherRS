//! Dev-only mini-Storybook sandbox for `crates/aether-ui` (0 KB in release builds).
//!
//! Launches in ~2 seconds without touching `aethershell` or a VM, showcasing every core widget:
//! borderless indigo-Mica `AetherWindow`, `Sidebar`, `SearchBox`, `Button` variants, `Pill`,
//! `Card`, `Slider`, `Stepper`, `Toggle`, `ScrollArea` (with scrubber pill), `IconId`, and `GlassMenu`.

#![windows_subsystem = "windows"]

use aether_ui::widgets::{
    draw_button, draw_card, draw_pill, draw_search_box, draw_sidebar_item, draw_slider,
    draw_stepper, draw_toggle,
};
use aether_ui::{
    run_window, AetherApp, ButtonKind, CursorKind, DrawCtx, Effect, FocusState, FontSpec,
    GlassMenu, IconId, MenuEntry, MouseBtn, Rect, ScrollArea, ScrollMode, SearchBoxState,
    SidebarItem, SliderState, StepperState, ThemeTokens, UiEvent, WindowConfig, WindowCtx,
};

struct DemoApp {
    custom_theme: Option<ThemeTokens>,
    dark_override: bool,
    accent_idx: usize,
    active_nav: u32,
    search: SearchBoxState,
    scroll: ScrollArea,
    slider: SliderState,
    stepper: StepperState,
    toggle_on: bool,
    menu: GlassMenu,
    focus: FocusState,
    hover: (f32, f32),
    nav_items: Vec<SidebarItem>,
}

const ACCENTS: &[(&str, (u8, u8, u8))] = &[
    ("Indigo", (124, 116, 248)),
    ("Emerald", (52, 211, 153)),
    ("Coral", (248, 113, 113)),
    ("Amber", (245, 180, 65)),
    ("Sky", (56, 189, 248)),
];

impl DemoApp {
    fn new() -> Self {
        Self {
            custom_theme: None,
            dark_override: true,
            accent_idx: 0,
            active_nav: 0,
            search: SearchBoxState::default(),
            scroll: ScrollArea::new(ScrollMode::WithScrubberLabel),
            slider: SliderState::new(0.0, 100.0, 68.0),
            stepper: StepperState::new(100, 50, 200, 10),
            toggle_on: true,
            menu: GlassMenu::default(),
            focus: FocusState { index: None, count: 4 },
            hover: (-1.0, -1.0),
            nav_items: vec![
                SidebarItem { id: 0, label: "Overview".into(), icon: IconId::Discover, badge: None },
                SidebarItem { id: 1, label: "Controls".into(), icon: IconId::Sliders, badge: Some("10".into()) },
                SidebarItem { id: 2, label: "Icons".into(), icon: IconId::Sparkles, badge: Some("52".into()) },
                SidebarItem { id: 3, label: "ScrollArea".into(), icon: IconId::Grid, badge: Some("3".into()) },
            ],
        }
    }

    fn theme(&self, ctx: &WindowCtx) -> ThemeTokens {
        self.custom_theme.unwrap_or(ctx.theme)
    }

    fn rebuild_theme(&mut self) {
        let rgb = ACCENTS[self.accent_idx].1;
        self.custom_theme = Some(ThemeTokens::from_mode_and_accent(self.dark_override, rgb));
    }

    fn sidebar_w() -> f32 {
        228.0
    }

    fn content_rect(ctx: &WindowCtx) -> Rect {
        Rect::new(Self::sidebar_w(), 38.0, (ctx.size.w - Self::sidebar_w()).max(200.0), (ctx.size.h - 38.0).max(200.0))
    }
}

impl AetherApp for DemoApp {
    fn on_event(&mut self, ctx: &WindowCtx, ev: UiEvent, effects: &mut Vec<Effect>) {
        let content = Self::content_rect(ctx);
        self.scroll.set_bounds(content, 1180.0);

        match ev {
            UiEvent::PointerMove { x, y, shift, .. } => {
                self.hover = (x, y);
                if self.menu.open {
                    self.menu.hovered_index = self.menu.hit_test(x, y, ctx.size.w, ctx.size.h).map(|(i, _)| i);
                    effects.push(Effect::Redraw);
                    return;
                }
                if self.slider.dragging {
                    let sr = Rect::new(content.x + 28.0, content.y + 340.0 - self.scroll.offset_y, 260.0, 28.0);
                    self.slider.set_from_x(sr, x, shift);
                    effects.push(Effect::Redraw);
                    return;
                }
                if self.scroll.on_pointer_move(x, y) {
                    effects.push(Effect::Animate(true));
                    effects.push(Effect::Redraw);
                }
                let search_r = Rect::new(16.0, 68.0, Self::sidebar_w() - 32.0, 32.0);
                effects.push(Effect::SetCursor(if search_r.contains(x, y) {
                    CursorKind::Beam
                } else {
                    CursorKind::Arrow
                }));
                effects.push(Effect::Redraw);
            }
            UiEvent::PointerDown { x, y, btn: MouseBtn::Left, shift, .. } => {
                if self.menu.open {
                    if let Some((_, id)) = self.menu.hit_test(x, y, ctx.size.w, ctx.size.h) {
                        if id == 1 {
                            self.dark_override = !self.dark_override;
                            self.rebuild_theme();
                        } else if id == 2 {
                            self.toggle_on = !self.toggle_on;
                        }
                    }
                    self.menu.close();
                    effects.push(Effect::Redraw);
                    return;
                }
                let search_r = Rect::new(16.0, 68.0, Self::sidebar_w() - 32.0, 32.0);
                self.search.focused = search_r.contains(x, y);

                if self.scroll.on_pointer_down(x, y) {
                    effects.push(Effect::Capture(true));
                    effects.push(Effect::Animate(true));
                    effects.push(Effect::Redraw);
                    return;
                }

                // Sidebar nav clicks
                for (i, item) in self.nav_items.iter().enumerate() {
                    let r = Rect::new(12.0, 114.0 + i as f32 * 38.0, Self::sidebar_w() - 24.0, 34.0);
                    if r.contains(x, y) {
                        self.active_nav = item.id;
                        effects.push(Effect::Redraw);
                        return;
                    }
                }

                // Theme mode button + accent pills
                let y0 = content.y + 18.0 - self.scroll.offset_y;
                let mode_btn = Rect::new(content.x + 28.0, y0 + 58.0, 148.0, 34.0);
                if mode_btn.contains(x, y) {
                    self.dark_override = !self.dark_override;
                    self.rebuild_theme();
                    effects.push(Effect::Redraw);
                    return;
                }
                for (i, _) in ACCENTS.iter().enumerate() {
                    let pr = Rect::new(content.x + 190.0 + i as f32 * 82.0, y0 + 61.0, 74.0, 28.0);
                    if pr.contains(x, y) {
                        self.accent_idx = i;
                        self.rebuild_theme();
                        effects.push(Effect::Redraw);
                        return;
                    }
                }

                // Slider, Stepper, Toggle
                let sr = Rect::new(content.x + 28.0, content.y + 340.0 - self.scroll.offset_y, 260.0, 28.0);
                if sr.contains(x, y) {
                    self.slider.dragging = true;
                    self.slider.set_from_x(sr, x, shift);
                    effects.push(Effect::Capture(true));
                    effects.push(Effect::Redraw);
                    return;
                }
                let step_r = Rect::new(content.x + 312.0, content.y + 338.0 - self.scroll.offset_y, 130.0, 32.0);
                if step_r.contains(x, y) {
                    if x < step_r.x + 32.0 {
                        self.stepper.dec();
                    } else if x > step_r.right() - 32.0 {
                        self.stepper.inc();
                    }
                    effects.push(Effect::Redraw);
                    return;
                }
                let tog_r = Rect::new(content.x + 470.0, content.y + 338.0 - self.scroll.offset_y, 50.0, 32.0);
                if tog_r.contains(x, y) {
                    self.toggle_on = !self.toggle_on;
                    effects.push(Effect::Redraw);
                }
            }
            UiEvent::PointerUp { btn: MouseBtn::Left, .. } => {
                if self.slider.dragging {
                    self.slider.dragging = false;
                    effects.push(Effect::Capture(false));
                }
                if self.scroll.on_pointer_up() {
                    effects.push(Effect::Capture(false));
                    effects.push(Effect::Animate(true));
                    effects.push(Effect::Redraw);
                }
            }
            UiEvent::PointerUp { x, y, btn: MouseBtn::Right } => {
                self.menu.show(
                    x,
                    y,
                    vec![
                        MenuEntry::Action {
                            id: 1,
                            label: "Switch Dark / Light".into(),
                            shortcut: Some("Ctrl+T".into()),
                            icon: Some(IconId::Sun),
                            checked: false,
                            has_submenu: false,
                        },
                        MenuEntry::Action {
                            id: 2,
                            label: "Hardware GPU Active".into(),
                            shortcut: None,
                            icon: None,
                            checked: self.toggle_on,
                            has_submenu: false,
                        },
                        MenuEntry::Separator,
                        MenuEntry::Action {
                            id: 3,
                            label: "ScrollArea Modes".into(),
                            shortcut: None,
                            icon: Some(IconId::Sliders),
                            checked: false,
                            has_submenu: true,
                        },
                    ],
                );
                effects.push(Effect::Redraw);
            }
            UiEvent::DoubleClick { x, y } => {
                let sr = Rect::new(content.x + 28.0, content.y + 340.0 - self.scroll.offset_y, 260.0, 28.0);
                if sr.contains(x, y) {
                    self.slider.reset();
                    effects.push(Effect::Redraw);
                }
            }
            UiEvent::Wheel { x, y, delta, shift, .. } => {
                let sr = Rect::new(content.x + 28.0, content.y + 340.0 - self.scroll.offset_y, 260.0, 28.0);
                if sr.contains(x, y) {
                    self.slider.on_wheel(delta, shift);
                    effects.push(Effect::Redraw);
                } else if self.scroll.wheel_y(-delta * 92.0) {
                    effects.push(Effect::Animate(true));
                    effects.push(Effect::Redraw);
                }
            }
            UiEvent::Char(c) => {
                if self.search.on_char(c) {
                    effects.push(Effect::Redraw);
                }
            }
            UiEvent::KeyDown { vk: 0x09, shift, .. } => {
                if shift { self.focus.prev(); } else { self.focus.next(); }
                effects.push(Effect::Redraw);
            }
            UiEvent::Tick(dt) => {
                let still_going = self.scroll.step(dt);
                effects.push(Effect::Animate(still_going));
                effects.push(Effect::Redraw);
            }
            UiEvent::ThemeChanged => {
                self.custom_theme = None;
                effects.push(Effect::Redraw);
            }
            _ => {}
        }
    }

    fn on_paint(&mut self, dc: &DrawCtx, ctx: &WindowCtx) {
        let th = self.theme(ctx);
        let full = Rect::new(0.0, 0.0, ctx.size.w, ctx.size.h);
        dc.draw_indigo_mica_bg(full, &th);

        // Sidebar
        let sb = Rect::new(0.0, 0.0, Self::sidebar_w(), ctx.size.h);
        dc.fill_rect(sb, th.sidebar_bg);
        dc.draw_line(sb.right(), 0.0, sb.right(), ctx.size.h, th.sidebar_border, 1.0);
        dc.draw_icon(IconId::Sparkles, Rect::new(18.0, 18.0, 22.0, 22.0), th.accent);
        dc.draw_text("aether-ui Sandbox", Rect::new(46.0, 14.0, 170.0, 22.0), FontSpec::body_semi(), th.text_primary);
        dc.draw_text(
            concat!("v", env!("CARGO_PKG_VERSION"), " · Dev Only"),
            Rect::new(46.0, 34.0, 160.0, 18.0),
            FontSpec::small(),
            th.text_muted,
        );
        draw_search_box(dc, &th, Rect::new(16.0, 68.0, sb.w - 32.0, 32.0), &self.search, "Filter widgets...");
        for (i, item) in self.nav_items.iter().enumerate() {
            let r = Rect::new(12.0, 114.0 + i as f32 * 38.0, sb.w - 24.0, 34.0);
            draw_sidebar_item(dc, &th, r, item, self.active_nav == item.id, r.contains(self.hover.0, self.hover.1));
        }

        // Scrollable content area
        let content = Self::content_rect(ctx);
        self.scroll.set_bounds(content, 1180.0);
        dc.clipped(content, || {
            let y0 = content.y + 18.0 - self.scroll.offset_y;
            let x0 = content.x + 28.0;
            dc.draw_text("AetherRS Unified Direct2D Widget Kit", Rect::new(x0, y0, 560.0, 32.0), FontSpec::hero(), th.text_primary);
            dc.draw_text(
                "Right-click anywhere for GlassMenu · Drag scrollbar for Scrubber Pill · Wheel/Shift/Double-click Slider",
                Rect::new(x0, y0 + 30.0, 740.0, 20.0),
                FontSpec::small(),
                th.text_secondary,
            );

            let mode_btn = Rect::new(x0, y0 + 58.0, 148.0, 34.0);
            draw_button(
                dc,
                &th,
                mode_btn,
                if th.dark { "Switch Light" } else { "Switch Dark" },
                Some(if th.dark { IconId::Sun } else { IconId::Moon }),
                ButtonKind::Primary,
                mode_btn.contains(self.hover.0, self.hover.1),
                false,
                self.focus.is_focused(0),
            );
            for (i, (name, _)) in ACCENTS.iter().enumerate() {
                let pr = Rect::new(x0 + 162.0 + i as f32 * 82.0, y0 + 61.0, 74.0, 28.0);
                draw_pill(dc, &th, pr, name, None, self.accent_idx == i, pr.contains(self.hover.0, self.hover.1));
            }

            // Button hierarchy card
            let card1 = Rect::new(x0, y0 + 112.0, (content.w - 56.0).max(320.0), 170.0);
            draw_card(dc, &th, card1, card1.contains(self.hover.0, self.hover.1), false);
            dc.draw_text("Button Hierarchy & Glass Cards", Rect::new(card1.x + 18.0, card1.y + 14.0, 300.0, 24.0), FontSpec::heading(), th.text_primary);
            for (idx, (lbl, kind, ic)) in [
                ("Install & Apply", ButtonKind::Primary, Some(IconId::Download)),
                ("Live Preview", ButtonKind::Secondary, Some(IconId::Eye)),
                ("Edit Desktop", ButtonKind::Ghost, Some(IconId::Edit)),
                ("← Library", ButtonKind::Translucent, Some(IconId::Back)),
                ("Delete", ButtonKind::Danger, Some(IconId::Trash)),
            ]
            .into_iter()
            .enumerate()
            {
                let br = Rect::new(card1.x + 18.0 + idx as f32 * 136.0, card1.y + 56.0, 126.0, 36.0);
                draw_button(dc, &th, br, lbl, ic, kind, br.contains(self.hover.0, self.hover.1), false, self.focus.is_focused(idx + 1));
            }

            // Interactive Slider, Stepper, Toggle
            let sr = Rect::new(x0, content.y + 340.0 - self.scroll.offset_y, 260.0, 28.0);
            dc.draw_text(&format!("Filter Intensity: {:.0}%", self.slider.value), Rect::new(x0, sr.y - 22.0, 220.0, 20.0), FontSpec::small(), th.text_secondary);
            draw_slider(dc, &th, sr, &self.slider, sr.contains(self.hover.0, self.hover.1));
            let step_r = Rect::new(x0 + 284.0, sr.y - 2.0, 130.0, 32.0);
            draw_stepper(dc, &th, step_r, &self.stepper, "%");
            let tog_r = Rect::new(x0 + 442.0, sr.y - 2.0, 50.0, 32.0);
            draw_toggle(dc, &th, tog_r, self.toggle_on, tog_r.contains(self.hover.0, self.hover.1));

            // Vector Icon Gallery (showcases crisp DPI-independent IconId catalog)
            let icon_y = y0 + 410.0;
            dc.draw_text("Centralized Vector IconId Catalog", Rect::new(x0, icon_y, 340.0, 24.0), FontSpec::heading(), th.text_primary);
            let icons = [
                IconId::Search, IconId::Discover, IconId::Palette, IconId::Sparkles, IconId::Cursor,
                IconId::Grid, IconId::Notch, IconId::Users, IconId::Settings, IconId::Heart,
                IconId::HeartFilled, IconId::Folder, IconId::Photo, IconId::Video, IconId::Music,
                IconId::Clock, IconId::Copy, IconId::Edit, IconId::Crop, IconId::Sliders,
                IconId::Filter, IconId::Trash, IconId::Info, IconId::Download, IconId::Play,
                IconId::Pause, IconId::Prev, IconId::Next, IconId::Shuffle, IconId::Repeat,
                IconId::Volume, IconId::VolumeMute, IconId::Queue, IconId::Fullscreen, IconId::Pin,
                IconId::Ocr, IconId::Wallpaper, IconId::Subtitles, IconId::ShieldCheck, IconId::Bookmark,
            ];
            for (i, ic) in icons.into_iter().enumerate() {
                let col = i % 10;
                let row = i / 10;
                let cell = Rect::new(x0 + col as f32 * 56.0, icon_y + 34.0 + row as f32 * 56.0, 48.0, 48.0);
                draw_card(dc, &th, cell, cell.contains(self.hover.0, self.hover.1), false);
                dc.draw_icon(ic, Rect::new(cell.center_x() - 10.0, cell.center_y() - 10.0, 20.0, 20.0), th.text_primary);
            }
        });

        let month = format!("Section {} / 4", (self.scroll.progress_y() * 3.0).round() as u32 + 1);
        self.scroll.draw(dc, &th, Some(&month));
        self.menu.draw(dc, &th, ctx.size.w, ctx.size.h);
    }
}

fn main() {
    let mut cfg = WindowConfig::new("AetherUIDemoClass", "AetherRS UI Sandbox");
    cfg.width = 1120;
    cfg.height = 720;
    let _ = run_window(cfg, DemoApp::new());
}
