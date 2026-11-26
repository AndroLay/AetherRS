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
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW, PostMessageW, RegisterWindowMessageW, HWND_MESSAGE};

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

/// Syarat aktif: baris hanya bisa diubah bila `[sec] key` bernilai `want` (bawaan `def` bila kunci tidak ada).
#[derive(Clone, Copy)]
pub struct Req {
    pub sec: &'static str,
    pub key: &'static str,
    pub want: &'static str,
    pub def: &'static str,
}

pub struct Item {
    pub sec: &'static str,
    pub key: &'static str,
    pub title: &'static str,
    pub desc: &'static str,
    pub kind: Kind,
    /// Subjudul kelompok; baris dengan grup sama yang berurutan tampil di bawah satu subjudul.
    pub group: &'static str,
    pub req: Option<Req>,
}

impl Item {
    fn g(mut self, group: &'static str) -> Self {
        self.group = group;
        self
    }

    fn req(mut self, sec: &'static str, key: &'static str, want: &'static str, def: &'static str) -> Self {
        self.req = Some(Req { sec, key, want, def });
        self
    }

    /// Kunci yang bisa dikembalikan ke bawaan (sakelar dan pilihan).
    pub fn resettable(&self) -> bool {
        matches!(self.kind, Kind::Toggle { .. } | Kind::Choice { .. })
    }
}

pub struct Page {
    pub id: &'static str,
    /// Glyph Segoe Fluent Icons.
    pub icon: char,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub items: Vec<Item>,
}

fn item(sec: &'static str, key: &'static str, title: &'static str, desc: &'static str, kind: Kind) -> Item {
    Item { sec, key, title, desc, kind, group: "", req: None }
}

fn t(sec: &'static str, key: &'static str, title: &'static str, desc: &'static str, def: bool) -> Item {
    item(sec, key, title, desc, Kind::Toggle { def })
}

fn act(a: Act, title: &'static str, desc: &'static str) -> Item {
    item("", "", title, desc, Kind::Action(a))
}

fn stop(name: &'static str, title: &'static str, desc: &'static str) -> Item {
    item("shell", "stopHosts", title, desc, Kind::ListMember { item: name })
}

const FS_OPTS: &[(&str, &str)] = &[("0", "Sembunyi"), ("1", "Status"), ("2", "Semua")];

