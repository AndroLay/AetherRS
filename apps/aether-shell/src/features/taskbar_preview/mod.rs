//! The pictures of a program's windows that appear above its button on the taskbar.
//! `README.md` in this folder says what it owns and how a message travels through it.

mod state;
mod update;
mod view;
mod window;

use std::cell::RefCell;

use crate::sync::SyncCell;

pub use state::{preview_layout, Sizes};
pub use window::{icon_left, register_class, show_for_app};

static PREVIEW: SyncCell<RefCell<state::Preview>> = SyncCell::new(RefCell::new(state::Preview { open: None }));

/// Read or change the preview. `f` calls nothing in Windows that can send a message: this window would answer it while
/// the state is still in use, and the shell would crash.
fn with<R>(f: impl FnOnce(&mut state::Preview) -> R) -> R {
    f(&mut PREVIEW.borrow_mut())
}
