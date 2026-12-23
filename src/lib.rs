//! Pustaka inti AetherRS (port Rust dari sumber C++/C di `..\AetherRS`).
//!
//! Aturan penulisan ada di `CONVENTIONS.md`; pemetaan file C++ -> modul Rust
//! ada di `PORT-MAP.md`. Modul di bawah ini diisi bertahap oleh pemilik masing-masing.

#![allow(dead_code, unused_imports, unused_variables, non_snake_case, non_upper_case_globals)]

/// Foundational zero-bloat primitives (`app_frame`, `canvas`, `crash`, `fmt`, `ini`, `log`, `reg`, `sync`, `wide`).
pub use aether_core as core;
pub use aether_core::app_frame;
pub use aether_core::text_edit;
pub use aether_core::canvas;
pub use aether_core::crash;
pub use aether_core::fmt;
pub use aether_core::ini;
pub use aether_core::lang;
pub use aether_core::log;
pub use aether_core::reg;
pub use aether_core::sync;
pub use aether_core::wide;
pub mod shell_ipc;
pub mod agent;
/// Prelaunched/cloaked UWP splash window dismissal before Explorer teardown.
pub mod uwp_cleanup;

// Modul logika murni (tanpa Win32 UI); punya tes paritas di `tests/`.
pub mod query;
pub mod search;
pub mod nl_json;
pub mod start_lists;
pub mod ui_logic;
pub mod cal_logic;
pub mod gesture_logic;
pub mod dock_logic;
pub mod switcher_logic;
pub mod widget_logic;
pub mod places;
pub mod tasks_logic;
pub mod media_calm;
pub mod downloads;
pub mod stophosts;
pub mod diag;
pub mod lazy;
pub mod vdfile;
pub mod fm_logic;
pub mod gov_logic;

// Shell (UI Win32/D2D).
pub mod shell;

// Aplikasi berkas (aetherfiles).
pub mod files;
pub mod aether_settings;
pub(crate) mod terminal_shell;

// Pengganti aplikasi sistem Windows (versi AetherRS).
pub mod taskmgr;
pub mod notif_db;
pub(crate) mod picfile;
pub mod photos;
/// Media Player (`aethermedia.exe`).
pub mod media;
/// Disk Cleanup & Storage (`aethercleanup.exe`).
pub mod cleanup;
/// Multi-tab Notepad (`aethernotepad.exe`).
pub mod notepad;
/// Calculator (`aethercalc.exe`).
pub mod calc;
/// Clock (`aetherclock.exe`).
pub mod clock;
/// Snipping Tool editor (`aethersnip.exe`).
pub mod snip;
/// Paint (`aetherpaint.exe`).
pub mod paint;
/// Volume Mixer (`aethervolmixer.exe`).
pub mod volmixer;
/// File Copy/Move Progress Dialog (`aethercopy.exe`).
pub mod copy_dlg;
/// System & MMC Tools (`aetheradmin.exe`: Services, Event Viewer, Registry, Devices, Disks).
pub mod admin;
/// Updates of Windows and of installed programs (Settings > Updates).
pub mod updates;
/// Fast File Search (`aethersearch.exe`).
pub mod fastsearch;
pub mod pcindex;
/// Sound Recorder (`aetherrecorder.exe`).
pub mod recorder;
/// Camera (`aethercam.exe`).
pub mod camera;
/// Per-user Installer & Uninstaller (`aethersetup.exe`).
pub mod installer;
/// The moving sky with the kite, for the installer and AetherRS Settings.
pub mod sky;
/// Switches, routing, and file-handler registration for the AetherRS apps.
pub mod apps;
/// Re-export of the modular Aether Island Activity Engine & Named Pipe SDK.
pub use aether_island_sdk as island_sdk;
/// Re-export of the zero-dependency wallpaper-adaptive theme & contrast crate.
pub use aether_theme as theme;
/// Re-export of the zero-dependency universal Windows time-zone & clock formatter crate.
pub use aether_tz as tz;
/// Re-export of the zero-dependency RFC 5545 iCalendar parser (Google/Outlook/iCloud .ics).
pub use aether_ical as ical;
/// Re-export of the zero-dependency Desktop Widget SDK, declarative UI nodes, and board layout engine.
pub use aether_widget_sdk as widget_sdk;
