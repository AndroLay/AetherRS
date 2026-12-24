//! Windows' event logs (src/admin/events.rs).

use aether_rs::admin::events::*;

const XML: &str = "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='Microsoft-Windows-Kernel-Power' Guid='{331c3b3a}'/><EventID>41</EventID><Version>9</Version><Level>1</Level><TimeCreated SystemTime='2026-12-22T18:05:01.1234567Z'/><EventRecordID>77</EventRecordID><Channel>System</Channel></System><EventData><Data Name='BugcheckCode'>0</Data><Data Name='Empty'/><Data>R&amp;D &lt;x&gt;</Data></EventData></Event>";

#[test]
fn an_event_is_understood() {
    let e = parse(XML).unwrap();
    assert_eq!((e.level, e.id, e.number), (Level::Critical, 41, 77));
    assert_eq!((e.source.as_str(), e.log.as_str()), ("Microsoft-Windows-Kernel-Power", "System"));
    assert_eq!(e.message, "BugcheckCode: 0\nR&D <x>");
    assert!(parse("<Event></Event>").is_none() && parse("").is_none());
}

#[test]
fn wishes_become_a_question() {
    assert_eq!(question(&Wish::default()), "*");
    let w = Wish { level: Some(Level::Error), hours: Some(2), id: Some(41), source: "Disk".into(), between: None };
    assert_eq!(question(&w), "*[System[(Level=1 or Level=2) and EventID=41 and Provider[@Name='Disk'] and TimeCreated[timediff(@SystemTime) <= 7200000]]]");
    // Nothing typed can change the question.
    assert_eq!(question(&Wish { source: "x' or '1'='1".into(), ..Default::default() }), "*");
}

#[test]
fn times_go_both_ways() {
    for t in ["1970-01-01T00:00:00.000Z", "2024-02-29T23:59:59.000Z", "2026-12-24T03:00:21.000Z", "2100-03-01T00:00:00.000Z"] {
        assert_eq!(written(seconds(t).unwrap()), t);
    }
    assert_eq!(seconds("2026-12-24T03:00:21.026Z"), Some(1_798_081_221));
    assert_eq!(seconds("nonsense"), None);
}

#[test]
fn repeated_events_are_one_line() {
    let e = parse(XML).unwrap();
    let mut other = e.clone();
    other.id = 42;
    let g = together(&[e.clone(), other, e.clone(), e]);
    assert_eq!(g.iter().map(|x| (x.0.id, x.1)).collect::<Vec<_>>(), [(41, 3), (42, 1)]);
}

#[test]
fn the_real_logs_can_be_read() {
    let l = logs();
    assert_eq!(l.first().map(String::as_str), Some("System"));
    assert!(l.len() > 50);
    let e = read("System", &Wish::default(), 20, &|| true).expect("readable without administrator rights");
    // By their numbers: the clock may have been set back in between, as on a build server that just started.
    assert!(!e.is_empty() && e.windows(2).all(|w| w[0].number > w[1].number), "newest first");
    assert!(e.iter().filter(|x| !x.message.is_empty()).count() * 2 > e.len(), "most have a message");
    assert!(read("There-Is-No/Such-Log", &Wish::default(), 5, &|| true).is_err());
}
