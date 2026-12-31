//! Aether Island SDK (`aether-island-sdk`).
//!
//! Lightweight, zero-dependency contract and Activity Engine shared between:
//! - AetherRS built-in apps (`aethershell`, `aetherfiles`, `aetherclock`, `aethertaskmgr`, `aethercopy`)
//! - Standalone CLI bridge (`aether-island-ctl`)
//! - Third-party community plugins (Git, Docker, CI/CD, browsers, AI agents)
//!
//! Transport uses a local Windows Named Pipe (`\\.\pipe\aether-island`) with compact single-line
//! JSON envelopes so any language (Rust, Python, Node, Go, PowerShell) can publish live activities
//! with zero background polling.

#![forbid(unsafe_code)]

use std::collections::VecDeque;

/// Local Windows Named Pipe endpoint listened to by Aether Island.
pub const PIPE_NAME: &str = r"\\.\pipe\aether-island";

/// Protocol version carried in every wire envelope.
pub const PROTOCOL_VERSION: u32 = 1;

/// High-level domain category used for grouping, icons, and user filtering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityCategory {
    Media,
    Call,
    Timer,
    Transfer,
    System,
    Connectivity,
    Privacy,
    Gaming,
    Developer,
    AiAgent,
    Notification,
    Custom,
}

impl ActivityCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Media => "media",
            Self::Call => "call",
            Self::Timer => "timer",
            Self::Transfer => "transfer",
            Self::System => "system",
            Self::Connectivity => "connectivity",
            Self::Privacy => "privacy",
            Self::Gaming => "gaming",
            Self::Developer => "developer",
            Self::AiAgent => "ai-agent",
            Self::Notification => "notification",
            Self::Custom => "custom",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "media" | "audio" | "music" => Self::Media,
            "call" | "meeting" => Self::Call,
            "timer" | "stopwatch" | "pomodoro" | "clock" => Self::Timer,
            "transfer" | "download" | "upload" | "copy" => Self::Transfer,
            "system" | "hardware" | "perf" | "battery" => Self::System,
            "connectivity" | "network" | "bluetooth" | "usb" => Self::Connectivity,
            "privacy" | "security" | "mic" | "camera" => Self::Privacy,
            "gaming" | "game" => Self::Gaming,
            "developer" | "dev" | "git" | "build" | "docker" | "ci" => Self::Developer,
            "ai-agent" | "ai" | "agent" => Self::AiAgent,
            "notification" | "notif" => Self::Notification,
            _ => Self::Custom,
        }
    }
}

/// Priority controls ordering inside the Island stack and preemption of compact view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ActivityPriority {
    Low = 0,
    Normal = 1,
    High = 2,
    Urgent = 3,
}

impl ActivityPriority {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Normal => "normal",
            Self::High => "high",
            Self::Urgent => "urgent",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" => Self::Low,
            "high" => Self::High,
            "urgent" | "critical" => Self::Urgent,
            _ => Self::Normal,
        }
    }
}

/// Operational status of an activity (useful for transfers, builds, timers, and AI agents).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityState {
    Idle,
    Running,
    Thinking,
    WaitingApproval,
    Paused,
    Completed,
    Failed,
}

impl ActivityState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::Thinking => "thinking",
            Self::WaitingApproval => "waiting-approval",
            Self::Paused => "paused",
            Self::Completed => "completed",
            Self::Failed => "failed",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "idle" => Self::Idle,
            "thinking" | "preparing" => Self::Thinking,
            "waiting" | "waiting-approval" | "approval" => Self::WaitingApproval,
            "paused" => Self::Paused,
            "completed" | "done" | "ok" | "success" => Self::Completed,
            "failed" | "error" => Self::Failed,
            _ => Self::Running,
        }
    }
}

/// Lifecycle policy: persistent activities stay until dismissed or replaced; transient ones auto-dismiss.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityLifecycle {
    Persistent,
    Transient { ttl_ms: u32 },
}

/// Interactive action button exposed in Expanded mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityAction {
    pub id: String,
    pub label: String,
}

