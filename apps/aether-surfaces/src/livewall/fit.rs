//! A copy of a video in the size of the screen. A 4K video on a smaller screen costs four times the memory and power and
//! looks the same. The copy is made once, by a process of its own that ends afterwards; the video itself is never touched.

use std::path::{Path, PathBuf};

use windows::core::HSTRING;
use windows::Media::MediaProperties::{MediaEncodingProfile, VideoEncodingQuality};
use windows::Media::Transcoding::MediaTranscoder;
use windows::Storage::StorageFile;

pub fn folder() -> PathBuf {
    crate::log::exe_dir().join("videos")
}

/// Smaller screens than this are not worth a copy.
const WORTH: f64 = 1.25;

/// Width and height of a copy that still fills the screen. None = the video is not much larger than the screen.
pub fn size_for(video: (u32, u32), screen: (u32, u32)) -> Option<(u32, u32)> {
    let ((vw, vh), (sw, sh)) = (video, screen);
    if vw == 0 || vh == 0 || sw == 0 || sh == 0 {
        return None;
    }
    let k = (f64::from(sw) / f64::from(vw)).max(f64::from(sh) / f64::from(vh));
    if k * WORTH > 1.0 {
        return None;
    }
    let even = |v: u32| ((f64::from(v) * k).ceil() as u32).next_multiple_of(2);
    Some((even(vw), even(vh)))
}

/// Where the copy of this video belongs. It changes with the file, so a replaced video gets a new copy.
pub fn copy_of(video: &Path, screen: (u32, u32)) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let m = std::fs::metadata(video).ok();
    (video.to_string_lossy().to_lowercase(), m.as_ref().map(std::fs::Metadata::len), m.and_then(|m| m.modified().ok()), screen).hash(&mut h);
    folder().join(format!("{:016x}.mp4", h.finish()))
}

/// `aetherwall.exe --prepare <video> <width> <height>`. An empty file says that it cannot be done, so nobody tries again.
pub fn prepare(video: &Path, screen: (u32, u32)) -> i32 {
    let to = copy_of(video, screen);
    if to.exists() {
        return 0;
    }
    let _ = std::fs::create_dir_all(folder());
    let part = to.with_extension("part.mp4");
    let r = make(video, screen, &part).and_then(|done| if done { std::fs::rename(&part, &to).map_err(|e| e.to_string()).map(|()| true) } else { Ok(false) });
    let _ = std::fs::remove_file(&part);
    match r {
        Ok(true) => {
            crate::log::log("live wallpaper: a copy in the size of the screen is ready");
            0
        }
        r => {
            crate::log::log(&format!("live wallpaper: no smaller copy of the video, {}", r.err().unwrap_or_else(|| "it cannot be converted".into())));
            let _ = std::fs::write(&to, b"");
            1
        }
    }
}

fn make(video: &Path, screen: (u32, u32), part: &Path) -> Result<bool, String> {
    let e = |e: windows::core::Error| e.to_string();
    let path = |p: &Path| HSTRING::from(p.to_string_lossy().trim_start_matches(r"\\?\"));
    let from = StorageFile::GetFileFromPathAsync(&path(video)).and_then(|a| a.get()).map_err(e)?;
    let is = MediaEncodingProfile::CreateFromFileAsync(&from).and_then(|a| a.get()).and_then(|p| p.Video()).map_err(e)?;
    let (w, h) = (is.Width().map_err(e)?, is.Height().map_err(e)?);
    let Some((tw, th)) = size_for((w, h), screen) else { return Ok(false) };
    let (n, d) = is.FrameRate().and_then(|r| Ok((r.Numerator()?, r.Denominator()?))).unwrap_or((30, 1));
    let fps = (f64::from(n) / f64::from(d.max(1))).clamp(10.0, 60.0);
    // Enough that nothing is to be seen of it, on a drive with room for it.
    let rate = (f64::from(tw) * f64::from(th) * fps * 0.11).clamp(2.0e6, 24.0e6) as u32;
    let profile = MediaEncodingProfile::CreateMp4(VideoEncodingQuality::HD1080p).map_err(e)?;
    let v = profile.Video().map_err(e)?;
    v.SetWidth(tw).map_err(e)?;
    v.SetHeight(th).map_err(e)?;
    v.SetBitrate(rate).map_err(e)?;
    let r = v.FrameRate().map_err(e)?;
    r.SetNumerator((fps * 1000.0).round() as u32).map_err(e)?;
    r.SetDenominator(1000).map_err(e)?;
    std::fs::write(part, b"").map_err(|e| e.to_string())?;
    let to = StorageFile::GetFileFromPathAsync(&path(part)).and_then(|a| a.get()).map_err(e)?;
    let t = MediaTranscoder::new().map_err(e)?;
    let _ = t.SetHardwareAccelerationEnabled(true);
    let job = t.PrepareFileTranscodeAsync(&from, &to, &profile).and_then(|a| a.get()).map_err(e)?;
    if !job.CanTranscode().map_err(e)? {
        return Ok(false);
    }
    job.TranscodeAsync().and_then(|a| a.get()).map_err(e)?;
    Ok(std::fs::metadata(part).is_ok_and(|m| m.len() > 10_000))
}

/// Copies of videos that nobody shows any more take space for nothing.
pub fn tidy(wanted: &[PathBuf], screen: (u32, u32)) {
    let keep: Vec<PathBuf> = wanted.iter().map(|v| copy_of(v, screen)).collect();
    for f in std::fs::read_dir(folder()).into_iter().flatten().flatten().map(|f| f.path()) {
        // Only files this program names itself.
        let ours = f.extension().is_some_and(|x| x == "mp4") && f.file_stem().is_some_and(|s| s.len() == 16 && s.to_string_lossy().bytes().all(|b| b.is_ascii_hexdigit()));
        if ours && !keep.contains(&f) {
            let _ = std::fs::remove_file(f);
        }
    }
}
