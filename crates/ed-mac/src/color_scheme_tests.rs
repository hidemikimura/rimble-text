use super::*;

fn none(_: &str) -> Option<Result<String, String>> {
    None
}

fn near(actual: [f32; 4], expected: [f32; 4]) -> bool {
    actual.iter().zip(expected).all(|(a, e)| (a - e).abs() < 0.01)
}

#[test]
fn builtin_schemes_load_without_problems() {
    for (name, _) in BUILTIN {
        let (colors, problems) = load(name, none);
        assert!(problems.is_empty(), "{name}: {problems:?}");
        assert_eq!(colors.background[3], 1.0);
    }
    let (dark, _) = load(DEFAULT_SCHEME, none);
    let (light, _) = load("Rimble Light", none);
    assert!(dark.dark);
    assert!(!light.dark);
    assert_eq!(dark, Colors::default());
}

#[test]
fn dark_scheme_keeps_the_original_colors() {
    let colors = Colors::default();
    assert!(near(colors.background, [0.13, 0.14, 0.16, 1.0]));
    assert!(near(colors.foreground, [0.86, 0.87, 0.89, 1.0]));
    assert!(near(colors.caret, [0.98, 0.80, 0.30, 1.0]));
    assert!(near(colors.selection, [0.30, 0.42, 0.62, 0.55]));
    assert!(near(colors.bar, [0.09, 0.10, 0.11, 1.0]));
}

#[test]
fn setting_values_become_file_names() {
    assert_eq!(file_name("Rimble Light"), "Rimble Light.sublime-color-scheme");
    assert_eq!(file_name("Packages/User/Mine.sublime-color-scheme"), "Mine.sublime-color-scheme");
    assert_eq!(file_name(" Mine.sublime-color-scheme "), "Mine.sublime-color-scheme");
    assert_eq!(file_name("rimble light"), "Rimble Light.sublime-color-scheme", "組み込みは大文字小文字を問わない");
}

#[test]
fn user_file_with_the_same_name_overrides_variables_and_globals() {
    let user = r##"{
        // コメントと末尾のカンマを書ける
        "variables": { "amber": "#ff0000", },
        "globals": { "gutter": "#000000" },
        "rules": [ { "scope": "comment", "foreground": "red" } ],
    }"##;
    let (colors, problems) = load(DEFAULT_SCHEME, |_| Some(Ok(user.to_owned())));
    assert!(problems.is_empty(), "{problems:?}");
    assert!(near(colors.caret, [1.0, 0.0, 0.0, 1.0]), "variables は上書きされ、それを使う globals も変わる");
    assert!(near(colors.gutter, [0.0, 0.0, 0.0, 1.0]));
    assert!(near(colors.foreground, Colors::default().foreground), "書いていない色は組み込みのまま");
}

#[test]
fn a_scheme_of_its_own_fills_in_missing_colors() {
    let user = r#"{ "globals": { "background": "white", "foreground": "rgb(20, 20, 20)" } }"#;
    let (colors, problems) = load("Paper", |name| {
        assert_eq!(name, "Paper.sublime-color-scheme");
        Some(Ok(user.to_owned()))
    });
    assert!(problems.is_empty(), "{problems:?}");
    assert!(!colors.dark);
    assert!(near(colors.caret, colors.foreground), "caret がなければ文字の色");
    assert!(near(colors.gutter, colors.background));
    assert!(near(colors.accent, colors.caret));
}

#[test]
fn missing_scheme_falls_back_to_the_default() {
    let (colors, problems) = load("Nope", none);
    assert_eq!(colors, Colors::default());
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("Nope.sublime-color-scheme"));
}

#[test]
fn bad_colors_are_reported_and_replaced() {
    let user = r##"{
        "variables": { "loop": "var(loop)" },
        "globals": { "caret": "#xyz", "selection": "var(loop)", "background": 3 }
    }"##;
    let (colors, problems) = load(DEFAULT_SCHEME, |_| Some(Ok(user.to_owned())));
    assert_eq!(problems.len(), 3, "{problems:?}");
    assert!(problems.iter().all(|p| p.starts_with(DEFAULT_SCHEME)));
    assert!(problems.iter().any(|p| p.contains("循環")));
    assert!(near(colors.background, Colors::default().background), "読めない背景は既定の色");
    assert!(near(colors.caret, colors.foreground), "読めない caret は文字の色");
}

#[test]
fn unreadable_user_files_are_reported() {
    let (colors, problems) = load(DEFAULT_SCHEME, |_| Some(Ok("{ broken".to_owned())));
    assert_eq!(colors, Colors::default());
    assert_eq!(problems.len(), 1);
    let (_, problems) = load(DEFAULT_SCHEME, |_| Some(Err("permission denied".to_owned())));
    assert!(problems[0].contains("permission denied"));
}

#[test]
fn ui_colors_follow_the_background() {
    let (light, _) = load("Rimble Light", none);
    let lum = |c: [f32; 4]| Rgba { r: c[0], g: c[1], b: c[2], a: 1.0 }.luminance();
    assert!(lum(light.bar) < lum(light.background), "明るい配色の部品は背景より少し暗い");
    assert!(lum(light.muted_text) > lum(light.foreground));
    let dark = Colors::default();
    assert!(lum(dark.bar) < lum(dark.background));
    assert!(lum(dark.palette) > lum(dark.background), "暗い配色のパレットは背景より少し明るい");
}

#[test]
fn translucent_gutter_is_drawn_over_the_background() {
    let user = r#"{ "globals": { "background": "black", "gutter": "color(white alpha(0.5))" } }"#;
    let (colors, problems) = load("Half", |_| Some(Ok(user.to_owned())));
    assert!(problems.is_empty(), "{problems:?}");
    assert!(near(colors.gutter, [0.5, 0.5, 0.5, 1.0]), "{:?}", colors.gutter);
}

fn syntax_color_of(colors: &Colors, stack: &[&str]) -> Option<[f32; 4]> {
    let (style, _) = ed_syntax::Style::all().find(|(_, s)| s == stack)?;
    colors.syntax[usize::from(style.0)]
}

#[test]
fn builtin_schemes_color_the_main_scopes() {
    for (name, _) in BUILTIN {
        let (colors, _) = load(name, none);
        for scope in ["comment", "string.quoted", "keyword", "entity.name.function", "constant.numeric"] {
            assert!(syntax_color_of(&colors, &["source.rust", scope]).is_some(), "{name}: {scope}");
        }
        let key = syntax_color_of(&colors, &["source.json", "meta.mapping.key", "string.quoted"]);
        assert_ne!(key, syntax_color_of(&colors, &["source.json", "string.quoted"]), "{name}");
    }
}

#[test]
fn user_rules_are_added_after_builtin_rules() {
    let user = r##"{ "rules": [ { "scope": "string", "foreground": "#ff0000" } ] }"##;
    let (colors, problems) = load(DEFAULT_SCHEME, |_| Some(Ok(user.to_owned())));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(syntax_color_of(&colors, &["source.rust", "string.quoted"]), Some([1.0, 0.0, 0.0, 1.0]));
    assert_eq!(colors.syntax_color(ed_syntax::Style::NONE), colors.foreground);
}
