use super::*;

#[test]
fn the_default_file_matches_the_default_values() {
    let defaults = parse_object(DEFAULT_SETTINGS).unwrap();
    let mut settings = Settings {
        font_size: 1.0,
        tab_size: 1,
        check_for_updates: false,
        color_scheme: String::new(),
        tab_bar_tab_width: 1.0,
        syntax_max_file_mb: 1.0,
        ..Settings::default()
    };
    for (key, value) in &defaults {
        apply(&mut settings, key, value).unwrap();
    }
    assert_eq!(settings, Settings::default());
    assert_eq!(defaults.len(), 10);
}

#[test]
fn user_settings_override_the_defaults() {
    let loaded = load(Some("// コメント\n{\n\t\"font_size\": 18, /* 途中 */ \"translate_tabs_to_spaces\": false,\n}"));
    assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
    assert_eq!(loaded.settings.font_size, 18.0);
    assert_eq!(loaded.settings.indent_unit(), "\t");
    assert_eq!(loaded.settings.tab_size, 4);
}

#[test]
fn empty_or_comment_only_files_change_nothing() {
    assert_eq!(load(Some("")), load(None));
    assert_eq!(load(Some("  // なし\n")).problems, Vec::<String>::new());
    assert_eq!(load(Some(USER_SETTINGS_TEMPLATE)), load(None));
}

#[test]
fn bad_items_keep_their_defaults_and_are_reported() {
    let loaded = load(Some(r#"{"font_size": 200, "tab_size": "4", "colour": 1, "json_indent": 2}"#));
    assert_eq!(loaded.settings.font_size, 14.0);
    assert_eq!(loaded.settings.tab_size, 4);
    assert_eq!(loaded.settings.json_indent, Indent::Spaces(2));
    assert_eq!(loaded.problems.len(), 3);
    assert!(loaded.problems.iter().any(|p| p.contains("「colour」という設定はありません")));
}

#[test]
fn syntax_errors_point_at_the_line_and_column() {
    let loaded = load(Some("{\n\t\"font_size\": 1あ\n}"));
    assert_eq!(loaded.settings, Settings::default());
    assert_eq!(loaded.problems.len(), 1);
    assert!(loaded.problems[0].starts_with("2 行 "), "{}", loaded.problems[0]);
    assert_eq!(load(Some("[1]")).problems, vec!["最上位は { } で囲んだオブジェクトにしてください".to_owned()]);
}

#[test]
fn color_scheme_takes_a_file_name() {
    let loaded = load(Some(r#"{ "color_scheme": "Packages/User/Rimble Light" }"#));
    assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
    assert_eq!(loaded.settings.color_scheme, "Rimble Light.sublime-color-scheme");
    let loaded = load(Some(r#"{ "color_scheme": "" }"#));
    assert_eq!(loaded.problems.len(), 1);
    assert_eq!(loaded.settings.color_scheme, crate::color_scheme::DEFAULT_SCHEME);
}

#[test]
fn syntax_max_file_mb_accepts_zero_and_rejects_negative() {
    let loaded = load(Some(r#"{"syntax_max_file_mb": 0}"#));
    assert!(loaded.problems.is_empty());
    assert_eq!(loaded.settings.syntax_max_bytes(), 0);
    let loaded = load(Some(r#"{"syntax_max_file_mb": -1, "tab_size": 8}"#));
    assert_eq!(loaded.problems.len(), 1);
    assert_eq!(load(Some(r#"{"syntax_max_file_mb": 64}"#)).problems.len(), 1, "大きすぎる値は受け付けない");
    assert_eq!(loaded.settings.syntax_max_bytes(), 2 * 1024 * 1024);
}
