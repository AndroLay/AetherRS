//! AetherRS Settings model — modular domain split:
//! - schema: page/item definitions, enums, and search matching
//! - win_bg: 2-way Windows Personalization wallpaper/solid/slideshow/fit sync
//! - proc_ctrl: Store, process control, Smart RAM Presets, startup & action dispatch
//! - sys_actions: power plans, display metrics, audio mute & radio toggles

pub mod about_info;
pub mod clock;
pub mod default_apps;
pub mod gallery;
pub mod net_info;
pub mod notch_editor;
pub mod perf_stats;
pub mod power;
pub mod privacy;
pub mod privacy_activity;
pub mod quick;
pub mod proc_ctrl;
pub mod schema;
pub mod setup;
pub mod spaces;
pub mod start_pic;
pub mod simple;
pub mod storage;
pub mod sys_actions;
pub mod themes;
pub mod win_bg;
pub mod win_parity;
pub mod windows;
pub mod winlist;

pub use gallery::{gallery, in_use, use_gallery_picture, use_video, video_in_use, videos};
pub use power::*;
pub use privacy::*;
pub use quick::{PcChoice, PcSwitch};
pub use proc_ctrl::*;
pub use schema::*;
pub use sys_actions::*;
pub use themes::{apply_theme, look, open_theme, save_theme, theme_items, Look as ThemeLook};
pub use win_bg::*;
