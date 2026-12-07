//! Shell Core C1 (modular domain split: ini, gfx, app_model, audio_net, clock_bat).

include!("clock_bat.rs");
include!("ini.rs");
include!("app_model.rs");
include!("gfx.rs");
include!("audio_net.rs");

