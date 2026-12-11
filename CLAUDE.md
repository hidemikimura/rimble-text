# Rimble Text

Rust製の macOS 用テキストエディタ（Sublime Text 風）。設計は [docs/DESIGN.md](docs/DESIGN.md)。
マイルストーン単位で進め、各マイルストーンが終わったら止まって報告し、このファイルを更新する。

## 現在のマイルストーン

- **M0 技術検証: 完了（2026-12-03）** — ウィンドウ、CoreText＋Metal の自前描画、縦スクロール、IME（NSTextInputClient）、起動時間計測。
- **M1 編集の核: 完了（2026-12-03）** — 永続ピースツリー（mmap 対応）、基本編集・複数カーソル・Undo、UTF-8 読み書き（APFS クローン＋mmap、原子的保存）、タブ。
- **M2 未保存復元: 完了（2026-12-03）** — セッション（session.json）、追記ファイル＋ジャーナル、APFS クローンの保持、終了確認の廃止、遅延復元。設計との差は DESIGN.md 6章「実装上の補足」。
- **M3 文字コード: 完了（2026-12-03）** — BOM・simdutf8・chardetng による判定、UTF-8 へ変換してクローンの場所に置く読み込み、指定して開き直す／保存、表現できない文字の扱い、損失ありの警告、ステータスバー、改行コードの変換。設計との差と既知の制限は DESIGN.md 7章「実装上の補足」。
- **M4 大容量: 完了（2026-12-04）** — `pread` による並列集計（行数・UTF-16・文字数・UTF-8 検証）、集計中は先頭だけ読み取り専用で表示＋ステータスバーに進捗、長大行の塊単位の描画、保存・変換も `pread` で読む、チェックポイントの区間をまとめる・集計済みのクローンからの復元。10GB を約2秒で編集可能・常駐メモリ約100MB。設計との差と既知の制限は DESIGN.md 5章「M4 着手時の決定」「実装上の補足」。
- **M5 JSONと検索: 完了（2026-12-04）** — ストリーミングの JSON 整形・圧縮（JSONC は `.jsonc` のみ、インデントはタブ）、検索バー（正規表現・大文字小文字・単語、次／前、置換、すべて置換、すべて選択、ハイライト）、コマンドパレット（メニューから候補を作る）。検索・整形は計算用スレッド。10GB の検索は約2秒。必須7機能が揃った。設計との差と既知の制限は DESIGN.md 8章「実装上の補足（M5）」。
- **M6 仕上げ: 完了（2026-12-04）** — マルチカーソル（⌘D・⌘K ⌘D・⌃⇧↑↓・⌘⇧L・⌘クリック・⌥ドラッグ）、設定とキーバインドの JSONC（⌘, で既定＝読み取り専用と自分のファイルを開き、保存で反映。続けて押すキーも可）、.app の組み立て・署名・公証・DMG のスクリプト（Developer ID での署名・公証まで確認済み）、自前の自動更新（GitHub Releases の latest.json・Ed25519・入れ替えて再起動）。設計との差と既知の制限は DESIGN.md 11章「実装上の補足（M6）」。
- **最初のリリース v0.1.0: 公開（2026-12-04）** — GitHub Releases に DMG・zip・latest.json。Developer ID 署名・公証済み、自動更新の公開鍵を埋め込み。更新の秘密鍵は `~/.config/rimble-text/update-signing.key`（リポジトリには入れない）。次の版は Cargo.toml の `version` を上げ、`RIMBLE_UPDATE_KEY=~/.config/rimble-text/update-signing.key scripts/release.sh "メモ"` の後に表示される `gh release create` で公開する。
- **配色: v0.2.0 で公開（2026-12-04）** — Sublime と同じ `.sublime-color-scheme`（組み込みは Rimble Dark・Rimble Light。globals だけ使う）、画面の部品の色は配色から作る、「配色をカスタマイズ…」、保存で反映。設計との差と既知の制限は DESIGN.md 11章「配色」。
- **v0.2.1 公開（2026-12-04）** — フルスクリーンではタブを左端から並べる。0.2.0 →「アップデートを確認…」→ 0.2.1 の自動更新の通し（ダウンロード・入れ替え・再起動）を利用者が確認した。
- **選択した行のインデント（2026-12-05）** — 範囲選択中の Tab で選んだ行のインデントを増やし、Shift+Tab（`unindent:`）で減らす。キーはキーバインドで変えられる（`indent:` もある）。設計との差と既知の制限は DESIGN.md 11章「選択した行のインデント」。
- **v0.3.0 公開（2026-12-05）** — 選択した行のインデント（Tab / Shift+Tab）。0.2.1 からの自動更新を利用者が確認した。
- **Markdown のプレビュー（2026-12-11）** — `.md`・`.markdown` のタブで、ステータスバーの「編集｜プレビュー」・⌘⇧V（`toggleMarkdownPreview:`）・表示メニューでエディタと WKWebView のプレビューを切り替える。pulldown-cmark（GFM の表・チェックボックスなど）、ローカル画像は data: で埋め込み、JavaScript・外部の画像は使わない。設計との差と既知の制限は DESIGN.md 11章「Markdown のプレビュー」。
- **ファイルのドロップ（2026-12-11）** — Finder などからウィンドウに落としたファイルを新しいタブで開く（⌘O と同じ経路）。Markdown のプレビュー中のテキスト領域でも受ける。設計との差と既知の制限は DESIGN.md 11章「ファイルのドロップ」。
- **v0.4.0 公開（2026-12-11）** — Markdown のプレビューの切り替えとファイルのドロップ。0.3.0 からの自動更新を利用者が確認した。
- **タブの固定幅と横スクロール（2026-12-11）** — タブは設定 `tab_bar_tab_width`（既定 180pt）の同じ幅で並べ、収まらない分はタブバーの上のスクロールで横に送る。選んだタブは見えるまで自動で送り、ドラッグ中に端へ持っていくと送り続ける。手動確認（m1 の 40〜47・44a・44b）は利用者が確認済み。設計との差と既知の制限は DESIGN.md 11章「タブの固定幅と横スクロール」。
- **タブの一覧（2026-12-11）** — ⌘P（`showTabList:`、ウインドウ › タブの一覧…、コマンドパレットからも）でコマンドパレットと同じ形の一覧に開いているタブを並べ、名前で絞り込んで選んだタブへ移る。手動確認で見つかった、パレットの行のクリック・プレビュー中のキー・⌘P と ⇧⌘P の取り違えも直した。手動確認（m1 の 48〜55・54a）は利用者が確認済み。設計との差と既知の制限は DESIGN.md 11章「タブの一覧」。
- **v0.5.0 公開（2026-12-11）** — タブの固定幅と横スクロール、タブの一覧（⌘P）、パレットの行のクリック・プレビュー中のメニューのキーの修正。0.4.0 からの自動更新を利用者が確認した。
- **シンタックスハイライト（2026-12-11）** — tree-sitter で Rust・JSON／JSONC・Markdown（段落の中・コードブロックも）・JavaScript／TypeScript／TSX・Python に色を付ける。色は配色の `rules`（Sublime の選択子、`foreground` だけ）。専用の構文スレッドで差分の再解析、見えている範囲だけ色分け、届くまでは前の色をずらして描く。設定 `syntax_max_file_mb`（既定 2。構文木が文書の約50倍のメモリを使うため、利用者に確認して 50 から変えた）。手動確認（[docs/manual-test-syntax.md](docs/manual-test-syntax.md) の1〜18）は利用者が確認済み。慣性スクロール中に色が付かなかったのを直した。設計との差と既知の制限は DESIGN.md 11章「シンタックスハイライト」。
- **v0.6.0 公開（2026-12-11）** — シンタックスハイライト（Rust・JSON／JSONC・Markdown・JavaScript／TypeScript／TSX・Python）。DMG 4.2MB・zip 3.9MB（0.5.0 は 3.3MB・3.2MB）。0.5.0 からの自動更新は利用者の確認待ち。
- **CSV・TSV のプレビュー（2026-12-11）** — `.csv`・`.tsv`・`.tab` のタブも Markdown と同じ「編集｜プレビュー」・⌘⇧V で表のプレビューに切り替える（1行目が見出し・行番号・数値は右揃え・RFC 4180 の引用）。先頭の 16MB・10,000 行まで。表示メニューの項目は「プレビュー」に改めた（コマンドは `toggleMarkdownPreview:` のまま）。手動確認（[docs/manual-test-markdown.md](docs/manual-test-markdown.md) の19〜25）は利用者が確認済み。設計との差と既知の制限は DESIGN.md 11章「CSV・TSV のプレビュー」。
- **CSS・HTML のシンタックスハイライト（2026-12-11）** — `.css` と `.html`・`.htm`・`.xhtml` に色を付ける（tree-sitter-css 0.25.0・tree-sitter-html 0.23.2）。HTML の `<script>`・`<style>` の中、Markdown のコードブロックの `css`・`html` と HTML ブロックも。手動確認（[docs/manual-test-syntax.md](docs/manual-test-syntax.md) の19〜22）は利用者が確認済み。設計との差と既知の制限は DESIGN.md 11章「シンタックスハイライト」。
- **v0.7.0 公開（2026-12-11）** — CSV・TSV のプレビュー、CSS・HTML のシンタックスハイライト。DMG 4.2MB・zip 4.0MB。0.6.0 からの自動更新は利用者の確認待ち。
- 次: 未定（UI 用フォントの分離など）。
- 手動確認手順: 編集とタブ [docs/manual-test-m1.md](docs/manual-test-m1.md)、日本語入力 [docs/manual-test-ime.md](docs/manual-test-ime.md)、未保存復元 [docs/manual-test-m2.md](docs/manual-test-m2.md)、文字コード [docs/manual-test-m3.md](docs/manual-test-m3.md)、大容量 [docs/manual-test-m4.md](docs/manual-test-m4.md)、JSON と検索 [docs/manual-test-m5.md](docs/manual-test-m5.md)、仕上げ [docs/manual-test-m6.md](docs/manual-test-m6.md)、配色 [docs/manual-test-colors.md](docs/manual-test-colors.md)、Markdown・CSV のプレビュー [docs/manual-test-markdown.md](docs/manual-test-markdown.md)、シンタックスハイライト [docs/manual-test-syntax.md](docs/manual-test-syntax.md)

