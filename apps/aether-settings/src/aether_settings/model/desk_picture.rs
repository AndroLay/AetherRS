//! `--desk-picture=<n>`: Task View asks for a picture for one virtual desktop. The question is asked here and not in the
//! shell, because Windows' file window brings the add-ons of Explorer into the program that opens it.

use aether_shell_core::media::img::open_file_dialog;
use super::store::{notify_shell, Store};

pub const ARG: &str = "--desk-picture=";

pub fn run(desktop: &str) -> i32 {
    let Some(n) = desktop.parse::<u8>().ok().filter(|n| *n < 32) else { return 2 };
    let types = "*.jpg;*.jpeg;*.png;*.bmp;*.gif;*.tif;*.tiff;*.jxr;*.heic;*.heif;*.webp;*.avif";
    let Some(p) = open_file_dialog(Default::default(), &crate::lang::tr("Pictures"), types) else { return 0 };
    if !Store::new().set("vdesk", &format!("wall_{n}"), p.to_str()) {
        return 1;
    }
    notify_shell();
    0
}
