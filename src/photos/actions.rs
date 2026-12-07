//! Photos file actions: open, delete, copy, set as background, show in folder, open with, print, and file info.

use std::mem::ManuallyDrop;

use windows::core::{w, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{GlobalFree, GENERIC_WRITE, HGLOBAL, HWND, PROPERTYKEY};
use windows::Win32::Graphics::Gdi::{BITMAPINFOHEADER, BI_RGB};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, IDataObject, CLSCTX_ALL, CLSCTX_INPROC_SERVER, DVASPECT_CONTENT, FORMATETC, STGMEDIUM,
    STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{OleFlushClipboard, OleSetClipboard};
use windows::Win32::UI::Controls::{
    TaskDialogIndirect, TASKDIALOGCONFIG, TASKDIALOG_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION, TDF_POSITION_RELATIVE_TO_WINDOW,
};
use windows::Win32::UI::Shell::Common::{COMDLG_FILTERSPEC, ITEMIDLIST};
use windows::Win32::UI::Shell::PropertiesSystem::{
    IPropertyStore, PSFormatForDisplayAlloc, PSGetPropertyKeyFromName, SHGetPropertyStoreFromParsingName, GPS_BESTEFFORT,
    PDFF_DEFAULT,
};
use windows::Win32::UI::Shell::{
    FileOpenDialog, FileOperation, IFileOpenDialog, IFileOperation, IShellItem, ILClone, ILFindLastID, ILFree, ILRemoveLastID,
    SHCreateDataObject, SHCreateItemFromParsingName, SHOpenFolderAndSelectItems, SHOpenWithDialog, SHParseDisplayName,
    ShellExecuteW, FOFX_RECYCLEONDELETE, FOF_WANTNUKEWARNING, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, OAIF_ALLOW_REGISTRATION,
    OAIF_EXEC, OPENASINFO, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_SETDESKWALLPAPER, SW_SHOWNORMAL,
};

use super::img::{image_exts, Decoded};

const REG_NO_ASK: &str = "PhotosDeleteNoAsk";
const CF_DIB: u16 = 8;

fn pwstr_take(p: PWSTR) -> String {
    // SAFETY: a CoTaskMem string returned by the shell; freed here.
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

/// File > Open (Ctrl+O). Returns the picked picture.
pub fn open_dialog(h: HWND) -> Option<String> {
    let spec: String = image_exts().iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";");
    let spec_w = HSTRING::from(spec);
    // SAFETY: COM STA on the UI thread; the filter strings live until Show returns.
    unsafe {
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let filt = [
            COMDLG_FILTERSPEC { pszName: w!("All pictures"), pszSpec: PCWSTR(spec_w.as_ptr()) },
            COMDLG_FILTERSPEC { pszName: w!("All files"), pszSpec: w!("*.*") },
        ];
        let _ = dlg.SetFileTypes(&filt);
        let _ = dlg.SetTitle(w!("Open"));
        dlg.Show(Some(h)).ok()?;
        let it = dlg.GetResult().ok()?;
        Some(pwstr_take(it.GetDisplayName(SIGDN_FILESYSPATH).ok()?))
    }
}

/// Ask before deleting, unless the user ticked "Don't ask me again". Returns true to delete.
pub fn confirm_delete(h: HWND, name: &str) -> bool {
    if crate::reg::our_dword(REG_NO_ASK) != 0 {
        return true;
    }
    let content = HSTRING::from(format!("\"{name}\" will be moved to the Recycle Bin."));
    let buttons = [
        TASKDIALOG_BUTTON { nButtonID: 100, pszButtonText: w!("Delete") },
        TASKDIALOG_BUTTON { nButtonID: 2, pszButtonText: w!("Cancel") },
    ];
    let mut cfg = TASKDIALOGCONFIG::default();
    cfg.cbSize = std::mem::size_of::<TASKDIALOGCONFIG>() as u32;
    cfg.hwndParent = h;
    cfg.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW;
    cfg.pszWindowTitle = w!("Photos");
    cfg.pszMainInstruction = w!("Delete this file?");
    cfg.pszContent = PCWSTR(content.as_ptr());
    cfg.cButtons = buttons.len() as u32;
    cfg.pButtons = buttons.as_ptr();
    cfg.nDefaultButton = 100;
    cfg.pszVerificationText = w!("Don't ask me again");
    let mut pressed = 0i32;
    let mut never = BOOL(0);
    // SAFETY: the config and the strings it points to outlive the modal call.
    let ok = unsafe { TaskDialogIndirect(&cfg, Some(&mut pressed), None, Some(&mut never)) }.is_ok();
    if ok && pressed == 100 && never.as_bool() {
        let _ = crate::reg::set_our_dword(REG_NO_ASK, 1);
    }
    ok && pressed == 100
}

/// Move `path` to the Recycle Bin (undoable in Explorer). Warns if the file would be destroyed instead.
pub fn delete(h: HWND, path: &str) -> Result<bool, String> {
    // SAFETY: COM STA on the UI thread.
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL).map_err(|e| e.message())?;
        let _ = op.SetOwnerWindow(h);
        op.SetOperationFlags(FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOFX_RECYCLEONDELETE | FOF_WANTNUKEWARNING)
            .map_err(|e| e.message())?;
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None).map_err(|e| e.message())?;
        op.DeleteItem(&item, None).map_err(|e| e.message())?;
        op.PerformOperations().map_err(|e| e.message())?;
        let aborted = op.GetAnyOperationsAborted().map(|b| b.as_bool()).unwrap_or(false);
        Ok(!aborted && !std::path::Path::new(path).exists())
    }
}

