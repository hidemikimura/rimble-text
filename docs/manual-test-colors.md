# 手動確認: 配色

確認用の置き場所を使うと普段の設定を汚さない。

```bash
mkdir -p /tmp/rimble-cfg
RIMBLE_CONFIG_DIR=/tmp/rimble-cfg cargo run --release -p ed-app
```

| # | 操作 | 期待される結果 |
| --- | --- | --- |
| 1 | 何も設定せずに起動 | 今までと同じ暗い配色（Rimble Dark） |
| 2 | ⌘, で Settings.jsonc に `"color_scheme": "Rimble Light"` と書いて保存 | すぐに明るい配色になる。タブバー・ステータスバー・行番号・選択・カーソル・現在行も明るい配色に合う。タイトルバーも明るくなる |
| 3 | ⌘F | 検索バーの入力欄とボタンが明るい外観。一致の背景が見える |
| 4 | ⇧⌘P | パレットが背景より少し暗く、選んでいる行が見える |
| 5 | Rimble Text › 配色をカスタマイズ… | 「Default Color Schemes/Rimble Light.sublime-color-scheme」（読み取り専用）と「Rimble Light.sublime-color-scheme」（雛形）の2つのタブが開く |
| 6 | 右のタブの globals に `"background": "#fff8e7"` と書いて保存 | 背景が変わり、タブバーなどの部品もそれに合わせて変わる |
| 7 | variables に `"amber": "red"` と書いて保存 | カーソルと未保存の印が赤になる（組み込みの globals が `var(amber)` を使うため） |
| 8 | globals に `"caret": "#xyz"` と書いて保存 | 「Settings.jsonc に誤りがあります」に「Rimble Light.sublime-color-scheme: globals の "caret": …」が出て、カーソルは文字の色になる |
| 9 | `"color_scheme": "Nope"` にして保存 | 「配色「Nope.sublime-color-scheme」が見つからないので、Rimble Dark.sublime-color-scheme を使います」 |
| 10 | 置き場所に `Mine.sublime-color-scheme`（`{"globals": {"background": "white"}}`）を置き、`"color_scheme": "Mine"` | 白い背景の配色になり、足りない色は自動で作られる。「配色をカスタマイズ…」はこのファイルだけを開く |
| 11 | 設定を消して保存 | 暗い配色に戻り、タイトルバーと検索バーも暗くなる |
| 12 | アプリを終了して起動し直す（明るい配色の設定で） | 最初のフレームから明るい配色（暗い配色が一瞬出ない） |
