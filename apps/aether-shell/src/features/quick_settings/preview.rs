//! Pictures of Quick Settings and its pages with made-up data (debug builds): `aetherwidgets.exe --preview <dir> --panel`.
//! Nothing is shown on the screen, nothing is switched, and Windows is not asked for anything.

use aether_shell_rt::battery::{BAT, HAS_BAT};
use aether_shell_rt::drawing::{MEMDC, RT, ensure_mem, fill_rr, rgba};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::RAD_WIFI;
use aether_shell_rt::volume::VOL;
use aether_shell_rt::win::sf;
use crate::shell::qs_ops;
use super::{pages, view};

pub fn draw_all(dir: &str, light: bool) {
    let dir = std::path::Path::new(dir);
    let _ = std::fs::create_dir_all(dir);
    let Some(rt) = RT.borrow().clone() else { return };
    (VOL.set(62), HAS_BAT.set(true), BAT.set(84), RAD_WIFI.set(1));
    super::with(|s| s.bluetooth = 1);
    qs_ops::sample();
    let (w, h) = super::sample_size();
    let shoot = |name: &str| {
        ensure_mem(w, h);
        let br = RECT { left: 0, top: 0, right: w, bottom: h };
        if unsafe { rt.BindDC(MEMDC.get(), &br) }.is_err() {
            return;
        }
        crate::features::panel_area::clear();
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        }
        fill_rr(0.0, 0.0, w as f32, h as f32, sf(14.0), if light { rgba(243, 244, 248, 1.0) } else { rgba(32, 35, 46, 1.0) }, 1.0);
        view::draw(w as f32, h as f32);
        let _ = unsafe { rt.EndDraw(None, None) };
        crate::shell::notch::preview_save(&dir.join(format!("{}-{name}.bmp", if light { "l" } else { "d" })), w, h);
    };
    shoot("qs");
    for (sub, name) in [
        (pages::SUB_BT, "bluetooth"), (pages::SUB_VPN, "vpn"), (pages::SUB_DARK, "dark"), (pages::SUB_NIGHT, "night"), (pages::SUB_AIR, "airplane"),
        (pages::SUB_HOTSPOT, "hotspot"), (pages::SUB_POWER, "power"), (pages::SUB_PRIVACY, "privacy"), (pages::SUB_PROJECT, "project"),
        (pages::SUB_DISPLAY, "display"), (pages::SUB_ACCESS, "access"), (pages::SUB_NEARBY, "nearby"), (pages::SUB_DEVICES, "devices"),
    ] {
        pages::sample_open(sub);
        shoot(name);
        if sub == pages::SUB_VPN {
            super::vpn::sample_form();
            shoot("vpn-form");
        }
        super::with(super::state::State::forget_typed);
    }
}
