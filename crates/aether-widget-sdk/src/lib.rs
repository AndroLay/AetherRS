//! AetherRS Desktop Widget SDK (`aether-widget-sdk`).
//!
//! Zero-dependency, renderer-agnostic SDK for building ultra-lightweight native
//! desktop widgets for Windows via AetherRS.
//!
//! Supports two developer workflows with the same declarative UI model:
//! 1. **Native Rust widgets** implementing [`DesktopWidget`] (compiled directly into a host,
//!    zero IPC overhead, ~0% idle CPU).
//! 2. **External / community widgets** published over the local Windows Named Pipe
//!    (`\\.\pipe\aether-widgets`) using [`publish`] / [`remove`] or single-line JSON envelopes
//!    from any language (Rust, Python, PowerShell, Node, Go).
//!
//! Also provides [`WidgetBoard`], a pure, deterministic layout and persistence engine
//! supporting grid snapping, multi-monitor work-area clamping, collision-free auto-placement,
//! layout locking, layout presets, and per-widget visual customization (surface, opacity,
//! corner style, scale, and custom accent override).

#![forbid(unsafe_code)]

use std::io::Write;

pub mod anchor;
pub mod edit;

pub use anchor::Anchor;

/// Local Windows Named Pipe endpoint listened to by the AetherRS desktop widget host.
pub const PIPE_NAME: &str = r"\\.\pipe\aether-widgets";

/// Protocol version carried in every widget IPC envelope (v1 legacy default).
pub const PROTOCOL_VERSION: u32 = 1;
/// Extended v2 protocol version supporting canvas, images, interactive controls, and two-way events (X1/X2).
pub const PROTOCOL_VERSION_V2: u32 = 2;

/// Maximum accepted UTF-8 JSON line size over the Named Pipe for v1 (32 KB).
pub const MAX_IPC_LINE_BYTES: usize = 32 * 1024;
/// Maximum accepted UTF-8 JSON line size over the Named Pipe for v2 (64 KB).
pub const MAX_IPC_LINE_BYTES_V2: usize = 64 * 1024;
/// Maximum drawing primitives per `Canvas` node (X2 safety cap).
pub const MAX_CANVAS_OPS: usize = 64;
/// Maximum choices per `Select` node (X2 safety cap).
pub const MAX_SELECT_OPTIONS: usize = 24;
/// Maximum text length for `Input` node (X2 safety cap; passwords forbidden).
pub const MAX_INPUT_LEN: u16 = 200;

/// Maximum JSON nesting depth allowed by the zero-dependency parser to prevent stack overflow DoS.
pub const MAX_JSON_DEPTH: usize = 16;

/// Maximum declarative UI nodes accepted per widget envelope.
pub const MAX_WIDGET_NODES: usize = 24;

/// Sentinel coordinate indicating that a widget uses automatic placement.
pub const NO_POS: i32 = -0x7FFF_FFFF;

/// Minimum allowed widget scale factor (70%).
pub const MIN_SCALE: f32 = 0.70;

/// Maximum allowed widget scale factor (180%).
pub const MAX_SCALE: f32 = 1.80;

/// High-level widget category for galleries, menus, and filtering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidgetCategory {
    Clock,
    System,
    Calendar,
    Productivity,
    Media,
    Developer,
    Utility,
    Custom,
}

impl WidgetCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Clock => "clock",
            Self::System => "system",
            Self::Calendar => "calendar",
            Self::Productivity => "productivity",
            Self::Media => "media",
            Self::Developer => "developer",
            Self::Utility => "utility",
            Self::Custom => "custom",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "clock" | "time" => Self::Clock,
            "system" | "hardware" | "perf" | "battery" => Self::System,
            "calendar" | "agenda" | "schedule" => Self::Calendar,
            "productivity" | "notes" | "tasks" => Self::Productivity,
            "media" | "music" | "audio" => Self::Media,
            "developer" | "dev" | "git" | "build" | "ai" => Self::Developer,
            "utility" | "shortcuts" | "launcher" => Self::Utility,
            _ => Self::Custom,
        }
    }
}

/// Standard base dimensions (at 100% scale, logical DIPs) for desktop widgets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidgetSize {
    /// Compact square card (`200 x 144` DIPs).
    Small,
    /// Standard horizontal card (`300 x 148` DIPs).
    Medium,
    /// Tall info/agenda card (`300 x 244` DIPs).
    Large,
    /// Wide dashboard strip (`420 x 148` DIPs).
    Wide,
    /// Explicit width and height in logical DIPs (clamped to sane bounds).
    Custom(u16, u16),
}

impl WidgetSize {
    pub fn base_dips(self) -> (u16, u16) {
        match self {
            Self::Small => (200, 144),
            Self::Medium => (300, 148),
            Self::Large => (300, 244),
            Self::Wide => (420, 148),
            Self::Custom(w, h) => (w.clamp(140, 720), h.clamp(80, 640)),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
            Self::Wide => "wide",
            Self::Custom(_, _) => "custom",
        }
    }

    pub fn parse(s: &str) -> Self {
        let t = s.trim().to_ascii_lowercase();
        match t.as_str() {
            "small" | "sm" | "1x1" => Self::Small,
            "large" | "lg" | "2x2" => Self::Large,
            "wide" | "3x1" => Self::Wide,
            _ => {
                if let Some((a, b)) = t.split_once('x') {
                    if let (Ok(w), Ok(h)) = (a.trim().parse::<u16>(), b.trim().parse::<u16>()) {
                        return Self::Custom(w.clamp(140, 720), h.clamp(80, 640));
                    }
                }
                Self::Medium
            }
        }
    }
}

/// Visual backdrop surface of a desktop widget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidgetSurface {
    /// Native Mica/glass translucent surface (default).
    Glass,
    /// Glass subtly tinted with the adaptive wallpaper or custom accent color.
    Tinted,
    /// High-contrast opaque card surface.
    Solid,
    /// Borderless transparent surface — typography floats directly over the wallpaper.
    Transparent,
}

impl WidgetSurface {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Glass => "glass",
            Self::Tinted => "tinted",
            Self::Solid => "solid",
            Self::Transparent => "transparent",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Glass => "Glass (Mica)",
            Self::Tinted => "Accent Tinted",
            Self::Solid => "Solid Card",
            Self::Transparent => "Transparent",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "tinted" | "accent" => Self::Tinted,
            "solid" | "card" | "opaque" => Self::Solid,
            "transparent" | "clear" | "minimal" | "none" => Self::Transparent,
            _ => Self::Glass,
        }
    }
}

/// Corner rounding preset for a desktop widget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidgetCorners {
    /// Crisp architectural corners (`8` DIPs).
    Sharp,
    /// Calm corners of a denser desktop (`14` DIPs).
    Medium,
    /// Balanced modern corners (`18` DIPs, default).
    Rounded,
    /// Soft pill-like corners (`26` DIPs).
    Soft,
}

impl WidgetCorners {
    pub fn radius_dips(self) -> f32 {
        match self {
            Self::Sharp => 8.0,
            Self::Medium => 14.0,
            Self::Rounded => 18.0,
            Self::Soft => 26.0,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sharp => "sharp",
            Self::Medium => "medium",
            Self::Rounded => "rounded",
            Self::Soft => "soft",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Sharp => "Sharp (8 px)",
            Self::Medium => "Medium (14 px)",
            Self::Rounded => "Rounded (18 px)",
            Self::Soft => "Soft (26 px)",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "sharp" | "square" | "small" => Self::Sharp,
            "medium" => Self::Medium,
            "soft" | "pill" | "large" => Self::Soft,
            _ => Self::Rounded,
        }
    }
}

/// Per-widget visual customization options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WidgetStyle {
    /// Backdrop surface style (`Glass`, `Tinted`, `Solid`, `Transparent`).
    pub surface: WidgetSurface,
    /// Overall card opacity percentage (`30..=100`, default `100`).
    pub opacity: u8,
    /// Corner radius style.
    pub corners: WidgetCorners,
    /// Optional custom RGB accent override (`0xRRGGBB`); `None` follows global/wallpaper accent.
    pub accent_rgb: Option<u32>,
    /// Optional custom card background RGB (`0xRRGGBB`).
    pub bg_rgb: Option<u32>,
    /// Optional custom foreground text RGB (`0xRRGGBB`).
    pub text_rgb: Option<u32>,
    /// Optional custom border RGB (`0xRRGGBB`).
    pub border_rgb: Option<u32>,
    /// Relative text size percentage (`80..=130`, default `100`).
    pub font_scale: u8,
    /// Letters of the widget: `0` = the usual ones, `1` = narrow, `2` = all of the same width.
    pub letters: u8,
    /// Show subtle border stroke around the widget card.
    pub border: bool,
    /// Show subtle drop shadow under the widget card.
    pub shadow: bool,
    /// Flip Clock: show live seconds card (off by default so no 1s timer runs).
    pub flip_seconds: bool,
    /// Flip Clock: 24-hour (`true`) vs 12-hour AM/PM (`false`).
    pub flip_24h: bool,
    /// Flip Clock: show date line below the flip cards.
    pub flip_date: bool,
    /// Flip Clock style: `0` = Classic Dark, `1` = Light Card, `2` = Accent Split.
    pub flip_style: u8,
    /// Which design draws the widget: `0` = the usual one. Numbers a widget doesn't have count as `0`.
    pub design: u8,
    /// Designs with room for it: show the weather too.
    pub weather: bool,
    /// Slim player: nothing is shown while no program plays anything.
    pub hide_idle: bool,
}

