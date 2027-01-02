//! Space: True Instant Quick Look for File Explorer.
//! Supports crisp image preview (WIC + Shell thumbnail fallback for video/PDF/Office/RAW),
//! scrollable text/code/Markdown with line numbers, ZIP archive content inspector,
//! folder summary, media metadata, and Left/Right sibling file navigation without closing.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use windows::core::{Interface, HSTRING, PCWSTR};
use windows::Win32::Foundation::{GENERIC_READ, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateCompatibleDC, DeleteDC, DeleteObject, EndPaint, GetDIBits, GetObjectW,
    InvalidateRect, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
    PAINTSTRUCT,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICBitmapSource, IWICImagingFactory,
    IWICPalette, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_DOWN, VK_ESCAPE, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_RESIZETOFIT,
    SIIGBF_THUMBNAILONLY,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app_frame::{apply_frame, want_dark};
use crate::canvas::{Canvas, Color, Font, Rect};
use crate::files::tags::rgba;
use crate::wide::{pcw, to_wide_z};

const QL_CLASS: &str = "AetherRSQuickLook";

enum QlContent {
    Image { px: Vec<u32>, w: u32, h: u32, sub_note: String },
    Lines { lines: Vec<String>, numbered: bool, header: String },
    Info { msg: String },
}

struct QlState {
    hwnd: HWND,
    owner: HWND,
    path: PathBuf,
    siblings: Vec<PathBuf>,
    sib_idx: usize,
    title: String,
    meta: String,
    content: QlContent,
    scroll: f32,
    scroll_max: f32,
    dark: bool,
    scale: f32,
    w: f32,
    h: f32,
}

thread_local! {
    static QL: RefCell<Option<QlState>> = const { RefCell::new(None) };
}

fn is_text_ext(ext: &str) -> bool {
    matches!(
        ext,
        "txt" | "md" | "markdown" | "rs" | "toml" | "json" | "yaml" | "yml" | "ini" | "cfg"
            | "log" | "xml" | "html" | "htm" | "css" | "scss" | "js" | "jsx" | "ts" | "tsx"
            | "py" | "c" | "cpp" | "cc" | "h" | "hpp" | "ps1" | "bat" | "cmd" | "sh" | "csv"
            | "sql" | "java" | "cs" | "go" | "rb" | "php" | "lua" | "zig" | "swift" | "kt"
            | "gradle" | "env" | "gitignore" | "dockerfile" | "makefile" | "svg"
    )
}

fn is_image_ext(ext: &str) -> bool {
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "jpe" | "jfif" | "bmp" | "gif" | "webp" | "ico" | "tif"
            | "tiff" | "heic" | "heif" | "avif" | "dds" | "dng" | "jxr"
    )
}

fn is_thumb_rich_ext(ext: &str) -> bool {
    matches!(
        ext,
        "pdf" | "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "m4v" | "psd" | "psb" | "ai"
            | "docx" | "pptx" | "xlsx" | "cr2" | "cr3" | "nef" | "arw" | "raf" | "orf" | "mp3"
            | "flac" | "m4a"
    )
}

