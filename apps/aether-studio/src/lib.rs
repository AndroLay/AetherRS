//! AetherRS media & content apps cluster (`aetherphotos`, `aethermedia`, `aethernotepad`, `aethersnip`)
//! — detached completely from root `aether-rs`.

#![allow(dead_code, unused_imports, unused_variables, non_snake_case, non_upper_case_globals)]

pub use aether_core::{
    app_frame, canvas, crash, dialogs, fmt, ini, lang, log, pe_info, proc, reg, sync, text_edit,
    wide,
};
pub use aether_schema::themepack;
pub use aether_shell_core::{
    agent_json, agent_link, apps, file_ops, guide, icon_convert, img, media_engine, media_meta,
    picfile, rpc, shell_ipc,
};

pub mod media;
pub mod notepad;
pub mod photos;
pub mod rpc_handlers;
pub mod snip;
