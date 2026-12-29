//! AetherRS File Explorer library (isolated `panic = "unwind"` crate, detached from root `aether-rs`).

#![allow(dead_code, unused_imports, unused_variables, non_snake_case, non_upper_case_globals)]

pub use aether_core::{
    app_frame, canvas, crash, dialogs, envs, fmt, ini, lang, log, pe_info, proc, reg, sync,
    text_edit, wide,
};
pub use aether_index::{content, fm_logic, pcindex};
pub use aether_schema::widget_logic;
pub use aether_shell_core::{
    agent_json, agent_link, apps, explorer_takeover, file_locks, file_ops, fx_model, guide,
    printers, search, shell_ipc, terminal_shell,
};

pub mod copy_dlg {
    pub use aether_shell_core::file_locks as problem;
    pub use aether_shell_core::file_locks::undo_journal_path;
}
pub mod fastsearch {
    pub use aether_index::live::{find_live, pc_roots};
    pub use aether_index::query::split_query_tokens;
}
pub mod media {
    pub use aether_schema::{AUDIO_EXTS as AUDIO, VIDEO_EXTS as VIDEO};
}
pub mod taskmgr {
    pub mod model {
        pub use aether_core::pe_info::version_field;
    }
}

pub mod files;
