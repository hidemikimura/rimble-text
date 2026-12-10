use super::*;

const HOME: &str = "/Users/someone";

fn home() -> Option<&'static Path> {
    Some(Path::new(HOME))
}

#[test]
fn a_saved_tab_shows_its_name_and_folder_under_home_as_tilde() {
    let item = entry("a.txt", Some(Path::new("/Users/someone/work/a.txt")), false, home());
    assert_eq!(item, PaletteItem { title: "a.txt".into(), shortcut: "~/work".into() });
}

#[test]
fn a_file_directly_in_home_shows_a_bare_tilde() {
    assert_eq!(entry("a.txt", Some(Path::new("/Users/someone/a.txt")), false, home()).shortcut, "~");
}

#[test]
fn a_folder_outside_home_is_shown_as_is() {
    assert_eq!(entry("hosts", Some(Path::new("/etc/hosts")), false, home()).shortcut, "/etc");
    assert_eq!(entry("hosts", Some(Path::new("/etc/hosts")), false, None).shortcut, "/etc");
}

#[test]
fn an_untitled_tab_has_no_folder() {
    assert_eq!(entry("無題", None, false, home()).shortcut, "");
}

#[test]
fn a_dirty_tab_is_marked() {
    assert_eq!(entry("a.txt", None, true, home()).title, "a.txt ●");
}

#[test]
fn a_long_folder_keeps_its_end() {
    let deep = format!("/{}/{}/a.txt", "x".repeat(60), "最後のフォルダ");
    let label = entry("a.txt", Some(Path::new(&deep)), false, home()).shortcut;
    assert_eq!(label.chars().count(), MAX_FOLDER_CHARS);
    assert!(label.starts_with(ELLIPSIS));
    assert!(label.ends_with("/最後のフォルダ"));
}
