---
name: rimble-visual-check
description: Rimble Text の画面の変化をデバッグビルドで確かめる手順（RIMBLE_DUMP_FRAME で描いたフレームを画像にして見る、検索・パレットなどの操作を RIMBLE_DEBUG_ACTIONS で送る、普段の設定・セッションを汚さない）。描画・配色・タブ・パネルを変えた時に使う。
---

# デバッグビルドで画面を確かめる

キー入力やマウスを送れない環境で、描画の結果を自分の目で確かめるための手順。環境変数の一覧は CLAUDE.md の表にある。

## 準備

- **アプリのバイナリまで作る**: `cargo build`（ワークスペース全体）。`cargo build -p ed-mac` はライブラリしか作らず、`target/debug/rimble-text` は古いままになる（古いバイナリで「設定がない」と言われて迷った）。
- `cargo run` は `-p ed-app` が要る（`rimble-update-sign` もバイナリなので）。
- 設定とセッションは必ずスクラッチパッドの空のディレクトリを使う（`RIMBLE_CONFIG_DIR`・`RIMBLE_SESSION_DIR`）。利用者の `~/Library/Application Support/Rimble Text/` に触らない。

## 1フレームを撮る

```bash
S=<スクラッチパッド>; rm -rf $S/sess && mkdir -p $S/sess $S/cfg
RIMBLE_CONFIG_DIR=$S/cfg RIMBLE_SESSION_DIR=$S/sess RIMBLE_DEMO_MARKED=1 \
RIMBLE_DUMP_FRAME=$S/f.bmp RIMBLE_DEBUG_ACTIONS="1:showFindBar:,1.5:find=fn" \
RIMBLE_DEBUG_QUIT_AFTER_SECS=3 ./target/debug/rimble-text >/dev/null 2>&1 & P=$!
sleep 8; kill $P 2>/dev/null && echo "残っていた（アラートの可能性）" || echo "正常に終了"
sips -s format png $S/f.bmp --out $S/f.png >/dev/null && sips -Z 1400 $S/f.png --out $S/f-small.png >/dev/null
```

- `RIMBLE_DEMO_MARKED=1` で、日本語・絵文字・選択・複数カーソル・IME 変換中の見本の文書になる。
- 撮った PNG は Read で見る。`timeout` コマンドはこの Mac にない（上のように `& sleep; kill` で待つ）。
- 設定を変えて撮る時は `$S/cfg/Settings.jsonc` を書く（例 `{"color_scheme": "Rimble Light"}`）。配色ファイルも `$S/cfg/` に置ける。

## キーとクリックを送る

`RIMBLE_DEBUG_ACTIONS` の `秒:key=super+shift+p`（修飾キーは super・shift・ctrl・alt、キーは英数字・`enter`・`escape`・`up`・`down` など `debug_events.rs` の表にあるもの）と `秒:click=x;y`（ビューの座標。ポイントで、`RIMBLE_DUMP_FRAME` の画像のピクセルの半分）。アプリの中だけで作るイベントなので、利用者の前面のアプリには届かない。

- 標準エラーに `[debug] key super+p → menu` のように、どこが受けたか（window＝ビューのキー割り当て・menu・keyDown）が出る。
- アプリは前面にない（キーウィンドウがない）ので、メニューの宛先・クリックのフォーカスの移り方は AppKit の順を真似ている。WebKit がページへ送ってから送り直す経路は再現しない。
- 結果を変えるイベントを並べる時は、それぞれ別の `RIMBLE_SESSION_DIR` で並行に動かせる（同じディレクトリを使い回さない）。

## 終わらない時（アラートが出ている）

設定や配色に誤りがあると起動時にアラートが出て、終了の予約が止まる。中身はアクセシビリティで読める:

```bash
osascript -e 'tell application "System Events" to tell (first process whose unix id is <PID>) to get value of every static text of window 1'
```

読んだら `kill` で終わらせる。

## 写らないもの・できないこと

- 検索バーの入力欄・ボタンなどの AppKit の部品はフレーム（Metal の描画）に写らない。ウィンドウの画面取り込み（`screencapture -l`）は画面収録の許可がないので失敗する。画面全体の取り込みはしない。
- フルスクリーン（`toggleFullScreen:`）は裏で起動したアプリでは切り替わらない。利用者に確かめてもらう。
- **システムへキー入力を送らない**（`osascript … keystroke` は前面にある利用者のアプリに届く）。
- 写らないものは手動確認の手順（`docs/manual-test-*.md`）に足し、利用者に頼む。

## 起動時間

描画の初期化に触れたら `scripts/bench-startup.sh 5` で中央値を見る（2026-12 時点で約 125ms）。
