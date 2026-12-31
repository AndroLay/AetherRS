//! Integration & unit tests for Tahap 6: Store & Add-ons (`X1–X13`, `P4`).

use aether_shell_core::addons::addon_sandbox::{
    allow_desktop_control, ExternalSurfaceDesc, is_protected_surface, probe_appcontainer, should_use_replacement,
    SURFACE_FALLBACK_TIMEOUT_MS,
};
use aether_shell_core::addons::addon_store::{
    AddonKind, check_file_policy, install_package_into, list_installed_in, pack_directory,
    rollback_addon_in, Rule, RuleAction, safe_zip_path, scaffold_addon, STORE_CATALOG, step, SystemSnapshot, Trigger,
    uninstall_addon_in, validate_package,
};
use aether_shell_core::addons::{allows, CIRCUIT_MAX_FAILURES, CircuitBreaker, Extra, Place, Program};
use aether_widget_sdk::{safe_rel_asset_path, CanvasOp, WidgetEnvelope, WidgetEvent, WidgetNode, WidgetSpec};

#[test]
fn x1_x2_widget_v2_protocol_roundtrip_and_safety_guards() {
    // v1 backwards compatibility still parses cleanly
    let v1 = r#"{"v":1,"op":"upsert","id":"legacy-1","title":"Legacy","nodes":[{"type":"text","text":"Hi"}]}"#;
    assert!(WidgetEnvelope::parse_json_line(v1).is_ok());

    // v2 nodes: canvas, image, input, toggle, slider, select + two-way event serialization
    let mut spec = WidgetSpec::new("dev-panel", "Dev Panel");
    spec.nodes.push(WidgetNode::Canvas {
        w: 200,
        h: 60,
        ops: vec![
            CanvasOp::RoundRect { x: 4.0, y: 4.0, w: 100.0, h: 20.0, r: 6.0, accent: true, fill: true },
            CanvasOp::Circle { cx: 140.0, cy: 20.0, r: 10.0, accent: false, fill: true },
        ],
    });
    spec.nodes.push(WidgetNode::Input {
        id: "note".into(),
        placeholder: "Quick note".into(),
        value: "hello".into(),
        max_len: 100,
    });
    spec.nodes.push(WidgetNode::Toggle { id: "calm".into(), label: "Calm".into(), checked: true });
    spec.nodes.push(WidgetNode::Slider {
        id: "vol".into(),
        label: "Gain".into(),
        min: 0.0,
        max: 100.0,
        value: 42.0,
        unit: "%".into(),
    });
    spec.nodes.push(WidgetNode::Select {
        id: "mode".into(),
        label: "Mode".into(),
        value: "a".into(),
        options: vec![("a".into(), "Alpha".into()), ("b".into(), "Beta".into())],
    });
    let line = WidgetEnvelope::Upsert(spec.clone()).to_json_line();
    let parsed = WidgetEnvelope::parse_json_line(&line).expect("v2 envelope must parse");
    match parsed {
        WidgetEnvelope::Upsert(s) => {
            assert_eq!(s.id, "dev-panel");
            assert_eq!(s.nodes.len(), 5);
        }
        _ => panic!("expected Upsert"),
    }

    // Security checks: path traversal rejected, password inputs rejected
    assert_eq!(safe_rel_asset_path("icons/a.png"), Some("icons/a.png".into()));
    assert_eq!(safe_rel_asset_path("../secret.png"), None);
    assert_eq!(safe_rel_asset_path("C:\\Windows\\win.ini"), None);
    let pw = r#"{"v":2,"op":"upsert","id":"bad","title":"Bad","nodes":[{"type":"input","id":"p","password":true}]}"#;
    if let Ok(WidgetEnvelope::Upsert(s)) = WidgetEnvelope::parse_json_line(pw) {
        assert!(s.nodes.is_empty(), "password inputs must be dropped");
    }

    let ev = WidgetEvent::Change { widget: "dev-panel".into(), control: "calm".into(), value: "false".into() };
    assert!(ev.to_json_line().contains(r#""v":2"#));
    assert!(ev.to_json_line().contains(r#""event":"change""#));
}

#[test]
fn x3_x10_granular_permissions_and_circuit_breaker() {
    // Legacy "1" permits Desktop & Notch, NEVER silently permits Search or Desktop Control!
    assert!(allows(Some("1"), Place::Desktop));
    assert!(allows(Some("1"), Place::Notch));
    assert!(!allows(Some("1"), Place::Search));
    assert!(!allows(Some("1"), Place::ControlDesktop));

    // Explicit opt-in scope enables Search
    assert!(allows(Some("desktop.widget,search.provider"), Place::Search));
    assert!(!allows(Some("desktop.widget,search.provider"), Place::ControlDesktop));
    assert!(!allows(Some("0"), Place::Desktop));

    // Circuit breaker trips at 3 failures inside 5 minutes, resets outside window
    let mut cb = CircuitBreaker::default();
    assert!(!cb.record("demo", 1_000));
    assert!(!cb.record("demo", 2_000));
    assert!(cb.record("demo", 3_000));
    assert_eq!(cb.count("demo", 3_000), CIRCUIT_MAX_FAILURES);
    assert_eq!(cb.count("demo", 400_000), 0);
}

/// The place of a program and its two switches are three entries: one never answers for another.
#[test]
fn the_switches_of_a_program_have_entries_of_their_own() {
    let p = Program { name: "Demo".into(), path: "C:\\Demo\\demo.exe".into() };
    let (links, alerts) = (Extra::Links.key(&p), Extra::Alerts.key(&p));
    assert_eq!(links, format!("{}-links", p.key()));
    assert_eq!(alerts, format!("{}-alerts", p.key()));
}

#[test]
fn x4_x6_x8_package_pack_validate_install_rollback_and_revocation() {
    let base = std::env::temp_dir().join(format!("aether-t6-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let src = base.join("src_pack");
    let root = base.join("installed");
    let pkg1 = base.join("demo-v1.aetheraddon");
    let pkg2 = base.join("demo-v2.aetheraddon");

    // X8 scaffold -> X4 pack -> verify -> install -> upgrade -> rollback -> clean uninstall
    scaffold_addon(&src, "test.calm-pack", "data", "ps").expect("scaffold");
    let m1 = pack_directory(&src, &pkg1).expect("pack v1");
    assert_eq!(m1.version, "1.0.0");
    assert!(!m1.files_sha256.is_empty());

    let bytes1 = std::fs::read(&pkg1).unwrap();
    // Revoked package must be blocked
    assert!(validate_package(&bytes1, &["test.calm-pack".into()]).is_err());
    // Normal install succeeds
    let inst1 = install_package_into(&bytes1, &root, false).expect("install v1");
    assert_eq!(inst1.version, "1.0.0");
    assert_eq!(list_installed_in(&root).len(), 1);

    // Upgrade to v2.0.0 -> rollback back to v1.0.0
    let m2_json = std::fs::read_to_string(src.join("addon.json")).unwrap().replace("1.0.0", "2.0.0");
    std::fs::write(src.join("addon.json"), m2_json).unwrap();
    pack_directory(&src, &pkg2).expect("pack v2");
    let bytes2 = std::fs::read(&pkg2).unwrap();
    let inst2 = install_package_into(&bytes2, &root, false).expect("install v2");
    assert_eq!(inst2.version, "2.0.0");
    assert!(list_installed_in(&root)[0].1, "rollback snapshot must exist");

    let rolled = rollback_addon_in("test.calm-pack", &root).expect("rollback");
    assert_eq!(rolled.version, "1.0.0");

    // Policy rejects executable inside data-only add-on & system DLL redistribution
    assert!(check_file_policy("payload.exe", AddonKind::Data).is_err());
    assert!(check_file_policy("icons/imageres.dll", AddonKind::Data).is_err());
    assert_eq!(safe_zip_path("../evil.txt"), None);

    // Clean uninstall leaves zero files
    uninstall_addon_in("test.calm-pack", &root).expect("uninstall");
    assert!(list_installed_in(&root).is_empty());
    assert!(STORE_CATALOG.len() >= 8);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn x9_data_only_if_x_then_y_rules_engine() {
    let rules = vec![
        Rule {
            id: "r1".into(),
            name: "Low battery".into(),
            enabled: true,
            trigger: Trigger::BatteryBelow(20),
            action: RuleAction::LiveWallPause,
        },
        Rule {
            id: "r2".into(),
            name: "Night dark".into(),
            enabled: true,
            trigger: Trigger::TimeRange { start_min: 22 * 60, end_min: 6 * 60 },
            action: RuleAction::ThemeDark,
        },
        Rule {
            id: "r3".into(),
            name: "Disabled rule".into(),
            enabled: false,
            trigger: Trigger::FullscreenApp,
            action: RuleAction::DndOn,
        },
    ];
    let snap = SystemSnapshot {
        battery_pct: Some(15),
        on_ac: false,
        minute_of_day: 23 * 60 + 30,
        fullscreen: true,
        dnd: false,
        metered: false,
    };
    let mut met = Vec::new();
    let s = step(&rules, &snap, &mut met, "");
    assert_eq!(s.start, vec![RuleAction::LiveWallPause, RuleAction::ThemeDark]);
    assert!(s.end.is_empty());

    // A rule acts when its condition begins, not at every look.
    let s = step(&rules, &snap, &mut met, "livewall_pause");
    assert!(s.start.is_empty() && s.end.is_empty());

    // The charger: what lasts ends, the dark theme stays.
    let charged = SystemSnapshot { on_ac: true, minute_of_day: 12 * 60, ..snap };
    let s = step(&rules, &charged, &mut met, "livewall_pause");
    assert!(s.start.is_empty());
    assert_eq!(s.end, vec![RuleAction::LiveWallPause]);

    // A rule that was switched off while it held something lets go of it.
    assert_eq!(step(&[], &snap, &mut met, "dnd_on").end, vec![RuleAction::DndOn]);

    // After a restart nothing began, so there is no message, and what is held is not done twice.
    let told = [Rule { action: RuleAction::Notify("hi".into()), ..rules[0].clone() }];
    assert!(step(&told, &snap, &mut Vec::new(), "").start.is_empty());
    assert!(step(&rules[..1], &snap, &mut Vec::new(), "livewall_pause").start.is_empty());
}

#[test]
fn x5_x11_x12_x13_sandbox_probe_and_stage2_gates() {
    // X5: real Windows AppContainer API probe executes cleanly without leaving stray profiles
    let probe = probe_appcontainer();
    assert!(probe.supported, "Windows 10/11 exports AppContainer APIs: {}", probe.notes);

    // X11: desktop control strictly requires desktop.control scope and non-safe-mode
    assert!(!allow_desktop_control(Some("1"), "window.tile", false));
    assert!(allow_desktop_control(Some("desktop.control"), "window.tile", false));
    assert!(!allow_desktop_control(Some("desktop.control"), "window.tile", true));
    assert!(!allow_desktop_control(Some("desktop.control"), "unknown.cmd", false));

    // X12: validated surface bounds
    let s = ExternalSurfaceDesc::validated("author.surf", "main", 4000, 10, 99).unwrap();
    assert_eq!(s.width, 1280);
    assert_eq!(s.height, 32);
    assert_eq!(s.max_fps, 30);

    // X13: emergency recovery can NEVER be replaced; slow handler triggers 500ms fallback
    assert!(is_protected_surface("recovery"));
    assert!(is_protected_surface("switch_to_windows"));
    assert!(is_protected_surface("ctrl+alt+shift+backspace"));
    assert!(!is_protected_surface("start"));
    let exe = std::env::current_exe().unwrap();
    assert!(should_use_replacement(false, Some(&exe), Some(120)));
    assert!(!should_use_replacement(false, Some(&exe), Some(SURFACE_FALLBACK_TIMEOUT_MS + 1)));
    assert!(!should_use_replacement(true, Some(&exe), Some(50)));
}