/// Single live activity displayed by Aether Island.
#[derive(Clone, Debug, PartialEq)]
pub struct Activity {
    pub id: String,
    pub app: String,
    pub category: ActivityCategory,
    pub priority: ActivityPriority,
    pub state: ActivityState,
    pub lifecycle: ActivityLifecycle,
    pub title: String,
    pub subtitle: String,
    pub badge: Option<String>,
    /// Optional completion fraction in `0.0..=1.0`.
    pub progress: Option<f32>,
    /// Optional RGB override; when `None`, Island uses AetherRS adaptive wallpaper/system accent.
    pub accent_rgb: Option<(u8, u8, u8)>,
    /// Optional URI/executable launched when the user clicks the activity.
    pub deep_link: Option<String>,
    /// Optional local Named Pipe path (`\\.\pipe\...`) for two-way action callbacks (IPC v2).
    pub reply_pipe: Option<String>,
    pub actions: Vec<ActivityAction>,
}

impl Activity {
    pub fn new(id: impl Into<String>, app: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            app: app.into(),
            category: ActivityCategory::Custom,
            priority: ActivityPriority::Normal,
            state: ActivityState::Running,
            lifecycle: ActivityLifecycle::Persistent,
            title: title.into(),
            subtitle: String::new(),
            badge: None,
            progress: None,
            accent_rgb: None,
            deep_link: None,
            reply_pipe: None,
            actions: Vec::new(),
        }
    }

    pub fn category(mut self, c: ActivityCategory) -> Self {
        self.category = c;
        self
    }

    pub fn priority(mut self, p: ActivityPriority) -> Self {
        self.priority = p;
        self
    }

    pub fn state(mut self, s: ActivityState) -> Self {
        self.state = s;
        self
    }

    pub fn transient_ms(mut self, ttl_ms: u32) -> Self {
        self.lifecycle = ActivityLifecycle::Transient { ttl_ms };
        self
    }

    pub fn subtitle(mut self, s: impl Into<String>) -> Self {
        self.subtitle = s.into();
        self
    }

    pub fn badge(mut self, s: impl Into<String>) -> Self {
        let s = s.into();
        self.badge = if s.is_empty() { None } else { Some(s) };
        self
    }

    pub fn progress(mut self, frac: f32) -> Self {
        self.progress = Some(frac.clamp(0.0, 1.0));
        self
    }

    pub fn deep_link(mut self, uri: impl Into<String>) -> Self {
        let uri = uri.into();
        self.deep_link = if uri.is_empty() { None } else { Some(uri) };
        self
    }

    pub fn reply_pipe(mut self, pipe: impl Into<String>) -> Self {
        let pipe = pipe.into();
        self.reply_pipe = if pipe.is_empty() { None } else { Some(pipe) };
        self
    }

    pub fn action(mut self, id: impl Into<String>, label: impl Into<String>) -> Self {
        self.actions.push(ActivityAction { id: id.into(), label: label.into() });
        self
    }
}

/// Callback event sent from Aether Island back to a producer's `reply_pipe` when a user clicks an action (IPC v2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityCallbackEvent {
    pub id: String,
    pub action_id: String,
}

impl ActivityCallbackEvent {
    pub fn to_json_line(&self) -> String {
        let mut out = String::with_capacity(96);
        out.push_str("{\"v\":2,\"ev\":\"action\",\"id\":");
        json_escape(&self.id, &mut out);
        out.push_str(",\"action_id\":");
        json_escape(&self.action_id, &mut out);
        out.push('}');
        out
    }
}

/// Wire message sent over `\\.\pipe\aether-island` (one compact JSON line per message).
#[derive(Clone, Debug, PartialEq)]
pub enum WireMessage {
    Upsert(Activity),
    Dismiss { id: String },
    ClearApp { app: String },
}

