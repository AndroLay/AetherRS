// ---------------------------------------------------------------- model aplikasi (C++ 544-598)

/// `PFN_GetAppUserModelId` (:547): fungsi dimuat dinamis; diisi saat init (ditulis di blok berikutnya).
pub type PfnGetAppUserModelId = unsafe extern "system" fn(HANDLE, *mut u32, PWSTR) -> i32;
/// `pGetApplicationUserModelId` (:548).
pub static PFN_GET_APP_USER_MODEL_ID: SyncCell<Cell<Option<PfnGetAppUserModelId>>> =
    SyncCell::new(Cell::new(None));

/// `Lower` (:550): huruf kecil per karakter (pengganti `towlower`, satu karakter per karakter).
pub fn lower(s: &str) -> String {
    s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect()
}

/// `Copy` (:551): salin paling banyak `cch - 1` unit UTF-16 (sisakan NUL), setara `wcsncpy` + NUL.
pub fn copy_wide(s: &str, cch: usize) -> String {
    let units: Vec<u16> = s.encode_utf16().take(cch.saturating_sub(1)).collect();
    String::from_utf16_lossy(&units)
}

/// `FileDescription` (:553-572): FileDescription dari resource versi berkas exe. None bila tidak ada.
pub fn file_description(exe: &str, cch: usize) -> Option<String> {
    let path = to_wide_z(exe);
    let sz = unsafe { GetFileVersionInfoSizeW(pcw(&path), None) };
    if sz == 0 {
        return None;
    }
    // Vec<u32> menjamin keselarasan 4 byte untuk data versi.
    let mut buf = vec![0u32; (sz as usize + 3) / 4];
    unsafe { GetFileVersionInfoW(pcw(&path), None, sz, buf.as_mut_ptr() as *mut c_void) }.ok()?;
    let block = buf.as_ptr() as *const c_void;
    // Translation: pasangan (lang, cp) 16-bit pertama.
    let mut tr: *mut c_void = std::ptr::null_mut();
    let mut cb: u32 = 0;
    let tq = to_wide_z("\\VarFileInfo\\Translation");
    let ok_tr = unsafe { VerQueryValueW(block, pcw(&tq), &mut tr, &mut cb) }.as_bool();
    if !ok_tr || cb < 4 || tr.is_null() {
        return None;
    }
    let (lang, cp) = unsafe {
        let p = tr as *const u16;
        (*p, *p.add(1))
    };
    let q = to_wide_z(&format!("\\StringFileInfo\\{:04x}{:04x}\\FileDescription", lang, cp));
    let mut v: *mut c_void = std::ptr::null_mut();
    let mut vl: u32 = 0;
    let ok_v = unsafe { VerQueryValueW(block, pcw(&q), &mut v, &mut vl) }.as_bool();
    if !ok_v || vl <= 1 || v.is_null() {
        return None;
    }
    let units = unsafe { std::slice::from_raw_parts(v as *const u16, vl as usize) };
    let n = units.iter().position(|&c| c == 0).unwrap_or(units.len());
    Some(copy_wide(&String::from_utf16_lossy(&units[..n]), cch))
}

/// Satu aplikasi di Start/taskbar (`struct App`, :576-588). `g_apps[]` + `g_napps` menjadi `APPS` (Vec).
/// `pin`: -1 tidak disematkan, 0 kiri, 1 kanan. `spin`: urutan Disematkan Start (0 = tidak).
#[derive(Default)]
pub struct App {
    /// AUMID (`aumid[256]`); kosong bila tidak ada.
    pub aumid: String,
    /// Path exe huruf kecil (`exe[MAX_PATH]`).
    pub exe: String,
    /// Perintah peluncuran (`launch[600]`).
    pub launch: String,
    /// Nama ikon di berkas (`iconName[600]`); kosong = ikon jendela.
    pub icon_name: String,
    /// Nama tampilan (`name[128]`).
    pub name: String,
    pub icon: Icon,
    pub pin: i32,
    pub spin: i32,
    /// Jendela milik aplikasi, batas `MAXW`. Menggantikan `wins[MAXW]` + `nw`.
    pub wins: Vec<HWND>,
    pub fg: bool,
    pub flash: bool,
}

/// `g_apps[MAXAPPS]` + `g_napps` (:589-590). Panjang Vec = jumlah slot terpakai; batas `MAXAPPS` (state.rs).
pub static APPS: SyncCell<RefCell<Vec<App>>> = SyncCell::new(RefCell::new(Vec::new()));
/// `g_noteIcon` (:592): ikon Notepad untuk item "Create new note".
pub static NOTE_ICON: SyncCell<RefCell<Icon>> = SyncCell::new(RefCell::new(Icon::new()));

/// `IconSize()` (:596): ukuran ikon (px, DPI-scaled): kecil, dock (32), atau normal.
pub fn icon_size() -> i32 {
    let base = if SMALL.get() {
        ICON_PX_SM
    } else if matches!(MODE.get(), MODE_DOCK | super::state::MODE_SPLIT) {
        32
    } else if MODE.get() == super::state::MODE_SEGMENTED {
        28
    } else {
        ICON_PX
    };
    s(base as f32)
}

