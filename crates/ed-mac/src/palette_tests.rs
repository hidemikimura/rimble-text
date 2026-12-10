use super::*;

fn item(title: &str) -> PaletteItem {
    PaletteItem { title: title.into(), shortcut: String::new() }
}

fn titles(state: &PaletteState) -> Vec<&str> {
    state.visible().iter().map(|i| i.title.as_str()).collect()
}

#[test]
fn fuzzy_matches_characters_in_order_ignoring_case() {
    assert!(fuzzy_score("fn", "Find Next").is_some());
    assert!(fuzzy_score("FN", "find next").is_some());
    assert!(fuzzy_score("nf", "Find").is_none());
    assert!(fuzzy_score("", "anything").is_some());
    assert!(fuzzy_score("jso", "ツール › JSON を整形").is_some());
    assert!(fuzzy_score("整形", "ツール › JSON を整形").is_some());
}

#[test]
fn consecutive_and_word_start_matches_rank_higher() {
    let prefix = fuzzy_score("save", "保存 Save").unwrap();
    let scattered = fuzzy_score("save", "s a v e").unwrap();
    assert!(prefix > scattered);
    let word_start = fuzzy_score("n", "Find Next").unwrap();
    let inner = fuzzy_score("n", "Find").unwrap();
    assert!(word_start > inner);
}

#[test]
fn filtering_keeps_menu_order_for_ties_and_resets_the_selection() {
    let mut state =
        PaletteState::new(vec![item("検索 › 次を検索"), item("検索 › 前を検索"), item("ツール › JSON を整形")]);
    assert_eq!(titles(&state).len(), 3);
    state.move_selection(1);
    state.set_query("検索");
    assert_eq!(titles(&state), vec!["検索 › 次を検索", "検索 › 前を検索"]);
    assert_eq!(state.selected(), Some(0));
    state.set_query("json");
    assert_eq!(titles(&state), vec!["ツール › JSON を整形"]);
    state.set_query("zzz");
    assert!(titles(&state).is_empty());
    assert_eq!(state.selected(), None);
}

#[test]
fn the_selection_wraps_around_the_visible_list() {
    let mut state = PaletteState::new(vec![item("a"), item("b"), item("c")]);
    state.move_selection(-1);
    assert_eq!(state.selected(), Some(2));
    state.move_selection(1);
    assert_eq!(state.selected(), Some(0));
    state.select(1);
    assert_eq!(state.selected(), Some(1));
    state.select(9);
    assert_eq!(state.selected(), Some(1));
}

#[test]
fn the_initial_selection_comes_back_when_the_query_is_cleared() {
    let mut state = PaletteState::with_selected(vec![item("a.txt"), item("b.txt"), item("c.txt")], 2);
    assert_eq!(state.chosen(), Some(2));
    state.set_query("a");
    assert_eq!(state.chosen(), Some(0));
    state.set_query(" ");
    assert_eq!(titles(&state), vec!["a.txt", "b.txt", "c.txt"]);
    assert_eq!(state.chosen(), Some(2));
}

#[test]
fn an_initial_selection_out_of_range_falls_back_to_the_first() {
    assert_eq!(PaletteState::with_selected(vec![item("a")], 5).chosen(), Some(0));
}

#[test]
fn chosen_returns_the_index_in_the_original_list() {
    let mut state = PaletteState::new(vec![item("open"), item("save"), item("close")]);
    state.set_query("cl");
    assert_eq!(state.chosen(), Some(2));
}

#[test]
fn only_a_window_of_rows_around_the_selection_is_shown() {
    let items = (0..30).map(|i| item(&format!("item {i}"))).collect();
    let mut state = PaletteState::new(items);
    assert_eq!(state.first_row(), 0);
    state.move_selection(-1);
    assert_eq!(state.selected(), Some(29));
    assert_eq!(state.first_row(), 30 - MAX_ROWS);
}

#[test]
fn the_palette_is_centered_and_shrinks_in_narrow_windows() {
    let wide = PaletteLayout::new(1000.0, 30.0, 18.0);
    assert_eq!((wide.x, wide.width), (180.0, PALETTE_WIDTH));
    let narrow = PaletteLayout::new(300.0, 30.0, 18.0);
    assert_eq!((narrow.x, narrow.width), (20.0, 260.0));
}

#[test]
fn rows_are_hit_below_the_field() {
    let layout = PaletteLayout::new(1000.0, 30.0, 18.0);
    let first = layout.rows_top() + 1.0;
    assert_eq!(layout.row_at(500.0, first, 3), Some(0));
    assert_eq!(layout.row_at(500.0, first + layout.row_height, 3), Some(1));
    assert_eq!(layout.row_at(500.0, first + 3.0 * layout.row_height, 3), None);
    assert_eq!(layout.row_at(10.0, first, 3), None);
    assert_eq!(layout.row_at(500.0, layout.top + 1.0, 3), None);
    assert!(layout.contains(500.0, layout.top + 1.0, 3));
    assert!(!layout.contains(500.0, layout.top + layout.height(3) + 1.0, 3));
}

#[test]
fn shortcuts_are_shown_in_the_macos_order() {
    assert_eq!(shortcut_label("g", false, false, true, true), "⇧⌘G");
    assert_eq!(shortcut_label("f", false, true, false, true), "⌥⌘F");
    assert_eq!(shortcut_label("G", false, false, false, true), "⇧⌘G");
    assert_eq!(shortcut_label("", true, true, true, true), "");
    assert_eq!(shortcut_label(" ", true, false, false, true), "⌃⌘Space");
}