fn json_escape(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

impl WireMessage {
    /// Serialize to a single-line JSON string (zero external crate dependencies).
    pub fn to_json_line(&self) -> String {
        let mut out = String::with_capacity(256);
        out.push_str("{\"v\":");
        out.push_str(&PROTOCOL_VERSION.to_string());
        match self {
            WireMessage::Upsert(a) => {
                out.push_str(",\"op\":\"upsert\",\"id\":");
                json_escape(&a.id, &mut out);
                out.push_str(",\"app\":");
                json_escape(&a.app, &mut out);
                out.push_str(",\"category\":");
                json_escape(a.category.as_str(), &mut out);
                out.push_str(",\"priority\":");
                json_escape(a.priority.as_str(), &mut out);
                out.push_str(",\"state\":");
                json_escape(a.state.as_str(), &mut out);
                match a.lifecycle {
                    ActivityLifecycle::Persistent => out.push_str(",\"ttl_ms\":0"),
                    ActivityLifecycle::Transient { ttl_ms } => {
                        out.push_str(",\"ttl_ms\":");
                        out.push_str(&ttl_ms.to_string());
                    }
                }
                out.push_str(",\"title\":");
                json_escape(&a.title, &mut out);
                out.push_str(",\"subtitle\":");
                json_escape(&a.subtitle, &mut out);
                if let Some(b) = &a.badge {
                    out.push_str(",\"badge\":");
                    json_escape(b, &mut out);
                }
                if let Some(p) = a.progress {
                    use std::fmt::Write;
                    let _ = write!(out, ",\"progress\":{:.4}", p.clamp(0.0, 1.0));
                }
                if let Some((r, g, b)) = a.accent_rgb {
                    use std::fmt::Write;
                    let _ = write!(out, ",\"accent\":\"#{:02x}{:02x}{:02x}\"", r, g, b);
                }
                if let Some(link) = &a.deep_link {
                    out.push_str(",\"deep_link\":");
                    json_escape(link, &mut out);
                }
                if let Some(rp) = &a.reply_pipe {
                    out.push_str(",\"reply_pipe\":");
                    json_escape(rp, &mut out);
                }
                if !a.actions.is_empty() {
                    out.push_str(",\"actions\":[");
                    for (i, act) in a.actions.iter().enumerate() {
                        if i > 0 {
                            out.push(',');
                        }
                        out.push_str("{\"id\":");
                        json_escape(&act.id, &mut out);
                        out.push_str(",\"label\":");
                        json_escape(&act.label, &mut out);
                        out.push('}');
                    }
                    out.push(']');
                }
            }
            WireMessage::Dismiss { id } => {
                out.push_str(",\"op\":\"dismiss\",\"id\":");
                json_escape(id, &mut out);
            }
            WireMessage::ClearApp { app } => {
                out.push_str(",\"op\":\"clear_app\",\"app\":");
                json_escape(app, &mut out);
            }
        }
        out.push('}');
        out
    }
}

/// Presentation state of the Aether Island surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IslandViewMode {
    Hidden,
    Compact,
    Minimal,
    Expanded,
}

#[derive(Clone, Debug)]
struct ManagedEntry {
    activity: Activity,
    updated_ms: u64,
    expires_ms: Option<u64>,
}

/// Core event-driven Activity Engine: manages priority ordering, stacking, switching,
/// and deterministic auto-dismiss/auto-collapse without background polling threads.
#[derive(Clone, Debug)]
pub struct ActivityManager {
    entries: Vec<ManagedEntry>,
    pinned_id: Option<String>,
    expanded: bool,
    max_entries: usize,
    recent_dismissed: VecDeque<String>,
}

impl Default for ActivityManager {
    fn default() -> Self {
        Self::new(16)
    }
}

