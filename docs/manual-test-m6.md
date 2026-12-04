# 仕上げ（M6）の手動確認手順

マルチカーソル、設定とキーバインド、配布物の作成、自動更新を人が確認する手順です。所要時間は約20分（自動更新の通しを除く）。

自動テストでは次を確かめています。

- ed-mac: ⌘D の単語への広げ方と探す条件、出現の追加・スキップ、選択済みの出現の判定、上下の行へのカーソル追加（短い行を越えても x を保つ）、⌘⇧L の行への分割と上限、矩形選択（短い行を飛ばす・主選択はドラッグ中の行）、⌘D の連打を順に処理すること、⌘クリックでの追加と取り外し。
- 設定: 既定のファイルと既定の値が一致すること、上書き・空のファイル・誤った項目（既定の値のまま報告）・構文の誤りの位置、既定のファイルだけが読み取り専用であること。
- キーバインド: キーの書き方の読み取り、イベントからの変換、既定の割り当て（⌘K ⌘D を含む）、利用者の上書きと `noop`、誤った割り当ての報告。
- ed-update / 自動更新: 版の比較、署名の作成と検証（版や SHA-256 を書き換えると通らない）、http の拒否、zip の SHA-256 の照合と展開、入れ替えスクリプト（プロセスの終了を待ってから入れ替える。パスの引用）。

画面の表示・操作の手触り、AppKit との連携は、ここで確認します。

## 準備

```bash
cargo build --release
mkdir -p /tmp/rimble-m6
printf 'foo bar foo\nfoobar foo\nbaz foo end\nlast line\n' > /tmp/rimble-m6/a.txt
export RIMBLE_SESSION_DIR=/tmp/rimble-m6/session
export RIMBLE_CONFIG_DIR=/tmp/rimble-m6/config
```

## マルチカーソル

| # | 操作 | 期待される結果 |
| --- | --- | --- |
| 1 | `target/release/rimble-text /tmp/rimble-m6/a.txt`、1行目の `foo` の中にカーソルを置いて ⌘D | その `foo` が選ばれる |
| 2 | ⌘D を2回 | 1行目の2つ目の `foo`、2行目の `foo`（`foobar` は飛ばす）が順に加わる |
| 3 | ⌘K ⌘D | 2行目の `foo` が外れ、3行目の `foo` が加わる |
| 4 | `x` と打つ | 選んでいた `foo` がすべて `x` になる。Cmd+Z で戻る |
| 5 | Esc、2行目の `bar` を手で選んでから ⌘D | `foobar` の中の `bar` ではなく、次に現れる `bar`（1行目）へ回る（手で選んだ時は単語単位にしない） |
| 6 | Esc、1行目の3文字目で ⌃⇧↓ を3回 | 2〜4行目の同じ桁にカーソルが加わる。⌃⇧↑ で上にも足せる |
| 7 | ⌘A、⌘⇧L | 各行が1つずつの選択になる（最後の空行は含まない） |
| 8 | ⌘クリックで2か所クリック、もう一度同じ場所を ⌘クリック | カーソルが加わり、同じ場所の2回目でそのカーソルが外れる |
| 9 | ⌥を押しながら1行目の2文字目から3行目の5文字目へドラッグ | 各行の2〜5文字目が矩形に選ばれる。短い行（左端に届かない行）は飛ばす |
| 10 | 選択メニューを開く | 各項目にキー（⌘D、⌃⇧↑、⌃⇧↓、⇧⌘L）が出る。「スキップして次の出現へ」はキーなし（⌘K ⌘D は続けて押すキーなのでメニューには出ない） |

## 設定とキーバインド