/// `TileMargin()` (:597): margin ubin (DPI-scaled).
pub fn tile_margin() -> i32 {
    s(3.0)
}

/// `SrcPx()` (:598): ukuran sumber WIC = ceil(IconSize() * 1.28).
pub fn src_px() -> i32 {
    (icon_size() as f32 * 1.28).ceil() as i32
}

// ---------------------------------------------------------------- apps.txt (C++ 600–769)

/// `MAX_PATH` C (260 WCHAR termasuk NUL). Konstanta lokal: `MAX_PATH` crate windows bertipe u32 dan belum diimpor di sini.
const MAX_PATH: usize = 260;

/// `CoTaskMemFree`: membebaskan memori shell. Pointer null diabaikan.
fn co_free(p: *mut u16) {
    if !p.is_null() {
        unsafe { CoTaskMemFree(Some(p as *const c_void)) };
    }
}

/// `GetWindowsDirectoryW` (C++ 628). String kosong bila gagal atau tidak muat `MAX_PATH`.
fn windows_directory() -> String {
    let mut buf = [0u16; MAX_PATH];
    let n = unsafe { GetWindowsDirectoryW(Some(&mut buf[..])) } as usize;
    if n == 0 || n >= MAX_PATH {
        return String::new();
    }
    from_wide(&buf[..n])
}

/// `ExpandEnvironmentStringsW(entry, path, MAX_PATH)` (C++ 635). Deviasi: hasil 0 atau > `MAX_PATH` dianggap gagal (None).
fn expand_env(teks: &str) -> Option<String> {
    let sumber = to_wide_z(teks);
    let mut buf = [0u16; MAX_PATH];
    let n = unsafe { windows::Win32::System::Environment::ExpandEnvironmentStringsW(crate::wide::pcw(&sumber), Some(&mut buf[..])) } as usize;
    if n == 0 || n > MAX_PATH {
        return None;
    }
    Some(from_wide(&buf[..]))
}

/// Target `.lnk` lewat `IShellLinkW` + `IPersistFile` (C++ 640–645). None bila salah satu langkah gagal.
fn shell_link_target(path: &str) -> Option<String> {
    let wp = to_wide_z(path);
    let sl: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None::<&IUnknown>, CLSCTX_INPROC_SERVER) }.ok()?;
    let pf: IPersistFile = sl.cast::<IPersistFile>().ok()?;
    unsafe { pf.Load(pcw(&wp), STGM_READ) }.ok()?;
    let mut t = [0u16; MAX_PATH];
    unsafe { sl.GetPath(&mut t[..], std::ptr::null_mut(), 0) }.ok()?;
    Some(from_wide(&t[..]))
}

/// `PathFindFileNameW` (pure-Rust, sederhana): bagian setelah separator terakhir `\`, `/`, atau `:`.
fn path_find_file_name(p: &str) -> &str {
    match p.rfind(|c: char| c == '\\' || c == '/' || c == ':') {
        Some(i) => &p[i + 1..],
        None => p,
    }
}

/// `PathFindExtensionW` (pure-Rust, sederhana): titik terakhir setelah separator terakhir, termasuk titik. "" bila tidak ada.
fn path_extension(p: &str) -> &str {
    let mut titik: Option<usize> = None;
    for (i, c) in p.char_indices() {
        match c {
            '\\' | '/' | ':' => titik = None,
            '.' => titik = Some(i),
            _ => {}
        }
    }
    match titik {
        Some(i) => &p[i..],
        None => "",
    }
}

/// `PathRemoveExtensionW`: membuang ekstensi (termasuk titik) dari akhir string.
fn path_remove_extension(s_nama: &str) -> String {
    let ext = path_extension(s_nama);
    s_nama[..s_nama.len() - ext.len()].to_string()
}

/// Identitas entri di apps.txt: AUMID bila ada, selain itu `launch` (C++ 755, 764).
fn app_identity(a: &App) -> &str {
    if a.aumid.is_empty() { &a.launch } else { &a.aumid }
}

/// `AppFromShellItem` (C++ 600–611): isi `name` dan `exe` (dari PKEY target), lalu ikon dari `IShellItem`.
fn app_from_shell_item(si: &IShellItem, a: &mut App) {
    if a.name.is_empty() {
        if let Ok(p) = unsafe { si.GetDisplayName(SIGDN_NORMALDISPLAY) } {
            let nama = unsafe { from_pcwstr(p.0) };
            a.name = copy_wide(&nama, 128);
            co_free(p.0);
        }
    }
    if a.exe.is_empty() {
        if let Ok(si2) = si.cast::<IShellItem2>() {
            if let Ok(p) = unsafe { si2.GetString(&PK_TARGET) } {
                let target = unsafe { from_pcwstr(p.0) };
                let b = target.as_bytes();
                // C++ 606: iswalpha(s[0]) && s[1]==':' && s[2]=='\\'. Deviasi: iswalpha dipersempit ke ASCII.
                if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' {
                    a.exe = copy_wide(&target, MAX_PATH);
                }
                co_free(p.0);
            }
        }
    }
    a.icon.src = icon_from_shell_item(si, src_px());
}

