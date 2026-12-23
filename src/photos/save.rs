//! Saving turned and cropped pictures. Always works from the original file at its full size (the picture on
//! screen is a reduced copy), writes to a temporary file and swaps it in only when everything succeeded.

use std::path::{Path, PathBuf};

use windows::core::{w, Interface, GUID, HSTRING};
use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Storage::FileSystem::{ReplaceFileW, REPLACEFILE_IGNORE_MERGE_ERRORS};
use windows::Win32::System::Com::StructuredStorage::{IPropertyBag2, PROPBAG2, PROPVARIANT};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Variant::VARIANT;

use super::geom;

type Res<T> = windows::core::Result<T>;

fn factory() -> Res<IWICImagingFactory> {
    // SAFETY: plain COM creation on a thread that has COM initialized.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

/// `name_rotated.png`, `name_rotated (2).png`...: never a name that is already taken.
pub fn free_name(path: &Path, suffix: &str) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "picture".into());
    let mut p = path.with_file_name(format!("{stem}_{suffix}.png"));
    let mut n = 2;
    while p.exists() {
        p = path.with_file_name(format!("{stem}_{suffix} ({n}).png"));
        n += 1;
    }
    p
}

/// The EXIF orientation for "mirror first, then `turns` quarter turns clockwise".
pub fn orientation_of(turns: u32, flip: bool) -> u16 {
    (1..=8u32).find(|&o| geom::orient_turns(o, 0) == (turns % 4, flip)).unwrap_or(1) as u16
}

/// Encodes one picture into `out`. `fill` sets size, format and pixels on the new frame.
unsafe fn encode(f: &IWICImagingFactory, out: &Path, container: &GUID, fill: impl FnOnce(&IWICBitmapFrameEncode, Option<&IPropertyBag2>) -> Res<()>) -> Res<()> {
    unsafe {
        let st = f.CreateStream()?;
        st.InitializeFromFilename(&HSTRING::from(out.as_os_str()), GENERIC_WRITE.0)?;
        let enc = f.CreateEncoder(container, std::ptr::null())?;
        enc.Initialize(&st, WICBitmapEncoderNoCache)?;
        let (mut frame, mut bag) = (None, None);
        enc.CreateNewFrame(&mut frame, &mut bag)?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        fill(&frame, bag.as_ref())?;
        frame.Commit()?;
        enc.Commit()
    }
}

/// Hands `src` to the encoder in the format the encoder really takes; raw rows in another format become noise.
unsafe fn write_pixels(f: &IWICImagingFactory, frame: &IWICBitmapFrameEncode, src: &IWICBitmapSource, want: GUID) -> Res<()> {
    unsafe {
        let (mut w, mut h) = (0u32, 0u32);
        src.GetSize(&mut w, &mut h)?;
        frame.SetSize(w, h)?;
        let mut fmt = want;
        frame.SetPixelFormat(&mut fmt)?;
        if src.GetPixelFormat()? == fmt {
            return frame.WriteSource(src, std::ptr::null());
        }
        let cv = f.CreateFormatConverter()?;
        cv.Initialize(src, &fmt, WICBitmapDitherTypeNone, None::<&IWICPalette>, 0.0, WICBitmapPaletteTypeCustom)?;
        frame.WriteSource(&cv, std::ptr::null())
    }
}

/// Runs `write` on a temporary file next to `target`, then puts it in place. The old file survives every failure.
fn swap_in(target: &Path, write: impl FnOnce(&Path) -> Res<()>) -> Result<(), String> {
    let tmp = crate::paint::logic::save_temp_path(target);
    let done = write(&tmp).map_err(|e| e.message()).and_then(|_| {
        if !target.exists() {
            return std::fs::rename(&tmp, target).map_err(|e| e.to_string());
        }
        // SAFETY: NUL-terminated paths that live for the call. Keeps the creation date and permissions.
        unsafe { ReplaceFileW(&HSTRING::from(target.as_os_str()), &HSTRING::from(tmp.as_os_str()), None, REPLACEFILE_IGNORE_MERGE_ERRORS, None, None) }
            .map_err(|e| e.message())
    });
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// Premultiplied BGRA pixels to a PNG file.
pub fn write_png(out: &str, px: &[u8], w: u32, h: u32) -> Result<(), String> {
    swap_in(Path::new(out), |tmp| unsafe {
        let f = factory()?;
        let bmp = f.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppPBGRA, w * 4, px)?;
        encode(&f, tmp, &GUID_ContainerFormatPng, |frame, bag| {
            frame.Initialize(bag)?;
            write_pixels(&f, frame, &bmp.cast()?, GUID_WICPixelFormat32bppBGRA)
        })
    })
}

