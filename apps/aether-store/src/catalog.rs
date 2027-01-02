//! Store v2 catalog model, built-in curated packs, and CNG-verified WinHttp GitHub catalog sync.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use aether_core::few::SortFew;
use aether_core::crypto::{has_embedded_keys, verify_envelope, SigEnvelope};
use aether_core::ini::IniStore;
use aether_core::lang::tr;
use aether_http::{https_get_url, GetResult};
use aether_json::Json;
use aether_pack::manifest::{is_valid_pack_id, PackCategory, PackManifest};
use aether_schema::bar_fields::FIELDS;
use aether_schema::dock_style::{self, DockStyle};
use aether_schema::is_look_key;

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
    Saved,
    Installed,
}

impl StoreNav {
    pub const ALL: [StoreNav; 10] = [
        Self::Discover,
        Self::GlobalThemes,
        Self::IconThemes,
        Self::CursorThemes,
        Self::DesktopWidgets,
        Self::NotchStyles,
        Self::DockStyles,
        Self::CommunitySetups,
        Self::Saved,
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
            Self::CommunitySetups => "Setups",
            Self::Saved => "Saved",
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
    All,
    BuiltIn,
    Community,
}

impl FilterTag {
    pub const ALL: [FilterTag; 3] = [Self::All, Self::BuiltIn, Self::Community];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::BuiltIn => "Built in",
            Self::Community => "Community",
        }
    }

    pub fn fits(self, pack: &StorePack) -> bool {
        match self {
            Self::All => true,
            Self::BuiltIn => pack.is_builtin,
            Self::Community => !pack.is_builtin,
        }
    }
}

/// Optional local file paths or allowlisted HTTPS URLs for real PNG/JPEG/WebP pack previews.
#[derive(Clone, Debug, Default)]
pub struct PackPreviewSources {
    pub desktop: Option<String>,
    pub explorer: Option<String>,
    pub notch: Option<String>,
}

impl PackPreviewSources {
    pub fn for_slide(&self, slide: crate::preview::PreviewSlide) -> Option<&str> {
        match slide {
            crate::preview::PreviewSlide::Desktop => self.desktop.as_deref(),
            crate::preview::PreviewSlide::Explorer => self.explorer.as_deref(),
            crate::preview::PreviewSlide::Notch => self.notch.as_deref(),
        }
    }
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
    pub summary: String,
    pub accent: (u8, u8, u8),
    pub dark_preview: bool,
    pub is_builtin: bool,
    /// It was installed from a file and is in no list, so it goes when it is removed.
    pub is_local: bool,
    pub spotlight: bool,
    pub tags: Vec<String>,
    pub palette: Vec<(u8, u8, u8)>,
    pub components: Vec<String>,
    pub changelog: String,
    pub apply_ini: Vec<(String, String, String)>,
    pub widget_id: Option<String>,
    pub discussion_id: Option<u64>,
    pub previews: PackPreviewSources,
}

impl StorePack {
    /// Whether there is anything in it that can be used here.
    pub fn does_something(&self) -> bool {
        !self.apply_ini.is_empty() || self.widget_id.is_some()
    }

    /// Who made it, and where it comes from. Only what is known for sure: nobody counts installs or rates packs.
    pub fn origin(&self) -> String {
        let from = match self {
            Self { is_builtin: true, .. } => "Built in",
            Self { is_local: true, .. } => "From a file",
            Self { verified: true, .. } => "Checked by AetherRS",
            _ => "Community",
        };
        format!("{} · {}", self.creator, tr(from))
    }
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

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit())
}

