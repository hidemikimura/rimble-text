---
title: 設定
description: Settings.jsonc でフォント・タブ幅・JSON の字下げなどを変える。
---

メニューの **Rimble Text → 設定…**（<kbd>⌘</kbd> <kbd>,</kbd>）を選ぶと、2つのタブが開きます。

- **Default Settings.jsonc**: 既定の設定と説明です。読み取り専用で、書き換えられません。
- **Settings.jsonc**: 自分の設定です。変えたい項目だけを書いて保存（<kbd>⌘</kbd> <kbd>S</kbd>）すると、すぐに反映されます。再起動は要りません。

ファイルは JSON にコメント（`//`）と末尾のカンマを足した書き方（JSONC）です。

```jsonc title="Settings.jsonc"
// 既定の設定（左のタブ）から、変えたい項目だけをここに書く。保存すると反映される。
{
	"font_face": "Menlo",
	"font_size": 16,
	"tab_size": 2,
}
```

## 項目

| 項目 | 既定 | 意味 |
| --- | --- | --- |
| `color_scheme` | `"Rimble Dark.sublime-color-scheme"` | 配色のファイル名。組み込みは `Rimble Dark` と `Rimble Light`。[配色](/settings/color-scheme/) |
| `font_face` | `""` | エディタのフォント名（例: `"Menlo"`）。空ならシステムの等幅フォント |
| `font_size` | `14` | フォントの大きさ（ポイント、6〜72） |
| `tab_size` | `4` | タブ1つの幅（空白の数、1〜16）。Tab キーで空白を入れる時もこの数だけ入れる |
| `translate_tabs_to_spaces` | `true` | Tab キーで空白を入れる。`false` ならタブ文字を入れる |
| `json_indent` | `"tab"` | JSON を整形する時の字下げ1段。`"tab"` か空白の数（1〜8） |
| `tab_bar_tab_width` | `180` | タブバーのタブ1つの幅（ポイント、60〜600）。収まらないタブはタブバーを横にスクロールして見る。[タブ](/guide/editing/#タブ) |
| `syntax_max_file_mb` | `2` | これより大きいファイル（MB、0〜32）にはシンタックスハイライトを付けない。`0` なら付けない。[シンタックスハイライト](/guide/syntax-highlighting/#大きなファイル) |
| `session_flush_seconds` | `30` | 未保存の編集を書き出す間隔（秒、1〜3600）。[未保存の編集の復元](/guide/session/) |
| `check_for_updates` | `true` | 起動時に新しい版があるか確かめる。[更新](/guide/install/#更新) |

## 書き間違えた時

書き方に誤りがあると、保存した時に「Settings.jsonc に誤りがあります」と、行・列と理由を知らせます。

- 型や範囲が合わない項目は既定の値のまま使い、ほかの正しい項目は反映します。
- ない名前の項目（`font_sise` などの書き間違い）も知らせます。
- ファイル全体が JSONC として読めない時（かっこの閉じ忘れなど）は、すべて既定の値を使います。
- 指定したフォントが見つからない時は、システムの等幅フォントを使います。

## ファイルの場所

```text
~/Library/Application Support/Rimble Text/Settings.jsonc
```

:::note
タブバー・ステータスバー・コマンドパレットの文字も、エディタのフォントで描きます。`font_size` を大きくすると、タブ名などがはみ出すことがあります。
:::
