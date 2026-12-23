//! Opening a picture that another program is still using.
//!
//! Windows' picture decoder refuses a file that someone else has open for writing. OneDrive does that right after a
//! screenshot is saved in a synced folder, so the Snipping Tool came up empty although the file was there.

use std::path::Path;
use std::time::{Duration, Instant};

use windows::core::{Result, HRESULT, HSTRING};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::{IWICBitmapDecoder, IWICImagingFactory, WICDecodeMetadataCacheOnDemand};
use windows::Win32::System::Com::{STGM_READ, STGM_SHARE_DENY_NONE};
use windows::Win32::UI::Shell::SHCreateStreamOnFileEx;

/// ERROR_SHARING_VIOLATION and its form for structured storage.
const IN_USE: [HRESULT; 2] = [HRESULT(0x8007_0020_u32 as i32), HRESULT(0x8003_0020_u32 as i32)];
/// How long a file may stay locked completely.
const PATIENCE: Duration = Duration::from_millis(2500);

/// A decoder for the picture at `path`, reading alongside programs that have it open.
pub fn decoder(f: &IWICImagingFactory, path: &Path) -> Result<IWICBitmapDecoder> {
    let name = HSTRING::from(path.as_os_str());
    let end = Instant::now() + PATIENCE;
    loop {
        // SAFETY: COM calls with strings that live for the call; the decoder keeps the stream.
        let r = unsafe {
            f.CreateDecoderFromFilename(&name, None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).or_else(|e| {
                if !IN_USE.contains(&e.code()) {
                    return Err(e);
                }
                let s = SHCreateStreamOnFileEx(&name, STGM_READ.0 | STGM_SHARE_DENY_NONE.0, 0, false, None)?;
                f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            })
        };
        match r {
            Err(e) if IN_USE.contains(&e.code()) && Instant::now() < end => std::thread::sleep(Duration::from_millis(60)),
            r => return r,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Graphics::Imaging::CLSID_WICImagingFactory;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};

    #[test]
    fn opens_pictures_in_use() {
        // SAFETY: COM for this test's thread.
        let f: IWICImagingFactory = unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap()
        };
        let p = std::env::temp_dir().join(format!("aether-pic-{}.bmp", std::process::id()));
        // A picture of one red pixel.
        let mut b = b"BM\x3A\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x01\0\0\0\x01\0\0\0\x01\0\x18\0".to_vec();
        b.resize(54, 0);
        b.extend([0, 0, 255, 0]);
        std::fs::write(&p, b).unwrap();
        let size = |p: &Path| {
            let (mut w, mut h) = (0, 0);
            // SAFETY: local numbers.
            decoder(&f, p).and_then(|d| unsafe { d.GetFrame(0)?.GetSize(&mut w, &mut h) }).map(|_| (w, h))
        };
        assert_eq!(size(&p).unwrap(), (1, 1));
        // Open for writing elsewhere, sharing everything: OneDrive.
        let held = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
        assert_eq!(size(&p).unwrap(), (1, 1));
        drop(held);
        // Locked completely for a moment: a virus scan.
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&p).unwrap();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            drop(held);
        });
        assert_eq!(size(&p).unwrap(), (1, 1));
        t.join().unwrap();
        let _ = std::fs::remove_file(&p);
        let start = Instant::now();
        assert!(size(&p).is_err() && start.elapsed() < Duration::from_millis(500), "a missing file is reported at once");
    }
}
