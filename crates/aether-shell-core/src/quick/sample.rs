//! Devices and connections that do not exist, for pictures of the panel in a debug build.

use crate::quick::bluetooth::bt_list_lock;
use crate::quick::bt_ask::{bt_glyph_for_class, BtDevice};
use crate::quick::vpn::{vpn_list_lock, VpnEntry};

/// Made-up devices for the pictures (quick_settings/preview.rs).
pub fn sample() {
    let d = |name: &str, connected, remembered, le: &str| BtDevice { address: 0, cod: 0, name: name.into(), connected, remembered, glyph: bt_glyph_for_class(0, name), le: le.into() };
    if let Ok(mut g) = bt_list_lock().lock() {
        *g = vec![d("Galaxy Buds2", true, true, ""), d("Office speaker", false, true, ""), d("MX Master 3S mouse", false, true, "x"), d("Pixel 9", false, false, ""), d("Heart rate watch", false, false, "y")];
    }
    if let Ok(mut g) = vpn_list_lock().lock() {
        *g = vec![VpnEntry { name: "Campus".into(), connected: true, book: String::new() }, VpnEntry { name: "Work".into(), connected: false, book: String::new() }];
    }
}
