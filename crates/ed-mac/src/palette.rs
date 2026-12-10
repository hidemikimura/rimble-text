//! コマンドパレットの候補と絞り込み（AppKit 非依存）。候補はメインメニューの項目から作る（palette_actions）。

/// 一度に見せる候補の行数。
pub const MAX_ROWS: usize = 12;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteItem {
    /// メニューの階層をつないだ名前（例「検索 › 次を検索」）。
    pub title: String,
    /// キーの組み合わせ（例「⇧⌘G」）。
    pub shortcut: String,
}

const CONSECUTIVE_BONUS: i32 = 8;
const WORD_START_BONUS: i32 = 6;
const FIRST_CHAR_BONUS: i32 = 4;
const GAP_PENALTY: i32 = 1;

/// `query` の文字が `title` に順に現れれば点数（大きいほどよい）。大文字・小文字は区別しない。
pub fn fuzzy_score(query: &str, title: &str) -> Option<i32> {
    let title: Vec<char> = title.chars().flat_map(char::to_lowercase).collect();
    let mut score = 0;
    let mut previous: Option<usize> = None;
    let mut from = 0;
    for q in query.chars().flat_map(char::to_lowercase).filter(|c| !c.is_whitespace()) {
        let at = next_position(&title, from, q, previous.is_some())?;
        let word_start = is_word_start(&title, at);
        score += match previous {
            Some(p) if p + 1 == at => CONSECUTIVE_BONUS,
            Some(p) => -GAP_PENALTY * (at - p - 1).min(10) as i32,
            None if at == 0 => FIRST_CHAR_BONUS,
            None => 0,
        };
        if word_start {
            score += WORD_START_BONUS;
        }
        previous = Some(at);
        from = at + 1;
    }
    Some(score)
}

/// `from` 以降の `q` の位置。続けて一致するならそこ、なければ単語の先頭、なければ最初に現れる所。
fn next_position(title: &[char], from: usize, q: char, continuing: bool) -> Option<usize> {
    if continuing && title.get(from) == Some(&q) {
        return Some(from);
    }
    let mut first = None;
    for (offset, &c) in title[from..].iter().enumerate() {
        let at = from + offset;
        if c != q {
            continue;
        }
        if is_word_start(title, at) {
            return Some(at);
        }
        first.get_or_insert(at);
    }
    first
}

fn is_word_start(title: &[char], at: usize) -> bool {
    at == 0 || !title[at - 1].is_alphanumeric()
}

/// 開いているパレットの状態。
#[derive(Debug)]
pub struct PaletteState {
    items: Vec<PaletteItem>,
    /// 絞り込んだ候補（`items` の添字、よい順）。
    filtered: Vec<usize>,
    selected: usize,
    /// 入力が空の時に選ぶ候補（タブ一覧では今のタブ）。
    initial: usize,
}

impl PaletteState {
    pub fn new(items: Vec<PaletteItem>) -> Self {
        Self::with_selected(items, 0)
    }

    /// 入力が空の間は `initial` 番目を選ぶ（範囲外なら先頭）。
    pub fn with_selected(items: Vec<PaletteItem>, initial: usize) -> Self {
        let initial = if initial < items.len() { initial } else { 0 };
        let filtered = (0..items.len()).collect();
        Self { items, filtered, selected: initial, initial }
    }

