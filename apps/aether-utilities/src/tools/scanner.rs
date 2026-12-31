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

/// Run offline Windows OCR (`src/snip/ocr.rs`) on a scanned or imported document image.
pub fn ocr_image(img: &BgraImage) -> Result<String, String> {
    let words = aether_ocr::read(&img.px, img.w, img.h)?;
    Ok(aether_ocr::join(&words))
}
