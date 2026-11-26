//! Operasi berkas ala Dolphin (2026-11-26):
//! - Ctrl+D: duplikat pilihan di folder yang sama ("nama - Salinan.ext").
//! - F2 dengan banyak item: ganti nama massal lewat kotak alamat (pola `#` = nomor urut berisi nol).
//! - Ukuran total pilihan (termasuk isi folder) di bilah status, dihitung di thread latar.
//!
//! Semua perubahan berkas lewat IFileOperation, jadi ada dialog progres/konflik Windows dan bisa di-undo (Ctrl+Z).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows::core::{Interface, HSTRING};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::UI::Shell::{
    FileOperation, IFileOperation, IFolderView2, IShellItem, IShellItemArray, FOF_ALLOWUNDO, FOF_NOCONFIRMMKDIR,
    FOF_RENAMEONCOLLISION, SIGDN_FILESYSPATH, SVGIO_FLAG_VIEWORDER, SVGIO_SELECTION, _SVGIO,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SendMessageW, SetWindowTextW, WM_APP};
use windows::Win32::UI::Controls::EM_SETSEL;

use crate::files::app::{fm_active, fm_current_view, fm_status};
use crate::files::state::FmWin;

/// Hasil hitung ukuran pilihan: WPARAM = generasi, LPARAM = Box<SizeMsg>.
pub(crate) const MSG_SELSIZE: u32 = WM_APP + 0x50;

/// Keadaan operasi per jendela.
#[derive(Default)]
pub struct OpsState {
    /// Isian di kotak alamat yang sedang menunggu Enter (ganti nama massal / tag).
    prompt: Option<Prompt>,
    /// Sidik jari pilihan terakhir (agar ukuran tidak dihitung ulang tanpa perubahan).
    sel_key: u64,
    /// (byte, selesai?, berkas, folder) untuk pilihan saat ini.
    pub sel_size: Option<(u64, bool, u64, u64)>,
    /// Rating/tag berkas tunggal yang dipilih (props.rs).
    meta: Option<String>,
    /// (folder, waktu, teks) ruang kosong drive terakhir.
    free: Option<(String, Instant, Option<String>)>,
}

struct SizeMsg {
    bytes: u64,
    done: bool,
    files: u64,
    dirs: u64,
}

/// Isian kotak alamat yang menunggu Enter.
pub(crate) enum Prompt {
    Rename(Vec<PathBuf>),
    Tags(Vec<PathBuf>),
}

static GEN: AtomicU64 = AtomicU64::new(0);

/// Pilihan tampilan aktif dalam urutan tampilan.
fn selection(w: &mut FmWin) -> Option<IShellItemArray> {
    let fv = fm_active(w).and_then(|t| fm_current_view(t)).and_then(|sv| sv.cast::<IFolderView2>().ok())?;
    // SAFETY: tampilan aktif milik thread UI.
    unsafe { fv.Items::<IShellItemArray>(_SVGIO(SVGIO_SELECTION.0 | SVGIO_FLAG_VIEWORDER.0)) }.ok()
}

fn fs_path(it: &IShellItem) -> Option<PathBuf> {
    // SAFETY: string hasil GetDisplayName dibebaskan dengan CoTaskMemFree.
    unsafe {
        let p = it.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.filter(|s| !s.is_empty()).map(PathBuf::from)
    }
}

/// Jalur sistem berkas pilihan (dipakai props.rs / services.rs).
pub(crate) fn selected(w: &mut FmWin) -> Vec<PathBuf> {
    selection_paths(w)
}

/// Jalur sistem berkas semua item pilihan (item non-berkas seperti This PC dilewati).
fn selection_paths(w: &mut FmWin) -> Vec<PathBuf> {
    let Some(arr) = selection(w) else { return Vec::new() };
    // SAFETY: larik milik thread UI.
    let n = unsafe { arr.GetCount() }.unwrap_or(0);
    (0..n).filter_map(|i| unsafe { arr.GetItemAt(i) }.ok()).filter_map(|it| fs_path(&it)).collect()
}

