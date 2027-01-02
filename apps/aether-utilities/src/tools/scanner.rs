//! Q37(b) — Document Scanner via Windows Image Acquisition (WIA 2.0 `IWiaDevMgr2`) + OCR (`src/snip/ocr.rs`).
//!
//! Enumerates connected USB/Wi-Fi/WSD scanners, acquires single or multi-page scans through Windows'
//! native WIA 2.0 dialog (`IWiaDevMgr2::GetImageDlg`), supports importing photos as pages, saves pages
//! to PNG or multi-page PDF, and extracts text offline via Windows OCR.

use std::path::PathBuf;

use windows::core::BSTR;
use windows::Win32::Devices::ImageAcquisition::{
    IWiaDevMgr2, IWiaItem2, IWiaPropertyStorage, WiaDevMgr2, WIA_DEVINFO_ENUM_LOCAL,
    WIA_DIP_DEV_DESC, WIA_DIP_DEV_ID, WIA_DIP_DEV_NAME, WIA_DIP_PORT_NAME,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::StructuredStorage::{
    PropVariantClear, PROPSPEC, PROPVARIANT, PROPSPEC_0, PRSPEC_PROPID,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED,
};

use super::img::{self, BgraImage, Sheet};

#[derive(Clone, Debug)]
pub struct ScannerInfo {
    pub device_id: String,
    pub name: String,
    pub description: String,
    pub port: String,
}

fn read_wia_str(props: &IWiaPropertyStorage, prop_id: u32) -> String {
    let spec = PROPSPEC { ulKind: PRSPEC_PROPID, Anonymous: PROPSPEC_0 { propid: prop_id } };
    let mut pv = PROPVARIANT::default();
    let ok = unsafe { props.ReadMultiple(1, &spec, &mut pv) }.is_ok();
    let out = if ok { pv.to_string() } else { String::new() };
    unsafe {
        let _ = PropVariantClear(&mut pv);
    }
    out
}

/// Enumerate connected WIA 2.0 scanners (USB, Wi-Fi/WSD, multifunction printer scanners).
pub fn list_scanners() -> Vec<ScannerInfo> {
    let mut out = Vec::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(mgr): windows::core::Result<IWiaDevMgr2> =
            CoCreateInstance(&WiaDevMgr2, None, CLSCTX_LOCAL_SERVER)
        else {
            return out;
        };
        let Ok(en) = mgr.EnumDeviceInfo(WIA_DEVINFO_ENUM_LOCAL as i32) else {
            return out;
        };
        for _ in 0..32 {
            let mut stg: Option<IWiaPropertyStorage> = None;
            let mut fetched = 0u32;
            if en.Next(1, &mut stg, &mut fetched).is_err() || fetched == 0 {
                break;
            }
            if let Some(p) = stg {
                let device_id = read_wia_str(&p, WIA_DIP_DEV_ID);
                let name = read_wia_str(&p, WIA_DIP_DEV_NAME);
                let description = read_wia_str(&p, WIA_DIP_DEV_DESC);
                let port = read_wia_str(&p, WIA_DIP_PORT_NAME);
                if !device_id.is_empty() {
                    out.push(ScannerInfo {
                        device_id,
                        name: if name.is_empty() { "WIA Scanner".into() } else { name },
                        description,
                        port,
                    });
                }
            }
        }
    }
    out
}

