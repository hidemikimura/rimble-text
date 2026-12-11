---
title: よくある質問
description: Rimble Text についてよく聞かれること。
---

## 終了する時に保存を聞かれません

そのように作っています。未保存のタブは次に起動した時にそのまま戻ります。詳しくは[未保存の編集の復元](/guide/session/)を見てください。保存したい時は <kbd>⌘</kbd> <kbd>S</kbd> を押してください。

## 文字化けしました

文字コードの判定が外れています。ステータスバーの文字コードをクリックし、「文字コードを指定して開き直す」から正しい文字コードを選んでください。[文字コードと改行コード](/guide/encoding/)

## タブ名やステータスバーの文字がはみ出します

`font_size` を大きくしていると、タブバーなどの文字も大きくなります。今の版では、エディタと画面の部品で同じフォントを使っているためです。

## Intel の Mac で使えますか

使えません。Apple シリコン（M1 以降）の Mac で、macOS 26.7 以降が必要です。

## シンタックスハイライトはありますか

あります。Rust・JSON・Markdown・JavaScript・TypeScript・Python・CSS・HTML に対応しています。2MB より大きいファイルには既定では色を付けません。[シンタックスハイライト](/guide/syntax-highlighting/)を見てください。

## 設定を初めの状態に戻したい

`~/Library/Application Support/Rimble Text/Settings.jsonc`（キーバインドは `Keymap.jsonc`）を削除するか、中身を空の `{}`（キーバインドは `[]`）にして保存してください。

## 不具合を見つけました

[GitHub の Issues](https://github.com/hidemikimura/rimble-text/issues) に、macOS の版・操作の手順・起きたことを書いて知らせてください。