/// `ResolveEntry` (C++ 614–659): satu baris apps.txt menjadi `App` dengan pin = -1. None bila gagal (C: false).
pub fn resolve_entry(entry: &str) -> Option<App> {
    let mut a = App { pin: -1, ..App::default() };
    let is_path = entry.contains('\\') || entry.contains('/');
    if !is_path {
        a.aumid = copy_wide(entry, 256);
        a.launch = copy_wide(&format!("shell:AppsFolder\\{}", entry), 600);
        a.icon_name = copy_wide(&a.launch, 600);
        let wl = to_wide_z(&a.launch);
        let si: IShellItem = unsafe { SHCreateItemFromParsingName(pcw(&wl), None::<&IBindCtx>) }.ok()?;
        app_from_shell_item(&si, &mut a);
        if entry.eq_ignore_ascii_case("Microsoft.Windows.Explorer") {
            // PORT: pin Explorer dialihkan ke aetherfiles.exe (native) bila ada dalam mode AetherRS-only.
            // Simpan `icon_name` tetap sebagai parsing name Explorer agar reload_icons() dapat mengembalikannya di mode Side-by-side.
            let wf = format!("{}\\aetherfiles.exe", DIR.borrow());
            let wwf = to_wide_z(&wf);
            // SAFETY: wwf berakhir NUL dan hidup selama pemanggilan.
            if crate::apps::files_replace_mode()
                && unsafe { GetFileAttributesW(pcw(&wwf)) } != INVALID_FILE_ATTRIBUTES
            {
                a.launch = copy_wide(&wf, 600);
                a.exe = copy_wide(&wf, MAX_PATH);
                a.name = copy_wide("File Explorer", 128);
            } else if a.exe.is_empty() {
                a.exe = copy_wide(&format!("{}\\explorer.exe", windows_directory()), MAX_PATH);
            }
        }
        if let Some(repl) = crate::apps::icon_exe_for_entry(&a.launch, &a.exe, Some(&a.name)) {
            if let Some(src) = icon_from_exe_file(&repl.to_string_lossy(), src_px()) {
                a.icon.src = Some(src);
            }
        }
        a.exe = lower(&a.exe);
        return Some(a);
    }
    let path = expand_env(entry)?;
    let wp = to_wide_z(&path);
    if unsafe { GetFileAttributesW(pcw(&wp)) } == INVALID_FILE_ATTRIBUTES {
        return None;
    }
    a.launch = copy_wide(&path, 600);
    a.icon_name = copy_wide(&path, 600);
    if path_extension(&path).eq_ignore_ascii_case(".lnk") {
        if let Some(target) = shell_link_target(&path) {
            a.exe = copy_wide(&target, MAX_PATH);
        }
        a.name = path_remove_extension(&copy_wide(path_find_file_name(&path), 128));
    } else {
        a.exe = copy_wide(&path, MAX_PATH);
        a.name = match file_description(&path, 128) {
            Some(d) => d,
            None => path_remove_extension(&copy_wide(path_find_file_name(&path), 128)),
        };
    }
    a.icon.src = icon_from_parsing_name(&path, src_px());
    a.exe = lower(&a.exe);
    // Pin berupa jalur explorer.exe (atau pintasannya) diperlakukan sama dengan pin AUMID Explorer saat replace mode aktif.
    let explorer = lower(&format!("{}\\explorer.exe", windows_directory()));
    if a.exe == explorer && crate::apps::files_replace_mode() {
        let wf = format!("{}\\aetherfiles.exe", DIR.borrow());
        let wwf = to_wide_z(&wf);
        // SAFETY: wwf berakhir NUL dan hidup selama pemanggilan.
        if unsafe { GetFileAttributesW(pcw(&wwf)) } != INVALID_FILE_ATTRIBUTES {
            a.aumid = copy_wide("Microsoft.Windows.Explorer", 256);
            a.launch = copy_wide(&wf, 600);
            a.exe = lower(&wf);
            a.name = copy_wide("File Explorer", 128);
        }
    }
    if let Some(repl) = crate::apps::icon_exe_for_entry(&a.launch, &a.exe, Some(&a.name)) {
        if let Some(src) = icon_from_exe_file(&repl.to_string_lossy(), src_px()) {
            a.icon.src = Some(src);
        }
    }
    Some(a)
}

// ---------------------------------------------------------------- apps.txt: teks default dan baca/tulis (C++ 661–704)

