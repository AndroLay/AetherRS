//! Bilah filter ala Dolphin (2026-11-26): mengetik di kotak cari langsung menyaring isi folder aktif
//! (tanpa indeks, tanpa pindah folder). Enter tetap menjalankan pencarian mendalam (search_ui.rs).
//!
//! Cara kerja: filter dipasang lewat IFolderFilterSite::SetFilter lalu
//! tampilan dienumerasi ulang; IFolderFilter::ShouldShow menyaring tiap item. Tidak ada mode dialog berkas dan
//! folder tidak dimuat ulang. IFolderFilterSite didapat dari ExplorerBrowser (IShellView-nya tidak mendukung QI ini).
//! (ICommDlgBrowser::IncludeObject dicoba lebih dulu 2026-11-26: diminta DefView
//! tetapi tidak pernah dipanggil oleh ItemsView Windows 11.)

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use windows::core::{implement, Error, Interface, Ref, Result};
use windows::Win32::Foundation::{HWND, S_FALSE};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::Common::{ITEMIDLIST, STRRET};
use windows::Win32::UI::Shell::{
    IFolderFilter, IFolderFilterSite, IFolderFilter_Impl, IShellFolder, StrRetToStrW, SBSP_ABSOLUTE,
    SHGDNF, SHGDN_FORPARSING, SHGDN_INFOLDER,
};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use crate::files::app::{fm_active, fm_current_view, fm_status};
use crate::files::state::{FmTab, FmWin};

/// Keadaan situs per tab yang dibagi dengan objek situs ExplorerBrowser: teks filter dan
/// "sembunyikan pohon navigasi" (panel kedua tampilan terbagi, split.rs).
pub struct SiteState {
    text: Mutex<String>,
    pub no_nav: AtomicBool,
    /// Tab sedang menampilkan tampilan rata (flat.rs) / navigasi ke sana sedang berjalan.
    pub flat: AtomicBool,
    pub flat_pending: AtomicBool,
    /// Keadaan tampilan yang dipertahankan saat folder yang sama dimuat ulang (reload).
    keep: Mutex<Option<String>>,
}

pub type FilterText = Arc<SiteState>;

pub(crate) const FM_TIMER_FILTER: usize = 0xF17;

pub(crate) fn new_text() -> FilterText {
    Arc::new(SiteState { text: Mutex::new(String::new()), no_nav: AtomicBool::new(false),
        flat: AtomicBool::new(false),
        flat_pending: AtomicBool::new(false),
        keep: Mutex::new(None),
    })
}

fn get(f: &FilterText) -> String {
    f.text.lock().map(|s| s.clone()).unwrap_or_default()
}

fn set(f: &FilterText, v: &str) {
    if let Ok(mut s) = f.text.lock() {
        *s = v.to_string();
    }
}

#[implement(IFolderFilter)]
struct FmFilter {
    text: FilterText,
}

impl IFolderFilter_Impl for FmFilter_Impl {
    fn ShouldShow(&self, psf: Ref<'_, IShellFolder>, _folder: *const ITEMIDLIST, item: *const ITEMIDLIST) -> Result<()> {
        let pat = get(&self.text).trim().to_lowercase();
        let Some(sf) = psf.as_ref() else { return Ok(()) };
        if pat.is_empty() || item.is_null() {
            return Ok(());
        }
        let names = item_names(sf, item);
        if names.is_empty() || names.iter().any(|n| matches(&pat, &n.to_lowercase())) {
            Ok(())
        } else {
            Err(Error::from_hresult(S_FALSE))
        }
    }

    fn GetEnumFlags(&self, _: Ref<'_, IShellFolder>, _: *const ITEMIDLIST, _: *mut HWND, _: *mut u32) -> Result<()> {
        // Flag enumerasi bawaan tampilan (ikut pengaturan berkas tersembunyi).
        Ok(())
    }
}

/// Nama tampilan dan nama berkas (dengan ekstensi) item anak `pidl`.
fn item_names(sf: &IShellFolder, pidl: *const ITEMIDLIST) -> Vec<String> {
    let mut out = Vec::new();
    // SAFETY: sf hidup selama panggilan; STRRET diubah lalu dibebaskan StrRetToStrW/CoTaskMemFree.
    unsafe {
        for flags in [SHGDN_INFOLDER, SHGDNF(SHGDN_INFOLDER.0 | SHGDN_FORPARSING.0)] {
            let mut sr = STRRET::default();
            if sf.GetDisplayNameOf(pidl, flags, &mut sr).is_ok() {
                let mut p = windows::core::PWSTR::null();
                if StrRetToStrW(&mut sr, Some(pidl), &mut p).is_ok() && !p.is_null() {
                    let s = String::from_utf16_lossy(p.as_wide());
                    CoTaskMemFree(Some(p.0 as *const _));
                    if !s.is_empty() && !s.starts_with("::") {
                        out.push(s);
                    }
                }
            }
        }
    }
    out
}

