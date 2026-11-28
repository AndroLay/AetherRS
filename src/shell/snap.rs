//! Sumber: w12snap.inc:1-148 (Win+panah snap dan menu tata letak Win+Z, hanya mode shell).
//! Status: kode lengkap; cargo check lib+bins lolos 2026-11-14; belum diuji runtime. Aturan keadaan dan rect ada di tasks_logic.rs (w12_snap_next, w12_snap_rect).

use super::prelude::*;
use std::ffi::c_void;
use std::mem::size_of;

// Dwm tidak diekspor prelude; harus di-use eksplisit.
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};

/// Jumlah catatan jendela maksimum (`W12SNAP_MAX_SLOTS`).
const SNAP_MAX_SLOTS: usize = 32;

/// Status per jendela (`W12SnapSlot`): keadaan terakhir yang diterapkan, dan rect pulih yang dicatat
/// saat jendela keluar dari RESTORED.
#[derive(Clone, Copy)]
struct SnapSlot {
    hwnd: HWND,
    state: i32,
    has_restore: bool,
    restore: RECT,
    /// Area snap terakhir (fraksi area kerja kiri, atas, kanan, bawah); None = tidak di-snap. Untuk grup snap.
    frac: Option<[f32; 4]>,
    /// Urutan snap (makin besar = makin baru).
    seq: u64,
}

static SNAP_SLOTS: SyncCell<RefCell<Vec<SnapSlot>>> = SyncCell::new(RefCell::new(Vec::new()));
static SNAP_SEQ: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));

/// Catat keadaan dan area snap `h` (dipakai grup snap Alt+Tab).
fn snap_set(h: HWND, state: i32, frac: Option<[f32; 4]>) {
    let seq = SNAP_SEQ.get() + 1;
    SNAP_SEQ.set(seq);
    snap_with(h, |sl| {
        sl.state = state;
        sl.frac = frac;
        sl.seq = seq;
    });
}

/// Tata letak snap baku (fraksi area kerja: kiri, atas, kanan, bawah): setengah kiri/kanan/atas/bawah,
/// empat kuadran, tiga sepertiga, dan dua pertiga kiri/kanan. Sama dengan Windows 11 dan menu Win+Z.
const SNAP_STD_FRACS: [[f32; 4]; 13] = [
    [0.0, 0.0, 0.5, 1.0],
    [0.5, 0.0, 1.0, 1.0],
    [0.0, 0.0, 1.0, 0.5],
    [0.0, 0.5, 1.0, 1.0],
    [0.0, 0.0, 0.5, 0.5],
    [0.5, 0.0, 1.0, 0.5],
    [0.0, 0.5, 0.5, 1.0],
    [0.5, 0.5, 1.0, 1.0],
    [0.0, 0.0, 1.0 / 3.0, 1.0],
    [1.0 / 3.0, 0.0, 2.0 / 3.0, 1.0],
    [2.0 / 3.0, 0.0, 1.0, 1.0],
    [0.0, 0.0, 2.0 / 3.0, 1.0],
    [1.0 / 3.0, 0.0, 1.0, 1.0],
];

/// Toleransi (px fisik) antara bingkai nyata dan area snap yang diharapkan.
const SNAP_MATCH_TOL: f32 = 16.0;

/// Apakah bingkai terlihat `fr` cocok dengan fraksi `f` dari area kerja `work`.
fn frac_matches(work: &RECT, fr: &RECT, f: &[f32; 4]) -> bool {
    let ww = (work.right - work.left) as f32;
    let hh = (work.bottom - work.top) as f32;
    let exp = [
        work.left as f32 + ww * f[0],
        work.top as f32 + hh * f[1],
        work.left as f32 + ww * f[2],
        work.top as f32 + hh * f[3],
    ];
    let got = [fr.left as f32, fr.top as f32, fr.right as f32, fr.bottom as f32];
    exp.iter().zip(got.iter()).all(|(a, b)| (a - b).abs() <= SNAP_MATCH_TOL)
}

