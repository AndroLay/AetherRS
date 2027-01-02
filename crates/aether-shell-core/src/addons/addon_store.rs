//! AetherRS Store & Add-on Package Manager (`X4`, `X6`, `X8`, `X9`, `P4`).
//!
//! Architecture principles:
//! - 100% out-of-process: no third-party DLL or code is ever loaded into `aethershell.exe` or `aethersettings.exe`.
//! - Stage 1 (default & safe): data-only packages (`global_theme`, `icon_theme`, `cursor_theme`, `sound_theme`,
//!   `widget_pack`, `rules_pack`) + data-only "If X, then Y" automation rules (`X9`).
//! - Stage 2 (`addon_program`): disabled by default, requires explicit warning & AppContainer/Job limits (`addon_sandbox.rs`).
//! - Offline-first: local `.aetheraddon` / `.aetherpack` / `.aethertheme` install, rollback, removal, and built-in
//!   catalog work fully without internet access; optional gallery sync honors `revoked.json`.

use aether_core::few::SortFew;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Categories of the Store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddonCategory {
    GlobalTheme,
    IconTheme,
    CursorTheme,
    SoundTheme,
    WidgetPack,
    RulesPack,
    AddonProgram,
}

impl AddonCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GlobalTheme => "global_theme",
            Self::IconTheme => "icon_theme",
            Self::CursorTheme => "cursor_theme",
            Self::SoundTheme => "sound_theme",
            Self::WidgetPack => "widget_pack",
            Self::RulesPack => "rules_pack",
            Self::AddonProgram => "addon_program",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::GlobalTheme => "Global Themes",
            Self::IconTheme => "Icon Themes",
            Self::CursorTheme => "Cursor Themes",
            Self::SoundTheme => "Sound Themes",
            Self::WidgetPack => "Widgets",
            Self::RulesPack => "Automation Rules",
            Self::AddonProgram => "External Programs (Stage 2)",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "global_theme" | "theme" => Self::GlobalTheme,
            "icon_theme" | "icons" => Self::IconTheme,
            "cursor_theme" | "cursors" => Self::CursorTheme,
            "sound_theme" | "sounds" => Self::SoundTheme,
            "widget_pack" | "widget" | "widgets" => Self::WidgetPack,
            "rules_pack" | "rules" | "automation" => Self::RulesPack,
            "addon_program" | "program" => Self::AddonProgram,
            _ => Self::GlobalTheme,
        }
    }
}

/// Package execution model: `Data` (safe default, 0 executable code) vs `Program` (Stage 2, opt-in sandboxed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddonKind {
    Data,
    Program,
}

impl AddonKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Data => "data",
            Self::Program => "program",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Data => "Data only (no code)",
            Self::Program => "Runs external program (Stage 2)",
        }
    }

    pub fn parse(s: &str) -> Self {
        if s.trim().eq_ignore_ascii_case("program") {
            Self::Program
        } else {
            Self::Data
        }
    }
}

/// Mandatory `addon.json` manifest inside every `.aetheraddon` ZIP package (`X4`).
#[derive(Clone, Debug, PartialEq)]
pub struct AddonManifest {
    pub schema: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub kind: AddonKind,
    pub category: AddonCategory,
    pub author: String,
    pub license: String,
    pub source_url: String,
    pub min_aether: String,
    pub description: String,
    pub permissions: Vec<String>,
    pub files_sha256: BTreeMap<String, String>,
}

impl AddonManifest {
    /// Serializes the manifest into clean canonical JSON.
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\n");
        out.push_str(&format!("  \"schema\": {},\n", self.schema));
        out.push_str(&format!("  \"id\": \"{}\",\n", esc(&self.id)));
        out.push_str(&format!("  \"name\": \"{}\",\n", esc(&self.name)));
        out.push_str(&format!("  \"version\": \"{}\",\n", esc(&self.version)));
        out.push_str(&format!("  \"kind\": \"{}\",\n", self.kind.as_str()));
        out.push_str(&format!("  \"category\": \"{}\",\n", self.category.as_str()));
        out.push_str(&format!("  \"author\": \"{}\",\n", esc(&self.author)));
        out.push_str(&format!("  \"license\": \"{}\",\n", esc(&self.license)));
        out.push_str(&format!("  \"source_url\": \"{}\",\n", esc(&self.source_url)));
        out.push_str(&format!("  \"min_aether\": \"{}\",\n", esc(&self.min_aether)));
        out.push_str(&format!("  \"description\": \"{}\",\n", esc(&self.description)));
        out.push_str("  \"permissions\": [");
        for (i, p) in self.permissions.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(&format!("\"{}\"", esc(p)));
        }
        out.push_str("],\n  \"files_sha256\": {\n");
        let n = self.files_sha256.len();
        for (i, (k, v)) in self.files_sha256.iter().enumerate() {
            let comma = if i + 1 < n { "," } else { "" };
            out.push_str(&format!("    \"{}\": \"{}\"{comma}\n", esc(k), esc(v)));
        }
        out.push_str("  }\n}\n");
        out
    }

    /// Parses `addon.json` without external JSON dependencies.
    pub fn parse_json(src: &str) -> Result<Self, String> {
        let map = parse_flat_json(src)?;
        let schema = map.get("schema").and_then(|s| s.parse::<u32>().ok()).unwrap_or(2);
        let id = map.get("id").cloned().unwrap_or_default().trim().to_string();
        if !valid_addon_id(&id) {
            return Err(format!("invalid addon id '{id}' (use lowercase letters, digits, '.', '-', '_')"));
        }
        let name = map.get("name").cloned().unwrap_or_default().trim().to_string();
        if name.is_empty() {
            return Err("missing required field 'name'".into());
        }
        let version = map.get("version").cloned().unwrap_or_default().trim().to_string();
        if version.is_empty() {
            return Err("missing required field 'version'".into());
        }
        let author = map.get("author").cloned().unwrap_or_default().trim().to_string();
        let license = map.get("license").cloned().unwrap_or_default().trim().to_string();
        if author.is_empty() || license.is_empty() {
            return Err("manifest must declare both 'author' and 'license'".into());
        }
        let kind = AddonKind::parse(map.get("kind").map(String::as_str).unwrap_or("data"));
        let category = AddonCategory::parse(map.get("category").map(String::as_str).unwrap_or("global_theme"));
        let source_url = map.get("source_url").cloned().unwrap_or_default();
        let min_aether = map.get("min_aether").cloned().unwrap_or_else(|| "0.7.0".into());
        let description = map.get("description").cloned().unwrap_or_default();
        let permissions = parse_json_str_array(src, "permissions");
        let files_sha256 = parse_json_str_object(src, "files_sha256");
        Ok(Self {
            schema,
            id,
            name,
            version,
            kind,
            category,
            author,
            license,
            source_url,
            min_aether,
            description,
            permissions,
            files_sha256,
        })
    }
}

