//! Searches as people type them, each with the file they want. All names are made up.
//!
//! A change of the scores is an improvement only when these numbers do not go down:
//! `cargo test -p aether-index quality -- --nocapture` prints them.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use super::read::Listing;
use super::{Ask, BULK, File, Index, NONE};
use crate::search::Query;

/// Folder, and what is in it. A folder comes after the one it is in. `!`: caches, packages and build output.
const FILES: &[(&str, &[&str])] = &[
    ("C:", &["pagefile.sys", "swapfile.sys"]),
    ("C:\\Users", &[]),
    ("C:\\Users\\sam", &["ntuser.ini"]),
    ("C:\\Users\\sam\\Desktop", &["To do.txt", "Budget 2025.xlsx", "Screenshot 2025-11-02.png", "Shopping list.txt", "Recycle me.docx"]),
    ("C:\\Users\\sam\\Documents", &[
        "Laporan Keuangan Bulanan.xlsx", "Laporan Keuangan Tahunan 2025.xlsx", "Data Laporan.docx", "Laporan Praktikum Fisika.docx",
        "Laporan.docx", "Curriculum Vitae.pdf", "CV Sam 2025.docx", "Resume final.docx", "Résumé.pdf", "Passport scan.pdf",
        "Meeting notes 2025-10-14.md", "Meeting notes 2025-11-18.md", "Contract house.pdf", "House insurance.pdf", "Tax return 2024.pdf",
        "Tax return 2025.pdf", "Letter to the bank.docx", "Recipe apple pie.docx", "Travel plan Japan.docx", "Password hints.txt",
    ]),
    ("C:\\Users\\sam\\Documents\\Skripsi", &[
        "Bab 1 Pendahuluan.docx", "Bab 2 Tinjauan Pustaka.docx", "Bab 3 Metode.docx", "Daftar Pustaka.docx", "Proposal Skripsi v2.docx",
        "Proposal Skripsi final.docx", "skripsi_final_revisi3.docx", "Slide sidang.pptx",
    ]),
    ("C:\\Users\\sam\\Documents\\Invoices", &["Invoice 1001.pdf", "Invoice 1002.pdf", "Invoice 1010.pdf", "invoice-template.docx", "Unpaid invoices.xlsx"]),
    ("C:\\Users\\sam\\Pictures", &["IMG_0412.jpg", "IMG_0413.jpg", "profile picture.png", "Wallpaper mountains.jpg", "family.jpg"]),
    ("C:\\Users\\sam\\Pictures\\2025 Bali", &["beach sunset.jpg", "beach.jpg", "temple.jpg", "IMG_0901.jpg", "Hotel booking.pdf"]),
    ("C:\\Users\\sam\\Pictures\\2024 Oslo", &["fjord.jpg", "snow.jpg", "IMG_0733.jpg"]),
    ("C:\\Users\\sam\\Music", &["Morning playlist.m3u", "Piano practice.mp3", "Summer mix.mp3"]),
    ("C:\\Users\\sam\\Videos", &["Birthday party.mp4", "screen recording.mp4", "Summer 2025.mp4"]),
    ("C:\\Users\\sam\\Downloads", &[
        "setup.exe", "VLC-3.0.21-win64.exe", "drivers.zip", "Invoice 1002 (1).pdf", "ebook rust.pdf", "node-v22.msi", "photo backup.zip",
        "Zoom_Installer.exe", "report.pdf",
    ]),
    ("C:\\Users\\sam\\AppData!", &[]),
    ("C:\\Users\\sam\\AppData\\Cache!", &["report.js", "beach.jpg", "invoice.tmp", "index.html", "readme.md", "laporan.dat"]),
    ("D:", &["Backup list.txt"]),
    ("D:\\Work", &["Quarterly report Q3.pptx", "Quarterly report Q4.pptx", "Team photo.jpg", "Org chart.vsdx", "Holiday calendar.xlsx", "MyReportDraft.docx"]),
    ("D:\\Work\\Clients", &["Client list.xlsx", "Acme contract.pdf", "Acme logo.svg", "Northwind contract.pdf"]),
    ("D:\\Work\\Рабочее", &["Отчёт за год.docx", "Договор.pdf", "Привет.txt"]),
    ("D:\\Work\\日本", &["東京メモ.txt", "写真.jpg", "旅行計画.docx"]),
    ("D:\\Code", &["README.md", "notes.txt"]),
    ("D:\\Code\\weather-app", &["package.json", "README.md", "tsconfig.json", "index.html"]),
    ("D:\\Code\\weather-app\\src", &["main.ts", "weatherService.ts", "weather_icons.svg", "settingsPage.tsx", "http-client.ts"]),
    ("D:\\Code\\weather-app\\build!", &["main.js", "weatherService.js", "index.html"]),
    ("D:\\Code\\game", &["Cargo.toml", "main.rs", "player_controller.rs", "level01.map", "level02.map", "level10.map"]),
    ("D:\\Games", &["Save game 12.sav", "Mods list.txt"]),
];

