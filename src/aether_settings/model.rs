//! Model AetherRS Settings: skema halaman, baca/tulis `settings.ini` milik shell, dan sinyal muat ulang.
//!
//! Aplikasi ini hanya menyentuh berkas konfigurasi AetherRS (`settings.ini` di folder shell dan kunci
//! `HKCU\Software\Win12Shell`). Pengaturan Windows (ms-settings) tidak pernah diubah dari sini.

use crate::wide::{from_wide, pcw, to_wide_z};
use std::path::{Path, PathBuf};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, PostMessageW, RegisterWindowMessageW, HWND_MESSAGE};

#[link(name = "kernel32")]
extern "system" {
    fn GetPrivateProfileStringW(app: *const u16, key: *const u16, def: *const u16, out: *mut u16, n: u32, file: *const u16) -> u32;
    fn WritePrivateProfileStringW(app: *const u16, key: *const u16, val: *const u16, file: *const u16) -> i32;
}

/// Jenis kontrol satu baris pengaturan.
pub enum Kind {
    /// Sakelar 0/1.
    Toggle { def: bool },
    /// Pilihan satu dari beberapa nilai (nilai disimpan, label ditampilkan).
    Choice { def: &'static str, opts: &'static [(&'static str, &'static str)] },
    /// Keanggotaan nama di daftar berkoma (mis. stopHosts).
    ListMember { item: &'static str },
    /// Tombol aksi.
    Action(Act),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    ClearRunHistory,
    OpenInstallFolder,
    OpenLog,
    OpenWindowsSettings,
}

pub struct Item {
    pub sec: &'static str,
    pub key: &'static str,
    pub title: &'static str,
    pub desc: &'static str,
    pub kind: Kind,
}

pub struct Page {
    pub id: &'static str,
    /// Glyph Segoe Fluent Icons / MDL2.
    pub icon: char,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub items: Vec<Item>,
}

const fn t(sec: &'static str, key: &'static str, title: &'static str, desc: &'static str, def: bool) -> Item {
    Item { sec, key, title, desc, kind: Kind::Toggle { def } }
}

const ONOFF_FS: &[(&str, &str)] = &[("0", "Sembunyi"), ("1", "Status"), ("2", "Semua")];

/// Seluruh halaman. Urutan menentukan navigasi kiri.
pub fn pages() -> Vec<Page> {
    let stop = |item: &'static str, title: &'static str, desc: &'static str| Item {
        sec: "shell",
        key: "stopHosts",
        title,
        desc,
        kind: Kind::ListMember { item },
    };
    let act = |a: Act, title: &'static str, desc: &'static str| Item { sec: "", key: "", title, desc, kind: Kind::Action(a) };
    vec![
        Page {
            id: "appearance",
            icon: '\u{E790}',
            title: "Tampilan",
            subtitle: "Tema, kaca, dan ukuran ikon AetherRS",
            items: vec![
                Item {
                    sec: "shell",
                    key: "theme",
                    title: "Tema",
                    desc: "Warna dok, Start, panel, dan notch",
                    kind: Kind::Choice { def: "dark", opts: &[("dark", "Gelap"), ("light", "Terang"), ("system", "Ikuti Windows")] },
                },
                t("shell", "glass", "Efek kaca", "Latar Mica/kaca di dok dan panel", true),
                t("shell", "small", "Ikon kecil", "Dok dan pil lebih ringkas", false),
            ],
        },
        Page {
            id: "dock",
            icon: '\u{E75B}',
            title: "Dok & bilah",
            subtitle: "Gaya bilah bawah dan isinya",
            items: vec![
                Item {
                    sec: "shell",
                    key: "mode",
                    title: "Gaya bilah",
                    desc: "Bentuk bilah aplikasi di bawah layar",
                    kind: Kind::Choice { def: "1", opts: &[("0", "Tersegmen"), ("1", "Dok"), ("2", "Klasik")] },
                },
                t("shell", "search", "Tombol cari", "Tampilkan tombol pencarian di bilah", true),
                t("shell", "trayclock", "Jam di tray", "Jam dan tanggal di pojok kanan bilah", true),
                t("shell", "dockrun", "Pisahkan aplikasi berjalan", "Mode dok: aplikasi yang tidak disematkan dipisah garis", true),
                t("shell", "segrun", "Pil aplikasi berjalan", "Mode tersegmen: aplikasi yang tidak disematkan mendapat pil sendiri", true),
                t("shell", "widgets", "Widget desktop", "Widget di lapisan desktop", true),
                t("shell", "desklayer", "Lapisan desktop", "Widget berada di bawah jendela aplikasi", true),
            ],
        },
        Page {
            id: "notch",
            icon: '\u{E8BD}',
            title: "Notch",
            subtitle: "Pulau media, HUD, lirik, dan notifikasi di tepi atas",
            items: vec![
                t("shell", "notch", "Notch", "Aktifkan notch di tengah atas layar", true),
                t("shell", "notchhud", "HUD sistem", "Volume, kecerahan, baterai, dan pesan tampil di notch", true),
                t("shell", "notchlive", "Pulau media menetap", "Media tetap terlihat (bukan hanya mengintip saat lagu berganti)", false),
                t("shell", "notchalways", "Garis notch selalu terlihat", "Tidak bersembunyi otomatis", false),
                t("shell", "notchcompact", "Pulau ringkas", "Sembunyikan judul lagu di pulau media", false),
                t("shell", "notchlyrics", "Lirik tersinkron", "Ambil lirik dari LRCLIB saat musik diputar", true),
                t("shell", "notchmedtemp", "Media sementara", "Pulau media hanya muncul sebentar", false),
                t("shell", "notchnotif", "Notifikasi di notch", "Tampilkan notifikasi aplikasi di notch", true),
                t("shell", "notchonly", "Hanya notch", "Sembunyikan banner notifikasi Windows (dipulihkan saat dimatikan)", false),
                Item {
                    sec: "shell",
                    key: "notchfsvideo",
                    title: "Saat video layar penuh",
                    desc: "Sembunyi total, hanya status, atau juga media",
                    kind: Kind::Choice { def: "1", opts: ONOFF_FS },
                },
                Item {
                    sec: "shell",
                    key: "notchfsgame",
                    title: "Saat game layar penuh",
                    desc: "Sembunyi total, hanya status, atau juga media",
                    kind: Kind::Choice { def: "1", opts: ONOFF_FS },
                },
            ],
        },
        Page {
            id: "input",
            icon: '\u{E765}',
            title: "Input & pintasan",
            subtitle: "Tombol Windows, gestur, dan deteksi game",
            items: vec![
                t("shell", "winkey", "Tombol Windows", "Tombol Windows membuka Start AetherRS", true),
                t("gestures", "enabled", "Gestur touchpad", "Gestur tiga/empat jari untuk Task View dan desktop", true),
                t("shell", "gamehook", "Mode game", "Kurangi gangguan saat game berjalan", true),
            ],
        },
        Page {
            id: "search",
            icon: '\u{E721}',
            title: "Cari & Jalankan",
            subtitle: "Pencarian Start dan mode Jalankan (Win+R)",
            items: vec![
                Item {
                    sec: "search",
                    key: "web",
                    title: "Mesin pencari web",
                    desc: "Dipakai baris \"Cari di web\" di Start",
                    kind: Kind::Choice {
                        def: "https://www.google.com/search?q=",
                        opts: &[
                            ("https://www.google.com/search?q=", "Google"),
                            ("https://www.bing.com/search?q=", "Bing"),
                            ("https://duckduckgo.com/?q=", "DuckDuckGo"),
                            ("https://search.brave.com/search?q=", "Brave"),
                        ],
                    },
                },
                act(Act::ClearRunHistory, "Hapus riwayat Jalankan", "Kosongkan riwayat perintah Win+R (panah atas/bawah)"),
            ],
        },
        Page {
            id: "files",
            icon: '\u{E8B7}',
            title: "File",
            subtitle: "AetherRS Files sebagai pengganti File Explorer",
            items: vec![
                t("files", "own", "Buka folder di AetherRS Files", "Folder, Win+E, dan pintasan folder memakai AetherRS Files", true),
                Item {
                    sec: "files",
                    key: "terminal",
                    title: "Terminal bawaan (F4)",
                    desc: "Shell yang dijalankan di panel terminal",
                    kind: Kind::Choice { def: "", opts: &[("", "Otomatis"), ("pwsh", "PowerShell 7"), ("powershell", "Windows PowerShell"), ("cmd", "Command Prompt")] },
                },
            ],
        },
        Page {
            id: "system",
            icon: '\u{E770}',
            title: "Sistem",
            subtitle: "Proses latar Windows yang dihentikan dan berkas AetherRS",
            items: vec![
                stop("SearchHost.exe", "Hentikan SearchHost", "Pencarian Windows (diganti pencarian AetherRS)"),
                stop("StartMenuExperienceHost.exe", "Hentikan Start Windows", "Start bawaan (diganti Start AetherRS)"),
                stop("ShellExperienceHost.exe", "Hentikan ShellExperienceHost", "Panel bawaan Windows (jam, notifikasi)"),
                stop("ShellHost.exe", "Hentikan ShellHost", "Quick Settings bawaan Windows"),
                stop("CrossDeviceResume.exe", "Hentikan CrossDeviceResume", "Lanjutkan dari ponsel"),
                stop("AppActions.exe", "Hentikan AppActions", "Aksi aplikasi Windows"),
                stop("SDXHelper.exe", "Hentikan SDXHelper", "Pembantu Office"),
                stop("SpotifyLauncher.exe", "Hentikan SpotifyLauncher", "Peluncur latar Spotify"),
                act(Act::OpenInstallFolder, "Folder instalasi", "Buka folder tempat AetherRS terpasang"),
                act(Act::OpenLog, "Log shell", "Buka boot.log untuk diagnosis"),
                act(Act::OpenWindowsSettings, "Pengaturan Windows", "Buka Settings bawaan Windows (terpisah dari AetherRS)"),
            ],
        },
    ]
}

