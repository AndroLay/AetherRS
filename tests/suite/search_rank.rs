//! File search matching (`aether_index::search`) with realistic names. Pure: no index, no disk.
//! Run with `cargo test --test search_rank`.

use aether_index::search::{About, Passed, Query, rank};
use aether_shell_core::search::{
    choice_points, habit_add, habit_points, w12_search_build_fields, w12_search_fuzzy, w12_search_make_query,
    w12_search_score, W12SearchQuery,
};

/// Is `name` in folder `dir` found with `query`?
fn hit(name: &str, dir: &str, query: &str) -> bool {
    hit_with_size(name, dir, 0, query)
}

fn hit_with_size(name: &str, dir: &str, size: u64, query: &str) -> bool {
    let q = Query::parse(query);
    q.words().iter().all(|w| w.is_in(name) || w.is_in(dir))
        && q.passes(name, About { size, ..Default::default() }, || dir.into(), || false) == Passed::Yes
}

#[test]
fn prefix_and_substring_match() {
    assert!(hit("Visual Studio Code.lnk", r"C:\ProgramData", "visual"));
    assert!(hit("Visual Studio Code.lnk", r"C:\ProgramData", "code"));
    assert!(hit("Visual Studio Code.lnk", r"C:\ProgramData", "studio code"));
    assert!(!hit("Visual Studio Code.lnk", r"C:\ProgramData", "notepad"));
}

#[test]
fn every_token_must_match() {
    assert!(hit("Laporan Keuangan 2026.xlsx", r"D:\Kerja", "laporan 2026"));
    assert!(!hit("Laporan Keuangan 2026.xlsx", r"D:\Kerja", "laporan 2025"));
}

#[test]
fn folder_text_also_matches() {
    assert!(hit("main.rs", r"D:\Developer\Projects\AetherRS\src", "aetherrs"));
}

#[test]
fn accents_fold_both_ways() {
    assert!(hit("Résumé.pdf", r"C:\Users\Documents", "resume"));
    assert!(hit("resume.docx", r"C:\Users\Documents", "RÉSUMÉ"));
    assert!(hit("Ñandú notes.txt", r"C:\Users", "nandu"));
    assert!(hit("cafe.txt", r"C:\Users", "café"));
    assert!(!hit("Resume.pdf", r"C:\Users", "rezume"));
}

#[test]
fn indonesian_names_match_by_word() {
    assert!(hit("Dokumen Penting Kantor.docx", r"D:\Berkas", "penting"));
    assert!(hit("Tugas Akhir_v2 final.pdf", r"D:\Kuliah", "tugas akhir"));
    assert!(hit("Rekap Gaji Juni-2026.xlsx", r"D:\HRD", "gaji 2026"));
    assert!(!hit("Rekap Gaji Juni-2026.xlsx", r"D:\HRD", "gajih"));
}