/// What is typed, and the path that is wanted without the folders that go without saying.
const WHOLE_WORDS: &[(&str, &str)] = &[
    ("laporan", "Documents\\Laporan.docx"),
    ("report", "Downloads\\report.pdf"),
    ("beach", "2025 Bali\\beach.jpg"),
    ("budget", "Desktop\\Budget 2025.xlsx"),
    ("passport", "Documents\\Passport scan.pdf"),
    ("readme", "Code\\README.md"),
    ("resume", "Documents\\Résumé.pdf"),
    ("setup", "Downloads\\setup.exe"),
    ("family", "Pictures\\family.jpg"),
    ("temple", "2025 Bali\\temple.jpg"),
    ("fjord", "2024 Oslo\\fjord.jpg"),
    ("notes", "Code\\notes.txt"),
    ("drivers", "Downloads\\drivers.zip"),
    ("cargo", "game\\Cargo.toml"),
    ("settings", "src\\settingsPage.tsx"),
    ("skripsi", "Documents\\Skripsi"),
    ("invoices", "Documents\\Invoices"),
    ("bali", "Pictures\\2025 Bali"),
    ("games", "D:\\Games"),
    ("clients", "Work\\Clients"),
    ("wallpaper", "Pictures\\Wallpaper mountains.jpg"),
    ("birthday", "Videos\\Birthday party.mp4"),
    ("договор", "Рабочее\\Договор.pdf"),
    ("ПРИВЕТ", "Рабочее\\Привет.txt"),
    ("写真", "日本\\写真.jpg"),
    ("東京", "日本\\東京メモ.txt"),
];

/// Later words of a name.
const LATER_WORDS: &[(&str, &str)] = &[
    ("pustaka", "Skripsi\\Daftar Pustaka.docx"),
    ("sidang", "Skripsi\\Slide sidang.pptx"),
    ("vitae", "Documents\\Curriculum Vitae.pdf"),
    ("insurance", "Documents\\House insurance.pdf"),
    ("japan", "Documents\\Travel plan Japan.docx"),
    ("apple", "Documents\\Recipe apple pie.docx"),
    ("bank", "Documents\\Letter to the bank.docx"),
    ("hints", "Documents\\Password hints.txt"),
    ("template", "Invoices\\invoice-template.docx"),
    ("unpaid", "Invoices\\Unpaid invoices.xlsx"),
    ("chart", "Work\\Org chart.vsdx"),
    ("calendar", "Work\\Holiday calendar.xlsx"),
    ("logo", "Clients\\Acme logo.svg"),
    ("northwind", "Clients\\Northwind contract.pdf"),
    ("sunset", "2025 Bali\\beach sunset.jpg"),
    ("booking", "2025 Bali\\Hotel booking.pdf"),
    ("playlist", "Music\\Morning playlist.m3u"),
    ("practice", "Music\\Piano practice.mp3"),
    ("recording", "Videos\\screen recording.mp4"),
    ("installer", "Downloads\\Zoom_Installer.exe"),
    ("controller", "game\\player_controller.rs"),
    ("icons", "src\\weather_icons.svg"),
    ("client", "Clients\\Client list.xlsx"),
    ("metode", "Skripsi\\Bab 3 Metode.docx"),
    ("год", "Рабочее\\Отчёт за год.docx"),
];