/// Cocokkan pola (huruf kecil): tanpa `*`/`?` = mengandung; dengan wildcard = glob penuh, seperti Dolphin.
pub(crate) fn matches(pat: &str, name: &str) -> bool {
    if !pat.contains(['*', '?']) {
        return name.contains(pat);
    }
    let p: Vec<char> = pat.chars().collect();
    let n: Vec<char> = name.chars().collect();
    let (mut pi, mut ni, mut star, mut mark) = (0usize, 0usize, None::<usize>, 0usize);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Muat ulang folder tab tanpa menambah riwayat (tampilan baru menanyakan ulang status panel).
pub(crate) fn reload(t: &mut FmTab) {
    // Mode tampilan, ukuran ikon, urutan tetap sama setelah dimuat ulang.
    let state = fm_current_view(t).and_then(|sv| crate::files::viewstate::capture(&sv));
    if let Ok(mut k) = t.filter.keep.lock() {
        *k = state;
    }
    if let (Some(eb), false) = (t.eb.clone(), t.cur.is_null()) {
        t.hist_from = t.hist.cur;
        t.hist_pending = true;
        // SAFETY: cur adalah PIDL absolut milik tab.
        if unsafe { eb.BrowseToIDList(t.cur, SBSP_ABSOLUTE) }.is_err() {
            t.hist_pending = false;
        }
    }
}

/// Keadaan tampilan titipan `reload` (sekali pakai, dibaca OnNavigationPending).
pub(crate) fn take_keep(f: &FilterText) -> Option<String> {
    f.keep.lock().ok().and_then(|mut k| k.take())
}

/// EN_CHANGE kotak cari: tunda sebentar agar tidak memuat ulang di tiap ketukan.
pub(crate) fn on_edit_change(h: HWND) {
    // SAFETY: timer milik jendela frame.
    unsafe {
        let _ = SetTimer(Some(h), FM_TIMER_FILTER, 160, None);
    }
}

/// Timer filter: terapkan teks kotak cari ke tab aktif.
pub(crate) fn on_timer(w: &mut FmWin) {
    // SAFETY: timer milik jendela frame.
    unsafe {
        let _ = KillTimer(Some(w.h), FM_TIMER_FILTER);
    }
    let text = crate::files::frame::fm_window_text(w.search).trim().to_string();
    apply(w, &text);
}

/// Terapkan `text` sebagai filter tab aktif.
pub(crate) fn apply(w: &mut FmWin, text: &str) {
    let Some(t) = fm_active(w) else { return };
    if t.searching {
        return; // hasil pencarian mendalam tidak disaring ulang
    }
    let old = get(&t.filter);
    if old == text {
        return;
    }
    set(&t.filter, text);
    install(t);
    let msg = if text.is_empty() { String::new() } else { format!("Filter: \"{text}\" · Enter = cari di subfolder · Esc = hapus") };
    fm_status(w, &msg, false);
}

/// Pasang/lepas filter di ExplorerBrowser tab (IFolderFilterSite) lalu enumerasi ulang tampilan aktif.
fn install(t: &FmTab) {
    let Some(eb) = t.eb.as_ref() else { return };
    // SAFETY: ExplorerBrowser milik tab; objek filter dipegang browser sampai diganti/dilepas.
    unsafe {
        if let Ok(site) = eb.cast::<IFolderFilterSite>() {
            if get(&t.filter).is_empty() {
                let _ = site.SetFilter(None::<&windows::core::IUnknown>);
            } else {
                let f: IFolderFilter = FmFilter { text: t.filter.clone() }.into();
                let _ = site.SetFilter(&f);
            }
        }
        if let Some(sv) = fm_current_view(t) {
            let _ = sv.Refresh();
        }
    }
}

/// Hapus filter tanpa memuat ulang (dipakai sebelum navigasi/pencarian yang memang membuat tampilan baru).
pub(crate) fn clear_silent(t: &FmTab) {
    set(&t.filter, "");
}

pub(crate) fn active(t: &FmTab) -> bool {
    !get(&t.filter).is_empty()
}