impl RevokedList {
    /// Reads `revoked.json`: `{"revoked":["pack-id", ...]}` and `{"revoked":[{"id":"...","sha256":"..."}]}`.
    pub fn parse(raw: &str) -> Self {
        let mut out = Self::default();
        let Ok(doc) = Json::parse(raw) else { return out };
        for item in doc.get("revoked").and_then(Json::as_array).unwrap_or_default() {
            let named = [item.as_str(), item.get_str("id")].into_iter().flatten();
            for word in named.map(|w| w.trim().to_ascii_lowercase()).filter(|w| !w.is_empty()) {
                if is_sha256(&word) { out.sha256s.push(word) } else { out.ids.push(word) }
            }
            out.sha256s.extend(item.get_str("sha256").map(|h| h.trim().to_ascii_lowercase()).filter(|h| is_sha256(h)));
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
        creator: "AetherRS".into(),
        verified: true,
        version: "1.0.0".into(),
        size_label: "1 KB".into(),
        license: "Apache-2.0".into(),
        summary: about(&s.id).into(),
        accent: (124, 116, 248),
        dark_preview: true,
        is_builtin: true,
        is_local: false,
        spotlight: false,
        tags: vec!["Dock".into()],
        palette: vec![],
        components: vec!["A shape for the dock".into()],
        changelog: "First version.".into(),
        apply_ini: dock_ini(&s),
        widget_id: None,
        discussion_id: None,
        previews: PackPreviewSources::default(),
        name: s.name,
    };
    dock_style::built_in().into_iter().map(made).collect()
}

pub fn builtin_packs() -> Vec<StorePack> {
    let mut all = desktop_packs();
    all.extend(own_packs());
    all.extend(dock_packs());
    all
}

/// The desktops that come with AetherRS. What is in them stands in one place, `aether_schema::presets`.
fn desktop_packs() -> Vec<StorePack> {
    let made = |p: &aether_schema::presets::Preset| {
        let value = |key: &str| p.values.iter().find(|v| v.1 == key).map(|v| v.2);
        let hex = |s: &str| u32::from_str_radix(s, 16).ok().map(|n| ((n >> 16) as u8, (n >> 8) as u8, n as u8));
        StorePack {
            id: p.name.to_lowercase().replace(' ', "-"),
            name: p.name.into(),
            nav: StoreNav::GlobalThemes,
            creator: "AetherRS".into(),
            verified: true,
            version: "1.0.0".into(),
            size_label: "1 KB".into(),
            license: "Apache-2.0".into(),
            summary: p.about.into(),
            accent: value("accent").and_then(hex).unwrap_or((124, 116, 248)),
            dark_preview: value("theme") != Some("light"),
            is_builtin: true,
            is_local: false,
            spotlight: false,
            tags: vec!["Desktop".into(), "Widgets".into()],
            palette: vec![],
            components: vec![
                "Taskbar, notch and colors".into(),
                format!("{} desktop widgets", p.widgets.len()),
                "Your wallpaper stays".into(),
            ],
            changelog: "First version.".into(),
            apply_ini: p.values.iter().map(|v| (v.0.into(), v.1.into(), v.2.into())).collect(),
            widget_id: None,
            discussion_id: None,
            previews: PackPreviewSources::default(),
        }
    };
    aether_schema::presets::PRESETS.iter().map(made).collect()
}

fn own_packs() -> Vec<StorePack> {
    let ini = |pairs: &[(&str, &str, &str)]| -> Vec<(String, String, String)> {
        pairs.iter().map(|(s, k, v)| ((*s).into(), (*k).into(), (*v).into())).collect()
    };
    let strs = |xs: &[&str]| -> Vec<String> { xs.iter().map(|s| (*s).into()).collect() };
    vec![
        StorePack {
            id: "aether-glass".into(),
            name: "Aether Glass".into(),
            nav: StoreNav::GlobalThemes,
            creator: "AetherRS".into(),
            verified: true,
            version: "1.0.0".into(),
            size_label: "1 KB".into(),
            license: "Apache-2.0".into(),
            summary: "Glass, a floating dock that grows under the pointer, and a small notch.".into(),
            accent: (124, 116, 248),
            dark_preview: true,
            is_builtin: true,
            is_local: false,
            spotlight: true,
            tags: strs(&["Dock", "Notch", "Dark"]),
            palette: vec![(64, 48, 85), (97, 55, 149), (139, 92, 246), (56, 189, 248), (30, 41, 59), (15, 23, 42)],
            components: strs(&["Dock: floating, grows under the pointer", "Notch: a small pill", "Colors: dark with indigo"]),
            changelog: "First version.".into(),
            apply_ini: ini(&[("shell", "theme", "dark"), ("shell", "mode", "1"), ("shell", "barzoom", "2"), ("shell", "notchshape", "0"), ("shell", "accent", "7C74F8")]),
            widget_id: None,
            discussion_id: None,
            previews: PackPreviewSources::default(),
        },
        StorePack {
            id: "midnight-obsidian".into(),
            name: "Midnight Obsidian".into(),
            nav: StoreNav::GlobalThemes,
            creator: "AetherRS".into(),
            verified: true,
            version: "1.0.0".into(),
            size_label: "1 KB".into(),
            license: "Apache-2.0".into(),
            summary: "Almost black with a little indigo, and a calm floating dock.".into(),
            accent: (129, 140, 248),
            dark_preview: true,
            is_builtin: true,
            is_local: false,
            spotlight: false,
            tags: strs(&["Dock", "Dark"]),
            palette: vec![(11, 13, 24), (24, 26, 44), (129, 140, 248), (99, 102, 241), (167, 139, 250)],
            components: strs(&["Dock: floating", "Taskbar color: dark slate", "Colors: dark with indigo"]),
            changelog: "First version.".into(),
            apply_ini: ini(&[("shell", "theme", "dark"), ("shell", "mode", "1"), ("shell", "accent", "818CF8"), ("shell", "tbcolormode", "2"), ("shell", "tbcolor", "111424")]),
            widget_id: None,
            discussion_id: None,
            previews: PackPreviewSources::default(),
        },
        StorePack {
            id: "nordic-calm".into(),
            name: "Nordic Calm".into(),
            nav: StoreNav::GlobalThemes,
            creator: "AetherRS".into(),
            verified: true,
            version: "1.0.0".into(),
            size_label: "1 KB".into(),
            license: "Apache-2.0".into(),
            summary: "Slate gray with a quiet blue, and a taskbar from edge to edge.".into(),
            accent: (96, 165, 250),
            dark_preview: true,
            is_builtin: true,
            is_local: false,
            spotlight: false,
            tags: strs(&["Taskbar", "Dark"]),
            palette: vec![(30, 41, 59), (51, 65, 85), (96, 165, 250), (147, 197, 253), (226, 232, 240)],
            components: strs(&["Taskbar: from edge to edge", "Taskbar color: slate gray", "Colors: dark with blue"]),
            changelog: "First version.".into(),
            apply_ini: ini(&[("shell", "theme", "dark"), ("shell", "mode", "2"), ("shell", "accent", "60A5FA"), ("shell", "tbcolormode", "2"), ("shell", "tbcolor", "1E293B")]),
            widget_id: None,
            discussion_id: None,
            previews: PackPreviewSources::default(),
        },
        StorePack {
            id: "familiar-classic".into(),
            name: "Familiar Classic".into(),
            nav: StoreNav::CommunitySetups,
            creator: "AetherRS".into(),
            verified: true,
            version: "1.0.0".into(),
            size_label: "1 KB".into(),
            license: "Apache-2.0".into(),
            summary: "A taskbar from edge to edge and no notch, as you know it from Windows.".into(),
            accent: (56, 189, 248),
            dark_preview: false,
            is_builtin: true,
            is_local: false,
            spotlight: false,
            tags: strs(&["Taskbar"]),
            palette: vec![(0, 120, 212), (56, 189, 248), (30, 41, 59), (241, 245, 249)],
            components: strs(&["Taskbar: from edge to edge", "Notch: off", "Colors: light or dark like Windows"]),
            changelog: "First version.".into(),
            apply_ini: ini(&[("shell", "theme", "system"), ("shell", "mode", "2"), ("shell", "notch", "0"), ("shell", "barzoom", "0")]),
            widget_id: None,
            discussion_id: None,
            previews: PackPreviewSources::default(),
        },
        StorePack {
            id: "icons-aether-line".into(),
            name: "Icon Plates".into(),
            nav: StoreNav::IconThemes,
            creator: "AetherRS".into(),
            verified: true,
            version: "1.0.0".into(),
            size_label: "1 KB".into(),
            license: "Apache-2.0".into(),
            summary: "Every app icon stands on a soft plate of the same shape.".into(),
            accent: (99, 102, 241),
            dark_preview: true,
            is_builtin: true,
            is_local: false,
            spotlight: false,
            tags: strs(&["Icons"]),
            palette: vec![(99, 102, 241), (139, 92, 246), (56, 189, 248)],
            components: strs(&["A plate behind the icons of apps"]),
            changelog: "First version.".into(),
            apply_ini: ini(&[("shell", "iconframe", "1")]),
            widget_id: None,
            discussion_id: None,
            previews: PackPreviewSources::default(),
        },
        StorePack {
            id: "widget-flip-clock".into(),
            name: "Frameless Flip Clock".into(),
            nav: StoreNav::DesktopWidgets,
            creator: "AetherRS".into(),
            verified: true,
            version: "1.0.0".into(),
            size_label: "1 KB".into(),
            license: "Apache-2.0".into(),
            summary: "A clock for the desktop whose numbers flip over.".into(),
            accent: (245, 158, 11),
            dark_preview: true,
            is_builtin: true,
            is_local: false,
            spotlight: false,
            tags: strs(&["Widget"]),
            palette: vec![(24, 24, 27), (245, 158, 11), (244, 244, 245)],
            components: strs(&["The widget Flip Clock"]),
            changelog: "First version.".into(),
            apply_ini: ini(&[]),
            widget_id: Some("flipclock".into()),
            discussion_id: None,
            previews: PackPreviewSources::default(),
        },
        StorePack {
            id: "widget-system-rings".into(),
            name: "System Monitor Rings".into(),
            nav: StoreNav::DesktopWidgets,
            creator: "AetherRS".into(),
            verified: true,
            version: "1.0.0".into(),
            size_label: "1 KB".into(),
            license: "Apache-2.0".into(),
            summary: "The processor, memory, and graphics card as three rings.".into(),
            accent: (59, 130, 246),
            dark_preview: true,
            is_builtin: true,
            is_local: false,
            spotlight: false,
            tags: strs(&["Widget"]),
            palette: vec![(59, 130, 246), (16, 185, 129), (139, 92, 246)],
            components: strs(&["The widget System Monitor"]),
            changelog: "First version.".into(),
            apply_ini: ini(&[]),
            widget_id: Some("system".into()),
            discussion_id: None,
            previews: PackPreviewSources::default(),
        },
        StorePack {
            id: "notch-aether-island".into(),
            name: "Aether Island Pill".into(),
            nav: StoreNav::NotchStyles,
            creator: "AetherRS".into(),
            verified: true,
            version: "1.0.0".into(),
            size_label: "1 KB".into(),
            license: "Apache-2.0".into(),
            summary: "The notch as a floating pill with your music, downloads, and calendar.".into(),
            accent: (124, 116, 248),
            dark_preview: true,
            is_builtin: true,
            is_local: false,
            spotlight: false,
            tags: strs(&["Notch"]),
            palette: vec![(15, 16, 28), (124, 116, 248), (56, 189, 248)],
            components: strs(&["Notch: a floating pill"]),
            changelog: "First version.".into(),
            apply_ini: ini(&[("shell", "notch", "1"), ("shell", "notchshape", "0"), ("shell", "notchstyle", "0")]),
            widget_id: None,
            discussion_id: None,
            previews: PackPreviewSources::default(),
        },
        StorePack {
            id: "setup-creator-indigo".into(),
            name: "Indigo Focus Workstation".into(),
            nav: StoreNav::CommunitySetups,
            creator: "AetherRS".into(),
            verified: true,
            version: "1.0.0".into(),
            size_label: "1 KB".into(),
            license: "Apache-2.0".into(),
            summary: "Dark indigo with a floating dock and a small notch, for quiet work.".into(),
            accent: (139, 92, 246),
            dark_preview: true,
            is_builtin: true,
            is_local: false,
            spotlight: false,
            tags: strs(&["Dock", "Notch", "Dark"]),
            palette: vec![(24, 24, 38), (139, 92, 246), (56, 189, 248), (74, 212, 146)],
            components: strs(&["Dock: floating", "Notch: a small pill", "Colors: dark with indigo"]),
            changelog: "First version.".into(),
            apply_ini: ini(&[("shell", "theme", "dark"), ("shell", "mode", "1"), ("shell", "barzoom", "1"), ("shell", "notch", "1"), ("shell", "notchshape", "0"), ("shell", "accent", "8B5CF6")]),
            widget_id: None,
            discussion_id: None,
            previews: PackPreviewSources::default(),
        },
    ]
}

/// Where packs from a file or from the internet are.
pub fn community_dir() -> PathBuf {
    store_root().join("community")
}

/// The packs that were installed from a file or from the internet.
pub fn local_packs() -> Vec<StorePack> {
    let all = fs::read_dir(community_dir()).into_iter().flatten().flatten();
    let mut packs: Vec<StorePack> = all.filter_map(|e| local_pack(&e.path())).collect();
    packs.sort_few_by_key(|p| p.name.to_lowercase());
    packs
}

fn local_pack(dir: &Path) -> Option<StorePack> {
    let m = PackManifest::parse(&fs::read_to_string(dir.join("manifest.toml")).ok()?).ok()?;
    if !is_valid_pack_id(&m.pack.id) || dir.file_name()? != m.pack.id.as_str() {
        return None;
    }
    let nav = match m.pack.category {
        PackCategory::GlobalTheme => StoreNav::GlobalThemes,
        PackCategory::IconTheme => StoreNav::IconThemes,
        PackCategory::CursorTheme => StoreNav::CursorThemes,
        PackCategory::WidgetPack => StoreNav::DesktopWidgets,
        PackCategory::NotchStyle => StoreNav::NotchStyles,
        PackCategory::DockStyle => StoreNav::DockStyles,
        PackCategory::CommunitySetup => StoreNav::CommunitySetups,
    };
    let read = |name: &str| fs::read(dir.join(name)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let apply_ini = if nav == StoreNav::DockStyles {
        dock_style::parse(&m.pack.id, &read(dock_style::FILE)).map(|s| dock_ini(&s)).unwrap_or_default()
    } else {
        ["settings.ini", "theme.ini", "layout.ini"].iter().flat_map(|f| look_of(&read(f))).collect()
    };
    let value = |key: &str| apply_ini.iter().find(|i| i.1 == key).map(|i| i.2.as_str());
    let palette: Vec<_> = m.components.palette.iter().map(|c| parse_hex_rgb(c)).collect();
    let bytes: u64 = fs::read_dir(dir).ok()?.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum();
    let resolve_local = |rel: Option<&str>| -> Option<String> {
        let rel = rel?.trim();
        if rel.is_empty() || rel.contains("..") || rel.starts_with('/') || rel.starts_with('\\') || rel.contains(':') {
            return None;
        }
        let full = dir.join(rel);
        full.is_file().then(|| full.to_string_lossy().into_owned())
    };
    let previews = PackPreviewSources {
        desktop: resolve_local(m.previews.desktop.as_deref()),
        explorer: resolve_local(m.previews.explorer.as_deref()),
        notch: resolve_local(m.previews.notch.as_deref()),
    };
    Some(StorePack {
        accent: value("accent").map(parse_hex_rgb).or(palette.first().copied()).unwrap_or((124, 116, 248)),
        dark_preview: value("theme") != Some("light"),
        nav,
        creator: if m.author.name.is_empty() { m.author.github } else { m.author.name },
        verified: false,
        is_builtin: false,
        is_local: true,
        spotlight: false,
        size_label: format!("{} KB", bytes.div_ceil(1024)),
        id: m.pack.id,
        name: m.pack.name,
        version: m.pack.version,
        license: m.pack.license,
        summary: m.pack.description,
        tags: m.pack.tags,
        palette,
        components: m.components.summary,
        changelog: String::new(),
        apply_ini,
        widget_id: None,
        discussion_id: m.community.discussion_id,
        previews,
    })
}

/// The settings in a file of a pack that are about the look. Everything else in it is left out.
fn look_of(text: &str) -> Vec<(String, String, String)> {
    let mut section = "";
    let mut all = Vec::new();
    for line in text.trim_start_matches('\u{FEFF}').lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.trim();
        } else if let Some((key, value)) = line.split_once('=') {
            let (key, value) = (key.trim(), value.trim());
            if is_look_key(section, key) && value.len() <= 200 {
                all.push((section.to_lowercase(), key.to_lowercase(), value.to_string()));
            }
        }
    }
    all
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
        let Some(id) = item.get_str("id").filter(|s| is_valid_pack_id(s)) else {
            continue;
        };
        let name = item.get_str("name").unwrap_or(id).to_string();
        let nav = parse_nav_str(item.get_str("category").unwrap_or("theme"));
        let creator = item.get_str("creator").unwrap_or("@community").to_string();
        let verified = item.get_bool("verified").unwrap_or(false);
        let version = item.get_str("version").unwrap_or("1.0.0").to_string();
        let size_label = item.get_str("size").unwrap_or("Pack").to_string();
        let license = item.get_str("license").unwrap_or("Apache-2.0").to_string();
        let summary = item.get_str("summary").unwrap_or("").to_string();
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
        let allowed_preview = |u: Option<&str>| -> Option<String> {
            let u = u?.trim();
            (u.starts_with("https://raw.githubusercontent.com/AndroLay/")
                || u.starts_with("https://github.com/AndroLay/"))
            .then(|| u.to_string())
        };
        let prev_obj = item.get("previews");
        let previews = PackPreviewSources {
            desktop: allowed_preview(prev_obj.and_then(|p| p.get_str("desktop")).or_else(|| item.get_str("preview_url"))),
            explorer: allowed_preview(prev_obj.and_then(|p| p.get_str("explorer"))),
            notch: allowed_preview(prev_obj.and_then(|p| p.get_str("notch"))),
        };
        packs.push(StorePack {
            id: id.to_string(),
            name,
            nav,
            creator,
            verified,
            version,
            size_label,
            license,
            summary,
            accent,
            dark_preview,
            is_builtin: false,
            is_local: false,
            spotlight: false,
            tags,
            palette: vec![(22, 22, 34), accent],
            components: vec!["Only settings, no programs".into()],
            changelog: item.get_str("changelog").unwrap_or("").to_string(),
            apply_ini,
            widget_id: item.get_str("widget_id").map(str::to_string),
            discussion_id: item.get_u64("discussion_id"),
            previews,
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

    let mut status = fetch_signed_github_file(
        "/AndroLay/aetherrs-catalog/main/catalog.json",
        "/AndroLay/aetherrs-catalog/main/catalog.json.sig",
        &catalog_file,
        &cache_dir.join("catalog.etag"),
        "catalog_published_at",
    );
    let rev_status = fetch_signed_github_file(
        "/AndroLay/aetherrs-catalog/main/revoked.json",
        "/AndroLay/aetherrs-catalog/main/revoked.json.sig",
        &revoked_file,
        &cache_dir.join("revoked.etag"),
        "revoked_published_at",
    );
    // When release signing keys are embedded, require revocation list verification to succeed too.
    if has_embedded_keys() && rev_status != SyncStatus::Synced {
        status = SyncStatus::OfflineLocal;
    }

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
    let at = |path: &str| format!("https://raw.githubusercontent.com{path}");
    let prev_etag = fs::read_to_string(etag_file).ok().map(|s| s.trim().to_string());
    match https_get_url(ua, &at(url_path), prev_etag.as_deref(), 2 * 1024 * 1024) {
        Ok(GetResult::NotModified) if json_file.is_file() => SyncStatus::Synced,
        // Something that can't be read must not take the place of the list of before.
        Ok(GetResult::Ok { body, etag }) if std::str::from_utf8(&body).is_ok_and(|t| Json::parse(t).is_ok()) => {
            let sig_opt = match https_get_url(ua, &at(sig_path), None, 4096) {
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
            if aether_core::save::keep(json_file, &body) {
                if let Some(et) = etag {
                    aether_core::save::keep(etag_file, et);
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
        assert!(!rl.is_revoked("aether-glass", None));
    }

    #[test]
    fn a_pack_from_a_file_only_changes_the_look() {
        let got = look_of("\u{FEFF}[shell]\r\ntheme = dark\nshell_mode=1\nACCENT=102030\n[calendar]\ngoogle_client_secret=x\ntheme=light\n; accent=1\n");
        let v = |k: &str, v: &str| ("shell".to_string(), k.to_string(), v.to_string());
        assert_eq!(got, [v("theme", "dark"), v("accent", "102030")]);
    }

    #[test]
    fn a_cut_list_only_loses_what_is_missing() {
        let whole = r#"{"revoked":["bad", {"id":"worse\\", "sha256":"x"}, "caf\u00e9"]}"#;
        assert!(RevokedList::parse(whole).is_revoked("bad", None));
        for end in 0..=whole.len() {
            RevokedList::parse(&whole[..end]);
        }
        assert!(RevokedList::parse(r#"{"revoked":["#).ids.is_empty());
    }

    #[test]
    fn the_online_list_can_only_name_folders_and_our_downloads() {
        let (packs, from) = parse_catalog_json(
            r##"{"packs":[
                {"id":"good-one","name":"Good","category":"dock","accent":"#102030","ini":{"dock.size":"40"},"download_url":"https://github.com/AndroLay/x","sha256":" AB "},
                {"id":"..\\..\\evil"}, {"id":"a/b"}, {"id":""}, {"name":"no id"}, 5,
                {"id":"elsewhere","download_url":"https://example.com/x"}
            ]}"##,
        );
        assert_eq!(packs.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["good-one", "elsewhere"]);
        assert_eq!((packs[0].nav, packs[0].accent), (StoreNav::DockStyles, (0x10, 0x20, 0x30)));
        assert_eq!(from.len(), 1);
        assert_eq!(from["good-one"].1.as_deref(), Some("ab"));
        assert_eq!(parse_hex_rgb("#\u{e9}12"), (139, 92, 246));
    }
}