/// Absolute PIDL of `path`; free with `ILFree`.
fn pidl_of(path: &str) -> Option<*mut ITEMIDLIST> {
    let mut p: *mut ITEMIDLIST = std::ptr::null_mut();
    // SAFETY: local path; the PIDL is returned to the caller.
    unsafe { SHParseDisplayName(&HSTRING::from(path), None, &mut p, 0, None) }.ok()?;
    (!p.is_null()).then_some(p)
}

/// The picture as a bitmap (composited over white), bottom-up 32-bit DIB in an HGLOBAL.
fn dib_of(img: &Decoded) -> Option<HGLOBAL> {
    if img.px.is_empty() {
        return None;
    }
    let (w, h) = (img.w as usize, img.h as usize);
    let head = std::mem::size_of::<BITMAPINFOHEADER>();
    // SAFETY: the block is sized for the header plus w*h*4 bytes and filled before unlocking.
    unsafe {
        let g = GlobalAlloc(GMEM_MOVEABLE, head + w * h * 4).ok()?;
        let p = GlobalLock(g) as *mut u8;
        if p.is_null() {
            let _ = GlobalFree(Some(g));
            return None;
        }
        let bih = BITMAPINFOHEADER {
            biSize: head as u32,
            biWidth: w as i32,
            biHeight: h as i32,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: (w * h * 4) as u32,
            ..Default::default()
        };
        std::ptr::copy_nonoverlapping(&bih as *const _ as *const u8, p, head);
        let out = std::slice::from_raw_parts_mut(p.add(head), w * h * 4);
        for y in 0..h {
            let src = &img.px[y * w * 4..(y + 1) * w * 4];
            let dst = &mut out[(h - 1 - y) * w * 4..(h - y) * w * 4];
            for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                let k = 255 - s[3] as u32;
                d[0] = (s[0] as u32 + k).min(255) as u8;
                d[1] = (s[1] as u32 + k).min(255) as u8;
                d[2] = (s[2] as u32 + k).min(255) as u8;
                d[3] = 255;
            }
        }
        let _ = GlobalUnlock(g);
        Some(g)
    }
}

