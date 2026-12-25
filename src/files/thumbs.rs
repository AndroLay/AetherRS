//! Custom thumbnails (Rust + WIC) for image files Windows cannot create thumbnails for
//! (2026-11-19, user request).
//!
//! Background: the Pictures folder lives in the OneDrive sync root; Windows asks the OneDrive provider for thumbnails
//! ({021E4F06-...}), which fails (WTS_E_FAILEDEXTRACTION) when OneDrive.exe is not running.
//!
//! How it works: the view uses FVO_VISTALAYOUT (SysListView32, not the DirectUI ItemsView) so custom draw can
//! be used. SHELLDLL_DefView is subclassed; on CDDS_ITEMPOSTPAINT, for reparse-point (OneDrive) image files
//! while OneDrive is not running, the icon box is overdrawn with our own thumbnail. Thumbnails are made on one background
//! thread (WIC, Fant scaling, PBGRA) and sent as an HBITMAP; the UI-thread cache is limited to CACHE_BYTES (LRU).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::{Condvar, Mutex, OnceLock};

use windows::core::{w, Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{GENERIC_READ, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AlphaBlend, CreateCompatibleDC, CreateDIBSection, CreateSolidBrush, DeleteDC, DeleteObject, FillRect, GetPixel,
    InvalidateRect, SelectObject, AC_SRC_ALPHA, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
    HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, IWICPalette,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::Storage::FileSystem::GetFileAttributesW;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::Controls::{
    CDDS_ITEMPOSTPAINT, CDDS_ITEMPREPAINT, CDDS_PREPAINT, CDIS_SELECTED, CDRF_NEWFONT, CDRF_NOTIFYITEMDRAW,
    CDRF_NOTIFYPOSTPAINT, LVIR_BOUNDS, LVIR_ICON, LVIR_LABEL, LVM_GETITEMRECT, LVM_GETVIEW, LV_VIEW_ICON,
    LV_VIEW_TILE, NMHDR, NMLVCUSTOMDRAW, NM_CUSTOMDRAW,
};
use windows::Win32::UI::Shell::Common::{ITEMIDLIST, STRRET};
use windows::Win32::UI::Shell::{
    DefSubclassProc, IFolderView, IPersistFolder2, IShellFolder, IShellView, RemoveWindowSubclass, SHGetPathFromIDListW,
    SetWindowSubclass, StrRetToStrW, SHGDNF, SHGDN_FORPARSING, SHGDN_INFOLDER,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, PostMessageW, RegisterWindowMessageW, SendMessageW, WM_NCDESTROY, WM_NOTIFY,
};

use crate::sync::SyncCell;

const SUBCLASS_ID: usize = 0x5731_3254;
const HOST_BG_SUBCLASS_ID: usize = 0x5731_3255;
const CACHE_BYTES: usize = 16 << 20;
const QUEUE_MAX: usize = 48;
const EXTS: &[&str] = &["png", "jpg", "jpeg", "bmp", "gif", "webp", "heic", "heif", "tif", "tiff", "ico", "jfif"];

enum Entry {
    Skip,
    Failed,
    Pending(u64),
    Ready { bmp: HBITMAP, w: i32, h: i32, used: u64 },
}

struct View {
    hwnd: HWND,
    fv: IFolderView,
    sf: IShellFolder,
    dir: String,
}

static VIEWS: SyncCell<RefCell<Vec<View>>> = SyncCell::new(RefCell::new(Vec::new()));
static CACHE: SyncCell<RefCell<(BTreeMap<String, Entry>, usize)>> = SyncCell::new(RefCell::new((BTreeMap::new(), 0)));
static ONEDRIVE: SyncCell<RefCell<(u64, bool)>> = SyncCell::new(RefCell::new((0, false)));

struct Req {
    key: String,
    path: String,
    size: i32,
    hwnd: isize,
}
struct Res {
    key: String,
    bmp: isize,
    w: i32,
    h: i32,
}

static QUEUE: OnceLock<(Mutex<Vec<Req>>, Condvar)> = OnceLock::new();

fn ready_msg() -> u32 {
    static M: OnceLock<u32> = OnceLock::new();
    // SAFETY: the message name is NUL-terminated.
    *M.get_or_init(|| unsafe { RegisterWindowMessageW(w!("W12FilesThumbReady")) })
}

fn now_ms() -> u64 {
    // SAFETY: no preconditions.
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

/// Is OneDrive.exe running? The result is cached for 3 seconds (process snapshots are not cheap).
fn onedrive_running() -> bool {
    let mut c = ONEDRIVE.borrow_mut();
    let t = now_ms();
    if t.saturating_sub(c.0) > 3000 || c.0 == 0 {
        c.0 = t;
        c.1 = crate::files::frame::process_running("onedrive.exe");
    }
    c.1
}

/// Attach to a new view (called from OnViewCreated). File system folders only.
pub(crate) fn attach(sv: &IShellView) {
    // SAFETY: all interfaces come from the live view; PIDLs are freed.
    unsafe {
        let Ok(hwnd) = sv.GetWindow() else { return };
        let Ok(fv) = sv.cast::<IFolderView>() else { return };
        let Ok(sf) = fv.GetFolder::<IShellFolder>() else { return };
        let Ok(pf) = fv.GetFolder::<IPersistFolder2>() else { return };
        let Ok(pidl) = pf.GetCurFolder() else { return };
        let mut buf = [0u16; 260];
        let ok = SHGetPathFromIDListW(pidl, &mut buf).as_bool();
        CoTaskMemFree(Some(pidl as *const c_void));
        if !ok || buf[0] == 0 {
            return;
        }
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let dir = String::from_utf16_lossy(&buf[..n]);
        if VIEWS.borrow().iter().any(|v| v.hwnd == hwnd) {
            return;
        }
        if SetWindowSubclass(hwnd, Some(subproc), SUBCLASS_ID, 0).as_bool() {
            VIEWS.borrow_mut().push(View { hwnd, fv, sf, dir });
        }
        // Also paint ExplorerBrowserControl parent background with the theme color so horizontal
        // resize/splitter drags never expose an unpainted white strip behind SHELLDLL_DefView.
        if let Ok(parent) = windows::Win32::UI::WindowsAndMessaging::GetParent(hwnd) {
            if !parent.0.is_null() {
                let _ = SetWindowSubclass(parent, Some(host_bg_subproc), HOST_BG_SUBCLASS_ID, 0);
            }
        }
    }
}

/// Fill newly exposed background areas of ExplorerBrowserControl with the active theme surface color.
unsafe extern "system" fn host_bg_subproc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM, _id: usize, _ref: usize) -> LRESULT {
    if m == windows::Win32::UI::WindowsAndMessaging::WM_ERASEBKGND {
        let hdc = HDC(wp.0 as *mut c_void);
        if !hdc.0.is_null() {
            let mut rc = RECT::default();
            if windows::Win32::Graphics::Gdi::GetClipBox(hdc, &mut rc).0 > 0 {
                let dark = crate::files::chrome::DARK.load(std::sync::atomic::Ordering::Relaxed);
                crate::files::chrome::fill(hdc, &rc, crate::files::chrome::pal(dark).raised);
            }
        }
        return LRESULT(1);
    }
    if m == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(h, Some(host_bg_subproc), HOST_BG_SUBCLASS_ID);
    }
    DefSubclassProc(h, m, wp, lp)
}

unsafe extern "system" fn subproc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM, _id: usize, _ref: usize) -> LRESULT {
    if m == windows::Win32::UI::WindowsAndMessaging::WM_ERASEBKGND {
        let hdc = HDC(wp.0 as *mut c_void);
        if !hdc.0.is_null() {
            let mut rc = RECT::default();
            if windows::Win32::Graphics::Gdi::GetClipBox(hdc, &mut rc).0 > 0 {
                let dark = crate::files::chrome::DARK.load(std::sync::atomic::Ordering::Relaxed);
                crate::files::chrome::fill(hdc, &rc, crate::files::chrome::pal(dark).raised);
            }
        }
        return LRESULT(1);
    }
    if m == WM_NOTIFY && lp.0 != 0 {
        let nm = &*(lp.0 as *const NMHDR);
        if nm.code == NM_CUSTOMDRAW {
            let r = DefSubclassProc(h, m, wp, lp);
            let cd = &mut *(lp.0 as *mut NMLVCUSTOMDRAW);
            let stage = cd.nmcd.dwDrawStage;
            if stage == CDDS_PREPAINT {
                return LRESULT(r.0 | CDRF_NOTIFYITEMDRAW as isize);
            }
            if stage == CDDS_ITEMPREPAINT {
                let mut extra = CDRF_NOTIFYPOSTPAINT as isize;
                if crate::files::tags::highlights_enabled() && (cd.nmcd.uItemState & CDIS_SELECTED).0 == 0 {
                    if let Some(path) = item_path(h, cd.nmcd.dwItemSpec as i32) {
                        let cols = crate::files::tags::colors_for_path(&path);
                        if let Some(&first) = cols.first() {
                            let dark = crate::files::chrome::DARK.load(std::sync::atomic::Ordering::Relaxed);
                            let base = crate::files::chrome::pal(dark).raised;
                            let tint = crate::files::chrome::blend(base, first, if dark { 0.16 } else { 0.12 });
                            cd.clrTextBk = crate::files::tags::colorref_of(tint);
                            extra |= CDRF_NEWFONT as isize;
                        }
                    }
                }
                return LRESULT(r.0 | extra);
            }
            if stage == CDDS_ITEMPOSTPAINT {
                let idx = cd.nmcd.dwItemSpec as i32;
                draw_item(h, nm.hwndFrom, cd.nmcd.hdc, idx);
                if crate::files::tags::highlights_enabled() {
                    draw_tag_badges(h, nm.hwndFrom, cd.nmcd.hdc, idx);
                }
            }
            return r;
        }
        // LVN_ITEMACTIVATE (-114): unified file activation (honors user "Always" default, routes
        // built-in/UWP types to AetherRS apps, and opens our rich Open With dialog instead of broken OpenWith.exe).
        if nm.code == (-114i32) as u32 {
            let act = &*(lp.0 as *const windows::Win32::UI::Controls::NMITEMACTIVATE);
            if act.iItem >= 0 {
                if let Some(path) = item_path(h, act.iItem) {
                    let p = std::path::Path::new(&path);
                    let owner = windows::Win32::UI::WindowsAndMessaging::GetAncestor(
                        h,
                        windows::Win32::UI::WindowsAndMessaging::GA_ROOT,
                    );
                    if crate::files::openwith::activate_file(owner, p) {
                        return LRESULT(0);
                    }
                }
            }
        }
    } else if m == ready_msg() && lp.0 != 0 {
        let res = Box::from_raw(lp.0 as *mut Res);
        on_ready(h, *res);
        return LRESULT(0);
    } else if m == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(h, Some(subproc), SUBCLASS_ID);
        VIEWS.borrow_mut().retain(|v| v.hwnd != h);
    }
    DefSubclassProc(h, m, wp, lp)
}

