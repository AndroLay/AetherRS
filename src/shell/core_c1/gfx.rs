// ---------------------------------------------------------------- DIB cadangan, primitif gambar, ikon (C++ 400-599)

/// `g_membmp` (sekitar :400): DIB cadangan untuk `MEMDC`. Dikosongkan oleh `release_mem`.
pub static MEMBMP: SyncCell<Cell<HBITMAP>> = SyncCell::new(Cell::new(HBITMAP(std::ptr::null_mut())));
/// `g_memold`: objek GDI asli yang dipilih ke `MEMDC` sebelum DIB dipasang.
pub static MEMOLD: SyncCell<Cell<HGDIOBJ>> = SyncCell::new(Cell::new(HGDIOBJ(std::ptr::null_mut())));
/// `g_memw` / `g_memh`: ukuran DIB cadangan.
pub static MEMW: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static MEMH: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

/// `ReleaseMem` (:403-410). Lepas DIB bersama; `EnsureMem` membuatnya lagi saat dibutuhkan.
pub fn release_mem() {
    let memdc = MEMDC.get();
    let membmp = MEMBMP.get();
    if memdc.0.is_null() || membmp.0.is_null() {
        return;
    }
    unsafe {
        SelectObject(memdc, MEMOLD.get());
        let _ = DeleteObject(HGDIOBJ(membmp.0));
    }
    MEMBMP.set(HBITMAP(std::ptr::null_mut()));
    MEMW.set(0);
    MEMH.set(0);
}

// ---- Ditambah integrator (Tahap B): MakeFormat, CreateFormats, CreateTarget, EnsureMem (C++ 313-400) ----

/// `MakeFormat` (:313-328): format teks satu baris, rata tengah vertikal, terpotong dengan elipsis.
pub fn make_format(family: &str, size: f32, weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT, center: bool) -> Option<IDWriteTextFormat> {
    use windows::Win32::Graphics::DirectWrite::*;
    let dw = DW.borrow().as_ref().cloned()?;
    let fam = to_wide_z(family);
    let loc = to_wide_z("en-us");
    let f = unsafe {
        dw.CreateTextFormat(pcw(&fam), None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, pcw(&loc))
    }
    .ok()?;
    unsafe {
        let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        let _ = f.SetTextAlignment(if center { DWRITE_TEXT_ALIGNMENT_CENTER } else { DWRITE_TEXT_ALIGNMENT_LEADING });
        let tr = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
        let ell = dw.CreateEllipsisTrimmingSign(&f).ok();
        let _ = f.SetTrimming(&tr, ell.as_ref());
    }
    Some(f)
}

