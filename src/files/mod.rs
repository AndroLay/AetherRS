//! The aetherfiles file manager app. Sources: aetherfiles.cpp, w12files.cpp/.h, w12fm_bar.inc, w12fm_search.inc.
//! Submodules: state (globals), model (file logic), app (layout, tabs, navigation), bar (w12fm_bar.inc), search_ui (w12fm_search.inc), frame (window lifecycle and message pump), wndproc (FmWndProc, FmMsgProc).

pub mod app;
pub mod bar;
pub mod chrome;
pub mod extras;
pub mod frame;
pub mod model;
pub mod content;
pub mod search_ui;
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
pub(crate) mod ctxmenu;
pub(crate) mod details;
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
