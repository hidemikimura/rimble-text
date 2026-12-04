---
title: 配色
description: Sublime Text と同じ .sublime-color-scheme で、エディタと画面の色を変える。
---

配色は Sublime Text と同じ `.sublime-color-scheme` の形で書きます。タブバー・ステータスバー・コマンドパレットの色は、配色の背景と文字の色から自動で作ります。

## 配色を選ぶ

[設定](/settings/settings/)（<kbd>⌘</kbd> <kbd>,</kbd>）の `color_scheme` にファイル名を書きます。拡張子は省略できます。

```jsonc title="Settings.jsonc"
{
	"color_scheme": "Rimble Light",
}
```

| 配色 | 説明 |
| --- | --- |
| `Rimble Dark.sublime-color-scheme` | 暗い配色（既定） |
| `Rimble Light.sublime-color-scheme` | 明るい配色 |

macOS のライト・ダークの切り替えには合わせません。いつも `color_scheme` の配色を使います。

## 一部の色を変える

メニューの **Rimble Text → 配色をカスタマイズ…** を選ぶと、2つのタブが開きます。

- **Default Color Schemes/〈配色〉.sublime-color-scheme**: 今の配色の中身です。読み取り専用です。
- **〈配色〉.sublime-color-scheme**: 自分のファイルです。変えたい色だけを書いて保存すると、すぐに反映されます。

Sublime Text と同じく、自分のファイルの `variables` と `globals` は、組み込みの配色の同じ名前の値を上書きします。

```jsonc title="Rimble Dark.sublime-color-scheme"
{
	"variables": {
		// カーソルと未保存の印の色（組み込みの配色が var(amber) で使っている）
		"amber": "#7dd3fc",
	},
	"globals": {
		"background": "#1b1d22",
		"line_highlight": "color(white alpha(0.08))",
	},
	"rules": [],
}
```

## 自分の配色を作る

設定ファイルと同じ場所（`~/Library/Application Support/Rimble Text/`）に `.sublime-color-scheme` のファイルを置き、`color_scheme` にその名前を書きます。書いていない色は、背景と文字の色から作ります。

```jsonc title="Paper.sublime-color-scheme"
{
	"globals": {
		"background": "#fffdf7",
		"foreground": "#2b2b2b",
		"selection": "color(#4a90d9 alpha(0.25))",
	},
}
```

## 使う色（globals）

シンタックスハイライトはまだないので、`rules` は読み飛ばし、次の `globals` だけを使います。

| 名前 | 使う場所 | ない時 |
| --- | --- | --- |
| `background` | エディタの背景 | 暗い灰色 |
| `foreground` | 文字 | 背景に合わせた明るい灰色か暗い灰色 |
| `caret` | カーソル | 文字の色 |
| `line_highlight` | カーソルのある行の背景 | 薄い文字の色 |
| `selection` | 選択範囲 | 半透明の文字の色 |
| `find_highlight` | 検索の一致 | 半透明の黄色 |
| `gutter` | 行番号の欄の背景 | 背景の色 |
| `gutter_foreground` | 行番号 | 文字と背景の中間 |
| `gutter_foreground_highlight` | カーソルのある行の番号 | 文字の色 |
| `accent` | タブの未保存の印 | カーソルの色 |

背景が暗い配色では、タイトルバーと検索バーの入力欄も暗い外観になります。

## 色の書き方

| 書き方 | 例 |
| --- | --- |
| 16進 | `#f80`、`#ff8800`、`#ff880080`（末尾2桁は不透明度） |
| 関数 | `rgb(255, 136, 0)`、`rgba(255, 136, 0, 0.5)`、`hsl(32, 100%, 50%)`、`hsla(…)`、`hwb(32, 0%, 0%)` |
| 色名 | `white`、`rebeccapurple` など CSS の色名、`transparent` |
| 変数 | `var(amber)`（`variables` に書いた色） |
| 調整 | `color(var(blue) alpha(0.5))`、`color(white a(0.05))` |

`color()` の調整:

- `alpha(0.5)` / `a(0.5)`: 不透明度。`a(+ 0.1)` のように今の値から増減もできる。
- `lightness(40%)` / `l(- 10%)`、`saturation(50%)` / `s(+ 20%)`: 明るさ・鮮やかさ。
- `blend(black 90%)`: 別の色と混ぜる。割合は**元の色を残す分**（`color(white blend(black 90%))` は少し暗い白）。不透明度は元の色のまま。`blenda()` は不透明度も混ぜる。
- `min-contrast(var(background) 4.5)`: 背景とのコントラスト比がその値以上になるまで明るさを変える。

## 書き間違えた時

読めない色・ない変数・変数の循環があると、保存した時に「Settings.jsonc に誤りがあります」と配色のファイル名と理由を知らせます。その色だけを既定の色にして、ほかの色は反映します。`color_scheme` のファイルが見つからない時は、Rimble Dark を使います。