/// Validates an add-on identifier (`author.pack-name`, 3..=64 chars, no path chars).
pub fn valid_addon_id(id: &str) -> bool {
    let len = id.len();
    (3..=64).contains(&len)
        && !id.starts_with('.')
        && !id.ends_with('.')
        && !id.contains("..")
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_'))
}

/// Validates a relative path inside an `.aetheraddon` ZIP (blocks path traversal, absolute paths,
/// trailing dots/spaces, and Windows reserved device names).
pub fn safe_zip_path(raw: &str) -> Option<String> {
    const RESERVED: &[&str] = &[
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let norm = raw.trim().replace('\\', "/");
    if norm.is_empty() || norm.starts_with('/') || norm.contains(':') || norm.chars().any(|c| c.is_control()) {
        return None;
    }
    for s in norm.split('/') {
        if s.is_empty() || s == "." || s == ".." || s.ends_with('.') || s.ends_with(' ') {
            return None;
        }
        let stem = s.split('.').next().unwrap_or(s).to_ascii_uppercase();
        if RESERVED.contains(&stem.as_str()) {
            return None;
        }
    }
    Some(norm)
}

/// Rejects executable binaries inside `data`-only packages and known protected OS system files.
pub fn check_file_policy(rel_path: &str, kind: AddonKind) -> Result<(), String> {
    let low = rel_path.to_ascii_lowercase();
    let file_name = low
        .rsplit('/')
        .next()
        .unwrap_or(&low)
        .trim_end_matches(|c: char| c == '.' || c.is_ascii_whitespace());
    // Never allow third-party packs to redistribute copyrighted OS system icon DLLs or executables.
    for forbidden in ["imageres.dll", "shell32.dll", "explorer.exe", "segoeui.ttf", "segmdl2.ttf", "segoefluenticons.ttf"] {
        if file_name == forbidden {
            return Err(format!("disallowed protected system asset '{rel_path}'"));
        }
    }
    if kind == AddonKind::Data {
        for ext in [
            ".exe", ".dll", ".sys", ".com", ".bat", ".cmd", ".ps1", ".ps2", ".psm1", ".psd1",
            ".vbs", ".vbe", ".js", ".jse", ".mjs", ".cjs", ".wsf", ".wsh", ".hta", ".lnk",
            ".msi", ".msp", ".mst", ".scr", ".pif", ".ocx", ".cpl", ".reg", ".inf", ".jar",
            ".pyd", ".appx", ".msix",
        ] {
            if file_name.ends_with(ext) {
                return Err(format!("data-only add-on cannot contain executable file '{rel_path}'"));
            }
        }
    }
    Ok(())
}

/// Computes lowercase hex SHA-256 using Windows BCrypt (zero extra crate dependencies).
pub fn sha256_bytes(data: &[u8]) -> Option<String> {
    use windows::Win32::Security::Cryptography as c;
    let mut hash = c::BCRYPT_HASH_HANDLE::default();
    let mut out = [0u8; 32];
    // SAFETY: BCrypt handles are strictly paired with BCryptDestroyHash on all exit paths.
    unsafe {
        c::BCryptCreateHash(c::BCRYPT_SHA256_ALG_HANDLE, &mut hash, None, None, 0).ok().ok()?;
        let r = c::BCryptHashData(hash, data, 0)
            .ok()
            .and_then(|_| c::BCryptFinishHash(hash, &mut out, 0).ok());
        let _ = c::BCryptDestroyHash(hash);
        r.ok()?;
    }
    Some(out.iter().map(|b| format!("{b:02x}")).collect())
}

/// Root folder for installed `.aetheraddon` packages: `%LOCALAPPDATA%\AetherRS\addons`.
pub fn addons_root() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(crate::log::exe_dir)
        .join("AetherRS")
        .join("addons")
}

/// Revocation list file (`revoked.json`) cached locally for offline protection.
pub fn revoked_path() -> PathBuf {
    addons_root().join("revoked.json")
}

/// Returns revoked add-on IDs from `revoked.json` (empty if file absent).
pub fn revoked_ids(path: &Path) -> Vec<String> {
    let Ok(src) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    parse_json_str_array(&src, "revoked")
}

/// Report URL targeting GitHub Issues without transmitting any personal/host data (`X6`).
pub fn report_issue_url(addon_id: &str, version: &str) -> String {
    let id = addon_id.replace(' ', "%20");
    let ver = version.replace(' ', "%20");
    format!(
        "https://github.com/AndroLay/AetherRS/issues/new?title=Add-on%20Report:%20{id}%20({ver})&labels=addon-report"
    )
}