impl Default for WidgetStyle {
    fn default() -> Self {
        Self {
            surface: WidgetSurface::Glass,
            opacity: 100,
            corners: WidgetCorners::Rounded,
            accent_rgb: None,
            bg_rgb: None,
            text_rgb: None,
            border_rgb: None,
            font_scale: 100,
            letters: 0,
            border: true,
            shadow: true,
            flip_seconds: false,
            flip_24h: true,
            flip_date: true,
            flip_style: 0,
            design: 0,
            weather: false,
            hide_idle: false,
        }
    }
}

impl WidgetStyle {
    /// Names of `letters` in `widgets.ini`.
    pub const LETTERS: [&str; 3] = ["usual", "narrow", "mono"];

    pub fn clamped_opacity(self) -> u8 {
        self.opacity.clamp(30, 100)
    }

    /// Convert `opacity` (`30..=100`) to Win32 layered-window alpha (`76..=255`).
    pub fn window_alpha(self) -> u8 {
        let pct = self.clamped_opacity() as u32;
        ((pct * 255 + 50) / 100).clamp(76, 255) as u8
    }

    pub fn format_accent_hex(rgb: u32) -> String {
        format!("#{:06X}", rgb & 0x00FF_FFFF)
    }

    pub fn parse_accent_hex(s: &str) -> Option<u32> {
        let t = s.trim().trim_start_matches('#');
        if t.len() == 6 {
            u32::from_str_radix(t, 16).ok().map(|v| v & 0x00FF_FFFF)
        } else {
            None
        }
    }
}

/// Static metadata describing a widget type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WidgetManifest {
    pub id: String,
    pub name: String,
    pub description: String,
    pub author: String,
    pub category: WidgetCategory,
    pub default_size: WidgetSize,
    /// Recommended refresh cadence in milliseconds (`0` = purely event-driven).
    pub refresh_ms: u32,
    pub resizable: bool,
}

/// One circular gauge item inside [`WidgetNode::RingRow`].
#[derive(Clone, Debug, PartialEq)]
pub struct RingMetric {
    pub label: String,
    pub value_text: String,
    /// Fill percentage in `0.0..=100.0`.
    pub percent: f32,
    pub accent: bool,
}

/// One clickable action chip or list item inside [`WidgetNode::ActionRow`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionItem {
    /// Action identifier returned to the widget or host on click (e.g. `"open:https://..."` or `"app:taskmgr"`).
    pub action_id: String,
    pub label: String,
    pub subtitle: Option<String>,
    pub accent: bool,
}

/// Safe drawing primitive inside a v2 `WidgetNode::Canvas` (pure data, zero executable code).
#[derive(Clone, Debug, PartialEq)]
pub enum CanvasOp {
    Line { x1: f32, y1: f32, x2: f32, y2: f32, width: f32, accent: bool },
    Rect { x: f32, y: f32, w: f32, h: f32, accent: bool, fill: bool },
    RoundRect { x: f32, y: f32, w: f32, h: f32, r: f32, accent: bool, fill: bool },
    Circle { cx: f32, cy: f32, r: f32, accent: bool, fill: bool },
    Text { x: f32, y: f32, text: String, muted: bool, bold: bool },
}

/// Two-way interaction event sent from AetherRS back to a v2 external widget client (X1/X2).
#[derive(Clone, Debug, PartialEq)]
pub enum WidgetEvent {
    Click { widget: String, control: String },
    Change { widget: String, control: String, value: String },
    Visibility { widget: String, visible: bool },
}

impl WidgetEvent {
    pub fn to_json_line(&self) -> String {
        match self {
            Self::Click { widget, control } => format!(
                r#"{{"v":2,"event":"click","widget":"{}","control":"{}"}}"#,
                json_escape(widget),
                json_escape(control)
            ),
            Self::Change { widget, control, value } => format!(
                r#"{{"v":2,"event":"change","widget":"{}","control":"{}","value":"{}"}}"#,
                json_escape(widget),
                json_escape(control),
                json_escape(value)
            ),
            Self::Visibility { widget, visible } => format!(
                r#"{{"v":2,"event":"visibility","widget":"{}","visible":{}}}"#,
                json_escape(widget),
                if *visible { "true" } else { "false" }
            ),
        }
    }
}

/// Validates a relative asset path inside an add-on package (rejects traversal `..`, drive letters, or absolute paths).
pub fn safe_rel_asset_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim().replace('\\', "/");
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.contains(':')
        || trimmed.split('/').any(|seg| seg == ".." || seg == "." || seg.is_empty())
    {
        return None;
    }
    Some(trimmed)
}

/// Declarative, renderer-agnostic UI building blocks rendered natively by AetherRS in Direct2D.
#[derive(Clone, Debug, PartialEq)]
pub enum WidgetNode {
    /// Top header row with title, optional muted subtitle, and optional badge pill.
    Header {
        title: String,
        subtitle: Option<String>,
        badge: Option<String>,
    },
    /// Large hero value (e.g., digital clock, battery %, countdown) with an optional caption below.
    BigStat {
        value: String,
        label: Option<String>,
        accent: bool,
    },
    /// Single-line or wrapped body text.
    Text {
        text: String,
        muted: bool,
        bold: bool,
    },
    /// Row of 1–4 circular ring gauges (e.g., CPU / RAM / GPU).
    RingRow {
        items: Vec<RingMetric>,
    },
    /// Horizontal progress bar with label and right-aligned value text.
    ProgressBar {
        label: String,
        value_text: String,
        percent: f32,
        accent: bool,
    },
    /// Compact two-column key/value table.
    KeyValueList {
        rows: Vec<(String, String)>,
    },
    /// Clickable row of buttons or agenda/shortcut items.
    ActionRow {
        items: Vec<ActionItem>,
        /// When `true`, renders items stacked vertically as interactive rows; when `false`, as side-by-side chips.
        vertical: bool,
    },
    /// Thin hairline separator.
    Divider,
    /// Empty vertical spacing in logical DIPs.
    Spacer {
        height: u16,
    },
    /// v2: Declarative vector drawing canvas (max 64 ops, clamped to 720x640, zero executable code).
    Canvas {
        w: u16,
        h: u16,
        ops: Vec<CanvasOp>,
    },
    /// v2: Safe image display (relative package asset or inline PNG, bounded).
    Image {
        asset: Option<String>,
        w: u16,
        h: u16,
        alt: String,
    },
    /// v2: Single-line text input (non-secret, max 200 chars).
    Input {
        id: String,
        placeholder: String,
        value: String,
        max_len: u16,
    },
    /// v2: Boolean toggle switch.
    Toggle {
        id: String,
        label: String,
        checked: bool,
    },
    /// v2: Numeric range slider.
    Slider {
        id: String,
        label: String,
        min: f32,
        max: f32,
        value: f32,
        unit: String,
    },
    /// v2: Option selector (max 24 options).
    Select {
        id: String,
        label: String,
        value: String,
        options: Vec<(String, String)>,
    },
}

impl WidgetNode {
    pub fn header(title: impl Into<String>, subtitle: Option<&str>, badge: Option<&str>) -> Self {
        Self::Header {
            title: title.into(),
            subtitle: subtitle.map(str::to_string),
            badge: badge.map(str::to_string),
        }
    }

    pub fn big_stat(value: impl Into<String>, label: Option<&str>, accent: bool) -> Self {
        Self::BigStat {
            value: value.into(),
            label: label.map(str::to_string),
            accent,
        }
    }

    pub fn text(text: impl Into<String>, muted: bool, bold: bool) -> Self {
        Self::Text {
            text: text.into(),
            muted,
            bold,
        }
    }

    pub fn progress(
        label: impl Into<String>,
        value_text: impl Into<String>,
        percent: f32,
        accent: bool,
    ) -> Self {
        Self::ProgressBar {
            label: label.into(),
            value_text: value_text.into(),
            percent: percent.clamp(0.0, 100.0),
            accent,
        }
    }
}

/// Complete declarative snapshot of a widget ready to render or publish over IPC.
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetSpec {
    pub id: String,
    pub title: String,
    pub category: WidgetCategory,
    pub size: WidgetSize,
    pub style: Option<WidgetStyle>,
    /// Optional default click action when clicking the card background (e.g. `"open:https://..."`).
    pub click_action: Option<String>,
    pub nodes: Vec<WidgetNode>,
}