/// Ctrl+C: the file (paste in Explorer) and the picture (paste in Paint, Word, chat apps).
pub fn copy(path: &str, img: Option<&Decoded>) -> bool {
    let Some(full) = pidl_of(path) else { return false };
    // SAFETY: PIDLs are cloned/freed in pairs; the data object takes ownership of the HGLOBAL on success.
    unsafe {
        let child = ILClone(ILFindLastID(full));
        let _ = ILRemoveLastID(Some(full));
        let obj: windows::core::Result<IDataObject> = SHCreateDataObject(Some(full as *const _), Some(&[child as *const _]), None);
        ILFree(Some(child as *const _));
        ILFree(Some(full as *const _));
        let Ok(obj) = obj else { return false };
        if let Some(g) = img.and_then(dib_of) {
            let fmt = FORMATETC { cfFormat: CF_DIB, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
            let med = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: g }, pUnkForRelease: ManuallyDrop::new(None) };
            if obj.SetData(&fmt, &med, true).is_err() {
                let _ = GlobalFree(Some(g));
            }
        }
        if OleSetClipboard(&obj).is_err() {
            return false;
        }
        // Render now so the clipboard keeps the data after Photos closes.
        let _ = OleFlushClipboard();
        true
    }
}

/// Copy the full path as text (with quotes when it contains spaces, like Explorer's "Copy as path").
pub fn copy_path(h: HWND, path: &str) -> bool {
    crate::files::extras::clip_set(h, &format!("\"{path}\""))
}

/// Formats Windows can show as a wallpaper directly; others are converted to PNG first.
fn wallpaper_ready(path: &str) -> bool {
    matches!(super::img::ext_of(path).as_str(), "jpg" | "jpeg" | "jpe" | "jfif" | "png" | "bmp" | "dib" | "gif" | "tif" | "tiff")
}

/// Set as > Background. A single picture replaces a slideshow or Spotlight, as in Windows.
pub fn set_background(path: &str, img: Option<&Decoded>) -> Result<(), String> {
    let file = if wallpaper_ready(path) {
        path.to_string()
    } else {
        let img = img.ok_or("The picture is still loading.")?;
        let dir = std::path::PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()).join("AetherRS").join("Photos");
        let _ = std::fs::create_dir_all(&dir);
        let out = dir.join("Background.png").to_string_lossy().into_owned();
        save_png(&out, img).map_err(|e| format!("The picture can't be converted: {}", e.message()))?;
        out
    };
    let _ = crate::reg::set_dword(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Wallpapers", "BackgroundType", 0);
    let wz = HSTRING::from(file.as_str());
    // SAFETY: NUL-terminated path that lives for the call.
    unsafe {
        SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, Some(wz.as_ptr() as *mut _), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE)
            .map_err(|e| e.message())
    }
}

fn save_png(out: &str, img: &Decoded) -> windows::core::Result<()> {
    // SAFETY: WIC objects used on this thread; the pixel buffer outlives WritePixels.
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let st = f.CreateStream()?;
        st.InitializeFromFilename(&HSTRING::from(out), GENERIC_WRITE.0)?;
        let enc = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        enc.Initialize(&st, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        let mut bag = None;
        enc.CreateNewFrame(&mut frame, &mut bag)?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        frame.Initialize(bag.as_ref())?;
        frame.SetSize(img.w, img.h)?;
        let mut fmt = GUID_WICPixelFormat32bppPBGRA;
        frame.SetPixelFormat(&mut fmt)?;
        frame.WritePixels(img.h, img.w * 4, &img.px)?;
        frame.Commit()?;
        enc.Commit()
    }
}