/// `CreateFormats` (:330-365): buat ulang semua format teks sesuai DPI saat ini.
pub fn create_formats() {
    use windows::Win32::Graphics::DirectWrite::{DWRITE_FONT_WEIGHT_NORMAL as N, DWRITE_FONT_WEIGHT_SEMI_BOLD as SB};
    use super::state::{
        TF_B, TF_BIG, TF_BS, TF_CLOCK, TF_DATE, TF_GLYPH, TF_GLYPH_LG, TF_GLYPH_MD, TF_GLYPH_SM, TF_H, TF_HUGE,
        TF_MED, TF_MEDC, TF_PCT, TF_S, TF_SC, TF_SS, TF_SSC, TF_SUB, TF_T2, TF_TITLE, TF_TRAY, TF_TZ, TF_XS,
        TF_XSC,
    };
    const T: &str = "Segoe UI Variable Text";
    const D: &str = "Segoe UI Variable Display";
    const SM: &str = "Segoe UI Variable Small";
    const FI: &str = "Segoe Fluent Icons";
    TF_TITLE.replace(make_format(T, sf(12.5), SB, false));
    TF_SUB.replace(make_format(SM, sf(11.0), N, false));
    TF_CLOCK.replace(make_format(T, sf(13.0), SB, false));
    TF_BIG.replace(make_format(D, sf(19.0), SB, false));
    TF_DATE.replace(make_format(T, sf(12.5), N, false));
    TF_GLYPH_LG.replace(make_format(FI, sf(20.0), N, true));
    TF_TRAY.replace(make_format(T, sf(12.0), N, true));
    TF_GLYPH.replace(make_format(FI, sf(16.0), N, true));
    TF_GLYPH_MD.replace(make_format(FI, sf(14.0), N, true));
    TF_GLYPH_SM.replace(make_format(FI, sf(11.0), N, true));
    TF_HUGE.replace(make_format(D, sf(36.0), SB, false));
    TF_TZ.replace(make_format(T, sf(14.0), SB, false));
    TF_H.replace(make_format(T, sf(14.0), SB, false));
    TF_T2.replace(make_format(T, sf(14.5), SB, false));
    TF_B.replace(make_format(T, sf(13.0), N, false));
    TF_BS.replace(make_format(T, sf(13.0), SB, false));
    TF_S.replace(make_format(T, sf(12.0), N, false));
    TF_SS.replace(make_format(T, sf(12.0), SB, false));
    TF_XS.replace(make_format(T, sf(11.5), N, false));
    TF_PCT.replace(make_format(D, sf(30.0), SB, false));
    TF_MED.replace(make_format(T, sf(15.0), SB, false));
    TF_SSC.replace(make_format(T, sf(12.0), SB, true));
    TF_SC.replace(make_format(T, sf(12.0), N, true));
    TF_XSC.replace(make_format(T, sf(11.0), N, true));
    TF_MEDC.replace(make_format(T, sf(15.0), SB, true));
}

/// The logo of the Start button as Direct2D shapes, each with its own gradient. Empty when Direct2D refuses one of them.
fn start_mark(
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1Factory,
    rt: &windows::Win32::Graphics::Direct2D::ID2D1DCRenderTarget,
) -> Vec<(windows::Win32::Graphics::Direct2D::ID2D1PathGeometry, windows::Win32::Graphics::Direct2D::ID2D1LinearGradientBrush)> {
    use windows::Win32::Graphics::Direct2D::Common::*;
    use windows::Win32::Graphics::Direct2D::*;
    let at = |p: (f32, f32)| windows_numerics::Vector2 { X: p.0, Y: p.1 };
    let color = |c: u32| rgba((c >> 16 & 255) as _, (c >> 8 & 255) as _, (c & 255) as _, 1.0);
    let pane = |p: &super::start_mark::Pane| -> windows::core::Result<_> {
        unsafe {
            let shape = d2d.CreatePathGeometry()?;
            let sink = shape.Open()?;
            sink.BeginFigure(at(p.outline[0]), D2D1_FIGURE_BEGIN_FILLED);
            for &q in &p.outline[1..] {
                sink.AddLine(at(q));
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: color(p.colors.0) },
                D2D1_GRADIENT_STOP { position: 1.0, color: color(p.colors.1) },
            ];
            let stops = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            let ends = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: at(p.from), endPoint: at(p.to) };
            Ok((shape, rt.CreateLinearGradientBrush(&ends, None, &stops)?))
        }
    };
    super::start_mark::PANES.iter().map(pane).collect::<windows::core::Result<Vec<_>>>().unwrap_or_default()
}

/// `CreateTarget` (:367-385): render target DC perangkat lunak + kuas warna dan logo Start.
pub fn create_target() -> bool {
    use windows::Win32::Graphics::Direct2D::Common::*;
    use windows::Win32::Graphics::Direct2D::*;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use super::state::{D2D, START_MARK};
    START_MARK.borrow_mut().clear();
    BR.replace(None);
    RT.replace(None);
    let Some(d2d) = D2D.borrow().as_ref().cloned() else { return false };
    let p = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE, // tanpa driver GPU: RAM kecil
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
        dpiX: 96.0,
        dpiY: 96.0,
        ..Default::default()
    };
    let Ok(rt) = (unsafe { d2d.CreateDCRenderTarget(&p) }) else { return false };
    unsafe {
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        let c = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
        BR.replace(rt.CreateSolidColorBrush(&c, None).ok());
        START_MARK.replace(start_mark(&d2d, &rt));
    }
    RT.replace(Some(rt));
    RT_GEN.set(RT_GEN.get() + 1);
    true
}