impl WidgetSpec {
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: sanitize_id(&id.into()),
            title: title.into(),
            category: WidgetCategory::Custom,
            size: WidgetSize::Medium,
            style: None,
            click_action: None,
            nodes: Vec::new(),
        }
    }

    pub fn category(mut self, category: WidgetCategory) -> Self {
        self.category = category;
        self
    }

    pub fn size(mut self, size: WidgetSize) -> Self {
        self.size = size;
        self
    }

    pub fn style(mut self, style: WidgetStyle) -> Self {
        self.style = Some(style);
        self
    }

    pub fn click_action(mut self, action: impl Into<String>) -> Self {
        self.click_action = Some(action.into());
        self
    }

    pub fn node(mut self, node: WidgetNode) -> Self {
        self.nodes.push(node);
        self
    }
}

/// Read-only live environment snapshot passed to native [`DesktopWidget`] implementations.
#[derive(Clone, Debug, Default)]
pub struct WidgetContext {
    pub time_text: String,
    pub date_text: String,
    pub tz_label: String,
    pub cpu_pct: f32,
    pub ram_pct: f32,
    pub gpu_pct: f32,
    pub battery_pct: Option<u8>,
    pub battery_charging: bool,
    pub battery_detail: String,
    pub dark_mode: bool,
    pub width_dips: f32,
    pub height_dips: f32,
}

/// Result returned by [`DesktopWidget::on_action`] when a user clicks an interactive node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WidgetActionResult {
    None,
    Refresh,
    OpenUri(String),
    LaunchApp(String),
}

/// Trait implemented by native Rust desktop widgets.
pub trait DesktopWidget {
    fn manifest(&self) -> WidgetManifest;
    fn render(&self, ctx: &WidgetContext) -> Vec<WidgetNode>;
    fn on_action(&mut self, _action_id: &str) -> WidgetActionResult {
        WidgetActionResult::None
    }
}

// ============================================================================
// Layout & Persistence Engine (`WidgetBoard`)
// ============================================================================

/// Screen rectangle in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }

    pub const fn width(self) -> i32 {
        self.right - self.left
    }

    pub const fn height(self) -> i32 {
        self.bottom - self.top
    }

    pub const fn intersects(self, other: Rect) -> bool {
        self.left < other.right
            && self.right > other.left
            && self.top < other.bottom
            && self.bottom > other.top
    }
}

/// Persisted state and customization of a single widget on the desktop board.
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetPlacement {
    pub id: String,
    pub enabled: bool,
    /// In pixels, where it stood last. Older versions of AetherRS read only this; `at` comes first.
    pub x: i32,
    pub y: i32,
    /// Where it stands on a screen of any size. None until somebody moves it.
    pub at: Option<Anchor>,
    pub scale: f32,
    /// Card size chosen by the user: 0 = the widget's own, 1 = small, 2 = medium, 3 = large.
    pub size: u8,
    /// Width and height in DIP that a ready-made layout gives it, on a screen of 1440 x 810. None = the size of its kind.
    pub room: Option<(u16, u16)>,
    /// `fit=1`: part of a layout that grows and shrinks with the screen and counts from its edges, not from the bars.
    pub fit: bool,
    pub style: WidgetStyle,
}

impl WidgetPlacement {
    pub fn new(id: impl Into<String>, enabled: bool) -> Self {
        Self {
            id: sanitize_id(&id.into()),
            enabled,
            x: NO_POS,
            y: NO_POS,
            at: None,
            scale: 1.0,
            size: 0,
            room: None,
            fit: false,
            style: WidgetStyle::default(),
        }
    }

    /// Put it at this place in pixels.
    pub fn stand(&mut self, x: i32, y: i32) {
        (self.x, self.y, self.at) = (x, y, None);
    }

    /// It stands there now, and from here on it keeps to these edges.
    pub fn keep(&mut self, x: i32, y: i32, at: Anchor) {
        (self.x, self.y, self.at) = (x, y, Some(at));
    }

    /// Let AetherRS find a free place for it.
    pub fn unplace(&mut self) {
        self.stand(NO_POS, NO_POS);
    }

    /// Does it only want its place, as in a ready-made layout? Nobody put it there on this screen, so it goes somewhere
    /// else when that place is taken.
    pub fn gives_way(&self) -> bool {
        self.at.is_some() && self.x == NO_POS
    }

    /// Does it grow and shrink with the screen? Only as long as nobody has moved it.
    pub fn is_fitted(&self) -> bool {
        self.fit && self.gives_way()
    }

    /// Does it have a place of its own?
    pub fn is_placed(&self) -> bool {
        self.at.is_some() || self.x != NO_POS && self.y != NO_POS
    }
}

/// Board-wide customization settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoardConfig {
    /// Snap dragged widgets to an invisible alignment grid.
    pub snap_to_grid: bool,
    /// Grid step in pixels (`8..=64`, default `16`).
    pub grid_size: i32,
    /// Lock all widget positions and sizes against accidental dragging.
    pub locked: bool,
}

impl Default for BoardConfig {
    fn default() -> Self {
        Self {
            snap_to_grid: true,
            grid_size: 16,
            locked: false,
        }
    }
}

/// Built-in 1-click desktop widget layout presets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutPreset {
    /// Minimal desktop: Digital Clock + System Monitor.
    Minimal,
    /// Balanced productivity: Digital Clock + Calendar + Upcoming Agenda + Quick Notes.
    Productivity,
    /// Power / developer workspace: System Monitor + Clock + Agenda + Quick Launch + Battery.
    Power,
}

impl LayoutPreset {
    pub fn widget_ids(self) -> &'static [&'static str] {
        match self {
            Self::Minimal => &["clock", "system"],
            Self::Productivity => &["clock", "calendar", "agenda", "notes"],
            Self::Power => &["system", "clock", "agenda", "shortcuts", "battery"],
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Minimal => "Minimal (Clock + System)",
            Self::Productivity => "Productivity (Clock + Calendar + Agenda + Notes)",
            Self::Power => "Power (System + Clock + Agenda + Launch + Battery)",
        }
    }
}

/// Pure, in-memory desktop widget board managing placements, grid snapping, presets, and INI persistence.
#[derive(Clone, Debug, Default)]
pub struct WidgetBoard {
    pub config: BoardConfig,
    pub items: Vec<WidgetPlacement>,
}

impl WidgetBoard {
    pub fn new() -> Self {
        Self {
            config: BoardConfig::default(),
            items: Vec::new(),
        }
    }

    /// Clamp a scale factor to `[0.70, 1.80]` in whole percents.
    pub fn clamp_scale(sc: f32) -> f32 {
        ((sc * 100.0).round() / 100.0).clamp(MIN_SCALE, MAX_SCALE)
    }

    /// Snap a coordinate `(x, y)` to the nearest grid point when enabled.
    pub fn snap_point(&self, x: i32, y: i32) -> (i32, i32) {
        if !self.config.snap_to_grid {
            return (x, y);
        }
        let g = self.config.grid_size.clamp(8, 64);
        let sx = ((x as f32 / g as f32).round() as i32) * g;
        let sy = ((y as f32 / g as f32).round() as i32) * g;
        (sx, sy)
    }

    /// Clamp a widget rectangle `(x, y, w, h)` to stay fully inside `work_area`.
    pub fn clamp_to_work_area(x: i32, y: i32, w: i32, h: i32, work_area: Rect) -> (i32, i32) {
        let mut nx = x;
        let mut ny = y;
        if nx + w > work_area.right {
            nx = work_area.right - w;
        }
        if ny + h > work_area.bottom {
            ny = work_area.bottom - h;
        }
        if nx < work_area.left {
            nx = work_area.left;
        }
        if ny < work_area.top {
            ny = work_area.top;
        }
        (nx, ny)
    }

    /// Find a clean, non-overlapping desktop position along the right or left columns.
    pub fn auto_place(
        &self,
        w: i32,
        h: i32,
        work_area: Rect,
        occupied: &[Rect],
        margin: i32,
        gap: i32,
    ) -> (i32, i32) {
        self.free_place(w, h, work_area, occupied, margin, gap).unwrap_or_else(|| {
            // Everything is taken: one over the other, each a little further.
            let (m, n) = (margin.max(8), occupied.len() as i32);
            let fx = work_area.right - m - w - (n % 4) * 24;
            let fy = work_area.top + m + (n % 5) * 28;
            Self::clamp_to_work_area(fx, fy, w, h, work_area)
        })
    }

