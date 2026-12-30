//! What Windows Explorer does for other programs while it does not run: the taskbar and desktop objects they ask for, and
//! what apps from the Store need to start.

pub mod desktop;
pub mod immersive;
pub mod stop_hosts;
pub mod store_host;
pub mod store_watch;
pub mod taskbar_api;
pub mod virtual_desktops;
pub mod wallpaper;
