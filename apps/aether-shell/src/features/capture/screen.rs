//! The whole screen or the active window as a picture: the file, the clipboard and the notification.

use std::ffi::c_void;
use windows::Win32::Graphics::Imaging::{
    GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA, IWICBitmapFrameEncode, IWICImagingFactory,
    WICBitmapEncoderNoCache,
};
use windows::Win32::Storage::FileSystem::DeleteFileW;
use windows::Win32::System::Com::IStream;
use windows::Win32::System::Com::StructuredStorage::IPropertyBag2;
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_DIB;
use windows::Win32::System::SystemInformation::GetLocalTime;
use aether_shell_rt::drawing::WIC;
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::MSG;

/// Win+PrtScn: write a 32bpp BGRA PNG to `path`; on failure the file is deleted (source HkSavePng, 451–470).
fn hk_save_png(path: &str, bits: &[u8], w: i32, h: i32) -> bool {
    let pw = to_wide_z(path);
    // The shell's WIC factory first; when missing or failing, a new factory (2026-11-19: captures only went to the
    // clipboard with no trace of the cause, so every step is now logged in boot.log).
    let shared = WIC.borrow().as_ref().cloned();
    let mut err = String::from("shell WIC factory missing");
    if let Some(wic) = shared {
        // SAFETY: pw and bits live until the call finishes; wic is used from the UI thread.
        match unsafe { hk_save_png_com(&wic, &pw, bits, w, h) } {
            Ok(()) => return true,
            Err(e) => err = e,
        }
        // SAFETY: pw is NUL-terminated and lives until the call finishes.
        let _ = unsafe { DeleteFileW(pcw(&pw)) };
    }
    // SAFETY: CoCreateInstance on a thread already using COM; the result is managed by windows-rs.
    let fresh: windows::core::Result<IWICImagingFactory> = unsafe {
        windows::Win32::System::Com::CoCreateInstance(
            &windows::Win32::Graphics::Imaging::CLSID_WICImagingFactory,
            None,
            windows::Win32::System::Com::CLSCTX_INPROC_SERVER,
        )
    };
    let res = match fresh {
        // SAFETY: same as above.
        Ok(wic) => unsafe { hk_save_png_com(&wic, &pw, bits, w, h) },
        Err(e) => Err(format!("CoCreateInstance WIC {:08X}", e.code().0)),
    };
    match res {
        Ok(()) => {
            crate::log::log(&format!("capture: saved via a new factory ({err})"));
            true
        }
        Err(e2) => {
            // SAFETY: pw is NUL-terminated and lives until the call finishes.
            let _ = unsafe { DeleteFileW(pcw(&pw)) };
            crate::log::log(&format!("capture: saving PNG to {path} failed: {err}; retry: {e2}"));
            false
        }
    }
}

/// COM part of `hk_save_png`. Err holds the failed WIC step with its HRESULT.
unsafe fn hk_save_png_com(wic: &IWICImagingFactory, path: &[u16], bits: &[u8], w: i32, h: i32) -> Result<(), String> {
    let hr = |step: &str, e: windows::core::Error| format!("{step} {:08X}", e.code().0);
    let st = wic.CreateStream().map_err(|e| hr("CreateStream", e))?;
    st.InitializeFromFilename(pcw(path), GENERIC_WRITE.0).map_err(|e| hr("open file", e))?;
    let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()).map_err(|e| hr("CreateEncoder", e))?;
    let stream = st.cast::<IStream>().map_err(|e| hr("IStream", e))?;
    enc.Initialize(&stream, WICBitmapEncoderNoCache).map_err(|e| hr("enc.Initialize", e))?;
    let mut fr: Option<IWICBitmapFrameEncode> = None;
    enc.CreateNewFrame(&mut fr, std::ptr::null_mut()).map_err(|e| hr("CreateNewFrame", e))?;
    let fr = fr.ok_or_else(|| "CreateNewFrame empty".to_string())?;
    fr.Initialize(None::<&IPropertyBag2>).map_err(|e| hr("frame.Initialize", e))?;
    fr.SetSize(w as u32, h as u32).map_err(|e| hr("SetSize", e))?;
    let mut pf = GUID_WICPixelFormat32bppBGRA;
    fr.SetPixelFormat(&mut pf).map_err(|e| hr("SetPixelFormat", e))?;
    if pf != GUID_WICPixelFormat32bppBGRA {
        return Err("pixel format refused".into());
    }
    fr.WritePixels(h as u32, (w * 4) as u32, bits).map_err(|e| hr("WritePixels", e))?;
    fr.Commit().map_err(|e| hr("frame.Commit", e))?;
    enc.Commit().map_err(|e| hr("enc.Commit", e))
}

