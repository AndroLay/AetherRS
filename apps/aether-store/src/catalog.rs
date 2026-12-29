//! Store v2 catalog model, built-in curated packs, and native WinHttp GitHub catalog sync.

use std::fs;
use std::path::PathBuf;

use aether_core::wide::{pcw, to_wide_z};
use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::{
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD,
    WINHTTP_FLAG_SECURE, WINHTTP_QUERY_ETAG, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StoreNav {
    Discover,
    GlobalThemes,
    IconThemes,
    CursorThemes,
    DesktopWidgets,
    NotchStyles,
    CommunitySetups,
    Installed,
}

impl StoreNav {
    pub const ALL: [StoreNav; 8] = [
        Self::Discover,
        Self::GlobalThemes,
        Self::IconThemes,
        Self::CursorThemes,
        Self::DesktopWidgets,
        Self::NotchStyles,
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

pub fn builtin_packs() -> Vec<StorePack> {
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

/// Perform a conditional (`If-None-Match` ETag) native WinHttp fetch of the official
/// GitHub catalog (`AndroLay/aetherrs-catalog`) AND `revoked.json`, caching locally for offline-first use.
pub fn fetch_github_catalog() -> (SyncStatus, RevokedList) {
    let cache_dir = store_root().join("cache");
    let _ = fs::create_dir_all(&cache_dir);
    let status = fetch_github_file(
        "/AndroLay/aetherrs-catalog/main/catalog.json",
        &cache_dir.join("catalog.json"),
        &cache_dir.join("catalog.etag"),
    );
    let revoked_file = cache_dir.join("revoked.json");
    let _ = fetch_github_file(
        "/AndroLay/aetherrs-catalog/main/revoked.json",
        &revoked_file,
        &cache_dir.join("revoked.etag"),
    );
    let revoked = fs::read_to_string(&revoked_file)
        .ok()
        .map(|raw| RevokedList::parse(&raw))
        .unwrap_or_default();
    (status, revoked)
}

fn fetch_github_file(url_path: &str, json_file: &std::path::Path, etag_file: &std::path::Path) -> SyncStatus {
    let prev_etag = fs::read_to_string(etag_file).ok().map(|s| s.trim().to_string());

    let ua = to_wide_z(concat!("AetherRS-Store/", env!("CARGO_PKG_VERSION")));
    let host = to_wide_z("raw.githubusercontent.com");
    let path = to_wide_z(url_path);
    let verb = to_wide_z("GET");

    // SAFETY: WinHttp handles are strictly paired with `WinHttpCloseHandle` before returning.
    unsafe {
        let session = WinHttpOpen(
            pcw(&ua),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return SyncStatus::OfflineLocal;
        }
        let _ = WinHttpSetTimeouts(session, 5_000, 5_000, 10_000, 15_000);
        let conn = WinHttpConnect(session, pcw(&host), 443, 0);
        if conn.is_null() {
            let _ = WinHttpCloseHandle(session);
            return SyncStatus::OfflineLocal;
        }
        let req = WinHttpOpenRequest(
            conn,
            pcw(&verb),
            pcw(&path),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if req.is_null() {
            let _ = WinHttpCloseHandle(conn);
            let _ = WinHttpCloseHandle(session);
            return SyncStatus::OfflineLocal;
        }
        if let Some(et) = prev_etag.as_deref().filter(|s| !s.is_empty()) {
            let hdr = to_wide_z(&format!("If-None-Match: {et}\r\n"));
            let _ = WinHttpAddRequestHeaders(req, &hdr[..hdr.len() - 1], WINHTTP_ADDREQ_FLAG_ADD);
        }
        let sent = WinHttpSendRequest(req, None, None, 0, 0, 0).is_ok()
            && WinHttpReceiveResponse(req, std::ptr::null_mut()).is_ok();
        let mut status = SyncStatus::OfflineLocal;
        if sent {
            let mut code = 0u32;
            let mut len = std::mem::size_of::<u32>() as u32;
            if WinHttpQueryHeaders(
                req,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&mut code as *mut u32).cast()),
                &mut len,
                std::ptr::null_mut(),
            )
            .is_ok()
            {
                if code == 304 && json_file.is_file() {
                    status = SyncStatus::Synced;
                } else if code == 200 {
                    let mut body = Vec::new();
                    let mut avail = 0u32;
                    while WinHttpQueryDataAvailable(req, &mut avail).is_ok() && avail > 0 {
                        let chunk = (avail as usize).min(64 * 1024);
                        if body.len() + chunk > 2 * 1024 * 1024 {
                            break;
                        }
                        let mut buf = vec![0u8; chunk];
                        let mut read = 0u32;
                        if WinHttpReadData(req, buf.as_mut_ptr().cast(), chunk as u32, &mut read).is_err()
                            || read == 0
                        {
                            break;
                        }
                        body.extend_from_slice(&buf[..read as usize]);
                    }
                    if !body.is_empty() && fs::write(json_file, &body).is_ok() {
                        status = SyncStatus::Synced;
                        let mut et_buf = [0u16; 128];
                        let mut et_len = (et_buf.len() * 2) as u32;
                        if WinHttpQueryHeaders(
                            req,
                            WINHTTP_QUERY_ETAG,
                            PCWSTR::null(),
                            Some(et_buf.as_mut_ptr().cast()),
                            &mut et_len,
                            std::ptr::null_mut(),
                        )
                        .is_ok()
                        {
                            let n = (et_len as usize / 2).min(et_buf.len());
                            let et_str = String::from_utf16_lossy(&et_buf[..n]).trim_matches('\0').to_string();
                            let _ = fs::write(etag_file, et_str);
                        }
                    }
                }
            }
        }
        let _ = WinHttpCloseHandle(req);
        let _ = WinHttpCloseHandle(conn);
        let _ = WinHttpCloseHandle(session);
        status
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
