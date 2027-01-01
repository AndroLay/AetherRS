//! Space: a quick look at the selected file.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN, VK_SPACE};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

use crate::app_frame::{apply_frame, want_dark};
use crate::canvas::{Canvas, Color, Font, Rect};
use crate::files::tags::rgba;
use crate::wide::{pcw, to_wide_z};

const QL_CLASS: &str = "AetherRSQuickLook";

struct QlState {
    hwnd: HWND,
    owner: HWND,
    path: PathBuf,
    title: String,
    meta: String,
    text_preview: String,
    dark: bool,
    scale: f32,
    w: f32,
    h: f32,
}

thread_local! {
    static QL: RefCell<Option<QlState>> = const { RefCell::new(None) };
}

fn read_text_snippet(path: &Path) -> String {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let is_text = matches!(
        ext.as_str(),
        "txt" | "md" | "rs" | "toml" | "json" | "yaml" | "yml" | "ini" | "cfg" | "log" | "xml"
            | "html" | "css" | "js" | "ts" | "py" | "c" | "cpp" | "h" | "hpp" | "ps1" | "bat"
            | "cmd" | "sh" | "csv" | "sql" | "java" | "cs" | "go"
    );
    if !is_text {
        return String::new();
    }
    let Ok(mut f) = std::fs::File::open(path) else {
        return String::new();
    };
    use std::io::Read;
    let mut buf = vec![0u8; 4096];
    let n = f.read(&mut buf).unwrap_or(0);
    buf.truncate(n);
    if buf.contains(&0) {
        return String::new();
    }
    String::from_utf8_lossy(&buf)
        .lines()
        .take(18)
        .collect::<Vec<_>>()
        .join("\n")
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
        if !h.0.is_null() && unsafe { IsWindow(Some(h)) }.as_bool() {
            let _ = unsafe { DestroyWindow(h) };
        }
    }
    QL.with(|c| *c.borrow_mut() = None);
}