/// Teks awal apps.txt (C++ 661–667). Semuanya ASCII, jadi bytenya sama dengan UTF-8 tanpa BOM.
const DEFAULT_APPS: &str = concat!(
    "# AetherRS - apps pinned to the taskbar.\r\n",
    "# One entry per line: an app id (see Get-StartApps), a path to an .exe, or a path to a .lnk.\r\n",
    "# [left] = left of Start, [right] = right of Start. Save, then restart AetherRS.\r\n",
    "[left]\r\nMSEdge\r\nMicrosoft.Office.POWERPNT.EXE.15\r\nMicrosoft.Office.EXCEL.EXE.15\r\nMSTeams_8wekyb3d8bbwe!MSTeams\r\n",
    "[right]\r\nwindows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel\r\nMicrosoft.Windows.Explorer\r\n",
    "Microsoft.Windows.Photos_8wekyb3d8bbwe!App\r\nMicrosoft.WindowsCalculator_8wekyb3d8bbwe!App\r\n",
);

/// Dua baris header yang ditulis SaveApps (C++ 749–750). Sama dengan dua baris pertama DEFAULT_APPS.
const APPS_HEADER: &str = concat!(
    "# AetherRS - apps pinned to the taskbar.\r\n",
    "# One entry per line: an app id (see Get-StartApps), a path to an .exe, or a path to a .lnk.\r\n",
);

/// `ReadTextFile` (C++ 669–693). None bila ≥ 1 MiB atau gagal dibuka/dibaca (C: nullptr).
/// BOM FF FE = UTF-16LE; selain itu BOM UTF-8 dilewati lalu didekode UTF-8 (byte rusak jadi U+FFFD).
/// NUL di dalam teks tidak dipotong di sini; pemotongan per baris dilakukan di `load_apps`, seperti C.
fn read_text_file(path: &str) -> Option<String> {
    use std::io::Read;
    use std::os::windows::fs::OpenOptionsExt;
    // share_mode(1) = FILE_SHARE_READ (C++ 671)
    let mut f = std::fs::OpenOptions::new().read(true).share_mode(1).open(path).ok()?;
    let size = f.metadata().ok()?.len();
    if size >= (1u64 << 20) {
        return None;
    }
    let mut b: Vec<u8> = Vec::with_capacity(size as usize);
    f.read_to_end(&mut b).ok()?;
    if b.len() >= 2 && b[0] == 0xFF && b[1] == 0xFE {
        let units: Vec<u16> = b[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return Some(String::from_utf16_lossy(&units));
    }
    let skip = if b.len() >= 3 && b[0] == 0xEF && b[1] == 0xBB && b[2] == 0xBF { 3 } else { 0 };
    Some(String::from_utf8_lossy(&b[skip..]).into_owned())
}

/// `WriteUtf8File` (C++ 695–704): tulis teks sebagai UTF-8 tanpa NUL. CREATE_ALWAYS dan share 0 seperti C.
fn write_utf8_file(path: &str, text: &str) {
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;
    // share_mode(0) = tanpa berbagi (C++ 701)
    match std::fs::OpenOptions::new().write(true).create(true).truncate(true).share_mode(0).open(path) {
        Ok(mut f) => {
            if let Err(e) = f.write_all(text.as_bytes()) {
                crate::log::log(&format!("write_utf8_file: write failed: {e}"));
            }
        }
        Err(e) => crate::log::log(&format!("write_utf8_file: open failed: {e}")),
    }
}

/// `FindAppByIdentity` (C++ 3732–3739) atas daftar `list` (= g_apps[0..g_napps)). Dengan AUMID: cocok bila
/// AUMID sama (`_wcsicmp`, di sini `eq_ignore_ascii_case`). Tanpa AUMID: cocok bila entri juga tanpa AUMID
/// dan exe serta launch sama persis.
fn find_app_by_identity(s: &App, list: &[App]) -> Option<usize> {
    list.iter().position(|g| {
        if !s.aumid.is_empty() {
            g.aumid.eq_ignore_ascii_case(&s.aumid)
        } else {
            g.aumid.is_empty() && g.exe == s.exe && g.launch == s.launch
        }
    })
}

/// `LoadApps` (C++ 710–744). Membuat apps.txt dari DEFAULT_APPS bila belum ada, lalu memuat `APPS`.
/// Beda dari C: `APPS_TXT` kosong ditolak (diisi di `w_win_main`, core_c4b.rs); daftar disusun lokal lalu diganti sekaligus.
pub fn load_apps() {
    let path: String = APPS_TXT.borrow().clone();
    if path.is_empty() {
        crate::log::log("load_apps: APPS_TXT is empty, apps.txt not loaded");
        return;
    }
    let wp = to_wide_z(&path);
    if unsafe { GetFileAttributesW(pcw(&wp)) } == INVALID_FILE_ATTRIBUTES {
        // C++ 713–714: CREATE_NEW lalu tulis DEFAULT_APPS; kegagalan diabaikan seperti C
        if let Ok(mut f) = std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            if let Err(e) = f.write_all(DEFAULT_APPS.as_bytes()) {
                crate::log::log(&format!("load_apps: writing the first apps.txt failed: {e}"));
            }
        }
    }
    let text = match read_text_file(&path) {
        Some(t) => t,
        None => return,
    };
    let mut list: Vec<App> = Vec::new(); // C: g_napps mulai dari 0
    let mut group: i32 = 1; // C: grup awal = 1 (kanan)
    let mut nstart: i32 = 0;
    let mut pos: usize = 0;
    loop {
        let rest = &text[pos..];
        // C: `for (line = t; line && *line;)`
        if rest.is_empty() || rest.starts_with('\0') {
            break;
        }
        // C: wcschr mencari '\n' dan berhenti di NUL. NUL lebih dulu berarti baris ini yang terakhir.
        let (seg, next) = match rest.find(|c: char| c == '\n' || c == '\0') {
            Some(i) if rest.as_bytes()[i] == b'\n' => (&rest[..i], Some(pos + i + 1)),
            Some(i) => (&rest[..i], None),
            None => (rest, None),
        };
        // C: spasi/tab di depan, lalu spasi/tab/CR di belakang
        let s = seg.trim_start_matches([' ', '\t']).trim_end_matches([' ', '\t', '\r']);
        if !s.is_empty() && !s.starts_with('#') {
            if s.eq_ignore_ascii_case("[left]") {
                group = 0;
            } else if s.eq_ignore_ascii_case("[right]") {
                group = 1;
            } else if s.eq_ignore_ascii_case("[start]") {
                group = 2;
            } else if list.len() < MAXAPPS as usize {
                if let Some(mut a) = resolve_entry(s) {
                    let dup = find_app_by_identity(&a, &list);
                    if group == 2 {
                        match dup {
                            Some(d) => {
                                if list[d].spin == 0 {
                                    nstart += 1;
                                    list[d].spin = nstart;
                                }
                                icon_free(&mut a.icon);
                            }
                            None => {
                                nstart += 1;
                                a.spin = nstart;
                                list.push(a);
                            }
                        }
                    } else {
                        match dup {
                            Some(d) if list[d].pin < 0 => {
                                list[d].pin = group;
                                icon_free(&mut a.icon);
                            }
                            _ => {
                                a.pin = group;
                                list.push(a);
                            }
                        }
                    }
                }
            }
        }
        pos = match next {
            Some(p) => p,
            None => break,
        };
    }
    *APPS.borrow_mut() = list;
}