/// Seluruh halaman. Urutan menentukan navigasi kiri.
pub fn pages() -> Vec<Page> {
    let notch = |i: Item| i.req("shell", "notch", "1", "1");
    vec![
        Page {
            id: "appearance",
            icon: '\u{E790}',
            title: "Tampilan",
            subtitle: "Tema, kaca, dan ukuran ikon AetherRS",
            items: vec![
                item("shell", "theme", "Tema", "Warna dok, Start, panel, notch, dan aplikasi ini", Kind::Choice {
                    def: "dark",
                    opts: &[("dark", "Gelap"), ("light", "Terang"), ("system", "Ikuti Windows")],
                })
                .g("Warna"),
                t("shell", "glass", "Efek kaca", "Latar Mica/kaca di dok dan panel", true).g("Efek"),
                t("shell", "small", "Ikon kecil", "Dok dan pil lebih ringkas", false).g("Efek"),
            ],
        },
        Page {
            id: "dock",
            icon: '\u{E75B}',
            title: "Dok & bilah",
            subtitle: "Gaya bilah bawah dan isinya",
            items: vec![
                item("shell", "mode", "Gaya bilah", "Bentuk bilah aplikasi di bawah layar", Kind::Choice {
                    def: "1",
                    opts: &[("0", "Tersegmen"), ("1", "Dok"), ("2", "Klasik")],
                })
                .g("Bilah"),
                t("shell", "search", "Tombol cari", "Tampilkan tombol pencarian di bilah", true).g("Bilah"),
                t("shell", "trayclock", "Jam di tray", "Jam dan tanggal di pojok kanan bilah", true).g("Bilah"),
                t("shell", "dockrun", "Pisahkan aplikasi berjalan", "Aplikasi yang tidak disematkan dipisah garis", true)
                    .g("Aplikasi berjalan")
                    .req("shell", "mode", "1", "1"),
                t("shell", "segrun", "Pil aplikasi berjalan", "Aplikasi yang tidak disematkan mendapat pil sendiri", true)
                    .g("Aplikasi berjalan")
                    .req("shell", "mode", "0", "1"),
                t("shell", "widgets", "Widget desktop", "Widget jam, cuaca, dan media di desktop", true).g("Desktop"),
                t("shell", "desklayer", "Widget di bawah jendela", "Widget berada di lapisan desktop, tidak menutupi aplikasi", true)
                    .g("Desktop")
                    .req("shell", "widgets", "1", "1"),
            ],
        },
        Page {
            id: "notch",
            icon: '\u{E8BD}',
            title: "Notch",
            subtitle: "Pulau media, HUD, lirik, dan notifikasi di tepi atas",
            items: vec![
                t("shell", "notch", "Notch", "Aktifkan notch di tengah atas layar", true).g("Umum"),
                notch(t("shell", "notchhud", "HUD sistem", "Volume, kecerahan, baterai, dan pesan tampil di notch", true)).g("Umum"),
                notch(t("shell", "notchalways", "Garis notch selalu terlihat", "Tidak bersembunyi otomatis", false)).g("Umum"),
                notch(t("shell", "notchlive", "Pulau media menetap", "Media tetap terlihat, bukan hanya mengintip saat lagu berganti", false)).g("Media"),
                notch(t("shell", "notchcompact", "Pulau ringkas", "Sembunyikan judul lagu di pulau media", false)).g("Media"),
                notch(t("shell", "notchlyrics", "Lirik tersinkron", "Ambil lirik dari LRCLIB saat musik diputar", true)).g("Media"),
                notch(t("shell", "notchmedtemp", "Media sementara", "Pulau media hanya muncul sebentar", false)).g("Media"),
                notch(t("shell", "notchnotif", "Notifikasi di notch", "Tampilkan notifikasi aplikasi di notch", true)).g("Notifikasi"),
                t("shell", "notchonly", "Hanya notch", "Sembunyikan banner notifikasi Windows (dipulihkan saat dimatikan)", false)
                    .g("Notifikasi")
                    .req("shell", "notchnotif", "1", "1"),
                notch(item("shell", "notchfsvideo", "Saat video layar penuh", "Sembunyi total, hanya status, atau juga media", Kind::Choice { def: "1", opts: FS_OPTS }))
                    .g("Layar penuh"),
                notch(item("shell", "notchfsgame", "Saat game layar penuh", "Sembunyi total, hanya status, atau juga media", Kind::Choice { def: "1", opts: FS_OPTS }))
                    .g("Layar penuh"),
            ],
        },
        Page {
            id: "input",
            icon: '\u{E765}',
            title: "Input & pintasan",
            subtitle: "Tombol Windows, gestur, dan deteksi game",
            items: vec![
                t("shell", "winkey", "Tombol Windows", "Tombol Windows membuka Start AetherRS", true).g("Keyboard"),
                t("gestures", "enabled", "Gestur touchpad", "Gestur tiga/empat jari untuk Task View dan desktop", true).g("Touchpad"),
                t("shell", "gamehook", "Mode game", "Kurangi gangguan saat game berjalan", true).g("Game"),
            ],
        },
        Page {
            id: "search",
            icon: '\u{E721}',
            title: "Cari & Jalankan",
            subtitle: "Pencarian Start dan mode Jalankan (Win+R)",
            items: vec![
                item("search", "web", "Mesin pencari web", "Dipakai baris \"Cari di web\" di Start", Kind::Choice {
                    def: "https://www.google.com/search?q=",
                    opts: &[
                        ("https://www.google.com/search?q=", "Google"),
                        ("https://www.bing.com/search?q=", "Bing"),
                        ("https://duckduckgo.com/?q=", "DuckDuckGo"),
                        ("https://search.brave.com/search?q=", "Brave"),
                    ],
                })
                .g("Web"),
                act(Act::ClearRunHistory, "Hapus riwayat Jalankan", "Kosongkan riwayat perintah Win+R (panah atas/bawah)").g("Jalankan"),
            ],
        },
        Page {
            id: "files",
            icon: '\u{E8B7}',
            title: "File",
            subtitle: "AetherRS Files sebagai pengganti File Explorer",
            items: vec![
                t("files", "own", "Buka folder di AetherRS Files", "Folder, Win+E, dan pintasan folder memakai AetherRS Files", true).g("File manager"),
                item("files", "terminal", "Terminal bawaan (F4)", "Shell yang dijalankan di panel terminal", Kind::Choice {
                    def: "",
                    opts: &[("", "Otomatis"), ("pwsh", "PowerShell 7"), ("powershell", "Windows PowerShell"), ("cmd", "CMD")],
                })
                .g("File manager")
                .req("files", "own", "1", "1"),
                t("files", "checkboxes", "Kotak centang pilihan", "Pilih item dengan kotak centang, seperti mode seleksi Dolphin (Ctrl+Shift+Spasi)", false)
                    .g("File manager")
                    .req("files", "own", "1", "1"),
            ],
        },
        Page {
            id: "system",
            icon: '\u{E770}',
            title: "Sistem",
            subtitle: "Proses latar Windows yang dihentikan dan berkas AetherRS",
            items: vec![
                stop("SearchHost.exe", "Hentikan SearchHost", "Pencarian Windows (diganti pencarian AetherRS)").g("Proses latar Windows"),
                stop("StartMenuExperienceHost.exe", "Hentikan Start Windows", "Start bawaan (diganti Start AetherRS)").g("Proses latar Windows"),
                stop("ShellExperienceHost.exe", "Hentikan ShellExperienceHost", "Panel bawaan Windows (jam, notifikasi)").g("Proses latar Windows"),
                stop("ShellHost.exe", "Hentikan ShellHost", "Quick Settings bawaan Windows").g("Proses latar Windows"),
                stop("CrossDeviceResume.exe", "Hentikan CrossDeviceResume", "Lanjutkan dari ponsel").g("Proses latar Windows"),
                stop("AppActions.exe", "Hentikan AppActions", "Aksi aplikasi Windows").g("Proses latar Windows"),
                stop("SDXHelper.exe", "Hentikan SDXHelper", "Pembantu Office").g("Proses latar Windows"),
                stop("SpotifyLauncher.exe", "Hentikan SpotifyLauncher", "Peluncur latar Spotify").g("Proses latar Windows"),
                act(Act::OpenInstallFolder, "Folder instalasi", "Buka folder tempat AetherRS terpasang").g("Berkas & diagnosis"),
                act(Act::OpenLog, "Log shell", "Buka boot.log untuk diagnosis").g("Berkas & diagnosis"),
                act(Act::OpenWindowsSettings, "Pengaturan Windows", "Buka Settings bawaan Windows (terpisah dari AetherRS)").g("Berkas & diagnosis"),
            ],
        },
    ]
}