/// The first letters, as after two to four keys.
const BEGINNINGS: &[(&str, &str)] = &[
    ("lapo", "Documents\\Laporan.docx"),
    ("budg", "Desktop\\Budget 2025.xlsx"),
    ("pass", "Documents\\Passport scan.pdf"),
    ("shop", "Desktop\\Shopping list.txt"),
    ("quar", "Work\\Quarterly report Q3.pptx"),
    ("curr", "Documents\\Curriculum Vitae.pdf"),
    ("birt", "Videos\\Birthday party.mp4"),
    ("morn", "Music\\Morning playlist.m3u"),
    ("pack", "weather-app\\package.json"),
    ("tsc", "weather-app\\tsconfig.json"),
    ("vlc", "Downloads\\VLC-3.0.21-win64.exe"),
    ("zoo", "Downloads\\Zoom_Installer.exe"),
    ("ebo", "Downloads\\ebook rust.pdf"),
    ("fam", "Pictures\\family.jpg"),
    ("holi", "Work\\Holiday calendar.xlsx"),
    ("recy", "Desktop\\Recycle me.docx"),
    ("отч", "Рабочее\\Отчёт за год.docx"),
    ("旅行", "日本\\旅行計画.docx"),
];

/// With a slip of the fingers, or only the first letters of the words.
const COME_CLOSE: &[(&str, &str)] = &[
    ("lkb", "Documents\\Laporan Keuangan Bulanan.xlsx"),
    ("lkt", "Documents\\Laporan Keuangan Tahunan 2025.xlsx"),
    ("lapkeu", "Documents\\Laporan Keuangan Bulanan.xlsx"),
    ("oc", "Work\\Org chart.vsdx"),
    ("mrd", "Work\\MyReportDraft.docx"),
    ("budegt", "Desktop\\Budget 2025.xlsx"),
    ("pasport", "Documents\\Passport scan.pdf"),
    ("walpaper", "Pictures\\Wallpaper mountains.jpg"),
    ("quaterly report", "Work\\Quarterly report Q3.pptx"),
    ("curiculum", "Documents\\Curriculum Vitae.pdf"),
    ("brithday", "Videos\\Birthday party.mp4"),
    ("weathersevice", "src\\weatherService.ts"),
    ("shoping list", "Desktop\\Shopping list.txt"),
    ("recepi", "Documents\\Recipe apple pie.docx"),
];

/// Several words, in the order of the name, in another order, or partly the name of a folder.
const SEVERAL_WORDS: &[(&str, &str)] = &[
    ("laporan keuangan", "Documents\\Laporan Keuangan Bulanan.xlsx"),
    ("laporan 2025", "Documents\\Laporan Keuangan Tahunan 2025.xlsx"),
    ("keuangan tahunan", "Documents\\Laporan Keuangan Tahunan 2025.xlsx"),
    ("fisika laporan", "Documents\\Laporan Praktikum Fisika.docx"),
    ("data laporan", "Documents\\Data Laporan.docx"),
    ("tax 2025", "Documents\\Tax return 2025.pdf"),
    ("return 2024", "Documents\\Tax return 2024.pdf"),
    ("meeting 11", "Documents\\Meeting notes 2025-11-18.md"),
    ("notes meeting", "Documents\\Meeting notes 2025-10-14.md"),
    ("invoice 1002", "Invoices\\Invoice 1002.pdf"),
    ("invoice 1010", "Invoices\\Invoice 1010.pdf"),
    ("skripsi final", "Skripsi\\skripsi_final_revisi3.docx"),
    ("proposal final", "Skripsi\\Proposal Skripsi final.docx"),
    ("bab 2", "Skripsi\\Bab 2 Tinjauan Pustaka.docx"),
    ("daftar pustaka", "Skripsi\\Daftar Pustaka.docx"),
    ("beach bali", "2025 Bali\\beach.jpg"),
    ("bali beach", "2025 Bali\\beach.jpg"),
    ("bali hotel", "2025 Bali\\Hotel booking.pdf"),
    ("oslo snow", "2024 Oslo\\snow.jpg"),
    ("acme contract", "Clients\\Acme contract.pdf"),
    ("contract northwind", "Clients\\Northwind contract.pdf"),
    ("house contract", "Documents\\Contract house.pdf"),
    ("report q4", "Work\\Quarterly report Q4.pptx"),
    ("quarterly q3", "Work\\Quarterly report Q3.pptx"),
    ("weather readme", "weather-app\\README.md"),
    ("game main", "game\\main.rs"),
    ("weather main", "src\\main.ts"),
    ("weather service", "src\\weatherService.ts"),
    ("player controller", "game\\player_controller.rs"),
    ("summer 2025", "Videos\\Summer 2025.mp4"),
    ("summer mix", "Music\\Summer mix.mp3"),
    ("cv 2025", "Documents\\CV Sam 2025.docx"),
    ("to do", "Desktop\\To do.txt"),
    ("list client", "Clients\\Client list.xlsx"),
    ("отчёт год", "Рабочее\\Отчёт за год.docx"),
];