/// `SaveApps` (C++ 746–769). Menulis `APPS` ke apps.txt. Isi dibatasi 23000 unit UTF-16 seperti C (buffer 24000).
pub fn save_apps() {
    let path: String = APPS_TXT.borrow().clone();
    if path.is_empty() {
        crate::log::log("save_apps: APPS_TXT is empty, apps.txt not written");
        return;
    }
    let list = APPS.borrow();
    let mut buf = String::from(APPS_HEADER);
    let mut n: usize = APPS_HEADER.encode_utf16().count();
    for g in 0..2 {
        let head = if g == 1 { "[right]\r\n" } else { "[left]\r\n" };
        buf.push_str(head);
        n += head.encode_utf16().count();
        for a in list.iter() {
            if n >= 23000 {
                break;
            }
            if a.pin == g {
                let line = format!("{}\r\n", app_identity(a));
                n += line.encode_utf16().count();
                buf.push_str(&line);
            }
        }
    }
    // C: ns = spin tertinggi; entri [start] ditulis menurut urutan spin 1..=ns (pemilik spin pertama)
    let ns: i32 = list.iter().map(|a| a.spin).fold(0, i32::max);
    if ns > 0 {
        let head = "[start]\r\n";
        buf.push_str(head);
        n += head.encode_utf16().count();
        for k in 1..=ns {
            if n >= 23000 {
                break;
            }
            if let Some(a) = list.iter().find(|a| a.spin == k) {
                let line = format!("{}\r\n", app_identity(a));
                n += line.encode_utf16().count();
                buf.push_str(&line);
            }
        }
    }
    write_utf8_file(&path, &buf);
}

// ---------------------------------------------------------------- pelacakan jendela (C 770–919)

/// Identitas satu jendela (`WinInfo`): AUMID dan nama exe (huruf kecil) hasil `resolve_window`.
#[derive(Clone, Debug)]
pub struct WinInfo {
    pub h: HWND,
    pub aumid: String,
    pub exe: String,
    pub seen: bool,
    pub retry: bool,
}

/// Cache identitas jendela (`g_wc`), dibatasi `MAXWC` entri.
pub static WC: SyncCell<RefCell<Vec<WinInfo>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Jendela milik proses ini sendiri (`IsOurWindow`).
pub fn is_our_window(h: HWND) -> bool {
    let mut pid: u32 = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid as *mut u32)) };
    pid == unsafe { GetCurrentProcessId() }
}