/// The first picture of the file, turned, at full size.
unsafe fn turned(f: &IWICImagingFactory, frame: &IWICBitmapFrameDecode, turns: u32, flip: bool) -> Res<IWICBitmapSource> {
    unsafe {
        // Pictures with 16 bits per colour keep them; everything else fits in 32-bit BGRA.
        let fmt = frame.GetPixelFormat()?;
        let deep = [GUID_WICPixelFormat48bppRGB, GUID_WICPixelFormat64bppRGBA, GUID_WICPixelFormat16bppGray].contains(&fmt);
        let src: IWICBitmapSource = if deep {
            frame.cast()?
        } else {
            let cv = f.CreateFormatConverter()?;
            cv.Initialize(frame, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None::<&IWICPalette>, 0.0, WICBitmapPaletteTypeCustom)?;
            cv.cast()?
        };
        // Turning reads the picture out of order, which is very slow straight from a file.
        let mut cur: IWICBitmapSource = f.CreateBitmapFromSource(&src, WICBitmapCacheOnLoad)?.cast()?;
        let turn = [WICBitmapTransformRotate0, WICBitmapTransformRotate90, WICBitmapTransformRotate180, WICBitmapTransformRotate270][(turns % 4) as usize];
        for step in [if flip { WICBitmapTransformFlipHorizontal } else { WICBitmapTransformRotate0 }, turn] {
            if step != WICBitmapTransformRotate0 {
                let r = f.CreateBitmapFlipRotator()?;
                r.Initialize(&cur, step)?;
                cur = r.cast()?;
            }
        }
        Ok(cur)
    }
}

/// The colour profile goes along, or a wide-colour photo would look dull.
unsafe fn copy_profile(f: &IWICImagingFactory, from: &IWICBitmapFrameDecode, to: &IWICBitmapFrameEncode) {
    unsafe {
        let mut n = 0u32;
        if from.GetColorContexts(&mut [], &mut n).is_err() || n == 0 || n > 8 {
            return;
        }
        let mut ctx: Vec<Option<IWICColorContext>> = (0..n).map(|_| f.CreateColorContext().ok()).collect();
        if ctx.iter().all(Option::is_some) && from.GetColorContexts(&mut ctx, &mut n).is_ok() {
            let _ = to.SetColorContexts(&ctx);
        }
    }
}

/// A JPEG is written again at top quality (differences are rounding only) and keeps its date, place and camera details; only the "which way is up" note changes.
unsafe fn retag_jpeg(f: &IWICImagingFactory, frame: &IWICBitmapFrameDecode, out: &Path, orient: u16) -> Res<()> {
    unsafe {
        encode(f, out, &GUID_ContainerFormatJpeg, |to, bag| {
            if let Some(bag) = bag {
                for (name, v) in [(w!("ImageQuality"), VARIANT::from(1.0f32)), (w!("JpegYCrCbSubsampling"), VARIANT::from(3u8))] {
                    let p = PROPBAG2 { pstrName: windows::core::PWSTR(name.0 as *mut _), ..Default::default() };
                    let _ = bag.Write(1, &p, &v);
                }
            }
            to.Initialize(bag)?;
            let (mut w, mut h) = (0u32, 0u32);
            frame.GetSize(&mut w, &mut h)?;
            to.SetSize(w, h)?;
            if let (Ok(r), Ok(wr)) = (frame.cast::<IWICMetadataBlockReader>(), to.cast::<IWICMetadataBlockWriter>()) {
                let _ = wr.InitializeFromBlockReader(&r);
            }
            copy_profile(f, frame, to);
            to.GetMetadataQueryWriter()?.SetMetadataByName(w!("/app1/ifd/{ushort=274}"), &PROPVARIANT::from(orient))?;
            write_pixels(f, to, &frame.cast()?, frame.GetPixelFormat()?)
        })
    }
}

