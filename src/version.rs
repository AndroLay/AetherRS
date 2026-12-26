//! Single-source AetherRS version, build number, release channel, build date, and update comparison.
//!
//! All values derive from `Cargo.toml` (`[workspace.package] version`) plus build-time metadata emitted
//! by `build.rs` (`AETHER_BUILD_NUM`, `AETHER_GIT_SHA`, `AETHER_BUILD_DATE`, `AETHER_CHANNEL`).

/// Semantic version from `Cargo.toml` (e.g. `"0.7.0"`).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Monotonic numeric build count emitted by `build.rs` (from `git rev-list --count HEAD`, or `0`).
pub const BUILD_NUM: u32 = match u32::from_str_radix(env!("AETHER_BUILD_NUM"), 10) {
    Ok(n) => n,
    Err(_) => 0,
};

/// Short git commit hash emitted by `build.rs` (e.g. `"b153c55"`).
pub const GIT_SHA: &str = env!("AETHER_GIT_SHA");

/// UTC build date `YYYY-MM-DD` emitted by `build.rs`.
pub const BUILD_DATE: &str = env!("AETHER_BUILD_DATE");

/// Release channel: `"stable"` for official GitHub releases, `"preview"` for pre-release builds.
pub const CHANNEL: &str = env!("AETHER_CHANNEL");

/// True when this build is a pre-release (`preview`, `beta`, `rc`, `dev`, `alpha`).
pub fn is_prerelease() -> bool {
    !CHANNEL.eq_ignore_ascii_case("stable")
}

/// Concise human-readable version string for About, Settings, Installer, and logs.
pub fn display_full() -> String {
    if BUILD_NUM > 0 {
        format!("{VERSION} (build {BUILD_NUM} · {CHANNEL} · {BUILD_DATE})")
    } else {
        format!("{VERSION} ({CHANNEL} · {BUILD_DATE})")
    }
}

/// Short badge string for headers and window footers.
pub fn display_short() -> String {
    if is_prerelease() && BUILD_NUM > 0 {
        format!("v{VERSION} {CHANNEL} #{BUILD_NUM}")
    } else {
        format!("v{VERSION}")
    }
}

/// Parse `"v0.7.0"`, `"0.7.0-preview.1234"`, or `"0.7.0+build.1234"` into:
/// `(major, minor, patch, is_prerelease_tag, optional_build_num)`.
pub fn parse_release_tag(tag: &str) -> Option<(u32, u32, u32, bool, Option<u32>)> {
    let trimmed = tag.trim().trim_start_matches(['v', 'V']);
    let (core, rest) = match trimmed.find(['-', '+']) {
        Some(pos) => (&trimmed[..pos], Some(&trimmed[pos..])),
        None => (trimmed, None),
    };
    let mut parts = core.split('.');
    let maj: u32 = parts.next()?.parse().ok()?;
    let min: u32 = parts.next()?.parse().ok()?;
    let pat: u32 = parts.next()?.parse().ok()?;
    let (tag_pre, tag_build) = if let Some(r) = rest {
        let low = r.to_ascii_lowercase();
        let pre = low.starts_with('-')
            && (low.contains("pre")
                || low.contains("beta")
                || low.contains("alpha")
                || low.contains("rc")
                || low.contains("dev"));
        // Extract trailing numeric build identifier if present (e.g. `-preview.42` or `+build.42`).
        let num = r
            .rsplit(|c: char| !c.is_ascii_digit())
            .find(|s| !s.is_empty())
            .and_then(|s| s.parse::<u32>().ok());
        (pre, num)
    } else {
        (false, None)
    };
    Some((maj, min, pat, tag_pre, tag_build))
}

/// Compare a remote GitHub release tag against this running build.
///
/// Crucially, when this build is a pre-release `0.7.0` (`CHANNEL != "stable"`), an official final
/// `v0.7.0` release tag IS offered as an update even though the `(0, 7, 0)` semver numbers match!
pub fn is_newer_than_current(latest_tag: &str) -> bool {
    is_newer_than(VERSION, is_prerelease(), BUILD_NUM, latest_tag)
}

pub fn is_newer_than(cur_ver: &str, cur_pre: bool, cur_build: u32, latest_tag: &str) -> bool {
    let Some((cm, cn, cp, _, _)) = parse_release_tag(cur_ver) else {
        return false;
    };
    let Some((lm, ln, lp, lat_pre, lat_build)) = parse_release_tag(latest_tag) else {
        return false;
    };
    match (lm, ln, lp).cmp(&(cm, cn, cp)) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => {
            // Same major.minor.patch:
            // 1) Pre-release -> final stable release is ALWAYS an upgrade!
            if cur_pre && !lat_pre {
                return true;
            }
            // 2) Stable -> pre-release of same version is never an upgrade.
            if !cur_pre && lat_pre {
                return false;
            }
            // 3) Both same channel: compare build number when remote provides one.
            lat_build.is_some_and(|lb| lb > cur_build)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prerelease_070_receives_final_070_update() {
        assert!(is_newer_than("0.7.0", true, 450, "v0.7.0"));
        assert!(is_newer_than("0.7.0", true, 450, "0.7.0"));
        assert!(!is_newer_than("0.7.0", false, 450, "v0.7.0"));
        assert!(is_newer_than("0.7.0", true, 450, "v0.7.0-preview.451"));
        assert!(!is_newer_than("0.7.0", true, 450, "v0.7.0-preview.450"));
        assert!(is_newer_than("0.7.0", false, 450, "v0.7.1"));
        assert!(!is_newer_than("0.7.0", false, 450, "v0.6.1"));
    }
}