/// Lokasi berkas AetherRS: folder exe bila berisi settings.ini atau win12shell.exe; selain itu folder
/// win12shell.exe yang sedang berjalan; terakhir folder exe.
pub fn install_dir() -> PathBuf {
    let own = crate::log::exe_dir();
    if own.join("settings.ini").is_file() || own.join("win12shell.exe").is_file() {
        return own;
    }
    running_shell_dir().unwrap_or(own)
}

fn running_shell_dir() -> Option<PathBuf> {
    // SAFETY: snapshot dan handle proses ditutup; buffer lokal.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = None;
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                if from_wide(&pe.szExeFile).eq_ignore_ascii_case("win12shell.exe") {
                    if let Ok(hp) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pe.th32ProcessID) {
                        let mut buf = [0u16; 1024];
                        let mut n = buf.len() as u32;
                        if QueryFullProcessImageNameW(hp, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n).is_ok() {
                            found = Path::new(&String::from_utf16_lossy(&buf[..n as usize])).parent().map(Path::to_path_buf);
                        }
                        let _ = CloseHandle(hp);
                    }
                    if found.is_some() {
                        break;
                    }
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        found
    }
}

/// Akses settings.ini.
pub struct Store {
    pub ini: PathBuf,
}

impl Store {
    pub fn new() -> Self {
        Store { ini: install_dir().join("settings.ini") }
    }

