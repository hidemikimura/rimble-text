//! 配色の `rules` からシンタックスハイライトの色の表を作る（AppKit 非依存）。
//!
//! 使うのは `scope` と `foreground` だけ。`background`・`font_style`・`selection_foreground`・
//! `foreground_adjust`、配列の `foreground`（グラデーション）は読み飛ばす。
//! 色分けの番号（`ed_syntax::Style`）ごとに、スコープの並びに最もよく当たる規則の色を引く
//! （同点なら後の規則。Sublime と同じ）。

use ed_syntax::Style;
use ed_syntax::selector::Selector;
use serde_json::Value;

use crate::color::{Rgba, parse_color};

/// 色分けの番号 → 文字の色（当たる規則がなければ `None` で、文字の既定の色を使う）。
pub type SyntaxColors = Vec<Option<[f32; 4]>>;

struct Rule {
    selector: Selector,
    foreground: Rgba,
}

/// `rules` を読んで色の表を作る。`variable` は変数の色。読めない規則は `problems` に書いて飛ばす。
pub fn resolve(
    rules: &[Value],
    variable: &mut dyn FnMut(&str) -> Result<Rgba, String>,
    problems: &mut Vec<String>,
) -> SyntaxColors {
    let rules: Vec<Rule> =
        rules.iter().enumerate().filter_map(|(i, rule)| parse_rule(i, rule, variable, problems)).collect();
    let mut table = vec![None; Style::count()];
    for (style, stack) in Style::all() {
        let best = rules
            .iter()
            .enumerate()
            .filter_map(|(index, rule)| rule.selector.score(&stack).map(|score| (score, index, rule)))
            .max_by_key(|(score, index, _)| (*score, *index));
        table[usize::from(style.0)] = best.map(|(_, _, rule)| rule.foreground.to_array());
    }
    table
}

fn parse_rule(
    index: usize,
    rule: &Value,
    variable: &mut dyn FnMut(&str) -> Result<Rgba, String>,
    problems: &mut Vec<String>,
) -> Option<Rule> {
    let place = format!("rules の {} 番目", index + 1);
    let Some(object) = rule.as_object() else {
        problems.push(format!("{place} は {{ }} で囲んだオブジェクトにしてください"));
        return None;
    };
    let Some(scope) = object.get("scope").and_then(Value::as_str) else {
        problems.push(format!("{place} に \"scope\"（文字列）がありません"));
        return None;
    };
    // 文字列でない foreground（グラデーションの配列）と、foreground のない規則は使わない。
    let text = object.get("foreground")?.as_str()?;
    let foreground =
        parse_color(text, variable).map_err(|e| problems.push(format!("{place} の \"foreground\": {e}"))).ok()?;
    Some(Rule { selector: Selector::parse(scope), foreground })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn no_vars(name: &str) -> Result<Rgba, String> {
        Err(format!("変数「{name}」がありません"))
    }

    fn color_of(table: &SyntaxColors, stack: &[&str]) -> Option<[f32; 4]> {
        let (style, _) = Style::all().find(|(_, s)| s == stack)?;
        table[usize::from(style.0)]
    }

    #[test]
    fn picks_the_most_specific_rule() {
        let rules = [
            json!({"scope": "string", "foreground": "#00ff00"}),
            json!({"scope": "source.json meta.mapping.key string", "foreground": "#ff0000"}),
        ];
        let mut problems = Vec::new();
        let table = resolve(&rules, &mut no_vars, &mut problems);
        assert!(problems.is_empty());
        assert_eq!(color_of(&table, &["source.rust", "string.quoted"]), Some([0.0, 1.0, 0.0, 1.0]));
        assert_eq!(color_of(&table, &["source.json", "meta.mapping.key", "string.quoted"]), Some([1.0, 0.0, 0.0, 1.0]));
        assert_eq!(color_of(&table, &["source.rust", "comment"]), None);
    }

    #[test]
    fn later_rule_wins_a_tie() {
        let rules = [
            json!({"scope": "comment", "foreground": "#00ff00"}),
            json!({"scope": "comment", "foreground": "#0000ff"}),
        ];
        let table = resolve(&rules, &mut no_vars, &mut Vec::new());
        assert_eq!(color_of(&table, &["source.python", "comment"]), Some([0.0, 0.0, 1.0, 1.0]));
    }

    #[test]
    fn skips_unusable_rules_and_reports_bad_ones() {
        let rules = [
            json!({"scope": "string", "background": "#000"}),
            json!({"scope": "string", "foreground": ["#000", "#fff"]}),
            json!({"scope": "comment", "foreground": "var(nope)"}),
            json!({"foreground": "#fff"}),
            json!("string"),
        ];
        let mut problems = Vec::new();
        let table = resolve(&rules, &mut no_vars, &mut problems);
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(table.iter().all(Option::is_none));
    }
}
