//! Adversarial / fuzz-style robustness tests for AetherRS zero-dependency parsers
//! (Blueprint 0.7.1 Temuan #3: malformed input, deep nesting, huge counts, invalid UTF-8/escapes).

#[test]
fn widget_sdk_parser_survives_malformed_and_deep_nesting() {
    use aether_widget_sdk::WidgetEnvelope;
    let deep_open = "{".repeat(512) + &"}".repeat(512);
    let cases = [
        "",
        "   ",
        "null",
        "[]",
        "{",
        r#"{"id":"x","body":[{"kind":"text","text":"\uZZZZ"}]}"#,
        r#"{"id":"","body":[{"kind":"canvas","ops":[{"op":"rect","x":999999999999999999999}]}]}"#,
        deep_open.as_str(),
    ];
    for c in cases {
        let _ = WidgetEnvelope::parse_json_line(c); // must never panic
    }
}

#[test]
fn ical_parser_survives_malformed_and_extreme_recurrences() {
    let nasty = "\
BEGIN:VCALENDAR\r\n\
BEGIN:VEVENT\r\n\
SUMMARY:Broken\r\n\
DTSTART:NOTADATE\r\n\
RRULE:FREQ=DAILY;INTERVAL=0;COUNT=999999999\r\n\
EXDATE:garbage,20261399T999999Z\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
DTSTART:20260101T000000Z\r\n\
RRULE:FREQ=WEEKLY;BYDAY=99ZZ,-999MO;INTERVAL=0\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";
    let evs = aether_ical::parse_ics(
        nasty,
        &|_| 0,
        aether_ical::CalDate::new(2026, 1, 1),
        aether_ical::CalDate::new(2026, 1, 31),
    );
    assert!(evs.len() < 1000, "bounded expansion even on malformed INTERVAL=0");
}

#[test]
fn agent_json_parser_survives_adversarial_inputs() {
    use aether_rs::agent::json::Json;
    let deep_arr = "[".repeat(400) + &"]".repeat(400);
    let cases = [
        "",
        "{",
        "[1,2,",
        r#"{"a":"\uD800"}"#,
        r#"{"n":1e999999}"#,
        deep_arr.as_str(),
    ];
    for c in cases {
        let _ = Json::parse(c); // must return Err cleanly, never panic
    }
}

#[test]
fn theme_parser_rejects_executables_and_invalid_values() {
    use aether_rs::aether_settings::model::themes::{file_name, picture_kind, read};
    assert_eq!(picture_kind(b"MZ\x90\x00\x03\x00"), None);
    assert_eq!(picture_kind(b""), None);
    assert_eq!(read("not a theme header\nshell.theme = dark"), None);
    let safe = file_name("../../../Windows/System32/cmd.exe");
    assert!(!safe.contains('\\') && !safe.contains('/') && !safe.contains(':'));
    assert!(safe.starts_with("Theme "));
}