fn item_of(p: &Path) -> Option<IShellItem> {
    // SAFETY: jalur absolut; tanpa konteks bind.
    unsafe { windows::Win32::UI::Shell::SHCreateItemFromParsingName(&HSTRING::from(p.as_os_str()), None) }.ok()
}

/// (nama dasar, ".ext") — folder tidak dipisah ekstensinya.
fn split_name(p: &Path) -> (String, String) {
    let name = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if p.is_dir() {
        return (name, String::new());
    }
    match name.rfind('.') {
        Some(i) if i > 0 => (name[..i].to_string(), name[i..].to_string()),
        _ => (name, String::new()),
    }
}

fn file_op(owner: HWND, flags: u32) -> windows::core::Result<IFileOperation> {
    // SAFETY: COM STA di thread UI.
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOwnerWindow(owner)?;
        op.SetOperationFlags(FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR | windows::Win32::UI::Shell::FILEOPERATION_FLAGS(flags))?;
        Ok(op)
    }
}

/// Ctrl+D: salinan tiap item pilihan di sebelahnya.
pub(crate) fn duplicate(w: &mut FmWin) {
    let paths = selection_paths(w);
    if paths.is_empty() {
        fm_status(w, "Pilih berkas atau folder untuk diduplikat", true);
        return;
    }
    let res = (|| -> windows::core::Result<()> {
        let op = file_op(w.h, FOF_RENAMEONCOLLISION.0)?;
        for p in &paths {
            let (Some(dir), Some(item)) = (p.parent(), item_of(p)) else { continue };
            let Some(dest) = item_of(dir) else { continue };
            let (stem, ext) = split_name(p);
            let mut name = format!("{stem} - Salinan{ext}");
            let mut k = 2;
            while dir.join(&name).exists() {
                name = format!("{stem} - Salinan ({k}){ext}");
                k += 1;
            }
            // SAFETY: item dan folder tujuan valid; nama disalin oleh IFileOperation.
            unsafe { op.CopyItem(&item, &dest, &HSTRING::from(name.as_str()), None)? };
        }
        // SAFETY: operasi milik thread UI.
        unsafe { op.PerformOperations() }
    })();
    if let Some(t) = fm_active(w) {
        crate::files::app::fm_focus_view(t);
    }
    match res {
        Ok(()) => fm_status(w, &format!("{} item diduplikat", paths.len()), false),
        Err(e) => fm_status(w, &format!("Gagal menduplikat: {}", e.message()), true),
    }
}

/// F2 saat lebih dari satu item terpilih: buka isian pola di kotak alamat. `false` = biarkan F2 biasa.
pub(crate) fn rename_begin(w: &mut FmWin) -> bool {
    if w.n_sel < 2 {
        return false;
    }
    let paths = selection_paths(w);
    if paths.len() < 2 {
        return false;
    }
    let digits = paths.len().to_string().len();
    let pattern = format!("{} {}", split_name(&paths[0]).0, "#".repeat(digits));
    let n = paths.len();
    prompt_begin(w, Prompt::Rename(paths), &pattern);
    fm_status(w, &format!("Ganti nama {n} item · # = nomor urut · Enter terapkan · Esc batal"), false);
    true
}

