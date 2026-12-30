//! Store v2 catalog model, built-in curated packs, and CNG-verified WinHttp GitHub catalog sync.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use aether_core::crypto::{has_embedded_keys, verify_envelope, SigEnvelope};
use aether_core::ini::IniStore;
use aether_http::{https_get, GetResult};
use aether_json::Json;
use aether_schema::bar_fields::FIELDS;
use aether_schema::dock_style::{self, DockStyle};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StoreNav {
    Discover,
    GlobalThemes,
    IconThemes,
    CursorThemes,
    DesktopWidgets,
    NotchStyles,
    DockStyles,
    CommunitySetups,
    Installed,
}

impl StoreNav {
    pub const ALL: [StoreNav; 9] = [
        Self::Discover,
        Self::GlobalThemes,
        Self::IconThemes,
        Self::CursorThemes,
        Self::DesktopWidgets,
        Self::NotchStyles,
        Self::DockStyles,
        Self::CommunitySetups,
        Self::Installed,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Discover => "Discover",
            Self::GlobalThemes => "Global Themes",
            Self::IconThemes => "Icon Themes",
            Self::CursorThemes => "Cursor Themes",
            Self::DesktopWidgets => "Desktop Widgets",
            Self::NotchStyles => "Notch Styles",
            Self::DockStyles => "Dock Styles",
            Self::CommunitySetups => "Community Setups",
            Self::Installed => "Installed",
        }
    }

    pub fn folder(self) -> &'static str {
        match self {
            Self::GlobalThemes => "themes",
            Self::IconThemes => "icons",
            Self::CursorThemes => "cursors",
            Self::DesktopWidgets => "widgets",
            Self::NotchStyles => "notch",
            // Edit Desktop looks here for the styles that were downloaded.
            Self::DockStyles => "community",
            Self::CommunitySetups => "setups",
            _ => "packages",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FilterTag {
    Trending,
    StaffPicks,
    NewThisWeek,
    TopCreators,
    Free,
}

impl FilterTag {
    pub const ALL: [FilterTag; 5] = [
        Self::Trending,
        Self::StaffPicks,
        Self::NewThisWeek,
        Self::TopCreators,
        Self::Free,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Trending => "Trending",
            Self::StaffPicks => "Staff Picks",
            Self::NewThisWeek => "New This Week",
            Self::TopCreators => "Top Creators",
            Self::Free => "Free",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ReviewItem {
    pub author: String,
    pub rating: u8,
    pub age: String,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct StorePack {
    pub id: String,
    pub name: String,
    pub nav: StoreNav,
    pub creator: String,
    pub verified: bool,
    pub version: String,
    pub size_label: String,
    pub license: String,
    pub rating: f32,
    pub review_count: u32,
    pub installs_label: String,
    pub summary: String,
    pub accent: (u8, u8, u8),
    pub dark_preview: bool,
    pub is_builtin: bool,
    pub spotlight: bool,
    pub tags: Vec<String>,
    pub palette: Vec<(u8, u8, u8)>,
    pub components: Vec<String>,
    pub changelog: String,
    pub apply_ini: Vec<(String, String, String)>,
    pub widget_id: Option<String>,
    pub discussion_id: Option<u64>,
    pub reviews: Vec<ReviewItem>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SyncStatus {
    Checking,
    Synced,
    OfflineLocal,
}

/// Catalog revocation list (`revoked.json`) blocking compromised or removed packs by ID or SHA-256.
#[derive(Clone, Debug, Default)]
pub struct RevokedList {
    pub ids: Vec<String>,
    pub sha256s: Vec<String>,
}

impl RevokedList {
    /// Zero-dependency parser for `revoked.json`:
    /// supports both `{"revoked":["pack-id", ...]}` and `{"revoked":[{"id":"...","sha256":"..."}]}`.
    pub fn parse(raw: &str) -> Self {
        let mut out = Self::default();
        let Some(pos) = raw.find("\"revoked\"") else {
            return out;
        };
        let rest = &raw[pos + 9..];
        let Some(open) = rest.find('[') else {
            return out;
        };
        let mut depth = 0i32;
        let mut end = rest.len();
        let mut in_str = false;
        let mut esc = false;
        for (i, b) in rest[open..].bytes().enumerate() {
            if in_str {
                if esc {
                    esc = false;
                } else if b == b'\\' {
                    esc = true;
                } else if b == b'"' {
                    in_str = false;
                }
                continue;
            }
            match b {
                b'"' => in_str = true,
                b'[' => depth += 1,
                b']' => {
                    depth -= 1;
                    if depth == 0 {
                        end = open + i + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        let arr = &rest[open + 1..end.saturating_sub(1)];
        let bytes = arr.as_bytes();
        let mut i = 0usize;
        let mut pending_key: Option<String> = None;
        while i < bytes.len() {
            if bytes[i] == b'"' {
                i += 1;
                let start = i;
                while i < bytes.len() {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 2;
                        continue;
                    }
                    if bytes[i] == b'"' {
                        break;
                    }
                    i += 1;
                }
                let tok = arr[start..i].trim().to_ascii_lowercase();
                if i < bytes.len() {
                    i += 1;
                }
                let mut j = i;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b':' {
                    pending_key = Some(tok);
                    i = j + 1;
                    continue;
                }
                match pending_key.take().as_deref() {
                    Some("sha256") => {
                        if tok.len() == 64 && tok.bytes().all(|c| c.is_ascii_hexdigit()) {
                            out.sha256s.push(tok);
                        }
                    }
                    Some("id") | None => {
                        if !tok.is_empty() {
                            if tok.len() == 64 && tok.bytes().all(|c| c.is_ascii_hexdigit()) {
                                out.sha256s.push(tok);
                            } else {
                                out.ids.push(tok);
                            }
                        }
                    }
                    Some(_) => {}
                }
            } else {
                i += 1;
            }
        }
        out
    }

    pub fn is_revoked(&self, pack_id: &str, sha256: Option<&str>) -> bool {
        let id_l = pack_id.trim().to_ascii_lowercase();
        if self.ids.iter().any(|x| x == &id_l) {
            return true;
        }
        if let Some(h) = sha256 {
            let hl = h.trim().to_ascii_lowercase();
            if self.sha256s.iter().any(|x| x == &hl) {
                return true;
            }
        }
        false
    }
}

pub fn load_cached_revoked() -> RevokedList {
    let cached = store_root().join("cache").join("revoked.json");
    if let Ok(raw) = fs::read_to_string(&cached) {
        return RevokedList::parse(&raw);
    }
    RevokedList::default()
}

pub fn store_root() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| aether_core::log::exe_dir());
    base.join("AetherRS").join("store")
}

/// Every setting that a dock style decides, so nothing is left over from the one before.
fn dock_ini(style: &DockStyle) -> Vec<(String, String, String)> {
    FIELDS.iter().filter(|f| f.style).map(|f| ("shell".into(), f.key.into(), f.write(dock_style::value(style, f.key)))).collect()
}

/// The dock styles that come with AetherRS.
fn dock_packs() -> Vec<StorePack> {
    let about = |id: &str| match id {
        "aether" => "The dock as it is at first: calm glass that grows a little under the pointer.",
        "drift" => "Light glass and icons that rise far out of the dock.",
        "ledge" => "Icons stand on a low shelf at the very edge.",
        "horizon" => "No dock at all, only a line that the icons stand on.",
        "tiles" => "Every app has a plate of its own.",
        "bare" => "Nothing but the icons on the wallpaper.",
        "slate" => "Solid, low, and still. Easy on slow PCs.",
        "ember" => "Warm dark red with a frame in the accent color.",
        _ => "Small and almost clear.",
    };
    let made = |s: DockStyle| StorePack {
        id: format!("dock-{}", s.id),
        nav: StoreNav::DockStyles,
        creator: "@AndroLay".into(),
        verified: true,
        version: "1.0.0".into(),
        size_label: "1 KB".into(),
        license: "Apache-2.0".into(),
        rating: 0.0,
        review_count: 0,
        installs_label: "Built in".into(),
        summary: about(&s.id).into(),
        accent: (124, 116, 248),
        dark_preview: true,
        is_builtin: true,
        spotlight: false,
        tags: vec!["Dock".into()],
        palette: vec![],
        components: vec!["Dock style (settings only)".into()],
        changelog: "First version.".into(),
        apply_ini: dock_ini(&s),
        widget_id: None,
        discussion_id: None,
        reviews: vec![],
        name: s.name,
    };
    dock_style::built_in().into_iter().map(made).collect()
}

pub fn builtin_packs() -> Vec<StorePack> {
    let mut all = own_packs();
    all.extend(dock_packs());
    all
}

fn own_packs() -> Vec<StorePack> {
    let ini = |pairs: &[(&str, &str, &str)]| -> Vec<(String, String, String)> {
        pairs.iter().map(|(s, k, v)| ((*s).into(), (*k).into(), (*v).into())).collect()
    };
    let strs = |xs: &[&str]| -> Vec<String> { xs.iter().map(|s| (*s).into()).collect() };
    vec![
        StorePack {
            id: "aether-glass-aurora".into(),
            name: "Aether Glass Aurora".into(),
            nav: StoreNav::GlobalThemes,
            creator: "@AndroLay".into(),
            verified: true,
            version: "1.2.0".into(),
            size_label: "12 KB".into(),
            license: "Apache-2.0".into(),
            rating: 4.9,
            review_count: 128,
            installs_label: "2.4k installs".into(),
            summary: "Signature balanced glass theme with floating dock, macOS magnification, and adaptive notch.".into(),
            accent: (124, 116, 248),
            dark_preview: true,
            is_builtin: true,
            spotlight: true,
            tags: strs(&["Floating Dock", "Adaptive Notch", "Acrylic Glass"]),
            palette: vec![(64, 48, 85), (97, 55, 149), (139, 92, 246), (56, 189, 248), (30, 41, 59), (15, 23, 42)],
            components: strs(&[
                "Dock: Floating Dock (Subtle Magnification)",
                "Top Bar: Optional Auto-hide",
                "Notch: Compact Adaptive Pill",
                "System Theme: Dark Indigo-Slate",
            ]),
            changelog: "v1.2.0 — Added dynamic notch styles and refined behind-window Acrylic glass.".into(),
            apply_ini: ini(&[("shell", "theme", "dark"), ("shell", "mode", "1"), ("shell", "barzoom", "2"), ("shell", "notchshape", "0"), ("shell", "accent", "7C74F8")]),
            widget_id: None,
            discussion_id: Some(13),
            reviews: vec![
                ReviewItem { author: "Alex T.".into(), rating: 5, age: "2 days ago".into(), text: "Absolutely stunning. The behind-window glass refraction on the dock is flawless.".into() },
                ReviewItem { author: "Elena B.".into(), rating: 5, age: "1 week ago".into(), text: "Best theme yet. Performance is smooth and it feels like a natural extension of AetherRS.".into() },
            ],
        },
        StorePack {
            id: "macos-frost".into(),
            name: "macOS Frost".into(),
            nav: StoreNav::GlobalThemes,
            creator: "@AppleFanatic".into(),
            verified: true,
            version: "1.1.0".into(),
            size_label: "14 KB".into(),
            license: "Apache-2.0".into(),
            rating: 4.8,
            review_count: 84,
            installs_label: "1.2k installs".into(),
            summary: "Luminous top bar with centered floating dock, wave magnification, and soft frosted surfaces.".into(),
            accent: (59, 130, 246),
            dark_preview: false,
            is_builtin: true,
            spotlight: false,
            tags: strs(&["Light Mode", "Top Bar + Dock", "Wave Zoom"]),
            palette: vec![(239, 246, 255), (191, 219, 254), (59, 130, 246), (37, 99, 235), (15, 23, 42)],
            components: strs(&[
                "Dock: Top Bar + Centered Dock",
                "Magnification: macOS Wave Zoom",
                "Notch: Edge-Attached Frost Pill",
                "System Theme: Luminous Light",
            ]),
            changelog: "v1.1.0 — Improved light-theme contrast on top bar tray icons.".into(),
            apply_ini: ini(&[("shell", "theme", "light"), ("shell", "mode", "3"), ("shell", "barzoom", "2"), ("shell", "notchshape", "1"), ("shell", "accent", "2563EB")]),
            widget_id: None,
            discussion_id: Some(13),
            reviews: vec![
                ReviewItem { author: "Kenji M.".into(), rating: 5, age: "3 days ago".into(), text: "Super crisp light mode without blinding glare.".into() },
            ],
        },
        StorePack {
            id: "midnight-obsidian".into(),
            name: "Midnight Obsidian".into(),
            nav: StoreNav::GlobalThemes,
            creator: "@DarkModeLover".into(),
            verified: true,
            version: "1.0.2".into(),
            size_label: "12 KB".into(),
            license: "MIT".into(),
            rating: 4.9,
            review_count: 61,
            installs_label: "980 installs".into(),
            summary: "Deep high-contrast obsidian dark mode with indigo glow and calm floating dock.".into(),
            accent: (129, 140, 248),
            dark_preview: true,
            is_builtin: false,
            spotlight: false,
            tags: strs(&["OLED Dark", "Indigo Glow", "Minimal"]),
            palette: vec![(11, 13, 24), (24, 26, 44), (129, 140, 248), (99, 102, 241), (167, 139, 250)],
            components: strs(&[
                "Dock: Calm Floating Obsidian",
                "Taskbar Tint: #111424 Deep Slate",
                "System Theme: High-Contrast Dark",
            ]),
            changelog: "v1.0.2 — Tuned border highlights for OLED monitors.".into(),
            apply_ini: ini(&[("shell", "theme", "dark"), ("shell", "mode", "1"), ("shell", "accent", "818CF8"), ("shell", "tbcolormode", "2"), ("shell", "tbcolor", "111424")]),
            widget_id: None,
            discussion_id: Some(13),
            reviews: vec![
                ReviewItem { author: "Raka D.".into(), rating: 5, age: "5 days ago".into(), text: "Looks incredible on my OLED laptop display.".into() },
            ],
        },
        StorePack {
            id: "nordic-calm".into(),
            name: "Nordic Calm".into(),
            nav: StoreNav::GlobalThemes,
            creator: "@ArcticDev".into(),
            verified: false,
            version: "0.9.5".into(),
            size_label: "15 KB".into(),
            license: "Apache-2.0".into(),
            rating: 4.7,
            review_count: 42,
            installs_label: "640 installs".into(),
            summary: "Arctic slate palette with muted sky-blue accents designed for long focus sessions.".into(),
            accent: (96, 165, 250),
            dark_preview: true,
            is_builtin: false,
            spotlight: false,
            tags: strs(&["Arctic Slate", "Focus", "Classic Bar"]),
            palette: vec![(30, 41, 59), (51, 65, 85), (96, 165, 250), (147, 197, 253), (226, 232, 240)],
            components: strs(&["Dock: Segmented Slate Bar", "Accent: Muted Arctic Blue", "Notch: Minimal Calm"]),
            changelog: "v0.9.5 — Refined focus palette for low eye strain.".into(),
            apply_ini: ini(&[("shell", "theme", "dark"), ("shell", "mode", "2"), ("shell", "accent", "60A5FA"), ("shell", "tbcolormode", "2"), ("shell", "tbcolor", "1E293B")]),
            widget_id: None,
            discussion_id: Some(13),
            reviews: vec![],
        },
        StorePack {
            id: "familiar-windows".into(),
            name: "Familiar Windows".into(),
            nav: StoreNav::CommunitySetups,
            creator: "@AndroLay".into(),
            verified: true,
            version: "1.0.0".into(),
            size_label: "10 KB".into(),
            license: "Apache-2.0".into(),
            rating: 4.8,
            review_count: 55,
            installs_label: "1.5k installs".into(),
            summary: "Classic full-width bottom taskbar without notch — crisp, fast, and instantly familiar.".into(),
            accent: (56, 189, 248),
            dark_preview: false,
            is_builtin: true,
            spotlight: false,
            tags: strs(&["Classic Taskbar", "No Notch", "Zero Learning Curve"]),
            palette: vec![(0, 120, 212), (56, 189, 248), (30, 41, 59), (241, 245, 249)],
            components: strs(&["Taskbar: Classic Full-Width", "Notch: Disabled", "Magnification: Off"]),
            changelog: "v1.0.0 — Clean stock-Windows inspired starting setup.".into(),
            apply_ini: ini(&[("shell", "theme", "system"), ("shell", "mode", "2"), ("shell", "notch", "0"), ("shell", "barzoom", "0")]),
            widget_id: None,
            discussion_id: Some(13),
            reviews: vec![],
        },
        StorePack {
            id: "icons-aether-fluent".into(),
            name: "Aether Fluent Icons".into(),
            nav: StoreNav::IconThemes,
            creator: "@AetherDesign".into(),
            verified: true,
            version: "1.0.0".into(),
            size_label: "28 KB".into(),
            license: "Apache-2.0".into(),
            rating: 4.8,
            review_count: 37,
            installs_label: "890 installs".into(),
            summary: "Cohesive vector icon framing for AetherRS apps, folders, and popular third-party tools.".into(),
            accent: (99, 102, 241),
            dark_preview: true,
            is_builtin: true,
            spotlight: false,
            tags: strs(&["Vector Crisp", "HiDPI Ready"]),
            palette: vec![(99, 102, 241), (139, 92, 246), (56, 189, 248)],
            components: strs(&["Icon Frame: Balanced Soft Squircle"]),
            changelog: "v1.0.0 — Balanced sizing for Chrome, Brave, Zen, and native apps.".into(),
            apply_ini: ini(&[("shell", "iconframe", "1")]),
            widget_id: None,
            discussion_id: Some(13),
            reviews: vec![],
        },
        StorePack {
            id: "cursor-high-contrast".into(),
            name: "Crisp High-Contrast Pointer".into(),
            nav: StoreNav::CursorThemes,
            creator: "@AetherA11y".into(),
            verified: true,
            version: "1.0.0".into(),
            size_label: "8 KB".into(),
            license: "Apache-2.0".into(),
            rating: 4.7,
            review_count: 19,
            installs_label: "410 installs".into(),
            summary: "High-visibility enlarged cursor profile synced cleanly with Windows Accessibility.".into(),
            accent: (16, 185, 129),
            dark_preview: false,
            is_builtin: true,
            spotlight: false,
            tags: strs(&["Accessibility", "HiDPI"]),
            palette: vec![(16, 185, 129), (248, 250, 252), (15, 23, 42)],
            components: strs(&["Pointer Size: Enhanced Visibility"]),
            changelog: "v1.0.0 — Initial accessibility cursor profile.".into(),
            apply_ini: ini(&[]),
            widget_id: None,
            discussion_id: Some(13),
            reviews: vec![],
        },
        StorePack {
            id: "widget-flip-clock".into(),
            name: "Frameless Flip Clock".into(),
            nav: StoreNav::DesktopWidgets,
            creator: "@AetherStudio".into(),
            verified: true,
            version: "1.0.0".into(),
            size_label: "Built-in".into(),
            license: "Apache-2.0".into(),
            rating: 4.9,
            review_count: 72,
            installs_label: "1.9k installs".into(),
            summary: "Mechanical split-flap desktop clock with frameless dark tiles and subtle elevation shadow.".into(),
            accent: (245, 158, 11),
            dark_preview: true,
            is_builtin: true,
            spotlight: false,
            tags: strs(&["Widget", "Frameless", "Desktop Studio"]),
            palette: vec![(24, 24, 27), (245, 158, 11), (244, 244, 245)],
            components: strs(&["Desktop Widget: Flip Clock (Desktop Studio)"]),
            changelog: "v1.0.0 — Added 12/24h sync and subtle shadow.".into(),
            apply_ini: ini(&[]),
            widget_id: Some("flipclock".into()),
            discussion_id: Some(13),
            reviews: vec![],
        },
        StorePack {
            id: "widget-system-rings".into(),
            name: "System Monitor Rings".into(),
            nav: StoreNav::DesktopWidgets,
            creator: "@AetherStudio".into(),
            verified: true,
            version: "1.0.0".into(),
            size_label: "Built-in".into(),
            license: "Apache-2.0".into(),
            rating: 4.8,
            review_count: 48,
            installs_label: "1.3k installs".into(),
            summary: "Live CPU, Memory, and GPU radial gauges with instant surface style switching.".into(),
            accent: (59, 130, 246),
            dark_preview: true,
            is_builtin: true,
            spotlight: false,
            tags: strs(&["Widget", "Performance", "0% Idle Overhead"]),
            palette: vec![(59, 130, 246), (16, 185, 129), (139, 92, 246)],
            components: strs(&["Desktop Widget: CPU / RAM / GPU Rings"]),
            changelog: "v1.0.0 — Lightweight event-paced telemetry gauges.".into(),
            apply_ini: ini(&[]),
            widget_id: Some("system".into()),
            discussion_id: Some(13),
            reviews: vec![],
        },
        StorePack {
            id: "notch-dynamic-island".into(),
            name: "Dynamic Island Pill".into(),
            nav: StoreNav::NotchStyles,
            creator: "@AetherShell".into(),
            verified: true,
            version: "1.0.0".into(),
            size_label: "Built-in".into(),
            license: "Apache-2.0".into(),
            rating: 4.9,
            review_count: 93,
            installs_label: "2.1k installs".into(),
            summary: "Floating capsule island with live media visualizer, downloads, and native monthly calendar.".into(),
            accent: (124, 116, 248),
            dark_preview: true,
            is_builtin: true,
            spotlight: false,
            tags: strs(&["Notch", "Scriptable SDK", "Media + Calendar"]),
            palette: vec![(15, 16, 28), (124, 116, 248), (56, 189, 248)],
            components: strs(&["Notch Shape: Floating Dynamic Island", "SDK: aether-island-ctl ready"]),
            changelog: "v1.0.0 — Unified single-surface rendering.".into(),
            apply_ini: ini(&[("shell", "notch", "1"), ("shell", "notchshape", "0"), ("shell", "notchstyle", "0")]),
            widget_id: None,
            discussion_id: Some(13),
            reviews: vec![],
        },
        StorePack {
            id: "setup-creator-indigo".into(),
            name: "Indigo Focus Workstation".into(),
            nav: StoreNav::CommunitySetups,
            creator: "@StudioCraft".into(),
            verified: true,
            version: "1.0.0".into(),
            size_label: "18 KB".into(),
            license: "Apache-2.0".into(),
            rating: 4.9,
            review_count: 34,
            installs_label: "720 installs".into(),
            summary: "Full 1-click setup combining Aether Glass Aurora, Floating Dock, Flip Clock, and Compact Notch.".into(),
            accent: (139, 92, 246),
            dark_preview: true,
            is_builtin: false,
            spotlight: false,
            tags: strs(&["1-Click Setup", "Dock + Widgets", "Dark Indigo"]),
            palette: vec![(24, 24, 38), (139, 92, 246), (56, 189, 248), (74, 212, 146)],
            components: strs(&["Global Theme: Aether Glass Aurora", "Taskbar: Floating Dock", "Notch: Dynamic Pill", "Widgets: Flip Clock + System Rings"]),
            changelog: "v1.0.0 — Complete creator desktop preset.".into(),
            apply_ini: ini(&[("shell", "theme", "dark"), ("shell", "mode", "1"), ("shell", "barzoom", "1"), ("shell", "notch", "1"), ("shell", "notchshape", "0"), ("shell", "accent", "8B5CF6")]),
            widget_id: None,
            discussion_id: Some(13),
            reviews: vec![],
        },
    ]
}

/// Result of syncing `catalog.json` + `revoked.json` (with CNG signature & anti-downgrade checks).
#[derive(Clone, Debug)]
pub struct CatalogSyncResult {
    pub status: SyncStatus,
    pub revoked: RevokedList,
    pub online_packs: Vec<StorePack>,
    /// Map of `pack.id` -> `(download_url, expected_sha256)` for remote `.aetherpack` bundles.
    pub remote_sources: HashMap<String, (String, Option<String>)>,
}

pub fn parse_nav_str(s: &str) -> StoreNav {
    match s.trim().to_ascii_lowercase().as_str() {
        "theme" | "global" | "global-theme" | "themes" => StoreNav::GlobalThemes,
        "icon" | "icons" | "icon-theme" => StoreNav::IconThemes,
        "cursor" | "cursors" | "cursor-theme" => StoreNav::CursorThemes,
        "widget" | "widgets" => StoreNav::DesktopWidgets,
        "notch" | "island" | "notch-style" => StoreNav::NotchStyles,
        "dock" | "dock-style" | "dock_style" => StoreNav::DockStyles,
        "setup" | "setups" | "community-setup" => StoreNav::CommunitySetups,
        _ => StoreNav::GlobalThemes,
    }
}

fn parse_hex_rgb(hex: &str) -> (u8, u8, u8) {
    let h = hex.trim().trim_start_matches('#');
    if h.len() == 6 && h.is_ascii() {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&h[0..2], 16),
            u8::from_str_radix(&h[2..4], 16),
            u8::from_str_radix(&h[4..6], 16),
        ) {
            return (r, g, b);
        }
    }
    (139, 92, 246)
}

/// Map of `pack_id -> (download_url, optional_sha256)` parsed from online `catalog.json`.
pub type RemoteSourceMap = HashMap<String, (String, Option<String>)>;
/// Parsed online catalog payload `(packs, remote_sources)`.
pub type ParsedCatalog = (Vec<StorePack>, RemoteSourceMap);

/// Parse real online packs from verified `catalog.json` via zero-dependency `aether-json`.
pub fn parse_catalog_json(raw: &str) -> ParsedCatalog {
    let mut packs = Vec::new();
    let mut remotes = HashMap::new();
    let Ok(doc) = Json::parse(raw) else {
        return (packs, remotes);
    };
    let Some(arr) = doc.get("packs").and_then(Json::as_array) else {
        return (packs, remotes);
    };
    for item in arr.iter().take(256) {
        let Some(id) = item.get_str("id").filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        let name = item.get_str("name").unwrap_or(id).to_string();
        let nav = parse_nav_str(item.get_str("category").unwrap_or("theme"));
        let creator = item.get_str("creator").unwrap_or("@community").to_string();
        let verified = item.get_bool("verified").unwrap_or(false);
        let version = item.get_str("version").unwrap_or("1.0.0").to_string();
        let size_label = item.get_str("size").unwrap_or("Pack").to_string();
        let license = item.get_str("license").unwrap_or("Apache-2.0").to_string();
        let rating = item.get_f64("rating").unwrap_or(4.8) as f32;
        let review_count = item.get_u64("reviews").unwrap_or(0) as u32;
        let installs_label = item.get_str("installs").unwrap_or("Community").to_string();
        let summary = item.get_str("summary").unwrap_or("Verified declarative AetherRS pack.").to_string();
        let accent = parse_hex_rgb(item.get_str("accent").unwrap_or("#8B5CF6"));
        let dark_preview = item.get_bool("dark").unwrap_or(true);
        let tags: Vec<String> = item
            .get("tags")
            .and_then(Json::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        let mut apply_ini = Vec::new();
        if let Some(ini_obj) = item.get("ini").and_then(Json::as_object) {
            for (k, v) in ini_obj {
                if let (Some((sec, key)), Some(val)) = (k.split_once('.'), v.as_str()) {
                    apply_ini.push((sec.to_string(), key.to_string(), val.to_string()));
                }
            }
        }
        if nav == StoreNav::DockStyles {
            // The same check as for a file: only settings of the dock, only values that make sense.
            let lines: String = apply_ini.iter().map(|(_, k, v)| format!("{k}={}\n", v.replace(['\r', '\n'], " "))).collect();
            apply_ini = dock_style::parse(id, &format!("[dock]\n{lines}name={}\n", name.replace(['\r', '\n'], " "))).map(|s| dock_ini(&s)).unwrap_or_default();
        }
        if let Some(url) = item.get_str("download_url") {
            if url.starts_with("https://github.com/AndroLay/")
                || url.starts_with("https://raw.githubusercontent.com/AndroLay/")
            {
                let sha = item.get_str("sha256").map(|s| s.trim().to_ascii_lowercase());
                remotes.insert(id.to_string(), (url.to_string(), sha));
            }
        }
        packs.push(StorePack {
            id: id.to_string(),
            name,
            nav,
            creator,
            verified,
            version,
            size_label,
            license,
            rating,
            review_count,
            installs_label,
            summary,
            accent,
            dark_preview,
            is_builtin: false,
            spotlight: false,
            tags,
            palette: vec![(22, 22, 34), accent],
            components: vec!["Declarative .aetherpack (0 executables)".into()],
            changelog: item.get_str("changelog").unwrap_or("Online catalog release.").to_string(),
            apply_ini,
            widget_id: item.get_str("widget_id").map(str::to_string),
            discussion_id: item.get_u64("discussion_id"),
            reviews: vec![],
        });
    }
    (packs, remotes)
}

/// Perform conditional (`If-None-Match` ETag) WinHttp fetch of the official GitHub catalog
/// (`catalog.json` + `.sig`) and `revoked.json` (+ `.sig`), verifying CNG signatures + anti-downgrade
/// with automatic offline-first cache fallback.
pub fn fetch_github_catalog() -> CatalogSyncResult {
    let cache_dir = store_root().join("cache");
    let _ = fs::create_dir_all(&cache_dir);
    let catalog_file = cache_dir.join("catalog.json");
    let revoked_file = cache_dir.join("revoked.json");

    let status = fetch_signed_github_file(
        "/AndroLay/aetherrs-catalog/main/catalog.json",
        "/AndroLay/aetherrs-catalog/main/catalog.json.sig",
        &catalog_file,
        &cache_dir.join("catalog.etag"),
        "catalog_published_at",
    );
    let _ = fetch_signed_github_file(
        "/AndroLay/aetherrs-catalog/main/revoked.json",
        "/AndroLay/aetherrs-catalog/main/revoked.json.sig",
        &revoked_file,
        &cache_dir.join("revoked.etag"),
        "revoked_published_at",
    );

    let revoked = fs::read_to_string(&revoked_file)
        .ok()
        .map(|raw| RevokedList::parse(&raw))
        .unwrap_or_default();
    let (online_packs, remote_sources) = fs::read_to_string(&catalog_file)
        .ok()
        .map(|raw| parse_catalog_json(&raw))
        .unwrap_or_default();

    CatalogSyncResult {
        status,
        revoked,
        online_packs,
        remote_sources,
    }
}

fn fetch_signed_github_file(
    url_path: &str,
    sig_path: &str,
    json_file: &std::path::Path,
    etag_file: &std::path::Path,
    ts_key: &str,
) -> SyncStatus {
    let ua = concat!("AetherRS-Store/", env!("CARGO_PKG_VERSION"));
    let prev_etag = fs::read_to_string(etag_file).ok().map(|s| s.trim().to_string());
    match https_get(ua, "raw.githubusercontent.com", 443, url_path, prev_etag.as_deref(), &[], 2 * 1024 * 1024) {
        Ok(GetResult::NotModified) if json_file.is_file() => SyncStatus::Synced,
        Ok(GetResult::Ok { body, etag }) if !body.is_empty() => {
            let sig_opt = match https_get(ua, "raw.githubusercontent.com", 443, sig_path, None, &[], 4096) {
                Ok(GetResult::Ok { body: sb, .. }) => String::from_utf8(sb).ok(),
                _ => None,
            };
            if let Some(sig_txt) = sig_opt {
                let Ok(env) = SigEnvelope::parse(&sig_txt) else {
                    return SyncStatus::OfflineLocal;
                };
                if has_embedded_keys() {
                    let ini = IniStore::new();
                    let min_ts = ini
                        .get("store", ts_key)
                        .and_then(|v| v.trim().parse::<u64>().ok())
                        .unwrap_or(0);
                    if verify_envelope(&env, &body, min_ts, &[]).is_err() {
                        return SyncStatus::OfflineLocal;
                    }
                    let _ = ini.set("store", ts_key, &env.published_at.to_string());
                }
            } else if has_embedded_keys() {
                return SyncStatus::OfflineLocal;
            }
            if fs::write(json_file, &body).is_ok() {
                if let Some(et) = etag {
                    let _ = fs::write(etag_file, et);
                }
                SyncStatus::Synced
            } else {
                SyncStatus::OfflineLocal
            }
        }
        _ => SyncStatus::OfflineLocal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revoked_list_parses_ids_and_hashes() {
        let json = r#"{
            "schema": 2,
            "updated_utc": "2026-12-29T00:00:00Z",
            "revoked": [
                "bad-theme-id",
                {"id": "compromised-pack", "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}
            ]
        }"#;
        let rl = RevokedList::parse(json);
        assert!(rl.is_revoked("bad-theme-id", None));
        assert!(rl.is_revoked("COMPROMISED-PACK", None));
        assert!(rl.is_revoked("other", Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")));
        assert!(!rl.is_revoked("aether-glass-aurora", None));
    }
}
