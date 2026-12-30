//! AetherRS media & content apps cluster (`aetherphotos`, `aethermedia`, `aethernotepad`, `aethersnip`)
//! — detached completely from root `aether-rs`.

#![deny(dead_code, unused_imports, unused_variables)]

pub use aether_core::{
    app_frame, canvas, crash, dialogs, fmt, ini, lang, log, pe_info, proc, reg, sync, text_edit,
    wide,
};
pub use aether_schema::themepack;

pub mod media;
pub mod notepad;
pub mod photos;
pub mod rpc_handlers;
pub mod snip;