    pub fn get(&self, sec: &str, key: &str) -> Option<String> {
        let (s, k, f) = (to_wide_z(sec), to_wide_z(key), to_wide_z(&self.ini.to_string_lossy()));
        let marker = to_wide_z("\u{1}");
        let mut buf = vec![0u16; 2048];
        // SAFETY: semua string NUL-terminated; buffer berukuran sesuai n.
        let n = unsafe { GetPrivateProfileStringW(s.as_ptr(), k.as_ptr(), marker.as_ptr(), buf.as_mut_ptr(), buf.len() as u32, f.as_ptr()) };
        let v = String::from_utf16_lossy(&buf[..n as usize]);
        (v != "\u{1}").then_some(v)
    }

    pub fn set(&self, sec: &str, key: &str, val: Option<&str>) -> bool {
        let (s, k, f) = (to_wide_z(sec), to_wide_z(key), to_wide_z(&self.ini.to_string_lossy()));
        let v = val.map(to_wide_z);
        // SAFETY: string NUL-terminated; nilai null menghapus kunci.
        unsafe { WritePrivateProfileStringW(s.as_ptr(), k.as_ptr(), v.as_ref().map_or(std::ptr::null(), |x| x.as_ptr()), f.as_ptr()) != 0 }
    }

    pub fn toggle(&self, it: &Item) -> bool {
        match it.kind {
            Kind::Toggle { def } => match self.get(it.sec, it.key) {
                Some(v) => v.trim().parse::<i32>().map(|n| n != 0).unwrap_or(def),
                None => def,
            },
            Kind::ListMember { item } => self.list(it).iter().any(|x| x.eq_ignore_ascii_case(item)),
            _ => false,
        }
    }

