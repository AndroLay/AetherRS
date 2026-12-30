//! Widgets of other programs, which send their contents over a pipe.

use std::sync::{Mutex, OnceLock};
use aether_widget_sdk::{PIPE_NAME, WidgetEnvelope};
use crate::ids::WM_W12_WIDGET_IPC;
use crate::pipe_server::{Pipe, PipeServer};
use crate::prelude::*;
use crate::session::QUITTING;
use crate::win::MSG;
use super::board::widgets_save;
use super::feeds::feeds_deliver;
use super::refresh::invalidate_widget_by_id;
use super::state::WG;

// ---- IPC thread queue ----
/// What arrived, each with the program that sent it.
static IPC_QUEUE: OnceLock<Mutex<Vec<(String, WidgetEnvelope)>>> = OnceLock::new();

fn ipc_queue() -> &'static Mutex<Vec<(String, WidgetEnvelope)>> {
    IPC_QUEUE.get_or_init(|| Mutex::new(Vec::new()))
}

static PIPE: Mutex<Option<PipeServer>> = Mutex::new(None);

/// Programs can send widgets as long as the desktop shows them.
pub fn widgets_pipe(open: bool) {
    let mut pipe = PIPE.lock().unwrap_or_else(|e| e.into_inner());
    if !open {
        *pipe = None;
    } else if pipe.is_none() && !QUITTING.get() {
        let most = aether_widget_sdk::MAX_IPC_LINE_BYTES_V2;
        *pipe = PipeServer::start(Pipe { name: PIPE_NAME, thread: "aether-widget-ipc", stack: 128 * 1024, buffer: most, most }, received);
    }
}

/// What one program sent, on the thread of the pipe.
fn received(pid: u32, data: &[u8]) {
    let Some(who) = aether_shell_core::addons::admit(pid, aether_shell_core::addons::Place::Desktop) else { return };
    let mut pushed = false;
    for line in String::from_utf8_lossy(data).lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        match WidgetEnvelope::parse_json_line(trimmed) {
            Ok(env) => {
                if let Ok(mut q) = ipc_queue().lock() {
                    if q.len() < 64 {
                        q.push((who.path.clone(), env));
                        pushed = true;
                    }
                }
            }
            Err(_) => {
                aether_shell_core::addons::record_failure(&who.path, &who.name, "Malformed widget IPC payload");
            }
        }
    }
    let mh = MSG.get();
    if pushed && !mh.0.is_null() {
        // SAFETY: our message window; fails harmlessly when it is gone.
        let _ = unsafe { PostMessageW(Some(mh), WM_W12_WIDGET_IPC, WPARAM(0), LPARAM(0)) };
    }
}

/// Process queued external SDK widget envelopes on the UI thread (`WM_W12_WIDGET_IPC`).
pub fn widgets_drop_switched_off() {
    let gone: Vec<String> = WG.owners.borrow().iter().filter(|o| !aether_shell_core::addons::stays(&o.1, aether_shell_core::addons::Place::Desktop)).map(|o| o.0.clone()).collect();
    if !gone.is_empty() {
        WG.owners.borrow_mut().retain(|o| !gone.contains(&o.0));
        WG.external.borrow_mut().retain(|e| !gone.contains(&e.id));
        crate::hooks::relayout();
    }
}

/// Process queued external SDK widget envelopes on the UI thread (`WM_W12_WIDGET_IPC`).
pub fn widgets_handle_ipc() {
    feeds_deliver();
    let batch: Vec<(String, WidgetEnvelope)> = match ipc_queue().lock() {
        Ok(mut q) => q.drain(..).collect(),
        Err(_) => return,
    };
    if batch.is_empty() {
        return;
    }
    let mut need_relayout = false;
    let mut updated_ids: Vec<String> = Vec::new();
    for (from, env) in batch {
        match env {
            WidgetEnvelope::Upsert(spec) => {
                let id = spec.id.clone();
                {
                    // A program has its own widgets, and only a few of them.
                    let mut owners = WG.owners.borrow_mut();
                    match owners.iter().find(|o| o.0 == id) {
                        Some(o) if o.1 != from => continue,
                        Some(_) => {}
                        None if owners.iter().filter(|o| o.1 == from).count() >= aether_shell_core::addons::WIDGETS => continue,
                        None => owners.push((id.clone(), from)),
                    }
                }
                {
                    let mut b = WG.board.borrow_mut();
                    let pl = b.ensure(&id, true);
                    pl.enabled = true;
                    if let Some(st) = spec.style {
                        pl.style = st;
                    }
                }
                let mut exts = WG.external.borrow_mut();
                if let Some(pos) = exts.iter().position(|e| e.id == id) {
                    let size_changed = exts[pos].size != spec.size;
                    exts[pos] = spec;
                    if size_changed {
                        need_relayout = true;
                    }
                } else {
                    exts.push(spec);
                    need_relayout = true;
                }
                updated_ids.push(id);
            }
            WidgetEnvelope::Remove { id } => {
                if !WG.owners.borrow().iter().any(|o| o.0 == id && o.1 == from) {
                    continue;
                }
                WG.owners.borrow_mut().retain(|o| o.0 != id);
                WG.external.borrow_mut().retain(|e| e.id != id);
                need_relayout = true;
            }
            WidgetEnvelope::ClearExternal => {
                // Only what this program sent itself.
                let mine: Vec<String> = WG.owners.borrow().iter().filter(|o| o.1 == from).map(|o| o.0.clone()).collect();
                WG.owners.borrow_mut().retain(|o| o.1 != from);
                WG.external.borrow_mut().retain(|e| !mine.contains(&e.id));
                need_relayout = true;
            }
        }
    }
    if need_relayout {
        widgets_save();
        crate::hooks::relayout();
    } else {
        for id in updated_ids {
            invalidate_widget_by_id(&id);
        }
    }
}