/// Jendela yang layak tampil di bilah tugas (`IsTaskWindow`).
pub fn is_task_window(h: HWND) -> bool {
    if !unsafe { IsWindowVisible(h) }.as_bool() {
        return false;
    }
    let ex = unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32;
    if (ex & WS_EX_APPWINDOW.0) == 0 {
        if (ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0)) != 0 {
            return false;
        }
        if matches!(unsafe { GetWindow(h, GW_OWNER) }, Ok(o) if !o.0.is_null()) {
            return false;
        }
    }
    let mut cloaked: u32 = 0;
    // Kegagalan DWM dibiarkan: `cloaked` tetap 0, sama seperti C++.
    let _ = unsafe {
        DwmGetWindowAttribute(
            h,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            std::mem::size_of::<u32>() as u32,
        )
    };
    if cloaked != 0 {
        // Frame UWP (Kalkulator, Kamera, Pengaturan) yang ditangguhkan atau diminimalkan dicloak oleh app
        // sendiri (DWM_CLOAKED_APP = 1) dan tetap layak tampil. Cloak Shell (2, desktop virtual lain),
        // INHERITED (4), dan kombinasi lain tetap ditolak; jendela non-UWP tetap ditolak seluruhnya.
        const DWM_CLOAKED_APP: u32 = 1;
        let uwp_frame = window_class(h) == "ApplicationFrameWindow";
        if !(uwp_frame && cloaked == DWM_CLOAKED_APP) {
            return false;
        }
    }
    if unsafe { GetWindowTextLengthW(h) } == 0 {
        return false;
    }
    if is_our_window(h) || super::compat::button_hidden(h) {
        return false;
    }
    !matches!(
        window_class(h).as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    )
}

/// Nama kelas jendela (`GetClassNameW`, maksimal 63 karakter).
pub fn window_class(h: HWND) -> String {
    let mut cls = [0u16; 64];
    unsafe { GetClassNameW(h, &mut cls) };
    from_wide(&cls)
}

/// AUMID jendela dari `IPropertyStore` (`PK_AUMID`) memakai `PROPVARIANT` resmi crate `windows`
/// sehingga `Drop` otomatis memanggil `PropVariantClear` untuk semua tipe varian.
pub(crate) fn property_store_aumid(ps: &IPropertyStore) -> String {
    let Ok(pv) = (unsafe { ps.GetValue(&PK_AUMID) }) else {
        return String::new();
    };
    let s = pv.to_string();
    if s.is_empty() {
        String::new()
    } else {
        copy_wide(&s, 256)
    }
}

/// Isi AUMID dan exe jendela `w` (`ResolveWindow`). `retry` = jendela UWP yang CoreWindow-nya belum ada.
fn resolve_window(w: &mut WinInfo) {
    w.aumid.clear();
    w.exe.clear();
    w.retry = false;
    let mut aumid = String::new();
    if let Ok(ps) = unsafe { SHGetPropertyStoreForWindow::<IPropertyStore>(w.h) } {
        aumid = property_store_aumid(&ps);
    }
    let mut pid: u32 = 0;
    unsafe { GetWindowThreadProcessId(w.h, Some(&mut pid as *mut u32)) };
    if window_class(w.h) == "ApplicationFrameWindow" {
        // UWP: proses sebenarnya ada pada jendela anak CoreWindow.
        let core = to_wide_z("Windows.UI.Core.CoreWindow");
        match unsafe { FindWindowExW(Some(w.h), None, pcw(&core), PCWSTR::null()) } {
            Ok(c) if !c.0.is_null() => {
                unsafe { GetWindowThreadProcessId(c, Some(&mut pid as *mut u32)) };
            }
            _ => w.retry = true,
        }
    }
    let mut exe = String::new();
    if let Ok(hproc) = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        let mut buf = [0u16; MAX_PATH];
        let mut n = MAX_PATH as u32;
        let ok = unsafe {
            QueryFullProcessImageNameW(hproc, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n)
        };
        if ok.is_ok() {
            exe = from_wide(&buf);
        }
        if aumid.is_empty() {
            if let Some(get_aumid) = PFN_GET_APP_USER_MODEL_ID.get() {
                let mut len: u32 = 256;
                let mut ab = [0u16; 256];
                if unsafe { get_aumid(hproc, &mut len, PWSTR(ab.as_mut_ptr())) } == 0 {
                    aumid = from_wide(&ab);
                }
            }
        }
        let _ = unsafe { CloseHandle(hproc) };
    }
    w.aumid = aumid;
    w.exe = lower(&exe);
    // Deploy mengganti nama aetherfiles yang sedang berjalan menjadi "aetherfiles-before-deploy-*.exe";
    // jendela proses lama itu tetap milik ikon File Explorer (2026-11-19: ikon dok terpisah tanpa ikon).
    let dir = lower(&DIR.borrow());
    if let Some(name) = w.exe.strip_prefix(&format!("{}\\", dir)) {
        if name.starts_with("aetherfiles") && name.ends_with(".exe") && name != "aetherfiles.exe" {
            w.exe = format!("{}\\aetherfiles.exe", dir);
        }
    }
    if !w.aumid.is_empty() {
        w.retry = false;
    }
}