/// Rotate/flip premultiplied BGRA pixel buffer (mirror horizontally first if `flip`, then `turns` CW 90° steps).
pub fn transform_bgra(px: &[u8], w: u32, h: u32, turns: u32, flip: bool) -> (Vec<u8>, u32, u32) {
    let turns = turns % 4;
    let (ow, oh) = if turns % 2 == 1 { (h, w) } else { (w, h) };
    let mut out = vec![0u8; (ow as usize) * (oh as usize) * 4];
    for sy in 0..h {
        for sx in 0..w {
            let fx = if flip { w - 1 - sx } else { sx };
            let (dx, dy) = match turns {
                0 => (fx, sy),
                1 => (h - 1 - sy, fx),
                2 => (w - 1 - fx, h - 1 - sy),
                _ => (sy, w - 1 - fx),
            };
            let si = ((sy * w + sx) * 4) as usize;
            let di = ((dy * ow + dx) * 4) as usize;
            if si + 4 <= px.len() && di + 4 <= out.len() {
                out[di..di + 4].copy_from_slice(&px[si..si + 4]);
            }
        }
    }
    (out, ow, oh)
}

/// Crop a premultiplied BGRA pixel buffer to rectangle `(x, y, cw, ch)` clamped within `(w, h)`.
pub fn crop_bgra(px: &[u8], w: u32, h: u32, x: u32, y: u32, cw: u32, ch: u32) -> Option<(Vec<u8>, u32, u32)> {
    if w == 0 || h == 0 || cw == 0 || ch == 0 || x >= w || y >= h {
        return None;
    }
    let need = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    if px.len() < need {
        return None;
    }
    let ow = cw.min(w - x);
    let oh = ch.min(h - y);
    if ow == 0 || oh == 0 {
        return None;
    }
    let mut out = vec![0u8; (ow as usize) * (oh as usize) * 4];
    let row_bytes = (ow as usize) * 4;
    let src_stride = (w as usize) * 4;
    for ry in 0..oh as usize {
        let s_off = (y as usize + ry) * src_stride + (x as usize) * 4;
        let d_off = ry * row_bytes;
        out[d_off..d_off + row_bytes].copy_from_slice(&px[s_off..s_off + row_bytes]);
    }
    Some((out, ow, oh))
}

/// Save a cropped premultiplied BGRA image alongside `path` as `<stem>_cropped.png`.
pub fn save_cropped(path: &str, px: &[u8], w: u32, h: u32) -> Result<String, String> {
    let p = std::path::Path::new(path);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("photo");
    let dst = p.with_file_name(format!("{stem}_cropped.png")).to_string_lossy().into_owned();
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| e.message())?;
        let st = f.CreateStream().map_err(|e| e.message())?;
        st.InitializeFromFilename(&HSTRING::from(dst.as_str()), GENERIC_WRITE.0)
            .map_err(|e| e.message())?;
        let enc = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()).map_err(|e| e.message())?;
        enc.Initialize(&st, WICBitmapEncoderNoCache).map_err(|e| e.message())?;
        let mut frame = None;
        let mut bag = None;
        enc.CreateNewFrame(&mut frame, &mut bag).map_err(|e| e.message())?;
        let frame = frame.ok_or_else(|| "Encoder frame failed".to_string())?;
        frame.Initialize(bag.as_ref()).map_err(|e| e.message())?;
        frame.SetSize(w, h).map_err(|e| e.message())?;
        let mut fmt = GUID_WICPixelFormat32bppPBGRA;
        frame.SetPixelFormat(&mut fmt).map_err(|e| e.message())?;
        frame.WritePixels(h, w * 4, px).map_err(|e| e.message())?;
        frame.Commit().map_err(|e| e.message())?;
        enc.Commit().map_err(|e| e.message())?;
    }
    Ok(dst)
}