fn decode_wic_preview(path: &Path, max_side: u32) -> Option<(Vec<u32>, u32, u32, u32, u32)> {
    // SAFETY: STA COM thread; WIC factory and decoder scoped to this call.
    unsafe {
        let f: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let dec = f
            .CreateDecoderFromFilename(
                &HSTRING::from(path.as_os_str()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;
        let frame = dec.GetFrame(0).ok()?;
        let (mut sw, mut sh) = (0u32, 0u32);
        frame.GetSize(&mut sw, &mut sh).ok()?;
        if sw == 0 || sh == 0 || sw > 32_000 || sh > 32_000 {
            return None;
        }
        let scale = (max_side as f64 / sw.max(sh) as f64).min(1.0);
        let tw = ((sw as f64 * scale).round() as u32).max(1);
        let th = ((sh as f64 * scale).round() as u32).max(1);
        let src: IWICBitmapSource = if tw != sw || th != sh {
            let sc = f.CreateBitmapScaler().ok()?;
            sc.Initialize(&frame, tw, th, WICBitmapInterpolationModeFant).ok()?;
            sc.cast().ok()?
        } else {
            frame.cast().ok()?
        };
        let cv = f.CreateFormatConverter().ok()?;
        cv.Initialize(
            &src,
            &GUID_WICPixelFormat32bppBGRA,
            WICBitmapDitherTypeNone,
            None::<&IWICPalette>,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .ok()?;
        let mut raw = vec![0u8; (tw as usize) * (th as usize) * 4];
        cv.CopyPixels(std::ptr::null(), tw * 4, &mut raw).ok()?;
        let px: Vec<u32> = raw
            .chunks_exact(4)
            .map(|c| {
                let a = c[3] as u32;
                if a == 255 {
                    u32::from_le_bytes([c[0], c[1], c[2], 255])
                } else {
                    let b = (c[0] as u32 * a + 127) / 255;
                    let g = (c[1] as u32 * a + 127) / 255;
                    let r = (c[2] as u32 * a + 127) / 255;
                    (a << 24) | (r << 16) | (g << 8) | b
                }
            })
            .collect();
        Some((px, tw, th, sw, sh))
    }
}

fn decode_shell_thumbnail(path: &Path, target: i32) -> Option<(Vec<u32>, u32, u32)> {
    let sz = SIZE { cx: target, cy: target };
    let hpath = HSTRING::from(path.as_os_str());
    // SAFETY: STA COM thread; HBITMAP and DC cleaned up before returning.
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&hpath, None).ok()?;
        let hbmp: HBITMAP = factory
            .GetImage(sz, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK)
            .or_else(|_| factory.GetImage(sz, SIIGBF_RESIZETOFIT | SIIGBF_BIGGERSIZEOK))
            .ok()?;
        let mut bm = BITMAP::default();
        if GetObjectW(
            hbmp.into(),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut _ as *mut _),
        ) == 0
        {
            let _ = DeleteObject(hbmp.into());
            return None;
        }
        let w = bm.bmWidth.max(0) as u32;
        let h = bm.bmHeight.unsigned_abs();
        if w < 16 || h < 16 || w > 2048 || h > 2048 {
            let _ = DeleteObject(hbmp.into());
            return None;
        }
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut raw = vec![0u8; (w as usize) * (h as usize) * 4];
        let hdc = CreateCompatibleDC(None);
        let lines = if !hdc.is_invalid() {
            let l = GetDIBits(hdc, hbmp, 0, h, Some(raw.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
            let _ = DeleteDC(hdc);
            l
        } else {
            0
        };
        let _ = DeleteObject(hbmp.into());
        if lines == 0 {
            return None;
        }
        let any_alpha = raw.chunks_exact(4).any(|p| p[3] != 0);
        let px: Vec<u32> = raw
            .chunks_exact(4)
            .map(|c| {
                let a = if any_alpha { c[3] as u32 } else { 255 };
                if a == 255 {
                    u32::from_le_bytes([c[0], c[1], c[2], 255])
                } else {
                    let b = (c[0] as u32 * a + 127) / 255;
                    let g = (c[1] as u32 * a + 127) / 255;
                    let r = (c[2] as u32 * a + 127) / 255;
                    (a << 24) | (r << 16) | (g << 8) | b
                }
            })
            .collect();
        Some((px, w, h))
    }
}

fn read_text_lines(path: &Path) -> Option<Vec<String>> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = vec![0u8; 64 * 1024];
    let n = f.read(&mut buf).ok()?;
    buf.truncate(n);
    if buf.contains(&0) {
        return None;
    }
    let lines: Vec<String> = String::from_utf8_lossy(&buf)
        .lines()
        .take(400)
        .map(|l| l.replace('\t', "    "))
        .collect();
    (!lines.is_empty()).then_some(lines)
}

fn load_preview(path: &Path) -> (String, String, QlContent) {
    let title = path.file_name().and_then(|n| n.to_str()).unwrap_or("Quick Look").to_string();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if path.is_dir() {
        let mut dirs = 0usize;
        let mut files = 0usize;
        let mut total_bytes = 0u64;
        let mut lines = Vec::new();
        if let Ok(rd) = std::fs::read_dir(path) {
            let mut entries: Vec<(bool, String, u64)> = Vec::new();
            for e in rd.flatten().take(400) {
                let is_d = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                let sz = if is_d { 0 } else { e.metadata().map(|m| m.len()).unwrap_or(0) };
                if is_d {
                    dirs += 1;
                } else {
                    files += 1;
                    total_bytes = total_bytes.saturating_add(sz);
                }
                entries.push((is_d, e.file_name().to_string_lossy().into_owned(), sz));
            }
            entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_ascii_lowercase().cmp(&b.1.to_ascii_lowercase())));
            for (is_d, name, sz) in entries.into_iter().take(250) {
                if is_d {
                    lines.push(format!("[DIR]  {name}"));
                } else {
                    lines.push(format!("       {name}  ({})", fmt_size(sz)));
                }
            }
        }
        let meta = format!("Folder  ·  {dirs} folders, {files} files ({})  ·  ←/→ Navigate  ·  Enter Open", fmt_size(total_bytes));
        let content = if lines.is_empty() {
            QlContent::Info { msg: "This folder is empty.".into() }
        } else {
            QlContent::Lines { lines, numbered: false, header: "Folder contents".into() }
        };
        return (title, meta, content);
    }

    let file_sz = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let ext_up = if ext.is_empty() { "FILE".to_string() } else { ext.to_ascii_uppercase() };

    // 1. Direct Image preview via WIC
    if is_image_ext(&ext) {
        if let Some((px, w, h, sw, sh)) = decode_wic_preview(path, 1280) {
            let meta = format!(
                "{ext_up}  ·  {sw} × {sh} px  ·  {}  ·  ←/→ Navigate  ·  Enter Open",
                fmt_size(file_sz)
            );
            return (title, meta, QlContent::Image { px, w, h, sub_note: String::new() });
        }
    }

    // 2. ZIP Archive content inspector
    if ext == "zip" {
        if let Ok(entries) = aether_zip::list_entries(path) {
            let total_raw: u64 = entries.iter().map(|e| e.size).fold(0, u64::saturating_add);
            let total_cmp: u64 = entries.iter().map(|e| e.compressed).fold(0, u64::saturating_add);
            let ratio = if total_raw > 0 {
                (100.0 - (total_cmp as f64 / total_raw as f64) * 100.0).clamp(0.0, 99.0)
            } else {
                0.0
            };
            let mut lines = Vec::with_capacity(entries.len().min(300));
            for e in entries.iter().take(300) {
                let lock = if e.encrypted { " [Encrypted]" } else { "" };
                if e.dir {
                    lines.push(format!("[DIR]  {}{lock}", e.name));
                } else {
                    lines.push(format!("       {}  ({}){lock}", e.name, fmt_size(e.size)));
                }
            }
            if entries.len() > 300 {
                lines.push(format!("… and {} more items", entries.len() - 300));
            }
            let meta = format!(
                "ZIP  ·  {} items  ·  {} → {} ({ratio:.0}% saved)  ·  ←/→ Navigate",
                entries.len(),
                fmt_size(total_raw),
                fmt_size(file_sz),
            );
            let header = format!("Archive contents ({} entries)", entries.len());
            return (title, meta, QlContent::Lines { lines, numbered: false, header });
        }
    }

    // 3. Scrollable text / code / Markdown preview
    if is_text_ext(&ext) {
        if let Some(lines) = read_text_lines(path) {
            let meta = format!(
                "{ext_up}  ·  {}  ·  {} lines shown  ·  Wheel/↑↓ Scroll  ·  ←/→ Next",
                fmt_size(file_sz),
                lines.len()
            );
            return (title, meta, QlContent::Lines { lines, numbered: true, header: String::new() });
        }
    }

    // 4. Rich Shell Thumbnail preview (PDF, Video frame, Audio cover art, Office, PSD, RAW)
    if is_thumb_rich_ext(&ext) {
        if let Some((px, w, h)) = decode_shell_thumbnail(path, 768) {
            let (kind_name, hint) = classify_format(path);
            let meta = format!("{ext_up}  ·  {}  ·  ←/→ Navigate  ·  Enter Open", fmt_size(file_sz));
            return (
                title,
                meta,
                QlContent::Image {
                    px,
                    w,
                    h,
                    sub_note: format!("{kind_name}  ·  {hint}"),
                },
            );
        }
    }

    // 5. Fallback Smart Format Classifier
    let (kind_name, hint) = classify_format(path);
    let meta = format!("{ext_up}  ·  {}  ·  ←/→ Navigate  ·  Enter Open", fmt_size(file_sz));
    let msg = format!(
        "Format: {kind_name}\n{hint}\n\nPath: {}\n\nPress Enter to open with default app, ←/→ for adjacent files, or Space/Esc to close.",
        path.display()
    );
    (title, meta, QlContent::Info { msg })
}

