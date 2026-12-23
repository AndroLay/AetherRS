//! Pembantu Win32 di atas windows-sys: string wide, clipboard, menu popup,
//! atribut DWM (Mica, sudut membulat, tema gelap), dan pembacaan koordinat.
#![allow(dead_code)]

use std::ffi::{c_void, CString};
use std::path::PathBuf;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{GlobalFree, HWND, LPARAM, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DwmExtendFrameIntoClientArea, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::UI::Controls::MARGINS;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetClientRect, SendMessageW, SetForegroundWindow,
    TrackPopupMenu,
};

const CF_UNICODETEXT: u32 = 13;
const GMEM_MOVEABLE: u32 = 2;
const MF_STRING: u32 = 0;
const MF_SEPARATOR: u32 = 0x800;
const TPM_RETURNCMD: u32 = 0x0100;
const TPM_LEFTALIGN: u32 = 0x0000;
const TPM_TOPALIGN: u32 = 0x0000;

/// Item menu popup: perintah (id, teks; "\t" memisahkan label pintasan) atau pemisah.
pub enum Item<'a> {
    Cmd(u32, &'a str),
    Sep,
}

/// String UTF-16 berakhir NUL untuk API Win32.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Alamat fungsi `name` dari `dll`, dimuat saat dibutuhkan saja. 0 bila gagal.
/// Impor statis dari shell32 atau comdlg32 membuat DLL itu ikut dimuat saat start, dan
/// inisialisasinya memakan memori privat walau jarang dipakai.
pub unsafe fn proc_addr(dll: &str, name: &str) -> usize {
    let m = LoadLibraryExW(wide(dll).as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
    if m.is_null() {
        return 0;
    }
    let Ok(n) = CString::new(name) else { return 0 };
    GetProcAddress(m, n.as_ptr() as *const u8).map_or(0, |f| f as usize)
}

/// ShellExecuteW dengan verb "open" (shell32 dimuat saat dipanggil).
pub unsafe fn shell_open(hwnd: HWND, file: &str) {
    type F = unsafe extern "system" fn(HWND, *const u16, *const u16, *const u16, *const u16, i32) -> isize;
    let a = proc_addr("shell32.dll", "ShellExecuteW");
    if a == 0 {
        return;
    }
    let f = std::mem::transmute::<usize, F>(a);
    let verb = wide("open");
    let path = wide(file);
    f(hwnd, verb.as_ptr(), path.as_ptr(), null(), null(), 1);
}

/// Path berkas dari HDROP pada WM_DROPFILES. Dibaca langsung dari struct DROPFILES, jadi
/// tidak perlu DragQueryFileW (shell32). Handle dilepas di sini, sama seperti DragFinish.
pub unsafe fn drop_paths(h: usize) -> Vec<PathBuf> {
    let h = h as *mut c_void;
    let mut out = Vec::new();
    let p = GlobalLock(h) as *const u8;
    if p.is_null() {
        GlobalFree(h);
        return out;
    }
    // DROPFILES: pFiles (u32 offset), pt (2 x i32), fNC (i32), fWide (i32).
    let off = std::ptr::read_unaligned(p as *const u32) as usize;
    let is_wide = std::ptr::read_unaligned(p.add(16) as *const i32) != 0;
    let base = p.add(off);
    if is_wide {
        let mut s = base as *const u16;
        loop {
            let mut n = 0usize;
            while *s.add(n) != 0 {
                n += 1;
            }
            if n == 0 {
                break;
            }
            out.push(PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(s, n))));
            s = s.add(n + 1);
        }
    } else {
        let mut s = base;
        loop {
            let mut n = 0usize;
            while *s.add(n) != 0 {
                n += 1;
            }
            if n == 0 {
                break;
            }
            out.push(PathBuf::from(String::from_utf8_lossy(std::slice::from_raw_parts(s, n)).into_owned()));
            s = s.add(n + 1);
        }
    }
    GlobalUnlock(h);
    GlobalFree(h);
    out
}