/// Full path of item `i` in view `h`.
unsafe fn item_path(h: HWND, i: i32) -> Option<String> {
    let views = VIEWS.borrow();
    let v = views.iter().find(|v| v.hwnd == h)?;
    let pidl: *mut ITEMIDLIST = v.fv.Item(i).ok()?;
    let mut sr = STRRET::default();
    let mut out = None;
    if v.sf.GetDisplayNameOf(pidl, SHGDNF(SHGDN_INFOLDER.0 | SHGDN_FORPARSING.0), &mut sr).is_ok() {
        let mut p = PWSTR::null();
        if StrRetToStrW(&mut sr, Some(pidl), &mut p).is_ok() {
            out = p.to_string().ok().map(|n| format!("{}\\{}", v.dir.trim_end_matches('\\'), n));
            CoTaskMemFree(Some(p.0 as *const c_void));
        }
    }
    CoTaskMemFree(Some(pidl as *const c_void));
    out
}

/// Repaint all live Explorer list views (e.g. after toggling tag highlights or recoloring a tag).
pub(crate) fn repaint_all() {
    let hwnds: Vec<HWND> = VIEWS.borrow().iter().map(|v| v.hwnd).collect();
    for h in hwnds {
        unsafe {
            if let Ok(lv) = FindWindowExW(Some(h), None, w!("SysListView32"), PCWSTR::null()) {
                let _ = InvalidateRect(Some(lv), None, true);
            }
            let _ = InvalidateRect(Some(h), None, false);
        }
    }
}