fn collect_siblings(path: &Path) -> (Vec<PathBuf>, usize) {
    let Some(parent) = path.parent() else {
        return (vec![path.to_path_buf()], 0);
    };
    let Ok(rd) = std::fs::read_dir(parent) else {
        return (vec![path.to_path_buf()], 0);
    };
    let mut list: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    list.sort_by(|a, b| {
        let ad = a.is_dir();
        let bd = b.is_dir();
        bd.cmp(&ad).then_with(|| {
            a.file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .cmp(&b.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()))
        })
    });
    let idx = list.iter().position(|p| p == path).unwrap_or(0);
    if list.is_empty() {
        (vec![path.to_path_buf()], 0)
    } else {
        (list, idx)
    }
}

pub(crate) fn fmt_size(b: u64) -> String {
    if b >= 1_073_741_824 {
        format!("{:.2} GB", b as f64 / 1_073_741_824.0)
    } else if b >= 1_048_576 {
        format!("{:.1} MB", b as f64 / 1_048_576.0)
    } else if b >= 1024 {
        format!("{:.1} KB", b as f64 / 1024.0)
    } else {
        format!("{b} B")
    }
}

pub fn quick_look_close() {
    let hwnd = QL.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map(|s| s.hwnd));
    if let Some(h) = hwnd {
        // SAFETY: window handle created by quick_look_toggle on this UI thread.
        if !h.0.is_null() && unsafe { IsWindow(Some(h)) }.as_bool() {
            let _ = unsafe { DestroyWindow(h) };
        }
    }
    QL.with(|c| *c.borrow_mut() = None);
}

