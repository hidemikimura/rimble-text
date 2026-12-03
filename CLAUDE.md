# Rimble Text

Rust製の macOS 用テキストエディタ（Sublime Text 風）。設計は [docs/DESIGN.md](docs/DESIGN.md)。
マイルストーン単位で進め、各マイルストーンが終わったら止まって報告し、このファイルを更新する。

## 現在のマイルストーン

- **M0 技術検証: 完了（2026-12-03）** — ウィンドウ、CoreText＋Metal の自前描画、縦スクロール、IME（NSTextInputClient）、起動時間計測。
- **M1 編集の核: 完了（2026-12-03）** — 永続ピースツリー（mmap 対応）、基本編集・複数カーソル・Undo、UTF-8 読み書き（APFS クローン＋mmap、原子的保存）、タブ。
- 次: **M2 未保存復元**（セッション、ジャーナル、APFS クローンの保持）。着手前にユーザー確認が必要な事項がある（M1 報告を参照）。
- 手動確認手順: 編集とタブ [docs/manual-test-m1.md](docs/manual-test-m1.md)、日本語入力 [docs/manual-test-ime.md](docs/manual-test-ime.md)

## 絶対ルール

- メインスレッドでファイルI/OとO(n)処理をしない。
- 最初のフレームに不要な初期化は全て遅延する。
- 変更があった時だけ描画する。アイドル時CPU 0%。
- unsafe は FFI 境界に閉じ込め、`// SAFETY:` コメントを付ける。
- ed-core は単体テストとプロパティテスト（ランダム編集列を `String` と突き合わせ）を必須とする。
- 性能目標に関わる箇所はベンチマークを書き、os_signpost を埋め込む（`ed-mac/src/signpost.rs`）。
- リリース設定: `lto = "fat"`、`codegen-units = 1`、`panic = "abort"`、`strip = true`（ルート Cargo.toml）。
- 設計から外れる判断が必要になったら、実装せず理由を添えて質問する。
- 使用クレートは追加前に `cargo info <crate>` で最新の安定版を確認し、API は `~/.cargo/registry/src` のソースで確かめる（記憶で書かない）。
- 使わないもの: egui、GPUI、winit、wgpu、Tauri、非同期ランタイム（tokio 等）。
- `cargo build --release` と `cargo clippy --workspace --all-targets` は警告ゼロを保つ。

## コマンド

前提: Rust stable（rustup）、Xcode と Metal Toolchain（`xcodebuild -downloadComponent MetalToolchain`）。シェーダは `crates/ed-mac/build.rs` が事前コンパイルする。

```bash
cargo build --release                     # 本体: target/release/rimble-text
cargo test --workspace                    # 単体テスト（proptest の回数は PROPTEST_CASES で増やせる）
cargo bench -p ed-core                    # 100MB 文書での挿入・削除・行検索の遅延
cargo clippy --workspace --all-targets    # lint（警告ゼロ）
cargo fmt --all                           # 整形（rustfmt.toml: max_width=120）
scripts/bench-startup.sh 10               # 起動→最初のフレーム表示の時間を10回計測し中央値を出す
```

環境変数:

| 変数 | 用途 |
| --- | --- |
| `RIMBLE_EXIT_AFTER_FIRST_FRAME=1` | 最初のフレーム表示直後に終了（ベンチ用） |
| `RIMBLE_STARTUP_TRACE=1` | 起動の各段階の経過時間を標準エラーへ出す |
| `RIMBLE_DUMP_FRAME=/path/x.bmp` | デバッグビルドのみ。描いたフレームを毎回 BMP に上書きする（`sips -s format png` で変換）。ファイルを開いた後の画面も確かめられる |
| `RIMBLE_DEMO_MARKED=1` | デバッグビルドのみ。サンプル文書・選択範囲・複数カーソル・IME 変換中の状態で起動 |

コマンドライン引数のファイルを開く（`rimble-text a.txt b.txt`）。存在しないパスは空の新規ファイルとして開く。

os_signpost は Instruments の Points of Interest（サブシステム `io.rimble-text`）に出る。キー入力から描画までは `input to frame` 区間。

## 構成

| クレート | 状態 |
| --- | --- |
| ed-core | M1 実装。std のみ。`Text`（永続ピースツリー）、`Buffer`（Undo・保存済み判定）、`Selections`、`edit_selections` |
| ed-io | M1 実装。`open_utf8`（clonefile→mmap、64MB 以下はクローン不可なら読み込み）、`save_utf8`（一時ファイル→fsync→rename） |
| ed-json / ed-search / ed-cli | 雛形のみ（M3 以降） |
| ed-mac | AppKit シェル・描画・入力・タブ |
| ed-app | バイナリ `rimble-text` |

ed-mac の主なファイル:

- 起動とメニュー: `app.rs`（デリゲート・ウィンドウ）、`menu.rs`
- ビュー: `editor_view.rs`（NSView＋NSTextInputClient）、`editor_mouse.rs`、`editor_actions.rs`（ファイル・タブ・クリップボード・I/O 応答）
- 状態とロジック（AppKit 非依存でテストあり）: `editor_state.rs`、`workspace.rs`（タブ＝文書＋ビュー）、`editing.rs`、`motion.rs`、`commands.rs`（セレクタ名→コマンド）、`ime.rs`（未確定文字列を含む UTF-16 座標）、`tab_bar.rs`、`viewport.rs`
- 描画: `scene.rs`／`scene_chrome.rs`（1フレーム分の矩形列）、`text_layout.rs`（CoreText）、`metrics.rs`（書記素境界）、`glyph_atlas.rs`、`renderer.rs`/`gpu.rs`/`shaders/text.metal`
- I/O: `io_worker.rs`（I/O 専用スレッド。初回の要求で起動し、結果はメインキューへ戻す）、`dialogs.rs`、`pasteboard.rs`

描画は `request_redraw()` がランループに1回だけ予約する方式（AppKit の `setNeedsDisplay`→`updateLayer` には頼らない。M0 で、非アクティブな Space にあるウィンドウでは `updateLayer` が呼ばれないことを確認したため）。最初のフレームは `app.run()` の前に直接描く。

`EditorIvars.state`（RefCell）の借用は、IME の `handleEvent`・モーダルダイアログ・ウィンドウ操作の前に必ず解放する（これらは再入する）。
