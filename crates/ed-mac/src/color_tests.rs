use super::*;

fn no_vars(name: &str) -> Result<Rgba, String> {
    Err(format!("変数「{name}」がありません"))
}

fn parse(text: &str) -> Rgba {
    parse_color(text, &mut no_vars).unwrap_or_else(|e| panic!("{text}: {e}"))
}

fn close(a: Rgba, b: Rgba) -> bool {
    let near = |x: f32, y: f32| (x - y).abs() < 0.01;
    near(a.r, b.r) && near(a.g, b.g) && near(a.b, b.b) && near(a.a, b.a)
}

fn assert_close(text: &str, expected: Rgba) {
    let actual = parse(text);
    assert!(close(actual, expected), "{text}: {actual:?} != {expected:?}");
}

#[test]
fn reads_hex_forms() {
    assert_close("#f00", Rgba::rgb(1.0, 0.0, 0.0));
    assert_close("#F008", Rgba::rgb(1.0, 0.0, 0.0).with_alpha(0x88 as f32 / 255.0));
    assert_close("#00ff00", Rgba::rgb(0.0, 1.0, 0.0));
    assert_close("#0000ff80", Rgba::rgb(0.0, 0.0, 1.0).with_alpha(128.0 / 255.0));
    assert!(parse_color("#12345", &mut no_vars).is_err());
    assert!(parse_color("#ggg", &mut no_vars).is_err());
}

#[test]
fn reads_functional_forms() {
    assert_close("rgb(255, 0, 0)", Rgba::rgb(1.0, 0.0, 0.0));
    assert_close("rgba(0, 0, 255, 0.5)", Rgba::rgb(0.0, 0.0, 1.0).with_alpha(0.5));
    assert_close("hsl(120, 100%, 50%)", Rgba::rgb(0.0, 1.0, 0.0));
    assert_close("hsla(240, 100%, 50%, 0.25)", Rgba::rgb(0.0, 0.0, 1.0).with_alpha(0.25));
    assert_close("hwb(0, 0%, 0%)", Rgba::rgb(1.0, 0.0, 0.0));
    assert_close("hwb(0, 50%, 50%)", Rgba::rgb(0.5, 0.5, 0.5));
    assert_close("  white ", Rgba::WHITE);
}

#[test]
fn reads_variables() {
    let mut vars = |name: &str| if name == "blue" { Ok(Rgba::rgb(0.0, 0.0, 1.0)) } else { no_vars(name) };
    let color = parse_color("color(var(blue) alpha(0.5))", &mut vars).unwrap();
    assert!(close(color, Rgba::rgb(0.0, 0.0, 1.0).with_alpha(0.5)));
    assert!(parse_color("var(red)", &mut vars).unwrap_err().contains("red"));
}

#[test]
fn color_mod_adjusters() {
    assert_close("color(#000 a(0.3))", Rgba::BLACK.with_alpha(0.3));
    assert_close("color(#fff alpha(25%))", Rgba::WHITE.with_alpha(0.25));
    // 割合は元の色を残す分。
    assert_close("color(white blend(black 75%))", Rgba::rgb(0.75, 0.75, 0.75));
    assert_close("color(#ff000080 blend(#0000ff 50%))", Rgba::rgb(0.5, 0.0, 0.5).with_alpha(128.0 / 255.0));
    assert_close(
        "color(#ff000080 blenda(#0000ff 50%))",
        Rgba::rgb(0.5, 0.0, 0.5).with_alpha((128.0 / 255.0 + 1.0) / 2.0),
    );
    assert_close("color(hsl(0, 100%, 50%) lightness(25%))", Rgba::rgb(0.5, 0.0, 0.0));
    assert_close("color(hsl(0, 100%, 50%) l(+ 25%))", Rgba::rgb(1.0, 0.5, 0.5));
    assert_close("color(hsl(0, 100%, 50%) s(- 100%))", Rgba::rgb(0.5, 0.5, 0.5));
    assert_close("color(color(#000 a(0.5)) a(+ 0.25))", Rgba::BLACK.with_alpha(0.75));
}

#[test]
fn min_contrast_moves_away_from_the_background() {
    let dim = parse("color(#333 min-contrast(#000 4.5))");
    assert!(dim.contrast(Rgba::BLACK) >= 4.5);
    let pale = parse("color(#eee min-contrast(#fff 3))");
    assert!(pale.contrast(Rgba::WHITE) >= 3.0);
}

#[test]
fn rejects_bad_input() {
    for text in ["", "nosuchcolor", "rgb(1, 2", "color(#000 frobnicate(1))", "#fff junk", "calc(1)"] {
        assert!(parse_color(text, &mut no_vars).is_err(), "{text}");
    }
}

#[test]
fn luminance_and_contrast() {
    assert!((Rgba::WHITE.contrast(Rgba::BLACK) - 21.0).abs() < 0.01);
    assert!(Rgba::rgb(0.13, 0.14, 0.16).luminance() < 0.05);
}

#[test]
fn min_contrast_works_on_mid_tone_backgrounds() {
    let grey = parse("#999");
    let text = parse("color(#777 min-contrast(#999 4.5))");
    assert!(text.contrast(grey) >= 4.5, "{text:?}");
    assert!(text.luminance() < grey.luminance(), "中間の背景では暗くする方が届く");
}

#[test]
fn out_of_range_numbers_stay_in_range() {
    let c = parse("hwb(0, -50%, 0%)");
    assert!([c.r, c.g, c.b].iter().all(|v| (0.0..=1.0).contains(v)), "{c:?}");
    assert!(parse_color("rgb(1e40, 0, 0)", &mut no_vars).is_err());
    assert!(parse_color("hsl(9999999999999999999999999999999999999999, 50%, 50%)", &mut no_vars).is_err());
}

#[test]
fn hsl_blend_takes_the_short_way_round_the_hue_circle() {
    let c = parse("color(hsl(350, 100%, 50%) blend(hsl(10, 100%, 50%) 50% hsl))");
    assert!(c.r > 0.9 && c.g < 0.1 && c.b < 0.1, "赤のまま（シアンを通らない）: {c:?}");
}