/// Ringkas teks untuk pencarian: huruf kecil, tanpa tanda baca.
fn norm(s: &str) -> String {
    s.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { ' ' }).collect()
}

/// Cocokkan kueri ke judul, deskripsi, grup, atau judul halaman. Semua kata kueri harus ada.
pub fn matches(page: &Page, it: &Item, query: &str) -> bool {
    let hay = norm(&format!("{} {} {} {}", it.title, it.desc, it.group, page.title));
    norm(query).split_whitespace().all(|w| hay.contains(w))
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

    /// Apakah syarat baris terpenuhi (tanpa syarat = selalu).
    pub fn req_ok(&self, it: &Item) -> bool {
        let Some(r) = it.req else { return true };
        let v = self.get(r.sec, r.key).unwrap_or_else(|| r.def.to_string());
        let v = v.trim();
        // Nilai sakelar: angka bukan nol dianggap "1".
        if r.want == "1" || r.want == "0" {
            if let Ok(n) = v.parse::<i32>() {
                return (n != 0) == (r.want == "1");
            }
        }
        v.eq_ignore_ascii_case(r.want)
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

    /// Apakah nilai baris berbeda dari bawaannya.
    pub fn is_custom(&self, it: &Item) -> bool {
        match &it.kind {
            Kind::Toggle { def } => self.toggle(it) != *def,
            Kind::Choice { def, opts } => opts.get(self.choice(it)).is_some_and(|(v, _)| v != def),
            _ => false,
        }
    }

    /// Kembalikan semua sakelar dan pilihan halaman ke bawaan. Mengembalikan jumlah yang berubah.
    pub fn reset_page(&self, page: &Page) -> usize {
        let mut n = 0;
        for it in page.items.iter().filter(|i| i.resettable()) {
            if self.is_custom(it) {
                let ok = match &it.kind {
                    Kind::Toggle { def } => self.set(it.sec, it.key, Some(if *def { "1" } else { "0" })),
                    Kind::Choice { def, .. } => self.set(it.sec, it.key, (!def.is_empty()).then_some(*def)),
                    _ => false,
                };
                n += ok as usize;
            }
        }
        n
    }
}

/// Jendela pesan shell (kelas `Win12ShellMsg`), bila shell berjalan.
fn shell_window() -> Option<HWND> {
    // SAFETY: hanya mencari jendela berdasarkan nama kelas.
    unsafe {
        let h = FindWindowExW(Some(HWND_MESSAGE), None, w!("Win12ShellMsg"), PCWSTR::null()).unwrap_or_default();
        if !h.0.is_null() {
            return Some(h);
        }
        let h = FindWindowW(w!("Win12ShellMsg"), PCWSTR::null()).unwrap_or_default();
        (!h.0.is_null()).then_some(h)
    }
}

pub fn shell_running() -> bool {
    shell_window().is_some()
}

/// Minta shell yang berjalan memuat ulang settings.ini. Mengembalikan false bila shell tidak ditemukan.
pub fn notify_shell() -> bool {
    let Some(h) = shell_window() else { return false };
    // SAFETY: nama pesan statis; PostMessageW tidak menunggu.
    unsafe {
        let msg = RegisterWindowMessageW(w!("AetherRS.SettingsChanged"));
        msg != 0 && PostMessageW(Some(h), msg, WPARAM(0), LPARAM(0)).is_ok()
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
