//! Unit tests for pure logic across AetherRS apps (Calculator, Disk Cleanup, System Tools, Apps registry metadata).

use std::path::PathBuf;
use aether_rs::admin::data::{list_devices, list_registry, list_services, list_volumes, RegRoot};
use aether_rs::apps::{default_apps_uri, ALL_APPS, APPS, PHOTOS};
use aether_rs::calc::engine::{fmt_num, fmt_with_commas, CalcEngine, ConvKind, Mode, Op, Radix};
use aether_rs::cleanup::scan::{clean_selected, fmt_bytes, scan_categories};

#[test]
fn calc_standard_arithmetic_and_div_zero() {
    let mut e = CalcEngine::new();
    for ch in "123".chars() {
        e.input_digit(ch);
    }
    e.apply_op(Op::Add);
    for ch in "456".chars() {
        e.input_digit(ch);
    }
    e.equals();
    assert_eq!(e.display, "579");

    e.apply_op(Op::Div);
    e.input_digit('0');
    e.equals();
    assert!(e.error.is_some());
}

#[test]
fn calc_scientific_and_programmer_and_converter() {
    let mut e = CalcEngine::new();
    e.mode = Mode::Scientific;
    e.input_digit('5');
    e.unary("fact");
    assert_eq!(e.display, "120");

    e.clear_all();
    e.mode = Mode::Programmer;
    e.radix = Radix::Hex;
    e.input_digit('F');
    e.input_digit('F');
    assert_eq!(e.prog_val, 255);
    assert_eq!(e.fmt_radix(e.prog_val, Radix::Bin), "11111111");

    e.clear_all();
    e.mode = Mode::Converter;
    e.conv_kind = ConvKind::Temperature;
    e.conv_from = 0; // C
    e.conv_to = 1; // F
    for ch in "100".chars() {
        e.input_digit(ch);
    }
    assert!((e.convert_result() - 212.0).abs() < 1e-6);

    assert_eq!(fmt_with_commas("1234567.89"), "1,234,567.89");
    assert_eq!(fmt_num(2.5), "2.5");
}

