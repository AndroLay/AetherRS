//! AetherRS lightweight native utilities cluster (detached from root `aether-rs`).

#![deny(dead_code, unused_imports, unused_variables)]

pub use aether_core::{
    app_frame, canvas, crash, dialogs, envs, fmt, ini, lang, lazy, log, pe_info, proc, procs,
    profile, reg, sync, text_edit, wide,
};
pub use aether_index::{content, pcindex};
pub use aether_schema::widget_logic;

pub mod calc;
pub mod calendar;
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
