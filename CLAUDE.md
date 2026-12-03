# Rimble Text

Rust製の macOS 用テキストエディタ（Sublime Text 風）。設計は [docs/DESIGN.md](docs/DESIGN.md)。
マイルストーン単位で進め、各マイルストーンが終わったら止まって報告し、このファイルを更新する。

## 現在のマイルストーン

- **M0 技術検証: 完了（2026-12-03）** — ウィンドウ、CoreText＋Metal の自前描画、縦スクロール、IME（NSTextInputClient）、起動時間計測。
- 次: **M1 編集の核**（ピースツリー mmap 対応込み、基本編集、Undo、UTF-8 読み書き、タブ）。着手前にユーザー確認が必要な事項がある（M0 報告を参照）。
- 日本語入力の手動確認手順: [docs/manual-test-ime.md](docs/manual-test-ime.md)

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
cargo test --workspace                    # 単体テスト
cargo clippy --workspace --all-targets    # lint（警告ゼロ）
cargo fmt --all                           # 整形（rustfmt.toml: max_width=120）
scripts/bench-startup.sh 10               # 起動→最初のフレーム表示の時間を10回計測し中央値を出す
```

環境変数:

| 変数 | 用途 |
| --- | --- |
| `RIMBLE_EXIT_AFTER_FIRST_FRAME=1` | 最初のフレーム表示直後に終了（ベンチ用） |
| `RIMBLE_STARTUP_TRACE=1` | 起動の各段階の経過時間を標準エラーへ出す |
| `RIMBLE_DUMP_FRAME=/path/x.bmp` | デバッグビルドのみ。最初のフレームを BMP に書き出す（`sips -s format png` で変換） |
| `RIMBLE_DEMO_MARKED=1` | デバッグビルドのみ。IME 変換中の状態を模擬して起動 |

os_signpost は Instruments の Points of Interest（サブシステム `app.rimble.text`）に出る。

## 構成

| クレート | 状態 |
| --- | --- |
| ed-core / ed-io / ed-json / ed-search / ed-cli | 雛形のみ（M1 以降） |
| ed-mac | M0 実装。`scratch_buffer.rs` は仮バッファで M1 で ed-core に置き換える |
| ed-app | バイナリ `rimble-text` |

ed-mac の主なファイル: `app.rs`（起動）、`editor_view.rs`（NSView＋NSTextInputClient）、`editor_state.rs`、`text_layout.rs`（CoreText）、`glyph_atlas.rs`、`renderer.rs`/`gpu.rs`/`shaders/text.metal`（Metal）、`scene.rs`（1フレーム分の矩形列）、`viewport.rs`（スクロール）。

描画は `request_redraw()` がランループに1回だけ予約する方式（AppKit の `setNeedsDisplay`→`updateLayer` には頼らない。M0 で、非アクティブな Space にあるウィンドウでは `updateLayer` が呼ばれないことを確認したため）。最初のフレームは `app.run()` の前に直接描く。