/// `EnsureMem` (:387-400): DIB 32-bit bersama minimal `w` x `h`, dipilih ke `MEMDC`.
pub fn ensure_mem(w: i32, h: i32) {
    use windows::Win32::Graphics::Gdi::{CreateCompatibleDC, CreateDIBSection};
    let mut memdc = MEMDC.get();
    if !memdc.0.is_null() && w <= MEMW.get() && h <= MEMH.get() {
        return;
    }
    unsafe {
        if memdc.0.is_null() {
            memdc = CreateCompatibleDC(None);
            MEMDC.set(memdc);
        }
        let old_bmp = MEMBMP.get();
        if !old_bmp.0.is_null() {
            SelectObject(memdc, MEMOLD.get());
            let _ = DeleteObject(HGDIOBJ(old_bmp.0));
            MEMBMP.set(HBITMAP(std::ptr::null_mut()));
        }
        let nw = w.max(MEMW.get()).max(1);
        let nh = h.max(MEMH.get()).max(1);
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = nw;
        bi.bmiHeader.biHeight = -nh;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let mut bits: *mut c_void = std::ptr::null_mut();
        if let Ok(bmp) = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            if !bmp.0.is_null() {
                MEMW.set(nw);
                MEMH.set(nh);
                MEMBMP.set(bmp);
                MEMOLD.set(SelectObject(memdc, HGDIOBJ(bmp.0)));
            }
        }
    }
}

/// `RF` (:412): kotak D2D dari sisi kiri, atas, kanan, bawah.
pub fn rf(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: l, top: t, right: r, bottom: b }
}

/// `SetColor` (:413): salin warna, kalikan alfa dengan `mul`, lalu pasang ke kuas `BR`.
pub fn set_color(c: D2D1_COLOR_F, mul: f32) {
    let mut t = c;
    t.a *= mul;
    if let Some(br) = BR.borrow().as_ref() {
        unsafe { br.SetColor(&t) };
    }
}

/// Memanggil `DrawText` ke `RT` dengan kuas `BR`. Tanpa target atau kuas, tidak melakukan apa-apa.
fn draw_text_units(units: &[u16], f: &IDWriteTextFormat, rc: &D2D_RECT_F, options: D2D1_DRAW_TEXT_OPTIONS) {
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let brush: &ID2D1Brush = br;
        unsafe {
            rt.DrawText(units, f, rc as *const D2D_RECT_F, brush, options, DWRITE_MEASURING_MODE_NATURAL)
        };
    }
}

/// `FillRR` (:414-419): persegi panjang membulat terisi dengan warna `c` (dikali `mul`).
pub fn fill_rr(l: f32, t: f32, r: f32, b: f32, rad: f32, c: D2D1_COLOR_F, mul: f32) {
    let rr = D2D1_ROUNDED_RECT { rect: rf(l, t, r, b), radiusX: rad, radiusY: rad };
    set_color(c, mul);
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let brush: &ID2D1Brush = br;
        unsafe { rt.FillRoundedRectangle(&rr, brush) };
    }
}

/// `Text` (:420-426): teks dengan `DrawText` (CLIP, NATURAL). Lewati bila string atau format kosong.
#[allow(clippy::too_many_arguments)]
pub fn text(s: &str, f: Option<&IDWriteTextFormat>, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F, mul: f32) {
    let Some(f) = f else { return };
    let s = &*crate::lang::tr(s);
    if s.is_empty() {
        return;
    }
    let rc = rf(l, t, r, b);
    set_color(c, mul);
    if s.len() <= 256 {
        let mut buf = [0u16; 256];
        let mut n = 0usize;
        let mut overflow = false;
        for u in s.encode_utf16() {
            if n < buf.len() {
                buf[n] = u;
                n += 1;
            } else {
                overflow = true;
                break;
            }
        }
        if !overflow {
            draw_text_units(&buf[..n], f, &rc, D2D1_DRAW_TEXT_OPTIONS_CLIP);
            return;
        }
    }
    let units = to_wide(s);
    draw_text_units(&units, f, &rc, D2D1_DRAW_TEXT_OPTIONS_CLIP);
}

