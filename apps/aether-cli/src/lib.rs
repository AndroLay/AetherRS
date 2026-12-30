//! AetherRS headless CLI & MCP server (`aether.exe`) — detached completely from root `aether-rs`.

#![deny(dead_code, unused_imports, unused_variables)]

pub use aether_core::{fmt, ini, log, proc, reg, wide};
pub use aether_shell_core::{
    addon_sandbox, addon_store, addons, agent_json, agent_link, apps, apps_triggers, diag_bundle,
    file_locks, guide, handlers, places, rpc, shell_ipc,
};

pub mod calc {
    pub use aether_shell_core::calc_engine as engine;
}
pub mod copy_dlg {
    pub use aether_shell_core::file_locks as problem;
}

pub mod agent;
