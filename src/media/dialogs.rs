//! Media Player shell calls: Open file(s), Open folder, Show in folder, and Properties.

use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::Common::{COMDLG_FILTERSPEC, ITEMIDLIST};
use windows::Win32::UI::Shell::{
    FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog, ILFree, SHObjectProperties,
    SHOpenFolderAndSelectItems, SHParseDisplayName, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM,
    FOS_PICKFOLDERS, SHOP_FILEPATH, SIGDN_FILESYSPATH,
};

use super::meta::{AUDIO, VIDEO};

fn pwstr_take(p: PWSTR) -> String {
    // SAFETY: a CoTaskMem string returned by the shell; freed here.
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

fn spec(exts: &[&[&str]]) -> HSTRING {
    let v: Vec<String> = exts.iter().flat_map(|l| l.iter()).map(|e| format!("*.{e}")).collect();
    HSTRING::from(v.join(";"))
}

/// Ctrl+O: pick one or more music or video files.
pub fn open_files(h: HWND) -> Vec<String> {
    let (all, music, video) = (spec(&[AUDIO, VIDEO]), spec(&[AUDIO]), spec(&[VIDEO]));
    let mut out = Vec::new();
    // SAFETY: COM STA on the UI thread; the filter strings live until Show returns.
    unsafe {
        let Ok(dlg) = CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) else { return out };
        let filt = [
            COMDLG_FILTERSPEC { pszName: w!("All media files"), pszSpec: PCWSTR(all.as_ptr()) },
            COMDLG_FILTERSPEC { pszName: w!("Playlists (*.m3u;*.m3u8)"), pszSpec: w!("*.m3u;*.m3u8") },
            COMDLG_FILTERSPEC { pszName: w!("Music"), pszSpec: PCWSTR(music.as_ptr()) },
            COMDLG_FILTERSPEC { pszName: w!("Videos"), pszSpec: PCWSTR(video.as_ptr()) },
            COMDLG_FILTERSPEC { pszName: w!("All files"), pszSpec: w!("*.*") },
        ];
        let _ = dlg.SetFileTypes(&filt);
        let _ = dlg.SetTitle(w!("Open"));
        if let Ok(o) = dlg.GetOptions() {
            let _ = dlg.SetOptions(o | FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM);
        }
        if dlg.Show(Some(h)).is_err() {
            return out;
        }
        let Ok(items) = dlg.GetResults() else { return out };
        let n = items.GetCount().unwrap_or(0);
        for i in 0..n {
            if let Ok(it) = items.GetItemAt(i) {
                if let Ok(p) = it.GetDisplayName(SIGDN_FILESYSPATH) {
                    out.push(pwstr_take(p));
                }
            }
        }
    }
    out
}

/// One video, for the live wallpaper.
pub fn open_video() -> Option<String> {
    let video = spec(&[VIDEO]);
    // SAFETY: COM STA on the UI thread; the filter string lives until Show returns.
    unsafe {
        let dlg = CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dlg.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Videos"), pszSpec: PCWSTR(video.as_ptr()) }]);
        let _ = dlg.SetOptions(dlg.GetOptions().ok()? | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM);
        dlg.Show(None).ok()?;
        Some(pwstr_take(dlg.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?)).filter(|s| !s.is_empty())
    }
}

/// Ctrl+Shift+O: pick a folder; its music and videos (and subfolders') are queued.
pub fn open_folder(h: HWND) -> Option<String> {
    // SAFETY: COM STA on the UI thread.
    unsafe {
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dlg.SetTitle(w!("Open folder"));
        if let Ok(o) = dlg.GetOptions() {
            let _ = dlg.SetOptions(o | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
        }
        dlg.Show(Some(h)).ok()?;
        let it = dlg.GetResult().ok()?;
        Some(pwstr_take(it.GetDisplayName(SIGDN_FILESYSPATH).ok()?))
    }
}

pub fn show_in_folder(path: &str) {
    let mut p: *mut ITEMIDLIST = std::ptr::null_mut();
    // SAFETY: a full PIDL of one item selects it in its parent folder; freed afterwards.
    unsafe {
        if SHParseDisplayName(&HSTRING::from(path), None, &mut p, 0, None).is_ok() && !p.is_null() {
            let _ = SHOpenFolderAndSelectItems(p, None, 0);
            ILFree(Some(p as *const _));
        }
    }
}

pub fn properties(h: HWND, path: &str) {
    // SAFETY: the path lives for the call; the sheet runs on its own thread.
    unsafe {
        let _ = SHObjectProperties(Some(h), SHOP_FILEPATH, &HSTRING::from(path), PCWSTR::null());
    }
}

/// Pick an external `.srt` or `.vtt` subtitle file.
pub fn open_subtitle(h: HWND) -> Option<String> {
    unsafe {
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let filt = [
            COMDLG_FILTERSPEC { pszName: w!("Subtitles (*.srt;*.vtt)"), pszSpec: w!("*.srt;*.vtt") },
            COMDLG_FILTERSPEC { pszName: w!("All files"), pszSpec: w!("*.*") },
        ];
        let _ = dlg.SetFileTypes(&filt);
        let _ = dlg.SetTitle(w!("Load subtitles"));
        dlg.Show(Some(h)).ok()?;
        let it = dlg.GetResult().ok()?;
        Some(pwstr_take(it.GetDisplayName(SIGDN_FILESYSPATH).ok()?))
    }
}

/// Save the current play queue as an `.m3u` playlist.
pub fn save_playlist(h: HWND) -> Option<String> {
    unsafe {
        let dlg: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let filt = [COMDLG_FILTERSPEC { pszName: w!("M3U Playlist (*.m3u)"), pszSpec: w!("*.m3u") }];
        let _ = dlg.SetFileTypes(&filt);
        let _ = dlg.SetDefaultExtension(w!("m3u"));
        let _ = dlg.SetFileName(w!("Playlist.m3u"));
        let _ = dlg.SetTitle(w!("Save playlist"));
        dlg.Show(Some(h)).ok()?;
        let it = dlg.GetResult().ok()?;
        Some(pwstr_take(it.GetDisplayName(SIGDN_FILESYSPATH).ok()?))
    }
}