/// Packs a source directory containing `addon.json` into a verified `.aetheraddon` ZIP (`X4`, `X8`).
/// Automatically computes `files_sha256` for all non-manifest files and validates policies.
pub fn pack_directory(src_dir: &Path, out_file: &Path) -> Result<AddonManifest, String> {
    let manifest_path = src_dir.join("addon.json");
    let raw = std::fs::read_to_string(&manifest_path)
        .map_err(|e| format!("cannot read {}: {e}", manifest_path.display()))?;
    let mut manifest = AddonManifest::parse_json(&raw)?;
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    collect_dir_files(src_dir, src_dir, &mut files)?;
    manifest.files_sha256.clear();
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    for (rel, bytes) in files {
        if rel.eq_ignore_ascii_case("addon.json") {
            continue;
        }
        let safe = safe_zip_path(&rel).ok_or_else(|| format!("unsafe path '{rel}'"))?;
        check_file_policy(&safe, manifest.kind)?;
        let digest = sha256_bytes(&bytes).ok_or("SHA-256 computation failed")?;
        manifest.files_sha256.insert(safe.clone(), digest);
        entries.push((safe, bytes));
    }
    entries.insert(0, ("addon.json".to_string(), manifest.to_json().into_bytes()));
    let zip_bytes = crate::themepack::zip_entries(&entries)
        .map_err(|e| format!("failed to build ZIP: {e}"))?;
    if let Some(parent) = out_file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(out_file, zip_bytes)
        .map_err(|e| format!("failed to write {}: {e}", out_file.display()))?;
    Ok(manifest)
}

fn collect_dir_files(root: &Path, cur: &Path, out: &mut Vec<(String, Vec<u8>)>) -> Result<(), String> {
    let rd = std::fs::read_dir(cur).map_err(|e| format!("read_dir {}: {e}", cur.display()))?;
    for entry in rd.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "target" || name == "__pycache__" {
            continue;
        }
        if p.is_dir() {
            collect_dir_files(root, &p, out)?;
        } else if p.is_file() {
            let rel = p
                .strip_prefix(root)
                .map_err(|e| format!("strip_prefix: {e}"))?
                .to_string_lossy()
                .replace('\\', "/");
            let bytes = std::fs::read(&p).map_err(|e| format!("read {}: {e}", p.display()))?;
            out.push((rel, bytes));
        }
    }
    Ok(())
}

/// Validates an `.aetheraddon` ZIP archive (schema, path safety, policy, SHA-256, revocation) without installing (`X4`, `X8`).
pub fn validate_package(zip_bytes: &[u8], revoked: &[String]) -> Result<(AddonManifest, Vec<(String, Vec<u8>)>), String> {
    let entries = read_zip_entries(zip_bytes)?;
    let (_, manifest_bytes) = entries
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("addon.json"))
        .ok_or("package is missing addon.json")?;
    let manifest_str = std::str::from_utf8(manifest_bytes).map_err(|_| "addon.json is not valid UTF-8")?;
    let manifest = AddonManifest::parse_json(manifest_str)?;
    if revoked.iter().any(|r| r.eq_ignore_ascii_case(&manifest.id)) {
        return Err(format!("add-on '{}' is on the revocation list and cannot be installed", manifest.id));
    }
    let mut verified_files = Vec::new();
    for (name, data) in &entries {
        let safe = safe_zip_path(name).ok_or_else(|| format!("unsafe archive entry '{name}'"))?;
        if safe.eq_ignore_ascii_case("addon.json") {
            verified_files.push((safe, data.clone()));
            continue;
        }
        check_file_policy(&safe, manifest.kind)?;
        if let Some(expected) = manifest.files_sha256.get(&safe) {
            let actual = sha256_bytes(data).ok_or("SHA-256 failed")?;
            if !actual.eq_ignore_ascii_case(expected) {
                return Err(format!("SHA-256 mismatch for '{safe}' (expected {expected}, got {actual})"));
            }
        } else if !manifest.files_sha256.is_empty() {
            return Err(format!("unlisted file '{safe}' not covered by files_sha256"));
        }
        verified_files.push((safe, data.clone()));
    }
    for req_file in manifest.files_sha256.keys() {
        if !verified_files.iter().any(|(n, _)| n == req_file) {
            return Err(format!("manifest file '{req_file}' is missing from archive"));
        }
    }
    Ok((manifest, verified_files))
}

/// Installs an `.aetheraddon` package into `root/<id>/`, saving any previous version into `root/_rollback/<id>/` (`X4`).
pub fn install_package_into(zip_bytes: &[u8], root: &Path, allow_programs: bool) -> Result<AddonManifest, String> {
    let revoked = revoked_ids(&root.join("revoked.json"));
    let (manifest, files) = validate_package(zip_bytes, &revoked)?;
    if manifest.kind == AddonKind::Program && !allow_programs {
        return Err("Stage 2 program add-ons are disabled by default; confirm explicit opt-in to install".into());
    }
    let dest = root.join(&manifest.id);
    if dest.exists() {
        let rb = root.join("_rollback").join(&manifest.id);
        let _ = std::fs::remove_dir_all(&rb);
        if let Some(p) = rb.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let _ = copy_dir_recursive(&dest, &rb);
        let _ = std::fs::remove_dir_all(&dest);
    }
    std::fs::create_dir_all(&dest).map_err(|e| format!("create_dir {}: {e}", dest.display()))?;
    for (rel, data) in files {
        let out = dest.join(rel.replace('/', "\\"));
        if let Some(parent) = out.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&out, &data).map_err(|e| format!("write {}: {e}", out.display()))?;
    }
    // If the package contains rules.json (rules_pack), merge its rules safely (disabled until user reviews or enabled if data-only).
    let rules_file = dest.join("rules.json");
    if manifest.category == AddonCategory::RulesPack && rules_file.is_file() {
        if let Ok(raw) = std::fs::read_to_string(&rules_file) {
            let incoming = parse_rules_json(&raw);
            if !incoming.is_empty() {
                let mut cur = load_rules(&rules_path());
                for r in incoming {
                    if !cur.iter().any(|x| x.id == r.id) {
                        cur.push(r);
                    }
                }
                let _ = save_rules(&rules_path(), &cur);
            }
        }
    }
    Ok(manifest)
}

