//! AetherRS lightweight native utilities cluster (detached from root `aether-rs`).

#![allow(dead_code, unused_imports, unused_variables, non_snake_case, non_upper_case_globals)]

pub use aether_core::{
    app_frame, canvas, crash, dialogs, envs, fmt, ini, lang, lazy, log, pe_info, proc, procs,
    profile, reg, sync, text_edit, wide,
};
pub use aether_index::{content, pcindex};
pub use aether_schema::widget_logic;
pub use aether_shell_core::{
    agent_json, agent_link, app_icons, apps, calc_engine, calc_fx, cleanup_scan, cleanup_walk,
    file_locks, file_ops, focus, guide, img, picfile, places, qr, rpc, shell_ipc, to_windows,
    tones,
};

pub mod calc;
pub mod camera;
pub mod chrome;
pub mod cleanup;
pub mod clock;
pub mod copy_dlg;
pub mod fastsearch;
pub mod recorder;
pub mod rpc_handlers;
pub mod taskmgr;
pub mod tools;
pub mod volmixer;