| # | 操作 | 期待される結果 |
| --- | --- | --- |
| 11 | ⌘,（Rimble Text › 設定…） | 「Default Settings.jsonc」と「Settings.jsonc」がタブで開く。`$RIMBLE_CONFIG_DIR` に両方ができる |
| 12 | Default Settings.jsonc で文字を打つ・削除・ペースト・Cmd+Z | どれも何も変わらない（読み取り専用）。選択とコピーはできる |
| 13 | Settings.jsonc に `{ "font_size": 20, "tab_size": 2 }` と書いて ⌘S | 保存した直後に文字が大きくなり、タブ文字の幅が空白2つ分になる |
| 14 | `"translate_tabs_to_spaces": false` を足して保存し、Tab キー | タブ文字が入る |
| 15 | `"font_face": "Menlo"` を足して保存 | Menlo になる。`"NoSuchFont"` にすると「フォント「NoSuchFont」が見つからない…」と出て等幅のシステムフォントのまま |
| 16 | `"colour": 1` と `"font_size": 200` を足して保存 | 「Settings.jsonc に誤りがあります」に2件出る。他の項目は反映されたまま |
| 17 | 末尾の `}` を消して保存 | 誤りの行・列が出る。設定は既定の値に戻る |
| 18 | Rimble Text › キーバインド… | 「Default Keymap.jsonc」と「Keymap.jsonc」が開く |
| 19 | Keymap.jsonc に `[ { "keys": ["super+j"], "command": "splitSelectionIntoLines:" }, { "keys": ["super+shift+l"], "command": "noop" } ]` と書いて保存 | 選択メニューの「選択範囲を行に分割」のキーが ⌘J になる。⌘J で分割でき、⇧⌘L は何もしない |
| 20 | `{ "keys": ["super+k", "super+j"], "command": "selectAll:" }` を足して保存し、⌘K ⌘J | すべて選択される。⌘K の後に別のキー（例: ⌘L）を押すと何も起きない |
| 21 | `{ "keys": ["ctrl+a"], "command": "moveToBeginningOfLine:" }` を足して保存し、行の途中で ⌃A | 行頭へ動く（メニューにないコマンドも使える） |
| 22 | 日本語入力で変換中に ⌘K など割り当てのあるキーを押す | 変換が優先され、割り当ては動かない |
| 23 | アプリを終了して起動し直す | 最初のフレームから設定（フォントの大きさなど）が効いている |
| 24 | ⇧⌘P で「行に分割」と入れる | パレットにも ⌘J が出る |

## 配布物

| # | 操作 | 期待される結果 |
| --- | --- | --- |
| 25 | `scripts/release.sh` | `target/release-artifacts/<版>/` に `Rimble Text.app`・`.dmg`・`.zip` ができる。Developer ID がなければ「not signed with Developer ID; skipping notarization」と出る |
| 26 | `codesign -dv --verbose=2 "target/release-artifacts/<版>/Rimble Text.app"` | `flags=0x10000(runtime)`（Hardened Runtime）、Identifier は `io.rimble-text.RimbleText` |
| 27 | DMG を開き、アプリを Applications へドラッグして起動 | 起動する（Developer ID なしの署名では、このMac以外では Gatekeeper に止められる） |
| 28 | Finder でテキストファイルを右クリック › このアプリケーションで開く › Rimble Text | そのファイルが開く |
| 29 | Developer ID 証明書と `xcrun notarytool store-credentials rimble-notary …` を用意してから `scripts/release.sh` | 公証が通り、`stapler validate` が成功する |

## 自動更新

更新の署名鍵を作り（1回だけ。秘密鍵はリポジトリに入れない）、公開鍵を埋め込んだ版を作ります。

```bash
cargo run --release -p ed-update --bin rimble-update-sign -- keygen ~/.rimble-update.key
RIMBLE_UPDATE_KEY=~/.rimble-update.key scripts/release.sh "メモ"
```

| # | 操作 | 期待される結果 |
| --- | --- | --- |
| 30 | `cargo run -p ed-app` で起動した版で Rimble Text › アップデートを確認… | 「開発用のビルド（.app ではない）は自動更新できません」 |
| 31 | 鍵を埋め込んだ .app を起動し、リリースがまだない状態で「アップデートを確認…」 | 「サーバーが 404 を返しました」 |
| 32 | その版を GitHub Releases に上げ（`release.sh` が表示する `gh release create …`）、同じ版で確認 | 「最新の版です」 |
| 33 | Cargo.toml の版を上げて `release.sh` し、新しい版を上げてから古い版で確認 | 「Rimble Text X が出ています」。「ダウンロードして再起動」で終了し、新しい版が同じ場所で起動する。未保存のタブは戻る |
| 34 | latest.json の `version` を手で書き換えて上げ直し、確認 | 「更新情報の署名が正しくありません」 |
| 35 | 設定で `"check_for_updates": false` にして起動 | 起動後10秒たっても確認しない（`true` なら新しい版がある時だけ尋ねる） |