/// Pakai kotak alamat sebagai isian `text` (terpilih semua) untuk `p`.
pub(crate) fn prompt_begin(w: &mut FmWin, p: Prompt, text: &str) {
    w.ops.prompt = Some(p);
    crate::files::chrome::addr_edit(w, true);
    let t = crate::wide::to_wide_z(text);
    // SAFETY: kotak alamat milik jendela ini.
    unsafe {
        let _ = SetWindowTextW(w.addr, crate::wide::pcw(&t));
        let _ = SendMessageW(w.addr, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
    }
}

pub(crate) fn rename_pending(w: &FmWin) -> bool {
    w.ops.prompt.is_some()
}

/// Esc / kotak alamat kehilangan fokus.
pub(crate) fn rename_cancel(w: &mut FmWin) {
    if w.ops.prompt.take().is_some() {
        fm_status(w, "", false);
    }
}

/// Nama ke-`i` (mulai 1) dari pola: deret `#` diganti nomor berisi nol; tanpa `#` nomor ditambahkan di akhir.
pub(crate) fn expand(pattern: &str, i: usize) -> String {
    let Some(start) = pattern.find('#') else { return format!("{pattern} {i}") };
    let len = pattern[start..].chars().take_while(|&c| c == '#').count();
    format!("{}{:0len$}{}", &pattern[..start], i, &pattern[start + len..])
}

/// Enter di kotak alamat saat ganti nama massal.
pub(crate) fn rename_apply(w: &mut FmWin, pattern: &str) {
    let paths = match w.ops.prompt.take() {
        Some(Prompt::Rename(p)) => p,
        Some(Prompt::Tags(p)) => return crate::files::props::tags_apply(w, p, pattern),
        None => return,
    };
    let pattern = pattern.trim();
    if pattern.is_empty() || pattern.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
        fm_status(w, "Pola nama tidak valid", true);
        return;
    }
    let res = (|| -> windows::core::Result<()> {
        let op = file_op(w.h, 0)?;
        for (i, p) in paths.iter().enumerate() {
            let Some(item) = item_of(p) else { continue };
            let name = format!("{}{}", expand(pattern, i + 1), split_name(p).1);
            // SAFETY: item valid; nama disalin oleh IFileOperation.
            unsafe { op.RenameItem(&item, &HSTRING::from(name.as_str()), None)? };
        }
        // SAFETY: operasi milik thread UI.
        unsafe { op.PerformOperations() }
    })();
    match res {
        Ok(()) => fm_status(w, &format!("{} item diganti nama", paths.len()), false),
        Err(e) => fm_status(w, &format!("Gagal mengganti nama: {}", e.message()), true),
    }
}

/// Jalankan kata kerja shell (`pintohome`, ...) pada `target`; false bila kata kerja tidak tersedia.
fn invoke_verb(owner: HWND, target: &str, verb: &str) -> bool {
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_INVOKEIDLIST, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
    let (f, v) = (HSTRING::from(target), HSTRING::from(verb));
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_INVOKEIDLIST | SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        hwnd: owner,
        lpVerb: windows::core::PCWSTR(v.as_ptr()),
        lpFile: windows::core::PCWSTR(f.as_ptr()),
        nShow: 1,
        ..Default::default()
    };
    // SAFETY: string hidup selama pemanggilan.
    unsafe { ShellExecuteExW(&mut sei) }.is_ok()
}

/// Folder tersemat di Akses cepat (`System.Home.IsPinned`), sebagai jalur parsing tanpa `\` akhir.
fn pinned_folders() -> Vec<String> {
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
    use windows::Win32::UI::Shell::{
        IEnumIDList, IShellFolder, IShellItem2, SHCreateItemWithParent, BHID_SFObject, SHCONTF_FOLDERS, SHGDN_FORPARSING,
    };
    let mut out = Vec::new();
    // SAFETY: COM STA di thread UI; PIDL anak dibebaskan dengan CoTaskMemFree, STRRET lewat StrRetToStrW.
    unsafe {
        let mut key = PROPERTYKEY::default();
        if PSGetPropertyKeyFromName(&HSTRING::from("System.Home.IsPinned"), &mut key).is_err() {
            return out;
        }
        let Ok(qa) = windows::Win32::UI::Shell::SHCreateItemFromParsingName::<_, _, IShellItem>(
            &HSTRING::from("shell:::{679f85cb-0220-4080-b29b-5540cc05aab6}"),
            None,
        ) else {
            return out;
        };
        // Hanya folder: enumerasi bawaan Akses cepat Windows 11 berisi berkas terbaru.
        let Ok(sf) = qa.BindToHandler::<_, IShellFolder>(None, &BHID_SFObject) else { return out };
        let mut en: Option<IEnumIDList> = None;
        if sf.EnumObjects(HWND::default(), SHCONTF_FOLDERS.0 as u32, &mut en).is_err() {
            return out;
        }
        let Some(en) = en else { return out };
        loop {
            let mut it = [std::ptr::null_mut()];
            let mut got = 0u32;
            if en.Next(&mut it, Some(&mut got)).is_err() || got == 0 || it[0].is_null() {
                break;
            }
            let pinned = SHCreateItemWithParent::<_, IShellItem2>(None, &sf, it[0])
                .and_then(|i| i.GetBool(&key))
                .map(|b| b.as_bool())
                .unwrap_or(false);
            let mut sr = windows::Win32::UI::Shell::Common::STRRET::default();
            if pinned && sf.GetDisplayNameOf(it[0], SHGDN_FORPARSING, &mut sr).is_ok() {
                let mut p = windows::core::PWSTR::null();
                if windows::Win32::UI::Shell::StrRetToStrW(&mut sr, Some(it[0]), &mut p).is_ok() && !p.is_null() {
                    out.push(p.to_string().unwrap_or_default().trim_end_matches('\\').to_string());
                    CoTaskMemFree(Some(p.0 as *const _));
                }
            }
            CoTaskMemFree(Some(it[0] as *const _));
        }
    }
    out
}

