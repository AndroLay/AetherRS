//! AetherRS File Explorer library (isolated `panic = "unwind"` crate, detached from root `aether-rs`).

#![deny(dead_code, unused_imports, unused_variables)]

pub use aether_core::{
    app_frame, canvas, crash, dialogs, envs, fmt, ini, lang, log, pe_info, proc, reg, sync,
    text_edit, wide,
};
pub use aether_index::{content, fm_logic, pcindex};
pub use aether_schema::widget_logic;

pub mod media {
    pub use aether_schema::{AUDIO_EXTS as AUDIO, VIDEO_EXTS as VIDEO};
}
pub mod taskmgr {
    pub mod model {
        pub use aether_core::pe_info::version_field;
    }
}

pub mod files;
