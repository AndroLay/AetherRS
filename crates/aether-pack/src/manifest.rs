//! Zero-dependency `manifest.toml` parser and serializer for `.aetherpack` bundles.

use std::fmt;

/// Supported community pack categories in AetherRS Store v2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackCategory {
    GlobalTheme,
    IconTheme,
    CursorTheme,
    WidgetPack,
    NotchStyle,
    /// A `dock.ini` (`aether_schema::dock_style`).
    DockStyle,
    CommunitySetup,
}

impl PackCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GlobalTheme => "global_theme",
            Self::IconTheme => "icon_theme",
            Self::CursorTheme => "cursor_theme",
            Self::WidgetPack => "widget_pack",
            Self::NotchStyle => "notch_style",
            Self::DockStyle => "dock_style",
            Self::CommunitySetup => "community_setup",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "global_theme" | "global-theme" | "theme" => Some(Self::GlobalTheme),
            "icon_theme" | "icon-theme" | "icons" => Some(Self::IconTheme),
            "cursor_theme" | "cursor-theme" | "cursors" => Some(Self::CursorTheme),
            "widget_pack" | "widget-pack" | "widgets" => Some(Self::WidgetPack),
            "notch_style" | "notch-style" | "notch" => Some(Self::NotchStyle),
            "dock_style" | "dock-style" | "dock" => Some(Self::DockStyle),
            "community_setup" | "community-setup" | "setup" => Some(Self::CommunitySetup),
            _ => None,
        }
    }
}

impl fmt::Display for PackCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackMeta {
    pub id: String,
    pub name: String,
    pub version: String,
    pub category: PackCategory,
    pub license: String,
    pub min_aetherrs: String,
    pub description: String,
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackAuthor {
    pub name: String,
    pub github: String,
    pub verified: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackComponents {
    pub theme: Option<String>,
    pub layout: Option<String>,
    pub palette: Vec<String>,
    pub summary: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackPreviews {
    pub desktop: Option<String>,
    pub explorer: Option<String>,
    pub notch: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackCommunity {
    pub discussion_id: Option<u64>,
}

/// Complete parsed `manifest.toml` schema.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackManifest {
    pub pack: PackMeta,
    pub author: PackAuthor,
    pub components: PackComponents,
    pub previews: PackPreviews,
    pub community: PackCommunity,
}

impl PackManifest {
    /// Parse a `manifest.toml` document and enforce required fields (`id`, `name`, `version`, `category`, `license`).
    pub fn parse(src: &str) -> Result<Self, String> {
        let mut section = String::new();
        let mut id = String::new();
        let mut name = String::new();
        let mut version = String::new();
        let mut category = None;
        let mut license = String::new();
        let mut min_aetherrs = String::from("0.8.0");
        let mut description = String::new();
        let mut tags = Vec::new();
        let mut author = PackAuthor::default();
        let mut components = PackComponents::default();
        let mut previews = PackPreviews::default();
        let mut community = PackCommunity::default();

        let lines: Vec<&str> = src.trim_start_matches('\u{FEFF}').lines().collect();
        let mut i = 0;
        while i < lines.len() {
            let line = strip_comment(lines[i]).trim();
            i += 1;
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].trim().to_ascii_lowercase();
                continue;
            }
            let Some((raw_k, raw_v)) = line.split_once('=') else {
                return Err(format!("malformed line in manifest.toml: {line}"));
            };
            let key = raw_k.trim();
            let mut val = raw_v.trim().to_string();
            // Support multi-line TOML string arrays (e.g. `summary = [\n ...\n]`).
            if val.starts_with('[') && !val.ends_with(']') {
                while i < lines.len() {
                    let cont = strip_comment(lines[i]).trim();
                    i += 1;
                    val.push(' ');
                    val.push_str(cont);
                    if cont.ends_with(']') {
                        break;
                    }
                }
            }
            match (section.as_str(), key) {
                ("pack", "id") => id = parse_str(&val)?,
                ("pack", "name") => name = parse_str(&val)?,
                ("pack", "version") => version = parse_str(&val)?,
                ("pack", "category") => {
                    let c = parse_str(&val)?;
                    category = Some(
                        PackCategory::parse(&c)
                            .ok_or_else(|| format!("unknown pack category: {c}"))?,
                    );
                }
                ("pack", "license") => license = parse_str(&val)?,
                ("pack", "min_aetherrs") => min_aetherrs = parse_str(&val)?,
                ("pack", "description") => description = parse_str(&val)?,
                ("pack", "tags") => tags = parse_str_array(&val)?,
                ("author", "name") => author.name = parse_str(&val)?,
                ("author", "github") => author.github = parse_str(&val)?,
                ("author", "verified") => author.verified = parse_bool(&val)?,
                ("components", "theme") => components.theme = Some(parse_str(&val)?),
                ("components", "layout") => components.layout = Some(parse_str(&val)?),
                ("components", "palette") => components.palette = parse_str_array(&val)?,
                ("components", "summary") => components.summary = parse_str_array(&val)?,
                ("previews", "desktop") => previews.desktop = Some(parse_str(&val)?),
                ("previews", "explorer") => previews.explorer = Some(parse_str(&val)?),
                ("previews", "notch") => previews.notch = Some(parse_str(&val)?),
                ("community", "discussion_id") => {
                    community.discussion_id = Some(
                        val.trim()
                            .parse::<u64>()
                            .map_err(|_| format!("invalid discussion_id: {val}"))?,
                    );
                }
                _ => {}
            }
        }

        if !is_valid_pack_id(&id) {
            return Err(format!(
                "invalid pack id '{id}' (use lowercase a-z, 0-9, '-', '_', 2..=64 chars)"
            ));
        }
        if name.trim().is_empty() {
            return Err("manifest.toml missing pack.name".into());
        }
        if version.trim().is_empty() {
            return Err("manifest.toml missing pack.version".into());
        }
        let Some(cat) = category else {
            return Err("manifest.toml missing pack.category".into());
        };
        if license.trim().is_empty() {
            return Err("manifest.toml missing pack.license".into());
        }

        Ok(Self {
            pack: PackMeta {
                id,
                name,
                version,
                category: cat,
                license,
                min_aetherrs,
                description,
                tags,
            },
            author,
            components,
            previews,
            community,
        })
    }

    /// Serialize this manifest back to clean TOML for Desktop Studio export & `aether pack init`.
    pub fn to_toml(&self) -> String {
        let mut s = String::with_capacity(512);
        s.push_str("[pack]\n");
        push_kv(&mut s, "id", &self.pack.id);
        push_kv(&mut s, "name", &self.pack.name);
        push_kv(&mut s, "version", &self.pack.version);
        push_kv(&mut s, "category", self.pack.category.as_str());
        push_kv(&mut s, "license", &self.pack.license);
        push_kv(&mut s, "min_aetherrs", &self.pack.min_aetherrs);
        push_kv(&mut s, "description", &self.pack.description);
        push_array(&mut s, "tags", &self.pack.tags);

        s.push_str("\n[author]\n");
        push_kv(&mut s, "name", &self.author.name);
        push_kv(&mut s, "github", &self.author.github);
        s.push_str(&format!("verified = {}\n", self.author.verified));

        s.push_str("\n[components]\n");
        if let Some(t) = &self.components.theme {
            push_kv(&mut s, "theme", t);
        }
        if let Some(l) = &self.components.layout {
            push_kv(&mut s, "layout", l);
        }
        push_array(&mut s, "palette", &self.components.palette);
        push_array(&mut s, "summary", &self.components.summary);

        s.push_str("\n[previews]\n");
        if let Some(d) = &self.previews.desktop {
            push_kv(&mut s, "desktop", d);
        }
        if let Some(e) = &self.previews.explorer {
            push_kv(&mut s, "explorer", e);
        }
        if let Some(n) = &self.previews.notch {
            push_kv(&mut s, "notch", n);
        }

        if let Some(id) = self.community.discussion_id {
            s.push_str("\n[community]\n");
            s.push_str(&format!("discussion_id = {id}\n"));
        }
        s
    }
}

/// The id becomes the name of a folder.
pub fn is_valid_pack_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    (2..=64).contains(&bytes.len())
        && bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn parse_str(raw: &str) -> Result<String, String> {
    let t = raw.trim();
    if t.len() < 2 || !t.starts_with('"') || !t.ends_with('"') {
        return Err(format!("expected quoted string, got: {t}"));
    }
    let mut out = String::with_capacity(t.len() - 2);
    let mut chars = t[1..t.len() - 1].chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => return Err("unterminated escape sequence".into()),
            }
        } else {
            out.push(c);
        }
    }
    Ok(out)
}

