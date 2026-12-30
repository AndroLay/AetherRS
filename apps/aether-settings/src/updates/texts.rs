//! What the page says about an update.

use crate::updates::kinds::{AppUpdate, Phase, Step};
use crate::updates::kinds;
use crate::updates::state::State;

/// Text next to "App updates".
pub fn apps_text(s: &State) -> String {
    match &s.apps {
        Phase::Idle => "See which installed apps have a newer version".into(),
        Phase::Checking => "Checking your apps…".into(),
        Phase::Failed(e) => e.clone(),
        Phase::Known if s.busy() => "Updating…".into(),
        Phase::Known => match s.open_ids().len() {
            0 => "Your apps are up to date".into(),
            1 => "1 app can be updated".into(),
            n => format!("{n} apps can be updated"),
        },
    }
}

/// Text next to one app: progress, result, or the versions.
pub fn app_text(s: &State, a: &AppUpdate) -> String {
    match s.step(&a.id) {
        Some(Step::Working(w)) => w.text.clone(),
        Some(Step::Paused(at)) => paused_text(*at),
        Some(Step::Done { restart: true }) => "Updated. Restart the PC to finish.".into(),
        Some(Step::Done { restart: false }) => format!("Updated to {}", a.to),
        Some(Step::Failed(e)) => e.clone(),
        None if a.to.is_empty() => format!("{} is installed, a newer version is available", a.from),
        None => format!("{} \u{2192} {}{}", a.from, a.to, if a.store { ", from the Microsoft Store" } else { "" }),
    }
}

fn percent(part: u16) -> u32 {
    (part as u32 + 5) / 10
}

pub fn paused_text(at: Option<u16>) -> String {
    match at {
        Some(p) if p > 0 => format!("Paused at {}%", percent(p)),
        _ => "Paused".into(),
    }
}

/// "Downloading, 43% of 280 MB". `size` in bytes, 0 = not known.
pub fn download_text(part: u16, size: u64) -> String {
    let mb = size as f64 / 1_048_576.0;
    let p = percent(part);
    match size {
        0 => format!("Downloading, {p}%"),
        _ if mb < 1.0 => format!("Downloading, {p}% of {} KB", size / 1024),
        _ if mb < 1000.0 => format!("Downloading, {p}% of {mb:.0} MB"),
        _ => format!("Downloading, {p}% of {:.1} GB", mb / 1024.0),
    }
}

/// "Downloading, 43% of 280 MB at 8.5 MB/s". `speed` in bytes per second, 0 = not known yet.
pub fn speed_text(part: u16, size: u64, speed: f64) -> String {
    if size == 0 || speed < 1.0 {
        return download_text(part, size);
    }
    let of = |b: f64| match b {
        b if b < 1_048_576.0 => format!("{:.0} KB", b / 1024.0),
        b if b < 10_485_760.0 => format!("{:.1} MB", b / 1_048_576.0),
        b if b < 1_048_576_000.0 => format!("{:.0} MB", b / 1_048_576.0),
        b => format!("{:.1} GB", b / 1_073_741_824.0),
    };
    format!("Downloading, {}% of {} at {}/s", percent(part), of(size as f64), of(speed))
}

/// Text next to one Windows update.
pub fn win_item_text(s: &State, title: &str, about: &str) -> String {
    match s.win_step_of(title) {
        Some(Step::Working(w)) => w.text.clone(),
        Some(Step::Paused(at)) => paused_text(*at),
        Some(Step::Done { .. }) => "Installed".into(),
        Some(Step::Failed(e)) => e.clone(),
        None => about.into(),
    }
}

/// Text next to "Windows Update". `restart` = an installed update waits for a restart.
pub fn win_text(s: &State, restart: bool) -> String {
    if let Some(w) = &s.win_step {
        return w.text.clone();
    }
    if let Some(t) = &s.win_result {
        return t.clone();
    }
    if restart {
        return "Restart the PC to finish an update".into();
    }
    match &s.win {
        Phase::Idle => "Security, feature and driver updates".into(),
        Phase::Checking => "Asking Windows Update. This can take a minute…".into(),
        Phase::Failed(e) => e.clone(),
        Phase::Known => match s.win_list.iter().filter(|u| !u.optional).count() {
            0 if s.win_list.is_empty() => "Windows is up to date".into(),
            0 => "Windows is up to date. Optional updates are listed below.".into(),
            1 => "1 update is ready to install".into(),
            n => format!("{n} updates are ready to install"),
        },
    }
}

/// Result line of the installing copy.
pub fn installed_text(r: &Result<kinds::Installed, String>) -> String {
    match r {
        Err(e) => e.clone(),
        Ok(i) if i.done + i.failed == 0 && i.stopped => "Paused. What was downloaded is kept.".into(),
        Ok(i) if i.done + i.failed == 0 => "There was nothing to install".into(),
        Ok(i) => {
            let mut t = match i.done {
                0 => String::new(),
                1 => "1 update installed.".into(),
                n => format!("{n} updates installed."),
            };
            if i.failed > 0 {
                let f = if i.failed == 1 { "1 update failed.".to_string() } else { format!("{} updates failed.", i.failed) };
                t = format!("{t} {f}").trim().to_string();
            }
            if i.restart { format!("{t} Restart the PC to finish.") } else { t }
        }
    }
}