/// Rolls an installed add-on back to its previously backed-up version (`X4`).
pub fn rollback_addon_in(id: &str, root: &Path) -> Result<AddonManifest, String> {
    if !valid_addon_id(id) {
        return Err("invalid addon id".into());
    }
    let rb = root.join("_rollback").join(id);
    if !rb.join("addon.json").is_file() {
        return Err(format!("no previous version saved for '{id}'"));
    }
    let dest = root.join(id);
    let _ = std::fs::remove_dir_all(&dest);
    copy_dir_recursive(&rb, &dest).map_err(|e| format!("rollback copy failed: {e}"))?;
    let _ = std::fs::remove_dir_all(&rb);
    let raw = std::fs::read_to_string(dest.join("addon.json")).map_err(|e| e.to_string())?;
    AddonManifest::parse_json(&raw)
}

/// Cleanly removes an installed add-on and its rollback archive, leaving zero leftovers (`X4`).
pub fn uninstall_addon_in(id: &str, root: &Path) -> Result<(), String> {
    if !valid_addon_id(id) {
        return Err("invalid addon id".into());
    }
    let dest = root.join(id);
    if dest.exists() {
        std::fs::remove_dir_all(&dest).map_err(|e| format!("remove failed: {e}"))?;
    }
    let rb = root.join("_rollback").join(id);
    if rb.exists() {
        let _ = std::fs::remove_dir_all(&rb);
    }
    Ok(())
}

/// Lists all installed `.aetheraddon` manifests under `root`.
pub fn list_installed_in(root: &Path) -> Vec<(AddonManifest, bool)> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(root) else {
        return out;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if !p.is_dir() || name.starts_with('_') {
            continue;
        }
        if let Ok(raw) = std::fs::read_to_string(p.join("addon.json")) {
            if let Ok(m) = AddonManifest::parse_json(&raw) {
                let has_rollback = root.join("_rollback").join(&m.id).join("addon.json").is_file();
                out.push((m, has_rollback));
            }
        }
    }
    out.sort_few_by(|a, b| a.0.name.to_lowercase().cmp(&b.0.name.to_lowercase()));
    out
}

