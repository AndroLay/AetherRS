//! Tampilan rata (2026-11-26), pengganti "tampilan pohon bertingkat" Dolphin: semua item di folder aktif dan
//! seluruh subfoldernya dalam satu daftar, dengan kolom Folder (Ctrl+Shift+F; Esc atau Kembali = folder asal).
//!
//! Pohon yang bisa dibuka-tutup di dalam daftar tidak didukung tampilan item bawaan Windows (IExplorerBrowser).
//! Dipakai folder pencarian Windows (ISearchFolderItemFactory) dengan lingkup folder aktif tanpa kondisi:
//! isinya dienumerasi bertahap oleh Windows (indeks bila ada, selain itu penelusuran langsung), jadi tidak ada
//! batas jumlah dan menu klik kanan/pratinjau/kolom tetap bawaan. (IExplorerBrowser::FillFromObject dicoba lebih
//! dulu 2026-11-26 dan selalu E_FAIL di host ini.)

use std::sync::atomic::Ordering;

use windows::core::HSTRING;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
use windows::Win32::UI::Shell::{
    ISearchFolderItemFactory, IShellItem, IShellItemArray, SHCreateItemFromParsingName, SHCreateShellItemArrayFromShellItem,
    SearchFolderItemFactory, SBSP_ABSOLUTE,
};

use crate::files::app::{fm_active, fm_status};
use crate::files::state::{FmTab, FmWin};

fn key(name: &str) -> Option<PROPERTYKEY> {
    let mut k = PROPERTYKEY::default();
    // SAFETY: nama properti lokal.
    unsafe { PSGetPropertyKeyFromName(&HSTRING::from(name), &mut k) }.ok().map(|_| k)
}

/// Ctrl+Shift+F.
pub(crate) fn start(w: &mut FmWin) {
    let Some(dir) = crate::files::bar::fm_tab_path(w, w.tabs.active)
        .filter(|p| p.len() >= 2 && (p.as_bytes()[1] == b':' || p.starts_with("\\\\")))
    else {
        fm_status(w, "Tampilan rata hanya untuk folder di disk", true);
        return;
    };
    let name = std::path::Path::new(&dir).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or(dir.clone());
    // SAFETY: COM STA di thread UI; PIDL hasil GetIDList dibebaskan setelah navigasi dimulai.
    let pidl = unsafe {
        (|| -> windows::core::Result<*mut windows::Win32::UI::Shell::Common::ITEMIDLIST> {
            let f: ISearchFolderItemFactory = CoCreateInstance(&SearchFolderItemFactory, None, CLSCTX_ALL)?;
            f.SetDisplayName(&HSTRING::from(format!("Semua isi {name}")))?;
            let root: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(dir.as_str()), None)?;
            let scope: IShellItemArray = SHCreateShellItemArrayFromShellItem(&root)?;
            f.SetScope(&scope)?;
            let cols: Vec<PROPERTYKEY> =
                ["System.ItemNameDisplay", "System.ItemFolderPathDisplay", "System.DateModified", "System.Size"]
                    .iter()
                    .filter_map(|n| key(n))
                    .collect();
            let _ = f.SetVisibleColumns(&cols);
            f.GetIDList()
        })()
    };
    let pidl = match pidl {
        Ok(p) if !p.is_null() => p,
        _ => {
            fm_status(w, "Tampilan rata tidak dapat dibuat", true);
            return;
        }
    };
    if let Some(t) = fm_active(w) {
        crate::files::filter::clear_silent(t);
        t.filter.flat_pending.store(true, Ordering::Relaxed);
        if let Some(eb) = t.eb.clone() {
            // SAFETY: pidl absolut milik fungsi ini.
            if unsafe { eb.BrowseToIDList(pidl, SBSP_ABSOLUTE) }.is_err() {
                t.filter.flat_pending.store(false, Ordering::Relaxed);
            }
        }
    }
    // SAFETY: BrowseToIDList menyalin PIDL.
    unsafe { CoTaskMemFree(Some(pidl as *const _)) };
}

/// OnNavigationComplete: tandai tab sedang dalam tampilan rata (atau bukan lagi).
pub(crate) fn on_navigated(t: &FmTab) -> bool {
    let on = t.filter.flat_pending.swap(false, Ordering::Relaxed);
    t.filter.flat.store(on, Ordering::Relaxed);
    on
}

/// Esc: keluar dari tampilan rata (kembali di riwayat). `false` = tab tidak dalam tampilan rata.
pub(crate) fn leave(w: &mut FmWin) -> bool {
    let on = fm_active(w).is_some_and(|t| t.filter.flat.load(Ordering::Relaxed));
    if on {
        crate::files::bar::fm_hist_go(w, -1);
        fm_status(w, "", false);
    }
    on
}