    fn list(&self, it: &Item) -> Vec<String> {
        self.get(it.sec, it.key)
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    }

    pub fn set_toggle(&self, it: &Item, on: bool) -> bool {
        match it.kind {
            Kind::Toggle { .. } => self.set(it.sec, it.key, Some(if on { "1" } else { "0" })),
            Kind::ListMember { item } => {
                let mut l = self.list(it);
                l.retain(|x| !x.eq_ignore_ascii_case(item));
                if on {
                    l.push(item.to_string());
                }
                self.set(it.sec, it.key, Some(&l.join(",")))
            }
            _ => false,
        }
    }

    /// Indeks opsi aktif untuk `Choice` (nilai tak dikenal = bawaan).
    pub fn choice(&self, it: &Item) -> usize {
        let Kind::Choice { def, opts } = &it.kind else { return 0 };
        let cur = self.get(it.sec, it.key).unwrap_or_else(|| def.to_string());
        opts.iter()
            .position(|(v, _)| v.eq_ignore_ascii_case(cur.trim()))
            .or_else(|| opts.iter().position(|(v, _)| v == def))
            .unwrap_or(0)
    }

    pub fn set_choice(&self, it: &Item, idx: usize) -> bool {
        let Kind::Choice { opts, .. } = &it.kind else { return false };
        let Some((v, _)) = opts.get(idx) else { return false };
        // Nilai kosong = hapus kunci agar shell memakai perilaku otomatisnya.
        self.set(it.sec, it.key, (!v.is_empty()).then_some(*v))
    }
}

/// Minta shell yang berjalan memuat ulang settings.ini. Mengembalikan false bila shell tidak ditemukan.
pub fn notify_shell() -> bool {
    // SAFETY: nama kelas statis; PostMessageW tidak menunggu.
    unsafe {
        let msg = RegisterWindowMessageW(w!("AetherRS.SettingsChanged"));
        let mut h = FindWindowExW(Some(HWND_MESSAGE), None, w!("Win12ShellMsg"), PCWSTR::null()).unwrap_or_default();
        if h.0.is_null() {
            h = FindWindowExW(None, None, w!("Win12ShellMsg"), PCWSTR::null()).unwrap_or_default();
        }
        if h.0.is_null() || msg == 0 {
            return false;
        }
        PostMessageW(Some(h), msg, WPARAM(0), LPARAM(0)).is_ok()
    }
}

/// Jalankan aksi tombol. Mengembalikan pesan status untuk ditampilkan.
pub fn run_action(a: Act) -> String {
    let dir = install_dir();
    match a {
        Act::ClearRunHistory => {
            if crate::reg::delete_value(crate::reg::OUR_KEY, "RunHistory") {
                "Riwayat Jalankan dihapus".into()
            } else {
                "Riwayat Jalankan sudah kosong".into()
            }
        }
        Act::OpenInstallFolder => {
            open(&dir.to_string_lossy());
            "Folder instalasi dibuka".into()
        }
        Act::OpenLog => {
            let log = dir.join("boot.log");
            if log.is_file() {
                open(&log.to_string_lossy());
                "boot.log dibuka".into()
            } else {
                "boot.log tidak ditemukan".into()
            }
        }
        Act::OpenWindowsSettings => {
            open("ms-settings:");
            "Settings Windows dibuka".into()
        }
    }
}

fn open(target: &str) {
    let f = to_wide_z(target);
    // SAFETY: string NUL-terminated hidup selama pemanggilan.
    unsafe {
        let _ = windows::Win32::UI::Shell::ShellExecuteW(
            None::<HWND>,
            w!("open"),
            pcw(&f),
            PCWSTR::null(),
            PCWSTR::null(),
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        );
    }
}