/// Win+PrtScn: the whole screen to a PNG in Pictures\Screenshots and to the clipboard (CF_DIB) (source HkScreenshot, 472–535).
pub(crate) fn hk_screenshot() {
    // SAFETY: GetSystemMetrics only reads system metrics.
    let (x, y, w, h) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    hk_shot_rect(x, y, w, h);
}

/// Alt+PrtScn: the active window to a PNG in Pictures\Screenshots and to the clipboard. Bounds use
/// DWMWA_EXTENDED_FRAME_BOUNDS (without the window shadow); when DWM fails, GetWindowRect is used.
pub(crate) fn hk_screenshot_window() {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    // SAFETY: GetForegroundWindow does not read our memory.
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() {
        crate::shell::toast::hk_toast("No active window", 0xE783);
        return;
    }
    let mut rc = RECT::default();
    // SAFETY: rc is a RECT that lives for the call; DWM writes at most size_of::<RECT>() bytes.
    let dwm_ok = unsafe {
        DwmGetWindowAttribute(
            fg,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rc as *mut RECT as *mut c_void,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok()
    };
    if !dwm_ok {
        // SAFETY: rc is a RECT that lives for the call; GetWindowRect only writes it.
        if unsafe { GetWindowRect(fg, &mut rc) }.is_err() {
            crate::shell::toast::hk_toast("Window capture failed", 0xE722);
            return;
        }
    }
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    if w <= 0 || h <= 0 {
        crate::shell::toast::hk_toast("Window capture failed", 0xE722);
        return;
    }
    hk_shot_rect(rc.left, rc.top, w, h);
}

/// Capture one rectangle (virtual screen coordinates) to the clipboard and a PNG. Used by `hk_screenshot` and `hk_screenshot_window`.
fn hk_shot_rect(x: i32, y: i32, w: i32, h: i32) {
    if w <= 0 || h <= 0 {
        return;
    }
    // SAFETY: BITMAPINFO is a POD struct; zero is a valid initial value.
    let mut bi: BITMAPINFO = unsafe { std::mem::zeroed() };
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = w;
    bi.bmiHeader.biHeight = -h; // top-down
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB.0;

    let mut bits: *mut c_void = std::ptr::null_mut();
    let mut shot = false;
    // SAFETY: sdc and mdc are released before the block ends; bits points to bmp's DIB memory
    // until DeleteObject below.
    let bmp: Option<HBITMAP> = unsafe {
        let sdc = GetDC(None);
        let mdc = CreateCompatibleDC(Some(sdc));
        let bmp = CreateDIBSection(Some(sdc), &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok();
        if let Some(b) = bmp {
            if !bits.is_null() && !mdc.0.is_null() {
                let old = SelectObject(mdc, HGDIOBJ(b.0));
                shot = BitBlt(mdc, 0, 0, w, h, Some(sdc), x, y, ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0)).is_ok();
                let _ = GdiFlush();
                let _ = SelectObject(mdc, old);
            }
        }
        if !mdc.0.is_null() {
            let _ = DeleteDC(mdc);
        }
        let _ = ReleaseDC(None, sdc);
        bmp
    };
    let bmp = match bmp {
        Some(b) if shot => b,
        other => {
            if let Some(b) = other {
                // SAFETY: b is an HBITMAP from CreateDIBSection and is not used again.
                let _ = unsafe { DeleteObject(HGDIOBJ(b.0)) };
            }
            crate::shell::toast::hk_toast("Screenshot failed", 0xE722);
            return;
        }
    };
    // SAFETY: bits points to a 32bpp DIB buffer of w*h*4 bytes that lives until DeleteObject below.
    let px: &mut [u8] = unsafe { std::slice::from_raw_parts_mut(bits as *mut u8, (w as usize) * 4 * (h as usize)) };
    for pix in px.chunks_exact_mut(4) {
        pix[3] = 255; // BitBlt does not fill alpha
    }
    hk_publish_shot(px, w, h);
    // SAFETY: bmp is an HBITMAP from CreateDIBSection and is not used after this.
    let _ = unsafe { DeleteObject(HGDIOBJ(bmp.0)) };
}

/// Shared screenshot part: copy top-down BGRA (alpha 255) to the clipboard, save a PNG in the
/// Screenshots folder, then show a toast. Used by PrtScn (`hk_screenshot`) and the Win+Shift+S
/// area capture (`features/capture`). `px` must be w*h*4 bytes long.
fn hk_publish_shot(px: &[u8], w: i32, h: i32) {
    hk_publish_shot_ex(px, w, h, false);
}

/// Like `hk_publish_shot`, optionally opening the saved PNG in AetherRS Snipping Tool when
/// `[apps] snip` is enabled (used by `Win+Shift+S` area capture).
pub fn hk_publish_shot_ex(px: &[u8], w: i32, h: i32, open_snip: bool) {
    let hu = h as usize;
    let row = (w as usize) * 4;

    let mut clip = false;
    // SAFETY: OpenClipboard is paired with CloseClipboard below.
    if unsafe { OpenClipboard(Some(MSG.get())) }.is_ok() {
        let hdr = std::mem::size_of::<BITMAPINFOHEADER>();
        // SAFETY: g comes from GlobalAlloc; dst is used only until GlobalUnlock.
        if let Ok(g) = unsafe { GlobalAlloc(GMEM_MOVEABLE, hdr + row * hu) } {
            let dst = unsafe { GlobalLock(g) } as *mut u8;
            if !dst.is_null() {
                // SAFETY: BITMAPINFOHEADER is a POD struct; zero is a valid initial value.
                let mut bh: BITMAPINFOHEADER = unsafe { std::mem::zeroed() };
                bh.biSize = hdr as u32;
                bh.biWidth = w;
                bh.biHeight = h;
                bh.biPlanes = 1;
                bh.biBitCount = 32;
                bh.biCompression = BI_RGB.0;
                // SAFETY: dst points to block g of size hdr + row*h; source and destination do not overlap.
                unsafe {
                    std::ptr::copy_nonoverlapping(&bh as *const BITMAPINFOHEADER as *const u8, dst, hdr);
                    for r in 0..hu {
                        std::ptr::copy_nonoverlapping(
                            px.as_ptr().add(row * r),
                            dst.add(hdr + row * (hu - 1 - r)),
                            row,
                        );
                    }
                    let _ = GlobalUnlock(g);
                }
                // SAFETY: the clipboard is open; g is handed to the clipboard on success.
                let _ = unsafe { EmptyClipboard() };
                clip = unsafe { SetClipboardData(CF_DIB.0 as u32, Some(HANDLE(g.0))) }.is_ok();
            }
            if !clip {
                // SAFETY: g was not handed to the clipboard, so it is still ours.
                let _ = unsafe { GlobalFree(Some(g)) };
            }
        }
        // SAFETY: the clipboard was opened by OpenClipboard above.
        let _ = unsafe { CloseClipboard() };
    }

    // `[capture] folder` in settings.ini (AetherRS Settings > Screenshots), else the Windows Screenshots folder.
    let custom = aether_shell_rt::prefs::ini_string("capture", "folder", "", 1024);
    let dir = aether_core::pe_info::screenshot_dir(&custom);
    // SAFETY: GetLocalTime has no preconditions.
    let t = unsafe { GetLocalTime() };
    let stamp = format!("{:04}-{:02}-{:02} {:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    let mut saved_path = hk_save_shot_in(&dir, &stamp, px, w, h);
    let mut fallback = false;
    if saved_path.is_none() {
        // Windows Security's Controlled folder access blocks unknown apps from writing to Pictures and
        // OneDrive (the open fails with "file not found"). Keep the screenshot in AetherRS's own folder.
        if let Some(fb) = aether_core::pe_info::screenshot_fallback_dir() {
            saved_path = hk_save_shot_in(&fb, &stamp, px, w, h);
            fallback = saved_path.is_some();
        }
    }
    match saved_path {
        Some(ref sp) => {
            let folder = std::path::Path::new(sp)
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("Screenshots");
            let msg = if fallback {
                "Folder blocked by Windows Security; saved in AetherRS\\Screenshots".to_string()
            } else {
                format!("Screenshot saved to {folder}")
            };
            crate::shell::toast::hk_toast(&msg, 0xE722);
            if open_snip && aether_shell_core::programs::apps::enabled(&aether_shell_core::programs::apps::SNIP) {
                let _ = std::process::Command::new(aether_shell_core::programs::apps::exe_path(&aether_shell_core::programs::apps::SNIP)).arg(sp).spawn();
            }
        }
        None if clip => crate::shell::toast::hk_toast("Couldn't save the screenshot; copied to clipboard", 0xE783),
        None => crate::shell::toast::hk_toast("Screenshot failed", 0xE783),
    }
}

/// Save `px` as "Screenshot <stamp>.png" (or "... (n).png" when taken) in `dir`. Returns the path.
fn hk_save_shot_in(dir: &str, stamp: &str, px: &[u8], w: i32, h: i32) -> Option<String> {
    if dir.is_empty() {
        return None;
    }
    let _ = std::fs::create_dir_all(dir);
    for k in 1..50 {
        let path = if k == 1 {
            format!("{dir}\\Screenshot {stamp}.png")
        } else {
            format!("{dir}\\Screenshot {stamp} ({k}).png")
        };
        if !std::path::Path::new(&path).exists() {
            return hk_save_png(&path, px, w, h).then_some(path);
        }
    }
    None
}
