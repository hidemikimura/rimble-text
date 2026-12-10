use super::*;

fn stroke(text: &str) -> Stroke {
    Stroke::parse(text).unwrap()
}

#[test]
fn strokes_parse_modifiers_and_named_keys() {
    let s = stroke("super+shift+L");
    assert_eq!((s.key.as_str(), s.command, s.shift, s.control, s.option), ("l", true, true, false, false));
    assert_eq!(stroke("ctrl+shift+up").key, "\u{F700}");
    assert_eq!(stroke("super++").key, "+");
    assert_eq!(stroke("super+plus").key, "+");
    assert_eq!(stroke("super+,").key, ",");
    assert_eq!(stroke("escape").key, "\u{1B}");
    assert!(Stroke::parse("hyper+a").is_err());
    assert!(Stroke::parse("super+ab").is_err());
}

#[test]
fn events_become_strokes() {
    assert_eq!(Stroke::from_event("L", true, false, false, true), Some(stroke("super+shift+l")));
    assert_eq!(Stroke::from_event("\u{F701}", false, true, false, true), Some(stroke("ctrl+shift+down")));
    assert_eq!(Stroke::from_event("\u{8}", false, false, true, false), Some(stroke("alt+backspace")));
    assert_eq!(Stroke::from_event("\u{19}", false, false, false, true), Some(stroke("shift+tab")));
    assert_eq!(Stroke::from_event("\t", false, false, false, true), Some(stroke("shift+tab")));
    assert_eq!(Stroke::from_event("", true, false, false, false), None);
}

#[test]
fn the_default_keymap_is_valid_and_has_the_chord() {
    let loaded = load(None);
    assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
    let keymap = loaded.keymap;
    assert_eq!(keymap, defaults());
    assert_eq!(keymap.lookup(&[stroke("super+k")]), Lookup::Prefix);
    let Lookup::Command(binding) = keymap.lookup(&[stroke("super+k"), stroke("super+d")]) else { panic!() };
    assert_eq!(binding.command, "skipOccurrence:");
    assert_eq!(keymap.menu_key("selectNextOccurrence:", 0), Some(&stroke("super+d")));
    assert_eq!(keymap.menu_key("selectTabByNumber:", 3), Some(&stroke("super+3")));
    assert_eq!(keymap.menu_key("skipOccurrence:", 0), None);
    assert_eq!(keymap.lookup(&[stroke("super+j")]), Lookup::None);
}

#[test]
fn user_bindings_override_and_noop_removes() {
    let user = r#"[
        { "keys": ["super+d"], "command": "duplicateLine:" },
        { "keys": ["super+shift+l"], "command": "noop" },
        { "keys": ["super+l"], "command": "splitSelectionIntoLines:" },
    ]"#;
    let loaded = load(Some(user));
    assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
    let keymap = loaded.keymap;
    assert_eq!(keymap.menu_key("selectNextOccurrence:", 0), None);
    assert_eq!(keymap.menu_key("duplicateLine:", 0), Some(&stroke("super+d")));
    assert_eq!(keymap.menu_key("splitSelectionIntoLines:", 0), Some(&stroke("super+l")));
    assert_eq!(keymap.lookup(&[stroke("super+shift+l")]), Lookup::None);
}

#[test]
fn bad_bindings_are_reported_and_skipped() {
    let user = r#"[
        { "keys": ["super+x"], "command": "cut" },
        { "keys": [], "command": "copy:" },
        { "command": "copy:" },
        "super+y",
        { "keys": ["super+y"], "command": "redo:", "tag": "a" },
        { "keys": ["super+u"], "command": "undo:" },
    ]"#;
    let loaded = load(Some(user));
    assert_eq!(loaded.problems.len(), 5, "{:?}", loaded.problems);
    assert!(loaded.problems[0].starts_with("1 番目の割り当て: "));
    assert_eq!(loaded.keymap.menu_key("undo:", 0), Some(&stroke("super+u")));
    assert_eq!(load(Some("{}")).problems, vec!["最上位は [ ] で囲んだ配列にしてください".to_owned()]);
}

#[test]
fn shifted_letters_become_uppercase_menu_keys_without_the_shift_flag() {
    assert_eq!(stroke("super+shift+p").menu_equivalent(), ("P".to_owned(), false));
    assert_eq!(stroke("super+p").menu_equivalent(), ("p".to_owned(), false));
    assert_eq!(stroke("super+shift+]").menu_equivalent(), ("]".to_owned(), true));
    let tab = stroke("super+shift+tab");
    assert_eq!(tab.menu_equivalent(), (tab.key.clone(), true));
}
