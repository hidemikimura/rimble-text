---
name: rimble-add-setting-or-command
description: Rimble Text に設定の項目（Settings.jsonc）やメニューのコマンド・キーの割り当てを足す時に、触る場所の一覧。新しい設定・新しいメニュー項目・新しいショートカットを作る時に使う。
---

# 設定の項目・コマンドを足す

足し忘れると、既定の設定のテストが落ちる・パレットに出ない・ドキュメントと食い違う。下の場所を全部見る（パスは `crates/ed-mac/src/`）。

## 設定の項目

1. `settings.rs`: `Settings` のフィールドと `Default`、`apply()` の `match` に腕を足す。型や範囲が合わない時は `wrong("…")` で日本語の説明を返す（その項目は既定のまま、ほかは反映される）。
2. `default_settings.jsonc`: 説明のコメント付きで既定の値を書く（ここが利用者の見る正本）。
3. `settings_tests.rs`:
   - `the_default_file_matches_the_default_values` の初期値を既定と違う値にし、項目の数（`defaults.len()`）を1つ増やす。
   - 新しい項目のテストを足す。
4. 反映する所: `config_actions.rs` の `apply_config`（`ConfigLoad::Settings`）→ `EditorState::apply_settings`。I/O や O(n) の準備が要るなら `config_io::load`（I/O スレッド）で済ませて結果だけ渡す（配色の `Colors` がその例）。
5. 起動時は最初のフレームの前に設定が届く（I/O スレッドが順に処理するため）。最初のフレームの描画に要らない初期化は遅らせる。
6. 文書: `site/src/content/docs/settings/settings.md` の表、DESIGN.md 11章の設定の項目の列挙。

## メニューのコマンド

1. `menu.rs`: 項目は `("タイトル…", sel!(fooBar:))` だけを書く（キーは書かない）。
2. `editor_view.rs`: `#[unsafe(method(fooBar:))]` のアクションを足し、本体は `*_actions.rs` のメソッドに置く。
   - RefCell の借用は、ダイアログ・`makeFirstResponder`・ウィンドウ操作の前に解放する。
   - 読み取り専用のタブを書き換える操作は、`EditorState::writable_tab` を通す。
3. 有効・無効の判定は `editor_view.rs` の `validateMenuItem:`。
4. コマンドパレットはメニューから候補を作るので、足す作業は要らない（`palette_actions.rs`）。
5. キーの割り当ては `default_keymap.jsonc` に `{ "keys": ["super+shift+x"], "command": "fooBar:" }`。メニュー項目のキーもここから付く。
   - 続けて押すキー（`["super+k", "super+d"]`）や、メニューにないコマンドも書ける。
   - 既存のキーと重ならないか確かめる。
6. 文書:
   - `site/src/content/docs/settings/keymap.md` のコマンドの一覧
   - `reference/shortcuts.md`（キーがあれば）
   - 機能のページ（`guide/`）
7. デバッグビルドでは `RIMBLE_DEBUG_ACTIONS="1:fooBar:"` で送って確かめられる（`rimble-visual-check`）。

## I/O を伴うコマンド

ファイルを読む・書くコマンドは `io_worker.rs` に `IoRequest`／`IoResponse` の型を足し、結果を `editor_actions.rs` の応答の振り分けで受ける（例: `PrepareColorScheme` → `ConfigPrepared`）。メインスレッドでファイル I/O をしない。
