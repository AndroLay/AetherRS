//! AetherRS transitional root library facade during §8 true modular migration.
//! All Layer 0/1 shared logic lives in `crates/*`; app clusters migrate to `apps/*` across Langkah 2–7.

#![allow(dead_code, unused_imports, unused_variables, non_snake_case, non_upper_case_globals)]

// ---- Layer 0: `aether-core` ----
pub use aether_core as core;
pub use aether_core::{
    app_frame, canvas, crash, envs, fmt, ini, lang, lazy, log, procs, profile, reg, sync,
    text_edit, wide,
};
pub use aether_core::{w12_lazy, w12_lazy_void};

// ---- Layer 1: `aether-schema` (pure zero-Win32) ----
pub use aether_schema::{
    bar_plan, cal_logic, diag, dock_logic, downloads, events as schema_events, gesture_logic,
    gov_logic, kite as sky, media_calm, nl_json, start_lists, stophosts, switcher_logic,
    tasks_logic, themepack, ui_logic, vdfile, version, why, widget_logic,
};

// ---- Layer 1: `aether-index` (zero-UI search & AEPCIX02 Deflate index) ----
pub use aether_index::{fm_logic, pcindex};

// ---- Layer 1: `aether-shell-core` (OS services, shell IPC, policies, events, RPC) ----
pub use aether_shell_core::{
    addon_sandbox, addon_store, addons, apps, apps_triggers, audio_outputs, battery, cal_oauth,
    diag_bundle, events, focus, form, gamebar, guide, handlers, logon_task, notif_db, personal_cfg,
    picfile, places, printers, qs_link, qs_ops, query, rpc as shell_rpc, search, shell_ipc,
    terminal_shell, to_windows, tones, uwp_cleanup, wall_library, watch, wifi, win_components,
    win_widgets_policy, NEW_VERSION,
};

// ---- Layer 1: Zero-dependency SDKs & data crates ----
pub use aether_ical as ical;
pub use aether_island_sdk as island_sdk;
pub use aether_theme as theme;
pub use aether_tz as tz;
pub use aether_widget_sdk as widget_sdk;

// ---- App modules (migrating to `apps/aether-*` in Langkah 2..7) ----
// `aether-utilities` (taskmgr, cleanup, tools, calc, clock, copy_dlg, recorder, fastsearch, camera, volmixer)
// detached in Langkah 2! Thin compat namespaces below re-export shared Layer 1 primitives for remaining root modules/tests.
pub mod calc {
    pub use aether_shell_core::calc_engine as engine;
    pub use aether_shell_core::calc_fx as fx;
}
pub mod cleanup {
    pub use aether_shell_core::cleanup_scan as scan;
}
pub mod copy_dlg {
    pub use aether_shell_core::file_locks as problem;
    pub use aether_shell_core::file_locks::undo_journal_path;
}
pub mod fastsearch {
    pub use aether_index::live::{
        filter_query_matches, filter_query_matches_with_size, find_live, fixed_drive_letters,
        has_ext, match_token_core, pc_roots, Found,
    };
    pub use aether_index::query::{
        contains_icase, fold_char, is_bulk, is_noise, name_relevance, split_query_tokens,
    };
}
pub mod taskmgr {
    pub use aether_shell_core::app_icons as icons;
    pub mod model {
        pub use aether_core::pe_info::version_field;
    }
}
pub mod tools {
    pub use aether_shell_core::img;
    pub use aether_shell_core::qr;
}
// `aether-studio` (notepad, photos, media, snip) detached in Langkah 3!
pub use aether_shell_core::icon_convert;
pub mod media {
    pub use aether_schema::{AUDIO_EXTS as AUDIO, VIDEO_EXTS as VIDEO};
    pub use aether_shell_core::media_engine as engine;
    pub use aether_shell_core::media_meta as meta;
}
pub mod snip {
    pub use aether_core::pe_info::screenshot_dir;
}
// `aether-files` (34.6k LOC) detached in Langkah 4! Thin compat namespace for shell/apps_triggers until Langkah 7.
pub mod files {
    pub use aether_index::content;
    pub use aether_shell_core::explorer_takeover as takeover;
    pub use aether_shell_core::fx_model as model;
    pub use aether_shell_core::picker_watch as picker;
}

// `aether-cli` (`aether.exe`) detached in Langkah 5!
pub mod agent {
    pub use aether_shell_core::agent_json as json;
    pub use aether_shell_core::agent_link as link;
}

// `aether-settings` detached in Langkah 6; `aether-surfaces` & `aether-shell` detached in Langkah 7!
// Root `src/` now holds zero monolith code and will be retired into a pure `[workspace]` manifest in Langkah 8.
