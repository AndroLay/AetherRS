//! Timers in the notch: one line for each that runs, with buttons. A button writes a line into our own pipe, and that
//! becomes a message for the window.

use super::{fmt_hms, Ringing, TimerItem};
use aether_island_sdk::{send_to_island, Activity, ActivityCategory, ActivityPriority, WireMessage};
use std::collections::HashMap;
use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{ReadFile, PIPE_ACCESS_INBOUND};
use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// A button was pressed: WPARAM = which, LPARAM = the number of the timer.
pub const MSG: u32 = WM_APP + 0x62;
pub const TOGGLE: usize = 1;
pub const MORE: usize = 2;
pub const STOP: usize = 3;
const PREFIX: &str = "aetherclock:";
/// What rings has a place of its own, above the timers.
const RINGS: u32 = 0;

#[derive(Default)]
pub struct Link {
    /// What each line showed last (number of the timer, text), to send only what is new.
    shown: HashMap<u32, String>,
    pipe: Option<String>,
}

/// The number and the button in a line from the notch: {"id":"aetherclock:7","action_id":"stop"}
pub fn read_answer(line: &str) -> Option<(usize, u32)> {
    let j = aether_shell_core::links::agent_json::Json::parse(line.trim()).ok()?;
    let id = j.get("id").str()?.strip_prefix(PREFIX)?.parse().ok()?;
    let what = match j.get("action_id").str()? {
        "toggle" => TOGGLE,
        "more" => MORE,
        "stop" => STOP,
        _ => return None,
    };
    Some((what, id))
}

/// Wait for buttons as long as the program lives.
fn listen(name: &str, hwnd: HWND) {
    let (name, to) = (HSTRING::from(name), hwnd.0 as isize);
    let _ = std::thread::Builder::new().name("notch-buttons".into()).spawn(move || {
        // SAFETY: a pipe of our own, for programs on this PC only; the buffer and its length belong together.
        unsafe {
            let p = CreateNamedPipeW(&name, PIPE_ACCESS_INBOUND, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 0, 1024, 0, None);
            if p.is_invalid() {
                return;
            }
            loop {
                // An error means that somebody was quicker than we were: the pipe is connected already.
                let _ = ConnectNamedPipe(p, None);
                let (mut buf, mut n) = ([0u8; 512], 0u32);
                let ok = ReadFile(p, Some(&mut buf), Some(&mut n), None).is_ok();
                let _ = DisconnectNamedPipe(p);
                if !ok {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                if let Some((what, id)) = std::str::from_utf8(&buf[..n as usize]).ok().and_then(read_answer) {
                    if PostMessageW(Some(HWND(to as *mut _)), MSG, WPARAM(what), LPARAM(id as isize)).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(p);
        }
    });
}

impl Link {
    /// Show what runs and what rings; take away the rest.
    pub fn show(&mut self, hwnd: HWND, timers: &[TimerItem], ringing: Option<Ringing>, says: Option<&str>) {
        let mut now: Vec<(u32, String, Activity)> = Vec::new();
        if let (Some(r), Some(says)) = (ringing, says) {
            let mut a = Activity::new(format!("{PREFIX}{RINGS}"), "Clock", says).priority(ActivityPriority::Urgent);
            a = a.action("stop", crate::lang::tr("Stop"));
            if r != Ringing::Focus {
                a = a.action("more", crate::lang::tr("5 more minutes"));
            }
            now.push((RINGS, says.to_string(), a));
        }
        for t in timers.iter().filter(|t| t.running) {
            let left = fmt_hms(t.rem_ms);
            let a = Activity::new(format!("{PREFIX}{}", t.id), "Clock", t.name.as_str())
                .priority(ActivityPriority::High)
                .subtitle(left.clone())
                .badge(left.clone())
                .progress(1.0 - (t.rem_ms as f32 / t.total_ms.max(1) as f32).clamp(0.0, 1.0))
                // Should this program end without a word, its lines go by themselves.
                .transient_ms(4000)
                .action("toggle", crate::lang::tr("Pause"))
                .action("more", crate::lang::tr("+1 min"))
                .action("stop", crate::lang::tr("Stop"));
            now.push((t.id, left, a));
        }
        if now.is_empty() && self.shown.is_empty() {
            return;
        }
        if self.pipe.is_none() && !now.is_empty() {
            let name = format!(r"\\.\pipe\aetherclock-{}", std::process::id());
            listen(&name, hwnd);
            self.pipe = Some(name);
        }
        let gone: Vec<u32> = self.shown.keys().copied().filter(|k| !now.iter().any(|n| n.0 == *k)).collect();
        for id in gone {
            self.shown.remove(&id);
            let _ = send_to_island(&WireMessage::Dismiss { id: format!("{PREFIX}{id}") });
        }
        for (id, text, a) in now {
            if self.shown.get(&id) == Some(&text) {
                continue;
            }
            self.shown.insert(id, text);
            let a = a.category(ActivityCategory::Timer).deep_link("app:clock").reply_pipe(self.pipe.clone().unwrap_or_default());
            let _ = send_to_island(&WireMessage::Upsert(a));
        }
    }

    pub fn clear(&mut self) {
        for (id, _) in self.shown.drain() {
            let _ = send_to_island(&WireMessage::Dismiss { id: format!("{PREFIX}{id}") });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_of_the_notch_are_read() {
        let ev = aether_island_sdk::ActivityCallbackEvent { id: "aetherclock:7".into(), action_id: "more".into() };
        assert_eq!(read_answer(&ev.to_json_line()), Some((MORE, 7)));
        for bad in ["", "{}", r#"{"id":"other:7","action_id":"stop"}"#, r#"{"id":"aetherclock:7","action_id":"format"}"#] {
            assert_eq!(read_answer(bad), None, "{bad}");
        }
    }
}