/// Kirim pesan sinkron ke jendela.
pub unsafe fn send(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    SendMessageW(hwnd, msg, w as WPARAM, l as LPARAM)
}

/// Koordinat klien dari lParam (bertanda 16-bit).
pub fn xy(l: isize) -> (i32, i32) {
    ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32)
}

/// Ukuran area klien jendela.
pub unsafe fn client_size(hwnd: HWND) -> (i32, i32) {
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut rc);
    (rc.right - rc.left, rc.bottom - rc.top)
}

/// Apakah tombol virtual sedang ditekan.
pub unsafe fn key_down(vk: i32) -> bool {
    (GetKeyState(vk) as u16 & 0x8000) != 0
}

/// Tampilkan menu popup di (x, y) koordinat klien. Mengembalikan id yang dipilih (0 bila batal).
pub unsafe fn popup(owner: HWND, x: i32, y: i32, items: &[Item]) -> u32 {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return 0;
    }
    let mut texts: Vec<Vec<u16>> = Vec::new();
    for it in items {
        match it {
            Item::Cmd(id, text) => {
                texts.push(wide(text));
                let p = texts.last().map_or(null(), |t| t.as_ptr());
                AppendMenuW(menu, MF_STRING, *id as usize, p);
            }
            Item::Sep => {
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
            }
        }
    }
    let mut pt = POINT { x, y };
    ClientToScreen(owner, &mut pt);
    SetForegroundWindow(owner);
    let flags = TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN;
    let id = TrackPopupMenu(menu, flags, pt.x, pt.y, 0, owner, null());
    DestroyMenu(menu);
    id as u32
}

/// Atribut jendela DWM: tema gelap, sudut membulat, dan backdrop Mica.
/// Klien digambar penuh, jadi Mica hanya terlihat sebagai dasar; atribut tetap diset.
pub unsafe fn frame_style(hwnd: HWND, dark: bool) {
    let set = |attr: u32, v: i32| {
        DwmSetWindowAttribute(hwnd, attr, &v as *const i32 as *const c_void, 4);
    };
    set(20, dark as i32); // DWMWA_USE_IMMERSIVE_DARK_MODE
    set(33, 2); // DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND
    set(38, 2); // DWMWA_SYSTEMBACKDROP_TYPE = DWMSBT_MAINWINDOW (Mica)
    // Hanya 1 px di bawah: bayangan dan sudut tetap ada, tetapi DWM tidak menggambar
    // tombol caption sistem di atas tombol kustom, dan piksel hitam tidak menjadi transparan.
    let m = MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: 0, cyBottomHeight: 1 };
    DwmExtendFrameIntoClientArea(hwnd, &m);
}

/// Salin teks ke clipboard sebagai CF_UNICODETEXT.
pub unsafe fn clip_set(owner: HWND, text: &str) -> bool {
    let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    if OpenClipboard(owner) == 0 {
        return false;
    }
    EmptyClipboard();
    let mem = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2);
    if !mem.is_null() {
        let dst = GlobalLock(mem) as *mut u16;
        if !dst.is_null() {
            std::ptr::copy_nonoverlapping(units.as_ptr(), dst, units.len());
            GlobalUnlock(mem);
            SetClipboardData(CF_UNICODETEXT, mem);
        }
    }
    CloseClipboard();
    true
}

/// Ambil teks CF_UNICODETEXT dari clipboard.
pub unsafe fn clip_get(owner: HWND) -> Option<String> {
    if OpenClipboard(owner) == 0 {
        return None;
    }
    let mut out = None;
    let h = GetClipboardData(CF_UNICODETEXT);
    if !h.is_null() {
        let p = GlobalLock(h) as *const u16;
        if !p.is_null() {
            let mut n = 0usize;
            while *p.add(n) != 0 {
                n += 1;
            }
            out = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, n)));
            GlobalUnlock(h);
        }
    }
    CloseClipboard();
    out
}
