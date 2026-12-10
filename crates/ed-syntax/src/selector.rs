//! 配色の `rules` の `scope`（Sublime のスコープの選択子）の部分集合。
//!
//! - `,`・`|`: どれかに当たれば当たり（点数は最も高いもの）。
//! - 空白区切り: 外側 → 内側の順に並んでいれば当たり（間に他のスコープがあってもよい）。
//! - `-`: 後ろの並びに当たれば外す（`string - comment`）。
//! - 各要素はドットで区切った名前の前方一致（`string` は `string.quoted` に当たる）。
//!
//! 括弧・`&` は扱わない（括弧は読み飛ばす）。点数は Sublime と同じく、より内側に・より詳しく当たったものが高い。

/// 解釈した選択子。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selector {
    alternatives: Vec<Alternative>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Alternative {
    path: Vec<String>,
    excluded: Vec<Vec<String>>,
}

/// 1段あたりの点数の幅（要素の名前は 15 段までのドット区切りとみなす）。
const DEPTH_BITS: u32 = 4;
const MAX_COMPONENTS: u64 = (1 << DEPTH_BITS) - 1;

impl Selector {
    pub fn parse(source: &str) -> Selector {
        let cleaned: String = source.chars().map(|c| if matches!(c, '(' | ')') { ' ' } else { c }).collect();
        let alternatives = cleaned
            .split([',', '|'])
            .filter_map(|alternative| {
                let mut parts = alternative.split(" -").flat_map(|p| p.split("- ")).map(path);
                let path = parts.next().filter(|p| !p.is_empty())?;
                Some(Alternative { path, excluded: parts.filter(|p| !p.is_empty()).collect() })
            })
            .collect();
        Selector { alternatives }
    }

    /// スコープの並び `stack`（外側から）に当たれば点数。当たらなければ `None`。
    pub fn score(&self, stack: &[&str]) -> Option<u64> {
        self.alternatives
            .iter()
            .filter(|a| !a.excluded.iter().any(|excluded| path_score(excluded, stack).is_some()))
            .filter_map(|a| path_score(&a.path, stack))
            .max()
    }
}

fn path(source: &str) -> Vec<String> {
    source.split_whitespace().filter(|atom| *atom != "-").map(str::to_owned).collect()
}

/// 並びの最後の要素から、できるだけ内側のスコープに当てていく。
fn path_score(path: &[String], stack: &[&str]) -> Option<u64> {
    let mut score = 0u64;
    let mut depth = stack.len();
    for atom in path.iter().rev() {
        let (index, components) = (0..depth).rev().find_map(|i| atom_match(atom, stack[i]).map(|c| (i, c)))?;
        score += components.min(MAX_COMPONENTS) << (DEPTH_BITS * index as u32);
        depth = index;
    }
    Some(score)
}

/// `atom` が `scope` の前方（ドット区切りの単位）に一致すれば、一致した段数。
fn atom_match(atom: &str, scope: &str) -> Option<u64> {
    let mut scope_parts = scope.split('.');
    let mut count = 0;
    for part in atom.split('.') {
        if scope_parts.next() != Some(part) {
            return None;
        }
        count += 1;
    }
    Some(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STRING: &[&str] = &["source.rust", "string.quoted"];

    #[test]
    fn matches_prefix_by_components() {
        assert!(Selector::parse("string").score(STRING).is_some());
        assert!(Selector::parse("string.quoted").score(STRING).is_some());
        assert!(Selector::parse("str").score(STRING).is_none());
        assert!(Selector::parse("string.quoted.double").score(STRING).is_none());
    }

    #[test]
    fn longer_match_scores_higher() {
        let short = Selector::parse("string").score(STRING).unwrap();
        let long = Selector::parse("string.quoted").score(STRING).unwrap();
        let with_language = Selector::parse("source.rust string").score(STRING).unwrap();
        assert!(long > short);
        assert!(with_language > short);
    }

    #[test]
    fn descendant_order_matters() {
        assert!(Selector::parse("source.rust string").score(STRING).is_some());
        assert!(Selector::parse("string source.rust").score(STRING).is_none());
        assert!(Selector::parse("source.python string").score(STRING).is_none());
    }

    #[test]
    fn alternatives_and_exclusions() {
        assert!(Selector::parse("comment, string").score(STRING).is_some());
        assert!(Selector::parse("comment | string").score(STRING).is_some());
        assert!(Selector::parse("string - source.rust").score(STRING).is_none());
        assert!(Selector::parse("string - source.python").score(STRING).is_some());
    }

    #[test]
    fn deeper_match_beats_outer_match() {
        let stack = &["source.json", "meta.mapping.key", "string.quoted"];
        let key = Selector::parse("meta.mapping.key").score(stack).unwrap();
        let string = Selector::parse("string").score(stack).unwrap();
        assert!(string > key);
        let key_string = Selector::parse("meta.mapping.key string").score(stack).unwrap();
        assert!(key_string > string);
    }

    #[test]
    fn empty_selector_matches_nothing() {
        assert!(Selector::parse("").score(STRING).is_none());
        assert!(Selector::parse(" , ").score(STRING).is_none());
    }
}
