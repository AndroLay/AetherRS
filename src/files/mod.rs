//! The file manager (aetherfiles).
//! Submodules: state, model (file index), app (layout, tabs, navigation), bar, search_ui, frame (windows and message loop), wndproc.

pub mod app;
pub mod bar;
pub mod chrome;
pub mod extras;
pub mod frame;
pub mod model;
pub mod content;
pub mod search_ui;
pub(crate) mod search_view;
pub mod state;
pub(crate) mod filter;
pub(crate) mod split;
pub(crate) mod ops;
pub(crate) mod viewopts;
pub(crate) mod props;
pub(crate) mod services;
pub(crate) mod flat;
pub mod openwith;
pub mod picker;
pub(crate) mod control;
pub mod takeover;
pub(crate) mod archive;
pub(crate) mod ctxmenu;
pub(crate) mod details;
pub(crate) mod print_meta;
pub(crate) mod sidebar;
pub(crate) mod thispc;
pub(crate) mod navdrop;
pub(crate) mod popup;
pub(crate) mod tags;
pub mod term;
pub mod thumbs;
pub mod viewstate;
pub mod watch;
pub mod wndproc;