/// Persist the current rotated view to disk (overwrites PNG/JPG/BMP, or writes `_rotated.png` for other formats).
pub fn save_rotated(path: &str, img: &Decoded, turns: u32, flip: bool) -> Result<String, String> {
    if turns % 4 == 0 && !flip {
        return Ok(path.to_string());
    }
    let (out_px, ow, oh) = transform_bgra(&img.px, img.w, img.h, turns, flip);
    let ext = super::img::ext_of(path);
    let (dst_path, fmt_guid) = match ext.as_str() {
        "png" => (path.to_string(), GUID_ContainerFormatPng),
        "jpg" | "jpeg" | "jpe" => (path.to_string(), GUID_ContainerFormatJpeg),
        "bmp" => (path.to_string(), GUID_ContainerFormatBmp),
        _ => {
            let p = std::path::Path::new(path);
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("photo");
            let out = p.with_file_name(format!("{stem}_rotated.png")).to_string_lossy().into_owned();
            (out, GUID_ContainerFormatPng)
        }
    };
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| e.message())?;
        let st = f.CreateStream().map_err(|e| e.message())?;
        st.InitializeFromFilename(&HSTRING::from(dst_path.as_str()), GENERIC_WRITE.0)
            .map_err(|e| e.message())?;
        let enc = f.CreateEncoder(&fmt_guid, std::ptr::null()).map_err(|e| e.message())?;
        enc.Initialize(&st, WICBitmapEncoderNoCache).map_err(|e| e.message())?;
        let mut frame = None;
        let mut bag = None;
        enc.CreateNewFrame(&mut frame, &mut bag).map_err(|e| e.message())?;
        let frame = frame.ok_or_else(|| "Encoder frame failed".to_string())?;
        frame.Initialize(bag.as_ref()).map_err(|e| e.message())?;
        frame.SetSize(ow, oh).map_err(|e| e.message())?;
        let mut fmt = GUID_WICPixelFormat32bppPBGRA;
        frame.SetPixelFormat(&mut fmt).map_err(|e| e.message())?;
        frame.WritePixels(oh, ow * 4, &out_px).map_err(|e| e.message())?;
        frame.Commit().map_err(|e| e.message())?;
        enc.Commit().map_err(|e| e.message())?;
    }
    Ok(dst_path)
}

/// Set as > Lock screen using Windows WinRT LockScreen API (per-user, no admin required).
pub fn set_lockscreen(path: &str, img: Option<&Decoded>) -> Result<(), String> {
    let dir = std::path::PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default())
        .join("AetherRS")
        .join("Photos");
    let _ = std::fs::create_dir_all(&dir);
    let out = dir.join("LockScreen.png").to_string_lossy().into_owned();
    if let Some(d) = img {
        save_png(&out, d).map_err(|e| format!("Could not prepare lock screen image: {}", e.message()))?;
    } else if std::path::Path::new(path).is_file() {
        std::fs::copy(path, &out).map_err(|e| e.to_string())?;
    } else {
        return Err("The picture is still loading.".into());
    }
    let escaped = out.replace('\'', "''");
    let script = format!(
        "[Windows.Storage.StorageFile,Windows.Storage,ContentType=WindowsRuntime]|Out-Null;\
         [Windows.System.UserProfile.LockScreen,Windows.System.UserProfile,ContentType=WindowsRuntime]|Out-Null;\
         $f=[Windows.Storage.StorageFile]::GetFileFromPathAsync('{escaped}').GetAwaiter().GetResult();\
         [Windows.System.UserProfile.LockScreen]::SetImageFileAsync($f).GetAwaiter().GetResult()"
    );
    use std::os::windows::process::CommandExt;
    let status = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
        .creation_flags(0x0800_0000)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("Windows could not update the lock screen image.".into())
    }
}

/// Open the folder in File Explorer with the picture selected.
pub fn show_in_folder(path: &str) {
    if let Some(p) = pidl_of(path) {
        // SAFETY: a full PIDL of one item selects it in its parent folder; freed afterwards.
        unsafe {
            let _ = SHOpenFolderAndSelectItems(p, None, 0);
            ILFree(Some(p as *const _));
        }
    }
}