pub fn quick_look_toggle(owner: HWND, path: &Path) {
    let already_same = QL.with(|c| {
        c.borrow().as_ref().is_some_and(|s| s.path == path && unsafe { IsWindow(Some(s.hwnd)) }.as_bool())
    });
    if already_same {
        quick_look_close();
        return;
    }
    quick_look_close();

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
    let w_dip = 540.0f32;
    let h_dip = 400.0f32;
    let pw = (w_dip * scale).round() as i32;
    let ph = (h_dip * scale).round() as i32;
    let mut orc = RECT::default();
    let (x, y) = if !owner.0.is_null() && unsafe { GetWindowRect(owner, &mut orc) }.is_ok() {
        (orc.left + ((orc.right - orc.left) - pw) / 2, orc.top + ((orc.bottom - orc.top) - ph) / 2)
    } else {
        ((unsafe { GetSystemMetrics(SM_CXSCREEN) } - pw) / 2, (unsafe { GetSystemMetrics(SM_CYSCREEN) } - ph) / 2)
    };

    let title = path.file_name().and_then(|n| n.to_str()).unwrap_or("Quick Look").to_string();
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

    let sz = std::fs::metadata(path).map(|m| fmt_size(m.len())).unwrap_or_else(|_| "Folder".into());
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("File").to_ascii_uppercase();
    let meta = format!("{ext}  ·  {sz}  ·  Press Enter to open, Space or Esc to close");
    let text_preview = read_text_snippet(path);

    let mut cr = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut cr); }
    QL.with(|c| {
        *c.borrow_mut() = Some(QlState {
            hwnd,
            owner,
            path: path.to_path_buf(),
            title,
            meta,
            text_preview,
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

unsafe extern "system" fn ql_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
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
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            if vk == VK_SPACE.0 || vk == VK_ESCAPE.0 {
                quick_look_close();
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
            let hdc = BeginPaint(h, &mut ps);
            QL.with(|c| {
                if let Some(st) = c.borrow().as_ref() {
                    let pw = (st.w * st.scale).round().max(1.0) as i32;
                    let ph = (st.h * st.scale).round().max(1.0) as i32;
                    if let Some(cv) = Canvas::new(pw, ph, st.scale) {
                        cv.set_mica(true);
                        cv.clear_transparent();
                        let text = if st.dark { rgba(245, 245, 248, 1.0) } else { rgba(24, 24, 28, 1.0) };
                        let sub = if st.dark { rgba(170, 174, 184, 1.0) } else { rgba(96, 100, 110, 1.0) };
                        let card = Color { a: 0.86, ..crate::files::chrome::surface(st.dark, 0.09) };
                        let border = if st.dark { rgba(255, 255, 255, 0.10) } else { rgba(0, 0, 0, 0.10) };
                        let f_h1 = Font::new("Segoe UI Variable Display", 17.0, 600, false, st.scale);
                        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, st.scale);
                        let f_mono = Font::new("Consolas", 11.5, 400, false, st.scale);
                        cv.text(crate::lang::keep(&st.title), &f_h1, Rect { left: 18.0, top: 12.0, right: st.w - 18.0, bottom: 38.0 }, text);
                        cv.text(&st.meta, &f_sub, Rect { left: 18.0, top: 38.0, right: st.w - 18.0, bottom: 56.0 }, sub);
                        let box_r = Rect { left: 16.0, top: 64.0, right: st.w - 16.0, bottom: st.h - 16.0 };
                        cv.fill(box_r, 8.0, card);
                        cv.stroke(box_r, 8.0, border, 1.0);
                        if !st.text_preview.is_empty() {
                            let mut y = box_r.top + 10.0;
                            for line in st.text_preview.lines() {
                                if y + 16.0 > box_r.bottom - 8.0 {
                                    break;
                                }
                                cv.text(crate::lang::keep(line), &f_mono, Rect { left: box_r.left + 12.0, top: y, right: box_r.right - 12.0, bottom: y + 16.0 }, text);
                                y += 16.5;
                            }
                        } else {
                            let (kind_name, hint) = classify_format(&st.path);
                            let mut msg = format!(
                                "Format: {kind_name}\n{hint}\n\nPath: {}\n\nPress Enter to open with default app.",
                                st.path.display()
                            );
                            if st.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
                                let root_info = match aether_zip::single_root_dir(&st.path) {
                                    Ok(Some(r)) => format!("Single root folder: {r}"),
                                    Ok(None) => "Multiple root items (extracts into a new folder)".to_string(),
                                    Err(_) => "Encrypted or multi-part archive".to_string(),
                                };
                                msg = format!(
                                    "Format: {kind_name}\n{root_info}\n\nPath: {}\n\nPress Enter to open or right-click -> Extract here.",
                                    st.path.display()
                                );
                            }
                            cv.text(&msg, &f_sub, Rect { left: box_r.left + 14.0, top: box_r.top + 18.0, right: box_r.right - 14.0, bottom: box_r.bottom - 14.0 }, sub);
                        }
                        cv.blit_with::<u8>(hdc, &[]);
                    }
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            QL.with(|c| *c.borrow_mut() = None);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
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
        "psd" | "psb" => ("Photoshop Document (.psd)", "Layered raster project — recommended: Adobe Photoshop, GIMP, or Krita"),
        "ai" => ("Vector Illustration (.ai)", "Vector artwork — recommended: Adobe Illustrator or Inkscape"),
        "fig" | "sketch" => ("UI Design File", "Interface design package — recommended: Figma or compatible viewer"),
        "dwg" | "dxf" => ("CAD Drawing", "2D/3D engineering drawing — recommended: AutoCAD, LibreCAD, or FreeCAD"),
        "pdf" => ("PDF Document (.pdf)", "Open with Aether Daily Tools (PDF reader), browser, or installed PDF app"),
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