/// Draw crisp colored tag dots for tagged items across Details, List, Tiles, and Icon views.
unsafe fn draw_tag_badges(h: HWND, lv: HWND, hdc: HDC, i: i32) {
    let Some(path) = item_path(h, i) else { return };
    let cols = crate::files::tags::colors_for_path(&path);
    if cols.is_empty() {
        return;
    }
    let view = SendMessageW(lv, LVM_GETVIEW, None, None).0 as u32;
    let is_icon = view == LV_VIEW_ICON || view == LV_VIEW_TILE;
    let mut rc = RECT {
        left: if is_icon { LVIR_ICON as i32 } else { LVIR_LABEL as i32 },
        ..Default::default()
    };
    if SendMessageW(lv, LVM_GETITEMRECT, Some(WPARAM(i as usize)), Some(LPARAM(&mut rc as *mut RECT as isize))).0 == 0 {
        let mut brc = RECT { left: LVIR_BOUNDS as i32, ..Default::default() };
        if SendMessageW(lv, LVM_GETITEMRECT, Some(WPARAM(i as usize)), Some(LPARAM(&mut brc as *mut RECT as isize))).0 == 0 {
            return;
        }
        rc = brc;
    }
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(lv).max(96) as i32;
    let rad = (4 * dpi / 96).max(3);
    let step = rad * 2 + (3 * dpi / 96).max(2);
    let count = cols.len().min(4) as i32;
    if is_icon {
        let mut x = rc.right - rad * 2 - (2 * dpi / 96).max(1);
        let y = rc.top + (2 * dpi / 96).max(1);
        for &col in cols.iter().take(4).rev() {
            crate::files::chrome::round_fill(
                hdc,
                &RECT { left: x, top: y, right: x + rad * 2, bottom: y + rad * 2 },
                rad,
                col,
            );
            x -= step;
        }
    } else {
        let total_w = count * step;
        let mut x = (rc.right - total_w - (4 * dpi / 96).max(2)).max(rc.left + (4 * dpi / 96).max(2));
        let cy = (rc.top + rc.bottom) / 2;
        for &col in cols.iter().take(4) {
            crate::files::chrome::round_fill(
                hdc,
                &RECT { left: x, top: cy - rad, right: x + rad * 2, bottom: cy + rad },
                rad,
                col,
            );
            x += step;
        }
    }
}

