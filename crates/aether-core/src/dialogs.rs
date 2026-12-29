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

/// Windows folder picker starting in `start`. Returns the chosen file-system path.
pub fn pick_folder(title: &str, start: &str) -> Option<String> {
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS,
        SIGDN_FILESYSPATH,
    };
    let dlg = unsafe { CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let title_w: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    // SAFETY: title_w outlives SetTitle; the result string is freed with CoTaskMemFree.
    unsafe {
        if let Ok(o) = dlg.GetOptions() {
            let _ = dlg.SetOptions(o | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
        }
        let _ = dlg.SetTitle(windows::core::PCWSTR(title_w.as_ptr()));
        if std::path::Path::new(start).is_dir() {
            let it: windows::core::Result<IShellItem> = SHCreateItemFromParsingName(&windows::core::HSTRING::from(start), None);
            if let Ok(it) = it {
                let _ = dlg.SetFolder(&it);
            }
        }
        dlg.Show(None).ok()?;
        let p = dlg.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const std::ffi::c_void));
        s.filter(|s| !s.is_empty())
    }
}

/// Windows File Save dialog pre-populated with `default_name`.
pub fn save_file_dialog(owner: HWND, default_name: &str) -> Option<std::path::PathBuf> {
    use crate::wide::{pcw, to_wide_z};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{FileSaveDialog, IFileSaveDialog, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, SIGDN_FILESYSPATH};
    let n = to_wide_z(default_name);
    // SAFETY: COM calls on the window's own thread; the text lives for the call and the path is freed once.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_FORCEFILESYSTEM | FOS_OVERWRITEPROMPT).ok()?;
        d.SetFileName(pcw(&n)).ok()?;
        d.Show(Some(owner)).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s.map(Into::into)
    }
}

/// Copy UTF-8 text to the Windows clipboard as `CF_UNICODETEXT`.
pub fn clip_set_text(owner: HWND, text: &str) -> bool {
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    const CF_UNICODETEXT: u32 = 13;
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = wide.len() * 2;
    // SAFETY: standard Win32 clipboard ownership handoff; HGLOBAL freed if SetClipboardData fails.
    unsafe {
        if OpenClipboard(Some(owner)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes) else {
            let _ = CloseClipboard();
            return false;
        };
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            let _ = GlobalFree(Some(hmem));
            let _ = CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        let _ = GlobalUnlock(hmem);
        let ok = SetClipboardData(CF_UNICODETEXT, Some(HANDLE(hmem.0))).is_ok();
        if !ok {
            let _ = GlobalFree(Some(HGLOBAL(hmem.0)));
        }
        let _ = CloseClipboard();
        ok
    }
}
