//! The taskbar, or dock: what stands on it, how it looks and moves, and the room it takes. See `README.md`.

mod state;
pub mod anim;
pub mod clicks;
pub mod drag;
pub mod draw_item;
pub mod fit;
pub mod hide;
mod hide_edge;
pub mod icons;
pub mod jump_list;
pub mod jump_tasks;
pub mod magnify;
pub mod media;
pub mod menus;
pub mod minimize;
pub mod mirror;
pub mod parts;
pub mod per_screen;
pub mod pills;
pub mod pins;
pub mod place;
pub mod programs;
pub mod render;
pub mod room;
pub mod surface;
pub mod tooltip;
pub mod window;
