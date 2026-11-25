//! Mode Jalankan di Start (awalan `>`): riwayat perintah dan pelengkapan jalur dengan Tab.
//! Win+R membuka Start langsung di mode ini (pengganti dialog Run bawaan; dialog bawaan tetap jadi cadangan).
//!
//! Riwayat disimpan di HKCU\Software\Win12Shell `RunHistory` (baris dipisah '\n', terbaru dulu, maks. 25).

use super::prelude::*;
use crate::query::{w12_query_classify, W12Q_CMD};
use windows::Win32::Storage::FileSystem::{
    FindClose, FindFirstFileW, FindNextFileW, FILE_ATTRIBUTE_DIRECTORY, WIN32_FIND_DATAW,
};

const HISTORY_VALUE: &str = "RunHistory";
const HISTORY_MAX: usize = 25;

/// Posisi riwayat yang sedang ditampilkan (-1 = belum menelusuri riwayat).
static HIST_POS: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
/// Siklus Tab: (teks dasar sebelum Tab pertama, indeks kandidat berikutnya).
static TAB_STATE: SyncCell<RefCell<Option<(String, usize)>>> = SyncCell::new(RefCell::new(None));

fn history() -> Vec<String> {
    crate::reg::get_string(crate::reg::OUR_KEY, HISTORY_VALUE)
        .unwrap_or_default()
        .split('\n')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Catat perintah yang dijalankan (duplikat dipindah ke paling atas).
pub fn run_history_push(cmd: &str) {
    let cmd = cmd.trim();
    if cmd.is_empty() || cmd.contains('\n') {
        return;
    }
    let mut h = history();
    h.retain(|x| !x.eq_ignore_ascii_case(cmd));
    h.insert(0, cmd.to_string());
    h.truncate(HISTORY_MAX);
    let _ = crate::reg::set_string(crate::reg::OUR_KEY, HISTORY_VALUE, &h.join("\n"));
    HIST_POS.set(-1);
}

/// Teks kueri saat ini.
fn query_text() -> String {
    let q = ST_QUERY.borrow();
    let n = (ST_Q_LEN.get().clamp(0, START_MAXQ) as usize).min(q.len());
    String::from_utf16_lossy(&q[..n])
}

/// Ganti seluruh kueri dengan `>` + `rest` (dipotong ke batas panjang kueri).
fn set_cmd_query(rest: &str) {
    let text = format!(">{rest}");
    let units: Vec<u16> = text.encode_utf16().take(START_MAXQ as usize).collect();
    {
        let mut q = ST_QUERY.borrow_mut();
        q.fill(0);
        q[..units.len()].copy_from_slice(&units);
    }
    ST_Q_LEN.set(units.len() as i32);
    ST_QUERY_ALL.set(false);
    ST_SEL.set(0);
}

/// Sisa perintah bila kueri dalam mode Jalankan.
fn cmd_rest() -> Option<String> {
    let q = query_text();
    let mut rest: &str = "";
    (w12_query_classify(&q, Some(&mut rest)) == W12Q_CMD).then(|| rest.to_string())
}

/// Riwayat: `older` = true untuk perintah yang lebih lama (panah atas).
fn history_step(older: bool) -> bool {
    let h = history();
    if h.is_empty() {
        return false;
    }
    let cur = HIST_POS.get();
    let next = if older { (cur + 1).min(h.len() as i32 - 1) } else { cur - 1 };
    HIST_POS.set(next);
    if next < 0 {
        set_cmd_query("");
    } else {
        set_cmd_query(&h[next as usize]);
    }
    true
}

/// Kandidat jalur untuk token terakhir `base` (folder didahulukan, lalu berkas). Mengembalikan teks lengkap.
fn path_candidates(base: &str) -> Vec<String> {
    // Token terakhir: setelah tanda kutip pembuka terakhir, atau setelah spasi terakhir.
    let (head, token) = match base.rfind('"') {
        Some(i) if base[..i].matches('"').count() % 2 == 0 => (&base[..=i], &base[i + 1..]),
        _ => match base.rfind(' ') {
            Some(i) => (&base[..=i], &base[i + 1..]),
            None => ("", base),
        },
    };
    let expanded = expand_env(token);
    let Some(sep) = expanded.rfind(['\\', '/']) else {
        return Vec::new();
    };
    let (dir, prefix) = (&expanded[..=sep], &expanded[sep + 1..]);
    let pattern = to_wide_z(&format!("{dir}{prefix}*"));
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    let mut fd = WIN32_FIND_DATAW::default();
    // SAFETY: pola NUL-terminated; handle pencarian ditutup FindClose.
    unsafe {
        let Ok(hf) = FindFirstFileW(pcw(&pattern), &mut fd) else {
            return Vec::new();
        };
        loop {
            let name = from_wide(&fd.cFileName);
            if name != "." && name != ".." {
                if fd.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
                    dirs.push(format!("{name}\\"));
                } else {
                    files.push(name);
                }
            }
            if dirs.len() + files.len() >= 200 || FindNextFileW(hf, &mut fd).is_err() {
                break;
            }
        }
        let _ = FindClose(hf);
    }
    dirs.sort_by_key(|s| s.to_lowercase());
    files.sort_by_key(|s| s.to_lowercase());
    dirs.into_iter()
        .chain(files)
        .map(|n| format!("{head}{dir}{n}"))
        .collect()
}

