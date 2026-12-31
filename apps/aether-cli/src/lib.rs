//! AetherRS headless CLI & MCP server (`aether.exe`) — detached completely from root `aether-rs`.

#![deny(clippy::undocumented_unsafe_blocks)]
#![deny(dead_code, unused_imports, unused_variables)]

pub use aether_core::{fmt, ini, log, proc, reg, wide};

pub mod agent;
