//! File Explorer as the "choose a file" window: filter parsing and the text handed to the Windows dialog.

use aether_rs::files::picker::{filter_exts, name_box_text, save_path, type_exts, with_type};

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

#[test]
fn a_typed_name_becomes_a_full_path() {
    let dir = r"C:\Docs";
    assert_eq!(save_path(dir, " report.txt "), Ok(r"C:\Docs\report.txt".into()));
    assert_eq!(save_path(dir, r#""my file.txt""#), Ok(r"C:\Docs\my file.txt".into()));
    assert_eq!(save_path(dir, r"sub\a.txt"), Ok(r"C:\Docs\sub\a.txt".into()));
    assert_eq!(save_path(dir, r"D:\else\a.txt"), Ok(r"D:\else\a.txt".into()));
    for bad in ["", "   ", "a?b", "a|b", r"sub\a*b"] {
        assert!(save_path(dir, bad).is_err(), "{bad:?}");
    }
    // This PC, search results and other places that are not a folder.
    assert!(save_path("shell:MyComputerFolder", "a.txt").is_err());
}

#[test]
fn another_type_changes_a_known_ending_only() {
    let known: Vec<String> = ["png", "jpg"].map(String::from).to_vec();
    assert_eq!(with_type("photo.png", "jpg", &known).as_deref(), Some("photo.jpg"));
    assert_eq!(with_type("photo.jpg", "jpg", &known), None);
    assert_eq!(with_type("v1.2 notes", "jpg", &known), None);
    assert_eq!(with_type("photo", "jpg", &known), None);
}

/// Windows hides the endings while "File name extensions" are hidden; only the name of the type is left.
#[test]
fn types_are_understood_without_their_endings() {
    let has = |t: &str, e: &str| type_exts(t).contains(&e.to_string());
    assert!(has("Image Files", "png") && has("Image Files", "webp") && !has("Image Files", "mp4"));
    assert!(has("Images and videos", "jpg") && has("Images and videos", "mp4"));
    assert_eq!(type_exts("PDF Document"), ["pdf"]);
    assert_eq!(type_exts("JPG File"), ["jpg"]);
    assert_eq!(type_exts("Pictures (*.png)"), ["png"]);
    assert!(has("Microsoft Word Document", "docx"));
    // Unknown or open-ended: nothing may be hidden.
    for t in ["All files", "All Files (*.*)", "Custom Files", "All supported image files", "Project File", "Secret stuff", ""] {
        assert!(type_exts(t).is_empty(), "{t:?}");
    }
}

#[test]
fn a_suggested_name_keeps_its_hidden_ending() {
    use aether_rs::files::picker::folder_for_suggestion;
    assert_eq!(folder_for_suggestion(r"C:\Docs\new", "new"), Some(r"C:\Docs"));
    assert_eq!(folder_for_suggestion(r"C:\new", "new"), Some(r"C:\"));
    // Typed by the person, or lent by another file: it goes in as it is.
    assert_eq!(folder_for_suggestion(r"C:\Docs\other", "new"), None);
    assert_eq!(folder_for_suggestion(r"C:\Docs\new.txt", "new"), None);
    assert_eq!(folder_for_suggestion(r"C:\Docs\new", ""), None);
}
