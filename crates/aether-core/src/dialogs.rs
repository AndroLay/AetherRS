//! Shared native Windows common dialogs (`ChooseColorW`, etc.) without `windows-sys`.

use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::UI::Controls::Dialogs::{
    ChooseColorW, CC_ANYCOLOR, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW,
};

#[inline]
fn swap_rgb_bgr(c: u32) -> u32 {
    ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF)
}

/// Open the native Windows color picker dialog (`ChooseColorW`).
///
/// `initial_rgb` and the returned color are in `0xRRGGBB` format.
/// Optional `custom_palette` pre-populates up to 16 custom color slots (`0xRRGGBB`).
pub fn pick_color(owner: HWND, initial_rgb: u32, custom_palette: Option<&[u32]>) -> Option<u32> {
    let mut custom = [COLORREF(0x00FF_FFFF); 16];
    if let Some(pal) = custom_palette {
        for (i, &c) in pal.iter().enumerate().take(16) {
            custom[i] = COLORREF(swap_rgb_bgr(c));
        }
    }
    let mut cc = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner,
        rgbResult: COLORREF(swap_rgb_bgr(initial_rgb)),
        lpCustColors: custom.as_mut_ptr(),
        Flags: CC_ANYCOLOR | CC_FULLOPEN | CC_RGBINIT,
        ..Default::default()
    };
    // SAFETY: `cc` and `custom` remain valid for the duration of the modal `ChooseColorW` call.
    if unsafe { ChooseColorW(&mut cc) }.as_bool() {
        Some(swap_rgb_bgr(cc.rgbResult.0) & 0x00FF_FFFF)
    } else {
        None
    }
}