pub fn quick_look_toggle(owner: HWND, path: &Path) {
    let already_same = QL.with(|c| {
        // SAFETY: read-only window validity check on the UI thread.
        c.borrow().as_ref().is_some_and(|s| s.path == path && unsafe { IsWindow(Some(s.hwnd)) }.as_bool())
    });
    if already_same {
        quick_look_close();
        return;
    }
    quick_look_close();

    // SAFETY: standard Win32 window registration & creation on the UI thread.
    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls = to_wide_z(QL_CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(ql_proc),
        hInstance: inst.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls),
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };

    let dpi = unsafe {
        if !owner.0.is_null() { GetDpiForWindow(owner) } else { 96 }
    }
    .max(96);
    let scale = dpi as f32 / 96.0;
    let w_dip = 680.0f32;
    let h_dip = 500.0f32;
    let pw = (w_dip * scale).round() as i32;
    let ph = (h_dip * scale).round() as i32;
    let mut orc = RECT::default();
    let (x, y) = if !owner.0.is_null() && unsafe { GetWindowRect(owner, &mut orc) }.is_ok() {
        (orc.left + ((orc.right - orc.left) - pw) / 2, orc.top + ((orc.bottom - orc.top) - ph) / 2)
    } else {
        ((unsafe { GetSystemMetrics(SM_CXSCREEN) } - pw) / 2, (unsafe { GetSystemMetrics(SM_CYSCREEN) } - ph) / 2)
    };

    let (siblings, sib_idx) = collect_siblings(path);
    let (title, meta, content) = load_preview(path);
    let title_w = to_wide_z(&format!("{title} — Quick Look"));
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            pcw(&cls),
            pcw(&title_w),
            WS_POPUP | WS_THICKFRAME | WS_CAPTION | WS_SYSMENU,
            x,
            y,
            pw,
            ph,
            Some(owner),
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        return;
    };

    let dark = want_dark();
    apply_frame(hwnd, dark, true);
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe { let _ = DwmExtendFrameIntoClientArea(hwnd, &margins); }

    let mut cr = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut cr); }
    QL.with(|c| {
        *c.borrow_mut() = Some(QlState {
            hwnd,
            owner,
            path: path.to_path_buf(),
            siblings,
            sib_idx,
            title,
            meta,
            content,
            scroll: 0.0,
            scroll_max: 0.0,
            dark,
            scale,
            w: (cr.right as f32 / scale).max(1.0),
            h: (cr.bottom as f32 / scale).max(1.0),
        });
    });

    unsafe {
        crate::app_frame::show_first(hwnd);
        let _ = SetForegroundWindow(hwnd);
    }
}