fn is_pinned(list: &[String], t: &str) -> bool {
    list.iter().any(|q| q.eq_ignore_ascii_case(t.trim_end_matches('\\')))
}

/// Ctrl+B: sematkan folder ke Akses cepat (tampil di pohon navigasi, seperti Places Dolphin), atau lepas bila
/// sudah tersemat. Sasaran: folder yang dipilih, atau folder saat ini bila tidak ada folder terpilih.
pub(crate) fn toggle_pin(w: &mut FmWin) {
    let mut targets: Vec<String> =
        selection_paths(w).into_iter().filter(|p| p.is_dir()).map(|p| p.to_string_lossy().into_owned()).collect();
    if targets.is_empty() {
        if let Some(p) = crate::files::bar::fm_tab_path(w, w.tabs.active) {
            targets.push(p);
        }
    }
    let before = pinned_folders();
    for t in &targets {
        // Windows 11 tidak mengenal `unpinfromhome` lewat ShellExecute dan `pintohome` di sana bolak-balik;
        // keadaan akhir dibaca ulang di bawah, jadi pesan selalu sesuai kenyataan.
        if !(is_pinned(&before, t) && invoke_verb(w.h, t, "unpinfromhome")) {
            let _ = invoke_verb(w.h, t, "pintohome");
        }
    }
    let after = pinned_folders();
    let (mut pinned, mut unpinned) = (0, 0);
    for t in &targets {
        match (is_pinned(&before, t), is_pinned(&after, t)) {
            (false, true) => pinned += 1,
            (true, false) => unpinned += 1,
            _ => {}
        }
    }
    let msg = match (pinned, unpinned) {
        (0, 0) => {
            fm_status(w, "Folder ini tidak dapat disematkan ke Akses cepat", true);
            return;
        }
        (p, 0) => format!("{p} folder disematkan ke Akses cepat · Ctrl+B lagi untuk melepas"),
        (0, u) => format!("{u} folder dilepas dari Akses cepat"),
        (p, u) => format!("{p} folder disematkan, {u} dilepas"),
    };
    fm_status(w, &msg, false);
}
/// Ctrl+A pilih semua; Ctrl+Shift+A balik pilihan (Dolphin).
pub(crate) fn select_all(w: &mut FmWin, invert: bool) {
    use windows::Win32::UI::Shell::{IFolderView, SVGIO_ALLVIEW, SVSI_DESELECT, SVSI_SELECT};
    let Some(fv) = fm_active(w).and_then(|t| fm_current_view(t)).and_then(|sv| sv.cast::<IFolderView2>().ok()) else {
        return;
    };
    let fv1: IFolderView = fv.clone().into();
    // SAFETY: tampilan aktif milik thread UI.
    unsafe {
        let n = fv1.ItemCount(SVGIO_ALLVIEW).unwrap_or(0).max(0) as usize;
        let mut sel = vec![false; n];
        if invert {
            let mut i = -1;
            while let Ok(k) = fv.GetSelectedItem(i + 1) {
                if k < 0 || k as usize >= n || k <= i {
                    break;
                }
                sel[k as usize] = true;
                i = k;
            }
        }
        for (i, s) in sel.iter().enumerate() {
            let on = !*s;
            let _ = fv1.SelectItem(i as i32, if on { SVSI_SELECT.0 as u32 } else { SVSI_DESELECT.0 as u32 });
        }
    }
}