/// Evict cached thumbnails under `dir` so Refresh (F5) immediately re-decodes modified images.
pub(crate) fn clear_dir(dir: &str) {
    let prefix = format!("{}\\", dir.trim_end_matches('\\').to_lowercase());
    let mut c = CACHE.borrow_mut();
    let keys: Vec<String> = c.0.keys().filter(|k| k.starts_with(&prefix)).cloned().collect();
    for k in keys {
        if let Some(Entry::Ready { bmp, w, h, .. }) = c.0.remove(&k) {
            c.1 = c.1.saturating_sub((w * h * 4) as usize);
            let _ = unsafe { DeleteObject(HGDIOBJ(bmp.0)) };
        }
    }
}

/// Need our own thumbnail? Image files when explorer.exe is not running (standalone / AetherRS shell)
/// or OneDrive placeholders while OneDrive is not running.
fn needs_own(path: &str) -> bool {
    let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    if !EXTS.contains(&ext.as_str()) {
        return false;
    }
    let wz = crate::wide::to_wide_z(path);
    // SAFETY: wz is NUL-terminated.
    let a = unsafe { GetFileAttributesW(PCWSTR(wz.as_ptr())) };
    if a == u32::MAX || a & 0x10 != 0 {
        return false;
    }
    // Never decode giant print-production images (> 30 MB TIFF/etc.) inline in the thumbnail worker.
    if std::fs::metadata(path).is_ok_and(|m| m.len() > 30 * 1024 * 1024) {
        return false;
    }
    if !crate::files::frame::explorer_process_running() {
        return true;
    }
    a & 0x400 != 0 && !onedrive_running()
}