/// Words with filters, numbers and pieces from the middle of a name.
const FILTERS_AND_PIECES: &[(&str, &str)] = &[
    ("laporan ext:docx", "Documents\\Laporan.docx"),
    ("invoice ext:pdf", "Invoices\\Invoice 1001.pdf"),
    ("beach type:file", "2025 Bali\\beach.jpg"),
    ("skripsi type:folder", "Documents\\Skripsi"),
    ("report -quarterly", "Downloads\\report.pdf"),
    ("contract in:clients", "Clients\\Acme contract.pdf"),
    ("*.svg logo", "Clients\\Acme logo.svg"),
    ("0413", "Pictures\\IMG_0413.jpg"),
    ("0901", "2025 Bali\\IMG_0901.jpg"),
    ("level10", "game\\level10.map"),
    ("reportdraft", "Work\\MyReportDraft.docx"),
    ("revisi", "Skripsi\\skripsi_final_revisi3.docx"),
    ("win64", "Downloads\\VLC-3.0.21-win64.exe"),
    ("tahunan", "Documents\\Laporan Keuangan Tahunan 2025.xlsx"),
];

fn index() -> Index {
    let mut out = Index::default();
    let mut paths: Vec<&str> = Vec::new();
    for (n, (path, names)) in FILES.iter().enumerate() {
        let (path, bulk) = path.strip_suffix('!').map_or((*path, false), |p| (p, true));
        let (above, name) = path.rsplit_once('\\').unwrap_or(("", path));
        let parent = if above.is_empty() { NONE } else { paths.iter().position(|p| *p == above).expect(path) as u32 };
        let mut l = Listing { frn: n as u64 + 1, ..Default::default() };
        for name in *names {
            l.names.push_str(name);
            l.files.push(File { end: l.names.len() as u32, size: 1000, ..Default::default() });
        }
        out.push(parent, name, if bulk { BULK } else { 0 }, &l);
        paths.push(path);
    }
    assert!(out.sound());
    out.in_order()
}

/// The mean of 1 / place, and the part of the searches that has the file among the first ten.
fn quality(i: &Index, asked: &[(&str, &str)], missed: &mut Vec<String>) -> (f64, f64) {
    let (mut mean, mut first_ten) = (0.0, 0.0);
    for (typed, wanted) in asked {
        let h = i.find(&Ask { close: true, ..Ask::new(&Query::parse(typed), 200, Instant::now() + Duration::from_secs(60)) });
        let place = h.items.iter().position(|&it| i.path(it).to_string_lossy().ends_with(wanted)).map(|p| p + 1);
        if place != Some(1) {
            missed.push(format!("{typed:?}: {wanted} is {}", place.map_or("missing".into(), |p| format!("number {p}"))));
        }
        mean += place.map_or(0.0, |p| 1.0 / p as f64);
        first_ten += f64::from(place.is_some_and(|p| p <= 10));
    }
    (mean / asked.len() as f64, first_ten / asked.len() as f64)
}

#[test]
fn quality_of_the_order() {
    let i = index();
    let mut missed = Vec::new();
    let groups = BTreeMap::from([
        ("beginnings", BEGINNINGS),
        ("come close", COME_CLOSE),
        ("filters and pieces", FILTERS_AND_PIECES),
        ("later words", LATER_WORDS),
        ("several words", SEVERAL_WORDS),
        ("whole words", WHOLE_WORDS),
    ]);
    let all: Vec<(&str, f64, f64)> = groups.into_iter().map(|(name, asked)| (name, quality(&i, asked, &mut missed))).map(|(n, (a, b))| (n, a, b)).collect();
    for (name, mean, first_ten) in &all {
        println!("{name}: {mean:.3}, first ten {:.0} %", first_ten * 100.0);
    }
    println!("{}", missed.join("\n"));
    for (name, mean, first_ten) in all {
        assert!(first_ten == 1.0, "{name}: a file is not among the first ten\n{}", missed.join("\n"));
        assert!(mean >= 0.9, "{name}: {mean:.3}\n{}", missed.join("\n"));
    }
}
