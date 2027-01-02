//! Photos file actions: open, delete, copy, set as background, show in folder, open with, print, and file info.

use aether_shell_core::media::media_meta::key;
use std::mem::ManuallyDrop;

use windows::core::{w, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{GlobalFree, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{BITMAPINFOHEADER, BI_RGB};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, IWICColorContext, IWICImagingFactory, WICColorContextExifColorSpace,
    WICColorContextProfile, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, IDataObject, CLSCTX_ALL, CLSCTX_INPROC_SERVER, DVASPECT_CONTENT, FORMATETC, STGMEDIUM,
    STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{OleFlushClipboard, OleSetClipboard};
use windows::Win32::UI::Controls::{
    TASKDIALOGCONFIG, TASKDIALOG_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION, TDF_POSITION_RELATIVE_TO_WINDOW,
};
use windows::Win32::UI::Shell::Common::{COMDLG_FILTERSPEC, ITEMIDLIST};
use windows::Win32::UI::Shell::PropertiesSystem::{
    IPropertyStore, PSFormatForDisplayAlloc, SHGetPropertyStoreFromParsingName, GPS_BESTEFFORT,
    PDFF_DEFAULT,
};
use windows::Win32::UI::Shell::{
    FileOpenDialog, FileOperation, FileSaveDialog, IFileOpenDialog, IFileOperation, IFileSaveDialog, IShellItem,
    ILClone, ILFindLastID, ILFree, ILRemoveLastID, SHCreateDataObject, SHCreateItemFromParsingName,
    SHOpenFolderAndSelectItems, SHOpenWithDialog, SHParseDisplayName, ShellExecuteW, FOFX_RECYCLEONDELETE,
    FOF_WANTNUKEWARNING, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, OAIF_ALLOW_REGISTRATION, OAIF_EXEC, OPENASINFO,
    SIGDN_FILESYSPATH,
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

/// Pick a folder to include in the Photos Gallery.
pub fn open_folder_dialog(h: HWND) -> Option<String> {
    use windows::Win32::UI::Shell::FOS_PICKFOLDERS;
    // SAFETY: COM STA on the UI thread.
    unsafe {
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        if let Ok(opts) = dlg.GetOptions() {
            let _ = dlg.SetOptions(opts | FOS_PICKFOLDERS);
        }
        let _ = dlg.SetTitle(w!("Add folder to Gallery"));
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
    // SAFETY: dynamically resolve TaskDialogIndirect (ComCtl32 v6) so unmanifested test runners also load cleanly.
    type TaskDialogIndirectFn = unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut BOOL) -> windows::core::HRESULT;
    // SAFETY: the documented type of TaskDialogIndirect; everything it is given lives for the call.
    let ok = unsafe {
        let hmod = windows::Win32::System::LibraryLoader::LoadLibraryW(w!("comctl32.dll")).ok();
        let f: Option<TaskDialogIndirectFn> = hmod
            .and_then(|m| windows::Win32::System::LibraryLoader::GetProcAddress(m, windows::core::s!("TaskDialogIndirect")))
            .map(|p| std::mem::transmute(p));
        f.map(|func| func(&cfg, &mut pressed, std::ptr::null_mut(), &mut never).is_ok()).unwrap_or(false)
    };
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
    aether_core::clipboard::set_text(h, &format!("\"{path}\""))
}

/// Pure native Undo Delete: locate `original_path` inside `<drive>:\$Recycle.Bin\<SID>\$I*`
/// and move its paired `$R*` payload back to `original_path` instantaneously (0 ms, no PowerShell).
pub fn restore_from_recycle_bin(original_path: &str) -> bool {
    let target = std::path::Path::new(original_path);
    if target.exists() {
        return true;
    }
    let Some(prefix) = original_path.get(..2) else { return false };
    let bin_root = std::path::PathBuf::from(format!("{prefix}\\$Recycle.Bin"));
    let Ok(sids) = std::fs::read_dir(&bin_root) else { return false };
    let needle = original_path.trim().to_ascii_lowercase();

    let mut best: Option<(std::time::SystemTime, std::path::PathBuf, std::path::PathBuf)> = None;
    for sid_entry in sids.flatten() {
        let Ok(entries) = std::fs::read_dir(sid_entry.path()) else { continue };
        for ent in entries.flatten() {
            let fname = ent.file_name().to_string_lossy().into_owned();
            if !fname.starts_with("$I") && !fname.starts_with("$i") {
                continue;
            }
            let Ok(bytes) = std::fs::read(ent.path()) else { continue };
            if bytes.len() < 28 {
                continue;
            }
            let ver = u64::from_le_bytes(bytes[0..8].try_into().unwrap_or([0; 8]));
            let raw_u16 = if ver == 2 && bytes.len() >= 30 {
                let nchars = u32::from_le_bytes(bytes[24..28].try_into().unwrap_or([0; 4])) as usize;
                let max_bytes = bytes.len().saturating_sub(28).min(nchars * 2);
                &bytes[28..28 + max_bytes]
            } else if ver == 1 {
                &bytes[24..]
            } else {
                continue;
            };
            let words: Vec<u16> = raw_u16
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|&w| w != 0)
                .collect();
            let orig = String::from_utf16_lossy(&words);
            if orig.trim().to_ascii_lowercase() == needle {
                let r_name = format!("$R{}", &fname[2..]);
                let r_path = sid_entry.path().join(r_name);
                if r_path.exists() {
                    let mt = ent.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
                    if best.as_ref().is_none_or(|(bt, _, _)| mt >= *bt) {
                        best = Some((mt, r_path, ent.path()));
                    }
                }
            }
        }
    }
    if let Some((_, r_path, i_path)) = best {
        if let Some(parent) = target.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::rename(&r_path, target).is_ok() {
            let _ = std::fs::remove_file(&i_path);
            return true;
        }
    }
    false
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
        super::save::write_png(&out, &img.px, img.w, img.h).map_err(|e| format!("The picture can't be converted: {e}"))?;
        out
    };
    let _ = crate::reg::set_dword(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Wallpapers", "BackgroundType", 0);
    aether_shell_core::media::screen_pictures::same_for_all(&file);
    let wz = HSTRING::from(file.as_str());
    // SAFETY: NUL-terminated path that lives for the call.
    unsafe {
        SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, Some(wz.as_ptr() as *mut _), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE)
            .map_err(|e| e.message())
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

/// Set as > Lock screen using Windows WinRT LockScreen API (per-user, no admin required).
pub fn set_lockscreen(path: &str, img: Option<&Decoded>) -> Result<(), String> {
    let dir = std::path::PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default())
        .join("AetherRS")
        .join("Photos");
    let _ = std::fs::create_dir_all(&dir);
    let out = dir.join("LockScreen.png").to_string_lossy().into_owned();
    if let Some(d) = img {
        super::save::write_png(&out, &d.px, d.w, d.h).map_err(|e| format!("The lock screen picture can't be prepared: {e}"))?;
    } else if std::path::Path::new(path).is_file() {
        std::fs::copy(path, &out).map_err(|e| e.to_string())?;
    } else {
        return Err("The picture is still loading.".into());
    }
    // Native WinRT LockScreen API on a clean MTA thread (zero powershell.exe spawn, STA-safe).
    let path_for_winrt = out.clone();
    std::thread::spawn(move || -> Result<(), String> {
        use windows::Storage::StorageFile;
        use windows::System::UserProfile::LockScreen;
        use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
        // SAFETY: paired with RoUninitialize below only when initialization succeeds on this thread.
        let ro_own = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok();
        let res = (|| -> windows::core::Result<()> {
            let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(&path_for_winrt))?.get()?;
            LockScreen::SetImageFileAsync(&file)?.get()?;
            Ok(())
        })();
        if ro_own {
            // SAFETY: pairs with successful RoInitialize above.
            unsafe { RoUninitialize() };
        }
        res.map_err(|_| "Windows could not update the lock screen image.".to_string())
    })
    .join()
    .map_err(|_| "Windows could not update the lock screen image.".to_string())?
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
    // Prefer AetherRS's centered native Open With dialog (`aetherfiles.exe --openwith-pick <path>`).
    let exe = aether_core::ini::install_dir().join("aetherfiles.exe");
    if exe.is_file() && aether_core::start::Command::new(&exe).args(["--openwith-pick", path]).spawn().is_ok() {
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

/// Save As file dialog for Export / Convert / Frame Export.
pub fn save_file_dialog(h: HWND, default_name: &str, filter_name: &str, filter_spec: &str, default_ext: &str) -> Option<String> {
    let fname_w = HSTRING::from(default_name);
    let flbl_w = HSTRING::from(filter_name);
    let fspec_w = HSTRING::from(filter_spec);
    let fext_w = HSTRING::from(default_ext);
    // SAFETY: COM STA on the UI thread; HSTRINGs outlive the modal Show call.
    unsafe {
        let dlg: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let filt = [COMDLG_FILTERSPEC { pszName: PCWSTR(flbl_w.as_ptr()), pszSpec: PCWSTR(fspec_w.as_ptr()) }];
        let _ = dlg.SetFileTypes(&filt);
        let _ = dlg.SetDefaultExtension(&fext_w);
        let _ = dlg.SetFileName(&fname_w);
        let _ = dlg.SetTitle(w!("Export picture"));
        dlg.Show(Some(h)).ok()?;
        let it = dlg.GetResult().ok()?;
        Some(pwstr_take(it.GetDisplayName(SIGDN_FILESYSPATH).ok()?))
    }
}

/// Read an image (`CF_DIBV5` or `CF_DIB`) from the Windows clipboard and write it as a PNG into `%TEMP%\AetherRS\`.
pub fn clipboard_to_temp_png() -> Result<String, String> {
    const CF_DIB_U32: u32 = 8;
    const CF_DIBV5_U32: u32 = 17;
    let (px, w, h) = unsafe {
        // SAFETY: OpenClipboard / GlobalLock / GlobalUnlock / CloseClipboard paired on calling thread.
        if OpenClipboard(None).is_err() {
            return Err("Could not open clipboard".into());
        }
        let handle = GetClipboardData(CF_DIBV5_U32).or_else(|_| GetClipboardData(CF_DIB_U32));
        let Ok(hnd) = handle else {
            let _ = CloseClipboard();
            return Err("No image found on clipboard".into());
        };
        let hg = HGLOBAL(hnd.0);
        let total = GlobalSize(hg);
        let ptr = GlobalLock(hg) as *const u8;
        if ptr.is_null() || total < std::mem::size_of::<BITMAPINFOHEADER>() {
            if !ptr.is_null() {
                let _ = GlobalUnlock(hg);
            }
            let _ = CloseClipboard();
            return Err("Clipboard image is empty".into());
        }
        let bytes = std::slice::from_raw_parts(ptr, total);
        let hdr = *(ptr as *const BITMAPINFOHEADER);
        let w = hdr.biWidth.unsigned_abs();
        let h_px = hdr.biHeight.unsigned_abs();
        let top_down = hdr.biHeight < 0;
        let bpp = hdr.biBitCount;
        let hdr_sz = hdr.biSize as usize;
        let mask_extra = if hdr.biCompression == 3 && hdr_sz == 40 { 12 } else { 0 };
        let clr_used = if hdr.biClrUsed > 0 { hdr.biClrUsed as usize * 4 } else { 0 };
        let offset = hdr_sz + mask_extra + clr_used;
        let res: Result<(Vec<u8>, u32, u32), String> = if w == 0 || h_px == 0 || w > 12_000 || h_px > 12_000 || !matches!(bpp, 24 | 32) {
            Err("Unsupported clipboard image format".into())
        } else {
            let stride = ((w as usize * bpp as usize + 31) / 32) * 4;
            if offset + stride * h_px as usize > bytes.len() {
                Err("Clipboard image data is truncated".into())
            } else {
                let mut out = vec![0u8; (w as usize) * (h_px as usize) * 4];
                for y in 0..h_px as usize {
                    let sy = if top_down { y } else { h_px as usize - 1 - y };
                    let row = &bytes[offset + sy * stride..offset + (sy + 1) * stride];
                    let dst = &mut out[y * (w as usize) * 4..(y + 1) * (w as usize) * 4];
                    if bpp == 32 {
                        for x in 0..w as usize {
                            let b = row[x * 4];
                            let g = row[x * 4 + 1];
                            let r = row[x * 4 + 2];
                            dst[x * 4] = b;
                            dst[x * 4 + 1] = g;
                            dst[x * 4 + 2] = r;
                            dst[x * 4 + 3] = 255;
                        }
                    } else {
                        for x in 0..w as usize {
                            dst[x * 4] = row[x * 3];
                            dst[x * 4 + 1] = row[x * 3 + 1];
                            dst[x * 4 + 2] = row[x * 3 + 2];
                            dst[x * 4 + 3] = 255;
                        }
                    }
                }
                Ok((out, w, h_px))
            }
        };
        let _ = GlobalUnlock(hg);
        let _ = CloseClipboard();
        res?
    };
    let dir = std::env::temp_dir().join("AetherRS");
    let _ = std::fs::create_dir_all(&dir);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let out = dir.join(format!("clipboard_{ts}.png")).to_string_lossy().into_owned();
    super::save::write_png(&out, &px, w, h)?;
    Ok(out)
}

/// Extract embedded ICC color profile description or EXIF color space via WIC.
fn read_color_profile(path: &str) -> Option<String> {
    // SAFETY: local WIC factory and decoder read-only metadata probe.
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let dec = f
            .CreateDecoderFromFilename(
                &HSTRING::from(path),
                None,
                windows::Win32::Foundation::GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;
        let frame = dec.GetFrame(0).ok()?;
        let mut n = 0u32;
        if frame.GetColorContexts(&mut [], &mut n).is_err() || n == 0 || n > 8 {
            return None;
        }
        let mut ctx: Vec<Option<IWICColorContext>> = (0..n).map(|_| f.CreateColorContext().ok()).collect();
        if !ctx.iter().all(Option::is_some) || frame.GetColorContexts(&mut ctx, &mut n).is_err() {
            return None;
        }
        for c in ctx.into_iter().flatten() {
            let Ok(kind) = c.GetType() else { continue };
            if kind == WICColorContextExifColorSpace {
                if let Ok(cs) = c.GetExifColorSpace() {
                    return Some(match cs {
                        1 => "sRGB IEC61966-2.1".into(),
                        2 => "Adobe RGB (1998)".into(),
                        _ => format!("EXIF Color Space ({cs})"),
                    });
                }
            } else if kind == WICColorContextProfile {
                let mut need = 0u32;
                let _ = c.GetProfileBytes(&mut [], &mut need);
                if (128..=512 * 1024).contains(&need) {
                    let mut buf = vec![0u8; need as usize];
                    if c.GetProfileBytes(&mut buf, &mut need).is_ok() {
                        if let Some(desc) = parse_icc_desc(&buf) {
                            return Some(desc);
                        }
                        return Some(format!("Embedded ICC ({} KB)", need.div_ceil(1024)));
                    }
                }
            }
        }
        None
    }
}

fn parse_icc_desc(icc: &[u8]) -> Option<String> {
    if icc.len() < 132 {
        return None;
    }
    let tag_count = u32::from_be_bytes([icc[128], icc[129], icc[130], icc[131]]) as usize;
    let mut pos = 132usize;
    for _ in 0..tag_count.min(64) {
        if pos + 12 > icc.len() {
            break;
        }
        let sig = &icc[pos..pos + 4];
        let off = u32::from_be_bytes([icc[pos + 4], icc[pos + 5], icc[pos + 6], icc[pos + 7]]) as usize;
        let sz = u32::from_be_bytes([icc[pos + 8], icc[pos + 9], icc[pos + 10], icc[pos + 11]]) as usize;
        pos += 12;
        if sig == b"desc" && off + 12 <= icc.len() && off + sz <= icc.len() {
            let kind = &icc[off..off + 4];
            if kind == b"desc" && off + 12 <= icc.len() {
                let n = u32::from_be_bytes([icc[off + 8], icc[off + 9], icc[off + 10], icc[off + 11]]) as usize;
                let end = (off + 12 + n.saturating_sub(1)).min(off + sz);
                if end > off + 12 {
                    let s = String::from_utf8_lossy(&icc[off + 12..end]).trim().to_string();
                    if !s.is_empty() {
                        return Some(s);
                    }
                }
            } else if kind == b"mluc" && off + 28 <= icc.len() {
                let rec_len = u32::from_be_bytes([icc[off + 20], icc[off + 21], icc[off + 22], icc[off + 23]]) as usize;
                let rec_off = u32::from_be_bytes([icc[off + 24], icc[off + 25], icc[off + 26], icc[off + 27]]) as usize;
                let start = off + rec_off;
                let end = (start + rec_len).min(off + sz);
                if end > start && (end - start) >= 2 {
                    let u16s: Vec<u16> = icc[start..end].chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
                    let s = String::from_utf16_lossy(&u16s).trim().to_string();
                    if !s.is_empty() {
                        return Some(s);
                    }
                }
            }
        }
    }
    None
}

fn parse_gps_coord(raw: &str) -> Option<f64> {
    let s = raw.trim();
    if let Ok(v) = s.replace(',', ".").parse::<f64>() {
        return v.is_finite().then_some(v);
    }
    let sign = if s.ends_with('S') || s.ends_with('s') || s.ends_with('W') || s.ends_with('w') || s.starts_with('-') {
        -1.0
    } else {
        1.0
    };
    let nums: Vec<f64> = s
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .filter(|t| !t.is_empty())
        .filter_map(|t| t.parse::<f64>().ok())
        .collect();
    match nums.as_slice() {
        [d] => Some(sign * *d),
        [d, m] => Some(sign * (*d + *m / 60.0)),
        [d, m, sec, ..] => Some(sign * (*d + *m / 60.0 + *sec / 3600.0)),
        _ => None,
    }
}

pub struct PhotoMetaInfo {
    pub rows: Vec<(String, String)>,
    pub gps: Option<(f64, f64)>,
}

/// Full inspector metadata including camera, lens, EXIF exposure, ICC color profile, frames/layers, and GPS coordinates.
pub fn file_info_full(path: &str, dims: Option<(u32, u32)>, frames: u32, layers: usize) -> PhotoMetaInfo {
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
    if layers > 1 {
        add("Layers", Some(format!("{layers} resolutions")));
    } else if frames > 1 {
        add("Frames", Some(format!("{frames} animation frames")));
    }
    add("Size", get("System.Size"));
    add("Type", get("System.ItemTypeText"));
    add("Color profile", read_color_profile(path));
    let make = get("System.Photo.CameraManufacturer");
    let model = get("System.Photo.CameraModel");
    let camera = match (make, model) {
        (Some(a), Some(b)) if b.to_lowercase().starts_with(&a.to_lowercase()) => Some(b),
        (Some(a), Some(b)) => Some(format!("{a} {b}")),
        (a, b) => a.or(b),
    };
    add("Camera", camera);
    add("Lens", get("System.Photo.LensModel"));
    add("F-stop", get("System.Photo.FNumber"));
    add("Exposure time", get("System.Photo.ExposureTime"));
    add("ISO speed", get("System.Photo.ISOSpeed"));
    add("Focal length", get("System.Photo.FocalLength"));
    add("Flash", get("System.Photo.Flash"));
    let gps = get("System.GPS.LatitudeDecimal")
        .or_else(|| get("System.GPS.Latitude"))
        .and_then(|a| parse_gps_coord(&a))
        .zip(
            get("System.GPS.LongitudeDecimal")
                .or_else(|| get("System.GPS.Longitude"))
                .and_then(|b| parse_gps_coord(&b)),
        )
        .filter(|&(lat, lon)| (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) && (lat != 0.0 || lon != 0.0));
    if let Some((lat, lon)) = gps {
        add("GPS", Some(format!("{lat:.5}°, {lon:.5}°")));
    }
    let folder = std::path::Path::new(path).parent().map(|p| p.to_string_lossy().into_owned());
    add("Folder", folder);
    PhotoMetaInfo { rows, gps }
}

/// "File information" rows: (label, value). `dims` is the displayed size (after rotation).
pub fn file_info(path: &str, dims: Option<(u32, u32)>) -> Vec<(String, String)> {
    file_info_full(path, dims, 1, 0).rows
}
