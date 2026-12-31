//! What is behind the icons: pictures, slideshow and Spotlight, our own live wallpaper, and wallpaper programs.

pub mod choice;
pub mod desk_picture;
pub mod glass_picture;
pub mod host;
pub mod live;
pub mod picture;
pub mod pills;
pub mod programs;
pub mod settings_watch;
pub mod slideshow;
pub mod stack;
pub mod windows;

use std::sync::atomic::AtomicI32;

/// Goes up with every other wallpaper; whoever keeps a picture of it looks here. Used across threads.
pub static WALL_GEN: AtomicI32 = AtomicI32::new(0);
