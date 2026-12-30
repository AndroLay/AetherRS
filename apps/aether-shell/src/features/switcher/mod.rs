//! Alt+Tab, Task View and virtual desktops. See README.md.
//!
//! Three windows are made when a view opens and destroyed afterwards: `bg` (wallpaper, only Task View), `ui` (layered,
//! takes mouse and keyboard) and `th` (live pictures from Windows, clicks pass through, on top).

mod accessibility;
mod alttab;
mod alttab_draw;
mod cards;
mod desktop_hud;
pub mod desktops;
mod draw;
pub mod icons_blur;
mod input;
mod state;
pub mod taskview;
mod thumbs;
pub mod window;

pub use state::OV_TV;