/// Grup snap (seperti Windows 11): jendela yang di-snap berdampingan di satu monitor, tidak saling tumpang
/// tindih, masih di posisi snap-nya, dan tidak diminimalkan. Tiap grup 2–4 jendela, terbaru dulu.
/// Fraksi area relatif terhadap area kerja monitor.
///
/// 2026-11-23: `zorder` = jendela kartu Alt+Tab (urutan Z, terdepan dulu). Selain jendela yang di-snap lewat
/// AetherRS (Win+panah, Win+Z), jendela yang posisinya cocok dengan tata letak snap baku juga dihitung, sehingga
/// snap bawaan Windows (Snap Assist, seret ke tepi, menu tombol maksimalkan) ikut tergabung. Sebelumnya hanya
/// catatan AetherRS yang dipakai, sehingga grup sering hanya berisi satu jendela dan tidak terbentuk.
pub fn snap_groups(zorder: &[HWND]) -> Vec<Vec<(HWND, [f32; 4])>> {
    snap_prune();
    // (hwnd, fraksi, seq, monitor, peringkat Z)
    let mut cands: Vec<(HWND, [f32; 4], u64, isize, usize)> = Vec::new();
    let slots: Vec<SnapSlot> = SNAP_SLOTS.borrow().clone();
    let mut hs: Vec<HWND> = zorder.to_vec();
    for sl in &slots {
        if sl.frac.is_some() && !hs.contains(&sl.hwnd) {
            hs.push(sl.hwnd);
        }
    }
    for (rank, &h) in hs.iter().enumerate() {
        if !unsafe { IsWindowVisible(h) }.as_bool() || is_iconic(h) || is_zoomed(h) {
            continue;
        }
        let Some((work, _wr, fr)) = monitor_and_frame(h) else { continue };
        let rec = slots.iter().find(|sl| sl.hwnd == h).and_then(|sl| sl.frac.map(|f| (f, sl.seq)));
        // Catatan AetherRS didahulukan bila posisinya masih cocok; selain itu cocokkan ke tata letak baku.
        let (f, seq) = match rec {
            Some((f, seq)) if frac_matches(&work, &fr, &f) => (f, seq),
            _ => match SNAP_STD_FRACS.iter().find(|f| frac_matches(&work, &fr, f)) {
                Some(f) => (*f, 0),
                None => continue,
            },
        };
        let mon = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) }.0 as isize;
        cands.push((h, f, seq, mon, rank));
    }
    // Snap AetherRS terbaru dulu, lalu urutan Z (jendela yang lebih depan dulu).
    cands.sort_by(|a, b| b.2.cmp(&a.2).then(a.4.cmp(&b.4)));
    let overlap = |a: &[f32; 4], b: &[f32; 4]| a[0] < b[2] - 0.01 && b[0] < a[2] - 0.01 && a[1] < b[3] - 0.01 && b[1] < a[3] - 0.01;
    let mut used = vec![false; cands.len()];
    let mut out = Vec::new();
    for i in 0..cands.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let mut g = vec![(cands[i].0, cands[i].1)];
        for j in (i + 1)..cands.len() {
            if used[j] || cands[j].3 != cands[i].3 || g.len() >= 4 {
                continue;
            }
            if g.iter().all(|(_, f)| !overlap(f, &cands[j].1)) {
                used[j] = true;
                g.push((cands[j].0, cands[j].1));
            }
        }
        if g.len() >= 2 {
            out.push(g);
        }
    }
    out
}

/// Item menu tata letak (`kItems` di SnapLayoutMenu). Id 0 adalah pemisah.
const SNAP_MENU: &[(i32, &str)] = &[
    (SNL_LEFT, "&1  Setengah kiri"),
    (SNL_RIGHT, "&2  Setengah kanan"),
    (SNL_TOP, "&3  Setengah atas"),
    (SNL_BOTTOM, "&4  Setengah bawah"),
    (0, ""),
    (SNL_TL, "&5  Kiri atas"),
    (SNL_TR, "&6  Kanan atas"),
    (SNL_BL, "&7  Kiri bawah"),
    (SNL_BR, "&8  Kanan bawah"),
    (0, ""),
    (SNL_L3, "&Q  Sepertiga kiri"),
    (SNL_C3, "&W  Sepertiga tengah"),
    (SNL_R3, "&E  Sepertiga kanan"),
    (SNL_L23, "&A  Dua pertiga kiri"),
    (SNL_R23, "&S  Dua pertiga kanan"),
    (0, ""),
    (SNL_MAX, "&M  Maksimalkan"),
];

/// Indeks catatan `h`. Bila belum ada, buat catatan baru (RESTORED). Bila penuh, buang yang paling lama.
fn slot_index(slots: &mut Vec<SnapSlot>, h: HWND) -> usize {
    if let Some(i) = slots.iter().position(|sl| sl.hwnd == h) {
        return i;
    }
    if slots.len() == SNAP_MAX_SLOTS {
        slots.remove(0);
    }
    slots.push(SnapSlot {
        hwnd: h,
        state: W12SN_RESTORED,
        has_restore: false,
        restore: RECT::default(),
        frac: None,
        seq: 0,
    });
    slots.len() - 1
}