impl ActivityManager {
    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: Vec::new(),
            pinned_id: None,
            expanded: false,
            max_entries: max_entries.max(2),
            recent_dismissed: VecDeque::with_capacity(16),
        }
    }

    /// Insert or update an activity by `id` at timestamp `now_ms`.
    pub fn upsert(&mut self, activity: Activity, now_ms: u64) {
        let expires_ms = match activity.lifecycle {
            ActivityLifecycle::Persistent => None,
            ActivityLifecycle::Transient { ttl_ms } => Some(now_ms.saturating_add(ttl_ms.max(500) as u64)),
        };
        if let Some(slot) = self.entries.iter_mut().find(|e| e.activity.id == activity.id) {
            slot.activity = activity;
            slot.updated_ms = now_ms;
            slot.expires_ms = expires_ms;
        } else {
            if self.entries.len() >= self.max_entries {
                // Evict lowest-priority oldest entry so memory stays strictly bounded.
                if let Some((idx, _)) = self
                    .entries
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, e)| (e.activity.priority, e.updated_ms))
                {
                    self.entries.remove(idx);
                }
            }
            self.entries.push(ManagedEntry { activity, updated_ms: now_ms, expires_ms });
        }
        self.sort();
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Activity> {
        self.entries.iter_mut().find(|e| e.activity.id == id).map(|e| &mut e.activity)
    }

    pub fn dismiss(&mut self, id: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.activity.id != id);
        if self.pinned_id.as_deref() == Some(id) {
            self.pinned_id = None;
        }
        if self.entries.is_empty() {
            self.expanded = false;
        }
        let removed = self.entries.len() != before;
        if removed {
            if self.recent_dismissed.len() >= 16 {
                self.recent_dismissed.pop_front();
            }
            self.recent_dismissed.push_back(id.to_string());
        }
        removed
    }

    pub fn clear_app(&mut self, app: &str) -> usize {
        let before = self.entries.len();
        self.entries.retain(|e| !e.activity.app.eq_ignore_ascii_case(app));
        if let Some(pid) = &self.pinned_id {
            if !self.entries.iter().any(|e| &e.activity.id == pid) {
                self.pinned_id = None;
            }
        }
        if self.entries.is_empty() {
            self.expanded = false;
        }
        before - self.entries.len()
    }

    /// Expire transient activities at `now_ms`. Returns the number of removed items.
    pub fn expire(&mut self, now_ms: u64) -> usize {
        let before = self.entries.len();
        self.entries.retain(|e| e.expires_ms.map_or(true, |t| now_ms < t));
        if let Some(pid) = &self.pinned_id {
            if !self.entries.iter().any(|e| &e.activity.id == pid) {
                self.pinned_id = None;
            }
        }
        if self.entries.is_empty() {
            self.expanded = false;
        }
        before - self.entries.len()
    }

    /// Next expiration deadline in milliseconds (`None` if all activities are persistent).
    /// Allows the UI layer to schedule a single one-shot Win32 timer instead of polling.
    pub fn next_deadline_ms(&self) -> Option<u64> {
        self.entries.iter().filter_map(|e| e.expires_ms).min()
    }

    /// Primary activity shown in Compact / Expanded focus.
    pub fn primary(&self) -> Option<&Activity> {
        if let Some(pid) = &self.pinned_id {
            if let Some(e) = self.entries.iter().find(|e| &e.activity.id == pid) {
                return Some(&e.activity);
            }
        }
        self.entries.first().map(|e| &e.activity)
    }

    /// Secondary activity shown as Minimal detached pill when 2+ activities coexist.
    pub fn secondary(&self) -> Option<&Activity> {
        let primary_id = self.primary()?.id.as_str();
        self.entries.iter().find(|e| e.activity.id != primary_id).map(|e| &e.activity)
    }

    /// Cycle focus to the next activity in the stack.
    pub fn cycle_active(&mut self) -> Option<&Activity> {
        if self.entries.len() < 2 {
            return self.primary();
        }
        let cur_idx = self
            .pinned_id
            .as_deref()
            .and_then(|pid| self.entries.iter().position(|e| e.activity.id == pid))
            .unwrap_or(0);
        let next_idx = (cur_idx + 1) % self.entries.len();
        self.pinned_id = Some(self.entries[next_idx].activity.id.clone());
        self.primary()
    }

    pub fn set_expanded(&mut self, expanded: bool) {
        self.expanded = expanded && !self.entries.is_empty();
    }

    pub fn view_mode(&self) -> IslandViewMode {
        if self.entries.is_empty() {
            IslandViewMode::Hidden
        } else if self.expanded {
            IslandViewMode::Expanded
        } else if self.entries.len() >= 2 {
            IslandViewMode::Minimal
        } else {
            IslandViewMode::Compact
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn all(&self) -> Vec<&Activity> {
        self.entries.iter().map(|e| &e.activity).collect()
    }

    fn sort(&mut self) {
        // Higher priority first; Urgent WaitingApproval wins ties; newest update breaks ties.
        let order = |a: &ManagedEntry, b: &ManagedEntry| {
            b.activity
                .priority
                .cmp(&a.activity.priority)
                .then_with(|| {
                    let aw = a.activity.state == ActivityState::WaitingApproval;
                    let bw = b.activity.state == ActivityState::WaitingApproval;
                    bw.cmp(&aw)
                })
                .then_with(|| b.updated_ms.cmp(&a.updated_ms))
        };
        // There are never more than a few, and nearly always only one of them moves.
        for i in 1..self.entries.len() {
            let mut at = i;
            while at > 0 && order(&self.entries[at], &self.entries[at - 1]).is_lt() {
                self.entries.swap(at, at - 1);
                at -= 1;
            }
        }
    }
}

/// Send a `WireMessage` to the local Aether Island Named Pipe.
/// Returns `Ok(())` on delivery, or `Err(io::Error)` when the Island listener is not running
/// (callers should treat pipe-unavailable gracefully without crashing).
pub fn send_to_island(msg: &WireMessage) -> std::io::Result<()> {
    use std::fs::OpenOptions;
    use std::io::Write;
    let mut line = msg.to_json_line();
    line.push('\n');
    let mut pipe = OpenOptions::new().write(true).open(PIPE_NAME)?;
    pipe.write_all(line.as_bytes())?;
    pipe.flush()
}

/// Deliver an IPC v2 action callback to a local `\\.\pipe\...` reply endpoint.
pub fn send_action_callback(reply_pipe: &str, event: &ActivityCallbackEvent) -> std::io::Result<()> {
    use std::fs::OpenOptions;
    use std::io::Write;
    if !reply_pipe.starts_with(r"\\.\pipe\") || reply_pipe.len() > 160 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "reply_pipe must be a local \\\\.\\pipe\\ path",
        ));
    }
    let mut line = event.to_json_line();
    line.push('\n');
    let mut pipe = OpenOptions::new().write(true).open(reply_pipe)?;
    pipe.write_all(line.as_bytes())?;
    pipe.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_priority_stacking_and_cycle() {
        let mut mgr = ActivityManager::default();
        assert_eq!(mgr.view_mode(), IslandViewMode::Hidden);

        mgr.upsert(
            Activity::new("music", "spotify", "Now Playing")
                .category(ActivityCategory::Media)
                .priority(ActivityPriority::Normal),
            1000,
        );
        assert_eq!(mgr.view_mode(), IslandViewMode::Compact);
        assert_eq!(mgr.primary().unwrap().id, "music");

        mgr.upsert(
            Activity::new("agent", "codex", "Codex Agent")
                .category(ActivityCategory::AiAgent)
                .priority(ActivityPriority::High)
                .state(ActivityState::WaitingApproval)
                .subtitle("Approve migration?"),
            2000,
        );
        assert_eq!(mgr.view_mode(), IslandViewMode::Minimal);
        assert_eq!(mgr.primary().unwrap().id, "agent");
        assert_eq!(mgr.secondary().unwrap().id, "music");

        // Cycle switches focus without losing the other activity
        assert_eq!(mgr.cycle_active().unwrap().id, "music");
        assert_eq!(mgr.secondary().unwrap().id, "agent");
    }

    #[test]
    fn transient_auto_expire_and_next_deadline() {
        let mut mgr = ActivityManager::default();
        mgr.upsert(
            Activity::new("copy", "aether-files", "Copying 4 files")
                .category(ActivityCategory::Transfer)
                .progress(0.5)
                .transient_ms(3000),
            10_000,
        );
        assert_eq!(mgr.next_deadline_ms(), Some(13_000));
        assert_eq!(mgr.expire(12_999), 0);
        assert_eq!(mgr.expire(13_000), 1);
        assert!(mgr.is_empty());
        assert_eq!(mgr.view_mode(), IslandViewMode::Hidden);
    }

    #[test]
    fn wire_json_escapes_cleanly() {
        let act = Activity::new("build-1", "cargo", "Build \"AetherRS\"")
            .category(ActivityCategory::Developer)
            .state(ActivityState::Running)
            .progress(0.75)
            .action("cancel", "Cancel");
        let json = WireMessage::Upsert(act).to_json_line();
        assert!(json.contains("\"v\":1"));
        assert!(json.contains("\"op\":\"upsert\""));
        assert!(json.contains("\"title\":\"Build \\\"AetherRS\\\"\""));
        assert!(json.contains("\"progress\":0.7500"));
        assert!(json.contains("\"actions\":[{\"id\":\"cancel\",\"label\":\"Cancel\"}]"));
    }
}