/// Multi-line word-wrapped text inside `(l, t, r, b)` using DirectWrite `IDWriteTextLayout`, top-aligned & clipped.
#[allow(clippy::too_many_arguments)]
pub fn text_wrap(s: &str, f: Option<&IDWriteTextFormat>, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F, mul: f32) {
    let Some(f) = f else { return };
    let s = &*crate::lang::tr(s);
    if s.is_empty() || r <= l || b <= t {
        return;
    }
    let dw_g = DW.borrow();
    let Some(dw) = dw_g.as_ref() else { return };
    let units = to_wide(s);
    let Ok(layout) = (unsafe { dw.CreateTextLayout(&units, f, (r - l).max(1.0), (b - t).max(1.0)) }) else {
        text(s, Some(f), l, t, r, b, c, mul);
        return;
    };
    unsafe {
        let _ = layout.SetWordWrapping(windows::Win32::Graphics::DirectWrite::DWRITE_WORD_WRAPPING_EMERGENCY_BREAK);
        let _ = layout.SetParagraphAlignment(windows::Win32::Graphics::DirectWrite::DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
    }
    set_color(c, mul);
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let brush: &ID2D1Brush = br;
        unsafe {
            rt.PushAxisAlignedClip(&rf(l, t, r, b), windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED);
            rt.DrawTextLayout(
                windows_numerics::Vector2 { X: l, Y: t },
                &layout,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
            rt.PopAxisAlignedClip();
        }
    }
}

/// Measure the height needed to render word-wrapped text `s` within width `max_w`.
pub fn measure_text_wrap_h(s: &str, f: Option<&IDWriteTextFormat>, max_w: f32) -> f32 {
    let Some(f) = f else { return 0.0 };
    let s = &*crate::lang::tr(s);
    if s.is_empty() || max_w <= 1.0 {
        return 0.0;
    }
    let dw_g = DW.borrow();
    let Some(dw) = dw_g.as_ref() else { return 0.0 };
    let units = to_wide(s);
    let Ok(layout) = (unsafe { dw.CreateTextLayout(&units, f, max_w, 4096.0) }) else {
        return 0.0;
    };
    unsafe {
        let _ = layout.SetWordWrapping(windows::Win32::Graphics::DirectWrite::DWRITE_WORD_WRAPPING_EMERGENCY_BREAK);
        let _ = layout.SetParagraphAlignment(windows::Win32::Graphics::DirectWrite::DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
        let mut tm = windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS::default();
        if layout.GetMetrics(&mut tm).is_ok() {
            tm.height.ceil()
        } else {
            0.0
        }
    }
}

/// `Glyph` (:427-433): satu glyph (mis. 0xE72C) di kotak berpusat (cx, cy) dengan setengah sisi `bx`.
#[allow(clippy::too_many_arguments)]
pub fn glyph(g: u16, f: Option<&IDWriteTextFormat>, cx: f32, cy: f32, bx: f32, c: D2D1_COLOR_F, mul: f32) {
    let Some(f) = f else { return };
    let units = [g];
    let rc = rf(cx - bx, cy - bx, cx + bx, cy + bx);
    set_color(c, mul);
    draw_text_units(&units, f, &rc, D2D1_DRAW_TEXT_OPTIONS_NONE);
}

/// `MeasureText` (:434-445): lebar teks termasuk spasi akhir, dibulatkan ke atas. 0 bila gagal.
pub fn measure_text(s: &str, f: Option<&IDWriteTextFormat>) -> f32 {
    let Some(f) = f else { return 0.0 };
    let s = &*crate::lang::tr(s);
    if s.is_empty() {
        return 0.0;
    }
    let dw_g = DW.borrow();
    let Some(dw) = dw_g.as_ref() else { return 0.0 };
    let layout = if s.len() <= 256 {
        let mut buf = [0u16; 256];
        let mut n = 0usize;
        let mut overflow = false;
        for u in s.encode_utf16() {
            if n < buf.len() {
                buf[n] = u;
                n += 1;
            } else {
                overflow = true;
                break;
            }
        }
        if !overflow {
            unsafe { dw.CreateTextLayout(&buf[..n], f, 4096.0, 512.0) }.ok()
        } else {
            let units = to_wide(s);
            unsafe { dw.CreateTextLayout(&units, f, 4096.0, 512.0) }.ok()
        }
    } else {
        let units = to_wide(s);
        unsafe { dw.CreateTextLayout(&units, f, 4096.0, 512.0) }.ok()
    };
    let Some(layout) = layout else { return 0.0 };
    let mut m = DWRITE_TEXT_METRICS::default();
    let ok = unsafe { layout.GetMetrics(&mut m) }.is_ok();
    let w = if ok { m.widthIncludingTrailingWhitespace } else { 0.0 };
    w.ceil()
}

/// Kotak gambar ikon (`struct Icon`, :448). `src` = sumber WIC; `bmp` = bitmap D2D, dibuat ulang bila generasi `RT_GEN` berubah.
/// Field `gen`, `tgen`, `tsz` diganti `bmp_gen`, `tile_gen`, `tile_sz` (lihat deviasi di laporan).
#[derive(Default)]
pub struct Icon {
    pub src: Option<IWICBitmapSource>,
    pub bmp: Option<ID2D1Bitmap>,
    pub bmp_gen: i32,
    pub tile: Option<ID2D1Bitmap>,
    pub tile_gen: i32,
    pub tile_sz: i32,
}

impl Icon {
    /// Ikon kosong. Bentuk `const` agar bisa dipakai di `static`.
    pub const fn new() -> Self {
        Self { src: None, bmp: None, bmp_gen: 0, tile: None, tile_gen: 0, tile_sz: 0 }
    }
}

/// `WicFromHBITMAP` (:450-483): salin piksel HBITMAP ke WIC 32bpp PBGRA (premultiplied). None bila gagal.
pub fn wic_from_hbitmap(hb: HBITMAP) -> Option<IWICBitmapSource> {
    let mut bm = BITMAP::default();
    let got = unsafe {
        GetObjectW(
            HGDIOBJ(hb.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut BITMAP as *mut c_void),
        )
    };
    if got == 0 || bm.bmWidth <= 0 {
        return None;
    }
    let w = bm.bmWidth;
    let h = bm.bmHeight.abs();
    let mut bi = BITMAPINFO::default();
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = w;
    bi.bmiHeader.biHeight = -h; // top-down
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    let mut px = vec![0u8; (w * h * 4) as usize];
    let dc = unsafe { GetDC(None) };
    let lines = unsafe {
        GetDIBits(dc, hb, 0, h as u32, Some(px.as_mut_ptr() as *mut c_void), &mut bi, DIB_RGB_COLORS)
    };
    unsafe { ReleaseDC(None, dc) };
    if lines == 0 {
        return None;
    }
    // Deteksi: ada alfa > 0? ada warna yang melebihi alfa (berarti belum premultiplied)?
    let mut straight = false;
    let mut any_alpha = false;
    for p in px.chunks_exact(4) {
        let a = p[3];
        if a != 0 {
            any_alpha = true;
        }
        if p[0] > a || p[1] > a || p[2] > a {
            straight = true;
        }
    }
    for p in px.chunks_exact_mut(4) {
        if !any_alpha {
            p[3] = 255; // bitmap tanpa alpha: anggap opak
            continue;
        }
        if straight {
            let a = p[3] as u32;
            p[0] = (p[0] as u32 * a / 255) as u8;
            p[1] = (p[1] as u32 * a / 255) as u8;
            p[2] = (p[2] as u32 * a / 255) as u8;
        }
    }
    let wic_g = WIC.borrow();
    let wic = wic_g.as_ref()?;
    let wb = unsafe {
        wic.CreateBitmapFromMemory(
            w as u32,
            h as u32,
            &GUID_WICPixelFormat32bppPBGRA,
            (w * 4) as u32,
            &px,
        )
    }
    .ok()?;
    wb.cast::<IWICBitmapSource>().ok()
}

/// `IconFromShellItem` (:485-496): ikon ukuran `size` px dari `IShellItem` (IShellItemImageFactory, ICONONLY).
pub fn icon_from_shell_item(si: &IShellItem, size: i32) -> Option<IWICBitmapSource> {
    let f: IShellItemImageFactory = si.cast().ok()?;
    let hb = unsafe { f.GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY) }.ok()?;
    if hb.0.is_null() {
        return None;
    }
    let out = wic_from_hbitmap(hb);
    unsafe {
        let _ = DeleteObject(HGDIOBJ(hb.0));
    }
    out
}

/// Extract an icon directly from an executable on disk (`PrivateExtractIconsW`), bypassing the
/// Windows Shell icon cache which can stay stale after an EXE is updated.
pub fn icon_from_exe_file(path: &str, size: i32) -> Option<IWICBitmapSource> {
    if path.is_empty() || path.encode_utf16().count() >= 260 {
        return None;
    }
    let mut buf = [0u16; 260];
    for (i, c) in path.encode_utf16().enumerate() {
        buf[i] = c;
    }
    let mut hi = [HICON(std::ptr::null_mut())];
    // SAFETY: buf is NUL-terminated and lives for the call; hi receives up to 1 icon handle.
    let n = unsafe { PrivateExtractIconsW(&buf, 0, size, size, Some(&mut hi), None, 0) };
    if n == 0 || n == u32::MAX || hi[0].0.is_null() {
        return None;
    }
    let out = icon_from_hicon(hi[0], size);
    // SAFETY: HICON was created by PrivateExtractIconsW above and is owned by us.
    let _ = unsafe { DestroyIcon(hi[0]) };
    out
}

/// `IconFromParsingName` (:498-504): icon from a shell parsing name (e.g. `shell:AppsFolder\...`) or .exe path.
pub fn icon_from_parsing_name(name: &str, size: i32) -> Option<IWICBitmapSource> {
    if name.len() >= 4 && name[name.len() - 4..].eq_ignore_ascii_case(".exe") {
        if let Some(src) = icon_from_exe_file(name, size) {
            return Some(src);
        }
    }
    let w = to_wide_z(name);
    let si: IShellItem = unsafe { SHCreateItemFromParsingName(pcw(&w), None::<&IBindCtx>) }.ok()?;
    icon_from_shell_item(&si, size)
}

/// `IconFromHICON` (:506-517): HICON -> WIC. Bila lebar tidak sama dengan `size`, diskalakan (Fant).
/// Deviasi kecil: bila `Initialize` skalar gagal, C++ tetap mengembalikan skalar kosong; di sini None.
pub fn icon_from_hicon(hi: HICON, size: i32) -> Option<IWICBitmapSource> {
    if hi.0.is_null() {
        return None;
    }
    let wic_g = WIC.borrow();
    let wic = wic_g.as_ref()?;
    let wb = unsafe { wic.CreateBitmapFromHICON(hi) }.ok()?;
    let (mut w, mut h) = (0u32, 0u32);
    let _ = unsafe { wb.GetSize(&mut w, &mut h) };
    if w as i32 == size {
        return wb.cast::<IWICBitmapSource>().ok();
    }
    let Ok(sc) = (unsafe { wic.CreateBitmapScaler() }) else {
        return wb.cast::<IWICBitmapSource>().ok();
    };
    let src: IWICBitmapSource = wb.cast().ok()?;
    unsafe { sc.Initialize(&src, size as u32, size as u32, WICBitmapInterpolationModeFant) }.ok()?;
    sc.cast::<IWICBitmapSource>().ok()
}

// ---------------------------------------------------------------- panggilan vtable D2D mentah (PORT)
// `windows` 0.61 hanya menyediakan `ID2D1RenderTarget::CreateBitmap` dan `CreateBitmapFromWicBitmap` bila fitur
// `Win32_Graphics_Dxgi_Common` kini aktif di Cargo.toml, tetapi kedua slot vtable tetap dipanggil langsung
// (tidak diganti tipe crate). Urutan slot: ID2D1Resource = IUnknown (0-2) + GetFactory (3);
// ID2D1RenderTarget: CreateBitmap (4), CreateBitmapFromWicBitmap (5). Struct di bawah mengikuti layout C (repr C)
// dari D2D1_PIXEL_FORMAT, D2D1_BITMAP_PROPERTIES, dan D2D_SIZE_U.

/// `g_rt->CreateBitmap({w, h}, px, pitch, &bp, &out)` dengan `bp` = B8G8R8A8 PREMULTIPLIED, 96 dpi.
pub fn d2d_bitmap_bgra(rt: &ID2D1DCRenderTarget, w: u32, h: u32, px: &[u8], pitch: u32) -> Option<ID2D1Bitmap> {
    let bp = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    let size = D2D_SIZE_U { width: w, height: h };
    unsafe { rt.CreateBitmap(size, Some(px.as_ptr() as *const c_void), pitch, &bp) }.ok()
}

/// `g_rt->CreateBitmapFromWicBitmap(cv, nullptr, &bmp)` memakai API resmi crate `windows`.
pub fn d2d_bitmap_from_wic(rt: &ID2D1DCRenderTarget, wic: &IWICBitmapSource) -> Option<ID2D1Bitmap> {
    unsafe { rt.CreateBitmapFromWicBitmap(wic, None) }.ok()
}

/// `IconBitmap` (aethershell.cpp:519-532): bitmap D2D dari sumber WIC (PBGRA, DitherNone, palette Custom),
/// di-cache per generasi `RT_GEN`. Cache dipakai hanya bila `bmp` ada (C :522). Generasi tetap disimpan walau
/// pembuatan gagal (C :530), sehingga pembuatan dicoba lagi pada panggilan berikutnya.
/// Deviasi: C++ tidak memeriksa `g_rt`; di sini bila `RT` belum ada hasilnya None (tanpa crash).
pub fn icon_bitmap(ic: &mut Icon) -> Option<ID2D1Bitmap> {
    let src = ic.src.as_ref()?;
    if ic.bmp.is_some() && ic.bmp_gen == RT_GEN.get() {
        return ic.bmp.clone();
    }
    ic.bmp = None;
    let wic_g = WIC.borrow();
    if let Some(wic) = wic_g.as_ref() {
        if let Ok(cv) = unsafe { wic.CreateFormatConverter() } {
            let init = unsafe {
                cv.Initialize(
                    src,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None::<&IWICPalette>,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
            };
            if init.is_ok() {
                let rt_g = RT.borrow();
                if let Some(rt) = rt_g.as_ref() {
                    let base: &IWICBitmapSource = &cv;
                    ic.bmp = d2d_bitmap_from_wic(rt, base);
                }
            }
        }
    }
    ic.bmp_gen = RT_GEN.get();
    ic.bmp.clone()
}

/// `IconFree` (:533): lepas bitmap, sumber, dan ubin; reset generasi ubin.
pub fn icon_free(ic: &mut Icon) {
    ic.bmp = None;
    ic.src = None;
    ic.tile = None;
    ic.tile_gen = 0;
}

/// `DrawIconAt` (:535-541): gambar ikon di kotak (x, y)-(x+size, y+size) dengan opasitas `opacity`.
pub fn draw_icon_at(ic: &mut Icon, x: f32, y: f32, size: f32, opacity: f32) {
    let Some(b) = icon_bitmap(ic) else { return };
    let rc = rf(x, y, x + size, y + size);
    let rt_g = RT.borrow();
    if let Some(rt) = rt_g.as_ref() {
        unsafe {
            rt.DrawBitmap(
                &b,
                Some(&rc as *const D2D_RECT_F),
                opacity,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            )
        };
    }
}