/// Acquire one or more document pages via Windows' native WIA 2.0 scan dialog.
/// Returns `Ok(Vec::new())` if the user cancels the scan dialog.
pub fn scan_with_wia(owner: HWND, device_id: Option<&str>) -> Result<Vec<Sheet>, String> {
    let tmp_dir = std::env::temp_dir().join(format!(
        "aether-scan-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&tmp_dir).map_err(|e| format!("Could not create temp scan folder: {e}"))?;

    let mut pages = Vec::new();
    // SAFETY: COM objects of this thread; WIA gives `num_files` names, and each is freed once.
    let res: Result<(), String> = unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(mgr): windows::core::Result<IWiaDevMgr2> = CoCreateInstance(&WiaDevMgr2, None, CLSCTX_LOCAL_SERVER) else {
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return Err("The scanning service of Windows is not running".into());
        };
        let dev_bstr = BSTR::from(device_id.unwrap_or(""));
        let dir_bstr = BSTR::from(tmp_dir.to_string_lossy().as_ref());
        let file_bstr = BSTR::from("scan_page");
        let mut num_files = 0i32;
        let mut paths_ptr: *mut BSTR = std::ptr::null_mut();
        let mut item: Option<IWiaItem2> = None;

        let hr = mgr.GetImageDlg(
            0,
            &dev_bstr,
            owner,
            &dir_bstr,
            &file_bstr,
            &mut num_files,
            &mut paths_ptr,
            &mut item,
        );
        if let Err(e) = hr {
            // S_FALSE (1) or WIA_S_NO_DEVICE_AVAILABLE or user cancel -> clean handling
            let code = e.code().0 as u32;
            let _ = std::fs::remove_dir_all(&tmp_dir);
            if matches!(code, 1 | 0x8021_0015 | 0x8007_04C7) {
                return if code == 0x8021_0015 {
                    Err("No scanner was found. Connect one, or open a picture instead".into())
                } else {
                    Ok(Vec::new())
                };
            }
            return Err(match code {
                0x8021_0003 | 0x8021_0004 | 0x8021_0005 => "The scanner has no paper, it is jammed, or its lid is open".into(),
                0x8021_0006 => "The scanner is busy. Try again in a moment".into(),
                _ => format!("The scanner did not answer (0x{code:08X})"),
            });
        }

        let mut scanned_paths: Vec<PathBuf> = Vec::new();
        if !paths_ptr.is_null() && num_files > 0 {
            let slice = std::slice::from_raw_parts(paths_ptr, num_files as usize);
            for b in slice {
                let s = b.to_string();
                if !s.is_empty() {
                    scanned_paths.push(PathBuf::from(s));
                }
            }
            // Free individual BSTRs and outer CoTaskMem array allocated by WIA.
            let raw_slice = std::slice::from_raw_parts_mut(paths_ptr, num_files as usize);
            for b in raw_slice {
                *b = BSTR::new();
            }
            CoTaskMemFree(Some(paths_ptr.cast()));
        } else if let Ok(rd) = std::fs::read_dir(&tmp_dir) {
            for ent in rd.flatten() {
                if ent.path().is_file() {
                    scanned_paths.push(ent.path());
                }
            }
        }

        for p in scanned_paths {
            // One after the other: a page in full takes some 35 MB.
            match img::decode_file_bgra(&p).and_then(|im| Sheet::new(&im)) {
                Ok(s) => pages.push(s),
                Err(e) => return Err(e),
            }
        }
        Ok(())
    };
    let _ = std::fs::remove_dir_all(&tmp_dir);
    res?;
    Ok(pages)
}

/// Automatically detect document edges against a uniform scanner flatbed/table backdrop and crop cleanly.
/// Returns the original image untouched if no clear border is found or the cropped region is too small.
pub fn auto_crop_document(im: &BgraImage) -> BgraImage {
    let (w, h) = (im.w as usize, im.h as usize);
    if w < 64 || h < 64 || im.px.len() < w * h {
        return im.clone();
    }
    // Sample outer perimeter pixels to estimate the flatbed/table background RGB.
    let mut rs = Vec::with_capacity(256);
    let mut gs = Vec::with_capacity(256);
    let mut bs = Vec::with_capacity(256);
    let step_x = (w / 48).max(1);
    let step_y = (h / 48).max(1);
    let mut sample = |x: usize, y: usize| {
        let p = im.px[y * w + x];
        rs.push(((p >> 16) & 0xFF) as u8);
        gs.push(((p >> 8) & 0xFF) as u8);
        bs.push((p & 0xFF) as u8);
    };
    for x in (0..w).step_by(step_x) {
        sample(x, 2);
        sample(x, h - 3);
    }
    for y in (0..h).step_by(step_y) {
        sample(2, y);
        sample(w - 3, y);
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let (bg_r, bg_g, bg_b) = (rs[rs.len() / 2] as i32, gs[gs.len() / 2] as i32, bs[bs.len() / 2] as i32);

    let is_fg = |p: u32| -> bool {
        let dr = (((p >> 16) & 0xFF) as i32 - bg_r).abs();
        let dg = (((p >> 8) & 0xFF) as i32 - bg_g).abs();
        let db = ((p & 0xFF) as i32 - bg_b).abs();
        dr + dg + db > 48
    };

    let row_fg_need = (w / 40).max(4);
    let col_fg_need = (h / 40).max(4);
    let mut top = 0usize;
    while top < h {
        let cnt = (0..w).step_by(2).filter(|&x| is_fg(im.px[top * w + x])).count() * 2;
        if cnt >= row_fg_need {
            break;
        }
        top += 1;
    }
    let mut bottom = h;
    while bottom > top {
        let cnt = (0..w).step_by(2).filter(|&x| is_fg(im.px[(bottom - 1) * w + x])).count() * 2;
        if cnt >= row_fg_need {
            break;
        }
        bottom -= 1;
    }
    let mut left = 0usize;
    while left < w {
        let cnt = (top..bottom).step_by(2).filter(|&y| is_fg(im.px[y * w + left])).count() * 2;
        if cnt >= col_fg_need {
            break;
        }
        left += 1;
    }
    let mut right = w;
    while right > left {
        let cnt = (top..bottom).step_by(2).filter(|&y| is_fg(im.px[y * w + (right - 1)])).count() * 2;
        if cnt >= col_fg_need {
            break;
        }
        right -= 1;
    }

    // Add 1.2% safety margin so document edges are never clipped.
    let mx = (w * 12 / 1000).max(4);
    let my = (h * 12 / 1000).max(4);
    let x0 = left.saturating_sub(mx);
    let y0 = top.saturating_sub(my);
    let x1 = (right + mx).min(w);
    let y1 = (bottom + my).min(h);
    let cw = x1.saturating_sub(x0);
    let ch = y1.saturating_sub(y0);
    let area_ratio = (cw * ch) as f32 / (w * h).max(1) as f32;
    if cw < 64 || ch < 64 || area_ratio < 0.25 || area_ratio > 0.96 {
        return im.clone();
    }
    let mut px = Vec::with_capacity(cw * ch);
    for y in y0..y1 {
        let row = y * w;
        px.extend_from_slice(&im.px[row + x0..row + x1]);
    }
    BgraImage { w: cw as u32, h: ch as u32, px }
}

/// Run offline Windows OCR (`src/snip/ocr.rs`) on a scanned or imported document image.
pub fn ocr_image(img: &BgraImage) -> Result<String, String> {
    let words = aether_ocr::read(&img.px, img.w, img.h)?;
    Ok(aether_ocr::join(&words))
}
