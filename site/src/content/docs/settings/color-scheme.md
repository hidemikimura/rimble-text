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

画面の色には次の `globals` を使います。文字の色分けは `rules` で決めます（[下](#シンタックスハイライトの色rules)）。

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

## シンタックスハイライトの色（rules）

`rules` の各規則の `scope` と `foreground` で、[シンタックスハイライト](/guide/syntax-highlighting/)の文字の色を決めます。自分のファイルの `rules` は、組み込みの配色の規則の後ろに足されます。

```jsonc title="Rimble Dark.sublime-color-scheme"
{
	"rules": [
		// コメントを緑に
		{ "scope": "comment", "foreground": "#6a9955" },
		// Python の文字列だけ黄色に
		{ "scope": "source.python string", "foreground": "var(yellow)" },
	],
}
```

`scope` は Sublime Text と同じ書き方です。

- `string` は `string.quoted` などにも当たります（ドットで区切った前方一致）。
- `,` で区切るとどれかに当たれば使います（`comment, string`）。
- 空白で区切ると外側から順に並んでいる時に当たります（`source.json meta.mapping.key string` は JSON のキー）。
- `-` の後ろに当たるものは外します（`string - source.json`）。

複数の規則が当たる時は、より詳しく当たった規則を使い、同じなら後の規則を使います。

文字に付くスコープ:

| スコープ | 付く所 |
| --- | --- |
| `comment`・`comment.block.documentation` | コメント・文書コメント |
| `string.quoted`・`string.regexp` | 文字列・正規表現 |
| `constant.numeric`・`constant.language`・`constant.other`・`constant.character.escape` | 数値・`true` や `null`・定数・エスケープ |
| `keyword`・`keyword.operator` | キーワード・演算子 |
| `storage.type`・`entity.name.type` | 組み込みの型・型の名前 |
| `entity.name.function`・`support.function`・`support.macro` | 関数・組み込みの関数・マクロ |
| `variable.parameter`・`variable.language`・`variable.other`・`variable.other.member` | 引数・`self` や `this`・変数（CSS のカスタムプロパティ）・フィールド（CSS のプロパティ名・クラス名） |
| `entity.name.tag`・`entity.other.attribute-name` | HTML・JSX のタグ・属性、CSS のタグのセレクタ・疑似クラス |
| `meta.mapping.key string.quoted` | JSON のキー |
| `markup.heading`・`markup.bold`・`markup.italic`・`markup.raw`・`markup.underline.link` | Markdown の見出し・強調・コード・リンク |

外側には言語のスコープ（`source.rust`・`source.json`・`text.html.markdown`・`source.js`・`source.ts`・`source.tsx`・`source.python`・`source.css`・`text.html.basic`）があります。CSS の色の値（`#fff`）は `string.regexp`、単位（`px`）は `entity.name.type` です。

使うのは `foreground` だけです。`font_style`（太字・斜体）・`background`・`selection_foreground` は使いません。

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

読めない色・ない変数・変数の循環・`scope` のない規則があると、保存した時に「Settings.jsonc に誤りがあります」と配色のファイル名と理由を知らせます。その色だけを既定の色にして、ほかの色は反映します。`color_scheme` のファイルが見つからない時は、Rimble Dark を使います。