/// Baca atau ubah catatan `h`. Borrow hanya dipegang di dalam fungsi ini, tidak melewati panggilan Win32.
fn snap_with<R>(h: HWND, f: impl FnOnce(&mut SnapSlot) -> R) -> R {
    let mut slots = SNAP_SLOTS.borrow_mut();
    let i = slot_index(&mut slots, h);
    f(&mut slots[i])
}

/// Buang catatan jendela yang sudah tidak ada, supaya catatan lama tidak dipakai HWND baru yang sama (`SnapPrune`).
fn snap_prune() {
    SNAP_SLOTS
        .borrow_mut()
        .retain(|sl| unsafe { IsWindow(Some(sl.hwnd)) }.as_bool());
}

fn is_iconic(w: HWND) -> bool {
    unsafe { IsIconic(w) }.as_bool()
}

fn is_zoomed(w: HWND) -> bool {
    unsafe { IsZoomed(w) }.as_bool()
}

/// Area kerja monitor `w`, `GetWindowRect`, dan bingkai tak terlihat (`DWMWA_EXTENDED_FRAME_BOUNDS`).
/// Mengembalikan `None` bila info monitor tidak terbaca. Bila atribut DWM gagal, bingkai = `GetWindowRect`.
fn monitor_and_frame(w: HWND) -> Option<(RECT, RECT, RECT)> {
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let hm = unsafe { MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST) };
    if !unsafe { GetMonitorInfoW(hm, &mut mi) }.as_bool() {
        return None;
    }
    let mut wr = RECT::default();
    let mut fr = RECT::default();
    unsafe {
        let _ = GetWindowRect(w, &mut wr);
        if DwmGetWindowAttribute(
            w,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut fr as *mut RECT as *mut c_void,
            size_of::<RECT>() as u32,
        )
        .is_err()
        {
            fr = wr;
        }
    }
    Some((mi.rcWork, wr, fr))
}