unsafe fn draw_item(h: HWND, lv: HWND, hdc: HDC, i: i32) {
    let view = SendMessageW(lv, LVM_GETVIEW, None, None).0 as u32;
    if view != LV_VIEW_ICON && view != LV_VIEW_TILE {
        return;
    }
    let mut rc = RECT { left: LVIR_ICON as i32, ..Default::default() };
    if SendMessageW(lv, LVM_GETITEMRECT, Some(WPARAM(i as usize)), Some(LPARAM(&mut rc as *mut RECT as isize))).0 == 0 {
        return;
    }
    let size = (rc.right - rc.left).min(rc.bottom - rc.top);
    if size < 40 {
        return;
    }
    let Some(path) = item_path(h, i) else { return };
    let key = format!("{}|{}", path.to_lowercase(), size);
    let mut c = CACHE.borrow_mut();
    let t = now_ms();
    match c.0.get_mut(&key) {
        Some(Entry::Skip) | Some(Entry::Failed) => {}
        Some(Entry::Ready { bmp, w, h: bh, used }) => {
            *used = t;
            paint(hdc, &rc, *bmp, *w, *bh);
        }
        Some(Entry::Pending(at)) => {
            if t.saturating_sub(*at) > 4000 {
                *at = t;
                enqueue(Req { key, path, size, hwnd: h.0 as isize });
            }
        }
        None => {
            if needs_own(&path) {
                c.0.insert(key.clone(), Entry::Pending(t));
                enqueue(Req { key, path, size, hwnd: h.0 as isize });
            } else {
                c.0.insert(key, Entry::Skip);
            }
        }
    }
}

/// Cover the generic icon with the box background color (taken from its corner, so the selection highlight carries over), then draw
/// the thumbnail centered at the bottom like Explorer.
unsafe fn paint(hdc: HDC, rc: &RECT, bmp: HBITMAP, w: i32, h: i32) {
    let bg = GetPixel(hdc, rc.left + 1, rc.top + 1);
    let br = CreateSolidBrush(bg);
    FillRect(hdc, rc, br);
    let _ = DeleteObject(HGDIOBJ(br.0));
    let mem = CreateCompatibleDC(Some(hdc));
    if mem.0.is_null() {
        return;
    }
    let old = SelectObject(mem, HGDIOBJ(bmp.0));
    let x = rc.left + (rc.right - rc.left - w) / 2;
    let y = rc.bottom - h;
    let bf = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
    let _ = AlphaBlend(hdc, x, y, w, h, mem, 0, 0, w, h, bf);
    SelectObject(mem, old);
    let _ = DeleteDC(mem);
}

fn on_ready(h: HWND, r: Res) {
    let mut c = CACHE.borrow_mut();
    let bytes = (r.w.max(0) as usize) * (r.h.max(0) as usize) * 4;
    let e = if r.bmp == 0 {
        Entry::Failed
    } else {
        c.1 += bytes;
        Entry::Ready { bmp: HBITMAP(r.bmp as *mut c_void), w: r.w, h: r.h, used: now_ms() }
    };
    if let Some(Entry::Ready { bmp, w, h, .. }) = c.0.insert(r.key, e) {
        c.1 = c.1.saturating_sub((w * h * 4) as usize);
        // SAFETY: the old bitmap belongs to the cache.
        let _ = unsafe { DeleteObject(HGDIOBJ(bmp.0)) };
    }
    // LRU: evict the least recently used until under the limit.
    while c.1 > CACHE_BYTES {
        let oldest = c
            .0
            .iter()
            .filter_map(|(k, e)| if let Entry::Ready { used, .. } = e { Some((k.clone(), *used)) } else { None })
            .min_by_key(|x| x.1);
        let Some((k, _)) = oldest else { break };
        if let Some(Entry::Ready { bmp, w, h, .. }) = c.0.remove(&k) {
            c.1 = c.1.saturating_sub((w * h * 4) as usize);
            // SAFETY: bitmap owned by the cache.
            let _ = unsafe { DeleteObject(HGDIOBJ(bmp.0)) };
        }
    }
    if c.0.len() > 20_000 {
        c.0.retain(|_, e| matches!(e, Entry::Ready { .. }));
    }
    drop(c);
    // SAFETY: list window that is a child of this view.
    unsafe {
        if let Ok(lv) = FindWindowExW(Some(h), None, w!("SysListView32"), PCWSTR::null()) {
            let _ = InvalidateRect(Some(lv), None, false);
        }
    }
}