/// Identitas jendela `h` dari cache `WC`; entri baru dibuat bila belum ada (`WindowIdentity`).
/// Mengembalikan salinan, sehingga tidak ada borrow `WC` yang ditahan saat memanggil Win32.
pub fn window_identity(h: HWND) -> Option<WinInfo> {
    let found = WC.borrow().iter().position(|w| w.h == h);
    if let Some(i) = found {
        let mut info = {
            let mut list = WC.borrow_mut();
            list[i].seen = true;
            list[i].clone()
        };
        if info.retry {
            resolve_window(&mut info);
            if let Some(slot) = WC.borrow_mut().get_mut(i) {
                *slot = info.clone();
            }
        }
        return Some(info);
    }
    if WC.borrow().len() >= MAXWC as usize {
        return None;
    }
    let mut info = WinInfo {
        h,
        aumid: String::new(),
        exe: String::new(),
        seen: true,
        retry: false,
    };
    resolve_window(&mut info);
    WC.borrow_mut().push(info.clone());
    Some(info)
}

// ---------------------------------------------------------------- pencocokan & aplikasi berjalan (C 852–918)

/// Indeks aplikasi di `APPS` yang cocok dengan jendela `w` (`MatchApp`), atau `None`.
/// Urutan: AUMID persis, lalu AUMID berawalan "X." (mis. "MSEdge" vs "MSEdge.Profile"), lalu nama exe.
pub fn match_app(w: &WinInfo) -> Option<usize> {
    let apps = APPS.borrow();
    if !w.aumid.is_empty() {
        if let Some(i) = apps
            .iter()
            .position(|a| !a.aumid.is_empty() && a.aumid.eq_ignore_ascii_case(&w.aumid))
        {
            return Some(i);
        }
        if let Some(i) = apps.iter().position(|a| {
            let n = a.aumid.len();
            n > 0
                && w.aumid.get(..n).is_some_and(|p| p.eq_ignore_ascii_case(&a.aumid))
                && w.aumid.as_bytes().get(n) == Some(&b'.')
        }) {
            return Some(i);
        }
    }
    if !w.exe.is_empty() {
        if let Some(i) = apps.iter().position(|a| {
            !a.exe.is_empty() && a.exe == w.exe && (w.aumid.is_empty() || a.aumid.is_empty())
        }) {
            return Some(i);
        }
    }
    None
}

/// Programs that ran in this session, by (AUMID, exe, icon size): their name, launch target and icon.
static KNOWN_APPS: SyncCell<RefCell<Vec<((String, String, i32), App)>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Tambah aplikasi baru untuk jendela `h` dari identitas `w` (`AddRunningApp`).
/// Mengembalikan indeks baru, atau `None` bila `APPS` penuh.
pub fn add_running_app(w: &WinInfo, h: HWND) -> Option<usize> {
    if APPS.borrow().len() >= MAXAPPS as usize {
        return None;
    }
    // Entri dibangun lokal: tidak ada borrow APPS yang ditahan saat memanggil Win32/COM.
    let mut a = App {
        pin: -1,
        ..App::default()
    };
    a.aumid = copy_wide(&w.aumid, 256);
    a.exe = copy_wide(&w.exe, MAX_PATH);
    // Seen before in this session: name and icon without touching the disk.
    let key = (a.aumid.clone(), a.exe.clone(), src_px());
    let known = KNOWN_APPS.borrow().iter().find(|k| k.0 == key).map(|(_, k)| (k.name.clone(), k.launch.clone(), k.icon_name.clone(), k.icon.src.clone()));
    if let Some((name, launch, icon_name, src)) = known {
        (a.name, a.launch, a.icon_name, a.icon.src) = (name, launch, icon_name, src);
        let mut apps = APPS.borrow_mut();
        apps.push(a);
        return Some(apps.len() - 1);
    }
    if !a.aumid.is_empty() {
        let pn = copy_wide(&format!("shell:AppsFolder\\{}", a.aumid), 600);
        let item: Option<IShellItem> =
            unsafe { SHCreateItemFromParsingName(pcw(&to_wide_z(&pn)), None::<&IBindCtx>) }.ok();
        if let Some(si) = item {
            app_from_shell_item(&si, &mut a);
            if a.icon.src.is_some() {
                a.launch = pn.clone();
                a.icon_name = pn;
            }
        }
    }
    let afh = a.exe.contains("applicationframehost.exe");
    if a.icon.src.is_none() && !a.exe.is_empty() && !afh {
        a.icon.src = icon_from_exe_file(&a.exe, src_px());
        if a.icon.src.is_some() {
            a.icon_name = a.exe.clone();
        }
    }
    if a.name.is_empty() && !a.exe.is_empty() && !afh {
        match file_description(&a.exe, 128) {
            Some(d) => a.name = d,
            None => {
                let base = copy_wide(path_find_file_name(&a.exe), 128);
                a.name = path_remove_extension(&base);
            }
        }
    }
    if a.icon.src.is_none() {
        let hic = send_geticon(h, ICON_BIG)
            .or_else(|| class_hicon(h))
            .or_else(|| send_geticon(h, ICON_SMALL2));
        a.icon.src = hic.and_then(|hi| icon_from_hicon(hi, src_px()));
    }
    if a.icon.src.is_none() && !a.exe.is_empty() && !afh {
        a.icon.src = icon_from_parsing_name(&a.exe, src_px());
        if a.icon.src.is_some() {
            a.icon_name = a.exe.clone();
        }
    }
    if a.name.is_empty() {
        let mut buf = [0u16; 128];
        // SAFETY: buf hidup selama pemanggilan; GetWindowTextW menulis paling banyak 128 unit.
        unsafe { GetWindowTextW(h, &mut buf) };
        a.name = from_wide(&buf);
    }
    if a.launch.is_empty() && !afh {
        a.launch = copy_wide(&a.exe, 600);
    }
    // Only icons that belong to the program itself; a window's own icon can differ next time.
    if !a.icon_name.is_empty() && a.icon.src.is_some() {
        let copy = App {
            name: a.name.clone(),
            launch: a.launch.clone(),
            icon_name: a.icon_name.clone(),
            icon: Icon { src: a.icon.src.clone(), ..Icon::new() },
            ..App::default()
        };
        let mut k = KNOWN_APPS.borrow_mut();
        if k.len() >= 48 {
            k.remove(0);
        }
        k.push((key, copy));
    }
    let mut apps = APPS.borrow_mut();
    if apps.len() >= MAXAPPS as usize {
        return None;
    }
    apps.push(a);
    Some(apps.len() - 1)
}

