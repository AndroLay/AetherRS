//! File Explorer as the "choose a file" window: filter parsing and the text handed to the Windows dialog.

use aether_rs::files::picker::{filter_exts, name_box_text};

#[test]
fn reads_the_types_an_app_accepts() {
    assert_eq!(filter_exts("Pictures (*.png;*.JPG)"), ["png", "jpg"]);
    assert_eq!(filter_exts("All Supported Types (*.pdf; *.docx)"), ["pdf", "docx"]);
    // "All files" and names without types must never hide anything.
    assert!(filter_exts("All files (*.*)").is_empty());
    assert!(filter_exts("Pictures (*.png;*.*)").is_empty());
    assert!(filter_exts("Pictures").is_empty());
}

#[test]
fn quotes_only_when_several_files_are_chosen() {
    let one = vec![r"C:\My files\a b.png".to_string()];
    assert_eq!(name_box_text(&one), r"C:\My files\a b.png");
    let two = vec![r"C:\a b.png".to_string(), r"D:\c.txt".to_string()];
    assert_eq!(name_box_text(&two), r#""C:\a b.png" "D:\c.txt""#);
}