/// LEFT/RIGHT: area kerja monitor jendela, dikoreksi bingkai tak terlihat (`SnapPlace`).
fn snap_place(w: HWND, state: i32) {
    let (work, wr, fr) = match monitor_and_frame(w) {
        Some(v) => v,
        None => return,
    };
    let wk = W12RectI {
        l: work.left,
        t: work.top,
        r: work.right,
        b: work.bottom,
    };
    let inset = W12RectI {
        l: fr.left - wr.left,
        t: fr.top - wr.top,
        r: wr.right - fr.right,
        b: wr.bottom - fr.bottom,
    };
    let rc = w12_snap_rect(wk, state, inset);
    unsafe {
        let _ = SetWindowPos(
            w,
            None,
            rc.l,
            rc.t,
            rc.r - rc.l,
            rc.b - rc.t,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Hitung grid untuk `n` jendela: kolom = ceil(sqrt(n)), baris = ceil(n / kolom).
/// Baris terakhir yang kurang terisi dibagi rata selebar layar agar tidak ada lubang.
/// Hasil: fraksi area kerja (kiri, atas, kanan, bawah) per jendela, urut kiri-atas ke kanan-bawah.
fn grid_fracs(n: usize) -> Vec<[f32; 4]> {
    if n == 0 {
        return Vec::new();
    }
    let cols = (n as f32).sqrt().ceil() as usize;
    let rows = n.div_ceil(cols);
    let mut out = Vec::with_capacity(n);
    for r in 0..rows {
        let in_row = if r + 1 == rows { n - cols * (rows - 1) } else { cols };
        let (t, b) = (r as f32 / rows as f32, (r + 1) as f32 / rows as f32);
        for c in 0..in_row {
            out.push([c as f32 / in_row as f32, t, (c + 1) as f32 / in_row as f32, b]);
        }
    }
    out
}

/// Tata semua jendela (Win+Alt+T): jendela tugas yang terlihat di monitor jendela depan disusun berdampingan
/// dalam grid (maks. 16). Jendela terdepan mendapat petak kiri atas. Petak dicatat sebagai area snap sehingga
/// jendela yang ditata ikut terbaca sebagai grup snap di Alt+Tab.
pub fn tile_all_windows() {
    let fg = unsafe { GetForegroundWindow() };
    let mon = unsafe { MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY) };
    // Urutan Z dari depan ke belakang.
    let mut wins: Vec<HWND> = Vec::new();
    let mut h = unsafe { GetTopWindow(None) }.unwrap_or_default();
    while !h.0.is_null() && wins.len() < 16 {
        let ok = unsafe { IsWindowVisible(h) }.as_bool()
            && !is_iconic(h)
            && is_task_window(h)
            && unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) } == mon;
        if ok {
            wins.push(h);
        }
        h = unsafe { GetWindow(h, GW_HWNDNEXT) }.unwrap_or_default();
    }
    if wins.is_empty() {
        return;
    }
    let fracs = grid_fracs(wins.len());
    let gap = tile_margin().max(0) as f32;
    for (&w, f) in wins.iter().zip(fracs.iter()) {
        if is_zoomed(w) {
            unsafe {
                let _ = ShowWindow(w, SW_RESTORE);
            }
        }
        let Some((work, wr, fr)) = monitor_and_frame(w) else { continue };
        let saved = snap_with(w, |sl| sl.state);
        if saved == W12SN_RESTORED {
            snap_with(w, |sl| {
                sl.restore = wr;
                sl.has_restore = true;
            });
        }
        let ww = (work.right - work.left) as f32;
        let hh = (work.bottom - work.top) as f32;
        // Bingkai terlihat yang diinginkan, dengan setengah celah di tiap sisi dalam dan celah penuh di tepi layar.
        let half = gap / 2.0;
        let edge = |v: f32, lo: bool| if (lo && v <= 0.0) || (!lo && v >= 1.0) { gap } else { half };
        let l = work.left as f32 + ww * f[0] + edge(f[0], true);
        let t = work.top as f32 + hh * f[1] + edge(f[1], true);
        let r = work.left as f32 + ww * f[2] - edge(f[2], false);
        let b = work.top as f32 + hh * f[3] - edge(f[3], false);
        // Tambahkan bingkai tak terlihat supaya bingkai yang tampak pas di petaknya.
        let (il, it) = (fr.left - wr.left, fr.top - wr.top);
        let (ir, ib) = (wr.right - fr.right, wr.bottom - fr.bottom);
        let x = l as i32 - il;
        let y = t as i32 - it;
        let cx = (r - l) as i32 + il + ir;
        let cy = (b - t) as i32 + it + ib;
        unsafe {
            let _ = SetWindowPos(w, None, x, y, cx, cy, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        snap_set(w, saved, Some(*f));
    }
    log(&format!("tata jendela: {} jendela disusun dalam grid", wins.len()));
}

/// Win+panah (mode shell): ← → ↑ ↓ mengubah keadaan jendela depan menurut tabel `w12_snap_next` (`SnapKey`).
pub fn snap_key(vk: i32) {
    let w = unsafe { GetForegroundWindow() };
    if w.0.is_null() || !is_task_window(w) {
        return;
    }
    let key = if vk == VK_LEFT.0 as i32 {
        W12SK_LEFT
    } else if vk == VK_RIGHT.0 as i32 {
        W12SK_RIGHT
    } else if vk == VK_UP.0 as i32 {
        W12SK_UP
    } else {
        W12SK_DOWN
    };
    snap_prune();
    let saved_state = snap_with(w, |sl| sl.state);
    // Keadaan nyata didahulukan: maksimal/minimal yang berasal dari luar (judul, taskbar) ikut terbaca.
    let mut cur = saved_state;
    if is_iconic(w) {
        cur = W12SN_MIN;
    } else if is_zoomed(w) {
        cur = W12SN_MAX;
    } else if cur == W12SN_MAX || cur == W12SN_MIN {
        cur = W12SN_RESTORED;
    }
    let next = w12_snap_next(cur, key);
    if cur == W12SN_RESTORED && next != W12SN_RESTORED {
        // catat rect pulih sebelum meninggalkan keadaan biasa
        let mut rc = RECT::default();
        unsafe {
            let _ = GetWindowRect(w, &mut rc);
        }
        snap_with(w, |sl| {
            sl.restore = rc;
            sl.has_restore = true;
        });
    }
    if next == W12SN_MAX {
        unsafe {
            let _ = ShowWindow(w, SW_MAXIMIZE);
        }
    } else if next == W12SN_MIN {
        unsafe {
            let _ = ShowWindow(w, SW_MINIMIZE);
        }
    } else {
        if is_iconic(w) || is_zoomed(w) {
            unsafe {
                let _ = ShowWindow(w, SW_RESTORE);
            }
        }
        if next == W12SN_RESTORED {
            let (had_restore, r) = snap_with(w, |sl| (sl.has_restore, sl.restore));
            if had_restore {
                unsafe {
                    let _ = SetWindowPos(
                        w,
                        None,
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                snap_with(w, |sl| sl.has_restore = false);
            }
        } else {
            snap_place(w, next);
        }
    }
    snap_set(w, next, w12_snap_frac(next));
}

/// Tata letak snap (`SnapLayout`). Fraksi per enam area kerja, urutan sama dengan SNL_LEFT..SNL_R23.
pub fn snap_layout(w: HWND, layout: i32) {
    const K: [[i32; 4]; 13] = [
        [0, 0, 3, 6],
        [3, 0, 6, 6],
        [0, 0, 6, 3],
        [0, 3, 6, 6],
        [0, 0, 3, 3],
        [3, 0, 6, 3],
        [0, 3, 3, 6],
        [3, 3, 6, 6],
        [0, 0, 2, 6],
        [2, 0, 4, 6],
        [4, 0, 6, 6],
        [0, 0, 4, 6],
        [2, 0, 6, 6],
    ];
    if w.0.is_null() || !is_task_window(w) || !(SNL_LEFT..=SNL_MAX).contains(&layout) {
        return;
    }
    snap_prune();
    if layout == SNL_MAX {
        unsafe {
            let _ = ShowWindow(w, SW_MAXIMIZE);
        }
        snap_set(w, W12SN_MAX, None);
        return;
    }
    if is_iconic(w) || is_zoomed(w) {
        unsafe {
            let _ = ShowWindow(w, SW_RESTORE);
        }
    }
    let (state, has_restore) = snap_with(w, |sl| (sl.state, sl.has_restore));
    if state == W12SN_RESTORED || !has_restore {
        // rect pulih untuk Win+↓
        let mut rc = RECT::default();
        unsafe {
            let _ = GetWindowRect(w, &mut rc);
        }
        snap_with(w, |sl| {
            sl.restore = rc;
            sl.has_restore = true;
        });
    }
    let (work, wr, fr) = match monitor_and_frame(w) {
        Some(v) => v,
        None => return,
    };
    let f = K[(layout - SNL_LEFT) as usize];
    let ww = work.right - work.left;
    let hh = work.bottom - work.top;
    let mut rc = RECT {
        left: work.left + ww * f[0] / 6,
        top: work.top + hh * f[1] / 6,
        right: work.left + ww * f[2] / 6,
        bottom: work.top + hh * f[3] / 6,
    };
    rc.left -= fr.left - wr.left;
    rc.top -= fr.top - wr.top;
    rc.right += wr.right - fr.right;
    rc.bottom += wr.bottom - fr.bottom;
    unsafe {
        let _ = SetWindowPos(
            w,
            None,
            rc.left,
            rc.top,
            rc.right - rc.left,
            rc.bottom - rc.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    // bukan RESTORED: Win+↓ memulihkan rect semula
    // Kuadran memakai keadaan kuadran (Win+panah berikutnya bergerak antarkuadran); lainnya kiri/kanan.
    let next = match layout - SNL_LEFT {
        4 => W12SN_TL,
        5 => W12SN_TR,
        6 => W12SN_BL,
        7 => W12SN_BR,
        _ if f[0] > 0 && f[2] == 6 => W12SN_RIGHT,
        _ => W12SN_LEFT,
    };
    let frac = [f[0] as f32 / 6.0, f[1] as f32 / 6.0, f[2] as f32 / 6.0, f[3] as f32 / 6.0];
    snap_set(w, next, Some(frac));
}

/// Win+Z: menu tata letak di tepi atas jendela depan (`SnapLayoutMenu`).
pub fn snap_layout_menu() {
    let w = unsafe { GetForegroundWindow() };
    if w.0.is_null() || !is_task_window(w) {
        return;
    }
    let m = match unsafe { CreatePopupMenu() } {
        Ok(m) => m,
        Err(_) => {
            // Menu tidak bisa dibuat: C tetap lanjut dan hanya mengembalikan fokus.
            activate_window(w);
            return;
        }
    };
    for &(id, text) in SNAP_MENU {
        if id == 0 {
            unsafe {
                let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
            }
        } else {
            let t = to_wide_z(text);
            unsafe {
                let _ = AppendMenuW(m, MF_STRING, id as usize, pcw(&t));
            }
        }
    }
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(w, &mut r);
    }
    let mut pt = POINT {
        x: (r.left + r.right) / 2 - s(90.0),
        y: r.top + s(10.0),
    };
    if pt.x < r.left {
        pt.x = r.left;
    }
    let c = track_menu(m, winx_start_owner(), pt, true);
    unsafe {
        let _ = DestroyMenu(m);
    }
    if c != 0 {
        snap_layout(w, c);
    }
    activate_window(w); // fokus kembali ke jendela, juga bila menu dibatalkan
}
