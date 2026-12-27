//! Desktop Widgets Host (modular 3-layer split: state_ipc, layout, render).

include!("state_ipc.rs");
include!("render.rs");
include!("layout.rs");
include!("data.rs");
include!("extra.rs");
include!("gallery.rs");
include!("stage.rs");
include!("studio.rs");
include!("bar.rs");
include!("bar_edit.rs");
#[cfg(debug_assertions)]
include!("preview.rs");