/// Perluas %VAR% di dalam token jalur.
fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(a) = rest.find('%') {
        out.push_str(&rest[..a]);
        let after = &rest[a + 1..];
        match after.find('%') {
            Some(b) => {
                let name = &after[..b];
                match std::env::var(name) {
                    Ok(v) if !name.is_empty() => out.push_str(&v),
                    _ => out.push_str(&rest[a..a + b + 2]),
                }
                rest = &after[b + 1..];
            }
            None => {
                out.push_str(&rest[a..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Tab: lengkapi jalur; Tab berulang berganti kandidat.
fn tab_complete(rest: &str) -> bool {
    let (base, idx) = match TAB_STATE.borrow().clone() {
        Some((b, i)) => (b, i),
        None => (rest.to_string(), 0),
    };
    let c = path_candidates(&base);
    if c.is_empty() {
        *TAB_STATE.borrow_mut() = None;
        return false;
    }
    let pick = &c[idx % c.len()];
    *TAB_STATE.borrow_mut() = Some((base, idx + 1));
    set_cmd_query(pick);
    true
}

/// Tombol di Start saat kueri berawalan `>`. Mengembalikan true bila tombol dipakai di sini.
pub fn run_mode_key(vk: i32) -> bool {
    let Some(rest) = cmd_rest() else {
        HIST_POS.set(-1);
        *TAB_STATE.borrow_mut() = None;
        return false;
    };
    if vk == VK_TAB.0 as i32 {
        return tab_complete(&rest);
    }
    *TAB_STATE.borrow_mut() = None;
    if vk == VK_UP.0 as i32 {
        return history_step(true);
    }
    if vk == VK_DOWN.0 as i32 {
        return history_step(false);
    }
    HIST_POS.set(-1);
    false
}

/// Ketikan biasa mengakhiri siklus Tab dan penelusuran riwayat.
pub fn run_mode_typed() {
    *TAB_STATE.borrow_mut() = None;
    HIST_POS.set(-1);
}

/// Win+R: buka Start dalam mode Jalankan. Mengembalikan false bila Start tidak terbuka (pakai dialog bawaan).
pub fn run_mode_open() -> bool {
    start_from_key(W12_STARTKEY_SEARCH);
    if PANEL_OPEN.get() != PN_START {
        return false;
    }
    run_mode_typed();
    set_cmd_query("");
    let p = PAN.get();
    if !p.0.is_null() {
        let _ = w12_invalidate(p, None, false);
    }
    true
}
