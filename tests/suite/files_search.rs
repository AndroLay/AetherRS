//! File Explorer search text.

use aether_rs::files::search::filters::toggle_filter;

#[test]
fn a_filter_replaces_the_same_kind_and_toggles_off() {
    assert_eq!(toggle_filter("report", "kind:document"), "report kind:document");
    assert_eq!(toggle_filter("report kind:document", "kind:picture"), "report kind:picture");
    assert_eq!(toggle_filter("report kind:document", "kind:document"), "report");
    assert_eq!(toggle_filter("report kind:document", "size:>100MB"), "report kind:document size:>100MB");
    assert_eq!(toggle_filter("size:>100MB", "size:>10MB"), "size:>10MB");
    assert_eq!(toggle_filter("", "date:this week"), "date:this week");
    assert_eq!(toggle_filter("date:this week", "date:this week"), "");
}