#[test]
fn cleanup_sandbox_scan_dry_run_and_clean() {
    assert_eq!(fmt_bytes(0), "0 B");
    assert_eq!(fmt_bytes(2048), "2.0 KB");
    assert_eq!(fmt_bytes(5 * 1024 * 1024), "5.0 MB");

    let sb: PathBuf = std::env::temp_dir().join(format!("aetherrs_unit_sb_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&sb);
    std::fs::create_dir_all(sb.join("Temp")).unwrap();
    std::fs::create_dir_all(sb.join("Cache")).unwrap();
    std::fs::create_dir_all(sb.join("Logs")).unwrap();
    std::fs::write(sb.join("Temp").join("a.tmp"), vec![b'x'; 1024]).unwrap();
    std::fs::write(sb.join("Cache").join("b.db"), vec![b'y'; 2048]).unwrap();
    std::fs::write(sb.join("Logs").join("c.log"), vec![b'z'; 512]).unwrap();

    let cats = scan_categories("C:\\", Some(&sb));
    assert_eq!(cats.len(), 3);
    assert_eq!(cats[0].bytes, 1024);
    assert_eq!(cats[1].bytes, 2048);
    assert_eq!(cats[2].bytes, 512);
    assert!(cats[0].checked && cats[1].checked && !cats[2].checked);

    // Dry run must NOT delete files.
    let dry = clean_selected(&cats, true);
    assert_eq!(dry.freed_bytes, 3072);
    assert_eq!(dry.deleted_files, 2);
    assert!(sb.join("Temp").join("a.tmp").is_file());

    // Real clean inside isolated temp sandbox deletes only checked categories.
    let real = clean_selected(&cats, false);
    assert_eq!(real.freed_bytes, 3072);
    assert!(!sb.join("Temp").join("a.tmp").exists());
    assert!(!sb.join("Cache").join("b.db").exists());
    assert!(sb.join("Logs").join("c.log").is_file());

    let _ = std::fs::remove_dir_all(&sb);
}

#[test]
fn admin_live_queries_and_app_table_invariants() {
    assert!(!list_volumes().is_empty());
    assert!(!list_services().is_empty());
    assert!(!list_devices().is_empty());
    let (subs, vals) = list_registry(RegRoot::Hklm, "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
    assert!(!subs.is_empty() || !vals.is_empty());

    let mut keys = std::collections::HashSet::new();
    for a in ALL_APPS {
        assert!(keys.insert(a.key), "duplicate app key {}", a.key);
        assert!(a.exe.ends_with(".exe"));
    }
    assert!(APPS.len() >= 3);
    assert!(default_apps_uri(&PHOTOS).contains("AetherRS%20Photos"));
}

#[test]
fn photos_rotate_and_flip_bgra() {
    // 2x1 image: left pixel = R(10), right pixel = R(20)
    let px = vec![1, 2, 10, 255, 3, 4, 20, 255];
    let (r90, w90, h90) = aether_rs::photos::transform_bgra(&px, 2, 1, 1, false);
    assert_eq!((w90, h90), (1, 2));
    assert_eq!(&r90[0..4], &[1, 2, 10, 255]);
    assert_eq!(&r90[4..8], &[3, 4, 20, 255]);

    let (flipped, wf, hf) = aether_rs::photos::transform_bgra(&px, 2, 1, 0, true);
    assert_eq!((wf, hf), (2, 1));
    assert_eq!(&flipped[0..4], &[3, 4, 20, 255]);
    assert_eq!(&flipped[4..8], &[1, 2, 10, 255]);
}

#[test]
fn media_subtitles_and_m3u_playlists() {
    use aether_rs::media::extras::{active_subtitle, parse_m3u_str, parse_subtitles};

    let srt = "1\r\n00:00:01,500 --> 00:00:04,000\r\n<i>Hello</i> world\r\n\r\n2\r\n00:00:05,000 --> 00:00:08,250\r\nSecond line\r\n";
    let cues = parse_subtitles(srt);
    assert_eq!(cues.len(), 2);
    assert_eq!(active_subtitle(&cues, 2.0), Some("Hello world"));
    assert_eq!(active_subtitle(&cues, 4.5), None);
    assert_eq!(active_subtitle(&cues, 6.0), Some("Second line"));

    let vtt = "WEBVTT\n\n00:02.000 --> 00:05.500\nWebVTT cue\n";
    let vc = parse_subtitles(vtt);
    assert_eq!(vc.len(), 1);
    assert_eq!(active_subtitle(&vc, 3.0), Some("WebVTT cue"));

    let m3u = "#EXTM3U\n#EXTINF:123,Song\ntrack1.mp3\nhttps://example.com/stream.mp3\n";
    let base = std::path::Path::new(r"C:\Music");
    let items = parse_m3u_str(m3u, base);
    assert_eq!(items.len(), 2);
    assert!(items[0].ends_with("track1.mp3"));
    assert_eq!(items[1], "https://example.com/stream.mp3");
}

#[test]
fn fastsearch_query_matcher_and_installer_bundle_roundtrip() {
    use aether_rs::fastsearch::filter_query_matches;
    use aether_rs::installer::{pack_bundle, read_embedded_bundle};

    assert!(filter_query_matches("main.rs", "c:\\proj\\src", "*.rs proj"));
    assert!(!filter_query_matches("main.txt", "c:\\proj\\src", "*.rs"));
    assert!(filter_query_matches("cargo.toml", "c:\\proj", "toml"));

    let sb = std::env::temp_dir().join(format!("aetherrs_pkg_unit_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&sb);
    std::fs::create_dir_all(&sb).unwrap();
    let stub = sb.join("aethersetup.exe");
    let out = sb.join("AetherRS-Setup.exe");
    std::fs::write(&stub, b"MZ_FAKE_STUB_HEADER_12345").unwrap();
    std::fs::write(sb.join("aethershell.exe"), b"SHELL_PAYLOAD").unwrap();
    std::fs::write(sb.join("aethercalc.exe"), b"CALC_PAYLOAD_DATA").unwrap();

    let count = pack_bundle(&stub, &sb, &out).unwrap();
    assert_eq!(count, 2);
    let meta = read_embedded_bundle(&out).expect("bundle trailer must parse");
    assert_eq!(meta.stub_size, 25);
    assert_eq!(meta.entries.len(), 2);
    assert_eq!(meta.entries[0].name, "aethershell.exe");
    assert_eq!(meta.entries[0].size, 13);
    assert_eq!(meta.entries[1].name, "aethercalc.exe");
    assert_eq!(meta.entries[1].size, 17);

    // Repacking from an already-packed exe must strip the old trailer cleanly.
    let out2 = sb.join("AetherRS-Setup-repack.exe");
    let count2 = pack_bundle(&out, &sb, &out2).unwrap();
    assert_eq!(count2, 2);
    assert_eq!(std::fs::metadata(&out).unwrap().len(), std::fs::metadata(&out2).unwrap().len());

    let _ = std::fs::remove_dir_all(&sb);
}

#[test]
fn explorer_address_bar_word_boundaries() {
    use aether_rs::fm_logic::{w12_edit_next_word, w12_edit_prev_word};

    let path: Vec<u16> = r"C:\Users\demo\Projects\aether-shell-rust".encode_utf16().collect();
    // Ctrl+Backspace / Ctrl+Left stepping back segment by segment:
    let p1 = w12_edit_prev_word(&path, path.len());
    assert_eq!(String::from_utf16_lossy(&path[..p1]), r"C:\Users\demo\Projects\aether-shell-");
    let p2 = w12_edit_prev_word(&path, p1);
    assert_eq!(String::from_utf16_lossy(&path[..p2]), r"C:\Users\demo\Projects\aether-");
    let p3 = w12_edit_prev_word(&path, p2);
    assert_eq!(String::from_utf16_lossy(&path[..p3]), r"C:\Users\demo\Projects\");
    let p4 = w12_edit_prev_word(&path, p3);
    assert_eq!(String::from_utf16_lossy(&path[..p4]), r"C:\Users\demo\");
    let p5 = w12_edit_prev_word(&path, p4);
    assert_eq!(String::from_utf16_lossy(&path[..p5]), r"C:\Users\");
    let p6 = w12_edit_prev_word(&path, p5);
    assert_eq!(String::from_utf16_lossy(&path[..p6]), r"C:\");
    let p7 = w12_edit_prev_word(&path, p6);
    assert_eq!(p7, 0);

    // Ctrl+Delete / Ctrl+Right stepping forward segment by segment:
    let n1 = w12_edit_next_word(&path, 0);
    assert_eq!(String::from_utf16_lossy(&path[n1..]), r"Users\demo\Projects\aether-shell-rust");
    let n2 = w12_edit_next_word(&path, n1);
    assert_eq!(String::from_utf16_lossy(&path[n2..]), r"demo\Projects\aether-shell-rust");
    let n3 = w12_edit_next_word(&path, n2);
    assert_eq!(String::from_utf16_lossy(&path[n3..]), r"Projects\aether-shell-rust");

    // Plain words with spaces (search box):
    let words: Vec<u16> = "hello   world".encode_utf16().collect();
    assert_eq!(w12_edit_prev_word(&words, words.len()), 8);
    assert_eq!(w12_edit_prev_word(&words, 8), 0);
    assert_eq!(w12_edit_next_word(&words, 0), 8);
    assert_eq!(w12_edit_next_word(&words, 8), words.len());
}

#[test]
fn settings_parse_active_power_plan() {
    use aether_rs::aether_settings::model::parse_active_power_plan;

    let sample = "Power Scheme GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Balanced)\r\n";
    assert_eq!(parse_active_power_plan(sample).as_deref(), Some("Balanced"));

    let perf = "Power Scheme GUID: 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c  (High performance)";
    assert_eq!(parse_active_power_plan(perf).as_deref(), Some("High performance"));

    assert_eq!(parse_active_power_plan("no parens here"), None);
    assert_eq!(parse_active_power_plan("Power Scheme GUID: ()"), None);
}

#[test]
fn taskmgr_affinity_mask_helpers() {
    use aether_rs::taskmgr::actions::{half_affinity_mask, toggle_affinity_bit};

    // 8-core system mask: 0b1111_1111
    let sys = 0xFFusize;
    assert_eq!(toggle_affinity_bit(sys, sys, 0), Some(0xFE));
    assert_eq!(toggle_affinity_bit(0x01, sys, 0), None); // cannot leave 0 CPUs
    assert_eq!(toggle_affinity_bit(0x01, sys, 2), Some(0x05));
    assert_eq!(toggle_affinity_bit(0x01, sys, 9), None); // out of sys_mask

    assert_eq!(half_affinity_mask(0xFF, false), 0x0F);
    assert_eq!(half_affinity_mask(0xFF, true), 0xF0);
    assert_eq!(half_affinity_mask(0x01, false), 0x01);
    assert_eq!(half_affinity_mask(0x01, true), 0x01);
}

#[test]
fn photos_crop_bgra_region() {
    use aether_rs::photos::crop_bgra;

    // 4x3 image where pixel (x, y) stores [x, y, x+y, 255]
    let mut px = Vec::with_capacity(4 * 3 * 4);
    for y in 0..3u8 {
        for x in 0..4u8 {
            px.extend_from_slice(&[x, y, x + y, 255]);
        }
    }
    let (out, ow, oh) = crop_bgra(&px, 4, 3, 1, 1, 2, 2).expect("valid crop");
    assert_eq!((ow, oh), (2, 2));
    assert_eq!(&out[0..4], &[1, 1, 2, 255]);
    assert_eq!(&out[4..8], &[2, 1, 3, 255]);
    assert_eq!(&out[8..12], &[1, 2, 3, 255]);
    assert_eq!(&out[12..16], &[2, 2, 4, 255]);

    // Clamping past edge succeeds with clamped width/height
    let (_, cw, ch) = crop_bgra(&px, 4, 3, 3, 2, 10, 10).expect("clamped crop");
    assert_eq!((cw, ch), (1, 1));

    // Invalid regions return None
    assert!(crop_bgra(&px, 4, 3, 4, 0, 1, 1).is_none());
    assert!(crop_bgra(&px, 4, 3, 0, 0, 0, 1).is_none());
}

#[test]
fn openwith_filter_matches_name_and_subtitle() {
    use aether_rs::files::openwith::{footer_labels, matches_app_filter};

    assert!(matches_app_filter("AetherRS Notepad", "aethernotepad.exe", ""));
    assert!(matches_app_filter("AetherRS Notepad", "aethernotepad.exe", "note"));
    assert!(matches_app_filter("Visual Studio Code", "Code.exe", "CODE.EXE"));
    assert!(!matches_app_filter("AetherRS Photos", "aetherphotos.exe", "vlc"));

    assert_eq!(footer_labels(true), ("Always", "Just once"));
    assert_eq!(footer_labels(false), ("Close", "Browse Microsoft Store"));
}

#[test]
fn governor_config_profiles_and_ini() {
    use aether_rs::gov_logic::{GovernorConfig, GovernorProfile, GB};

    let def = GovernorConfig::default();
    assert_eq!(def.profile, GovernorProfile::Balanced);
    assert_eq!(def.tier_for(3 * GB, 5), 0);
    assert_eq!(def.tier_for(2 * GB, 5), 1);
    assert_eq!(def.tier_for(GB, 5), 2);
    assert_eq!(def.tier_for(8 * GB, 12), 1);

    let ini = "\
[shell]
theme=dark

[governor]
profile=aggressive
eco_qos=0
mem_priority=1
gpu_priority=0
interval=10
";
    let cfg = GovernorConfig::from_ini_str(ini);
    assert_eq!(cfg.profile, GovernorProfile::Aggressive);
    assert!(!cfg.eco_qos);
    assert!(cfg.mem_priority);
    assert!(!cfg.gpu_priority);
    assert_eq!(cfg.interval_sec, 10);
    assert_eq!(cfg.tier_for(3 * GB, 2), 1);
    assert_eq!(cfg.tier_for(8 * GB, 8), 1);

    let off = GovernorConfig::from_ini_str("[governor]\nprofile=off\n");
    assert_eq!(off.profile, GovernorProfile::Off);
    assert_eq!(off.tier_for(512 * 1024 * 1024, 99), 0);
}

#[test]
fn settings_search_synonyms_and_schema_defaults() {
    use aether_rs::aether_settings::model::{matches, pages, Kind};

    let all = pages();
    let found = |q: &str| -> Vec<&'static str> {
        all.iter()
            .flat_map(|p| p.items.iter().filter(move |i| matches(p, i, q)).map(|i| i.title))
            .collect()
    };
    assert!(found("dark mode").contains(&"Theme"));
    assert!(found("startup").contains(&"Start with Windows"));
    assert!(found("screenshot folder").contains(&"Save screenshots to"));
    assert!(found("transparency").contains(&"Opacity"));
    assert!(found("xyzzy plugh").is_empty());

    // Defaults must match what the shell reads when the key is missing.
    let notch = all.iter().find(|p| p.id == "notch").expect("notch page exists");
    let only = notch.items.iter().find(|i| i.key == "notchonly").expect("notchonly row");
    assert!(matches!(only.kind, Kind::Toggle { def: true }));
    let op = notch.items.iter().find(|i| i.key == "notchopacity").expect("notchopacity row");
    assert!(matches!(op.kind, Kind::Slider { min: 20, .. }));
}

#[test]
fn settings_performance_page_exposes_explorer_taskmgr_and_ram() {
    use aether_rs::aether_settings::model::{
        pages, startup_command_for, AppMod, Kind, LiveSwitch, ModuleId, ModuleMode, ALL_APP_MODS,
    };

    let all = pages();
    // Home is the default landing page with unified single On/Off switches + SmartModule selectors
    let home = all.first().expect("home page is first");
    assert_eq!(home.id, "home");
    assert!(home.items.iter().any(|i| matches!(i.kind, Kind::SmartModule(ModuleId::Shell))));
    assert!(home.items.iter().any(|i| matches!(i.kind, Kind::LiveToggle(LiveSwitch::Startup))));
    assert!(home.items.iter().any(|i| matches!(i.kind, Kind::SmartPreset)));
    assert!(home.items.iter().any(|i| matches!(i.kind, Kind::SmartModule(ModuleId::Files))));
    assert!(home.items.iter().any(|i| matches!(i.kind, Kind::SmartModule(ModuleId::App(AppMod::TaskMgr)))));
    assert!(home.items.iter().any(|i| matches!(i.kind, Kind::LiveToggle(LiveSwitch::Governor))));

    // Verify ModuleMode INI parsing defaults to Replace (AetherRS only) for maximum RAM savings
    assert_eq!(ModuleMode::from_ini(None), ModuleMode::Replace);
    assert_eq!(ModuleMode::from_ini(Some("replace")), ModuleMode::Replace);
    assert_eq!(ModuleMode::from_ini(Some("sidebyside")), ModuleMode::SideBySide);
    assert_eq!(ModuleMode::Replace.as_index(), 0);
    assert_eq!(ModuleMode::SideBySide.as_index(), 1);

    // Every single built-in app on the Apps page must expose the unified SmartModule control
    let apps = all.iter().find(|p| p.id == "apps").expect("apps page exists");
    for &m in ALL_APP_MODS {
        assert!(
            apps.items.iter().any(|i| matches!(i.kind, Kind::SmartModule(ModuleId::App(x)) if x == m)),
            "missing SmartModule row for {:?}",
            m
        );
    }

    assert!(aether_rs::shell::start::is_hidden_start_entry("AetherRS On"));
    assert!(aether_rs::shell::start::is_hidden_start_entry("AetherRS Off"));
    assert!(aether_rs::shell::start::is_hidden_start_entry("aetherrs penuh"));
    assert!(!aether_rs::shell::start::is_hidden_start_entry("AetherRS"));
    assert!(!aether_rs::shell::start::is_hidden_start_entry("AetherRS Task Manager"));
    assert!(!aether_rs::shell::start::is_hidden_start_entry("File Explorer"));

    let dir = std::path::Path::new(r"C:\AetherRS");
    assert_eq!(startup_command_for(dir, false), r#""C:\AetherRS\aethershell.exe""#);
    assert_eq!(startup_command_for(dir, true), r#""C:\AetherRS\aetherboot.exe" --switch --login"#);

    let perf = all.iter().find(|p| p.id == "performance").expect("performance page exists");
    // Module rows live on one page each (plus the essentials on Home), so search never lists them twice there.
    assert!(!perf.items.iter().any(|i| matches!(i.kind, Kind::SmartPreset | Kind::SmartModule(_))));
    let files = all.iter().find(|p| p.id == "files").expect("files page exists");
    assert!(files.items.iter().any(|i| matches!(i.kind, Kind::SmartModule(ModuleId::Files))));
    // Every page has unique rows, and sliders take part in "Reset this page".
    for p in &all {
        let mut seen = std::collections::HashSet::new();
        assert!(p.items.iter().all(|i| seen.insert(i.title)), "duplicate row title on {}", p.id);
        assert!(p.items.iter().filter(|i| matches!(i.kind, Kind::Slider { .. })).all(|i| i.resettable()));
    }
    assert!(perf.items.iter().any(|i| matches!(i.kind, Kind::LiveToggle(LiveSwitch::Governor))));
    assert!(perf.items.iter().any(|i| i.sec == "governor" && i.key == "profile"));
    assert!(perf.items.iter().any(|i| i.sec == "governor" && i.key == "eco_qos"));
    assert!(perf.items.iter().any(|i| i.sec == "governor" && i.key == "mem_priority"));
    assert!(perf.items.iter().any(|i| i.sec == "governor" && i.key == "gpu_priority"));

    // Verify popup menu outside-click hit-test helper boundaries (left/top inclusive, right/bottom exclusive)
    assert!(aether_rs::shell::core_c3::point_in_rect_bounds(10, 20, 10, 20, 200, 300));
    assert!(aether_rs::shell::core_c3::point_in_rect_bounds(199, 299, 10, 20, 200, 300));
    assert!(!aether_rs::shell::core_c3::point_in_rect_bounds(9, 20, 10, 20, 200, 300));
    assert!(!aether_rs::shell::core_c3::point_in_rect_bounds(200, 20, 10, 20, 200, 300));
    assert!(!aether_rs::shell::core_c3::point_in_rect_bounds(50, 300, 10, 20, 200, 300));

    // Verify desktop icon free-position persistence and nearest-free-slot snapping
    {
        use std::collections::{BTreeMap, HashSet};
        use aether_rs::shell::desk_icons::{find_free_slot, parse_icon_slots, serialize_icon_slots};

        let mut slots = BTreeMap::new();
        slots.insert("c:\\users\\me\\desktop\\notes.txt".to_string(), (3, 2));
        slots.insert("::{645ff040-5081-101b-9f08-00aa002f954e}".to_string(), (0, 0));
        let raw = serialize_icon_slots(&slots);
        let parsed = parse_icon_slots(&raw);
        assert_eq!(parsed.get("c:\\users\\me\\desktop\\notes.txt"), Some(&(3, 2)));
        assert_eq!(parsed.get("::{645ff040-5081-101b-9f08-00aa002f954e}"), Some(&(0, 0)));

        let mut occ = HashSet::new();
        occ.insert((2, 2));
        assert_eq!(find_free_slot((2, 3), 10, 8, &occ), (2, 3));
        let snapped = find_free_slot((2, 2), 10, 8, &occ);
        assert_ne!(snapped, (2, 2));
        assert_eq!((snapped.0 - 2).abs() + (snapped.1 - 2).abs(), 1);
    }

    // Verify Win+V clipboard history deduplication, cap, and preview escaping
    {
        use aether_rs::shell::winx::{clip_history_push, clip_preview};

        assert_eq!(clip_preview("  Hello\r\n  A & B  "), "Hello A && B");
        let mut h = Vec::new();
        clip_history_push(&mut h, "   ".into(), 3);
        assert!(h.is_empty());
        clip_history_push(&mut h, "first".into(), 3);
        clip_history_push(&mut h, "second".into(), 3);
        clip_history_push(&mut h, "first".into(), 3);
        assert_eq!(h, vec!["first".to_string(), "second".to_string()]);
        clip_history_push(&mut h, "third".into(), 2);
        assert_eq!(h, vec!["third".to_string(), "first".to_string()]);
    }
}
