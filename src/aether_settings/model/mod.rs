//! AetherRS Settings model — modular domain split:
//! - schema: page/item definitions, enums, and search matching
//! - win_bg: 2-way Windows Personalization wallpaper/solid/slideshow/fit sync
//! - proc_ctrl: Store, process control, Smart RAM Presets, startup & action dispatch
//! - sys_actions: power plans, display metrics, audio mute & radio toggles

pub mod proc_ctrl;
pub mod schema;
pub mod sys_actions;
pub mod win_bg;

pub use proc_ctrl::*;
pub use schema::*;
pub use sys_actions::*;
pub use win_bg::*;