    /// The same, but None when nothing is free.
    pub fn free_place(&self, w: i32, h: i32, work_area: Rect, occupied: &[Rect], margin: i32, gap: i32) -> Option<(i32, i32)> {
        let m = margin.max(8);
        let g = gap.max(8);
        // Right-hand column first, then the left one, then every column in between from right to left.
        let (first, last) = (work_area.left + m, work_area.right - m - w);
        let mut cols = vec![last, first, last - (w + g), first + w + g];
        let mut x = last;
        while x >= first {
            cols.push(x);
            x -= g + 32;
        }
        for &cx in &cols {
            if cx < work_area.left || cx + w > work_area.right {
                continue;
            }
            let mut cy = work_area.top + m;
            while cy + h <= work_area.bottom - m {
                let (sx, sy) = self.snap_point(cx, cy);
                let (fx, fy) = Self::clamp_to_work_area(sx, sy, w, h, work_area);
                let cand = Rect::new(fx, fy, fx + w, fy + h);
                let padded = Rect::new(cand.left - g / 2, cand.top - g / 2, cand.right + g / 2, cand.bottom + g / 2);
                if !occupied.iter().any(|o| o.intersects(padded)) {
                    return Some((fx, fy));
                }
                cy += 16;
            }
        }
        None
    }

    pub fn get(&self, id: &str) -> Option<&WidgetPlacement> {
        self.items.iter().find(|p| p.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut WidgetPlacement> {
        self.items.iter_mut().find(|p| p.id == id)
    }

    pub fn ensure(&mut self, id: &str, default_enabled: bool) -> &mut WidgetPlacement {
        let clean = sanitize_id(id);
        if let Some(pos) = self.items.iter().position(|p| p.id == clean) {
            return &mut self.items[pos];
        }
        self.items.push(WidgetPlacement::new(clean, default_enabled));
        self.items.last_mut().unwrap()
    }

    /// Apply a built-in layout preset, enabling preset widgets and resetting positions for a clean tile.
    pub fn apply_preset(&mut self, preset: LayoutPreset, all_builtin_ids: &[&str]) {
        let wanted = preset.widget_ids();
        for &id in all_builtin_ids {
            let on = wanted.contains(&id);
            let p = self.ensure(id, on);
            p.enabled = on;
            if on {
                p.unplace();
            }
        }
    }

    /// Parse `widgets.ini` text (backward-compatible with legacy `[sistem]` and `[kalender]` sections).
    pub fn parse_ini(text: &str) -> Self {
        let mut board = Self::new();
        let mut section = String::new();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].trim().to_ascii_lowercase();
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if section == "board" {
                match key.as_str() {
                    "snap" | "snap_to_grid" => board.config.snap_to_grid = val != "0" && !val.eq_ignore_ascii_case("false"),
                    "grid" | "grid_size" => {
                        if let Ok(g) = val.parse::<i32>() {
                            board.config.grid_size = g.clamp(8, 64);
                        }
                    }
                    "locked" => board.config.locked = val == "1" || val.eq_ignore_ascii_case("true"),
                    _ => {}
                }
                continue;
            }
            let widget_id = match section.as_str() {
                "sistem" | "system" => Some("system".to_string()),
                "kalender" | "calendar" => Some("calendar".to_string()),
                other => other.strip_prefix("widget:").map(sanitize_id),
            };
            let Some(wid) = widget_id else { continue };
            if wid.is_empty() {
                continue;
            }
            let def_on = wid == "system" || wid == "calendar";
            let p = board.ensure(&wid, def_on);
            match key.as_str() {
                "enabled" => p.enabled = val != "0" && !val.eq_ignore_ascii_case("false"),
                "x" => {
                    if let Ok(x) = val.parse::<i32>() {
                        p.x = x;
                    }
                }
                "y" => {
                    if let Ok(y) = val.parse::<i32>() {
                        p.y = y;
                    }
                }
                "at" => p.at = Anchor::parse(val),
                "fit" => p.fit = val == "1",
                "scale" => {
                    if let Ok(pct) = val.parse::<i32>() {
                        p.scale = Self::clamp_scale(pct as f32 / 100.0);
                    }
                }
                "size" => p.size = ["", "small", "medium", "large"].iter().position(|n| val.eq_ignore_ascii_case(n)).unwrap_or(0) as u8,
                "box" => {
                    let mut n = val.split('x').map(|w| w.trim().parse::<u16>().ok().filter(|n| (24..=1440).contains(n)));
                    p.room = n.next().flatten().zip(n.next().flatten());
                }
                "letters" => p.style.letters = WidgetStyle::LETTERS.iter().position(|n| val.eq_ignore_ascii_case(n)).unwrap_or(0) as u8,
                "surface" => p.style.surface = WidgetSurface::parse(val),
                "opacity" => {
                    if let Ok(op) = val.parse::<u8>() {
                        p.style.opacity = op.clamp(30, 100);
                    }
                }
                "corners" => p.style.corners = WidgetCorners::parse(val),
                "accent" => p.style.accent_rgb = WidgetStyle::parse_accent_hex(val),
                "bg" => p.style.bg_rgb = WidgetStyle::parse_accent_hex(val),
                "text" => p.style.text_rgb = WidgetStyle::parse_accent_hex(val),
                "border_color" => p.style.border_rgb = WidgetStyle::parse_accent_hex(val),
                "font_scale" => {
                    if let Ok(fs) = val.parse::<u8>() {
                        p.style.font_scale = fs.clamp(80, 130);
                    }
                }
                "border" => p.style.border = val != "0" && !val.eq_ignore_ascii_case("false"),
                "shadow" => p.style.shadow = val != "0" && !val.eq_ignore_ascii_case("false"),
                "flip_seconds" => p.style.flip_seconds = val != "0" && !val.eq_ignore_ascii_case("false"),
                "flip_24h" => p.style.flip_24h = val != "0" && !val.eq_ignore_ascii_case("false"),
                "flip_date" => p.style.flip_date = val != "0" && !val.eq_ignore_ascii_case("false"),
                "flip_style" => {
                    if let Ok(fs) = val.parse::<u8>() {
                        p.style.flip_style = fs.min(2);
                    }
                }
                "design" => p.style.design = val.parse::<u8>().unwrap_or(0).min(9),
                "weather" => p.style.weather = val != "0" && !val.eq_ignore_ascii_case("false"),
                "hide_idle" => p.style.hide_idle = val != "0" && !val.eq_ignore_ascii_case("false"),
                _ => {}
            }
        }
        // Normalize partial coordinates.
        for p in &mut board.items {
            if p.x == NO_POS || p.y == NO_POS {
                p.x = NO_POS;
                p.y = NO_POS;
            }
        }
        board
    }

    /// Serialize the board cleanly to `widgets.ini`.
    pub fn format_ini(&self) -> String {
        let mut out = String::with_capacity(512);
        out.push_str("# AetherRS Desktop Widgets Layout & Customization\r\n");
        out.push_str("# Edit positions, scale (70-180), surface (glass/tinted/solid/transparent), opacity (30-100), corners (sharp/medium/rounded/soft), or accent (#RRGGBB).\r\n\r\n");
        out.push_str("[board]\r\n");
        out.push_str(&format!("snap={}\r\n", if self.config.snap_to_grid { 1 } else { 0 }));
        out.push_str(&format!("grid={}\r\n", self.config.grid_size.clamp(8, 64)));
        out.push_str(&format!("locked={}\r\n", if self.config.locked { 1 } else { 0 }));

        for p in &self.items {
            out.push_str(&format!("\r\n[widget:{}]\r\n", p.id));
            out.push_str(&format!("enabled={}\r\n", if p.enabled { 1 } else { 0 }));
            if p.x != NO_POS && p.y != NO_POS {
                out.push_str(&format!("x={}\r\n", p.x));
                out.push_str(&format!("y={}\r\n", p.y));
            }
            if let Some(at) = &p.at {
                out.push_str(&format!("at={at}\r\n"));
            }
            let pct = (Self::clamp_scale(p.scale) * 100.0).round() as i32;
            out.push_str(&format!("scale={}\r\n", pct));
            if let Some(n) = [None, Some("small"), Some("medium"), Some("large")].get(p.size as usize).copied().flatten() {
                out.push_str(&format!("size={n}\r\n"));
            }
            if p.is_fitted() {
                out.push_str("fit=1\r\n");
            }
            if let Some((w, h)) = p.room {
                out.push_str(&format!("box={w}x{h}\r\n"));
            }
            if let Some(name) = WidgetStyle::LETTERS.get(p.style.letters as usize).filter(|_| p.style.letters != 0) {
                out.push_str(&format!("letters={name}\r\n"));
            }
            out.push_str(&format!("surface={}\r\n", p.style.surface.as_str()));
            out.push_str(&format!("opacity={}\r\n", p.style.clamped_opacity()));
            out.push_str(&format!("corners={}\r\n", p.style.corners.as_str()));
            out.push_str(&format!("border={}\r\n", if p.style.border { 1 } else { 0 }));
            if !p.style.shadow {
                out.push_str("shadow=0\r\n");
            }
            if p.style.font_scale != 100 && p.style.font_scale >= 80 {
                out.push_str(&format!("font_scale={}\r\n", p.style.font_scale.clamp(80, 130)));
            }
            if let Some(rgb) = p.style.accent_rgb {
                out.push_str(&format!("accent={}\r\n", WidgetStyle::format_accent_hex(rgb)));
            }
            if let Some(rgb) = p.style.bg_rgb {
                out.push_str(&format!("bg={}\r\n", WidgetStyle::format_accent_hex(rgb)));
            }
            if let Some(rgb) = p.style.text_rgb {
                out.push_str(&format!("text={}\r\n", WidgetStyle::format_accent_hex(rgb)));
            }
            if let Some(rgb) = p.style.border_rgb {
                out.push_str(&format!("border_color={}\r\n", WidgetStyle::format_accent_hex(rgb)));
            }
            if p.style.design != 0 {
                out.push_str(&format!("design={}\r\n", p.style.design));
            }
            if p.style.weather {
                out.push_str("weather=1\r\n");
            }
            if p.style.hide_idle {
                out.push_str("hide_idle=1\r\n");
            }
            if p.id.starts_with("flipclock") {
                out.push_str(&format!("flip_seconds={}\r\n", if p.style.flip_seconds { 1 } else { 0 }));
                out.push_str(&format!("flip_24h={}\r\n", if p.style.flip_24h { 1 } else { 0 }));
                out.push_str(&format!("flip_date={}\r\n", if p.style.flip_date { 1 } else { 0 }));
                out.push_str(&format!("flip_style={}\r\n", p.style.flip_style.min(2)));
            }
        }
        out
    }
}

