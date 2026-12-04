---
name: rimble-feature-done
description: Rimble Text で機能や修正を作り終えた時の仕上げ（検査・独立したレビュー・DESIGN.md／CLAUDE.md／手動確認／ドキュメントサイトの更新・報告）。コードを変えた作業を「終わり」と言う前に必ず使う。
---

# 機能の仕上げ

CLAUDE.md の絶対ルールが前提。ここでは終わる前にやることを順に並べる。

## 1. 検査（警告ゼロ）

```bash
export PATH=$HOME/.cargo/bin:$PATH
cargo fmt --all
cargo clippy --workspace --all-targets   # 警告ゼロ
cargo test --workspace                   # 失敗ゼロ
cargo build --release                    # 警告ゼロ
```

- clippy の `large_enum_variant` は大きい方を `Box` にする。
- 既定の設定の項目を増やしたら、`settings_tests.rs` の `the_default_file_matches_the_default_values`（項目の数）も直す。
- 描画・性能に関わる変更は `rimble-visual-check` で画面を見て、`scripts/bench-startup.sh 5` で起動時間も見る。

## 2. 独立したレビュー

自分の結論を渡さずに、サブエージェント（general-purpose）にレビューを頼む。頼む内容:

- `git diff` と新しいファイルの一覧、CLAUDE.md の絶対ルール（メインスレッドで I/O・O(n) をしない、`unsafe` は FFI だけで `// SAFETY:`、RefCell の借用はモーダル・ウィンドウ操作の前に解放）。
- 見てほしいのは正しさの不具合だけ（パニック・境界値・パスの扱い・RefCell の二重借用・既存の動作を壊していないか）。ファイルは編集させない。

返ってきた指摘は、自分で確かめてから直す（テストを足す）。直さないものは理由を報告に書く。

## 3. 文書（機能を変えたら全部）

| 文書 | 書くこと |
| --- | --- |
| `docs/DESIGN.md` | 該当する章に「実装上の補足」「既知の制限」。利用者に確認した決定は「決定（利用者に確認済み）」として残す。仕様が曖昧で解釈を選んだ所はその解釈 |
| `CLAUDE.md` | 「現在のマイルストーン」の1行、構成の表・ed-mac の主なファイル（新しいファイル）、手動確認手順のリンク、新しい環境変数 |
| `docs/manual-test-*.md` | 自分で確かめられなかった操作（キー入力・AppKit の部品・フルスクリーン・IME）を番号付きの表で。起動コマンドは `cargo run --release -p ed-app` |
| `site/src/content/docs/` | 利用者向けの説明（日本語）。新しいページは `site/astro.config.mjs` のサイドバーにも足す。設定は `settings/settings.md` の表、メニューのコマンドは `settings/keymap.md` の一覧、キーは `reference/shortcuts.md` |

サイトを変えたら `npm --prefix site run build` が通ることを確かめる（`/404` の警告は無害）。サイトは main にプッシュすると Cloudflare に公開される。

## 4. 報告とコミット

- 報告・質問・ボタンは日本語。確かめたこと・確かめられなかったこと（手動確認の番号）・設計からの解釈を分けて書く。
- コミット・プッシュは利用者が言った時だけ。main に直接、`<type>: <説明>` の形で、末尾に Co-Authored-By の行を付ける。
- リリースは `rimble-release` を使う。