/// Saves the picture the way it is turned on screen. JPEG, PNG and BMP files are replaced; other formats get a
/// PNG next to the original. `turns`/`flip` count from the stored picture, `orient` is what the file says now.
pub fn save_rotated(path: &str, orient: u32, turns: u32, flip: bool) -> Result<String, String> {
    if geom::orient_turns(orient, 0) == (turns % 4, flip) {
        return Ok(path.to_string());
    }
    let src = Path::new(path);
    let mut target = src.to_path_buf();
    // The file is closed again before it is replaced: the decoder lives only inside this closure.
    let write = |f: &IWICImagingFactory, tmp: &Path, container: GUID| -> Res<()> {
        unsafe {
            let dec = f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
            let frame = dec.GetFrame(0)?;
            if container == GUID_ContainerFormatJpeg {
                return retag_jpeg(f, &frame, tmp, orientation_of(turns, flip));
            }
            let pic = turned(f, &frame, turns, flip)?;
            encode(f, tmp, &container, |to, bag| {
                to.Initialize(bag)?;
                copy_profile(f, &frame, to);
                write_pixels(f, to, &pic, pic.GetPixelFormat()?)
            })
        }
    };
    let f = factory().map_err(|e| e.message())?;
    // What the file really is counts, not its name: many ".png" files from the web are JPEGs.
    let kind = unsafe {
        f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)
            .and_then(|d| d.GetContainerFormat())
            .map_err(|e| e.message())?
    };
    let container = if [GUID_ContainerFormatJpeg, GUID_ContainerFormatPng, GUID_ContainerFormatBmp].contains(&kind) {
        kind
    } else {
        target = free_name(src, "rotated");
        GUID_ContainerFormatPng
    };
    swap_in(&target, |tmp| write(&f, tmp, container))?;
    Ok(target.to_string_lossy().into_owned())
}