fn step_sibling(h: HWND, delta: isize) {
    QL.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return };
        let Some(st) = g.as_mut() else { return };
        if st.siblings.len() <= 1 {
            return;
        }
        let n = st.siblings.len() as isize;
        let next = (st.sib_idx as isize + delta).rem_euclid(n) as usize;
        st.sib_idx = next;
        let target = st.siblings[next].clone();
        let (title, meta, content) = load_preview(&target);
        st.path = target;
        st.title = title;
        st.meta = meta;
        st.content = content;
        st.scroll = 0.0;
        let tw = to_wide_z(&format!("{} — Quick Look", st.title));
        // SAFETY: updates the title of our own Quick Look window.
        unsafe { let _ = SetWindowTextW(h, pcw(&tw)); }
    });
    // SAFETY: schedules repaint on our Quick Look window.
    unsafe { let _ = InvalidateRect(Some(h), None, false); }
}

unsafe extern "system" fn ql_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    crate::files::win::guard_wndproc(
        "quick_look::ql_proc",
        || unsafe { ql_proc_inner(h, msg, wp, lp) },
        || unsafe { DefWindowProcW(h, msg, wp, lp) },
    )
}

unsafe fn ql_proc_inner(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => {
            let pw = (lp.0 & 0xFFFF) as u16 as f32;
            let ph = ((lp.0 >> 16) & 0xFFFF) as u16 as f32;
            QL.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.w = (pw / st.scale).max(1.0);
                    st.h = (ph / st.scale).max(1.0);
                }
            });
            // SAFETY: repaint resized Quick Look window.
            unsafe { let _ = InvalidateRect(Some(h), None, false); }
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = f32::from((wp.0 >> 16) as u16 as i16) / 120.0;
            QL.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.scroll = (st.scroll - delta * 64.0).clamp(0.0, st.scroll_max);
                }
            });
            // SAFETY: repaint scrolled Quick Look window.
            unsafe { let _ = InvalidateRect(Some(h), None, false); }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            if vk == VK_SPACE.0 || vk == VK_ESCAPE.0 {
                quick_look_close();
                return LRESULT(0);
            }
            if vk == VK_LEFT.0 {
                step_sibling(h, -1);
                return LRESULT(0);
            }
            if vk == VK_RIGHT.0 {
                step_sibling(h, 1);
                return LRESULT(0);
            }
            if vk == VK_UP.0 || vk == VK_DOWN.0 || vk == VK_PRIOR.0 || vk == VK_NEXT.0 {
                let step = match vk {
                    x if x == VK_UP.0 => -48.0,
                    x if x == VK_DOWN.0 => 48.0,
                    x if x == VK_PRIOR.0 => -260.0,
                    _ => 260.0,
                };
                let mut can_scroll = false;
                QL.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        if st.scroll_max > 1.0 {
                            st.scroll = (st.scroll + step).clamp(0.0, st.scroll_max);
                            can_scroll = true;
                        }
                    }
                });
                if can_scroll {
                    // SAFETY: repaint scrolled content.
                    unsafe { let _ = InvalidateRect(Some(h), None, false); }
                } else if vk == VK_UP.0 {
                    step_sibling(h, -1);
                } else if vk == VK_DOWN.0 {
                    step_sibling(h, 1);
                }
                return LRESULT(0);
            }
            if vk == VK_RETURN.0 {
                let target = QL.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map(|s| (s.owner, s.path.clone())));
                quick_look_close();
                if let Some((owner, p)) = target {
                    let _ = crate::files::openwith::activate_file(owner, &p);
                }
                return LRESULT(0);
            }
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            // SAFETY: standard BeginPaint / EndPaint cycle.
            let hdc = unsafe { BeginPaint(h, &mut ps) };
            QL.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    if let Some(st) = g.as_mut() {
                        let pw = (st.w * st.scale).round().max(1.0) as i32;
                        let ph = (st.h * st.scale).round().max(1.0) as i32;
                        if let Some(cv) = Canvas::new(pw, ph, st.scale) {
                            cv.set_mica(true);
                            cv.clear_transparent();
                            let text = if st.dark { rgba(245, 245, 248, 1.0) } else { rgba(24, 24, 28, 1.0) };
                            let sub = if st.dark { rgba(170, 174, 184, 1.0) } else { rgba(96, 100, 110, 1.0) };
                            let muted = if st.dark { rgba(120, 124, 138, 1.0) } else { rgba(130, 134, 146, 1.0) };
                            let card = Color { a: 0.90, ..crate::files::chrome::surface(st.dark, 0.09) };
                            let border = if st.dark { rgba(255, 255, 255, 0.10) } else { rgba(0, 0, 0, 0.10) };
                            let f_h1 = Font::new("Segoe UI Variable Display", 16.5, 600, false, st.scale);
                            let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, st.scale);
                            let f_mono = Font::new("Consolas", 11.0, 400, false, st.scale);

                            let idx_tag = if st.siblings.len() > 1 {
                                format!("{} / {}", st.sib_idx + 1, st.siblings.len())
                            } else {
                                String::new()
                            };
                            cv.text(crate::lang::keep(&st.title), &f_h1, Rect { left: 18.0, top: 10.0, right: st.w - 86.0, bottom: 36.0 }, text);
                            if !idx_tag.is_empty() {
                                cv.text(&idx_tag, &f_sub, Rect { left: st.w - 82.0, top: 14.0, right: st.w - 18.0, bottom: 34.0 }, sub);
                            }
                            cv.text(crate::lang::keep(&st.meta), &f_sub, Rect { left: 18.0, top: 36.0, right: st.w - 18.0, bottom: 54.0 }, sub);

                            let box_r = Rect { left: 16.0, top: 62.0, right: st.w - 16.0, bottom: st.h - 16.0 };
                            cv.fill(box_r, 8.0, card);
                            cv.stroke(box_r, 8.0, border, 1.0);

                            match &st.content {
                                QlContent::Image { px, w, h: ih, sub_note } => {
                                    st.scroll_max = 0.0;
                                    let note_h = if sub_note.is_empty() { 0.0 } else { 24.0 };
                                    let pad = 12.0;
                                    let avail_w = (box_r.right - box_r.left - pad * 2.0).max(32.0);
                                    let avail_h = (box_r.bottom - box_r.top - pad * 2.0 - note_h).max(32.0);
                                    let k = (avail_w / (*w).max(1) as f32).min(avail_h / (*ih).max(1) as f32).min(1.0);
                                    let dw = (*w as f32 * k).max(16.0);
                                    let dh = (*ih as f32 * k).max(16.0);
                                    let ix = box_r.left + pad + (avail_w - dw) * 0.5;
                                    let iy = box_r.top + pad + (avail_h - dh) * 0.5;
                                    cv.image(px, *w as i32, *ih as i32, Rect { left: ix, top: iy, right: ix + dw, bottom: iy + dh }, false, true);
                                    if !sub_note.is_empty() {
                                        cv.text(crate::lang::keep(sub_note), &f_sub, Rect { left: box_r.left + 12.0, top: box_r.bottom - 24.0, right: box_r.right - 12.0, bottom: box_r.bottom - 4.0 }, sub);
                                    }
                                }
                                QlContent::Lines { lines, numbered, header } => {
                                    let hdr_h = if header.is_empty() { 0.0 } else { 24.0 };
                                    if !header.is_empty() {
                                        cv.text(crate::lang::keep(header), &f_sub, Rect { left: box_r.left + 12.0, top: box_r.top + 6.0, right: box_r.right - 12.0, bottom: box_r.top + 24.0 }, sub);
                                        cv.line(box_r.left + 10.0, box_r.top + 26.0, box_r.right - 10.0, box_r.top + 26.0, border, 1.0);
                                    }
                                    let vp = Rect { left: box_r.left + 4.0, top: box_r.top + 8.0 + hdr_h, right: box_r.right - 10.0, bottom: box_r.bottom - 8.0 };
                                    let line_h = 17.0;
                                    let total_h = lines.len() as f32 * line_h + 8.0;
                                    let vp_h = (vp.bottom - vp.top).max(1.0);
                                    st.scroll_max = (total_h - vp_h).max(0.0);
                                    st.scroll = st.scroll.clamp(0.0, st.scroll_max);
                                    cv.set_clip(Some(vp));
                                    let mut y = vp.top - st.scroll;
                                    let num_w = if *numbered { 38.0 } else { 0.0 };
                                    for (li, line) in lines.iter().enumerate() {
                                        if y + line_h >= vp.top && y <= vp.bottom {
                                            if *numbered {
                                                let n_str = format!("{:>3}", li + 1);
                                                cv.text(&n_str, &f_mono, Rect { left: vp.left + 6.0, top: y, right: vp.left + num_w, bottom: y + line_h }, muted);
                                            }
                                            cv.text(crate::lang::keep(line), &f_mono, Rect { left: vp.left + 8.0 + num_w, top: y, right: vp.right - 6.0, bottom: y + line_h }, text);
                                        }
                                        y += line_h;
                                    }
                                    cv.set_clip(None);
                                    if st.scroll_max > 1.0 {
                                        let th = ((vp_h / total_h) * vp_h).clamp(24.0, vp_h);
                                        let ty = vp.top + (vp_h - th) * (st.scroll / st.scroll_max);
                                        cv.fill(Rect { left: box_r.right - 7.0, top: ty, right: box_r.right - 2.5, bottom: ty + th }, 2.25, muted);
                                    }
                                }
                                QlContent::Info { msg } => {
                                    st.scroll_max = 0.0;
                                    cv.text(crate::lang::keep(msg), &f_sub, Rect { left: box_r.left + 14.0, top: box_r.top + 18.0, right: box_r.right - 14.0, bottom: box_r.bottom - 14.0 }, sub);
                                }
                            }
                            cv.blit_with::<u8>(hdc, &[]);
                        }
                    }
                }
            });
            // SAFETY: pairs with BeginPaint above.
            unsafe { let _ = EndPaint(h, &ps); }
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            QL.with(|c| *c.borrow_mut() = None);
        }
        _ => {}
    }
    // SAFETY: default Win32 window proc forwarding.
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