fn parse_bool(raw: &str) -> Result<bool, String> {
    match raw.trim() {
        "true" => Ok(true),
        "false" => Ok(false),
        other => Err(format!("expected boolean, got: {other}")),
    }
}

fn parse_str_array(raw: &str) -> Result<Vec<String>, String> {
    let t = raw.trim();
    if !t.starts_with('[') || !t.ends_with(']') {
        return Err(format!("expected array, got: {t}"));
    }
    let inner = t[1..t.len() - 1].trim();
    if inner.is_empty() {
        return Ok(Vec::new());
    }
    let mut items = Vec::new();
    let mut start = None;
    let mut escaped = false;
    for (idx, ch) in inner.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && start.is_some() {
            escaped = true;
            continue;
        }
        if ch == '"' {
            if let Some(s) = start.take() {
                items.push(parse_str(&inner[s..=idx])?);
            } else {
                start = Some(idx);
            }
        }
    }
    if start.is_some() {
        return Err("unterminated string inside array".into());
    }
    Ok(items)
}

fn escape_toml(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

fn push_kv(out: &mut String, k: &str, v: &str) {
    out.push_str(k);
    out.push_str(" = \"");
    out.push_str(&escape_toml(v));
    out.push_str("\"\n");
}

fn push_array(out: &mut String, k: &str, items: &[String]) {
    out.push_str(k);
    out.push_str(" = [");
    for (idx, it) in items.iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        out.push('"');
        out.push_str(&escape_toml(it));
        out.push('"');
    }
    out.push_str("]\n");
}
