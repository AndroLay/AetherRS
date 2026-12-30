//! Widgets of other programs, which send their contents over a pipe.

use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::PIPE_ACCESS_INBOUND;
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, NAMED_PIPE_MODE, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use aether_widget_sdk::{PIPE_NAME, WidgetEnvelope};
use crate::ids::WM_W12_WIDGET_IPC;
use crate::prelude::*;
use crate::session::QUITTING;
use crate::win::MSG;
use super::board::widgets_save;
use super::feeds::feeds_deliver;
use super::refresh::invalidate_widget_by_id;
use super::state::WG;

// ---- IPC thread queue ----
static IPC_STARTED: AtomicBool = AtomicBool::new(false);
/// What arrived, each with the program that sent it.
static IPC_QUEUE: OnceLock<Mutex<Vec<(String, WidgetEnvelope)>>> = OnceLock::new();

fn ipc_queue() -> &'static Mutex<Vec<(String, WidgetEnvelope)>> {
    IPC_QUEUE.get_or_init(|| Mutex::new(Vec::new()))
}

/// Start the blocking Named Pipe listener thread once when desktop widgets are enabled.
pub fn widgets_start_ipc() {
    if IPC_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("aether-widget-ipc".into())
        .stack_size(128 * 1024)
        .spawn(widget_pipe_loop);
}

fn widget_pipe_loop() {
    let pipe_w = to_wide_z(PIPE_NAME);
    // Without the list of who may send, Windows' default rights would apply: rather no pipe at all.
    let Some(sec) = crate::shell_ipc::CurrentUserPipeSec::build() else {
        IPC_STARTED.store(false, Ordering::SeqCst);
        return;
    };
    loop {
        if QUITTING.get() {
            break;
        }
        let h = unsafe {
            CreateNamedPipeW(
                pcw(&pipe_w),
                PIPE_ACCESS_INBOUND,
                NAMED_PIPE_MODE(
                    PIPE_TYPE_BYTE.0
                        | PIPE_READMODE_BYTE.0
                        | PIPE_WAIT.0
                        | PIPE_REJECT_REMOTE_CLIENTS.0,
                ),
                PIPE_UNLIMITED_INSTANCES,
                0,
                aether_widget_sdk::MAX_IPC_LINE_BYTES_V2 as u32,
                0,
                Some(sec.as_ptr()),
            )
        };
        if h == INVALID_HANDLE_VALUE || h.0.is_null() {
            std::thread::sleep(std::time::Duration::from_secs(2));
            continue;
        }
        let connected = match unsafe { ConnectNamedPipe(h, None) } {
            Ok(()) => true,
            Err(e) => e.code() == windows::core::HRESULT::from_win32(ERROR_PIPE_CONNECTED.0),
        };
        if connected && !QUITTING.get() {
            let data = crate::shell_ipc::read_client(h, aether_widget_sdk::MAX_IPC_LINE_BYTES_V2, crate::shell_ipc::CLIENT_MS);
            let mut pid = 0u32;
            // SAFETY: the pipe is open; `pid` lives for the call.
            let _ = unsafe { windows::Win32::System::Pipes::GetNamedPipeClientProcessId(h, &mut pid) };
            let who = crate::addons::admit(pid, crate::addons::Place::Desktop);
            let text = if who.is_some() { String::from_utf8_lossy(&data) } else { "".into() };
            let mut pushed = false;
            for line in text.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                match WidgetEnvelope::parse_json_line(trimmed) {
                    Ok(env) => {
                        if let Ok(mut q) = ipc_queue().lock() {
                            if q.len() < 64 {
                                q.push((who.as_ref().map(|p| p.path.clone()).unwrap_or_default(), env));
                                pushed = true;
                            }
                        }
                    }
                    Err(_) => {
                        if let Some(ref p) = who {
                            crate::addons::record_failure(&p.path, &p.name, "Malformed widget IPC payload");
                        }
                    }
                }
            }
            if pushed {
                let mh = MSG.get();
                if !mh.0.is_null() {
                    let _ = unsafe { PostMessageW(Some(mh), WM_W12_WIDGET_IPC, WPARAM(0), LPARAM(0)) };
                }
            }
        }
        let _ = unsafe { DisconnectNamedPipe(h) };
        let _ = unsafe { CloseHandle(h) };
    }
}

/// Process queued external SDK widget envelopes on the UI thread (`WM_W12_WIDGET_IPC`).
pub fn widgets_drop_switched_off() {
    let gone: Vec<String> = WG.owners.borrow().iter().filter(|o| !crate::addons::stays(&o.1, crate::addons::Place::Desktop)).map(|o| o.0.clone()).collect();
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
                        None if owners.iter().filter(|o| o.1 == from).count() >= crate::addons::WIDGETS => continue,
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