/// Generates a starter add-on scaffold (`X8`) for PowerShell, Python, Rust, or data-only packs.
pub fn scaffold_addon(dir: &Path, id: &str, kind: &str, lang: &str) -> Result<(), String> {
    if !valid_addon_id(id) {
        return Err(format!("invalid id '{id}'"));
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let (akind, cat, perms) = match kind {
        "rules" => (AddonKind::Data, AddonCategory::RulesPack, vec![]),
        "widget" => (AddonKind::Program, AddonCategory::WidgetPack, vec!["desktop.widget".into()]),
        _ => (AddonKind::Data, AddonCategory::GlobalTheme, vec![]),
    };
    let manifest = AddonManifest {
        schema: 2,
        id: id.into(),
        name: id.split('.').next_back().unwrap_or(id).replace(['-', '_'], " "),
        version: "1.0.0".into(),
        kind: akind,
        category: cat,
        author: "Your Name".into(),
        license: "MIT".into(),
        source_url: format!("https://github.com/example/{id}"),
        min_aether: "0.7.0".into(),
        description: "Created with `aether addon new`".into(),
        permissions: perms,
        files_sha256: BTreeMap::new(),
    };
    std::fs::write(dir.join("addon.json"), manifest.to_json()).map_err(|e| e.to_string())?;
    std::fs::write(
        dir.join("README.md"),
        format!("# {}\n\nBuilt for AetherRS 0.7.0 (`aether addon check .` / `aether addon pack .`).\n", manifest.name),
    )
    .map_err(|e| e.to_string())?;
    match kind {
        "rules" => {
            let sample = vec![Rule {
                id: format!("{id}.battery-calm"),
                name: "Battery saver under 25%".into(),
                enabled: true,
                trigger: Trigger::BatteryBelow(25),
                action: RuleAction::LiveWallPause,
            }];
            save_rules(&dir.join("rules.json"), &sample)?;
        }
        "widget" => match lang {
            "py" | "python" => {
                std::fs::write(
                    dir.join("widget.py"),
                    "import json\npayload = {\n  'v': 2, 'op': 'upsert', 'id': 'demo-py', 'title': 'Python Widget',\n  'nodes': [\n    {'type': 'header', 'title': 'Python v2 Widget', 'badge': 'v2'},\n    {'type': 'toggle', 'id': 'calm', 'label': 'Calm mode', 'checked': True},\n    {'type': 'canvas', 'w': 180, 'h': 32, 'ops': [{'op': 'round_rect', 'x': 4, 'y': 8, 'w': 120, 'h': 14, 'r': 7, 'accent': True, 'fill': True}]}\n  ]\n}\nwith open(r'\\\\.\\pipe\\aether-widgets', 'wb') as p:\n  p.write((json.dumps(payload) + '\\n').encode('utf-8'))\n",
                )
                .map_err(|e| e.to_string())?;
            }
            "rust" | "rs" => {
                std::fs::write(
                    dir.join("main.rs"),
                    "use aether_widget_sdk::{WidgetNode, WidgetSpec, CanvasOp};\nfn main() {\n    let mut spec = WidgetSpec::new(\"demo-rs\", \"Rust v2 Widget\");\n    spec.nodes.push(WidgetNode::header(\"Rust v2 Widget\", Some(\"Out-of-process\"), Some(\"v2\")));\n    spec.nodes.push(WidgetNode::Canvas { w: 180, h: 32, ops: vec![CanvasOp::RoundRect { x: 4.0, y: 8.0, w: 120.0, h: 14.0, r: 7.0, accent: true, fill: true }] });\n    let _ = aether_widget_sdk::publish(&spec);\n}\n",
                )
                .map_err(|e| e.to_string())?;
            }
            _ => {
                std::fs::write(
                    dir.join("widget.ps1"),
                    "$msg = '{\"v\":2,\"op\":\"upsert\",\"id\":\"demo-ps\",\"title\":\"PowerShell v2\",\"nodes\":[{\"type\":\"header\",\"title\":\"PowerShell v2\",\"badge\":\"Live\"},{\"type\":\"progress\",\"label\":\"Demo\",\"value\":\"75%\",\"percent\":75,\"accent\":true}]}'\n$pipe = New-Object System.IO.Pipes.NamedPipeClientStream('.', 'aether-widgets', [System.IO.Pipes.PipeDirection]::Out)\n$pipe.Connect(1000)\n$sw = New-Object System.IO.StreamWriter($pipe); $sw.WriteLine($msg); $sw.Flush(); $pipe.Dispose()\n",
                )
                .map_err(|e| e.to_string())?;
            }
        },
        _ => {
            std::fs::write(
                dir.join("theme.aethertheme"),
                "[meta]\nname=Custom Theme\nauthor=Your Name\nlicense=MIT\n[shell]\ntheme=1\ncorners=100\n",
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

// ============================================================================
// X9: Data-Only "If X, then Y" Automation Rules Engine (Zero Code Execution)
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trigger {
    BatteryBelow(u8),
    BatteryCharging,
    AcPower,
    TimeRange { start_min: u16, end_min: u16 },
    FullscreenApp,
    DndActive,
    NetworkMetered,
}

impl Trigger {
    pub fn as_str(&self) -> String {
        match self {
            Self::BatteryBelow(p) => format!("battery_below:{p}"),
            Self::BatteryCharging => "battery_charging".into(),
            Self::AcPower => "ac_power".into(),
            Self::TimeRange { start_min, end_min } => {
                format!("time_range:{:02}:{:02}-{:02}:{:02}", start_min / 60, start_min % 60, end_min / 60, end_min % 60)
            }
            Self::FullscreenApp => "fullscreen_app".into(),
            Self::DndActive => "dnd_active".into(),
            Self::NetworkMetered => "network_metered".into(),
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let t = s.trim().to_ascii_lowercase();
        if let Some(rest) = t.strip_prefix("battery_below:") {
            return Some(Self::BatteryBelow(rest.parse::<u8>().ok()?.clamp(5, 95)));
        }
        if let Some(rest) = t.strip_prefix("time_range:") {
            let (a, b) = rest.split_once('-')?;
            return Some(Self::TimeRange { start_min: parse_hhmm(a)?, end_min: parse_hhmm(b)? });
        }
        match t.as_str() {
            "battery_charging" => Some(Self::BatteryCharging),
            "ac_power" => Some(Self::AcPower),
            "fullscreen_app" => Some(Self::FullscreenApp),
            "dnd_active" => Some(Self::DndActive),
            "network_metered" => Some(Self::NetworkMetered),
            _ => None,
        }
    }

    pub fn human_label(&self) -> String {
        match self {
            Self::BatteryBelow(p) => format!("When battery drops below {p}%"),
            Self::BatteryCharging => "When battery is charging".into(),
            Self::AcPower => "When plugged into AC power".into(),
            Self::TimeRange { start_min, end_min } => {
                format!("Between {:02}:{:02} and {:02}:{:02}", start_min / 60, start_min % 60, end_min / 60, end_min % 60)
            }
            Self::FullscreenApp => "When a fullscreen app or game is active".into(),
            Self::DndActive => "When Do Not Disturb is active".into(),
            Self::NetworkMetered => "When on a metered network".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuleAction {
    LiveWallPause,
    LiveWallResume,
    ThemeDark,
    ThemeLight,
    DndOn,
    DndOff,
    PowerSaver,
    Notify(String),
}

impl RuleAction {
    pub fn as_str(&self) -> String {
        match self {
            Self::LiveWallPause => "livewall_pause".into(),
            Self::LiveWallResume => "livewall_resume".into(),
            Self::ThemeDark => "theme_dark".into(),
            Self::ThemeLight => "theme_light".into(),
            Self::DndOn => "dnd_on".into(),
            Self::DndOff => "dnd_off".into(),
            Self::PowerSaver => "power_saver".into(),
            Self::Notify(msg) => format!("notify:{msg}"),
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let t = s.trim();
        if let Some(msg) = t.strip_prefix("notify:") {
            return Some(Self::Notify(msg.chars().take(120).collect()));
        }
        match t.to_ascii_lowercase().as_str() {
            "livewall_pause" => Some(Self::LiveWallPause),
            "livewall_resume" => Some(Self::LiveWallResume),
            "theme_dark" => Some(Self::ThemeDark),
            "theme_light" => Some(Self::ThemeLight),
            "dnd_on" => Some(Self::DndOn),
            "dnd_off" => Some(Self::DndOff),
            "power_saver" => Some(Self::PowerSaver),
            _ => None,
        }
    }

    pub fn human_label(&self) -> String {
        match self {
            Self::LiveWallPause => "Pause Live Wallpaper".into(),
            Self::LiveWallResume => "Resume Live Wallpaper".into(),
            Self::ThemeDark => "Switch to Dark theme".into(),
            Self::ThemeLight => "Switch to Light theme".into(),
            Self::DndOn => "Turn on Do Not Disturb".into(),
            Self::DndOff => "Turn off Do Not Disturb".into(),
            Self::PowerSaver => "Enable Power Saver profile".into(),
            Self::Notify(m) => format!("Show notification: {m}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub trigger: Trigger,
    pub action: RuleAction,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SystemSnapshot {
    pub battery_pct: Option<u8>,
    pub on_ac: bool,
    pub minute_of_day: u16,
    pub fullscreen: bool,
    pub dnd: bool,
    pub metered: bool,
}

impl Trigger {
    /// Is the condition met at the moment?
    pub fn met(&self, snap: &SystemSnapshot) -> bool {
        match *self {
            Self::BatteryBelow(pct) => snap.battery_pct.is_some_and(|b| !snap.on_ac && b < pct),
            Self::BatteryCharging => snap.on_ac && snap.battery_pct.is_some_and(|b| b < 100),
            Self::AcPower => snap.on_ac,
            Self::TimeRange { start_min, end_min } => {
                if start_min <= end_min {
                    snap.minute_of_day >= start_min && snap.minute_of_day < end_min
                } else {
                    // Spans midnight (e.g. 22:00 - 06:00).
                    snap.minute_of_day >= start_min || snap.minute_of_day < end_min
                }
            }
            Self::FullscreenApp => snap.fullscreen,
            Self::DndActive => snap.dnd,
            Self::NetworkMetered => snap.metered,
        }
    }
}

impl RuleAction {
    /// Makes sense only as long as the condition is met, so it ends with it.
    pub fn lasts(&self) -> bool {
        matches!(self, Self::LiveWallPause | Self::DndOn | Self::PowerSaver)
    }
}

/// What the rules ask for after a look at the PC.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Step {
    /// Conditions that began.
    pub start: Vec<RuleAction>,
    /// What a rule holds and no condition asks for any more.
    pub end: Vec<RuleAction>,
}

/// `met`: the answer of the last look for each rule, brought up to date. `held`: the actions that a rule began and
/// that still last, as words with commas.
pub fn step(rules: &[Rule], snap: &SystemSnapshot, met: &mut Vec<(String, bool)>, held: &str) -> Step {
    let mut out = Step::default();
    let mut wanted: Vec<&RuleAction> = Vec::new();
    for r in rules.iter().filter(|r| r.enabled) {
        let now = r.trigger.met(snap);
        let before = match met.iter_mut().find(|(id, _)| *id == r.id) {
            Some((_, was)) => Some(std::mem::replace(was, now)),
            None => {
                met.push((r.id.clone(), now));
                None
            }
        };
        if !now {
            continue;
        }
        wanted.push(&r.action);
        // A message tells that something began. At the start of the shell nothing did.
        let begins = if matches!(r.action, RuleAction::Notify(_)) { before == Some(false) } else { before != Some(true) };
        let holds = r.action.lasts() && held.split(',').any(|w| w == r.action.as_str());
        if begins && !holds && !out.start.contains(&r.action) {
            out.start.push(r.action.clone());
        }
    }
    out.end = held.split(',').filter_map(RuleAction::parse).filter(|a| a.lasts() && !wanted.contains(&a)).collect();
    out
}

/// Built-in starter rules (OFF by default so zero unsolicited behavior happens until user toggles them on).
pub fn default_rules() -> Vec<Rule> {
    vec![
        Rule {
            id: "aether.low-battery-wall".into(),
            name: "Battery below 20% → Pause Live Wallpaper".into(),
            enabled: false,
            trigger: Trigger::BatteryBelow(20),
            action: RuleAction::LiveWallPause,
        },
        Rule {
            id: "aether.night-dark".into(),
            name: "Night hours (22:00–06:00) → Dark theme".into(),
            enabled: false,
            trigger: Trigger::TimeRange { start_min: 22 * 60, end_min: 6 * 60 },
            action: RuleAction::ThemeDark,
        },
        Rule {
            id: "aether.fullscreen-dnd".into(),
            name: "Fullscreen app or game → Do Not Disturb".into(),
            enabled: false,
            trigger: Trigger::FullscreenApp,
            action: RuleAction::DndOn,
        },
        Rule {
            id: "aether.ac-resume-wall".into(),
            name: "Plugged into AC power → Resume Live Wallpaper".into(),
            enabled: false,
            trigger: Trigger::AcPower,
            action: RuleAction::LiveWallResume,
        },
    ]
}

pub fn rules_path() -> PathBuf {
    addons_root().join("rules.json")
}

pub fn load_rules(path: &Path) -> Vec<Rule> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return default_rules();
    };
    let parsed = parse_rules_json(&raw);
    if parsed.is_empty() { default_rules() } else { parsed }
}

pub fn save_rules(path: &Path, rules: &[Rule]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut out = String::from("{\n  \"schema\": 2,\n  \"rules\": [\n");
    for (i, r) in rules.iter().enumerate() {
        let comma = if i + 1 < rules.len() { "," } else { "" };
        out.push_str(&format!(
            "    {{\"id\":\"{}\",\"name\":\"{}\",\"enabled\":{},\"trigger\":\"{}\",\"action\":\"{}\"}}{comma}\n",
            esc(&r.id),
            esc(&r.name),
            if r.enabled { "true" } else { "false" },
            esc(&r.trigger.as_str()),
            esc(&r.action.as_str()),
        ));
    }
    out.push_str("  ]\n}\n");
    std::fs::write(path, out).map_err(|e| format!("save_rules: {e}"))
}

pub fn parse_rules_json(src: &str) -> Vec<Rule> {
    let mut out = Vec::new();
    for line in src.lines() {
        let t = line.trim();
        if !t.starts_with('{') || !t.contains("\"trigger\"") {
            continue;
        }
        let Ok(m) = parse_flat_json(t) else { continue };
        let Some(trigger) = m.get("trigger").and_then(|s| Trigger::parse(s)) else { continue };
        let Some(action) = m.get("action").and_then(|s| RuleAction::parse(s)) else { continue };
        let id = m.get("id").cloned().unwrap_or_else(|| format!("rule.{}", out.len() + 1));
        let name = m.get("name").cloned().unwrap_or_else(|| format!("{} → {}", trigger.human_label(), action.human_label()));
        let enabled = m.get("enabled").is_some_and(|v| v == "true");
        out.push(Rule { id, name, enabled, trigger, action });
    }
    out
}

pub fn toggle_rule(rule_id: &str) -> Option<bool> {
    let path = rules_path();
    let mut rules = load_rules(&path);
    let r = rules.iter_mut().find(|r| r.id == rule_id)?;
    r.enabled = !r.enabled;
    let state = r.enabled;
    let _ = save_rules(&path, &rules);
    Some(state)
}

// ============================================================================
// X6 / P4: Store catalog that works offline
// ============================================================================

#[derive(Clone, Debug)]
pub struct CatalogItem {
    pub id: &'static str,
    pub name: &'static str,
    pub version: &'static str,
    pub category: AddonCategory,
    pub kind: AddonKind,
    pub author: &'static str,
    pub license: &'static str,
    pub summary: &'static str,
    /// Built-in action target: theme preset name, icon/cursor frame, sound scheme, widget id, or rule id.
    pub target: &'static str,
}

/// Curated offline-first Store catalog (all Apache-2.0 / MIT data-only packs — zero third-party copyrighted assets).
pub const STORE_CATALOG: &[CatalogItem] = &[
    CatalogItem {
        id: "aether.aether-horizon",
        name: "Aether Horizon",
        version: "1.0.0",
        category: AddonCategory::GlobalTheme,
        kind: AddonKind::Data,
        author: "AetherRS",
        license: "Apache-2.0",
        summary: "Full bottom taskbar & balanced cards",
        target: "Aether Horizon",
    },
    CatalogItem {
        id: "aether.aether-mist",
        name: "Aether Mist",
        version: "1.0.0",
        category: AddonCategory::GlobalTheme,
        kind: AddonKind::Data,
        author: "AetherRS",
        license: "Apache-2.0",
        summary: "Top bar, floating dock & airy glass",
        target: "Aether Mist",
    },
    CatalogItem {
        id: "aether.aether-stratos",
        name: "Aether Stratos",
        version: "1.0.0",
        category: AddonCategory::GlobalTheme,
        kind: AddonKind::Data,
        author: "AetherRS",
        license: "Apache-2.0",
        summary: "Dual floating panels & live telemetry",
        target: "Aether Stratos",
    },
    CatalogItem {
        id: "aether.aether-dusk",
        name: "Aether Dusk",
        version: "1.0.0",
        category: AddonCategory::GlobalTheme,
        kind: AddonKind::Data,
        author: "AetherRS",
        license: "Apache-2.0",
        summary: "Left vertical dock & calm focus",
        target: "Aether Dusk",
    },
    CatalogItem {
        id: "aether.aether-aurora",
        name: "Aether Aurora",
        version: "1.0.0",
        category: AddonCategory::GlobalTheme,
        kind: AddonKind::Data,
        author: "AetherRS",
        license: "Apache-2.0",
        summary: "Segmented top pills & command bar",
        target: "Aether Aurora",
    },
    CatalogItem {
        id: "aether.midnight-obsidian",
        name: "Midnight Obsidian",
        version: "1.0.0",
        category: AddonCategory::GlobalTheme,
        kind: AddonKind::Data,
        author: "AetherRS",
        license: "Apache-2.0",
        summary: "Deep dark surfaces with indigo accents and a floating dock.",
        target: "Midnight Obsidian",
    },
    CatalogItem {
        id: "aether.nordic-calm",
        name: "Nordic Calm",
        version: "1.0.0",
        category: AddonCategory::GlobalTheme,
        kind: AddonKind::Data,
        author: "AetherRS",
        license: "Apache-2.0",
        summary: "Low-glare cool slate with sky-blue accents for long sessions.",
        target: "Nordic Calm",
    },
    CatalogItem {
        id: "aether.familiar-classic",
        name: "Familiar Classic",
        version: "1.0.0",
        category: AddonCategory::GlobalTheme,
        kind: AddonKind::Data,
        author: "AetherRS",
        license: "Apache-2.0",
        summary: "Classic bottom taskbar without a notch.",
        target: "Familiar Classic",
    },
    CatalogItem {
        id: "aether.squircle-icons",
        name: "Uniform Squircle Icon Frame",
        version: "1.0.0",
        category: AddonCategory::IconTheme,
        kind: AddonKind::Data,
        author: "AetherRS",
        license: "Apache-2.0",
        summary: "Wraps un-themed third-party app icons in a consistent squircle frame without modifying app binaries.",
        target: "iconframe:1",
    },
    CatalogItem {
        id: "aether.circle-icons",
        name: "Uniform Circle Icon Frame",
        version: "1.0.0",
        category: AddonCategory::IconTheme,
        kind: AddonKind::Data,
        author: "AetherRS",
        license: "Apache-2.0",
        summary: "Wraps un-themed icons in clean circular tiles; reversible anytime in one click.",
        target: "iconframe:3",
    },
    CatalogItem {
        id: "aether.calm-sounds",
        name: "Aether Calm Sound Pack",
        version: "1.0.0",
        category: AddonCategory::SoundTheme,
        kind: AddonKind::Data,
        author: "AetherRS",
        license: "Apache-2.0",
        summary: "Synthesized gentle harmonic notification and interaction cues (zero audio file bloat).",
        target: "sounds:1",
    },
    CatalogItem {
        id: "aether.flipclock-widget",
        name: "Flip Clock & Developer Suite",
        version: "1.0.0",
        category: AddonCategory::WidgetPack,
        kind: AddonKind::Data,
        author: "AetherRS",
        license: "Apache-2.0",
        summary: "Enables Desktop Widgets with Flip Clock, Quick Search, and Developer Info cards.",
        target: "widgets:1",
    },
    CatalogItem {
        id: "aether.battery-rules",
        name: "Laptop Battery & Focus Rules",
        version: "1.0.0",
        category: AddonCategory::RulesPack,
        kind: AddonKind::Data,
        author: "AetherRS",
        license: "Apache-2.0",
        summary: "Data-only automation pack: pauses Live Wallpaper below 20% battery and enables DND in fullscreen.",
        target: "rulepack:battery",
    },
];

/// Installs/activates a built-in curated Store catalog item into the local Store & live settings (`X6`).
pub fn apply_catalog_item(item: &CatalogItem) -> Result<String, String> {
    let store = aether_core::ini::IniStore::new();
    if let Some(rest) = item.target.strip_prefix("iconframe:") {
        let _ = store.set("shell", "iconframe", rest);
        return Ok(format!("Applied {} (re-open icons or switch theme to refresh)", item.name));
    }
    if let Some(rest) = item.target.strip_prefix("sounds:") {
        let _ = store.set("shell", "sounds", rest);
        return Ok(format!("Enabled {}", item.name));
    }
    if let Some(rest) = item.target.strip_prefix("widgets:") {
        let _ = store.set("shell", "widgets", rest);
        return Ok(format!("Enabled {}", item.name));
    }
    if item.target == "rulepack:battery" {
        let path = rules_path();
        let mut rules = load_rules(&path);
        for r in &mut rules {
            if r.id == "aether.low-battery-wall" || r.id == "aether.fullscreen-dnd" {
                r.enabled = true;
            }
        }
        save_rules(&path, &rules)?;
        return Ok("Enabled Laptop Battery & Focus automation rules".into());
    }
    // Global theme preset
    Ok(format!("theme:{}", item.target))
}

// ============================================================================
// Internal Helpers: Minimal ZIP reader, recursive copy, JSON micro-parsers
// ============================================================================

fn read_zip_entries(zip: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    aether_zip::unzip_bytes(zip, 512, 32 * 1024 * 1024)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

fn parse_hhmm(s: &str) -> Option<u16> {
    let (h, m) = s.trim().split_once(':')?;
    let hh = h.parse::<u16>().ok()?;
    let mm = m.parse::<u16>().ok()?;
    if hh < 24 && mm < 60 { Some(hh * 60 + mm) } else { None }
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c => o.push(c),
        }
    }
    o
}

fn unesc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('"') => o.push('"'),
                Some('\\') => o.push('\\'),
                Some('n') => o.push('\n'),
                Some('r') => o.push('\r'),
                Some('t') => o.push('\t'),
                Some(x) => o.push(x),
                None => break,
            }
        } else {
            o.push(c);
        }
    }
    o
}

/// Extracts top-level scalar string/number/bool fields from a JSON object.
fn parse_flat_json(src: &str) -> Result<BTreeMap<String, String>, String> {
    let bytes = src.as_bytes();
    let mut i = 0;
    let skip_ws = |i: &mut usize| {
        while *i < bytes.len() && bytes[*i].is_ascii_whitespace() {
            *i += 1;
        }
    };
    skip_ws(&mut i);
    if bytes.get(i) != Some(&b'{') {
        return Err("expected JSON object".into());
    }
    i += 1;
    let mut map = BTreeMap::new();
    while i < bytes.len() {
        skip_ws(&mut i);
        if bytes.get(i) == Some(&b'}') {
            break;
        }
        let key = read_json_str(bytes, &mut i)?;
        skip_ws(&mut i);
        if bytes.get(i) != Some(&b':') {
            return Err("expected ':'".into());
        }
        i += 1;
        skip_ws(&mut i);
        match bytes.get(i).copied() {
            Some(b'"') => {
                let val = read_json_str(bytes, &mut i)?;
                map.insert(key, val);
            }
            Some(b'[') => skip_balanced(bytes, &mut i, b'[', b']'),
            Some(b'{') => skip_balanced(bytes, &mut i, b'{', b'}'),
            Some(_) => {
                let start = i;
                while i < bytes.len() && !matches!(bytes[i], b',' | b'}' | b'\r' | b'\n') {
                    i += 1;
                }
                map.insert(key, src[start..i].trim().to_string());
            }
            None => break,
        }
        skip_ws(&mut i);
        if bytes.get(i) == Some(&b',') {
            i += 1;
        }
    }
    Ok(map)
}

fn read_json_str(bytes: &[u8], i: &mut usize) -> Result<String, String> {
    if bytes.get(*i) != Some(&b'"') {
        return Err("expected '\"'".into());
    }
    *i += 1;
    let start = *i;
    let mut escaped = false;
    while *i < bytes.len() {
        let b = bytes[*i];
        if escaped {
            escaped = false;
        } else if b == b'\\' {
            escaped = true;
        } else if b == b'"' {
            let s = std::str::from_utf8(&bytes[start..*i]).map_err(|_| "bad utf8")?;
            *i += 1;
            return Ok(unesc(s));
        }
        *i += 1;
    }
    Err("unterminated JSON string".into())
}

fn skip_balanced(bytes: &[u8], i: &mut usize, open: u8, close: u8) {
    let mut depth = 0usize;
    let mut in_str = false;
    let mut esc_next = false;
    while *i < bytes.len() {
        let b = bytes[*i];
        *i += 1;
        if in_str {
            if esc_next {
                esc_next = false;
            } else if b == b'\\' {
                esc_next = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        if b == b'"' {
            in_str = true;
        } else if b == open {
            depth += 1;
        } else if b == close {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                break;
            }
        }
    }
}

fn parse_json_str_array(src: &str, key: &str) -> Vec<String> {
    let pat = format!("\"{key}\"");
    let Some(pos) = src.find(&pat) else { return Vec::new() };
    let rest = &src[pos + pat.len()..];
    let Some(lb) = rest.find('[') else { return Vec::new() };
    let bytes = rest.as_bytes();
    let mut i = lb + 1;
    let mut out = Vec::new();
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
            i += 1;
        }
        if bytes.get(i) == Some(&b']') {
            break;
        }
        if let Ok(s) = read_json_str(bytes, &mut i) {
            out.push(s);
        } else {
            break;
        }
    }
    out
}

fn parse_json_str_object(src: &str, key: &str) -> BTreeMap<String, String> {
    let pat = format!("\"{key}\"");
    let Some(pos) = src.find(&pat) else { return BTreeMap::new() };
    let rest = &src[pos + pat.len()..];
    let Some(lb) = rest.find('{') else { return BTreeMap::new() };
    parse_flat_json(&rest[lb..]).unwrap_or_default()
}