    /// 入力が変わった。点数の高い順（同点は元の順）に並べ、先頭を選ぶ。入力が空なら全部を元の順で、最初の選択に戻す。
    pub fn set_query(&mut self, query: &str) {
        if query.trim().is_empty() {
            self.filtered = (0..self.items.len()).collect();
            self.selected = self.initial;
            return;
        }
        let mut scored: Vec<(i32, usize)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| fuzzy_score(query, &item.title).map(|s| (s, i)))
            .collect();
        scored.sort_by_key(|&(score, index)| (std::cmp::Reverse(score), index));
        self.filtered = scored.into_iter().map(|(_, i)| i).collect();
        self.selected = 0;
    }

    /// 選択を上下に動かす（端で反対側へ回る）。
    pub fn move_selection(&mut self, delta: isize) {
        let count = self.filtered.len() as isize;
        if count > 0 {
            self.selected = (self.selected as isize + delta).rem_euclid(count) as usize;
        }
    }

    /// 見えている行の番号で選ぶ（クリック）。範囲外なら何もしない。
    pub fn select(&mut self, index: usize) {
        if index < self.filtered.len() {
            self.selected = index;
        }
    }

    /// 選んでいる候補の、絞り込んだ一覧での位置。
    pub fn selected(&self) -> Option<usize> {
        (!self.filtered.is_empty()).then_some(self.selected)
    }

    /// 選んでいる候補の、元の一覧での添字（実行するメニュー項目）。
    pub fn chosen(&self) -> Option<usize> {
        self.filtered.get(self.selected).copied()
    }

    /// 絞り込んだ候補（よい順）。
    pub fn visible(&self) -> Vec<&PaletteItem> {
        self.filtered.iter().map(|&i| &self.items[i]).collect()
    }

    /// 表示する最初の行（選択が `MAX_ROWS` 行の窓に入るように）。
    pub fn first_row(&self) -> usize {
        (self.selected + 1).saturating_sub(MAX_ROWS)
    }
}

#[cfg(test)]
#[path = "palette_tests.rs"]
mod tests;

/// パレットの置き場所（ビュー座標、上が原点）。入力欄は AppKit、背景と候補の一覧は Metal で描く。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaletteLayout {
    pub x: f64,
    pub top: f64,
    pub width: f64,
    pub row_height: f64,
}

pub const PALETTE_WIDTH: f64 = 640.0;
const PALETTE_MARGIN: f64 = 20.0;
pub const PALETTE_PAD: f64 = 8.0;
pub const FIELD_HEIGHT: f64 = 26.0;
const ROW_PAD: f64 = 8.0;

impl PaletteLayout {
    /// `top` はテキスト領域の上端。幅は狭いウィンドウでは左右に余白を残して縮める。
    pub fn new(view_width: f64, top: f64, line_height: f64) -> Self {
        let width = PALETTE_WIDTH.min((view_width - 2.0 * PALETTE_MARGIN).max(0.0));
        Self {
            x: ((view_width - width) / 2.0).max(0.0),
            top: top + PALETTE_PAD,
            width,
            row_height: line_height + ROW_PAD,
        }
    }

    /// 入力欄の枠 (x, y, 幅, 高さ)。
    pub fn field(&self) -> (f64, f64, f64, f64) {
        (self.x + PALETTE_PAD, self.top + PALETTE_PAD, self.width - 2.0 * PALETTE_PAD, FIELD_HEIGHT)
    }

    pub fn rows_top(&self) -> f64 {
        self.top + 2.0 * PALETTE_PAD + FIELD_HEIGHT
    }

    /// 背景の高さ（`rows` 行の一覧を含む）。
    pub fn height(&self, rows: usize) -> f64 {
        self.rows_top() - self.top + rows as f64 * self.row_height + if rows > 0 { PALETTE_PAD } else { 0.0 }
    }

    /// 一覧の何行目か（見えている行の中の番号）。一覧の外なら `None`。
    pub fn row_at(&self, x: f64, y: f64, rows: usize) -> Option<usize> {
        let inside = x >= self.x && x < self.x + self.width && y >= self.rows_top();
        let row = ((y - self.rows_top()) / self.row_height).floor() as usize;
        (inside && row < rows).then_some(row)
    }

    /// パレットの外か（クリックで閉じる）。
    pub fn contains(&self, x: f64, y: f64, rows: usize) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.top && y < self.top + self.height(rows)
    }
}

/// メニューのキーの組み合わせの表記（例「⇧⌘G」）。キーがなければ空。大文字のキーは Shift を含む。
pub fn shortcut_label(key: &str, control: bool, option: bool, shift: bool, command: bool) -> String {
    if key.is_empty() {
        return String::new();
    }
    let shift = shift || key.chars().any(char::is_uppercase);
    let marks = [(control, "⌃"), (option, "⌥"), (shift, "⇧"), (command, "⌘")];
    let mut label: String = marks.iter().filter(|(on, _)| *on).map(|(_, mark)| *mark).collect();
    label.push_str(&if key == " " { "Space".to_owned() } else { key.to_uppercase() });
    label
}