/// Saves a part of the picture as a PNG next to the original. `part` is left, top, right, bottom as fractions of
/// the picture as shown. Returns the file and its size.
pub fn save_cropped(path: &str, turns: u32, flip: bool, part: [f64; 4]) -> Result<(String, u32, u32), String> {
    let target = free_name(Path::new(path), "cropped");
    let mut size = (0, 0);
    swap_in(&target, |tmp| unsafe {
        let f = factory()?;
        let dec = f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let frame = dec.GetFrame(0)?;
        let pic = turned(&f, &frame, turns, flip)?;
        let (mut w, mut h) = (0u32, 0u32);
        pic.GetSize(&mut w, &mut h)?;
        let (x, y, cw, ch) = geom::crop_pixels(w, h, part);
        size = (cw, ch);
        let clip = f.CreateBitmapClipper()?;
        clip.Initialize(&pic, &WICRect { X: x as i32, Y: y as i32, Width: cw as i32, Height: ch as i32 })?;
        encode(&f, tmp, &GUID_ContainerFormatPng, |to, bag| {
            to.Initialize(bag)?;
            copy_profile(&f, &frame, to);
            write_pixels(&f, to, &clip.cast()?, pic.GetPixelFormat()?)
        })
    })?;
    Ok((target.to_string_lossy().into_owned(), size.0, size.1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

    const W: u32 = 3000;
    const H: u32 = 40;

    fn dir(name: &str) -> PathBuf {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let d = std::env::temp_dir().join(format!("aether-photos-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Wider than the on-screen copy ever is; the left half is red, the right half blue.
    fn sample(out: &Path, container: GUID) {
        let px: Vec<u8> = (0..W * H).flat_map(|i| if i % W < W / 2 { [0x20u8, 0x20, 0xE0, 255] } else { [0xE0, 0x20, 0x20, 255] }).collect();
        unsafe {
            let f = factory().unwrap();
            let bmp = f.CreateBitmapFromMemory(W, H, &GUID_WICPixelFormat32bppBGRA, W * 4, &px).unwrap();
            encode(&f, out, &container, |to, bag| {
                to.Initialize(bag)?;
                write_pixels(&f, to, &bmp.cast()?, GUID_WICPixelFormat32bppBGRA)
            })
            .unwrap();
        }
    }

    fn read(p: &Path) -> (u32, u32, u32, Vec<u8>) {
        unsafe {
            let f = factory().unwrap();
            let dec = f.CreateDecoderFromFilename(&HSTRING::from(p.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).unwrap();
            let fr = dec.GetFrame(0).unwrap();
            let (mut w, mut h) = (0, 0);
            fr.GetSize(&mut w, &mut h).unwrap();
            let cv = f.CreateFormatConverter().unwrap();
            cv.Initialize(&fr, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None::<&IWICPalette>, 0.0, WICBitmapPaletteTypeCustom).unwrap();
            let mut px = vec![0u8; (w * h * 4) as usize];
            cv.CopyPixels(std::ptr::null(), w * 4, &mut px).unwrap();
            (w, h, super::super::img::orientation(&fr), px)
        }
    }

    fn near(px: &[u8], w: u32, x: u32, y: u32, want: [u8; 3]) {
        let i = ((y * w + x) * 4) as usize;
        for k in 0..3 {
            assert!((px[i + k] as i32 - want[k] as i32).abs() < 12, "pixel {x},{y}: {:?} instead of {want:?}", &px[i..i + 3]);
        }
    }

    const RED: [u8; 3] = [0x20, 0x20, 0xE0];
    const BLUE: [u8; 3] = [0xE0, 0x20, 0x20];

    #[test]
    fn a_turned_jpeg_keeps_its_picture_and_changes_only_the_orientation() {
        let d = dir("jpg");
        let p = d.join("a.jpg");
        sample(&p, GUID_ContainerFormatJpeg);
        let before = read(&p);
        let ps = p.to_string_lossy().into_owned();
        assert_eq!(save_rotated(&ps, 1, 1, false).unwrap(), ps);
        let after = read(&p);
        assert_eq!((after.0, after.1, after.2), (W, H, 6));
        let worst = before.3.iter().zip(&after.3).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(worst <= 2, "the picture data changed by up to {worst}");
        near(&after.3, W, 10, 10, RED);
        near(&after.3, W, W - 10, 10, BLUE);
        // Turning it back is a real change too, not "nothing to do".
        save_rotated(&ps, 6, 0, false).unwrap();
        assert_eq!(read(&p).2, 1);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "a temporary file was left behind");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn png_and_bmp_turn_at_full_size() {
        let d = dir("png");
        for (name, c) in [("a.png", GUID_ContainerFormatPng), ("a.bmp", GUID_ContainerFormatBmp)] {
            let p = d.join(name);
            sample(&p, c);
            save_rotated(&p.to_string_lossy(), 1, 1, false).unwrap();
            let (w, h, _, px) = read(&p);
            assert_eq!((w, h), (H, W), "{name}");
            near(&px, w, 10, 10, RED);
            near(&px, w, 10, h - 10, BLUE);
            // Mirrored: blue comes first.
            save_rotated(&p.to_string_lossy(), 1, 3, true).unwrap();
            assert_eq!((read(&p).0, read(&p).1), (W, H));
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_crop_has_every_pixel_of_the_original_and_never_overwrites() {
        let d = dir("crop");
        let p = d.join("a.jpg");
        sample(&p, GUID_ContainerFormatJpeg);
        let ps = p.to_string_lossy().into_owned();
        let (a, w, h) = save_cropped(&ps, 0, false, [0.5, 0.0, 1.0, 1.0]).unwrap();
        assert_eq!((w, h), (W / 2, H));
        near(&read(Path::new(&a)).3, w, 20, 10, BLUE);
        let (b, ..) = save_cropped(&ps, 0, false, [0.0, 0.0, 0.5, 1.0]).unwrap();
        assert_ne!(a, b);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_failed_save_leaves_the_original_alone() {
        let d = dir("fail");
        let p = d.join("a.jpg");
        std::fs::write(&p, b"not a picture").unwrap();
        assert!(save_rotated(&p.to_string_lossy(), 1, 1, false).is_err());
        assert_eq!(std::fs::read(&p).unwrap(), b"not a picture");
        assert!(swap_in(&p, |t| { std::fs::write(t, b"half").unwrap(); Err(windows::core::Error::empty()) }).is_err());
        assert_eq!(std::fs::read(&p).unwrap(), b"not a picture");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn every_orientation_has_its_number() {
        for o in 1..=8u32 {
            let (t, f) = geom::orient_turns(o, 0);
            assert_eq!(orientation_of(t, f) as u32, o);
        }
    }
}
