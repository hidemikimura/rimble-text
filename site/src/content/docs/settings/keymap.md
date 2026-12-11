---
title: キーバインド
description: Keymap.jsonc でキーの割り当てを変える。続けて押すキーにも対応。
---

メニューの **Rimble Text → キーバインド…** を選ぶと、2つのタブが開きます。

- **Default Keymap.jsonc**: 既定の割り当てです。読み取り専用です。
- **Keymap.jsonc**: 自分の割り当てです。変えたいものだけを書いて保存すると、すぐに反映されます。メニューに出るキーも変わります。

## 書き方

```jsonc title="Keymap.jsonc"
// 既定のキーバインド（左のタブ）と同じ形で、変えたいものだけをここに書く。保存すると反映される。
[
	// ⌘J で JSON を圧縮する
	{ "keys": ["super+j"], "command": "minifyJson:" },

	// ⌘K に続けて ⌘F で JSON を整形する（続けて押すキー）
	{ "keys": ["super+k", "super+f"], "command": "formatJson:" },

	// ⌘M の割り当てを外す
	{ "keys": ["super+m"], "command": "noop" },
]
```

| キー | 意味 |
| --- | --- |
| `keys` | 押すキーの並び。続けて押すキーは2つ以上並べる |
| `command` | 実行するコマンド（セレクタ名）。`"noop"` にするとそのキーの割り当てを外す |
| `tag` | 同じコマンドの項目を区別する番号（`selectTabByNumber:` のタブの番号など） |

同じキーが複数あると、後に書いたものが勝ちます。自分のファイルは既定のファイルの後に読むので、既定の割り当てを上書きできます。

### キーの書き方

修飾キーとキーを `+` でつなぎます（例: `super+shift+l`）。

| 修飾キー | 書き方 |
| --- | --- |
| ⌘ | `super` |
| ⌃ | `ctrl` |
| ⌥ | `alt` |
| ⇧ | `shift` |

キーは文字1つ（`a`、`1`、`,`、`]` など）か、次の名前で書きます。

`up` `down` `left` `right` `enter` `tab` `escape` `space` `backspace` `delete` `home` `end` `pageup` `pagedown` `plus`（`+`）`f1`〜`f12`

## コマンド

メニューの項目と同じコマンドが使えます。

| コマンド | 操作 |
| --- | --- |
| `newDocument:` / `openDocument:` / `saveDocument:` / `saveDocumentAs:` / `closeTab:` | 新規タブ / 開く / 保存 / 別名で保存 / タブを閉じる |
| `undo:` / `redo:` / `cut:` / `copy:` / `paste:` / `selectAll:` | 編集 |
| `selectNextOccurrence:` / `skipOccurrence:` | 次の出現を選択に追加 / スキップして次へ |
| `addCaretAbove:` / `addCaretBelow:` / `splitSelectionIntoLines:` | 上・下の行にカーソルを追加 / 行に分割 |
| `showFindBar:` / `showReplaceBar:` / `findNext:` / `findPrevious:` | 検索 / 置換 / 次・前を検索 |
| `selectAllMatches:` / `useSelectionForFind:` / `replaceNext:` / `replaceAllMatches:` | すべての一致を選択 / 選択範囲で探す / 置換して次へ / すべて置換 |
| `showCommandPalette:` / `formatJson:` / `minifyJson:` | コマンドパレット / JSON を整形 / JSON を圧縮 |
| `toggleMarkdownPreview:` | Markdown・CSV・TSV のエディタとプレビューを切り替える（既定は <kbd>⌘</kbd> <kbd>⇧</kbd> <kbd>V</kbd>） |
| `selectNextTab:` / `selectPreviousTab:` / `selectTabByNumber:`（`tag` 1〜9） | タブの切り替え |
| `showTabList:` | タブの一覧 |
| `openSettings:` / `openKeymap:` / `customizeColorScheme:` / `checkForUpdates:` | 設定 / キーバインド / 配色をカスタマイズ / アップデートを確認 |
| `performMiniaturize:` / `hide:` / `terminate:` | しまう / 隠す / 終了 |

| `insertTab:` / `indent:` / `unindent:` | Tab（選択範囲があれば選んだ行のインデント）/ インデントを増やす / インデントを減らす（既定は <kbd>Tab</kbd> / なし / <kbd>⇧</kbd> <kbd>Tab</kbd>） |

メニューにない移動・削除のコマンド（`moveLeft:`、`moveWordRight:`、`deleteToEndOfLine:` など macOS の標準のもの）も割り当てられます。

:::note
- 続けて押すキーと、メニューにないコマンドの割り当ては、エディタで入力している時に働きます。検索バーやコマンドパレットの入力欄では、メニューにある1打のキーだけが働きます。
- 日本語の変換中は、キーバインドより入力が優先されます。
:::

## ファイルの場所

```text
~/Library/Application Support/Rimble Text/Keymap.jsonc
```