pub fn open_with(h: HWND, path: &str) {
    // Prefer AetherRS's centered native Open With dialog (`aetherfiles.exe --openwith <path>`).
    let exe = crate::aether_settings::model::install_dir().join("aetherfiles.exe");
    if exe.is_file() && std::process::Command::new(&exe).args(["--openwith", path]).spawn().is_ok() {
        return;
    }
    let wz = HSTRING::from(path);
    let info = OPENASINFO { pcszFile: PCWSTR(wz.as_ptr()), pcszClass: PCWSTR::null(), oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_EXEC };
    // SAFETY: the path lives for the modal call.
    let _ = unsafe { SHOpenWithDialog(Some(h), &info) };
}

/// Run a shell verb ("print", "edit") on the picture.
pub fn verb(h: HWND, verb: &str, path: &str) -> bool {
    let (v, p) = (HSTRING::from(verb), HSTRING::from(path));
    // SAFETY: NUL-terminated strings that live for the call.
    let r = unsafe { ShellExecuteW(Some(h), &v, &p, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    r.0 as isize > 32
}

fn key(name: &str) -> Option<PROPERTYKEY> {
    let mut k = PROPERTYKEY::default();
    // SAFETY: local NUL-terminated property name.
    unsafe { PSGetPropertyKeyFromName(&HSTRING::from(name), &mut k) }.ok().map(|_| k)
}

fn shown(st: &IPropertyStore, name: &str) -> Option<String> {
    let k = key(name)?;
    // SAFETY: the value is cleared after formatting; the text is freed by `pwstr_take`.
    unsafe {
        let mut v = st.GetValue(&k).ok()?;
        let s = PSFormatForDisplayAlloc(&k, &v, PDFF_DEFAULT).ok().map(pwstr_take);
        let _ = PropVariantClear(&mut v);
        s.map(|s| s.trim_matches(|c: char| c.is_whitespace() || ('\u{200e}'..='\u{200f}').contains(&c) || c == '\u{202a}' || c == '\u{202c}').to_string())
            .filter(|s| !s.is_empty())
    }
}

/// "File information" rows: (label, value). `dims` is the displayed size (after rotation).
pub fn file_info(path: &str, dims: Option<(u32, u32)>) -> Vec<(String, String)> {
    let mut rows: Vec<(String, String)> = Vec::new();
    let mut add = |l: &str, v: Option<String>| {
        if let Some(v) = v {
            rows.push((l.to_string(), v));
        }
    };
    add("File name", Some(super::img::name_of(path).to_string()));
    // SAFETY: read-only property store for a local path.
    let st = unsafe { SHGetPropertyStoreFromParsingName::<_, _, IPropertyStore>(&HSTRING::from(path), None, GPS_BESTEFFORT) }.ok();
    let get = |n: &str| st.as_ref().and_then(|s| shown(s, n));
    add("Date taken", get("System.Photo.DateTaken"));
    add("Date modified", get("System.DateModified"));
    if let Some((w, h)) = dims {
        let mp = w as f64 * h as f64 / 1_000_000.0;
        add("Dimensions", Some(if mp >= 0.1 { format!("{w} x {h} ({mp:.1} MP)") } else { format!("{w} x {h}") }));
    }
    add("Size", get("System.Size"));
    add("Type", get("System.ItemTypeText"));
    let make = get("System.Photo.CameraManufacturer");
    let model = get("System.Photo.CameraModel");
    let camera = match (make, model) {
        (Some(a), Some(b)) if b.to_lowercase().starts_with(&a.to_lowercase()) => Some(b),
        (Some(a), Some(b)) => Some(format!("{a} {b}")),
        (a, b) => a.or(b),
    };
    add("Camera", camera);
    add("F-stop", get("System.Photo.FNumber"));
    add("Exposure time", get("System.Photo.ExposureTime"));
    add("ISO speed", get("System.Photo.ISOSpeed"));
    add("Focal length", get("System.Photo.FocalLength"));
    add("Flash", get("System.Photo.Flash"));
    let folder = std::path::Path::new(path).parent().map(|p| p.to_string_lossy().into_owned());
    add("Folder", folder);
    rows
}