#[test]
fn numbers_match_literally() {
    assert!(hit("Laporan 2026.pdf", r"D:\", "2026"));
    assert!(!hit("Laporan 2026.pdf", r"D:\", "2025"));
    assert!(hit("Win11 setup.iso", r"D:\", "11"));
}

#[test]
fn typos_are_not_matched() {
    // Substring matching only: a one-letter typo is a miss by design, prefixes still work.
    assert!(hit("Visual Studio Code.lnk", r"C:\", "cod"));
    assert!(!hit("Visual Studio Code.lnk", r"C:\", "coed"));
}

#[test]
fn empty_query_matches_everything() {
    assert!(hit("anything", "dir", ""));
    assert!(hit("anything", "dir", "   "));
}

#[test]
fn negative_and_extension_operators() {
    assert!(hit("code.txt", r"C:\", "code -exe"));
    assert!(!hit("code.exe", r"C:\", "code -exe"));
    assert!(hit("a.pdf", r"C:\", "*.pdf"));
    assert!(!hit("a.pdfx", r"C:\", "*.pdf"));
    assert!(hit("main.rs", r"C:\", "ext:rs,toml"));
    assert!(!hit("main.md", r"C:\", "ext:rs,toml"));
    assert!(hit("main.rs", r"C:\proj\src", "*.rs proj"));
    assert!(hit("cargo.toml", r"C:\proj", "toml"));
}

#[test]
fn quoted_phrase_keeps_word_order() {
    assert!(hit("laporan keuangan.pdf", r"C:\", "\"laporan keuangan\""));
    assert!(!hit("keuangan laporan.pdf", r"C:\", "\"laporan keuangan\""));
}

#[test]
fn size_operator_uses_stored_size() {
    assert!(hit_with_size("disk.iso", r"C:\", 2 * 1024 * 1024 * 1024, "size:>1gb"));
    assert!(!hit_with_size("note.txt", r"C:\", 512, "size:>1mb"));
}

/// Start-menu score (`search.rs`) of an app or setting name for `query`; 0 means no match.
fn app_score(name: &str, query: &str) -> i32 {
    let fields = w12_search_build_fields(name).unwrap_or_default();
    let mut q = W12SearchQuery::default();
    w12_search_make_query(query, &mut q);
    w12_search_score(&fields.lower, &fields.initials, Some(&q), None, None)
}

#[test]
fn app_tiers_order_exact_prefix_word_start_acronym_contains() {
    let exact = app_score("Code", "code");
    let prefix = app_score("Code Runner", "code");
    let word = app_score("Visual Studio Code", "code");
    let acronym = app_score("Visual Studio Code", "vsc");
    let contains = app_score("Visual Studio Code", "ual");
    assert!(exact > prefix, "exact {exact} prefix {prefix}");
    assert!(prefix > word, "prefix {prefix} word {word}");
    assert!(word > acronym, "word {word} acronym {acronym}");
    assert!(acronym > contains, "acronym {acronym} contains {contains}");
    assert!(contains > 0);
}

#[test]
fn several_words_count_one_by_one() {
    let (starts, half, middle) = (app_score("Disk Cleanup", "clean disk"), app_score("Disk Cleanup", "up disk"), app_score("Disk Cleanup", "up isk"));
    assert!(starts > half && half > middle && middle > 0, "{starts} {half} {middle}");
    assert!(starts < app_score("Disk Cleanup", "dc"));
    assert_eq!(app_score("Disk Cleanup", "disk paint"), 0);
}

#[test]
fn acronym_matches_initials_of_words() {
    assert!(app_score("Visual Studio Code", "vsc") > 0);
    assert!(app_score("Microsoft Edge", "me") > 0);
    assert_eq!(app_score("Notepad", "xyz"), 0);
}

#[test]
fn app_names_fold_latin_accents_both_ways() {
    assert!(app_score("Résumé Builder", "resume") > 0);
    assert!(app_score("Resume Builder", "résumé") > 0);
    assert!(app_score("Ñandú Tools", "nandu") > 0);
    assert!(app_score("Café", "cafe") > 0);
}

#[test]
fn app_names_match_indonesian_words_and_numbers() {
    assert!(app_score("Laporan Keuangan 2026", "laporan keu") > 0);
    assert!(app_score("Pengaturan Tampilan", "tampilan") > 0);
    assert!(app_score("Windows Update 2026", "2026") > 0);
}

#[test]
fn every_word_counts_for_the_place_of_a_file() {
    let of = |typed: &str, name: &str| rank(name, Query::parse(typed).words(), false);
    // From the best to the worst.
    let orders: [(&str, &[&str]); 8] = [
        ("readme", &["readme.md", "readme first.txt", "my readme.txt", "myreadme.txt", "notes.txt"]),
        ("tax 2025", &["Tax 2025.pdf", "Tax 2025 copy.pdf", "Tax return 2025.pdf", "Syntax 2025.pdf", "2025.pdf"]),
        ("weather service", &["weather-service.ts", "weather-service-test.ts", "service for the weather.txt", "weather.txt"]),
        ("RÉSUMÉ", &["resume.docx", "Résumé final.docx", "my resume.docx"]),
        // Words that only a capital letter or a digit shows.
        ("report", &["report.pdf", "MyReportDraft.docx", "myreportdraft.docx"]),
        ("server", &["server.log", "HTTPServer.rs", "observers.rs"]),
        ("2025", &["2025.pdf", "summer2025.mp4", "120250.dat"]),
        ("budget 2025", &["Budget2025.xlsx", "Budget 2025 v2.xlsx", "Budget plan 2025.xlsx"]),
    ];
    for (typed, names) in orders {
        for two in names.windows(2) {
            assert!(of(typed, two[0]) < of(typed, two[1]), "{typed:?}: {} before {}", two[0], two[1]);
        }
    }
    assert_eq!(of("readme", "README"), of("readme", "readme.md"));
    let bulk = rank("tax 2025.pdf", Query::parse("tax 2025").words(), true);
    assert!(bulk >= of("tax 2025", "syntax 12025.pdf"), "caches come after the user's own files");
}

fn slip(name: &str, typed: &str) -> i32 {
    let f = w12_search_build_fields(name).unwrap();
    let mut q = W12SearchQuery::default();
    w12_search_make_query(typed, &mut q);
    w12_search_fuzzy(&f.lower, &q)
}

#[test]
fn a_slip_of_the_finger_is_forgiven() {
    for (name, typed) in [
        ("Calculator", "clacul"),        // swapped
        ("Calculator", "calculater"),    // wrong letter
        ("Notepad", "notpad"),           // missing
        ("Spotify", "sppotify"),         // one too many
        ("Visual Studio Code", "studoi"), // later word
        ("WhatsApp", "whastapp"),
    ] {
        assert!(slip(name, typed) > 0, "{typed} should find {name}");
    }
    for (name, typed) in [("Calculator", "cal"), ("Calendar", "paint"), ("Notepad", "motepad"), ("Paint", "point it"), ("Maps", "mail")] {
        assert_eq!(slip(name, typed), 0, "{typed} should not find {name}");
    }
    // Closer is better, and always below a real match.
    assert!(slip("Calculator", "calculatr") > slip("Calculator", "calclatr"));
    assert!(slip("Calculator", "clacul") < 400 - 60);
}

#[test]
fn favourites_rise_but_do_not_take_over() {
    let day = 20_800.0;
    let opened = |times: usize| (0..times).fold(None, |h, _| Some(habit_add(h, day))).unwrap();
    assert!(habit_points(opened(20), day) > habit_points(opened(1), day));
    assert!(habit_points(opened(3), day) > habit_points(opened(3), day + 30.0));
    assert_eq!(habit_points(opened(5), day + 365.0), 0, "forgotten apps");
    // The start of the name (840 and up) stays above a favourite that matches in the middle (at most 400).
    assert!(400 + habit_points(opened(1000), day) < 840);
}

#[test]
fn an_opening_counts_half_after_a_month() {
    let day = 20_800.0;
    let once = habit_add(None, day);
    // Two openings a month ago are worth one of today, in whichever order they are added.
    let twice_before = habit_add(Some(habit_add(None, day - 30.0)), day - 30.0);
    assert!((twice_before - once).abs() < 0.001);
    let (a, b) = (habit_add(Some(once), day - 45.0), habit_add(Some(habit_add(None, day - 45.0)), day));
    assert!((a - b).abs() < 0.001 && a > once);
}

#[test]
fn what_was_chosen_before_comes_first_for_the_same_words() {
    let day = 20_800.0;
    let once = habit_add(None, day);
    // A name with the word further on (640) passes one that starts with it (840 and up) after a second choice.
    assert!(640 + choice_points(once, day) < 840);
    assert!(640 + choice_points(habit_add(Some(once), day), day) > 900);
    assert!(choice_points(once, day + 90.0) < 40);
}