/// Ctrl+H: tampilkan/sembunyikan berkas tersembunyi (pengaturan Windows yang sama dengan Explorer
/// Tampilan > Tampilkan > Item tersembunyi), lalu segarkan semua tab.
pub(crate) fn toggle_hidden(w: &mut FmWin) {
    use windows::Win32::UI::Shell::{SHGetSetSettings, SHELLSTATEA, SSF_SHOWALLOBJECTS};
    let mut ss = SHELLSTATEA::default();
    // SAFETY: struktur lokal; hanya bit fShowAllObjects (bit 0) yang dibaca/ditulis.
    let on = unsafe {
        SHGetSetSettings(Some(&mut ss), SSF_SHOWALLOBJECTS, false);
        let on = ss._bitfield1 & 1 == 0;
        ss._bitfield1 = (ss._bitfield1 & !1) | on as i32;
        SHGetSetSettings(Some(&mut ss), SSF_SHOWALLOBJECTS, true);
        on
    };
    for t in w.tab.iter() {
        if let Some(sv) = fm_current_view(t) {
            // SAFETY: tampilan milik thread UI.
            let _ = unsafe { sv.Refresh() };
        }
    }
    fm_status(w, if on { "Berkas tersembunyi ditampilkan · Ctrl+H sembunyikan" } else { "Berkas tersembunyi disembunyikan" }, false);
}

/// Ruang kosong drive folder aktif ("120 GB bebas"), di-cache per folder selama 5 detik.
pub(crate) fn free_label(w: &mut FmWin) -> Option<String> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let path = crate::files::bar::fm_tab_path(w, w.tabs.active)?;
    if let Some((p, at, s)) = &w.ops.free {
        if *p == path && at.elapsed() < Duration::from_secs(5) {
            return s.clone();
        }
    }
    let mut free = 0u64;
    let is_fs = path.len() >= 2 && (path.as_bytes()[1] == b':' || path.starts_with("\\\\"));
    // SAFETY: jalur NUL-terminated lokal.
    let ok = is_fs && unsafe { GetDiskFreeSpaceExW(&HSTRING::from(path.as_str()), Some(&mut free), None, None) }.is_ok();
    let s = ok.then(|| format!("{} bebas", fmt_size(free)));
    w.ops.free = Some((path, Instant::now(), s.clone()));
    s
}

// ---- ukuran pilihan ----

/// Dipanggil setelah status pilihan disegarkan: hitung ulang ukuran bila pilihan berubah.
pub(crate) fn sel_changed(w: &mut FmWin) {
    let paths = if w.n_sel > 0 { selection_paths(w) } else { Vec::new() };
    let mut hs = DefaultHasher::new();
    paths.hash(&mut hs);
    let key = hs.finish();
    if key == w.ops.sel_key {
        return;
    }
    w.ops.sel_key = key;
    w.ops.sel_size = None;
    w.ops.meta = if paths.len() == 1 { crate::files::props::meta_label(&paths[0]) } else { None };
    let gen = GEN.fetch_add(1, Ordering::Relaxed) + 1;
    if paths.is_empty() {
        return;
    }
    let h = w.h.0 as isize;
    std::thread::spawn(move || measure(h, gen, paths));
}

fn post(h: isize, gen: u64, bytes: u64, done: bool, files: u64, dirs: u64) {
    let m = Box::into_raw(Box::new(SizeMsg { bytes, done, files, dirs }));
    // SAFETY: penerima (on_msg) mengambil alih Box; bila gagal dikirim, Box dibebaskan di sini.
    unsafe {
        if PostMessageW(Some(HWND(h as *mut _)), MSG_SELSIZE, WPARAM(gen as usize), LPARAM(m as isize)).is_err() {
            drop(Box::from_raw(m));
        }
    }
}

