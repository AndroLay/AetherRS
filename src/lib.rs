//! AetherRS's core library.
//! Every program in `src/bin` is a thin entry point; what it does lives in the modules below.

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

// Plain logic (no Win32); its tests are in `tests/`.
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
pub mod bar_plan;
pub mod places;
pub mod envs;
pub mod focus;
pub mod tones;
pub mod themepack;
pub mod icon_convert;
pub mod wifi;
pub mod tasks_logic;
pub mod media_calm;
pub mod downloads;
pub mod stophosts;
pub mod diag;
pub mod lazy;
pub mod vdfile;
pub mod fm_logic;
pub mod gov_logic;
pub mod guide;
pub mod addon_store;
pub mod addon_sandbox;

// Shell (UI Win32/D2D).
pub mod shell;

// The file manager (aetherfiles).
pub mod files;
pub mod form;
pub mod aether_settings;
pub(crate) mod terminal_shell;

// AetherRS's versions of the Windows system apps.
pub mod taskmgr;
pub mod notif_db;
pub(crate) mod picfile;
pub mod photos;
pub mod profile;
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
/// AetherRS Store (`aetherstore.exe` — KDE Plasma Discover-inspired local & preview store).
pub mod store_app;
/// Snipping Tool editor (`aethersnip.exe`).
pub mod snip;
/// Live wallpaper (`aetherwall.exe`).
pub mod livewall;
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
pub mod apps_triggers;
pub mod watch;
pub mod procs;
pub mod to_windows;
pub mod why;
pub mod addons;
pub mod logon_task;
pub mod handlers;
pub mod gamebar;
pub mod printers;
pub mod version;
pub mod win_components;
pub mod win_widgets_policy;
/// Daily utility tools (`aethertools.exe`: PDF reader/merge/split, WIA scanner + OCR, personal backup, QR reader/generator).
pub mod tools;
/// Pictures and videos the user collected for the desktop.
pub mod wall_library;
/// What the battery can still hold.
pub mod battery;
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
