# Rimble Text

Rust製の macOS 用テキストエディタ（Sublime Text 風）。設計は [docs/DESIGN.md](docs/DESIGN.md)。
マイルストーン単位で進め、各マイルストーンが終わったら止まって報告し、このファイルを更新する。

## 現在のマイルストーン

- **M0 技術検証: 完了（2026-12-03）** — ウィンドウ、CoreText＋Metal の自前描画、縦スクロール、IME（NSTextInputClient）、起動時間計測。
- **M1 編集の核: 完了（2026-12-03）** — 永続ピースツリー（mmap 対応）、基本編集・複数カーソル・Undo、UTF-8 読み書き（APFS クローン＋mmap、原子的保存）、タブ。
- **M2 未保存復元: 完了（2026-12-03）** — セッション（session.json）、追記ファイル＋ジャーナル、APFS クローンの保持、終了確認の廃止、遅延復元。設計との差は DESIGN.md 6章「実装上の補足」。
- **M3 文字コード: 完了（2026-12-03）** — BOM・simdutf8・chardetng による判定、UTF-8 へ変換してクローンの場所に置く読み込み、指定して開き直す／保存、表現できない文字の扱い、損失ありの警告、ステータスバー、改行コードの変換。設計との差と既知の制限は DESIGN.md 7章「実装上の補足」。
- **M4 大容量: 完了（2026-12-04）** — `pread` による並列集計（行数・UTF-16・文字数・UTF-8 検証）、集計中は先頭だけ読み取り専用で表示＋ステータスバーに進捗、長大行の塊単位の描画、保存・変換も `pread` で読む、チェックポイントの区間をまとめる・集計済みのクローンからの復元。10GB を約2秒で編集可能・常駐メモリ約100MB。設計との差と既知の制限は DESIGN.md 5章「M4 着手時の決定」「実装上の補足」。
- 次: **M5 JSONと検索**（JSON整形・圧縮、検索・置換、コマンドパレット。必須7機能が揃う）。
- 手動確認手順: 編集とタブ [docs/manual-test-m1.md](docs/manual-test-m1.md)、日本語入力 [docs/manual-test-ime.md](docs/manual-test-ime.md)、未保存復元 [docs/manual-test-m2.md](docs/manual-test-m2.md)、文字コード [docs/manual-test-m3.md](docs/manual-test-m3.md)、大容量 [docs/manual-test-m4.md](docs/manual-test-m4.md)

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
scripts/make-large-file.sh out.log 10     # 確認用の大きなファイル（GB 指定。LONG_LINE=1 で末尾に100MBの1行を足す）
cargo run --release -p ed-io --example large_file -- <file> [save-to]   # 開く・先頭表示・挿入・保存の時間と常駐メモリ
```

環境変数:

| 変数 | 用途 |
| --- | --- |
| `RIMBLE_EXIT_AFTER_FIRST_FRAME=1` | 最初のフレーム表示直後に終了（ベンチ用） |
| `RIMBLE_STARTUP_TRACE=1` | 起動の各段階の経過時間を標準エラーへ出す |
| `RIMBLE_DUMP_FRAME=/path/x.bmp` | デバッグビルドのみ。描いたフレームを毎回 BMP に上書きする（`sips -s format png` で変換）。ファイルを開いた後の画面も確かめられる |
| `RIMBLE_DEMO_MARKED=1` | デバッグビルドのみ。サンプル文書・選択範囲・複数カーソル・IME 変換中の状態で起動 |
| `RIMBLE_SESSION_DIR=/path` | セッションの保存先を変える（既定は `~/Library/Application Support/Rimble Text/session/`）。確認やテストで普段のセッションを汚さないために使う |
| `RIMBLE_FLUSH_INTERVAL_SECS=2` | 未保存の編集をジャーナルへ書き出す間隔（既定30秒） |
| `RIMBLE_DEBUG_TYPE=文字列` | デバッグビルドのみ。起動時の無題タブと開いた各ファイルにその文字列を入力する（キー入力を送れない環境での `kill -9` 復元の確認用） |
| `RIMBLE_DEBUG_QUIT_AFTER_SECS=2` | デバッグビルドのみ。指定秒後に通常の終了（Cmd+Q と同じ経路）をする |
| `RIMBLE_DEBUG_SAVE_AFTER_SECS=10` | デバッグビルドのみ。指定秒後にアクティブなタブを保存する（Cmd+S と同じ経路） |

コマンドライン引数のファイルを開く（`rimble-text a.txt b.txt`）。存在しないパスは空の新規ファイルとして開く。

os_signpost は Instruments の Points of Interest（サブシステム `io.rimble-text`）に出る。キー入力から描画までは `input to frame` 区間。ファイルを開くのは `open file` 区間で、先頭を表示できた時点に `open preview ready` が出る。

## 構成

| クレート | 状態 |
| --- | --- |
| ed-core | M4 実装。std のみ。`Text`（永続ピースツリー。`piece_refs`（連続区間はまとめる）/`from_piece_refs`/`from_piece_refs_indexed` でジャーナルから組み直す。`from_indexed` は並列集計の結果から、`from_added` は変換結果の全文から。`read_chunks` は元ファイルを `ByteSource::read_range`（pread）で読む。`char_counts` は長大行の横位置の見積もり用）、`TextSummary`（ベクトル化した集計）、`Buffer`（Undo・保存済み判定・未書き出しの追記内容・`replace_all`）、`Selections`、`edit_selections`、`convert_line_endings` |
| ed-io | M4 実装。`open_text`/`open_text_observed`（`OpenObserver` に先頭の表示と進捗を渡す。文字コード判定は先頭1MB。UTF-8 はセッションの `clones/<id>` へ clonefile→`index.rs` が pread で並列集計・検証、それ以外は UTF-8 に変換してそこへ書く。クローン不可なら64MB 以下はコピー）、`save_text`（`SaveFormat` の文字コード・BOM で一時ファイル→fsync→rename）、`encoding`（`encoding_choices`・判定・変換）、`SessionDir`・`journal`（追記ファイル＋CRC 付きチェックポイント）・`session_file`（session.json）・`restore_buffer` |
| ed-json / ed-search / ed-cli | 雛形のみ（M3 以降） |
| ed-mac | AppKit シェル・描画・入力・タブ |
| ed-app | バイナリ `rimble-text` |

ed-mac の主なファイル:

- 起動とメニュー: `app.rs`（デリゲート・ウィンドウ）、`menu.rs`
- ビュー: `editor_view.rs`（NSView＋NSTextInputClient）、`editor_mouse.rs`、`editor_actions.rs`（ファイル・タブ・クリップボード・I/O 応答）、`save_actions.rs`（保存・損失ありの確認・表現できない文字）、`encoding_actions.rs`（開き直す・文字コードを指定して保存・改行コードの変換・ステータスバーのクリック（メニュー・パスのコピー）・validateMenuItem）
- 状態とロジック（AppKit 非依存でテストあり）: `editor_state.rs`、`workspace.rs`（タブ＝文書＋ビュー、復元待ちのタブ、読み込みの進捗と先頭表示）、`long_line.rs`（長大行の塊の分け方と横位置の見積もり。短い行は行全体を1つの塊として返す）、`session.rs`（session.json の組み立てと flush する差分の収集）、`editing.rs`、`motion.rs`、`commands.rs`（セレクタ名→コマンド）、`ime.rs`（未確定文字列を含む UTF-16 座標。表示行は塊単位）、`tab_bar.rs`、`status_bar.rs`（項目・当たり判定・文字コードの選択肢の番号・左端のカーソル位置／選択文字数・パスのコピーボタンの文言）、`viewport.rs`
- 描画: `scene.rs`／`scene_chrome.rs`（1フレーム分の矩形列）、`text_layout.rs`（CoreText）、`metrics.rs`（書記素境界）、`glyph_atlas.rs`、`renderer.rs`/`gpu.rs`/`shaders/text.metal`
- I/O: `io_worker.rs`（I/O 専用スレッド。起動時にセッションを読むため `run()` の最初で起こし、結果はメインキューへ戻す）、`persistence.rs`（セッション書き出しの予約・flush・起動時の復元・通知・クローン容量の上限）、`dialogs.rs`、`pasteboard.rs`

描画は `request_redraw()` がランループに1回だけ予約する方式（AppKit の `setNeedsDisplay`→`updateLayer` には頼らない。M0 で、非アクティブな Space にあるウィンドウでは `updateLayer` が呼ばれないことを確認したため）。最初のフレームは `app.run()` の前に直接描く。

`EditorIvars.state`（RefCell）の借用は、IME の `handleEvent`・モーダルダイアログ・ウィンドウ操作の前に必ず解放する（これらは再入する）。
