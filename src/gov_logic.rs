//! Pure configuration and pressure-tier logic for the AetherRS Resource Governor (`aethergov.exe`).
//!
//! Reads the `[governor]` section of `settings.ini` so RAM thresholds, scan interval, and
//! EcoQoS / RAM / GPU throttling toggles can be configured easily from AetherRS Settings.

use std::path::Path;

pub const GB: u64 = 1024 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GovernorProfile {
    Off,
    Light,
    Balanced,
    Aggressive,
}

impl GovernorProfile {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" | "disabled" | "0" => Self::Off,
            "light" | "low" => Self::Light,
            "aggressive" | "high" | "strict" => Self::Aggressive,
            _ => Self::Balanced,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Light => "Light (1.5 GB)",
            Self::Balanced => "Balanced (2.5 GB)",
            Self::Aggressive => "Aggressive (4.0 GB)",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GovernorConfig {
    pub profile: GovernorProfile,
    /// Available RAM below this threshold (in bytes) activates pressure tier 1.
    pub pressure_bytes: u64,
    /// Available RAM below this threshold (in bytes) activates emergency tier 2.
    pub emergency_bytes: u64,
    /// Number of visible top-level windows that activates pressure tier 1.
    pub window_threshold: usize,
    /// Apply Windows EcoQoS CPU power throttling to background processes.
    pub eco_qos: bool,
    /// Lower memory priority for background processes.
    pub mem_priority: bool,
    /// Lower GPU scheduling priority for background processes.
    pub gpu_priority: bool,
    /// Loop interval in seconds.
    pub interval_sec: u64,
}

impl Default for GovernorConfig {
    fn default() -> Self {
        Self::from_profile(GovernorProfile::Balanced)
    }
}

impl GovernorConfig {
    pub fn from_profile(profile: GovernorProfile) -> Self {
        let (pressure_tenths, emergency_tenths, window_threshold) = match profile {
            GovernorProfile::Off => (0, 0, usize::MAX),
            GovernorProfile::Light => (15, 8, 16),
            GovernorProfile::Balanced => (25, 12, 12),
            GovernorProfile::Aggressive => (40, 18, 8),
        };
        Self {
            profile,
            pressure_bytes: (GB * pressure_tenths) / 10,
            emergency_bytes: (GB * emergency_tenths) / 10,
            window_threshold,
            eco_qos: true,
            mem_priority: true,
            gpu_priority: true,
            interval_sec: 5,
        }
    }

    pub fn from_ini_str(content: &str) -> Self {
        let mut in_gov = false;
        let mut profile = None;
        let mut eco_qos = None;
        let mut mem_priority = None;
        let mut gpu_priority = None;
        let mut interval = None;

        for raw_line in content.lines() {
            let line = raw_line.trim().trim_start_matches('\u{feff}');
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                in_gov = line[1..line.len() - 1].trim().eq_ignore_ascii_case("governor");
                continue;
            }
            if !in_gov {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let key = k.trim().to_ascii_lowercase();
                let val = v.trim();
                match key.as_str() {
                    "profile" => profile = Some(val.to_string()),
                    "eco_qos" => eco_qos = Some(parse_bool(val, true)),
                    "mem_priority" => mem_priority = Some(parse_bool(val, true)),
                    "gpu_priority" => gpu_priority = Some(parse_bool(val, true)),
                    "interval" => interval = val.parse::<u64>().ok(),
                    _ => {}
                }
            }
        }

        let prof = profile.as_deref().map(GovernorProfile::parse).unwrap_or(GovernorProfile::Balanced);
        let mut cfg = Self::from_profile(prof);
        if let Some(v) = eco_qos {
            cfg.eco_qos = v;
        }
        if let Some(v) = mem_priority {
            cfg.mem_priority = v;
        }
        if let Some(v) = gpu_priority {
            cfg.gpu_priority = v;
        }
        if let Some(s) = interval {
            cfg.interval_sec = s.clamp(2, 60);
        }
        cfg
    }

    pub fn load_from_ini(path: &Path) -> Self {
        let Ok(bytes) = std::fs::read(path) else {
            return Self::default();
        };
        let text = decode_ini_bytes(&bytes);
        Self::from_ini_str(&text)
    }

    /// Compute pressure tier: `0` = normal (or Off), `1` = pressure, `2` = emergency.
    pub fn tier_for(&self, avail_bytes: u64, open_windows: usize) -> usize {
        if self.profile == GovernorProfile::Off {
            return 0;
        }
        if avail_bytes < self.emergency_bytes {
            2
        } else if avail_bytes < self.pressure_bytes || open_windows >= self.window_threshold {
            1
        } else {
            0
        }
    }
}

fn parse_bool(raw: &str, default: bool) -> bool {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => true,
        "0" | "false" | "no" | "off" => false,
        _ => default,
    }
}

fn decode_ini_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) && bytes.len() >= 2 {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else if bytes.starts_with(&[0xFE, 0xFF]) && bytes.len() >= 2 {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}