作業の手順は `.claude/skills/` の skill にまとめてある: 機能の仕上げ `rimble-feature-done`、画面の確認 `rimble-visual-check`、設定・コマンドの追加 `rimble-add-setting-or-command`、リリース `rimble-release`。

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
cargo bench -p ed-json                    # 100MB の JSON の整形・圧縮
cargo bench -p ed-search                  # 100MB の文書の検索・すべて置換
cargo bench -p ed-syntax                  # 構文の初回解析・1文字後の再解析・色分け（SYNTAX_BENCH_MB で大きさ。既定 10）
cargo run --release -p ed-syntax --example memory -- json 5   # 構文木のメモリの目安（/usr/bin/time -l と一緒に）
cargo clippy --workspace --all-targets    # lint（警告ゼロ）
cargo fmt --all                           # 整形（rustfmt.toml: max_width=120）
scripts/bench-startup.sh 10               # 起動→最初のフレーム表示の時間を10回計測し中央値を出す
scripts/make-large-file.sh out.log 10     # 確認用の大きなファイル（GB 指定。LONG_LINE=1 で末尾に100MBの1行を足す）
cargo run --release -p ed-io --example large_file -- <file> [save-to]   # 開く・先頭表示・挿入・保存の時間と常駐メモリ
cargo run --release -p ed-search --example search_file -- <file> <文字列|re:正規表現> [置換]   # 検索・すべて置換の時間と常駐メモリ
npm --prefix site run dev                 # ドキュメントサイト（site/、Astro Starlight）を http://localhost:4321 で確かめる。公開は docs/deploy-site.md
scripts/release.sh [メモ]                 # .app → 署名 →（Developer ID なら）公証 → zip・DMG・latest.json を target/release-artifacts/<版>/ へ
scripts/bundle.sh / sign.sh / make-dmg.sh / notarize.sh   # release.sh の各段（単独でも使える。使い方は各スクリプトの先頭）
cargo run --release -p ed-update --bin rimble-update-sign -- keygen <秘密鍵ファイル>   # 自動更新の署名鍵（秘密鍵はリポジトリに入れない）
```

配布の環境変数（release.sh）: `RIMBLE_SIGN_IDENTITY`（証明書。既定は Developer ID → Apple Development → アドホック）、`RIMBLE_NOTARY_PROFILE`（`notarytool store-credentials` の名前。既定 rimble-notary）、`RIMBLE_UPDATE_KEY`（秘密鍵ファイル。あれば公開鍵を .app に埋め込み latest.json を作る）。版はルート Cargo.toml の `version`。

環境変数:

| 変数 | 用途 |
| --- | --- |
| `RIMBLE_EXIT_AFTER_FIRST_FRAME=1` | 最初のフレーム表示直後に終了（ベンチ用） |
| `RIMBLE_STARTUP_TRACE=1` | 起動の各段階の経過時間を標準エラーへ出す |
| `RIMBLE_DUMP_FRAME=/path/x.bmp` | デバッグビルドのみ。描いたフレームを毎回 BMP に上書きする（`sips -s format png` で変換）。ファイルを開いた後の画面も確かめられる |
| `RIMBLE_DEMO_MARKED=1` | デバッグビルドのみ。サンプル文書・選択範囲・複数カーソル・IME 変換中の状態で起動 |
| `RIMBLE_CONFIG_DIR=/path` | 設定・キーバインドのファイルの置き場所を変える（既定は `~/Library/Application Support/Rimble Text/`） |
| `RIMBLE_SESSION_DIR=/path` | セッションの保存先を変える（既定は `~/Library/Application Support/Rimble Text/session/`）。確認やテストで普段のセッションを汚さないために使う |
| `RIMBLE_FLUSH_INTERVAL_SECS=2` | 未保存の編集をジャーナルへ書き出す間隔（設定の `session_flush_seconds` より優先。既定30秒） |
| `RIMBLE_DEBUG_TYPE=文字列` | デバッグビルドのみ。起動時の無題タブと開いた各ファイルにその文字列を入力する（キー入力を送れない環境での `kill -9` 復元の確認用） |
| `RIMBLE_DEBUG_QUIT_AFTER_SECS=2` | デバッグビルドのみ。指定秒後に通常の終了（Cmd+Q と同じ経路）をする |
| `RIMBLE_DEBUG_ACTIONS="1:showFindBar:,1.5:find=abc,2:findNext:"` | デバッグビルドのみ。「秒:セレクタ」をエディタビューへ順に送る。`find=`・`regex=`（正規表現モード）・`replace=` は検索バーの入力欄、`palette=` はパレットの入力欄に入れる。`palette-enter` はパレットで Enter。`key=super+p` はキーを押し、`click=x;y` はビューの座標（ポイント。`RIMBLE_DUMP_FRAME` の画像は2倍のピクセル）をクリックする（アプリの中だけで作るイベント。システムには送らない）。`scroll=-400` は縦にスクロールする（ポイント。負の値で上へ）。キー入力を送れない環境での確認用 |
| `RIMBLE_DUMP_PREVIEW=/path/x` | デバッグビルドのみ。Markdown のプレビューの HTML を `x.html`、読み終えた後の表示を `x.tiff` に書き出す（WebView は `RIMBLE_DUMP_FRAME` に写らないため） |
| `RIMBLE_DEBUG_SAVE_AFTER_SECS=10` | デバッグビルドのみ。指定秒後にアクティブなタブを保存する（Cmd+S と同じ経路） |

コマンドライン引数のファイルを開く（`rimble-text a.txt b.txt`）。存在しないパスは空の新規ファイルとして開く。

os_signpost は Instruments の Points of Interest（サブシステム `io.rimble-text`）に出る。キー入力から描画までは `input to frame` 区間。ファイルを開くのは `open file` 区間で、先頭を表示できた時点に `open preview ready` が出る。計算用スレッドの処理は `format json`・`search`・`replace all`・`next occurrence`（⌘D）・`markdown preview` 区間。構文スレッドは `syntax parse`（差分の再解析）・`syntax highlight`（見えている範囲の色分け）区間。設定の読み込みは `load config` 区間。

## 構成

| クレート | 状態 |
| --- | --- |
| ed-core | M4 実装。std のみ。`Text`（永続ピースツリー。`piece_refs`（連続区間はまとめる）/`from_piece_refs`/`from_piece_refs_indexed` でジャーナルから組み直す。`from_indexed` は並列集計の結果から、`from_added` は変換結果の全文から。`read_chunks` は元ファイルを `ByteSource::read_range`（pread）で読む。`char_counts` は長大行の横位置の見積もり用）、`TextSummary`（ベクトル化した集計）、`indent`（選んだ行のインデントの置換列。`Buffer::apply_edits` で適用）、`Buffer`（Undo・保存済み判定・未書き出しの追記内容・`replace_all`）、`Selections`、`edit_selections`、`convert_line_endings`、`Text::changed_range`（`diff.rs`。2つのスナップショットの変わった範囲。同じソースの区間はバイトを比べない） |
| ed-io | M4 実装。`open_text`/`open_text_observed`（`OpenObserver` に先頭の表示と進捗を渡す。文字コード判定は先頭1MB。UTF-8 はセッションの `clones/<id>` へ clonefile→`index.rs` が pread で並列集計・検証、それ以外は UTF-8 に変換してそこへ書く。クローン不可なら64MB 以下はコピー）、`save_text`（`SaveFormat` の文字コード・BOM で一時ファイル→fsync→rename）、`encoding`（`encoding_choices`・判定・変換）、`SessionDir`・`journal`（追記ファイル＋CRC 付きチェックポイント）・`session_file`（session.json）・`restore_buffer` |
| ed-json | M5 実装。std のみ。`Formatter`（`feed`/`finish` で区切って渡せるストリーミング整形。`token.rs` が字句、`formatter.rs` が構造とインデント）、`format`、`Options{style, jsonc, newline, indent}`（`Indent::Tab`/`Spaces(n)`）、`JsonError{offset, kind}`（日本語の Display） |
| ed-search | M5 実装。`Query`・`Matcher`（regex::bytes。リテラルはエスケープ、単語単位は `\b(?:…)\b`）、`find_all`（`scan.rs`: 4MB の窓を pread で読む。64KB の重なり）、`find_first`（⌘D 用。受け入れる最初の一致）、`replace_all`（`Text::replace_ranges` で新しいテキスト）、`expand_one` |
| ed-update | M6 実装。`Manifest`（latest.json。版・https の URL・SHA-256・署名・メモ）、`Version`、`signed_message`（接頭辞・版・SHA-256）、`verify`・`check_archive`・`sign_manifest`、16進の鍵と署名。バイナリ `rimble-update-sign` |
| ed-syntax | tree-sitter の構文と色分け（AppKit 非依存。Rust・JSON・Markdown・JS／TS／TSX・Python・CSS・HTML）。`Language`（拡張子・注入の名前から）、`SyntaxDocument`（`update` で差分の再解析・止められる、`highlight(range)` で `Span` の列。注入も）、`scope`（キャプチャ名→Sublime のスコープ、色分けの番号 `Style`）、`selector`（配色の `scope` の選択子と点数）、`config.rs`（文法と問い合わせ。使う時に作る。規則の優先は後の規則、JSON だけ先の規則） |
| ed-cli | 雛形のみ |
| assets/（クレートではない） | `AppIcon.icon`（アプリのアイコン。Icon Composer の書類。`scripts/bundle.sh` が actool で .app に入れる） |
| site/（クレートではない） | ドキュメントサイト。Astro Starlight・日本語。ページは `site/src/content/docs/`、サイドバーは `site/astro.config.mjs`。Cloudflare Workers（静的アセット、`site/wrangler.jsonc`）の GitHub 連携で rimble-text.io に公開（`docs/deploy-site.md`）。機能を変えたらここも直す |
| ed-mac | AppKit シェル・描画・入力・タブ・Markdown のプレビュー（WKWebView） |
| ed-app | バイナリ `rimble-text` |

ed-mac の主なファイル:

- 起動とメニュー: `app.rs`（デリゲート・ウィンドウ。セッションより先に設定・キーバインドの読み込みを頼む）、`menu.rs`（項目はタイトルとアクションだけ。キーは `apply_keymap` がキーバインドから付ける。`perform` で項目を実行）
- ビュー: `editor_view.rs`（NSView＋NSTextInputClient＋NSDraggingDestination）、`file_drop.rs`（ドロップ先の登録・ドラッグ中の内容からファイルのパスを取り出す。テストあり）、`editor_mouse.rs`、`editor_actions.rs`（ファイル・タブ・クリップボード・I/O 応答）、`save_actions.rs`（保存・損失ありの確認・表現できない文字）、`encoding_actions.rs`（開き直す・文字コードを指定して保存・改行コードの変換・ステータスバーのクリック（メニュー・パスのコピー）・validateMenuItem）
- 状態とロジック（AppKit 非依存でテストあり）: `editor_state.rs`、`workspace.rs`（タブ＝文書＋ビュー、復元待ちのタブ、読み込みの進捗と先頭表示）、`long_line.rs`（長大行の塊の分け方と横位置の見積もり。短い行は行全体を1つの塊として返す）、`session.rs`（session.json の組み立てと flush する差分の収集）、`editing.rs`、`motion.rs`、`commands.rs`（セレクタ名→コマンド）、`ime.rs`（未確定文字列を含む UTF-16 座標。表示行は塊単位）、`tab_bar.rs`（`TabStrip`: タブ列の配置・横スクロールの範囲・選んだタブを見せる量・当たり判定）、`status_bar.rs`（項目・当たり判定・文字コードの選択肢の番号・左端のカーソル位置／選択文字数・パスのコピーボタンの文言）、`viewport.rs`
- 描画: `scene.rs`／`scene_chrome.rs`（1フレーム分の矩形列。検索の一致・検索バーの背景・パレットの一覧も）、`text_layout.rs`（CoreText）、`metrics.rs`（書記素境界）、`glyph_atlas.rs`、`renderer.rs`/`gpu.rs`/`shaders/text.metal`
- タブの一覧: `tab_list.rs`（候補の名前とフォルダの表記。テストあり）。パレットの入力欄・一覧を使い、`palette_actions.rs` の `PaletteTargets::Tabs` で選んだタブへ移る
- JSON・検索・パレット: `compute_worker.rs`（計算用スレッド。JSON・検索・すべて置換。最初に使う時に起こす）、`json_format.rs`／`json_actions.rs`（整形する範囲・設定、応答の振り分け）、`find.rs`（検索結果・次／前・件数・`FindSession`）、`find_bar.rs`（AppKit の部品）、`find_actions.rs`、`palette.rs`（あいまい検索・状態・配置）、`palette_actions.rs`（メニューから候補を集めて実行。タブの一覧も開く）
- マルチカーソル: `multi_cursor.rs`（⌘D の条件と追加・スキップ、`OccurrenceQueue`、⌃⇧↑↓、⌘⇧L、矩形選択、`word_range`。テストあり）、`multi_cursor_actions.rs`（選択メニューのアクション、⌘D の結果の受け取り、⌥ドラッグ）
- 設定とキーバインド: `settings.rs`（`Settings`・JSONC の読み取り `parse_jsonc`。既定は `default_settings.jsonc` を埋め込み）、`keymap.rs`（`Stroke`・`Keymap::lookup`/`menu_key`。既定は `default_keymap.jsonc`）、`config_files.rs`（置き場所・読み取り専用の判定・保存で読み直すファイル）、`config_io.rs`（I/O スレッドで既定のファイルを書き出す・読む）、`config_actions.rs`（反映・⌘, で開く）、`key_bindings.rs`（続けて押すキーとメニューにない割り当ての実行）。読み取り専用のタブは `EditorState::writable_tab` が `None` を返す（編集の経路はすべてこれを通す）
- シンタックスハイライト: `syntax.rs`（結果 `Highlights` の持ち方・編集後にずらす・頼む範囲 `wanted_ranges`・タブごとの `SyntaxView`。テストは `syntax_tests.rs`）、`syntax_worker.rs`（構文スレッド。溜まった依頼をタブごとに最後だけ処理、内容が変わったら解析を止める、構文木は合計の大きさで捨てる。結果はチャネルに入れ、描く時にも取る）、`syntax_actions.rs`（描く直前 `render_now` に頼む・受け取る）、`syntax_colors.rs`（配色の `rules` → 番号ごとの色）。グリフの色は `scene.rs` の `colored_glyphs`（グリフの文字の位置は `text_layout.rs` の `ShapedGlyph::byte`）
- 配色: `color.rs`（色の書き方の読み取り `parse_color`。テストは `color_tests.rs`）、`color_names.rs`（CSS の色名）、`color_scheme.rs`（`Colors`・組み込みと利用者のファイルの重ね合わせ `load`・画面の部品の色。組み込みは同じ場所の `Rimble Dark.sublime-color-scheme`／`Rimble Light.sublime-color-scheme` を埋め込み。テストは `color_scheme_tests.rs`）。色は `EditorState::colors` にあり、`Painter::colors` で描画へ渡す
- Markdown のプレビュー: `markdown.rs`（対象の判定・HTML と CSS・CSP。テストあり）、`markdown_refs.rs`（ローカル画像を data: の URL に・相対パスのリンクを file URL に。テストあり）、`preview_file.rs`（HTML の一時ファイル。テストあり）、`preview.rs`（何を出しているか `PreviewSync`・リンクの扱い。テストあり）、`preview_view.rs`（WKWebView のサブクラス `PreviewWebView`（ファイルのドロップを受けて新しいタブで開く）とナビゲーションのデリゲート）、`preview_actions.rs`（切り替え・出し入れ・配置）。CSV・TSV の表は `csv_preview.rs`（区切りの判定・RFC 4180 の読み取り・表の HTML。テストあり）、種類は `preview.rs` の `PreviewKind`（拡張子から `kind_for`）。プレビュー中は `EditorState::editable_tab` が `None`
- 自動更新: `update_check.rs`（Info.plist からの設定、署名の確認と版の比較、展開、入れ替えスクリプト。テストあり）、`update_net.rs`（NSURLSession）、`update_actions.rs`（アップデートを確認…、起動10秒後の確認）
- デバッグ用: `frame_dump.rs`（フレームの書き出しと `RIMBLE_DEBUG_*`）、`debug_events.rs`（`key=`・`click=` のイベントを作って配る）
- I/O: `io_worker.rs`（I/O 専用スレッド。起動時にセッションを読むため `run()` の最初で起こし、結果はメインキューへ戻す）、`persistence.rs`（セッション書き出しの予約・flush・起動時の復元・通知・クローン容量の上限）、`dialogs.rs`、`pasteboard.rs`

描画は `request_redraw()` がランループに1回だけ予約する方式（AppKit の `setNeedsDisplay`→`updateLayer` には頼らない。M0 で、非アクティブな Space にあるウィンドウでは `updateLayer` が呼ばれないことを確認したため）。最初のフレームは `app.run()` の前に直接描く。

`EditorIvars.state`（RefCell）の借用は、IME の `handleEvent`・モーダルダイアログ・ウィンドウ操作（`makeFirstResponder` を含む。入力欄のデリゲートが再入する）の前に必ず解放する（これらは再入する）。

検索バーとパレットの入力欄はエディタビューの子なので、メニューのアクションは入力欄にいてもビューへ届く。Undo/Redo はエディタにフォーカスがない時は入力欄（ウィンドウの undoManager）に任せる。