/// Honest Smart Format Classifier for Quick Look & specialized file types (`71-21` / `Desktop.md §6`).
pub fn classify_format(path: &Path) -> (&'static str, &'static str) {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "blend" => ("Blender 3D Project (.blend)", "Specialized 3D scene format — recommended app: Blender"),
        "psd" | "psb" => ("Photoshop Document (.psd)", "Layered raster project — opens in Aether Photos"),
        "ai" => ("Vector Illustration (.ai)", "Vector artwork — recommended: Adobe Illustrator or Inkscape"),
        "fig" | "sketch" => ("UI Design File", "Interface design package — recommended: Figma or compatible viewer"),
        "dwg" | "dxf" => ("CAD Drawing", "2D/3D engineering drawing — recommended: AutoCAD, LibreCAD, or FreeCAD"),
        "pdf" => ("PDF Document (.pdf)", "Open with Aether Daily Tools (PDF reader & editor)"),
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "zst" => ("Archive Package", "Inspect contents or right-click -> Extract here"),
        "exe" | "msi" | "msix" => ("Windows Application / Installer", "Executable package — inspect publisher before running"),
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" | "ico" | "avif" => ("Image File", "Open with Aether Photos for full zoom & editing"),
        "mp4" | "mkv" | "mov" | "avi" | "webm" => ("Video File", "Open with Aether Media Player"),
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => ("Audio File", "Open with Aether Media Player"),
        "docx" | "xlsx" | "pptx" | "odt" | "ods" => ("Office Document", "Open with LibreOffice or Microsoft Office"),
        _ => ("Binary / Specialized File", "No inline text preview available for this format"),
    }
}

#[cfg(test)]
mod tests {
    use super::fmt_size;

    #[test]
    fn sizes_are_short() {
        assert_eq!(fmt_size(512), "512 B");
        assert_eq!(fmt_size(2048), "2.0 KB");
    }
}