/// Ikon jendela lewat `WM_GETICON` dengan batas 100 ms; `None` bila gagal atau bernilai 0.
fn send_geticon(h: HWND, which: u32) -> Option<HICON> {
    let mut r: usize = 0;
    // SAFETY: r hidup selama pemanggilan; SMTO_ABORTIFHUNG membatasi tunggu pada jendela yang hang.
    let ok = unsafe {
        SendMessageTimeoutW(
            h,
            WM_GETICON,
            WPARAM(which as usize),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            100,
            Some(&mut r as *mut usize),
        )
    };
    if ok.0 != 0 && r != 0 {
        Some(HICON(r as *mut c_void))
    } else {
        None
    }
}

/// Ikon kelas jendela (`GetClassLongPtrW(GCLP_HICON)`); `None` bila 0.
fn class_hicon(h: HWND) -> Option<HICON> {
    let v = unsafe { GetClassLongPtrW(h, GCLP_HICON) };
    if v == 0 {
        None
    } else {
        Some(HICON(v as *mut c_void))
    }
}

/// Ikon jendela `h` untuk Alt+Tab (`px` piksel): ICON_BIG, lalu ikon kelas, lalu ICON_SMALL2. HICON dari
/// `WM_GETICON`/kelas tidak dimiliki kita, jadi tidak di-DestroyIcon. None bila semuanya gagal.
pub fn window_icon_src(h: HWND, px: i32) -> Option<IWICBitmapSource> {
    let hi = send_geticon(h, ICON_BIG)
        .or_else(|| class_hicon(h))
        .or_else(|| send_geticon(h, ICON_SMALL2))?;
    icon_from_hicon(hi, px)
}

/// Muat ulang ikon aplikasi yang punya `icon_name` dan ikon catatan (`ReloadIcons`).
pub fn reload_icons() {
    KNOWN_APPS.borrow_mut().clear();
    // Snapshot metadata dulu agar tidak ada borrow APPS saat membuat ikon, dan agar perubahan mode AetherRS-only <-> Side-by-side langsung memperbarui ikon.
    let entries: Vec<(usize, String, String, String, String, String)> = APPS
        .borrow()
        .iter()
        .enumerate()
        .filter(|(_, a)| !a.icon_name.is_empty() || !a.aumid.is_empty() || !a.launch.is_empty())
        .map(|(i, a)| {
            (
                i,
                a.icon_name.clone(),
                a.aumid.clone(),
                a.launch.clone(),
                a.exe.clone(),
                a.name.clone(),
            )
        })
        .collect();
    for (i, icon_name, aumid, launch, exe, title) in entries {
        let target = if !aumid.is_empty() {
            format!("shell:AppsFolder\\{aumid}")
        } else if !launch.is_empty() {
            launch
        } else {
            icon_name.clone()
        };
        let repl_src = crate::apps::icon_exe_for_entry(&target, &exe, Some(&title))
            .and_then(|p| icon_from_exe_file(&p.to_string_lossy(), src_px()));
        let src = repl_src.or_else(|| {
            if !icon_name.is_empty() {
                icon_from_parsing_name(&icon_name, src_px())
            } else {
                icon_from_parsing_name(&target, src_px())
            }
        });
        let mut apps = APPS.borrow_mut();
        if let Some(a) = apps.get_mut(i) {
            icon_free(&mut a.icon);
            a.icon.src = src;
        }
    }
    let note = icon_from_parsing_name(NOTE_APP, icon_size());
    let mut ic = NOTE_ICON.borrow_mut();
    icon_free(&mut ic);
    ic.src = note;
}