/// Thread latar: jumlahkan ukuran berkas; tautan simbolik/junction tidak diikuti. Berhenti bila pilihan berganti.
fn measure(h: isize, gen: u64, paths: Vec<PathBuf>) {
    let mut total = 0u64;
    let (mut files, mut dirs) = (0u64, 0u64);
    let mut stack: Vec<PathBuf> = Vec::new();
    let mut any_dir = false;
    for p in paths {
        match std::fs::symlink_metadata(&p) {
            Ok(m) if m.is_dir() => {
                any_dir = true;
                stack.push(p);
            }
            Ok(m) => total += m.len(),
            Err(_) => {}
        }
    }
    let mut last = Instant::now();
    while let Some(dir) = stack.pop() {
        if GEN.load(Ordering::Relaxed) != gen {
            return;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                dirs += 1;
                stack.push(e.path());
            } else if let Ok(m) = e.metadata() {
                files += 1;
                total += m.len();
            }
        }
        if last.elapsed() > Duration::from_millis(400) {
            last = Instant::now();
            post(h, gen, total, false, files, dirs);
        }
    }
    // Ringkasan isi hanya bermakna bila ada folder yang dipilih.
    let (f, d) = if any_dir { (files, dirs) } else { (u64::MAX, 0) };
    post(h, gen, total, true, f, d);
}

/// MSG_SELSIZE di jendela frame.
pub(crate) fn on_msg(w: &mut FmWin, wp: WPARAM, lp: LPARAM) {
    if lp.0 == 0 {
        return;
    }
    // SAFETY: pengirim (post) menyerahkan Box<SizeMsg>.
    let m = unsafe { Box::from_raw(lp.0 as *mut SizeMsg) };
    if wp.0 as u64 != GEN.load(Ordering::Relaxed) {
        return;
    }
    w.ops.sel_size = Some((m.bytes, m.done, m.files, m.dirs));
    // SAFETY: jendela milik thread ini.
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(w.h), None, false);
    }
}

/// MSG_SELSIZE tanpa jendela: bebaskan muatan.
pub(crate) fn drop_msg(lp: LPARAM) {
    if lp.0 != 0 {
        // SAFETY: muatan Box<SizeMsg> dari `post`.
        drop(unsafe { Box::from_raw(lp.0 as *mut SizeMsg) });
    }
}

/// "12,4 MB" (satuan 1024, seperti Explorer).
pub(crate) fn fmt_size(b: u64) -> String {
    const U: [&str; 5] = ["byte", "KB", "MB", "GB", "TB"];
    if b < 1024 {
        return format!("{b} byte");
    }
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    let s = if v < 10.0 { format!("{v:.2}") } else if v < 100.0 { format!("{v:.1}") } else { format!("{v:.0}") };
    format!("{} {}", s.replace('.', ","), U[i])
}

/// Teks tambahan bilah status untuk pilihan.
pub(crate) fn sel_label(w: &FmWin) -> Option<String> {
    let meta = w.ops.meta.clone();
    let Some((b, done, files, dirs)) = w.ops.sel_size else { return meta };
    let mut s = if done { fmt_size(b) } else { format!("{}…", fmt_size(b)) };
    // Ringkasan isi folder (Dolphin: panel informasi): berkas dan subfolder di dalam pilihan.
    if done && files != u64::MAX {
        s.push_str(&format!("  ·  isi: {files} berkas, {dirs} folder"));
    }
    if let Some(m) = meta {
        s.push_str("  ·  ");
        s.push_str(&m);
    }
    Some(s)
}

/// Paksa baca ulang rating/tag pilihan (setelah props.rs menulis).
pub(crate) fn meta_invalidate(w: &mut FmWin) {
    w.ops.sel_key = 0;
    sel_changed(w);
}