// ============================================================================
// Named Pipe IPC Protocol (`v1`) — Zero-Dependency JSON Encoder & Decoder
// ============================================================================

/// Wire envelope exchanged over `\\.\pipe\aether-widgets` (single-line UTF-8 JSON).
#[derive(Clone, Debug, PartialEq)]
pub enum WidgetEnvelope {
    Upsert(WidgetSpec),
    Remove { id: String },
    ClearExternal,
}

impl WidgetEnvelope {
    pub fn to_json_line(&self) -> String {
        match self {
            Self::Remove { id } => format!(
                r#"{{"v":{},"op":"remove","id":"{}"}}"#,
                PROTOCOL_VERSION,
                json_escape(id)
            ),
            Self::ClearExternal => format!(r#"{{"v":{},"op":"clear"}}"#, PROTOCOL_VERSION),
            Self::Upsert(spec) => {
                let mut s = String::with_capacity(256);
                let (w, h) = spec.size.base_dips();
                s.push_str(&format!(
                    r#"{{"v":{},"op":"upsert","id":"{}","title":"{}","category":"{}","size":"{}x{}""#,
                    PROTOCOL_VERSION,
                    json_escape(&spec.id),
                    json_escape(&spec.title),
                    spec.category.as_str(),
                    w,
                    h
                ));
                if let Some(st) = spec.style {
                    s.push_str(&format!(
                        r#","surface":"{}","opacity":{},"corners":"{}","border":{}"#,
                        st.surface.as_str(),
                        st.clamped_opacity(),
                        st.corners.as_str(),
                        if st.border { "true" } else { "false" }
                    ));
                    if let Some(rgb) = st.accent_rgb {
                        s.push_str(&format!(r#","accent":"{}""#, WidgetStyle::format_accent_hex(rgb)));
                    }
                }
                if let Some(act) = &spec.click_action {
                    s.push_str(&format!(r#","click_action":"{}""#, json_escape(act)));
                }
                s.push_str(r#","nodes":["#);
                for (i, n) in spec.nodes.iter().enumerate() {
                    if i > 0 {
                        s.push(',');
                    }
                    encode_node(&mut s, n);
                }
                s.push_str("]}");
                s
            }
        }
    }

    pub fn parse_json_line(line: &str) -> Result<Self, String> {
        let trimmed = line.trim();
        if trimmed.len() > MAX_IPC_LINE_BYTES_V2 {
            return Err("payload exceeds 64 KB limit".into());
        }
        let mut p = JsonParser::new(trimmed);
        let root = p.parse_object(0)?;
        let proto_v = root.get_num("v").map(|n| n.round() as u32).unwrap_or(PROTOCOL_VERSION);
        if proto_v <= PROTOCOL_VERSION && trimmed.len() > MAX_IPC_LINE_BYTES {
            return Err("v1 payload exceeds 32 KB limit".into());
        }
        let op = root.get_str("op").unwrap_or("upsert");
        match op {
            "remove" | "dismiss" => {
                let id = root.get_str("id").ok_or("missing 'id'")?;
                Ok(Self::Remove { id: sanitize_id(id) })
            }
            "clear" => Ok(Self::ClearExternal),
            "upsert" => {
                let id = sanitize_id(root.get_str("id").ok_or("missing 'id'")?);
                if id.is_empty() {
                    return Err("empty widget id".into());
                }
                let title = root.get_str("title").unwrap_or(&id).to_string();
                let category = root.get_str("category").map(WidgetCategory::parse).unwrap_or(WidgetCategory::Custom);
                let size = root.get_str("size").map(WidgetSize::parse).unwrap_or(WidgetSize::Medium);
                let style = if root.has_any(&["surface", "opacity", "corners", "accent", "border"]) {
                    let mut st = WidgetStyle::default();
                    if let Some(sf) = root.get_str("surface") {
                        st.surface = WidgetSurface::parse(sf);
                    }
                    if let Some(op) = root.get_num("opacity") {
                        st.opacity = (op.round() as i32).clamp(30, 100) as u8;
                    }
                    if let Some(co) = root.get_str("corners") {
                        st.corners = WidgetCorners::parse(co);
                    }
                    if let Some(ac) = root.get_str("accent") {
                        st.accent_rgb = WidgetStyle::parse_accent_hex(ac);
                    }
                    if let Some(bd) = root.get_bool("border") {
                        st.border = bd;
                    }
                    Some(st)
                } else {
                    None
                };
                let click_action = root.get_str("click_action").map(str::to_string);
                let mut nodes = Vec::new();
                if let Some(arr) = root.get_array("nodes") {
                    for item in arr.iter().take(MAX_WIDGET_NODES) {
                        if let Some(obj) = item.as_object() {
                            if let Some(node) = decode_node(obj) {
                                nodes.push(node);
                            }
                        }
                    }
                }
                Ok(Self::Upsert(WidgetSpec {
                    id,
                    title,
                    category,
                    size,
                    style,
                    click_action,
                    nodes,
                }))
            }
            other => Err(format!("unknown op '{other}'")),
        }
    }
}

/// Publish or update a desktop widget on the running AetherRS shell via `\\.\pipe\aether-widgets`.
pub fn publish(spec: &WidgetSpec) -> std::io::Result<()> {
    send_envelope(&WidgetEnvelope::Upsert(spec.clone()))
}

/// Remove an external desktop widget from the running AetherRS shell.
pub fn remove(id: &str) -> std::io::Result<()> {
    send_envelope(&WidgetEnvelope::Remove { id: sanitize_id(id) })
}

/// Send any raw [`WidgetEnvelope`] to the local Windows Named Pipe (`\\.\pipe\aether-widgets`).
pub fn send_envelope(env: &WidgetEnvelope) -> std::io::Result<()> {
    let mut line = env.to_json_line();
    line.push('\n');
    let mut pipe = std::fs::OpenOptions::new().write(true).open(PIPE_NAME)?;
    pipe.write_all(line.as_bytes())?;
    pipe.flush()
}

/// Sanitize a widget ID into safe `[a-z0-9_-]` lowercase ASCII (max 40 chars).
pub fn sanitize_id(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(40));
    for ch in raw.trim().chars() {
        if out.len() >= 40 {
            break;
        }
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if ch == '-' || ch == '_' || ch == '.' || ch == ' ' {
            if !out.ends_with('-') && !out.is_empty() {
                out.push('-');
            }
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

// ---- Minimal zero-dep JSON serializer & parser ----

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str(r#"\""#),
            '\\' => out.push_str(r#"\\"#),
            '\n' => out.push_str(r#"\n"#),
            '\r' => out.push_str(r#"\r"#),
            '\t' => out.push_str(r#"\t"#),
            c if (c as u32) < 0x20 => out.push_str(&format!(r#"\u{:04x}"#, c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn encode_node(out: &mut String, node: &WidgetNode) {
    match node {
        WidgetNode::Header { title, subtitle, badge } => {
            out.push_str(&format!(r#"{{"type":"header","title":"{}""#, json_escape(title)));
            if let Some(sub) = subtitle {
                out.push_str(&format!(r#","subtitle":"{}""#, json_escape(sub)));
            }
            if let Some(b) = badge {
                out.push_str(&format!(r#","badge":"{}""#, json_escape(b)));
            }
            out.push('}');
        }
        WidgetNode::BigStat { value, label, accent } => {
            out.push_str(&format!(
                r#"{{"type":"big_stat","value":"{}","accent":{}"#,
                json_escape(value),
                if *accent { "true" } else { "false" }
            ));
            if let Some(l) = label {
                out.push_str(&format!(r#","label":"{}""#, json_escape(l)));
            }
            out.push('}');
        }
        WidgetNode::Text { text, muted, bold } => {
            out.push_str(&format!(
                r#"{{"type":"text","text":"{}","muted":{},"bold":{}}}"#,
                json_escape(text),
                if *muted { "true" } else { "false" },
                if *bold { "true" } else { "false" }
            ));
        }
        WidgetNode::RingRow { items } => {
            out.push_str(r#"{"type":"ring_row","items":["#);
            for (i, it) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&format!(
                    r#"{{"label":"{}","value":"{}","percent":{:.1},"accent":{}}}"#,
                    json_escape(&it.label),
                    json_escape(&it.value_text),
                    it.percent.clamp(0.0, 100.0),
                    if it.accent { "true" } else { "false" }
                ));
            }
            out.push_str("]}");
        }
        WidgetNode::ProgressBar { label, value_text, percent, accent } => {
            out.push_str(&format!(
                r#"{{"type":"progress","label":"{}","value":"{}","percent":{:.1},"accent":{}}}"#,
                json_escape(label),
                json_escape(value_text),
                percent.clamp(0.0, 100.0),
                if *accent { "true" } else { "false" }
            ));
        }
        WidgetNode::KeyValueList { rows } => {
            out.push_str(r#"{"type":"kv","rows":["#);
            for (i, (k, v)) in rows.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&format!(r#"{{"k":"{}","v":"{}"}}"#, json_escape(k), json_escape(v)));
            }
            out.push_str("]}");
        }
        WidgetNode::ActionRow { items, vertical } => {
            out.push_str(&format!(
                r#"{{"type":"actions","vertical":{},"items":["#,
                if *vertical { "true" } else { "false" }
            ));
            for (i, it) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&format!(
                    r#"{{"id":"{}","label":"{}","accent":{}"#,
                    json_escape(&it.action_id),
                    json_escape(&it.label),
                    if it.accent { "true" } else { "false" }
                ));
                if let Some(sub) = &it.subtitle {
                    out.push_str(&format!(r#","subtitle":"{}""#, json_escape(sub)));
                }
                out.push('}');
            }
            out.push_str("]}");
        }
        WidgetNode::Divider => out.push_str(r#"{"type":"divider"}"#),
        WidgetNode::Spacer { height } => out.push_str(&format!(r#"{{"type":"spacer","height":{}}}"#, height)),
        WidgetNode::Canvas { w, h, ops } => {
            out.push_str(&format!(r#"{{"type":"canvas","w":{},"h":{},"ops":["#, w, h));
            for (i, op) in ops.iter().take(MAX_CANVAS_OPS).enumerate() {
                if i > 0 {
                    out.push(',');
                }
                match op {
                    CanvasOp::Line { x1, y1, x2, y2, width, accent } => out.push_str(&format!(
                        r#"{{"op":"line","x1":{:.1},"y1":{:.1},"x2":{:.1},"y2":{:.1},"width":{:.1},"accent":{}}}"#,
                        x1, y1, x2, y2, width, accent
                    )),
                    CanvasOp::Rect { x, y, w, h, accent, fill } => out.push_str(&format!(
                        r#"{{"op":"rect","x":{:.1},"y":{:.1},"w":{:.1},"h":{:.1},"accent":{},"fill":{}}}"#,
                        x, y, w, h, accent, fill
                    )),
                    CanvasOp::RoundRect { x, y, w, h, r, accent, fill } => out.push_str(&format!(
                        r#"{{"op":"round_rect","x":{:.1},"y":{:.1},"w":{:.1},"h":{:.1},"r":{:.1},"accent":{},"fill":{}}}"#,
                        x, y, w, h, r, accent, fill
                    )),
                    CanvasOp::Circle { cx, cy, r, accent, fill } => out.push_str(&format!(
                        r#"{{"op":"circle","cx":{:.1},"cy":{:.1},"r":{:.1},"accent":{},"fill":{}}}"#,
                        cx, cy, r, accent, fill
                    )),
                    CanvasOp::Text { x, y, text, muted, bold } => out.push_str(&format!(
                        r#"{{"op":"text","x":{:.1},"y":{:.1},"text":"{}","muted":{},"bold":{}}}"#,
                        x, y, json_escape(text), muted, bold
                    )),
                }
            }
            out.push_str("]}");
        }
        WidgetNode::Image { asset, w, h, alt } => {
            out.push_str(&format!(r#"{{"type":"image","w":{},"h":{},"alt":"{}""#, w, h, json_escape(alt)));
            if let Some(a) = asset {
                out.push_str(&format!(r#","asset":"{}""#, json_escape(a)));
            }
            out.push('}');
        }
        WidgetNode::Input { id, placeholder, value, max_len } => out.push_str(&format!(
            r#"{{"type":"input","id":"{}","placeholder":"{}","value":"{}","max_len":{}}}"#,
            json_escape(id), json_escape(placeholder), json_escape(value), max_len
        )),
        WidgetNode::Toggle { id, label, checked } => out.push_str(&format!(
            r#"{{"type":"toggle","id":"{}","label":"{}","checked":{}}}"#,
            json_escape(id), json_escape(label), checked
        )),
        WidgetNode::Slider { id, label, min, max, value, unit } => out.push_str(&format!(
            r#"{{"type":"slider","id":"{}","label":"{}","min":{:.2},"max":{:.2},"value":{:.2},"unit":"{}"}}"#,
            json_escape(id), json_escape(label), min, max, value, json_escape(unit)
        )),
        WidgetNode::Select { id, label, value, options } => {
            out.push_str(&format!(
                r#"{{"type":"select","id":"{}","label":"{}","value":"{}","options":["#,
                json_escape(id), json_escape(label), json_escape(value)
            ));
            for (i, (oid, olbl)) in options.iter().take(MAX_SELECT_OPTIONS).enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&format!(r#"{{"id":"{}","label":"{}"}}"#, json_escape(oid), json_escape(olbl)));
            }
            out.push_str("]}");
        }
    }
}

fn decode_node(obj: &JsonObj) -> Option<WidgetNode> {
    match obj.get_str("type")? {
        "header" => Some(WidgetNode::Header {
            title: obj.get_str("title").unwrap_or("").to_string(),
            subtitle: obj.get_str("subtitle").map(str::to_string),
            badge: obj.get_str("badge").map(str::to_string),
        }),
        "big_stat" => Some(WidgetNode::BigStat {
            value: obj.get_str("value").unwrap_or("").to_string(),
            label: obj.get_str("label").map(str::to_string),
            accent: obj.get_bool("accent").unwrap_or(false),
        }),
        "text" => Some(WidgetNode::Text {
            text: obj.get_str("text").unwrap_or("").to_string(),
            muted: obj.get_bool("muted").unwrap_or(false),
            bold: obj.get_bool("bold").unwrap_or(false),
        }),
        "ring_row" => {
            let mut items = Vec::new();
            if let Some(arr) = obj.get_array("items") {
                for v in arr.iter().take(4) {
                    if let Some(o) = v.as_object() {
                        items.push(RingMetric {
                            label: o.get_str("label").unwrap_or("").to_string(),
                            value_text: o.get_str("value").unwrap_or("").to_string(),
                            percent: (o.get_num("percent").unwrap_or(0.0) as f32).clamp(0.0, 100.0),
                            accent: o.get_bool("accent").unwrap_or(true),
                        });
                    }
                }
            }
            Some(WidgetNode::RingRow { items })
        }
        "progress" => Some(WidgetNode::ProgressBar {
            label: obj.get_str("label").unwrap_or("").to_string(),
            value_text: obj.get_str("value").unwrap_or("").to_string(),
            percent: (obj.get_num("percent").unwrap_or(0.0) as f32).clamp(0.0, 100.0),
            accent: obj.get_bool("accent").unwrap_or(true),
        }),
        "kv" => {
            let mut rows = Vec::new();
            if let Some(arr) = obj.get_array("rows") {
                for v in arr.iter().take(8) {
                    if let Some(o) = v.as_object() {
                        rows.push((
                            o.get_str("k").unwrap_or("").to_string(),
                            o.get_str("v").unwrap_or("").to_string(),
                        ));
                    }
                }
            }
            Some(WidgetNode::KeyValueList { rows })
        }
        "actions" => {
            let mut items = Vec::new();
            if let Some(arr) = obj.get_array("items") {
                for v in arr.iter().take(6) {
                    if let Some(o) = v.as_object() {
                        items.push(ActionItem {
                            action_id: o.get_str("id").unwrap_or("").to_string(),
                            label: o.get_str("label").unwrap_or("").to_string(),
                            subtitle: o.get_str("subtitle").map(str::to_string),
                            accent: o.get_bool("accent").unwrap_or(false),
                        });
                    }
                }
            }
            Some(WidgetNode::ActionRow {
                items,
                vertical: obj.get_bool("vertical").unwrap_or(false),
            })
        }
        "divider" => Some(WidgetNode::Divider),
        "spacer" => Some(WidgetNode::Spacer {
            height: (obj.get_num("height").unwrap_or(8.0) as u16).clamp(2, 64),
        }),
        "canvas" => {
            let w = (obj.get_num("w").unwrap_or(200.0) as u16).clamp(16, 720);
            let h = (obj.get_num("h").unwrap_or(64.0) as u16).clamp(16, 640);
            let mut ops = Vec::new();
            if let Some(arr) = obj.get_array("ops") {
                for item in arr.iter().take(MAX_CANVAS_OPS) {
                    let Some(o) = item.as_object() else { continue };
                    match o.get_str("op").unwrap_or("") {
                        "line" => ops.push(CanvasOp::Line {
                            x1: o.get_num("x1").unwrap_or(0.0) as f32,
                            y1: o.get_num("y1").unwrap_or(0.0) as f32,
                            x2: o.get_num("x2").unwrap_or(0.0) as f32,
                            y2: o.get_num("y2").unwrap_or(0.0) as f32,
                            width: (o.get_num("width").unwrap_or(1.5) as f32).clamp(0.5, 16.0),
                            accent: o.get_bool("accent").unwrap_or(true),
                        }),
                        "rect" => ops.push(CanvasOp::Rect {
                            x: o.get_num("x").unwrap_or(0.0) as f32,
                            y: o.get_num("y").unwrap_or(0.0) as f32,
                            w: (o.get_num("w").unwrap_or(10.0) as f32).clamp(1.0, 720.0),
                            h: (o.get_num("h").unwrap_or(10.0) as f32).clamp(1.0, 640.0),
                            accent: o.get_bool("accent").unwrap_or(false),
                            fill: o.get_bool("fill").unwrap_or(true),
                        }),
                        "round_rect" => ops.push(CanvasOp::RoundRect {
                            x: o.get_num("x").unwrap_or(0.0) as f32,
                            y: o.get_num("y").unwrap_or(0.0) as f32,
                            w: (o.get_num("w").unwrap_or(10.0) as f32).clamp(1.0, 720.0),
                            h: (o.get_num("h").unwrap_or(10.0) as f32).clamp(1.0, 640.0),
                            r: (o.get_num("r").unwrap_or(4.0) as f32).clamp(0.0, 64.0),
                            accent: o.get_bool("accent").unwrap_or(false),
                            fill: o.get_bool("fill").unwrap_or(true),
                        }),
                        "circle" => ops.push(CanvasOp::Circle {
                            cx: o.get_num("cx").unwrap_or(0.0) as f32,
                            cy: o.get_num("cy").unwrap_or(0.0) as f32,
                            r: (o.get_num("r").unwrap_or(6.0) as f32).clamp(1.0, 320.0),
                            accent: o.get_bool("accent").unwrap_or(true),
                            fill: o.get_bool("fill").unwrap_or(true),
                        }),
                        "text" => ops.push(CanvasOp::Text {
                            x: o.get_num("x").unwrap_or(0.0) as f32,
                            y: o.get_num("y").unwrap_or(0.0) as f32,
                            text: o.get_str("text").unwrap_or("").chars().take(120).collect(),
                            muted: o.get_bool("muted").unwrap_or(false),
                            bold: o.get_bool("bold").unwrap_or(false),
                        }),
                        _ => {}
                    }
                }
            }
            Some(WidgetNode::Canvas { w, h, ops })
        }
        "image" => {
            let asset = obj.get_str("asset").and_then(safe_rel_asset_path);
            Some(WidgetNode::Image {
                asset,
                w: (obj.get_num("w").unwrap_or(64.0) as u16).clamp(16, 720),
                h: (obj.get_num("h").unwrap_or(48.0) as u16).clamp(16, 640),
                alt: obj.get_str("alt").unwrap_or("").chars().take(120).collect(),
            })
        }
        "input" => {
            // Password/secret inputs are forbidden by X1 spec.
            if obj.get_bool("password").unwrap_or(false) {
                return None;
            }
            let max_len = (obj.get_num("max_len").unwrap_or(120.0) as u16).clamp(1, MAX_INPUT_LEN);
            Some(WidgetNode::Input {
                id: sanitize_id(obj.get_str("id").unwrap_or("input")),
                placeholder: obj.get_str("placeholder").unwrap_or("").chars().take(80).collect(),
                value: obj.get_str("value").unwrap_or("").chars().take(max_len as usize).collect(),
                max_len,
            })
        }
        "toggle" => Some(WidgetNode::Toggle {
            id: sanitize_id(obj.get_str("id").unwrap_or("toggle")),
            label: obj.get_str("label").unwrap_or("").chars().take(80).collect(),
            checked: obj.get_bool("checked").unwrap_or(false),
        }),
        "slider" => {
            let min = obj.get_num("min").unwrap_or(0.0) as f32;
            let max = (obj.get_num("max").unwrap_or(100.0) as f32).max(min + 0.01);
            let value = (obj.get_num("value").unwrap_or(min as f64) as f32).clamp(min, max);
            Some(WidgetNode::Slider {
                id: sanitize_id(obj.get_str("id").unwrap_or("slider")),
                label: obj.get_str("label").unwrap_or("").chars().take(80).collect(),
                min,
                max,
                value,
                unit: obj.get_str("unit").unwrap_or("").chars().take(12).collect(),
            })
        }
        "select" => {
            let mut options = Vec::new();
            if let Some(arr) = obj.get_array("options") {
                for v in arr.iter().take(MAX_SELECT_OPTIONS) {
                    if let Some(o) = v.as_object() {
                        options.push((
                            o.get_str("id").unwrap_or("").chars().take(48).collect(),
                            o.get_str("label").unwrap_or("").chars().take(64).collect(),
                        ));
                    }
                }
            }
            Some(WidgetNode::Select {
                id: sanitize_id(obj.get_str("id").unwrap_or("select")),
                label: obj.get_str("label").unwrap_or("").chars().take(80).collect(),
                value: obj.get_str("value").unwrap_or("").chars().take(48).collect(),
                options,
            })
        }
        _ => None,
    }
}

#[derive(Debug)]
enum JsonVal {
    Str(String),
    Num(f64),
    Bool(bool),
    Null,
    Arr(Vec<JsonVal>),
    Obj(JsonObj),
}

impl JsonVal {
    fn as_object(&self) -> Option<&JsonObj> {
        if let Self::Obj(o) = self { Some(o) } else { None }
    }
}

#[derive(Debug)]
struct JsonObj(Vec<(String, JsonVal)>);

impl JsonObj {
    fn get(&self, key: &str) -> Option<&JsonVal> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    fn get_str(&self, key: &str) -> Option<&str> {
        if let Some(JsonVal::Str(s)) = self.get(key) { Some(s.as_str()) } else { None }
    }
    fn get_num(&self, key: &str) -> Option<f64> {
        if let Some(JsonVal::Num(n)) = self.get(key) { Some(*n) } else { None }
    }
    fn get_bool(&self, key: &str) -> Option<bool> {
        if let Some(JsonVal::Bool(b)) = self.get(key) { Some(*b) } else { None }
    }
    fn get_array(&self, key: &str) -> Option<&[JsonVal]> {
        if let Some(JsonVal::Arr(a)) = self.get(key) { Some(a.as_slice()) } else { None }
    }
    fn has_any(&self, keys: &[&str]) -> bool {
        keys.iter().any(|k| self.get(k).is_some())
    }
}

struct JsonParser<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> JsonParser<'a> {
    fn new(s: &'a str) -> Self {
        Self { b: s.as_bytes(), i: 0 }
    }

    fn skip_ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\r' | b'\n') {
            self.i += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.b.get(self.i).copied()
    }

    fn parse_val(&mut self, depth: usize) -> Result<JsonVal, String> {
        if depth > MAX_JSON_DEPTH {
            return Err("json nesting limit exceeded".into());
        }
        match self.peek().ok_or("unexpected EOF")? {
            b'"' => self.parse_str().map(JsonVal::Str),
            b'{' => self.parse_object(depth + 1).map(JsonVal::Obj),
            b'[' => self.parse_array(depth + 1).map(JsonVal::Arr),
            b't' => self.expect_lit(b"true").map(|_| JsonVal::Bool(true)),
            b'f' => self.expect_lit(b"false").map(|_| JsonVal::Bool(false)),
            b'n' => self.expect_lit(b"null").map(|_| JsonVal::Null),
            b'-' | b'0'..=b'9' => self.parse_num().map(JsonVal::Num),
            c => Err(format!("unexpected byte 0x{c:02X}")),
        }
    }

    fn expect_lit(&mut self, lit: &[u8]) -> Result<(), String> {
        self.skip_ws();
        if self.b[self.i..].starts_with(lit) {
            self.i += lit.len();
            Ok(())
        } else {
            Err("invalid literal".into())
        }
    }

    fn parse_str(&mut self) -> Result<String, String> {
        self.skip_ws();
        if self.b.get(self.i) != Some(&b'"') {
            return Err("expected '\"'".into());
        }
        self.i += 1;
        let mut out = String::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            self.i += 1;
            if c == b'"' {
                return Ok(out);
            }
            if c == b'\\' {
                if self.i >= self.b.len() {
                    return Err("unterminated escape".into());
                }
                let e = self.b[self.i];
                self.i += 1;
                match e {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        // An emoji comes as two halves, and a half alone is no letter.
                        let mut units = vec![self.hex4()?];
                        while self.b[self.i..].starts_with(b"\\u") {
                            self.i += 2;
                            units.push(self.hex4()?);
                        }
                        out.extend(char::decode_utf16(units).flatten());
                    }
                    _ => return Err("unknown escape".into()),
                }
            } else {
                // Decode UTF-8 slice cleanly.
                let start = self.i - 1;
                let mut end = self.i;
                while end < self.b.len() && self.b[end] != b'"' && self.b[end] != b'\\' {
                    end += 1;
                }
                let seg = std::str::from_utf8(&self.b[start..end]).map_err(|_| "invalid utf8")?;
                out.push_str(seg);
                self.i = end;
            }
        }
        Err("unterminated string".into())
    }

    fn hex4(&mut self) -> Result<u16, String> {
        let hex = self.b.get(self.i..self.i + 4).and_then(|h| std::str::from_utf8(h).ok());
        let unit = hex.and_then(|h| u16::from_str_radix(h, 16).ok()).ok_or("bad \\u escape")?;
        self.i += 4;
        Ok(unit)
    }

    fn parse_num(&mut self) -> Result<f64, String> {
        self.skip_ws();
        let start = self.i;
        while self.i < self.b.len() && matches!(self.b[self.i], b'-' | b'+' | b'0'..=b'9' | b'.' | b'e' | b'E') {
            self.i += 1;
        }
        let s = std::str::from_utf8(&self.b[start..self.i]).map_err(|_| "bad num")?;
        s.parse::<f64>().map_err(|_| "invalid number".into())
    }

    fn parse_array(&mut self, depth: usize) -> Result<Vec<JsonVal>, String> {
        if depth > MAX_JSON_DEPTH {
            return Err("json nesting limit exceeded".into());
        }
        self.skip_ws();
        if self.b.get(self.i) != Some(&b'[') {
            return Err("expected '['".into());
        }
        self.i += 1;
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.i += 1;
            return Ok(items);
        }
        loop {
            items.push(self.parse_val(depth)?);
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b']') => {
                    self.i += 1;
                    return Ok(items);
                }
                _ => return Err("expected ',' or ']'".into()),
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<JsonObj, String> {
        if depth > MAX_JSON_DEPTH {
            return Err("json nesting limit exceeded".into());
        }
        self.skip_ws();
        if self.b.get(self.i) != Some(&b'{') {
            return Err("expected '{'".into());
        }
        self.i += 1;
        let mut pairs = Vec::new();
        if self.peek() == Some(b'}') {
            self.i += 1;
            return Ok(JsonObj(pairs));
        }
        loop {
            let k = self.parse_str()?;
            if self.peek() != Some(b':') {
                return Err("expected ':'".into());
            }
            self.i += 1;
            let v = self.parse_val(depth)?;
            pairs.push((k, v));
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    return Ok(JsonObj(pairs));
                }
                _ => return Err("expected ',' or '}'".into()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_and_style_roundtrip() {
        assert_eq!(sanitize_id(" My Cool Widget! "), "my-cool-widget");
        assert_eq!(WidgetStyle::parse_accent_hex("#3b82f6"), Some(0x3B82F6));
        assert_eq!(WidgetStyle::format_accent_hex(0x3B82F6), "#3B82F6");
        let st = WidgetStyle { opacity: 50, ..Default::default() };
        assert_eq!(st.window_alpha(), 128);
    }

    #[test]
    fn board_legacy_ini_backward_compat_and_roundtrip() {
        let legacy = "[sistem]\r\nscale=115\r\nx=1420\r\ny=32\r\n[kalender]\r\nx=1420\r\ny=300\r\nscale=90\r\n";
        let mut board = WidgetBoard::parse_ini(legacy);
        let sys = board.get("system").expect("system migrated");
        assert!(sys.enabled);
        assert_eq!((sys.x, sys.y), (1420, 32));
        assert!((sys.scale - 1.15).abs() < 0.01);

        let clk = board.ensure("clock", true);
        clk.style.surface = WidgetSurface::Transparent;
        clk.style.opacity = 85;
        clk.style.corners = WidgetCorners::Soft;
        clk.style.accent_rgb = Some(0x10B981);

        let serialized = board.format_ini();
        let reparsed = WidgetBoard::parse_ini(&serialized);
        let clk2 = reparsed.get("clock").unwrap();
        assert_eq!(clk2.style.surface, WidgetSurface::Transparent);
        assert_eq!(clk2.style.opacity, 85);
        assert_eq!(clk2.style.corners, WidgetCorners::Soft);
        assert_eq!(clk2.style.accent_rgb, Some(0x10B981));
    }

    #[test]
    fn an_old_place_stays_as_it_is_and_a_new_one_keeps_its_edges() {
        let old = WidgetBoard::parse_ini("[widget:clock]\nenabled=1\nx=1420\ny=32\n");
        let p = old.get("clock").unwrap();
        assert_eq!((p.x, p.y, p.at, p.is_placed()), (1420, 32, None, true));
        assert!(!old.format_ini().contains("at="));

        // One from a ready-made layout has only the edges, no pixels of somebody's screen.
        let new = WidgetBoard::parse_ini("[widget:clock]\nenabled=1\nat=right bottom 24 40\n");
        let p = new.get("clock").unwrap();
        assert_eq!((p.x, p.is_placed(), p.gives_way()), (NO_POS, true, true));
        assert_eq!(WidgetBoard::parse_ini(&new.format_ini()).items, new.items);

        let bad = WidgetBoard::parse_ini("[widget:clock]\nenabled=1\nat=somewhere\n");
        assert!(!bad.get("clock").unwrap().is_placed());
    }

    #[test]
    fn grid_snap_and_auto_place_avoid_overlap() {
        let board = WidgetBoard::new();
        assert_eq!(board.snap_point(19, 31), (16, 32));
        let wa = Rect::new(0, 0, 1920, 1080);
        let p1 = board.auto_place(300, 150, wa, &[], 24, 16);
        let r1 = Rect::new(p1.0, p1.1, p1.0 + 300, p1.1 + 150);
        let p2 = board.auto_place(300, 150, wa, &[r1], 24, 16);
        let r2 = Rect::new(p2.0, p2.1, p2.0 + 300, p2.1 + 150);
        assert!(!r1.intersects(r2));
        // A screen that is full says so.
        let small = Rect::new(0, 0, 400, 300);
        assert_eq!(board.free_place(300, 150, small, &[small], 24, 16), None);
    }

    #[test]
    fn ipc_envelope_json_roundtrip() {
        let spec = WidgetSpec::new("cargo-build", "Cargo Build")
            .category(WidgetCategory::Developer)
            .size(WidgetSize::Custom(320, 160))
            .style(WidgetStyle {
                surface: WidgetSurface::Tinted,
                opacity: 90,
                corners: WidgetCorners::Sharp,
                accent_rgb: Some(0x2563EB),
                border: true,
                ..Default::default()
            })
            .click_action("open:https://github.com/AndroLay/AetherRS")
            .node(WidgetNode::header("Release Build", Some("aether-rs"), Some("LIVE")))
            .node(WidgetNode::progress("Compiling", "78%", 78.0, true))
            .node(WidgetNode::RingRow {
                items: vec![RingMetric {
                    label: "CPU".into(),
                    value_text: "42%".into(),
                    percent: 42.0,
                    accent: true,
                }],
            })
            .node(WidgetNode::ActionRow {
                vertical: false,
                items: vec![ActionItem {
                    action_id: "open:https://github.com/AndroLay/AetherRS".into(),
                    label: "Open Repo".into(),
                    subtitle: None,
                    accent: true,
                }],
            });

        let env = WidgetEnvelope::Upsert(spec.clone());
        let line = env.to_json_line();
        let decoded = WidgetEnvelope::parse_json_line(&line).expect("parse json");
        assert_eq!(decoded, env);
    }

    #[test]
    fn json_parser_blocks_deep_nesting_and_oversized_payloads() {
        let mut nested = String::from(r#"{"op":"upsert","id":"x","nodes":"#);
        for _ in 0..80 {
            nested.push('[');
        }
        for _ in 0..80 {
            nested.push(']');
        }
        nested.push('}');
        let err = WidgetEnvelope::parse_json_line(&nested).unwrap_err();
        assert!(err.contains("nesting"), "unexpected error: {err}");

        let huge = format!(r#"{{"op":"upsert","id":"x","title":"{}"}}"#, "a".repeat(MAX_IPC_LINE_BYTES + 128));
        let err2 = WidgetEnvelope::parse_json_line(&huge).unwrap_err();
        assert!(err2.contains("32 KB"), "unexpected error: {err2}");
    }
}