fn enqueue(r: Req) {
    let q = QUEUE.get_or_init(|| {
        let _ = std::thread::Builder::new().name("w12-thumbs".into()).spawn(worker);
        (Mutex::new(Vec::new()), Condvar::new())
    });
    if let Ok(mut v) = q.0.lock() {
        if v.len() >= QUEUE_MAX {
            v.remove(0); // the oldest is dropped; rescheduled when that item is painted again (Pending > 4 s)
        }
        v.push(r);
        q.1.notify_one();
    }
}

fn worker() {
    // SAFETY: initialize COM on this thread once.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let wic: Option<IWICImagingFactory> = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }.ok();
    let Some((m, cv)) = QUEUE.get() else { return };
    loop {
        let req = {
            let Ok(mut v) = m.lock() else { return };
            while v.is_empty() {
                v = match cv.wait(v) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
            v.pop().unwrap() // newest first: items visible after fast scrolling
        };
        let (bmp, w, h) = wic.as_ref().and_then(|f| make(f, &req.path, req.size)).unwrap_or((0, 0, 0));
        let res = Box::into_raw(Box::new(Res { key: req.key, bmp, w, h }));
        // SAFETY: view hwnd; if sending fails, resources are freed here.
        unsafe {
            if PostMessageW(Some(HWND(req.hwnd as *mut c_void)), ready_msg(), WPARAM(0), LPARAM(res as isize)).is_err() {
                let r = Box::from_raw(res);
                if r.bmp != 0 {
                    let _ = DeleteObject(HGDIOBJ(r.bmp as *mut c_void));
                }
            }
        }
    }
}

/// Decode `path` and scale it to fit in a `size` box (never enlarged). Result: a top-down PBGRA HBITMAP.
fn make(f: &IWICImagingFactory, path: &str, size: i32) -> Option<(isize, i32, i32)> {
    let wz = crate::wide::to_wide_z(path);
    // SAFETY: WIC interfaces are used on this thread only; the DIB buffer is w*h*4 bytes.
    unsafe {
        let dec = f.CreateDecoderFromFilename(PCWSTR(wz.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = dec.GetFrame(0).ok()?;
        let (mut sw, mut sh) = (0u32, 0u32);
        frame.GetSize(&mut sw, &mut sh).ok()?;
        if sw == 0 || sh == 0 {
            return None;
        }
        let k = (size as f64 / sw.max(sh) as f64).min(1.0);
        let w = ((sw as f64 * k).round() as u32).max(1);
        let h = ((sh as f64 * k).round() as u32).max(1);
        let sc = f.CreateBitmapScaler().ok()?;
        sc.Initialize(&frame, w, h, WICBitmapInterpolationModeFant).ok()?;
        let cv = f.CreateFormatConverter().ok()?;
        cv.Initialize(&sc, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None::<&IWICPalette>, 0.0, WICBitmapPaletteTypeCustom)
            .ok()?;
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w as i32;
        bi.bmiHeader.biHeight = -(h as i32);
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;
        let mut bits: *mut c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            return None;
        }
        let buf = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
        if cv.CopyPixels(std::ptr::null(), w * 4, buf).is_err() {
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            return None;
        }
        Some((bmp.0 as isize, w as i32, h as i32))
    }
}

use std::mem::size_of;
